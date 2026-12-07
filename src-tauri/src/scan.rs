//! Keeps the library in step with the folders on disk.
//!
//! A file that isn't where it was is marked missing, never removed. When a "new" file turns out to
//! be one that went missing (same content), it takes over that entry, so moving or renaming files
//! in Explorer keeps their plays. A whole drive that isn't connected is left alone.

use crate::db::{self, err, Lib, IMAGE, TRIED, VIDEO};
use crate::import::Progress;
use md5::{Digest, Md5};
use rayon::prelude::*;
use rusqlite::params;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const VIDEOS: &[&str] = &[
    "mp4", "m4v", "mkv", "webm", "avi", "mov", "wmv", "flv", "f4v", "ts", "m2ts", "mts", "mpg", "mpeg", "ogv", "3gp", "asf", "rm", "rmvb", "divx", "vob",
];
const IMAGES: &[&str] = &["jpg", "jpeg", "jfif", "png", "gif", "webp", "avif", "bmp"];

pub fn kind_of(name: &str) -> Option<i64> {
    let ext = name.rsplit_once('.')?.1.to_lowercase();
    if VIDEOS.contains(&ext.as_str()) {
        Some(VIDEO)
    } else if IMAGES.contains(&ext.as_str()) {
        Some(IMAGE)
    } else {
        None
    }
}

#[derive(Serialize, Default, Debug, Clone, PartialEq)]
pub struct Summary {
    pub added: usize,
    pub moved: usize,
    pub missing: usize,
    pub back: usize,
    /// Files with a new size or date.
    pub changed: usize,
    /// Library folders that couldn't be reached (a drive that isn't connected).
    pub offline: Vec<String>,
}

struct Found {
    root: usize,
    dir: String,
    name: String,
    kind: i64,
    size: i64,
    mtime: i64,
    btime: Option<i64>,
}

struct Known {
    id: i64,
    item: i64,
    kind: i64,
    size: i64,
    mtime: i64,
    btime: Option<i64>,
    missing: bool,
    name: String,
    oshash: Option<String>,
    md5: Option<String>,
}

fn ms(t: std::io::Result<SystemTime>) -> Option<i64> {
    t.ok()?.duration_since(UNIX_EPOCH).ok().map(|d| d.as_millis() as i64)
}

fn walk(root: usize, dir: &Path, videos: bool, images: bool, out: &mut Vec<Found>, unread: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        unread.push(dir.to_string_lossy().into_owned());
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(t) = e.file_type() else { continue };
        if name.starts_with('.') || name.starts_with('$') || t.is_symlink() {
            continue;
        }
        if t.is_dir() {
            walk(root, &e.path(), videos, images, out, unread);
            continue;
        }
        let Some(kind) = kind_of(&name).filter(|k| if *k == VIDEO { videos } else { images }) else { continue };
        // On Windows this comes with the directory listing, so it costs nothing extra.
        let Ok(m) = e.metadata() else { continue };
        out.push(Found {
            root,
            dir: dir.to_string_lossy().into_owned(),
            name,
            kind,
            size: m.len() as i64,
            mtime: ms(m.modified()).unwrap_or(0),
            btime: ms(m.created()),
        });
    }
}

fn key(dir: &str, name: &str) -> String {
    format!("{}\\{}", dir.trim_end_matches('\\'), name).to_lowercase()
}

/// The OpenSubtitles hash: file size plus the first and last 64 KB. Stash uses the same one.
pub fn oshash(path: &Path) -> std::io::Result<String> {
    const CHUNK: u64 = 64 * 1024;
    let mut f = File::open(path)?;
    let size = f.metadata()?.len();
    let n = size.min(CHUNK);
    let mut sum = size;
    for at in [0, size - n] {
        f.seek(SeekFrom::Start(at))?;
        let mut buf = vec![0u8; n as usize];
        f.read_exact(&mut buf)?;
        buf.resize(buf.len().div_ceil(8) * 8, 0);
        for w in buf.chunks_exact(8) {
            sum = sum.wrapping_add(u64::from_le_bytes(w.try_into().unwrap()));
        }
    }
    Ok(format!("{sum:016x}"))
}

