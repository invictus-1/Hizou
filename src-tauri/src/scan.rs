//! Keeps the library in step with the folders on disk.
//!
//! A file that isn't where it was is marked missing, never removed. When a "new" file turns out to
//! be one that went missing (same content), it takes over that entry, so moving or renaming files
//! in Explorer keeps their plays. A whole drive that isn't connected is left alone.

use crate::db::{self, err, Lib, HAS_COVER, HAS_PREVIEW, HAS_SPRITE, IMAGE, TRIED, VIDEO};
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
/// What Android can show besides (phone/own.rs).
const ANDROIDS: &[&str] = &["heic", "heif"];

pub fn kind_of(name: &str) -> Option<i64> {
    let ext = name.rsplit_once('.')?.1.to_lowercase();
    if VIDEOS.contains(&ext.as_str()) {
        Some(VIDEO)
    } else if IMAGES.contains(&ext.as_str()) || (cfg!(mobile) && ANDROIDS.contains(&ext.as_str())) {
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
    /// One that was slow to answer when Hizou started is here now: the page has to load again to show it.
    pub remap: bool,
}

/// What an encrypted copy is to the file it was made from.
#[derive(Clone, Copy, PartialEq)]
enum Copy_ {
    None,
    Beside,
    /// The original is gone, and isn't expected back.
    Only,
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
    folder: i64,
    copy: Copy_,
}

fn ms(t: std::io::Result<SystemTime>) -> Option<i64> {
    t.ok()?.duration_since(UNIX_EPOCH).ok().map(|d| d.as_millis() as i64)
}

fn walk(root: usize, dir: &Path, videos: bool, images: bool, out: &mut Vec<Found>, unread: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        unread.push(dir.to_string_lossy().into_owned());
        return;
    };
    for e in rd {
        // Cut off half-way (a network drive): what wasn't listed isn't gone.
        let Ok(e) = e else {
            unread.push(dir.to_string_lossy().into_owned());
            return;
        };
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
    db::join(dir, name).to_lowercase()
}

/// The OpenSubtitles hash: file size plus the first and last 64 KB. Stash uses the same one.
pub fn oshash(path: &Path) -> std::io::Result<String> {
    let f = File::open(path)?;
    let size = f.metadata()?.len();
    oshash_in(f, size)
}

fn oshash_in(mut f: impl Read + Seek, size: u64) -> std::io::Result<String> {
    const CHUNK: u64 = 64 * 1024;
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

/// Saved again since? An hour exactly is summer time on an old drive, and Stash kept whole seconds.
pub fn touched(a: i64, b: i64) -> bool {
    let d = (a - b).abs();
    d >= 1000 && (d - 3_600_000).abs() > 2000
}

/// A name nothing has in this folder, on disk or in the library.
pub fn another_name(db: &rusqlite::Connection, folder: i64, dir: &str, name: &str) -> Result<String, String> {
    let (stem, ext) = name.rsplit_once('.').map_or((name, String::new()), |(s, e)| (s, format!(".{e}")));
    for n in 2..10_000 {
        let new = format!("{stem} ({n}){ext}");
        let known: bool = db.query_row("select exists(select 1 from files where folder_id=?1 and name=?2)", params![folder, new], |r| r.get(0)).map_err(err)?;
        if !known && !Path::new(dir).join(&new).exists() {
            return Ok(new);
        }
    }
    Err("There are too many files with that name.".into())
}

pub fn run(lib: &Lib, progress: Progress) -> Result<Summary, String> {
    lib.expires_before(); // keeps an eye on the clock
    let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
    let mut sum = Summary::default();
    progress("Looking through your folders", 0, 0);
    sum.back += crate::secure::adopt(lib)?;

    let roots: Vec<(i64, String, bool, bool)> = {
        let db = lib.db();
        let mut st = db.prepare(&format!("select id,path,videos,images from roots where (videos or images) and not {} and not {} order by id", db::pc_root("roots"), db::safe_root("roots"))).map_err(err)?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    let mut found = Vec::new();
    let mut online = HashSet::new();
    let mut unread = Vec::new();
    let mut offline = Vec::new();
    for (i, (id, path, videos, images)) in roots.iter().enumerate() {
        // An empty folder is as suspicious as an absent one: an unmounted drive can look like that.
        if std::fs::read_dir(path).ok().and_then(|mut d| d.next()).is_none() {
            // Unless everything in it was encrypted and the originals removed.
            let only = "select exists(select 1 from files f join folders d on d.id=f.folder_id where d.root_id=?1 and f.original=0 and f.missing=0)
                and not exists(select 1 from files f join folders d on d.id=f.folder_id where d.root_id=?1 and f.original=1 and f.missing=0)";
            if !lib.db().query_row(only, [id], |r| r.get::<_, bool>(0)).map_err(err)? {
                sum.offline.push(path.clone());
                offline.push(*id);
            }
            continue;
        }
        online.insert(*id);
        walk(i, Path::new(path), *videos, *images, &mut found, &mut unread);
    }

    // Once each, even if two library folders overlap or a network drive has two names that only differ in capitals.
    let mut seen = HashSet::new();
    found.retain(|f| seen.insert(key(&f.dir, &f.name)));
    drop(seen);
    let unread: HashSet<String> = unread.iter().map(|u| u.trim_end_matches(db::separator(u)).to_lowercase()).collect();

    let mut known: HashMap<String, Known> = HashMap::new();
    {
        let db = lib.db();
        let mut st = db
            .prepare(
                "select f.id,f.item_id,i.kind,f.size,f.mtime,f.btime,f.missing,f.name,f.oshash,f.md5,d.path,d.root_id,f.folder_id,f.blob is not null,f.original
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
                        folder: r.get(12)?,
                        copy: match (r.get(13)?, r.get(14)?) {
                            (false, _) => Copy_::None,
                            (true, true) => Copy_::Beside,
                            (true, false) => Copy_::Only,
                        },
                    },
                ))
            };
            let (k, root, file) = read().map_err(err)?;
            if online.contains(&root) && (unread.is_empty() || !k.match_indices(['\\', '/']).any(|(i, _)| unread.contains(&k[..i]))) {
                known.insert(k, file);
            }
        }
    }

    // Where not everything could be listed, what's known isn't in there (above). What was listed would come in
    // a second time. The same in a folder that's turned off inside another one: it isn't looked through.
    let mut off: Vec<String> = Vec::new();
    {
        let db = lib.db();
        let mut st = db.prepare("select path from roots where not (videos or images)").map_err(err)?;
        for r in st.query_map([], |r| r.get(0)).map_err(err)? {
            off.push(r.map_err(err)?);
        }
    }
    if !off.is_empty() || !unread.is_empty() {
        let depth = |dir: &str, paths: &mut dyn Iterator<Item = &String>| paths.filter(|p| db::within(dir, p)).map(|p| p.len()).max();
        found.retain(|f| {
            let k = key(&f.dir, &f.name);
            known.contains_key(&k) || (!k.match_indices(['\\', '/']).any(|(i, _)| unread.contains(&k[..i])) && depth(&f.dir, &mut off.iter()) <= depth(&f.dir, &mut roots.iter().map(|r| &r.1)))
        });
    }

    // Deleted ones whose encrypted copy waits in the bin. Their entry is kept for them: another file that
    // gets their name is a file of its own, or else the one in the bin would pass for it.
    let waits: HashSet<i64> = {
        let db = lib.db();
        let mut st = db.prepare("select file_id from vault_trash where replaced=0 and at>0").map_err(err)?;
        let ids = st.query_map([], |r| r.get(0)).map_err(err)?;
        ids.collect::<Result<_, _>>().map_err(err)?
    };
    // Put back by another app, or another file with its name? Its encrypted copy in the bin says, if it can
    // be opened.
    let returned: HashMap<i64, Option<bool>> = found
        .par_iter()
        .filter_map(|f| {
            let k = known.get(&key(&f.dir, &f.name)).filter(|k| k.missing && waits.contains(&k.id))?;
            Some((k.id, crate::secure::same_as_waiting(lib, k.id, &Path::new(&f.dir).join(&f.name))))
        })
        .collect();
    // A new date on a video is often only that. Its content says whether it was really changed.
    let same: HashSet<i64> = found
        .par_iter()
        .filter_map(|f| {
            let k = known.get(&key(&f.dir, &f.name))?;
            let path = Path::new(&f.dir).join(&f.name);
            // The original is back: only if it's the same to the last byte.
            if k.copy == Copy_::Only {
                return (k.size == f.size && crate::secure::same_as(lib, k.id, &path)).then_some(k.id);
            }
            if let Some(sure) = returned.get(&k.id) {
                return sure.unwrap_or(k.size == f.size && !touched(k.mtime, f.mtime)).then_some(k.id);
            }
            let ask = f.kind == VIDEO && k.size == f.size && touched(k.mtime, f.mtime) && k.oshash.is_some();
            (ask && oshash(&path).ok() == k.oshash).then_some(k.id)
        })
        .collect();

    // Encrypted ones whose encrypted copy is gone, with the ordinary file here. It happens with a library
    // that came back from a backup: the files were put back after that.
    let lost: HashSet<i64> = found.iter().filter_map(|f| known.get(&key(&f.dir, &f.name))).filter(|k| k.copy == Copy_::Only && !same.contains(&k.id) && crate::secure::lost(lib, k.id)).map(|k| k.id).collect();

    // Files where we left them
    let mut fresh: Vec<Found> = Vec::new();
    let mut edits: Vec<Known> = Vec::new();
    let mut came: Vec<i64> = Vec::new(); // missing ones that are back
    {
        let mut db = lib.db();
        let tx = db.transaction().map_err(err)?;
        for f in found {
            match known.remove(&key(&f.dir, &f.name)) {
                Some(k) if k.copy == Copy_::Only && same.contains(&k.id) => {
                    tx.execute("update files set mtime=?2,btime=?3,original=1 where id=?1", params![k.id, f.mtime, f.btime]).map_err(err)?;
                    sum.changed += 1;
                }
                Some(k) if k.copy == Copy_::Only && lost.contains(&k.id) => {
                    tx.execute("update files set blob=null,original=1,missing=0,size=?2,mtime=?3,btime=?4 where id=?1", params![k.id, f.size, f.mtime, f.btime]).map_err(err)?;
                    sum.changed += 1;
                    if k.size != f.size || touched(k.mtime, f.mtime) {
                        edits.push(k);
                    }
                }
                // Another file has its place now. Both stay, and the encrypted one gets another name.
                Some(k) if k.copy == Copy_::Only => {
                    let name = another_name(&tx, k.folder, &f.dir, &k.name)?;
                    tx.execute("update files set name=?2 where id=?1", params![k.id, name]).map_err(err)?;
                    fresh.push(f);
                }
                Some(k) if returned.contains_key(&k.id) && !same.contains(&k.id) => {
                    let name = another_name(&tx, k.folder, &f.dir, &k.name)?;
                    tx.execute("update files set name=?2 where id=?1", params![k.id, name]).map_err(err)?;
                    fresh.push(f);
                }
                Some(k) => {
                    let edited = k.size != f.size || (touched(k.mtime, f.mtime) && !same.contains(&k.id));
                    if edited || (k.mtime - f.mtime).abs() >= 1000 || k.btime != f.btime || k.missing {
                        tx.execute("update files set size=?2,mtime=?3,btime=?4,missing=0,original=1 where id=?1", params![k.id, f.size, f.mtime, f.btime]).map_err(err)?;
                        sum.back += k.missing as usize;
                        sum.changed += !k.missing as usize;
                    }
                    if returned.get(&k.id) == Some(&Some(true)) {
                        crate::secure::take_back(&tx, k.id)?;
                    }
                    if edited {
                        edits.push(k);
                    } else if k.missing {
                        came.push(k.id);
                    }
                }
                None => fresh.push(f),
            }
        }
        // What's left in `known` has gone from where it was.
        for (at, k) in known.iter().filter(|(_, k)| !k.missing && k.copy != Copy_::Only) {
            if k.copy == Copy_::Beside {
                // Only not looked for: its folder doesn't show this kind.
                if Path::new(at).exists() {
                    continue;
                }
                tx.execute("update files set original=0 where id=?1", [k.id]).map_err(err)?;
            } else {
                tx.execute("update files set missing=1 where id=?1", [k.id]).map_err(err)?;
                sum.missing += 1;
            }
        }
        // Replaced in place: same entry and history, but its details, cover and tags are made again.
        for k in edits {
            // The encrypted copy is of what it was before. It waits in the vault for a while.
            crate::secure::retire(&tx, k.id, true)?;
            tx.execute("update files set oshash=null,md5=null,phash=null,dur=null,w=null,h=null where id=?1", [k.id]).map_err(err)?;
            // It shared its entry with a copy, and isn't the same video any more: the copy keeps the entry.
            let other: Option<i64> = tx.query_row("select min(id) from files where item_id=?1 and id<>?2 and missing=0", [k.item, k.id], |r| r.get(0)).map_err(err)?;
            if let Some(other) = other {
                tx.execute("insert into items(kind,added) values(?1,?2)", [k.kind, db::now()]).map_err(err)?;
                tx.execute("update files set item_id=?2,main=1 where id=?1", [k.id, tx.last_insert_rowid()]).map_err(err)?;
                tx.execute("update files set main=1 where id=?1 and not exists(select 1 from files where item_id=?2 and main=1 and missing=0)", [other, k.item]).map_err(err)?;
                tx.execute("update files set main=0 where item_id=?2 and id<>?1 and (select main from files where id=?1)", [other, k.item]).map_err(err)?;
                continue;
            }
            tx.execute("update items set media=media&~?2 where id=?1", [k.item, HAS_COVER | HAS_PREVIEW | HAS_SPRITE | TRIED]).map_err(err)?;
            tx.execute("delete from auto.found where item_id=?1", [k.item]).map_err(err)?;
            tx.execute("delete from auto.prints where item_id=?1", [k.item]).map_err(err)?;
            tx.execute("delete from auto.alike where a=?1 or b=?1", [k.item]).map_err(err)?;
        }
        tx.commit().map_err(err)?;
    }

    // New files: are they ones that went missing from somewhere else?
    let mut gone: HashMap<(i64, i64), Vec<Known>> = HashMap::new();
    for k in known.into_values().filter(|k| k.copy != Copy_::Only) {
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
        // Ones that have an encrypted copy, which says for sure whether this is something else. (Deleted ones
        // have theirs in the bin. They only count if it says that this is the same file.)
        let (others, sures): (Vec<HashSet<i64>>, Vec<HashSet<i64>>) = batch
            .par_iter()
            .map(|f| {
                let path = Path::new(&f.dir).join(&f.name);
                let all = || gone.get(&(f.kind, f.size)).into_iter().flatten();
                let (yes, no): (Vec<&Known>, Vec<&Known>) = all().filter(|k| k.missing && waits.contains(&k.id)).partition(|k| crate::secure::same_as_waiting(lib, k.id, &path) == Some(true));
                let other: HashSet<i64> = all().filter(|k| k.copy == Copy_::Beside && crate::secure::differs(lib, k.id, &path)).chain(no).map(|k| k.id).collect();
                (other, yes.into_iter().map(|k| k.id).collect::<HashSet<i64>>())
            })
            .unzip();
        let mut db = lib.db();
        let tx = db.transaction().map_err(err)?;
        for (((f, hash), other), sure) in batch.iter().zip(hashes).zip(others).zip(sures) {
            let (root_id, root, ..) = &roots[f.root];
            let folder = db::ensure_folder(&tx, *root_id, root, &f.dir).map_err(err)?;
            let old = gone.get_mut(&(f.kind, f.size)).and_then(|list| {
                let theirs = |k: &Known| if f.kind == VIDEO { k.oshash.clone() } else { k.md5.clone() };
                let exact = list.iter().position(|k| hash.is_some() && theirs(k) == hash && !other.contains(&k.id));
                // Most pictures have no hash from before. Moving and renaming keep the date, so that decides, then the name.
                let maybe = |k: &Known| (theirs(k).is_none() || hash.is_none()) && !other.contains(&k.id);
                let name = |k: &Known| k.name.eq_ignore_ascii_case(&f.name);
                let date = |k: &Known| (k.mtime - f.mtime).abs() < 1000;
                let only = || {
                    let mut all = list.iter().enumerate().filter(|(_, k)| maybe(k) && date(k)).map(|x| x.0);
                    all.next().filter(|_| all.next().is_none())
                };
                let certain = list.iter().position(|k| sure.contains(&k.id));
                let at = certain
                    .or(exact)
                    .or_else(|| list.iter().position(|k| maybe(k) && date(k) && name(k)))
                    .or_else(only)
                    // A name alone isn't enough to give it someone else's encrypted copy.
                    .or_else(|| list.iter().position(|k| maybe(k) && name(k) && k.copy == Copy_::None));
                at.map(|i| list.swap_remove(i))
            });
            if let Some(k) = old {
                tx.execute("update files set folder_id=?2,name=?3,mtime=?4,btime=?5,missing=0,original=1 where id=?1", params![k.id, folder, f.name, f.mtime, f.btime]).map_err(err)?;
                if sure.contains(&k.id) {
                    crate::secure::take_back(&tx, k.id)?;
                }
                if k.missing {
                    came.push(k.id);
                }
                sum.moved += 1;
                sum.missing = sum.missing.saturating_sub((!k.missing && k.copy == Copy_::None) as usize);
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
            // (Not the ones in the vault's folders: an ordinary copy of one is a file of its own, or hiding one would hide both.)
            .prepare(&format!("select f.id,d.path,f.name from files f join items i on i.id=f.item_id join folders d on d.id=f.folder_id where i.kind=0 and f.oshash is null and f.missing=0
                and not exists(select 1 from roots r where r.id=d.root_id and {})", db::safe_root("r")))
            .map_err(err)?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    for (id, dir, name) in unhashed {
        let sealed = || crate::secure::open(lib, id).and_then(|s| { let n = s.meta.size; oshash_in(s, n).map_err(|e| e.to_string()) });
        if let Ok(h) = oshash(&Path::new(&dir).join(name)).or_else(|_| sealed()) {
            lib.db().execute("update files set oshash=?2 where id=?1", params![id, h]).map_err(err)?;
        }
    }
    for id in came {
        crate::edit::apart(&lib.db(), id)?;
    }
    // A copy is as long and as big as the one it's a copy of.
    lib.db()
        .execute(
            "update files as f set w=o.w,h=o.h,dur=o.dur,fps=o.fps,bitrate=o.bitrate,format=o.format,vcodec=o.vcodec,acodec=o.acodec
             from files as o where f.main=0 and f.w is null and o.item_id=f.item_id and o.main=1 and o.size=f.size and o.w is not null",
            [],
        )
        .map_err(err)?;
    use_copies(&lib.db(), &offline)?;
    Ok(sum)
}

/// If an item's main file is gone, or in a library folder that was taken out or can't be reached, but
/// another copy is still there, use that one.
pub fn use_copies(db: &rusqlite::Connection, offline: &[i64]) -> Result<(), String> {
    let offline = offline.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",");
    db.execute_batch(&format!(
        "create temp table away as select d.id from folders d join roots r on r.id=d.root_id where not (r.videos or r.images) or r.id in ({offline});
         create temp table swap as select f.item_id as item, min(g.id) as id from files f join files g on g.item_id=f.item_id and g.missing=0 and g.folder_id not in (select id from away)
           where f.main=1 and (f.missing=1 or (f.blob is null and f.folder_id in (select id from away))) group by f.item_id;
         update files set main=(id in (select id from swap)) where item_id in (select item from swap);
         drop table swap; drop table away;"
    ))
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

        // a copy that's then changed is a video of its own, and the history stays with the other
        std::fs::copy(vids.join("copy.mp4"), vids.join("cut.mp4")).unwrap();
        assert_eq!(go().moved, 1); // takes the place of the one that's gone
        assert_eq!(q("select count(*) from files where missing=0 and item_id=(select item_id from files where name='copy.mp4')"), 2);
        std::fs::write(vids.join("cut.mp4"), vec![1u8; 150_000]).unwrap();
        assert_eq!(go().changed, 1);
        assert_eq!(q("select item_id from files where name='copy.mp4' and main=1"), one);
        assert_eq!(q("select count(*) from files where name='cut.mp4' and main=1 and item_id<>(select item_id from files where name='copy.mp4')"), 1);
        std::fs::remove_file(vids.join("cut.mp4")).unwrap();
        assert_eq!(go().missing, 1);

        // a picture drawn over gets a new cover, even at the same size
        lib.db().execute("update items set media=65 where kind=1", []).unwrap();
        std::fs::write(vids.join("pic.png"), b"not really a PNG").unwrap();
        std::fs::File::options().write(true).open(vids.join("pic.png")).unwrap().set_modified(SystemTime::now() + std::time::Duration::from_secs(90)).unwrap();
        assert_eq!(go().changed, 1);
        assert_eq!(q("select media from items where kind=1"), 0);
        // and is still itself after being renamed
        let pic = q("select item_id from files where name='pic.png'");
        std::fs::rename(vids.join("pic.png"), vids.join("drawing.png")).unwrap();
        assert_eq!(go().moved, 1);
        assert_eq!(q("select item_id from files where name='drawing.png' and missing=0"), pic);

        // a folder in it that's a library folder of its own, and turned off: the rest is still looked through
        std::fs::create_dir_all(vids.join("deep")).unwrap();
        lib.db().execute("insert into roots(path) values(?1)", [vids.join("deep").to_string_lossy()]).unwrap();
        std::fs::write(vids.join("deep/three.mp4"), vec![3u8; 100_000]).unwrap();
        let deep = q("select max(id) from roots");
        {
            let db = lib.db();
            let folder = db::ensure_folder(&db, deep, &vids.join("deep").to_string_lossy(), &vids.join("deep").to_string_lossy()).unwrap();
            assert_eq!(db.query_row("select root_id from folders where id=?1", [folder], |r| r.get::<_, i64>(0)).unwrap(), deep);
        }
        assert_eq!(go().added, 1);
        lib.db().execute("update roots set videos=0,images=0 where id=?1", [deep]).unwrap();
        std::fs::write(vids.join("deep/four.mp4"), vec![4u8; 100_000]).unwrap();
        std::fs::write(vids.join("five.mp4"), vec![5u8; 100_000]).unwrap();
        assert_eq!(go(), Summary { added: 1, ..Default::default() });
        assert_eq!(q("select count(*) from files where name='three.mp4' and missing=0") + q("select count(*) from files where name='four.mp4'"), 1);
        lib.db().execute("update roots set videos=1,images=1 where id=?1", [deep]).unwrap();
        assert_eq!(go().added, 1);
        std::fs::remove_dir_all(vids.join("deep")).unwrap();
        std::fs::remove_file(vids.join("five.mp4")).unwrap();
        lib.db().execute("update roots set videos=0,images=0 where id=?1", [deep]).unwrap();
        go();
        lib.db().execute("update files set missing=1 where name in ('three.mp4','four.mp4')", []).unwrap();

        // drive gone: nothing is touched
        std::fs::rename(&vids, base.join("elsewhere")).unwrap();
        let s = go();
        assert_eq!((s.missing, s.offline.len()), (0, 1));
        assert_eq!(q("select count(*) from files where missing=0"), 3);
        drop(lib);
        let _ = std::fs::remove_dir_all(base);
    }
}