fn md5_of(path: &Path) -> std::io::Result<String> {
    let mut f = File::open(path)?;
    let mut h = Md5::new();
    std::io::copy(&mut f, &mut h)?;
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

pub fn run(lib: &Lib, progress: Progress) -> Result<Summary, String> {
    let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
    let mut sum = Summary::default();
    progress("Looking through your folders", 0, 0);

    let roots: Vec<(i64, String, bool, bool)> = {
        let db = lib.db();
        let mut st = db.prepare("select id,path,videos,images from roots where videos or images order by id").map_err(err)?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    let mut found = Vec::new();
    let mut online = HashSet::new();
    let mut unread = Vec::new();
    for (i, (id, path, videos, images)) in roots.iter().enumerate() {
        // An empty folder is as suspicious as an absent one: an unmounted drive can look like that.
        if std::fs::read_dir(path).ok().and_then(|mut d| d.next()).is_none() {
            sum.offline.push(path.clone());
            continue;
        }
        online.insert(*id);
        walk(i, Path::new(path), *videos, *images, &mut found, &mut unread);
    }

    let mut known: HashMap<String, Known> = HashMap::new();
    {
        let db = lib.db();
        let mut st = db
            .prepare(
                "select f.id,f.item_id,i.kind,f.size,f.mtime,f.btime,f.missing,f.name,f.oshash,f.md5,d.path,d.root_id
                 from files f join items i on i.id=f.item_id join folders d on d.id=f.folder_id",
            )
            .map_err(err)?;
        let mut rows = st.query([]).map_err(err)?;
        while let Some(r) = rows.next().map_err(err)? {
            let read = || -> rusqlite::Result<(String, i64, Known)> {
                let name: String = r.get(7)?;
                let dir: String = r.get(10)?;
                Ok((
                    key(&dir, &name),
                    r.get(11)?,
                    Known {
                        id: r.get(0)?,
                        item: r.get(1)?,
                        kind: r.get(2)?,
                        size: r.get(3)?,
                        mtime: r.get(4)?,
                        btime: r.get(5)?,
                        missing: r.get(6)?,
                        name,
                        oshash: r.get(8)?,
                        md5: r.get(9)?,
                    },
                ))
            };
            let (k, root, file) = read().map_err(err)?;
            if online.contains(&root) && !unread.iter().any(|u| db::within(&k, u)) {
                known.insert(k, file);
            }
        }
    }

    // Files where we left them
    let mut fresh: Vec<Found> = Vec::new();
    {
        let mut db = lib.db();
        let tx = db.transaction().map_err(err)?;
        for f in found {
            match known.remove(&key(&f.dir, &f.name)) {
                Some(k) => {
                    // Stash kept whole seconds, so a sub-second difference isn't a change.
                    let edited = k.size != f.size;
                    if edited || (k.mtime - f.mtime).abs() >= 1000 || k.btime != f.btime || k.missing {
                        tx.execute("update files set size=?2,mtime=?3,btime=?4,missing=0 where id=?1", params![k.id, f.size, f.mtime, f.btime]).map_err(err)?;
                        sum.back += k.missing as usize;
                        sum.changed += !k.missing as usize;
                    }
                    if edited {
                        // Replaced in place: same entry and history, but its details are read again.
                        tx.execute("update files set oshash=null,md5=null,phash=null,dur=null,w=null,h=null where id=?1", [k.id]).map_err(err)?;
                        tx.execute("update items set media=media&~?2 where id=?1", [k.item, TRIED]).map_err(err)?;
                        tx.execute("delete from auto.found where item_id=?1", [k.item]).map_err(err)?;
                    }
                }
                None => fresh.push(f),
            }
        }
        // What's left in `known` has gone from where it was.
        for k in known.values().filter(|k| !k.missing) {
            tx.execute("update files set missing=1 where id=?1", [k.id]).map_err(err)?;
            sum.missing += 1;
        }
        tx.commit().map_err(err)?;
    }

    // New files: are they ones that went missing from somewhere else?
    let mut gone: HashMap<(i64, i64), Vec<Known>> = HashMap::new();
    for k in known.into_values() {
        gone.entry((k.kind, k.size)).or_default().push(k);
    }
    let total = fresh.len();
    for (n, batch) in fresh.chunks(200).enumerate() {
        progress("Adding new files", n * 200, total);
        // Reading the files happens outside the database lock, so the app stays responsive.
        let hashes: Vec<Option<String>> = batch
            .par_iter()
            .map(|f| {
                let path = PathBuf::from(&f.dir).join(&f.name);
                if f.kind == VIDEO {
                    oshash(&path).ok()
                } else if gone.contains_key(&(IMAGE, f.size)) {
                    md5_of(&path).ok()
                } else {
                    None
                }
            })
            .collect();
        let mut db = lib.db();
        let tx = db.transaction().map_err(err)?;
        for (f, hash) in batch.iter().zip(hashes) {
            let (root_id, root, ..) = &roots[f.root];
            let folder = db::ensure_folder(&tx, *root_id, root, &f.dir).map_err(err)?;
            let old = gone.get_mut(&(f.kind, f.size)).and_then(|list| {
                let same = |k: &Known| {
                    let theirs = if f.kind == VIDEO { &k.oshash } else { &k.md5 };
                    match (theirs, &hash) {
                        (Some(a), Some(b)) => a == b,
                        _ => k.name.eq_ignore_ascii_case(&f.name),
                    }
                };
                list.iter().position(same).map(|i| list.swap_remove(i))
            });
            if let Some(k) = old {
                tx.execute("update files set folder_id=?2,name=?3,mtime=?4,btime=?5,missing=0 where id=?1", params![k.id, folder, f.name, f.mtime, f.btime]).map_err(err)?;
                sum.moved += 1;
                sum.missing = sum.missing.saturating_sub(!k.missing as usize);
                continue;
            }
            // A second copy of a video shares the first one's entry, as in Stash.
            let copy_of: Option<i64> = match (&hash, f.kind) {
                (Some(h), VIDEO) => tx.query_row("select item_id from files where oshash=?1 and size=?2 limit 1", params![h, f.size], |r| r.get(0)).ok(),
                _ => None,
            };
            let item = match copy_of {
                Some(i) => i,
                None => {
                    tx.execute("insert into items(kind,added) values(?1,?2)", [f.kind, db::now()]).map_err(err)?;
                    tx.last_insert_rowid()
                }
            };
            let (os, md) = if f.kind == VIDEO { (hash, None) } else { (None, hash) };
            tx.execute(
                "insert into files(item_id,main,folder_id,name,size,mtime,btime,added,oshash,md5) values(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                params![item, copy_of.is_none(), folder, f.name, f.size, f.mtime, f.btime, db::now(), os, md],
            )
            .map_err(err)?;
            sum.added += 1;
        }
        tx.commit().map_err(err)?;
    }

    // Replaced files lost their hash above; give them one again.
    let unhashed: Vec<(i64, String, String)> = {
        let db = lib.db();
        let mut st = db
            .prepare("select f.id,d.path,f.name from files f join items i on i.id=f.item_id join folders d on d.id=f.folder_id where i.kind=0 and f.oshash is null and f.missing=0")
            .map_err(err)?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    for (id, dir, name) in unhashed {
        if let Ok(h) = oshash(&Path::new(&dir).join(name)) {
            lib.db().execute("update files set oshash=?2 where id=?1", params![id, h]).map_err(err)?;
        }
    }
    use_copies(&lib.db())?;
    Ok(sum)
}

/// If an item's main file is gone but another copy is still there, use that one.
pub fn use_copies(db: &rusqlite::Connection) -> Result<(), String> {
    db.execute_batch(
        "create temp table swap as select f.item_id as item, min(g.id) as id from files f join files g on g.item_id=f.item_id and g.missing=0
           where f.main=1 and f.missing=1 group by f.item_id;
         update files set main=(id in (select id from swap)) where item_id in (select item from swap);
         drop table swap;",
    )
    .map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_copying_and_losing_files_keeps_history() {
        let base = std::env::temp_dir().join(format!("hizou-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (data, vids) = (base.join("data"), base.join("vids"));
        std::fs::create_dir_all(vids.join("a")).unwrap();
        std::fs::write(vids.join(r"a\one.mp4"), vec![1u8; 200_000]).unwrap();
        std::fs::write(vids.join(r"a\two.mp4"), vec![2u8; 200_000]).unwrap();
        std::fs::write(vids.join("pic.png"), b"not really a png").unwrap();
        std::fs::write(vids.join("notes.txt"), b"x").unwrap();
        let lib = Lib::open(&data).unwrap();
        lib.db().execute("insert into roots(path) values(?1)", [vids.to_string_lossy()]).unwrap();
        let quiet = |_: &str, _: usize, _: usize| {};
        let go = || run(&lib, &quiet).unwrap();
        assert_eq!(go(), Summary { added: 3, ..Default::default() });
        assert_eq!(go(), Summary::default());
        let one: i64 = lib.db().query_row("select item_id from files where name='one.mp4'", [], |r| r.get(0)).unwrap();
        lib.db().execute("insert into plays(item_id,at) values(?1,5)", [one]).unwrap();

        // moved and renamed
        std::fs::create_dir_all(vids.join("b")).unwrap();
        std::fs::rename(vids.join(r"a\one.mp4"), vids.join(r"b\uno.mp4")).unwrap();
        assert_eq!(go(), Summary { moved: 1, ..Default::default() });
        let q = |sql: &str| lib.db().query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(q("select item_id from files where name='uno.mp4' and missing=0"), one);

        // copied: the same entry, found in both places
        std::fs::copy(vids.join(r"b\uno.mp4"), vids.join("copy.mp4")).unwrap();
        assert_eq!(go().added, 1);
        assert_eq!(q("select count(*) from files where missing=0 and item_id=(select item_id from files where name='uno.mp4')"), 2);

        // original deleted: the copy takes over
        std::fs::remove_file(vids.join(r"b\uno.mp4")).unwrap();
        assert_eq!(go().missing, 1);
        assert_eq!(q("select count(*) from files where name='copy.mp4' and main=1"), 1);
        assert_eq!(q("select count(*) from plays"), 1);

        // drive gone: nothing is touched
        std::fs::rename(&vids, base.join("elsewhere")).unwrap();
        let s = go();
        assert_eq!((s.missing, s.offline.len()), (0, 1));
        assert_eq!(q("select count(*) from files where missing=0"), 3);
        drop(lib);
        let _ = std::fs::remove_dir_all(base);
    }
}
