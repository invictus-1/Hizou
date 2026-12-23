//! The Bin: everything that was deleted or replaced and can still come back, in one list.
//!
//! Hizou keeps these in three places, each for 30 days:
//! - `v:<blob>`: the encrypted copy of a deleted or replaced file, in the vault's bin (secure.rs);
//! - `k:<name>`: how a picture was before it was edited, in `media/older` (edit.rs);
//! - `a:<folder>/<name>`: on the phone, an ordinary file. Android's bin keeps a file in its own folder
//!   under the name `.trashed-<until>-<name>`, hidden from every app. Android 9 and 10 have no bin, so
//!   there Hizou does exactly the same itself. Samsung's newer phones move them to `.trash-storage` on the
//!   same storage instead, in folders named like their own: `b:<folder>/<name>`.
//!
//! On the PC ordinary files are in the Windows Recycle Bin, which has its own window.
//!
//! What the page sends back is never a path. Each key is looked up again here, so nothing outside of
//! these places can be opened, restored or deleted, and private folders stay hidden while locked.

use crate::db::{self, err, now, Lib, HAS_COVER, VIDEO};
use crate::library::{self, Res};
use crate::{edit, media, secure, vault};
use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use tauri::State;

const KEPT: i64 = edit::KEPT;

#[derive(Serialize, Clone, Debug, Default)]
pub struct Entry {
    pub key: String,
    /// The encrypted copy that went at the same moment as this ordinary file. They come and go together.
    #[serde(skip)]
    with: Option<String>,
    pub file: i64,
    pub item: i64,
    pub name: String,
    /// The folder it was in.
    pub place: String,
    /// Where an ordinary file is now, and the date it has.
    #[serde(skip)]
    path: PathBuf,
    #[serde(skip)]
    mtime: i64,
    pub video: bool,
    /// An earlier version of a file, not a deleted one.
    pub older: bool,
    /// The file it's a version of is still in the library.
    pub here: bool,
    pub at: i64,
    pub until: i64,
    pub size: i64,
    /// The library's cover shows it as it is.
    pub cover: bool,
    /// Android's bin has it, where other apps can see it too.
    pub android: bool,
    /// It doesn't go by itself (secure::STAYS).
    pub stays: bool,
}

#[derive(Serialize, Debug, PartialEq, Default)]
pub struct Done {
    pub done: usize,
    pub failed: usize,
    /// The first reason something didn't work.
    pub why: Option<String>,
    /// Files that are only in Hizou now, though their folder keeps originals too.
    pub only: usize,
    /// Earlier videos that came back encrypted into a folder of ordinary files. No original waits anywhere.
    pub sealed: usize,
}

impl Done {
    fn sorry(&mut self, why: impl ToString) {
        self.failed += 1;
        self.why.get_or_insert(why.to_string());
    }
}

/* ---------- what's in there ---------- */

struct About {
    file: i64,
    item: i64,
    name: String,
    place: String,
    video: bool,
    missing: bool,
    cover: bool,
}

/// What the library knows about a file. None while it's in a private folder that's locked.
fn about(lib: &Lib, file: i64) -> Option<About> {
    let sql = format!(
        "select f.item_id,f.name,d.path,i.kind,f.missing,i.media from files f join items i on i.id=f.item_id join folders d on d.id=f.folder_id join roots r on r.id=d.root_id
         where f.id=?1 and (?2 or r.private=0) and not {}",
        db::pc_root("r")
    );
    lib.db()
        .query_row(&sql, params![file, library::open(lib)], |r| {
            Ok(About { file, item: r.get(0)?, name: r.get(1)?, place: r.get(2)?, video: r.get::<_, i64>(3)? == VIDEO, missing: r.get(4)?, cover: r.get::<_, i64>(5)? & HAS_COVER != 0 })
        })
        .ok()
}

/// Encrypted copies, and how many more are on a drive that isn't there.
fn vault_ones(lib: &Lib, only: Option<&str>) -> Res<(Vec<Entry>, usize)> {
    let rows: Vec<(String, i64, i64, bool)> = {
        let db = lib.db();
        let mut st = db.prepare("select blob,file_id,at,replaced from vault_trash where at>0 and (?1 is null or blob=?1)").map_err(err)?;
        let rows = st.query_map([only], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    let (mut out, mut away) = (Vec::new(), 0);
    let stays = secure::staying(&lib.db())?;
    for (blob, file, at, replaced) in rows.into_iter().filter(|r| !db::from_pc(&r.0)) {
        let a = match about(lib, file) {
            Some(a) => a,
            // Nobody knows any more which file this was. Its own folder may have been a private one.
            None if file == 0 && library::open(lib) => {
                let (place, name) = sealed(lib, &blob).ok().and_then(|s| db::halves(&s.meta.path)).unwrap_or((String::new(), "A file that can't be opened".into()));
                About { file, item: 0, video: crate::scan::kind_of(&name) == Some(VIDEO), name, place, missing: true, cover: false }
            }
            None => continue,
        };
        let Some(m) = secure::blob_path(&lib.db(), &blob).and_then(|p| p.metadata().ok()).filter(|m| m.is_file()) else {
            away += 1;
            continue;
        };
        out.push(Entry { key: format!("v:{blob}"), file: a.file, item: a.item, name: a.name, place: a.place, video: a.video, older: replaced, here: !a.missing, at, until: at + KEPT, size: m.len() as i64, cover: a.cover && a.missing && !replaced, stays: stays.contains(crate::safe::bare(&blob)), ..Default::default() });
    }
    Ok((out, away))
}

fn sealed(lib: &Lib, blob: &str) -> Res<vault::Sealed> {
    let at = secure::blob_path(&lib.db(), blob).ok_or("The encrypted file can't be reached.")?;
    vault::Sealed::open(&*lib.keys().ok_or("The vault is shut.")?, &at)
}

/// Pictures and videos as they were before they were edited. (With Maximum security, videos are in the vault.)
fn kept_ones(lib: &Lib, only: Option<&str>) -> Vec<Entry> {
    let mut out = Vec::new();
    for (name, at, ext) in edit::kept(lib).into_iter().filter(|k| only.is_none_or(|o| o == k.0)) {
        let Some(a) = name.split('.').next().and_then(|i| i.parse().ok()).filter(|id| edit::is_of(lib, *id, at)).and_then(|id| about(lib, id)) else { continue };
        let size = kept_files(lib, &name).iter().filter_map(|p| p.metadata().ok()).map(|m| m.len() as i64).max().unwrap_or(0);
        let stem = a.name.rsplit_once('.').map_or(a.name.as_str(), |x| x.0);
        out.push(Entry { key: format!("k:{name}"), file: a.file, item: a.item, name: format!("{stem}.{ext}"), place: a.place, older: true, here: !a.missing, at, until: at + KEPT, size, video: crate::scan::kind_of(&name) == Some(VIDEO), ..Default::default() });
    }
    out
}

/// Where one of `media/older` is, encrypted or not.
fn kept_files(lib: &Lib, name: &str) -> [PathBuf; 2] {
    let at = lib.media(&format!("{}/{name}", edit::OLDER));
    let sealed = lib.media(&format!("{}/{name}.{}", edit::OLDER, db::PICTURE));
    [at, sealed]
}

/* ---------- the phone's ordinary files ---------- */

const HIDDEN: &str = ".trashed-";

/// `.trashed-1700000000-sea.jpg`: until when it's kept, and its real name.
fn hidden(name: &str) -> Option<(i64, &str)> {
    let (until, name) = name.strip_prefix(HIDDEN)?.split_once('-')?;
    let until: i64 = until.parse().ok().filter(|_| until.bytes().all(|b| b.is_ascii_digit()))?;
    (!name.is_empty()).then_some((until.checked_mul(1000)?, name))
}

/// Puts a file in the bin the way Android does, on one that has none: it stays in its folder, hidden.
/// It's written down first, so that after 30 days only what Hizou hid is deleted, and nobody else's.
#[cfg_attr(desktop, allow(dead_code))]
pub fn hide(lib: &Lib, path: &Path, was: (u64, i64)) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    let until = now() + KEPT;
    let to = path.with_file_name(format!("{HIDDEN}{}-{name}", until / 1000));
    // It changed since somebody said to delete it.
    if secure::stamp(path) != Some(was) {
        return None;
    }
    let db = lib.db();
    db.execute_batch(HID).ok()?;
    db.execute("insert or replace into hidden values(?1,?2)", params![to.to_str()?, until]).ok()?;
    vault::move_new(path, &to).ok()?;
    Some(to)
}

pub const HID: &str = "create table if not exists hidden(path text primary key, until integer not null) without rowid;";

/// Where Samsung's phones keep what was deleted from a folder: `.trash-storage/DCIM/Camera` for `DCIM/Camera`.
fn aside(dir: &Path) -> Option<PathBuf> {
    dir.ancestors().skip(1).find_map(|up| {
        let bin = up.join(".trash-storage");
        Some(bin.join(dir.strip_prefix(up).ok()?)).filter(|_| bin.is_dir())
    })
}

/// Gives it its own name back in the folder it's from, or "sea (2).jpg" if something else has that now. If
/// the folder was removed since, it's made again.
#[cfg_attr(desktop, allow(dead_code))]
pub fn unhide(path: &Path, home: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    let name = hidden(name).map_or(name, |h| h.1);
    if path.is_file() {
        std::fs::create_dir_all(home).ok()?;
    }
    for to in its_names(home, name) {
        match vault::move_new(path, &to) {
            Ok(()) => return Some(to),
            // It's there all the same: only telling the disk to hurry didn't work.
            Err(_) if !path.exists() && to.exists() => return Some(to),
            Err(_) if std::fs::symlink_metadata(&to).is_ok() => {}
            Err(_) => return None,
        }
    }
    None
}

/// "sea (1).jpg", "sea (1) (2).jpg" and so on, for a file that comes back where its name may be taken.
fn its_names<'a>(home: &'a Path, name: &'a str) -> impl Iterator<Item = PathBuf> + 'a {
    let (stem, ext) = name.rsplit_once('.').map_or((name, String::new()), |(s, e)| (s, format!(".{e}")));
    (1..10_000).map(move |n| home.join(if n == 1 { name.to_string() } else { format!("{stem} ({n}){ext}") }))
}

/// The last way out of the phone's bin. Samsung's phones don't give back a file with a name like "sea (1).jpg", and
/// nothing can move it either. So it's copied and compared, and only then is the one in the bin deleted. Cut off in
/// between, it's in both places, and the next time only the one in the bin goes.
#[cfg_attr(desktop, allow(dead_code))]
pub fn copy_out(lib: &Lib, path: &Path, home: &Path) -> Res<PathBuf> {
    let name = path.file_name().and_then(|n| n.to_str()).and_then(hidden).ok_or_else(gone)?.1;
    let was = secure::stamp(path).filter(|_| path.is_file()).ok_or_else(gone)?;
    // Nothing readable comes back into a folder that only Hizou keeps.
    let open = || if shut_folder(lib, &home.to_string_lossy()).is_none() { Ok(()) } else { Err(format!("{name} couldn't be put back, so it stays in the bin.")) };
    open()?;
    std::fs::create_dir_all(home).map_err(|e| format!("The folder {} can't be made: {e}", home.display()))?;
    let hash = |p: &Path| vault::open_held(p).ok().and_then(|mut f| vault::sha256(&mut f, &mut |_| true).ok());
    let drop_old = || secure::stamp(path) == Some(was) && std::fs::remove_file(path).is_ok();
    for there in its_names(home, name).take_while(|p| p.symlink_metadata().is_ok()).filter(|p| secure::stamp(p) == Some(was)) {
        if hash(&there).is_some_and(|h| hash(path) == Some(h)) {
            return if drop_old() { Ok(there) } else { Err(format!("{name} is back, but your phone also keeps it in the bin.")) };
        }
    }
    if secure::free(home).is_some_and(|n| n < was.0 + (64 << 20)) {
        return Err(no_room(name));
    }
    let when = path.metadata().and_then(|m| m.modified()).map_err(|e| e.to_string())?;
    let _writing = crate::clip::Writing::to(lib, home)?;
    let tmp = vault::unfinished(&home.join(name))?;
    let made = crate::clip::copy_proven(path, &tmp, &mut |_| true).and_then(|_| {
        open()?;
        // (With its own time the library knows it again.)
        let _ = std::fs::OpenOptions::new().write(true).open(&tmp).and_then(|f| f.set_modified(when));
        for to in its_names(home, name) {
            match vault::move_new(&tmp, &to) {
                Ok(()) => return Ok(to),
                // Somebody else took the copy away, or moving it worked and only telling the disk to hurry didn't.
                // What has the name now may be another file, so it has to be the same one to the last byte.
                Err(_) if tmp.symlink_metadata().is_err() => {
                    if hash(&to).is_some_and(|h| hash(path) == Some(h)) {
                        return Ok(to);
                    }
                    break;
                }
                Err(_) if to.symlink_metadata().is_ok() => {}
                Err(_) => break,
            }
        }
        Err(format!("{name} couldn't be put back, so it stays in the bin."))
    });
    let _ = std::fs::remove_file(&tmp);
    let to = made?;
    let ours = secure::stamp(&to);
    if ours.is_none_or(|o| o.0 != was.0) {
        return Err(format!("{name} couldn't be put back, so it stays in the bin."));
    }
    if !drop_old() && path.exists() {
        // It's still whole in the bin, so it isn't left in both. Unless somebody changed the new one already.
        if hash(&to).is_some_and(|h| hash(path) == Some(h)) {
            let _ = std::fs::remove_file(&to);
        }
        return Err(format!("{name} couldn't be taken out of the bin, so it stays there."));
    }
    Ok(to)
}

fn no_room(name: &str) -> String {
    format!("There isn't enough room for {name}, so it stays in the bin.")
}

/// Ordinary files in the phone's bin, in the folders that are in the library. `open`: the private ones too.
fn phone_ones(lib: &Lib, only: Option<&str>, open: bool) -> Res<Vec<Entry>> {
    if !cfg!(any(mobile, test)) {
        return Ok(Vec::new());
    }
    let one: Option<i64> = match only.map(|k| k.get(2..).and_then(|k| k.split_once('/')).and_then(|k| k.0.parse().ok())) {
        Some(None) => return Ok(Vec::new()),
        other => other.flatten(),
    };
    let folders: Vec<(i64, String, bool, bool)> = {
        let db = lib.db();
        let sql = format!("select d.id,d.path,r.videos,r.images from folders d join roots r on r.id=d.root_id where (r.videos or r.images) and (?1 or r.private=0) and not {} and (?2 is null or d.id=?2)", db::pc_root("r"));
        let mut st = db.prepare(&sql).map_err(err)?;
        let rows = st.query_map(params![open, one], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    let mut out = Vec::new();
    // Two of the library's folders can overlap.
    let mut seen = HashSet::new();
    for (folder, dir, videos, images) in folders {
        let places = [("a", Some(PathBuf::from(&dir))), ("b", aside(Path::new(&dir)))].into_iter().filter_map(|(k, p)| Some((k, std::fs::read_dir(p?).ok()?)));
        for (kind, e) in places.flat_map(|(k, d)| d.flatten().map(move |e| (k, e))) {
            let Ok(on_disk) = e.file_name().into_string() else { continue };
            let Some((until, name)) = hidden(&on_disk) else { continue };
            let video = match crate::scan::kind_of(name) {
                Some(VIDEO) if videos => true,
                Some(k) if k != VIDEO && images => false,
                _ => continue,
            };
            let key = format!("{kind}:{folder}/{on_disk}");
            if only.is_some_and(|o| o != key) || !e.file_type().is_ok_and(|t| t.is_file()) || !seen.insert(e.path()) {
                continue;
            }
            let Ok(m) = e.metadata() else { continue };
            let row: Option<(i64, i64, i64, bool, bool, i64, i64)> = lib
                .db()
                .query_row(
                    "select f.id,f.item_id,f.size,f.missing,f.blob is not null and f.original=0,i.media,f.mtime from files f join items i on i.id=f.item_id where f.folder_id=?1 and f.name=?2",
                    params![folder, name],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
                )
                .optional()
                .map_err(err)?;
            // (Another file can have had the same name. One that only might be the same is shown.)
            let mtime = secure::stamp(&e.path()).map_or(0, |s| s.1);
            let same = row.filter(|r| r.2 == m.len() as i64 && (r.6 - mtime).abs() < 1000);
            // The original of a file that only Hizou keeps now. That one wasn't deleted.
            if same.is_some_and(|r| r.4 && !r.3) {
                continue;
            }
            // Nor was the original of one that went into one of the vault's folders.
            if same.is_none() && went_in(&lib.db(), &dir, m.len() as i64, mtime, crate::library::open(lib))? {
                continue;
            }
            // Nor was this one, if the picture was edited in Hizou since: it's there as an earlier version.
            if let Some(r) = row.filter(|r| r.4 && !r.3 && same.is_none()) {
                let before: Vec<String> = lib.db().prepare("select blob from vault_trash where file_id=?1 and replaced=1 and at>0").map_err(err)?.query_map([r.0], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
                if before.iter().filter_map(|b| sealed(lib, b).ok()).any(|s| s.meta.size == m.len() && (s.meta.mtime - mtime).abs() < 1000) {
                    continue;
                }
            }
            out.push(Entry {
                key,
                path: e.path(),
                mtime,
                file: same.map_or(0, |r| r.0),
                item: same.map_or(0, |r| r.1),
                name: name.to_string(),
                place: dir.clone(),
                video,
                at: until - KEPT,
                until,
                size: m.len() as i64,
                cover: same.is_some_and(|r| r.3 && r.5 & HAS_COVER != 0),
                android: true,
                ..Default::default()
            });
        }
    }
    Ok(out)
}

/// Is there a file in the vault's folders that came from here, or a deleted one that may not be seen now?
fn went_in(db: &rusqlite::Connection, dir: &str, size: i64, mtime: i64, open: bool) -> Res<bool> {
    db.query_row(
        "select exists(select 1 from came c join files f on f.id=c.file_id join folders d on d.id=f.folder_id join roots r on r.id=d.root_id
            where c.dir=?1 and coalesce(c.size,f.size)=?2 and abs(coalesce(c.mtime,f.mtime)-?3)<1000 and ((f.missing=0 and f.original=0) or (f.missing=1 and r.private and not ?4)))",
        rusqlite::params![dir, size, mtime, open],
        |r| r.get(0),
    )
    .map_err(err)
}

/// Deletes what Hizou hid and what waited 30 days since, where Android doesn't do that itself.
#[cfg_attr(desktop, allow(dead_code))]
pub fn forget_hidden(lib: &Lib) -> Res<()> {
    if lib.expires_before().is_none() {
        return Ok(());
    }
    let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
    let db = lib.db();
    db.execute_batch(HID).map_err(err)?;
    // Hidden while the clock was wrong: the 30 days begin now.
    db.execute("update hidden set until=?1 where until<?2 or until>?1+?3", [now() + KEPT, db::SANE + KEPT, db::DAY]).map_err(err)?;
    let old: Vec<String> = db.prepare("select path from hidden where until<?1").map_err(err)?.query_map([now()], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    for p in old {
        let at = Path::new(&p);
        // (Restored since, it isn't there any more. With its card out, it waits for that.)
        if std::fs::remove_file(at).is_ok() || (at.parent().is_some_and(|d| std::fs::read_dir(d).is_ok()) && std::fs::symlink_metadata(at).is_err()) {
            db.execute("delete from hidden where path=?1", [&p]).map_err(err)?;
        }
    }
    Ok(())
}

/// Everything in the bin, what goes first at the end. And how many more are on a drive that's away.
pub fn list(lib: &Lib) -> Res<(Vec<Entry>, usize)> {
    let (vault, away) = vault_ones(lib, None)?;
    let mut all = phone_ones(lib, None, library::open(lib))?;
    // A file with an encrypted copy went into both bins. It's one file, so it's there once. But only if it
    // is the same file: another one can have had its name.
    let mut twins: HashMap<i64, Vec<usize>> = HashMap::new();
    all.iter().enumerate().filter(|(_, a)| a.file != 0).for_each(|(i, a)| twins.entry(a.file).or_default().push(i));
    for v in vault {
        let near: Vec<usize> = twins.get(&v.file).into_iter().flatten().copied().filter(|i| !v.older && all[*i].with.is_none()).collect();
        let meta = if near.is_empty() { None } else { v.key.strip_prefix("v:").and_then(|b| sealed(lib, b).ok()).map(|s| s.meta) };
        let twin = near.into_iter().find(|i| meta.as_ref().is_some_and(|m| m.size as i64 == all[*i].size && (m.mtime - all[*i].mtime).abs() < 1000));
        match twin {
            Some(i) => {
                (all[i].at, all[i].until) = (all[i].at.max(v.at), all[i].until.max(v.until));
                all[i].stays |= v.stays;
                all[i].with = Some(v.key);
            }
            None => all.push(v),
        }
    }
    all.extend(kept_ones(lib, None));
    // Everything waits longer after the clock jumped. (What's in Android's own bin goes by Android's clock.)
    if let Some(from) = lib.meta("clock_reset").and_then(|v| v.parse::<i64>().ok()) {
        let hid: HashSet<PathBuf> = lib.db().prepare("select path from hidden").and_then(|mut st| st.query_map([], |r| r.get::<_, String>(0))?.map(|p| p.map(PathBuf::from)).collect()).unwrap_or_default();
        all.iter_mut().filter(|e| !e.android || hid.contains(&e.path)).for_each(|e| e.until = e.until.max(from + KEPT));
    }
    all.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.key.cmp(&b.key)));
    Ok((all, away))
}

/* ---------- looking at one ---------- */

fn gone() -> String {
    "That isn't in the bin any more.".into()
}

/// A picture that's in the bin, as a JPEG no longer than `longest`.
pub fn picture(lib: &Lib, key: &str, longest: u32) -> Res<Vec<u8>> {
    let bytes = if let Some(blob) = key.strip_prefix("v:") {
        let e = vault_ones(lib, Some(blob))?.0.pop().ok_or_else(gone)?;
        let mut s = sealed(lib, blob)?;
        if e.video || crate::scan::kind_of(&s.meta.path) == Some(VIDEO) {
            return Err("Hizou shows videos again once they're restored.".into());
        }
        s.all().map_err(|e| e.to_string())?
    } else if let Some(name) = key.strip_prefix("k:") {
        if kept_ones(lib, Some(name)).pop().ok_or_else(gone)?.video {
            return Err("Hizou shows videos again once they're restored.".into());
        }
        lib.picture(&format!("{}/{name}", edit::OLDER)).ok_or_else(gone)?
    } else {
        let e = phone_ones(lib, Some(key), library::open(lib))?.pop().ok_or_else(gone)?;
        if e.video {
            return Err("Hizou shows videos again once they're restored.".into());
        }
        media::whole(&e.path).ok_or_else(gone)?
    };
    small(&bytes, longest.clamp(64, 4096)).ok_or("This picture can't be shown.".into())
}

fn small(bytes: &[u8], longest: u32) -> Option<Vec<u8>> {
    if let Some(p) = media::by_android(bytes, longest) {
        return Some(p.0);
    }
    let img = media::load_bytes(bytes).ok()?;
    let img = if img.width().max(img.height()) > longest { img.thumbnail(longest, longest) } else { img }.to_rgba8();
    // On white, where it's see-through.
    let on = |c: u8, a: u8| ((c as u32 * a as u32 + 255 * (255 - a as u32)) / 255) as u8;
    let flat = image::RgbImage::from_fn(img.width(), img.height(), |x, y| {
        let p = img.get_pixel(x, y);
        image::Rgb([on(p[0], p[3]), on(p[1], p[3]), on(p[2], p[3])])
    });
    let mut out = std::io::Cursor::new(Vec::new());
    flat.write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 84)).ok()?;
    Some(out.into_inner())
}

/* ---------- putting back, and deleting for good ---------- */

/// What the page picked, as it is in the bin right now. The rest isn't there any more.
fn picked(lib: &Lib, keys: &[String]) -> Res<(Vec<Entry>, usize)> {
    let wanted: HashSet<&str> = keys.iter().map(String::as_str).collect();
    let found: Vec<Entry> = list(lib)?.0.into_iter().filter(|e| wanted.contains(e.key.as_str())).collect();
    let lost = wanted.len() - found.len();
    Ok((found, lost))
}

/// Puts these back where they were. Nothing that's there now is replaced, except that an earlier version
/// takes the place of the newer one, which is kept for 30 days in turn. `back` takes ordinary files out of
/// the phone's bin, each into the folder it's from, and gives the ones that are out.
pub fn restore(lib: &Lib, keys: &[String], back: &dyn Fn(&[(PathBuf, PathBuf)]) -> Vec<PathBuf>) -> Res<Done> {
    let (all, lost) = picked(lib, keys)?;
    let mut sum = Done::default();
    (0..lost).for_each(|_| sum.sorry(gone()));
    let blob = |key: &str| key.strip_prefix("v:").map(str::to_string);
    // Deleted files before earlier versions: each gets its own name back.
    let turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
    // The encrypted copies first. Cut off after that, the file is in the library already.
    let deleted = all.iter().filter(|e| !e.older);
    let blobs: HashSet<String> = deleted.clone().filter_map(|e| blob(&e.key).or_else(|| e.with.as_deref().and_then(blob))).collect();
    out_of_vault(lib, &blobs, &all, &mut sum)?;
    let ours: Vec<&Entry> = deleted.filter(|e| e.android).collect();
    if !ours.is_empty() {
        // Nothing readable comes back into a folder that only Hizou keeps. It's encrypted straight from the
        // phone's bin, unless the library has it again already.
        let (shut, ours): (Vec<&Entry>, Vec<&Entry>) = ours.into_iter().partition(|e| shut_folder(lib, &e.place).is_some());
        for e in shut {
            match into_vault(lib, e) {
                Ok(()) => sum.done += 1,
                Err(why) => sum.sorry(why),
            }
        }
        let out = back(&ours.iter().map(|e| (e.path.clone(), PathBuf::from(&e.place))).collect::<Vec<_>>());
        for e in ours {
            if out.contains(&e.path) && !e.path.exists() {
                sum.done += 1;
            } else if e.with.is_some() {
                // Its encrypted copy is in the library again, so it isn't lost to anyone.
                (sum.done, sum.only) = (sum.done + 1, sum.only + 1);
            } else if !e.path.exists() {
                sum.sorry(format!("{} is out of the bin, but your phone didn't put it in its folder. Look for it in your phone's gallery.", e.name));
            } else {
                let full = secure::free(Path::new(&e.place)).zip(secure::stamp(&e.path)).is_some_and(|(room, s)| room < s.0 + (64 << 20));
                sum.sorry(if full { no_room(&e.name) } else { format!("{} couldn't be put back, so it stays in the bin.", e.name) });
            }
        }
    }
    drop(turn);
    let mut beside: HashSet<String> = HashSet::new();
    let mut swapped = HashSet::new();
    // (They're newest first. Of several versions of one picture, only that one takes its place.)
    for e in all.iter().filter(|e| e.older) {
        if e.here && !e.video {
            if !swapped.insert(e.file) {
                sum.sorry(format!("There are several versions of {}, so only the newest came back.", e.name));
                continue;
            }
            match swap(lib, e) {
                Ok(()) => sum.done += 1,
                Err(why) => sum.sorry(why),
            }
        } else if let Some(b) = blob(&e.key) {
            beside.insert(b);
        } else {
            match write_back(lib, e) {
                Ok(()) => sum.done += 1,
                Err(why) => sum.sorry(why),
            }
        }
    }
    let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
    out_of_vault(lib, &beside, &all, &mut sum)?;
    crate::safe::keep(lib);
    Ok(sum)
}

/// Brings encrypted copies back into the library, and counts them.
fn out_of_vault(lib: &Lib, blobs: &HashSet<String>, all: &[Entry], sum: &mut Done) -> Res<()> {
    if blobs.is_empty() {
        return Ok(());
    }
    secure::undelete(lib, Some(blobs))?;
    let left: HashSet<String> = vault_ones(lib, None)?.0.into_iter().filter_map(|e| e.key.strip_prefix("v:").map(str::to_string)).collect();
    // (Those that go with an ordinary file are counted with it.)
    for b in blobs.iter().filter(|b| !all.iter().any(|e| e.with.as_deref().and_then(|w| w.strip_prefix("v:")) == Some(b.as_str()))) {
        if left.contains(b) {
            sum.sorry("The encrypted file can't be opened, so it stays in the bin.");
            continue;
        }
        sum.done += 1;
        let older = all.iter().any(|e| e.older && e.key.strip_prefix("v:") == Some(b.as_str()));
        let copy = "select exists(select 1 from files f join folders d on d.id=f.folder_id join roots r on r.id=d.root_id where f.blob=?1 and f.original=0 and (r.guard=1 or (?2 and r.guard=0)))";
        let alone = lib.db().query_row(copy, params![b, older], |r| r.get::<_, bool>(0)).map_err(err)? as usize;
        *(if older { &mut sum.sealed } else { &mut sum.only }) += alone;
    }
    Ok(())
}

/// If only Hizou keeps what's in this folder: the library folder it's in.
fn shut_folder(lib: &Lib, place: &str) -> Option<String> {
    lib.db().query_row("select r.path from folders d join roots r on r.id=d.root_id where d.path=?1 and r.guard=?2", params![place, secure::ONLY], |r| r.get(0)).ok()
}

/// An ordinary file from the phone's bin, back into a folder that only Hizou keeps.
fn into_vault(lib: &Lib, e: &Entry) -> Res<()> {
    let root = shut_folder(lib, &e.place).ok_or_else(gone)?;
    let live: bool = e.file != 0 && lib.db().query_row("select exists(select 1 from files where id=?1 and missing=0 and blob is not null)", [e.file], |r| r.get(0)).map_err(err)?;
    // Its encrypted copy is back already. The ordinary one stays in the phone's bin, and goes with that.
    if live && secure::same_as(lib, e.file, &e.path) {
        return Ok(());
    }
    let was = secure::stamp(&e.path);
    secure::seal_from(lib, &e.path, &Path::new(&e.place).join(&e.name), &root)?;
    // It was read back and is whole, so it's here now and not in the bin any more.
    if was.is_some() && secure::stamp(&e.path) == was {
        let _ = std::fs::remove_file(&e.path);
        #[cfg(mobile)]
        crate::phone::own::written(Some(&e.path), true);
    }
    Ok(())
}

/// An earlier version takes the newer one's place (edit.rs). Once it's there, whole, its copy in the bin
/// isn't needed any more.
fn swap(lib: &Lib, e: &Entry) -> Res<()> {
    let old = edit::older_bytes(lib, e.file, &e.key)?.0;
    edit::bring_back(lib, e.file, &e.key)?;
    if let Some(b) = e.key.strip_prefix("v:") {
        let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
        if edit::source(lib, e.file).is_ok_and(|now| now == old) {
            secure::empty_these(lib, &HashSet::from([b.to_string()]))?;
        }
    }
    Ok(())
}

/// The file that this is an earlier version of is gone, so it comes back as a file of its own.
fn write_back(lib: &Lib, e: &Entry) -> Res<()> {
    let name = e.key.strip_prefix("k:").ok_or_else(gone)?;
    if e.video {
        return write_video_back(lib, e, name);
    }
    let bytes = lib.picture(&format!("{}/{name}", edit::OLDER)).ok_or_else(gone)?;
    let when = edit::kept_dates(lib, name);
    let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(root) = shut_folder(lib, &e.place) {
        secure::seal_new(lib, &Path::new(&e.place).join(&e.name), &root, &bytes, when)?;
        kept_files(lib, name).iter().for_each(|p| drop(std::fs::remove_file(p)));
        return Ok(());
    }
    let to = room_for(lib, e)?;
    let tmp = vault::unfinished(&to)?;
    lib.set_meta("editing", Some(&e.place))?;
    let made = (|| {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(&bytes)?;
        when.give(&f);
        f.sync_all()?;
        drop(f);
        vault::move_new(&tmp, &to)
    })();
    if let Err(why) = made {
        let _ = std::fs::remove_file(&tmp);
        let _ = lib.set_meta("editing", None);
        return Err(format!("Couldn't write {}: {why}", to.display()));
    }
    let _ = lib.set_meta("editing", None);
    if std::fs::read(&to).ok().as_deref() != Some(&bytes[..]) {
        return Err(format!("{} didn't come back whole, so the one in the bin stays.", e.name));
    }
    kept_files(lib, name).iter().for_each(|p| drop(std::fs::remove_file(p)));
    #[cfg(mobile)]
    crate::phone::own::written(Some(&to), true);
    Ok(())
}

/// Where it goes: under its own name, or another one if that's taken.
fn room_for(lib: &Lib, e: &Entry) -> Res<PathBuf> {
    let dir = Path::new(&e.place);
    if !dir.is_dir() {
        return Err(format!("The folder {} isn't there.", e.place));
    }
    let to = dir.join(&e.name);
    let db = lib.db();
    let taken: bool = db.query_row("select exists(select 1 from files f join folders d on d.id=f.folder_id where d.path=?1 and f.name=?2 and f.missing=0)", [&e.place, &e.name], |r| r.get(0)).map_err(err)?;
    if std::fs::symlink_metadata(&to).is_err() && !taken {
        return Ok(to);
    }
    let folder: i64 = db.query_row("select id from folders where path=?1", [&e.place], |r| r.get(0)).map_err(err)?;
    Ok(dir.join(crate::scan::another_name(&db, folder, &e.place, &e.name)?))
}

/// A video as it was before it was cut comes back beside the newer one, as a file of its own. They can be
/// far too big to read whole, so it's moved, or copied and compared.
fn write_video_back(lib: &Lib, e: &Entry, name: &str) -> Res<()> {
    let from = lib.media(&format!("{}/{name}", edit::OLDER));
    if !from.is_file() {
        return Err(gone());
    }
    let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(root) = shut_folder(lib, &e.place) {
        secure::seal_from(lib, &from, &Path::new(&e.place).join(&e.name), &root)?;
        return std::fs::remove_file(&from).map_err(|e| e.to_string());
    }
    let to = room_for(lib, e)?;
    if vault::move_new(&from, &to).is_err() {
        // Another drive.
        let size = from.metadata().map_err(|e| e.to_string())?.len();
        if secure::free(Path::new(&e.place)).is_some_and(|n| n < size + (64 << 20)) {
            return Err(format!("There isn't enough room for {}, so it stays in the bin.", e.name));
        }
        let tmp = vault::unfinished(&to)?;
        let _writing = crate::clip::Writing::to(lib, Path::new(&e.place))?;
        let made = crate::clip::copy_proven(&from, &tmp, &mut |_| true).and_then(|_| {
            edit::kept_dates(lib, name).give_to(&tmp);
            vault::move_new(&tmp, &to).map_err(|why| format!("Couldn't write {}: {why}", to.display()))
        });
        let _ = std::fs::remove_file(&tmp);
        made?;
        let _ = std::fs::remove_file(&from);
    }
    #[cfg(mobile)]
    crate::phone::own::written(Some(&to), true);
    Ok(())
}

/// Is what the page still shows really not there any more? Not if its drive is only away, or it's hidden.
fn really_gone(lib: &Lib, key: &str) -> bool {
    let Some((kind, rest)) = key.split_once(':') else { return true };
    match kind {
        "v" => !lib.db().query_row("select exists(select 1 from vault_trash where blob=?1 and at>0)", [rest], |r| r.get(0)).unwrap_or(true),
        "k" => !edit::kept(lib).iter().any(|k| k.0 == rest),
        _ => {
            let Some((folder, name)) = rest.split_once('/').filter(|r| hidden(r.1).is_some() && !r.1.contains(['/', '\\'])) else { return true };
            let dir: Option<String> = lib.db().query_row("select path from folders where id=?1", [folder], |r| r.get(0)).ok();
            dir.is_none_or(|d| {
                let there = |p: PathBuf| std::fs::symlink_metadata(p.join(name)).is_ok();
                std::fs::read_dir(&d).is_ok() && !there(PathBuf::from(&d)) && !aside(Path::new(&d)).is_some_and(there)
            })
        }
    }
}

/// Deletes these for good.
pub fn delete_now(lib: &Lib, keys: &[String]) -> Res<Done> {
    let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
    let (all, lost) = picked(lib, keys)?;
    let mut sum = Done::default();
    if lost > 0 {
        // Not there any more is what was asked for. But it has to be certain.
        let found: HashSet<&str> = all.iter().map(|e| e.key.as_str()).collect();
        let keys: HashSet<&str> = keys.iter().map(String::as_str).filter(|k| !found.contains(k)).collect();
        for k in keys {
            if really_gone(lib, k) { sum.done += 1 } else { sum.sorry("Hizou can't reach that file right now, so it's still there.") }
        }
    }
    let mut blobs = HashSet::new();
    for e in &all {
        if let Some(b) = e.key.strip_prefix("v:") {
            blobs.insert(b.to_string());
        } else if let Some(name) = e.key.strip_prefix("k:") {
            let at = kept_files(lib, name);
            at.iter().for_each(|p| drop(std::fs::remove_file(p)));
            if at.iter().any(|p| p.exists()) { sum.sorry(format!("{} couldn't be deleted.", e.name)) } else { sum.done += 1 }
        } else {
            let at = &e.path;
            // Its encrypted copy goes along only if it's this very file.
            let with = e.with.as_deref().and_then(|w| w.strip_prefix("v:")).filter(|b| sealed(lib, b).is_ok_and(|s| vault::open_held(at).ok().and_then(|mut f| vault::sha256(&mut f, &mut |_| true).ok()) == Some(s.meta.sha256)));
            if std::fs::remove_file(at).is_err() && at.exists() {
                sum.sorry(format!("{} couldn't be deleted.", e.name));
                continue;
            }
            #[cfg(mobile)]
            crate::phone::own::written(Some(at), false);
            match with {
                Some(b) => drop(blobs.insert(b.to_string())),
                None => sum.done += 1,
            }
        }
    }
    #[cfg(mobile)]
    crate::phone::own::written(None, true);
    if !blobs.is_empty() {
        let n = secure::empty_these(lib, &blobs)?;
        sum.done += n;
        (n..blobs.len()).for_each(|_| sum.sorry("The encrypted file can't be reached, or is in use again."));
    }
    Ok(sum)
}

/* ---------- deleting, on the phone ---------- */

/// Puts files in the bin: encrypted ones in Hizou's own, ordinary ones in the phone's. `to_bin` does that,
/// and gives the ones it took; each comes with the size and time it had, and one that changed since stays.
/// `gone` says whether a file is really gone, and not only its storage.
#[cfg_attr(desktop, allow(dead_code))]
pub fn delete(lib: &Lib, files: &[i64], to_bin: &dyn Fn(&[PathBuf], &[(u64, i64)]) -> Vec<PathBuf>, gone: &dyn Fn(&Path) -> bool, say: &dyn Fn(usize, usize)) -> Res<Done> {
    lib.expires_before(); // keeps an eye on the clock
    let mut sum = Done::default();
    let mut seen = HashSet::new();
    let files: Vec<i64> = files.iter().copied().filter(|f| seen.insert(*f)).collect();
    // A few at a time, so that being cut off leaves nothing half done but those.
    for (n, some) in files.chunks(25).enumerate() {
        say(n * 25, files.len());
        let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
        let (mut plain, mut away): (Vec<(i64, PathBuf, (u64, i64))>, Vec<i64>) = Default::default();
        for f in some {
            match may_delete(lib, *f).and_then(|known| Ok((known, library::reach(lib, *f)?))) {
                // It would come back, with its encrypted copy in the bin.
                Ok((known, (p, Some(_)))) if known.2 && !library::emptied(lib, *f) => sum.sorry(format!("{} isn't where it was. Its card may be out, or it was moved. Let Hizou look again first.", p.display())),
                Ok((_, (_, Some(_)))) => away.push(*f),
                Ok((known, (p, None))) => match std::fs::symlink_metadata(&p).ok().filter(|m| m.is_file()).and_then(|_| secure::stamp(&p)) {
                    // Not the file that was on the screen.
                    Some(was) if was.0 as i64 != known.0 || crate::scan::touched(was.1, known.1) => sum.sorry(format!("{} has changed since Hizou last looked, so it stays.", p.display())),
                    Some(was) => plain.push((*f, p, was)),
                    None => sum.sorry(format!("{} isn't there any more.", p.display())),
                },
                Err(why) => sum.sorry(why),
            }
        }
        if !plain.is_empty() {
            let (paths, was): (Vec<_>, Vec<_>) = plain.iter().map(|p| (p.1.clone(), p.2)).unzip();
            let kept = to_bin(&paths, &was);
            for (f, p, _) in plain {
                if !gone(&p) {
                    // (In the bin a file's name is longer, and 255 bytes is all a phone takes.)
                    let long = p.file_name().is_some_and(|n| n.len() > 230);
                    sum.sorry(format!("{} couldn't be put in the bin, so it's still there.{}", p.display(), if long { " Its name is too long." } else { "" }));
                    continue;
                }
                if !kept.contains(&p) {
                    sum.why.get_or_insert(format!("{} is gone, but the bin doesn't have it.", p.display()));
                }
                away.push(f);
            }
        }
        let mut db = lib.db();
        let tx = db.transaction().map_err(err)?;
        for f in &away {
            secure::retire(&tx, *f, false)?;
            tx.execute("update files set missing=1 where id=?1", [f]).map_err(err)?;
        }
        crate::scan::use_copies(&tx, &[])?;
        tx.commit().map_err(err)?;
        sum.done += away.len();
    }
    crate::safe::keep(lib);
    Ok(sum)
}

/// Not what the PC has, and nothing private while that's locked. Gives the size and date the library knows,
/// and whether there should be an ordinary file.
#[cfg_attr(desktop, allow(dead_code))]
fn may_delete(lib: &Lib, file: i64) -> Res<(i64, i64, bool)> {
    let sql = format!("select r.private,{},f.blob,f.size,f.mtime,f.original from files f join folders d on d.id=f.folder_id join roots r on r.id=d.root_id where f.id=?1 and f.missing=0", db::pc_root("r"));
    let (private, pc, blob, size, mtime, original): (bool, bool, Option<String>, i64, i64, bool) = lib.db().query_row(&sql, [file], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))).map_err(|_| "That file isn't in the library any more.")?;
    if pc || blob.is_some_and(|b| db::from_pc(&b)) {
        return Err(secure::READ_ONLY.into());
    }
    if private && !library::open(lib) {
        return Err("Unlock your private folders first.".into());
    }
    Ok((size, mtime, original))
}

/* ---------- what the page asks for ---------- */

#[tauri::command(async)]
pub fn bin_list(lib: State<Lib>) -> Res<serde_json::Value> {
    let (all, away) = list(&lib)?;
    Ok(serde_json::json!({ "all": all, "away": away }))
}

#[tauri::command(async)]
pub fn bin_picture(lib: State<Lib>, key: String, longest: u32) -> Res<tauri::ipc::Response> {
    picture(&lib, &key, longest).map(tauri::ipc::Response::new)
}

#[tauri::command(async)]
pub fn bin_restore(app: tauri::AppHandle, lib: State<Lib>, keys: Vec<String>) -> Res<Done> {
    idle()?;
    // A big video may have to be copied. No other job begins meanwhile, and Android lets this one finish.
    #[cfg(mobile)]
    let back = |p: &[(PathBuf, PathBuf)]| {
        let Ok(_quiet) = secure::Quiet::take() else { return Vec::new() };
        crate::phone::own::hold(&app);
        crate::phone::own::from_bin(&lib, p)
    };
    #[cfg(not(mobile))]
    let _ = app;
    #[cfg(not(mobile))]
    let back = |_: &[(PathBuf, PathBuf)]| Vec::new();
    restore(&lib, &keys, &back)
}

#[tauri::command(async)]
pub fn bin_delete(lib: State<Lib>, keys: Vec<String>) -> Res<Done> {
    let _quiet = secure::Quiet::take()?;
    delete_now(&lib, &keys)
}

fn idle() -> Res<()> {
    if secure::running() { Err(secure::BUSY.into()) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secure::{Go, COPY, ONLY};
    use crate::vault::KeyFile;
    use std::sync::atomic::Ordering;
    use std::sync::Arc;

    const QUIET: Go = Go { say: &|_, _| {}, stop: &|| false };

    fn png(shade: u8, w: u32) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(w, 20, image::Rgb([shade, 100, 200]))).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    struct Set {
        base: PathBuf,
        lib: Lib,
        pics: PathBuf,
    }

    /// Two pictures and a video, one of them favorited.
    fn set(name: &str) -> Set {
        let base = std::env::temp_dir().join(format!("hizou-trash-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let pics = base.join("pics");
        std::fs::create_dir_all(pics.join("deep")).unwrap();
        std::fs::write(pics.join("sea.png"), png(10, 30)).unwrap();
        std::fs::write(pics.join("deep").join("hill.png"), png(20, 31)).unwrap();
        std::fs::write(pics.join("clip.mp4"), vec![1u8; 200_000]).unwrap();
        let lib = Lib::open(&base.join("data")).unwrap();
        lib.db().execute("insert into roots(path) values(?1)", [pics.to_string_lossy()]).unwrap();
        scan(&lib);
        lib.db().execute_batch(&format!("update items set media={}|1, favorite=1;", crate::db::TRIED)).unwrap();
        Set { base, lib, pics }
    }
    fn scan(lib: &Lib) -> crate::scan::Summary {
        crate::scan::run(lib, &|_, _, _| {}).unwrap()
    }
    fn id(lib: &Lib, name: &str) -> i64 {
        lib.db().query_row("select id from files where name=?1", [name], |r| r.get(0)).unwrap()
    }
    fn n(lib: &Lib, sql: &str) -> i64 {
        lib.db().query_row(sql, [], |r| r.get(0)).unwrap()
    }
    fn on(s: &Set, guard: i64) {
        let (file, keys) = KeyFile::create("a good password", "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01").unwrap();
        secure::encrypt_library(&s.lib, &file, Arc::new(keys)).unwrap();
        secure::tidy(&s.lib, &|_, _, _| {}, &|| false).unwrap();
        secure::use_dir(&s.lib, &s.base.join("vault")).unwrap();
        s.lib.db().execute("update roots set guard=?1", [guard]).unwrap();
        assert_eq!(secure::encrypt(&s.lib, &QUIET).unwrap().done, 3);
        if guard == ONLY {
            assert_eq!(secure::remove_originals(&s.lib, 0, true, &QUIET).unwrap().done, 3);
        }
    }
    /// What the phone's bin does, as on Android 9.
    fn to_bin(lib: &Lib, paths: &[PathBuf], was: &[(u64, i64)]) -> Vec<PathBuf> {
        paths.iter().zip(was).filter(|(p, w)| hide(lib, p, **w).is_some()).map(|p| p.0.clone()).collect()
    }
    fn from_bin(paths: &[(PathBuf, PathBuf)]) -> Vec<PathBuf> {
        paths.iter().filter(|p| unhide(&p.0, &p.1).is_some()).map(|p| p.0.clone()).collect()
    }
    fn del(s: &Set, files: &[i64]) -> Done {
        delete(&s.lib, files, &|p, w| to_bin(&s.lib, p, w), &|p| !p.exists(), &|_, _| {}).unwrap()
    }
    fn all(s: &Set) -> Vec<Entry> {
        list(&s.lib).unwrap().0
    }
    fn keys(e: &[Entry]) -> Vec<String> {
        e.iter().map(|e| e.key.clone()).collect()
    }
    fn fine(n: usize) -> Done {
        Done { done: n, ..Default::default() }
    }
    fn blobs(dir: &Path) -> usize {
        std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| if e.path().is_dir() { blobs(&e.path()) } else { e.path().extension().is_some_and(|x| x == "hzv") as usize }).sum()
    }
    fn done(s: Set) {
        drop(s.lib);
        let _ = std::fs::remove_dir_all(s.base);
    }

    #[test]
    fn a_deleted_file_comes_back_as_it_was() {
        let s = set("plain");
        let (sea, hill, clip) = (id(&s.lib, "sea.png"), id(&s.lib, "hill.png"), id(&s.lib, "clip.mp4"));
        let before = std::fs::read(s.pics.join("sea.png")).unwrap();
        // Picked twice by mistake: still once.
        assert_eq!(del(&s, &[sea, hill, clip, sea]), fine(3));
        assert!(!s.pics.join("sea.png").exists());
        assert_eq!(n(&s.lib, "select count(*) from files where missing=1"), 3);
        // Looking through the folders doesn't find them.
        assert_eq!(scan(&s.lib), crate::scan::Summary::default());
        let bin = all(&s);
        assert_eq!(bin.len(), 3);
        let e = bin.iter().find(|e| e.name == "sea.png").unwrap();
        assert!(e.android && e.cover && !e.older && !e.video && e.file == sea && e.place == s.pics.to_string_lossy());
        assert!((e.until - now() - KEPT).abs() < 5000 && (e.at - now()).abs() < 5000);
        assert!(bin.iter().any(|e| e.name == "clip.mp4" && e.video));
        // It can be looked at, small.
        let small = image::load_from_memory(&picture(&s.lib, &e.key, 64).unwrap()).unwrap();
        assert_eq!((small.width(), small.height()), (30, 20));
        assert!(picture(&s.lib, &bin.iter().find(|e| e.video).unwrap().key, 64).is_err());

        assert_eq!(restore(&s.lib, &[e.key.clone()], &from_bin).unwrap(), fine(1));
        assert_eq!(std::fs::read(s.pics.join("sea.png")).unwrap(), before);
        assert_eq!(scan(&s.lib).back, 1);
        // The same entry, with its favorite.
        assert_eq!(n(&s.lib, &format!("select i.favorite from files f join items i on i.id=f.item_id where f.id={sea} and f.missing=0")), 1);
        assert_eq!(n(&s.lib, "select count(*) from files"), 3);
        assert_eq!(all(&s).len(), 2);
        // For good, and only that one.
        let hill_key = all(&s).into_iter().find(|e| e.name == "hill.png").unwrap().key;
        assert_eq!(delete_now(&s.lib, &[hill_key.clone()]).unwrap(), fine(1));
        assert_eq!(keys(&all(&s)).len(), 1);
        assert!(s.pics.join("sea.png").exists() && std::fs::read_dir(s.pics.join("deep")).unwrap().count() == 0);
        // Again: it's gone, which is what was asked for. But it can't come back.
        assert_eq!(delete_now(&s.lib, &[hill_key.clone()]).unwrap(), fine(1));
        assert_eq!(restore(&s.lib, &[hill_key], &from_bin).unwrap().failed, 1);
        done(s);
    }

    #[test]
    fn nothing_is_replaced_when_it_comes_back() {
        let s = set("taken");
        let sea = id(&s.lib, "sea.png");
        let before = std::fs::read(s.pics.join("sea.png")).unwrap();
        del(&s, &[sea]);
        std::fs::write(s.pics.join("sea.png"), png(99, 50)).unwrap();
        scan(&s.lib);
        // Another picture has its name now. The deleted one is listed all the same, without that one's cover.
        let e = all(&s).remove(0);
        assert!(!e.cover && e.file == 0);
        assert_eq!(restore(&s.lib, &[e.key], &from_bin).unwrap(), fine(1));
        assert_eq!(std::fs::read(s.pics.join("sea.png")).unwrap(), png(99, 50));
        assert_eq!(std::fs::read(s.pics.join("sea (2).png")).unwrap(), before);
        scan(&s.lib);
        assert_eq!(n(&s.lib, "select count(*) from files where missing=0"), 4);
        done(s);
    }

    #[test]
    fn a_file_that_changed_meanwhile_stays() {
        let s = set("changed");
        let sea = id(&s.lib, "sea.png");
        let at = s.pics.join("sea.png");
        let d = delete(&s.lib, &[sea], &|p, w| { std::fs::write(&at, png(1, 70)).unwrap(); to_bin(&s.lib, p, w) }, &|p| !p.exists(), &|_, _| {}).unwrap();
        assert_eq!((d.done, d.failed), (0, 1));
        assert!(at.exists() && all(&s).is_empty());
        assert_eq!(n(&s.lib, "select count(*) from files where missing=1"), 0);
        // And one the phone won't take.
        let d = delete(&s.lib, &[sea], &|_, _| Vec::new(), &|p| !p.exists(), &|_, _| {}).unwrap();
        assert_eq!((d.done, d.failed), (0, 1));
        assert!(at.exists() && n(&s.lib, "select count(*) from files where missing=1") == 0);
        done(s);
    }

    #[test]
    fn cut_off_anywhere_nothing_is_lost() {
        for guard in [0, COPY] {
            let s = set(&format!("cut{guard}"));
            if guard > 0 {
                on(&s, guard);
            }
            let sea = id(&s.lib, "sea.png");
            let before = std::fs::read(s.pics.join("sea.png")).unwrap();
            // Into the phone's bin, and then the power went: the library hasn't been told.
            let hidden_ = hide(&s.lib, &s.pics.join("sea.png"), secure::stamp(&s.pics.join("sea.png")).unwrap()).unwrap();
            scan(&s.lib);
            if guard == 0 {
                let e = all(&s);
                assert_eq!((e.len(), e[0].file), (1, sea));
                restore(&s.lib, &keys(&e), &from_bin).unwrap();
            } else {
                // Its encrypted copy is still in the library, so nothing was deleted.
                assert_eq!(edit::source(&s.lib, sea).unwrap(), before);
                unhide(&hidden_, &s.pics).unwrap();
            }
            scan(&s.lib);
            assert_eq!(std::fs::read(s.pics.join("sea.png")).unwrap(), before);
            assert_eq!(n(&s.lib, &format!("select count(*) from files where id={sea} and missing=0 and original=1")), 1);
            // Coming back, the power goes before the phone gives its file.
            del(&s, &[sea]);
            let e = all(&s);
            assert_eq!(e.len(), 1, "one file, one entry");
            let d = restore(&s.lib, &keys(&e), &|_| Vec::new()).unwrap();
            if guard == 0 {
                assert_eq!((d.done, d.failed, all(&s).len()), (0, 1, 1));
            } else {
                assert_eq!((d.done, d.failed, d.only), (1, 0, 1));
                assert_eq!(edit::source(&s.lib, sea).unwrap(), before);
            }
            assert!(std::fs::read_dir(&s.pics).unwrap().flatten().any(|e| e.file_name().to_string_lossy().ends_with("-sea.png")));
            done(s);
        }
    }

    /// Samsung's bin doesn't give "sea (1).png" back, and doesn't let it be moved. Then it's copied.
    #[test]
    fn what_the_phone_doesnt_give_back_is_copied() {
        let s = set("copied-out");
        let one = s.pics.join("sea (1).png");
        std::fs::write(&one, png(7, 90)).unwrap();
        std::fs::File::options().write(true).open(&one).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_millis(1_700_000_123_000)).unwrap();
        scan(&s.lib);
        let (num, before, was) = (id(&s.lib, "sea (1).png"), std::fs::read(&one).unwrap(), secure::stamp(&one).unwrap());
        let copied = |p: &[(PathBuf, PathBuf)]| p.iter().filter(|p| copy_out(&s.lib, &p.0, &p.1).is_ok()).map(|p| p.0.clone()).collect::<Vec<_>>();
        assert_eq!(del(&s, &[num]).done, 1);
        assert!(!one.exists());
        assert_eq!(restore(&s.lib, &keys(&all(&s)), &copied).unwrap(), fine(1));
        scan(&s.lib);
        assert_eq!((std::fs::read(&one).unwrap(), secure::stamp(&one).unwrap(), all(&s).len()), (before.clone(), was, 0));
        assert_eq!(n(&s.lib, &format!("select count(*) from files where id={num} and missing=0")), 1, "the same entry");
        // Cut off before the one in the bin went: both are there, and no second one is made.
        del(&s, &[num]);
        let hid = all(&s)[0].path.clone();
        std::fs::write(&one, &before).unwrap();
        std::fs::File::options().write(true).open(&one).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_millis(1_700_000_123_000)).unwrap();
        assert_eq!(copy_out(&s.lib, &hid, &s.pics).unwrap(), one);
        assert!(!hid.exists() && std::fs::read(&one).unwrap() == before);
        // Something else has its name by now: that stays.
        scan(&s.lib);
        del(&s, &[num]);
        let hid = all(&s)[0].path.clone();
        std::fs::write(&one, b"another one").unwrap();
        let to = copy_out(&s.lib, &hid, &s.pics).unwrap();
        assert!(to != one && std::fs::read(&one).unwrap() == b"another one" && std::fs::read(&to).unwrap() == before && !hid.exists());
        // Nothing unfinished is left, and what isn't in the bin isn't touched.
        assert!(copy_out(&s.lib, &to, &s.pics).is_err() && to.exists());
        assert!(!std::fs::read_dir(&s.pics).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains(".partial")));
        done(s);
    }

    /// Another program takes the copy away just before it gets its name, and another file has that name.
    #[test]
    fn another_file_is_never_taken_for_the_copy() {
        let s = set("copy-vanishes");
        let when = std::time::UNIX_EPOCH + std::time::Duration::from_millis(1_700_000_123_000);
        let (hid, taken) = (s.pics.join(".trashed-1900000000-sea (1).png"), s.pics.join("sea (1).png"));
        let end = std::sync::atomic::AtomicBool::new(false);
        let failed = std::thread::scope(|x| {
            for _ in 0..3 {
                x.spawn(|| while !end.load(Ordering::Relaxed) {
                    for e in std::fs::read_dir(&s.pics).into_iter().flatten().flatten() {
                        if e.file_name().to_string_lossy().starts_with(".hizou-") && secure::stamp(&e.path()).is_some_and(|s| s.1 == 1_700_000_123_000) {
                            let _ = std::fs::remove_file(e.path());
                        }
                    }
                });
            }
            let mut failed = 0;
            let mut lost = Vec::new();
            for i in 0..150 {
                std::fs::write(&hid, b"the only one of this picture").unwrap();
                std::fs::File::options().write(true).open(&hid).unwrap().set_modified(when).unwrap();
                std::fs::write(&taken, b"another one").unwrap();
                let r = copy_out(&s.lib, &hid, &s.pics);
                failed += r.is_err() as usize;
                let there = std::fs::read_dir(&s.pics).unwrap().flatten().any(|e| std::fs::read(e.path()).is_ok_and(|b| b == b"the only one of this picture"));
                if !there || std::fs::read(&taken).ok().as_deref() != Some(b"another one") {
                    lost.push((i, format!("{r:?}")));
                }
                for n in 2..5 {
                    let _ = std::fs::remove_file(s.pics.join(format!("sea (1) ({n}).png")));
                }
            }
            end.store(true, Ordering::Relaxed);
            assert!(lost.is_empty(), "{lost:?}");
            failed
        });
        assert!(failed > 0, "it never happened, so this showed nothing");
        done(s);
    }

    /// Cut off before the one in the bin went, where its name was taken: the next try makes no second copy. And a
    /// file that only has the same size and time isn't the same one.
    #[test]
    fn copied_out_twice_there_is_one() {
        let s = set("copied-twice");
        let (sea, at) = (id(&s.lib, "sea.png"), s.pics.join("sea.png"));
        let before = std::fs::read(&at).unwrap();
        del(&s, &[sea]);
        let hid = all(&s)[0].path.clone();
        let when = hid.metadata().unwrap().modified().unwrap();
        let put = |p: &Path, b: &[u8]| {
            std::fs::write(p, b).unwrap();
            std::fs::File::options().write(true).open(p).unwrap().set_modified(when).unwrap();
        };
        let other: Vec<u8> = before.iter().map(|b| !b).collect();
        put(&at, &other);
        for _ in 0..3 {
            assert_eq!(copy_out(&s.lib, &hid, &s.pics).unwrap(), s.pics.join("sea (2).png"));
            assert!(!hid.exists());
            put(&hid, &before);
        }
        assert!(std::fs::read(&at).unwrap() == other && std::fs::read(s.pics.join("sea (2).png")).unwrap() == before);
        assert!(!s.pics.join("sea (3).png").exists());
        done(s);
    }

    /// Only Hizou keeps what's in that folder by now.
    #[test]
    fn nothing_is_copied_into_a_folder_only_hizou_keeps() {
        let s = set("copied-shut");
        let sea = id(&s.lib, "sea.png");
        del(&s, &[sea]);
        let hid = all(&s)[0].path.clone();
        s.lib.db().execute("update roots set guard=?1", [ONLY]).unwrap();
        assert!(copy_out(&s.lib, &hid, &s.pics).is_err());
        assert!(hid.exists() && !s.pics.join("sea.png").exists());
        done(s);
    }

    /// The one in the bin can't be deleted: then it's still there, and not in two places.
    #[cfg(windows)]
    #[test]
    fn what_cant_leave_the_bin_stays_there_whole() {
        use std::os::windows::fs::OpenOptionsExt;
        let s = set("copied-held");
        let (sea, at) = (id(&s.lib, "sea.png"), s.pics.join("sea.png"));
        let before = std::fs::read(&at).unwrap();
        del(&s, &[sea]);
        let hid = all(&s)[0].path.clone();
        let held = std::fs::File::options().read(true).share_mode(3).open(&hid).unwrap();
        assert!(copy_out(&s.lib, &hid, &s.pics).is_err());
        assert!(!at.exists() && std::fs::read(&hid).unwrap() == before);
        drop(held);
        assert_eq!(copy_out(&s.lib, &hid, &s.pics).unwrap(), at);
        done(s);
    }

    #[test]
    fn a_file_with_an_encrypted_copy_comes_back_with_it() {
        let s = set("copy");
        on(&s, COPY);
        let sea = id(&s.lib, "sea.png");
        assert_eq!(del(&s, &[sea]), fine(1));
        let e = all(&s);
        assert_eq!(e.len(), 1);
        assert!(e[0].android && e[0].with.is_some());
        assert_eq!(restore(&s.lib, &keys(&e), &from_bin).unwrap(), fine(1));
        scan(&s.lib);
        assert_eq!(n(&s.lib, &format!("select count(*) from files where id={sea} and missing=0 and original=1 and blob is not null")), 1);
        assert!(all(&s).is_empty());
        assert!(secure::same_as(&s.lib, sea, &s.pics.join("sea.png")));
        // For good takes both.
        del(&s, &[sea]);
        assert_eq!(blobs(&s.base.join("vault")), 3);
        assert_eq!(delete_now(&s.lib, &keys(&all(&s))).unwrap(), fine(1));
        assert_eq!(blobs(&s.base.join("vault")), 2);
        assert!(all(&s).is_empty() && !s.pics.join("sea.png").exists());
        assert_eq!(secure::check_all(&s.lib, &QUIET).unwrap().failed, 0);
        done(s);
    }

    #[test]
    fn what_only_hizou_has_goes_one_at_a_time() {
        let s = set("only");
        on(&s, ONLY);
        let (sea, hill) = (id(&s.lib, "sea.png"), id(&s.lib, "hill.png"));
        let before = edit::source(&s.lib, sea).unwrap();
        // An original that went into the phone's bin when its folder was encrypted wasn't deleted.
        std::fs::create_dir_all(&s.pics).unwrap();
        let p = s.pics.join(format!("{HIDDEN}{}-sea.png", now() / 1000 + 500));
        std::fs::write(&p, &before).unwrap();
        let when = n(&s.lib, "select mtime from files where name='sea.png'") as u64;
        std::fs::File::options().write(true).open(&p).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_millis(when)).unwrap();
        assert!(all(&s).is_empty());
        std::fs::remove_file(std::fs::read_dir(&s.pics).unwrap().flatten().find(|e| e.file_name().to_string_lossy().starts_with(HIDDEN)).unwrap().path()).unwrap();

        assert_eq!(del(&s, &[sea, hill]), fine(2));
        assert!(edit::source(&s.lib, sea).is_err());
        let bin = all(&s);
        assert_eq!(bin.len(), 2);
        assert!(bin.iter().all(|e| !e.android && e.cover && !e.older));
        let key = |id: i64| bin.iter().find(|e| e.file == id).unwrap().key.clone();
        assert!(picture(&s.lib, &key(sea), 64).is_ok());
        assert_eq!(restore(&s.lib, &[key(sea)], &from_bin).unwrap(), fine(1));
        assert_eq!(edit::source(&s.lib, sea).unwrap(), before);
        assert_eq!(keys(&all(&s)), [key(hill)]);
        // One that's in the library can't be deleted through the bin.
        delete_now(&s.lib, &[key(sea)]).unwrap();
        assert_eq!(edit::source(&s.lib, sea).unwrap(), before);
        assert_eq!(delete_now(&s.lib, &[key(hill)]).unwrap(), fine(1));
        assert_eq!((blobs(&s.base.join("vault")), all(&s).len()), (2, 0));
        // The drive with the vault is away: it says so, and nothing is forgotten.
        del(&s, &[sea]);
        let k = key(sea);
        std::fs::rename(s.base.join("vault"), s.base.join("away")).unwrap();
        assert_eq!((all(&s).len(), list(&s.lib).unwrap().1), (0, 1));
        assert_eq!(restore(&s.lib, &[k.clone()], &from_bin).unwrap().failed, 1);
        delete_now(&s.lib, &[k.clone()]).unwrap();
        std::fs::rename(s.base.join("away"), s.base.join("vault")).unwrap();
        assert_eq!(restore(&s.lib, &[k], &from_bin).unwrap(), fine(1));
        assert_eq!(edit::source(&s.lib, sea).unwrap(), before);
        done(s);
    }

    #[test]
    fn earlier_versions_come_back_and_go() {
        for guard in [0, ONLY] {
            let s = set(&format!("older{guard}"));
            if guard > 0 {
                on(&s, guard);
            }
            let sea = id(&s.lib, "sea.png");
            let first = edit::source(&s.lib, sea).unwrap();
            edit::save(&s.lib, sea, png(50, 30), "png").unwrap();
            std::thread::sleep(std::time::Duration::from_millis(5));
            edit::save(&s.lib, sea, png(60, 30), "png").unwrap();
            let bin = all(&s);
            assert_eq!(bin.len(), 2);
            assert!(bin.iter().all(|e| e.older && e.here && !e.cover && e.name == "sea.png"));
            assert!(picture(&s.lib, &bin[0].key, 64).is_ok());
            // The first one takes the place of the newest, which waits in the bin in turn.
            assert_eq!(restore(&s.lib, &[bin[1].key.clone()], &from_bin).unwrap(), fine(1));
            assert_eq!(edit::source(&s.lib, sea).unwrap(), first);
            let bin = all(&s);
            assert_eq!(bin.len(), 2, "{bin:?}");
            assert!(bin.iter().all(|e| picture(&s.lib, &e.key, 64).is_ok()));
            // Both at once: the newest takes the place, the other stays.
            let d = restore(&s.lib, &keys(&bin), &from_bin).unwrap();
            assert_eq!((d.done, d.failed), (1, 1));
            assert_eq!(edit::source(&s.lib, sea).unwrap(), png(60, 30));
            // The picture is deleted: its versions still show, and one comes back as a file of its own.
            del(&s, &[sea]);
            let bin = all(&s);
            let old: Vec<Entry> = bin.iter().filter(|e| e.older).cloned().collect();
            assert_eq!((bin.len(), old.len()), (3, 2));
            assert!(old.iter().all(|e| !e.here));
            assert_eq!(restore(&s.lib, &[old[0].key.clone()], &from_bin).unwrap(), fine(1));
            scan(&s.lib);
            assert_eq!(n(&s.lib, "select count(*) from files where missing=0"), 3);
            assert_eq!(all(&s).len(), 2);
            // Everything for good, and the library is whole.
            let rest = keys(&all(&s));
            assert_eq!(delete_now(&s.lib, &rest).unwrap(), fine(2));
            assert!(all(&s).is_empty());
            assert_eq!(std::fs::read_dir(s.lib.media(edit::OLDER)).map_or(0, |d| d.count()), 0);
            assert_eq!(n(&s.lib, "select count(*) from files where missing=0"), 3);
            if guard > 0 {
                assert_eq!((blobs(&s.base.join("vault")), secure::check_all(&s.lib, &QUIET).unwrap().failed), (3, 0));
            }
            done(s);
        }
    }

    #[test]
    fn made_up_keys_and_hidden_folders_get_nothing() {
        let s = set("keys");
        on(&s, COPY);
        let (sea, hill) = (id(&s.lib, "sea.png"), id(&s.lib, "hill.png"));
        del(&s, &[sea]);
        edit::save(&s.lib, hill, png(70, 30), "png").unwrap();
        // Outside of the library, and something that was never in the bin
        std::fs::write(s.base.join(format!("{HIDDEN}9999999999-x.png")), png(1, 1)).unwrap();
        std::fs::write(s.pics.join(format!("{HIDDEN}9999999999-notes.txt")), b"mine").unwrap();
        let live: String = s.lib.db().query_row("select blob from files where id=?1", [hill], |r| r.get(0)).unwrap();
        let folder = n(&s.lib, "select id from folders where path not like '%deep'");
        let bad = [
            format!("v:{live}"),
            format!("a:{folder}/../{HIDDEN}9999999999-x.png"),
            format!("a:{folder}/..\\{HIDDEN}9999999999-x.png"),
            format!("a:{folder}/clip.mp4"),
            format!("a:{folder}/{HIDDEN}9999999999-notes.txt"),
            format!("a:99/{HIDDEN}9999999999-x.png"),
            "k:../library.vdb".into(),
            "k:".into(),
            String::new(),
        ];
        for b in &bad {
            assert!(picture(&s.lib, b, 64).is_err(), "{b}");
        }
        assert_eq!(restore(&s.lib, &bad, &from_bin).unwrap().done, 0);
        delete_now(&s.lib, &bad).unwrap();
        assert!(s.base.join(format!("{HIDDEN}9999999999-x.png")).exists() && s.pics.join(format!("{HIDDEN}9999999999-notes.txt")).exists() && s.pics.join("clip.mp4").exists());
        assert_eq!((blobs(&s.base.join("vault")), secure::check_all(&s.lib, &QUIET).unwrap().failed), (4, 0));
        // A private folder that's locked says nothing, whatever is asked.
        let bin = keys(&all(&s));
        assert_eq!(bin.len(), 2);
        s.lib.db().execute("update roots set private=1", []).unwrap();
        s.lib.unlocked.store(false, Ordering::Relaxed);
        assert!(all(&s).is_empty() && bin.iter().all(|k| picture(&s.lib, k, 64).is_err()));
        assert_eq!(restore(&s.lib, &bin, &from_bin).unwrap().done, 0);
        delete_now(&s.lib, &bin).unwrap();
        assert_eq!(del(&s, &[hill]).done, 0);
        s.lib.unlocked.store(true, Ordering::Relaxed);
        assert_eq!(keys(&all(&s)), bin);
        done(s);
    }

    #[test]
    fn the_pcs_files_are_never_deleted() {
        let s = set("pc");
        on(&s, ONLY);
        // As the phone sees the folder from the PC.
        s.lib.db().execute_batch("update vaults set id=0; update files set blob='0'||substr(blob,instr(blob,'/'));").unwrap();
        let d = del(&s, &[id(&s.lib, "sea.png")]);
        assert_eq!((d.done, d.failed, d.why.as_deref()), (0, 1, Some(secure::READ_ONLY)));
        s.lib.db().execute_batch("insert into vault_trash select blob,id,5,0 from files where name='hill.png'; update files set blob=null,missing=1 where name='hill.png';").unwrap();
        assert!(all(&s).is_empty());
        delete_now(&s.lib, &[format!("v:{}", s.lib.db().query_row("select blob from vault_trash", [], |r| r.get::<_, String>(0)).unwrap())]).unwrap();
        assert_eq!(blobs(&s.base.join("vault")), 3);
        done(s);
    }

    #[test]
    fn after_30_days_it_goes() {
        let s = set("days");
        del(&s, &[id(&s.lib, "sea.png"), id(&s.lib, "clip.mp4")]);
        let name = |n: &str| std::fs::read_dir(&s.pics).unwrap().flatten().map(|e| e.path()).find(|p| p.to_string_lossy().ends_with(n)).unwrap();
        forget_hidden(&s.lib).unwrap();
        assert_eq!(all(&s).len(), 2);
        s.lib.db().execute("update hidden set until=?1 where path=?2", params![now() - 5, name("-sea.png").to_str()]).unwrap();
        std::fs::write(s.pics.join(".trashed-old-mine.png"), b"not one of these").unwrap();
        forget_hidden(&s.lib).unwrap();
        assert_eq!(all(&s).len(), 1);
        assert!(all(&s)[0].video && s.pics.join(".trashed-old-mine.png").exists());
        done(s);
    }

    /* ---------- what the review found ---------- */

    fn dated(p: &Path, seconds: u64) {
        let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
        std::fs::File::options().write(true).open(p).unwrap().set_modified(t).unwrap();
    }
    fn names(d: &Path) -> Vec<String> {
        std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()
    }
    /// What a file in the bin holds.
    fn shown(s: &Set, e: &Entry) -> Option<Vec<u8>> {
        if let Some(b) = e.key.strip_prefix("v:") {
            sealed(&s.lib, b).ok()?.all().ok()
        } else if let Some(n) = e.key.strip_prefix("k:") {
            s.lib.picture(&format!("older/{n}"))
        } else {
            std::fs::read(&e.path).ok()
        }
    }
    /// Is this anywhere at all: ordinary, in a bin, encrypted or an earlier version?
    fn holds(s: &Set, want: &[u8]) -> bool {
        fn walk(d: &Path, f: &mut dyn FnMut(&Path)) {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                if e.path().is_dir() { walk(&e.path(), f) } else { f(&e.path()) }
            }
        }
        let mut yes = false;
        for d in [s.pics.clone(), s.base.join(".trash-storage")] {
            walk(&d, &mut |p| yes |= std::fs::read(p).unwrap() == want);
        }
        if let Some(k) = s.lib.keys() {
            walk(&s.base.join("vault"), &mut |p| yes |= p.extension().is_some_and(|x| x == "hzv") && vault::Sealed::open(&k, p).unwrap().all().unwrap() == want);
        }
        yes || edit::kept(&s.lib).iter().any(|(n, ..)| s.lib.picture(&format!("older/{n}")).as_deref() == Some(want))
    }
    #[test]
    fn the_original_of_one_in_the_vault_wasnt_deleted() {
        let s = set("into-vault");
        let (sea, name): (i64, String) = s.lib.db().query_row("select id,name from files where missing=0 order by id limit 1", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        let (file, keys) = KeyFile::create("a good password", "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01").unwrap();
        secure::encrypt_library(&s.lib, &file, Arc::new(keys)).unwrap();
        secure::use_dir(&s.lib, &s.base.join("vault")).unwrap();
        let before = all(&s).len();
        let bin = |p: &[PathBuf], _: &[(u64, i64)]| to_storage(&s, p);
        let d = crate::safe::put_in(&s.lib, &[sea], None, &crate::safe::Originals::Bin(&bin), &QUIET).unwrap();
        assert_eq!(d.done, 1, "{:?}", d.why);
        assert_eq!(all(&s).len(), before, "{name} is in the vault");
        // Also when it was cropped there since.
        s.lib.db().execute("update files set size=size+5,mtime=mtime+99999 where id=?1", [sea]).unwrap();
        assert_eq!(all(&s).len(), before, "{name} was changed");
        // Deleted there too, from a hidden folder: nothing of it while that's locked.
        s.lib.db().execute_batch("update roots set private=1 where path like '%<Vault>%'; update files set missing=1 where blob is not null").unwrap();
        s.lib.unlocked.store(false, Ordering::SeqCst);
        assert_eq!(phone_ones(&s.lib, None, false).unwrap().len(), before);
        s.lib.unlocked.store(true, Ordering::SeqCst);
        assert_eq!(phone_ones(&s.lib, None, true).unwrap().len(), before + 1);
        done(s);
    }

    /// As Samsung's phones do it.
    fn to_storage(s: &Set, paths: &[PathBuf]) -> Vec<PathBuf> {
        paths
            .iter()
            .filter(|p| {
                let dir = s.base.join(".trash-storage").join(p.parent().unwrap().strip_prefix(&s.base).unwrap());
                std::fs::create_dir_all(&dir).unwrap();
                let name = p.file_name().unwrap().to_str().unwrap();
                vault::move_new(p, &dir.join(format!("{HIDDEN}{}-{name}", (now() + KEPT) / 1000))).is_ok()
            })
            .cloned()
            .collect()
    }

    /// Moved into a hidden folder and deleted there. Its original in the phone's bin shows only with the PIN.
    #[test]
    fn deleted_in_a_hidden_folder_its_original_doesnt_show() {
        let s = set("hidden-bin");
        let sea = id(&s.lib, "sea.png");
        let (file, keys) = KeyFile::create("a good password", "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01").unwrap();
        secure::encrypt_library(&s.lib, &file, Arc::new(keys)).unwrap();
        secure::use_dir(&s.lib, &s.base.join("vault")).unwrap();
        s.lib.set_meta("pin", Some("x")).unwrap();
        s.lib.has_pin.store(true, Ordering::SeqCst);
        s.lib.unlocked.store(true, Ordering::SeqCst);
        let secret = crate::safe::make(&s.lib, None, "Secret").unwrap();
        crate::safe::hide(&s.lib, secret, true).unwrap();
        let bin = |p: &[PathBuf], w: &[(u64, i64)]| to_bin(&s.lib, p, w);
        assert_eq!(crate::safe::put_in(&s.lib, &[sea], Some(secret), &crate::safe::Originals::Bin(&bin), &QUIET).unwrap().done, 1);
        let locked = || {
            s.lib.unlocked.store(false, Ordering::SeqCst);
            let n = all(&s).len();
            s.lib.unlocked.store(true, Ordering::SeqCst);
            n
        };
        assert_eq!(locked(), 0);
        assert_eq!(del(&s, &[sea]).done, 1);
        assert_eq!(locked(), 0, "deleted there");
        assert!(!all(&s).is_empty(), "with the PIN it's there");
        secure::empty_trash(&s.lib, true).unwrap();
        assert_eq!(locked(), 0, "and for good");
        done(s);
    }

    #[test]
    fn samsungs_bin_is_found_too() {
        let s = set("samsung");
        let (sea, hill) = (id(&s.lib, "sea.png"), id(&s.lib, "hill.png"));
        let before = std::fs::read(s.pics.join("sea.png")).unwrap();
        assert_eq!(delete(&s.lib, &[sea, hill], &|p, _| to_storage(&s, p), &|p| !p.exists(), &|_, _| {}).unwrap(), fine(2));
        assert!(names(&s.pics).iter().all(|n| !n.starts_with(HIDDEN)));
        let bin = all(&s);
        assert_eq!(bin.len(), 2);
        let e = bin.iter().find(|e| e.name == "sea.png").unwrap();
        assert!(e.key.starts_with("b:") && e.android && e.file == sea && e.place == s.pics.to_string_lossy());
        picture(&s.lib, &e.key, 64).unwrap();
        // A key that points somewhere else finds nothing.
        for k in [e.key.replace("b:", "a:"), e.key.replace("/.trashed", "/../.trashed"), "b:1/../../sea.png".into()] {
            assert_eq!(restore(&s.lib, &[k], &from_bin).unwrap().done, 0);
        }
        // With another one in its place by now, it comes back beside that. In its own folder, not in the bin's.
        std::fs::write(s.pics.join("sea.png"), png(99, 50)).unwrap();
        assert_eq!(restore(&s.lib, &[e.key.clone()], &from_bin).unwrap(), fine(1));
        assert_eq!(std::fs::read(s.pics.join("sea.png")).unwrap(), png(99, 50));
        assert_eq!(std::fs::read(s.pics.join("sea (2).png")).unwrap(), before);
        assert_eq!(delete_now(&s.lib, &keys(&all(&s))).unwrap(), fine(1));
        assert!(all(&s).is_empty() && names(&s.base.join(".trash-storage/pics/deep")).is_empty());
        done(s);
    }

    #[test]
    fn two_pictures_of_one_name_stay_two() {
        let s = set("two");
        on(&s, ONLY);
        let first = png(10, 30);
        del(&s, &[id(&s.lib, "sea.png")]);
        // Another picture gets its name, and is deleted as well.
        std::fs::create_dir_all(&s.pics).unwrap();
        let second = png(99, 70);
        std::fs::write(s.pics.join("sea.png"), &second).unwrap();
        assert_eq!(scan(&s.lib).added, 1);
        assert_eq!(all(&s).len(), 1);
        let new: i64 = s.lib.db().query_row("select id from files where name='sea.png' and missing=0", [], |r| r.get(0)).unwrap();
        // It's shown as the ordinary file it is.
        assert_eq!(n(&s.lib, &format!("select original from files where id={new} and blob is null")), 1);
        del(&s, &[new]);
        let bin = all(&s);
        assert_eq!(bin.len(), 2);
        assert!(bin.iter().all(|e| e.with.is_none()));
        // Deleting one for good leaves the other, whichever it is.
        let e = bin.iter().find(|e| e.android).unwrap();
        assert_eq!(delete_now(&s.lib, &[e.key.clone()]).unwrap(), fine(1));
        assert!(holds(&s, &first) && !holds(&s, &second));
        assert_eq!(restore(&s.lib, &keys(&all(&s)), &from_bin).unwrap().done, 1);
        let back: i64 = s.lib.db().query_row("select id from files where blob is not null and missing=0 and size=?1", [first.len() as i64], |r| r.get(0)).unwrap();
        assert_eq!(edit::source(&s.lib, back).unwrap(), first);
        done(s);
    }

    #[test]
    fn the_same_size_isnt_the_same_picture() {
        let s = set("size");
        on(&s, ONLY);
        std::fs::create_dir_all(&s.pics).unwrap();
        // In the library there's an encrypted one with this name and size. This is another one.
        let size = n(&s.lib, "select size from files where name='sea.png'") as usize;
        let p = s.pics.join(format!("{HIDDEN}{}-sea.png", (now() + KEPT) / 1000));
        std::fs::write(&p, vec![7u8; size]).unwrap();
        dated(&p, 1_600_000_000);
        let bin = all(&s);
        assert_eq!(bin.len(), 1);
        assert!(bin[0].file == 0 && !bin[0].cover);
        done(s);
    }

    #[test]
    fn only_what_hizou_hid_expires() {
        let s = set("others");
        std::fs::write(s.pics.join(format!("{HIDDEN}1700000000-holiday.jpg")), b"another app's").unwrap();
        del(&s, &[id(&s.lib, "sea.png")]);
        let late = |s: &Set| assert_eq!(s.lib.db().execute("update hidden set until=?1", [now() - 5]).unwrap(), 1);
        late(&s);
        // Taken out of the library since, it's still Hizou's to clean up.
        s.lib.db().execute_batch("update roots set videos=0,images=0").unwrap();
        forget_hidden(&s.lib).unwrap();
        assert!(!names(&s.pics).iter().any(|n| n.ends_with("-sea.png")));
        assert!(names(&s.pics).iter().any(|n| n.ends_with("-holiday.jpg")));
        assert_eq!(n(&s.lib, "select count(*) from hidden"), 0);
        done(s);

        // Cut off before the library was told: the encrypted copy is live, and the hidden one goes in time.
        let s = set("others2");
        on(&s, COPY);
        let p = s.pics.join("sea.png");
        hide(&s.lib, &p, secure::stamp(&p).unwrap()).unwrap();
        scan(&s.lib);
        late(&s);
        // With the card out, it waits.
        std::fs::rename(&s.pics, s.base.join("out")).unwrap();
        forget_hidden(&s.lib).unwrap();
        assert_eq!(n(&s.lib, "select count(*) from hidden"), 1);
        std::fs::rename(s.base.join("out"), &s.pics).unwrap();
        forget_hidden(&s.lib).unwrap();
        assert!(!names(&s.pics).iter().any(|n| n.starts_with(HIDDEN)));
        assert_eq!(edit::source(&s.lib, id(&s.lib, "sea.png")).unwrap(), png(10, 30));
        done(s);
    }

    #[test]
    fn a_wrong_clock_deletes_nothing() {
        let s = set("clock");
        on(&s, ONLY);
        del(&s, &[id(&s.lib, "sea.png")]);
        // It was deleted while the clock said 2010.
        s.lib.db().execute("update vault_trash set at=1262304000000", []).unwrap();
        assert_eq!(secure::empty_trash(&s.lib, false).unwrap(), 0);
        let e = all(&s);
        assert!(e.len() == 1 && (e[0].at - now()).abs() < 5000);
        std::fs::create_dir_all(&s.pics).unwrap();
        std::fs::write(s.pics.join("new.png"), png(40, 40)).unwrap();
        let p = s.pics.join("new.png");
        hide(&s.lib, &p, secure::stamp(&p).unwrap()).unwrap();
        s.lib.db().execute("update hidden set until=1264896000000", []).unwrap();
        forget_hidden(&s.lib).unwrap();
        assert!(names(&s.pics).iter().any(|n| n.ends_with("-new.png")));
        std::fs::create_dir_all(s.lib.media("older")).unwrap();
        std::fs::write(s.lib.media("older/1.1262304000000.png"), b"x").unwrap();
        edit::forget_old(&s.lib);
        // Still there, from today, and with Maximum security on encrypted like the others.
        let left: Vec<String> = std::fs::read_dir(s.lib.media("older")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(left.len(), 1, "{left:?}");
        let name = left[0].strip_suffix(".hzp").unwrap();
        assert!((name.split('.').nth(1).unwrap().parse::<i64>().unwrap() - now()).abs() < 5000);
        assert_eq!(s.lib.picture(&format!("older/{name}")).unwrap(), b"x");
        done(s);
    }

    #[test]
    fn a_card_thats_out_isnt_gone() {
        let s = set("card");
        del(&s, &[id(&s.lib, "sea.png")]);
        let k = keys(&all(&s));
        std::fs::rename(&s.pics, s.base.join("out")).unwrap();
        let d = delete_now(&s.lib, &k).unwrap();
        assert_eq!((d.done, d.failed), (0, 1));
        std::fs::rename(s.base.join("out"), &s.pics).unwrap();
        assert_eq!(keys(&all(&s)), k);
        assert_eq!(delete_now(&s.lib, &k).unwrap(), fine(1));
        done(s);

        let s = set("card2");
        on(&s, ONLY);
        del(&s, &[id(&s.lib, "sea.png")]);
        let k = keys(&all(&s));
        std::fs::rename(s.base.join("vault"), s.base.join("out")).unwrap();
        assert_eq!(list(&s.lib).unwrap().1, 1);
        let d = delete_now(&s.lib, &k).unwrap();
        assert_eq!((d.done, d.failed), (0, 1));
        std::fs::rename(s.base.join("out"), s.base.join("vault")).unwrap();
        assert_eq!(keys(&all(&s)), k);
        done(s);
    }

    #[test]
    fn what_changed_since_the_last_look_isnt_deleted() {
        let s = set("since");
        let sea = id(&s.lib, "sea.png");
        std::fs::write(s.pics.join("sea.png"), png(77, 90)).unwrap();
        let d = del(&s, &[sea]);
        assert_eq!((d.done, d.failed), (0, 1));
        assert_eq!(std::fs::read(s.pics.join("sea.png")).unwrap(), png(77, 90));
        done(s);
    }

    #[test]
    fn a_folder_only_hizou_keeps_gets_no_ordinary_files() {
        let s = set("shut");
        on(&s, ONLY);
        std::fs::create_dir_all(&s.pics).unwrap();
        // Its original is in the phone's bin since it was encrypted.
        let p = s.pics.join(format!("{HIDDEN}{}-sea.png", (now() + KEPT) / 1000 - 86400));
        std::fs::write(&p, png(10, 30)).unwrap();
        let when = n(&s.lib, "select mtime from files where name='sea.png'") as u64;
        std::fs::File::options().write(true).open(&p).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_millis(when)).unwrap();
        assert!(all(&s).is_empty());
        del(&s, &[id(&s.lib, "sea.png")]);
        let bin = all(&s);
        assert!(bin.len() == 1 && bin[0].with.is_some());
        assert_eq!(restore(&s.lib, &keys(&bin), &from_bin).unwrap(), fine(1));
        assert!(!s.pics.join("sea.png").exists() && all(&s).is_empty());
        scan(&s.lib);
        assert_eq!(n(&s.lib, "select count(*) from files where name='sea.png' and missing=0 and original=0 and blob is not null"), 1);
        done(s);

        // An earlier version of a picture that was deleted: it comes back encrypted.
        let s = set("shut2");
        let sea = id(&s.lib, "sea.png");
        let before = std::fs::read(s.pics.join("sea.png")).unwrap();
        edit::save(&s.lib, sea, png(50, 30), "png").unwrap();
        s.lib.db().execute_batch(&format!("update items set media={}|1; update files set w=1,h=1,dur=1", crate::db::TRIED)).unwrap();
        on(&s, ONLY);
        del(&s, &[sea]);
        let old = keys(&all(&s)).into_iter().find(|k| k.starts_with("k:")).unwrap();
        assert_eq!(restore(&s.lib, &[old.clone()], &from_bin).unwrap(), fine(1));
        assert!(!s.pics.join("sea.png").exists());
        assert!(!keys(&all(&s)).contains(&old));
        let new: i64 = s.lib.db().query_row("select id from files where missing=0 and blob is not null and size=?1", [before.len() as i64], |r| r.get(0)).unwrap();
        assert_eq!(edit::source(&s.lib, new).unwrap(), before);
        done(s);
    }

    #[test]
    fn cut_off_while_deleting_for_good() {
        let s = set("forgood");
        on(&s, ONLY);
        del(&s, &[id(&s.lib, "sea.png"), id(&s.lib, "hill.png")]);
        let bin = all(&s);
        let at = |e: &Entry| secure::blob_path(&s.lib.db(), e.key.strip_prefix("v:").unwrap()).unwrap();
        // It's written down for both. One was deleted already.
        std::fs::remove_file(at(&bin[0])).unwrap();
        s.lib.db().execute("update vault_trash set at=0", []).unwrap();
        assert_eq!((all(&s).len(), list(&s.lib).unwrap().1), (0, 0));
        // The next start.
        secure::empty_trash(&s.lib, false).unwrap();
        assert_eq!(n(&s.lib, "select count(*) from vault_trash"), 0);
        assert!(!at(&bin[1]).exists());
        assert_eq!(blobs(&s.base.join("vault")), 1);
        done(s);
    }

    /* ---------- what the second review found ---------- */

    /// Ordinary files in the folder, not counting what's in the bin.
    fn plain(s: &Set) -> Vec<String> {
        let mut all: Vec<String> = names(&s.pics).into_iter().filter(|n| !n.starts_with(HIDDEN) && n != "deep").collect();
        all.sort();
        all
    }
    fn ready(s: &Set) {
        s.lib.db().execute_batch(&format!("update items set media={}|1; update files set w=1,h=1,dur=1", crate::db::TRIED)).unwrap();
    }
    /// Encrypts everything and sends the originals to the phone's bin, as the phone does.
    fn originals_to_bin(s: &Set) {
        on(s, COPY);
        for n in plain(s) {
            let p = s.pics.join(&n);
            hide(&s.lib, &p, secure::stamp(&p).unwrap()).unwrap();
        }
        s.lib.db().execute_batch(&format!("update roots set guard={ONLY}; update files set original=0 where folder_id=1")).unwrap();
    }

    #[test]
    fn an_original_in_the_bin_never_comes_back_readable() {
        let s = set("orig");
        originals_to_bin(&s);
        let (sea, first) = (id(&s.lib, "sea.png"), png(10, 30));
        assert!(all(&s).is_empty() && plain(&s).is_empty());
        // Edited in Hizou since. Its original isn't something that was deleted: it's the earlier version.
        edit::save(&s.lib, sea, png(50, 33), "png").unwrap();
        let bin = all(&s);
        assert!(bin.len() == 1 && bin[0].older && !bin[0].android, "{bin:?}");
        // That one deleted for good, the original is all there is of it. It comes back encrypted.
        assert_eq!(delete_now(&s.lib, &keys(&bin)).unwrap(), fine(1));
        let bin = all(&s);
        assert!(bin.len() == 1 && bin[0].android);
        assert_eq!(restore(&s.lib, &keys(&bin), &from_bin).unwrap(), fine(1));
        assert!(plain(&s).is_empty() && all(&s).is_empty());
        let back = n(&s.lib, &format!("select id from files where missing=0 and original=0 and blob is not null and size={}", first.len()));
        assert_eq!(edit::source(&s.lib, back).unwrap(), first);
        assert_eq!(edit::source(&s.lib, sea).unwrap(), png(50, 33));
        done(s);
    }

    #[test]
    fn a_video_goes_from_the_bin_into_the_vault() {
        let s = set("film");
        on(&s, ONLY);
        std::fs::create_dir_all(&s.pics).unwrap();
        let p = s.pics.join("new.mp4");
        std::fs::write(&p, vec![9u8; 300_000]).unwrap();
        hide(&s.lib, &p, secure::stamp(&p).unwrap()).unwrap();
        assert_eq!(restore(&s.lib, &keys(&all(&s)), &from_bin).unwrap(), fine(1));
        assert!(plain(&s).is_empty() && all(&s).is_empty());
        assert_eq!(n(&s.lib, "select count(*) from files where name='new.mp4' and missing=0 and original=0 and blob is not null"), 1);
        // With the vault's drive out, it stays where it is.
        std::fs::write(&p, vec![8u8; 300_000]).unwrap();
        dated(&p, 1_700_000_000);
        hide(&s.lib, &p, secure::stamp(&p).unwrap()).unwrap();
        std::fs::rename(s.base.join("vault"), s.base.join("out")).unwrap();
        let d = restore(&s.lib, &keys(&all(&s)), &from_bin).unwrap();
        assert_eq!((d.done, d.failed), (0, 1));
        assert!(all(&s).len() == 1 && plain(&s).is_empty());
        std::fs::rename(s.base.join("out"), s.base.join("vault")).unwrap();
        done(s);
    }

    #[test]
    fn an_original_that_isnt_where_it_was_isnt_called_deleted() {
        let s = set("out");
        on(&s, COPY);
        let sea = id(&s.lib, "sea.png");
        // The card is out.
        std::fs::rename(&s.pics, s.base.join("out")).unwrap();
        let d = del(&s, &[sea]);
        assert_eq!((d.done, d.failed), (0, 1));
        std::fs::rename(s.base.join("out"), &s.pics).unwrap();
        assert!(all(&s).is_empty());
        assert_eq!(del(&s, &[sea]), fine(1));
        // Once the library knows that the original is gone, the encrypted copy can be deleted.
        let hill = id(&s.lib, "hill.png");
        std::fs::remove_file(s.pics.join("deep").join("hill.png")).unwrap();
        scan(&s.lib);
        assert_eq!(del(&s, &[hill]), fine(1));
        done(s);
    }

    #[test]
    fn a_copy_that_comes_back_to_a_changed_one_is_on_its_own() {
        let s = set("apart");
        std::fs::copy(s.pics.join("clip.mp4"), s.pics.join("copy.mp4")).unwrap();
        scan(&s.lib);
        let (a, b) = (id(&s.lib, "clip.mp4"), id(&s.lib, "copy.mp4"));
        let item = |f: i64| n(&s.lib, &format!("select item_id from files where id={f}"));
        assert_eq!(item(a), item(b));
        let both = item(a);
        s.lib.db().execute("update items set favorite=1 where id=?1", [both]).unwrap();
        ready(&s);
        on_more(&s, ONLY);
        for (gone, stays) in [(a, b), (b, a)] {
            assert_eq!(del(&s, &[gone]), fine(1));
            // The one that stayed becomes another video.
            s.lib.db().execute("update files set oshash='0123456789abcdef',size=5 where id=?1", [stays]).unwrap();
            assert_eq!(restore(&s.lib, &keys(&all(&s)), &from_bin).unwrap().done, 1);
            assert_ne!(item(a), item(b));
            assert_eq!(n(&s.lib, &format!("select count(*) from files where id in ({a},{b}) and main=1 and missing=0")), 2);
            assert_eq!(n(&s.lib, &format!("select favorite from items where id={}", item(gone))), 1);
            // And together again for the other way round.
            let its = item(gone);
            s.lib.db().execute_batch(&format!("update files set oshash=(select oshash from files where id={gone}),size=200000,main=0,item_id={its} where id={stays}")).unwrap();
        }
        done(s);
    }
    fn on_more(s: &Set, guard: i64) {
        let (file, keys) = KeyFile::create("a good password", "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01").unwrap();
        secure::encrypt_library(&s.lib, &file, Arc::new(keys)).unwrap();
        secure::tidy(&s.lib, &|_, _, _| {}, &|| false).unwrap();
        secure::use_dir(&s.lib, &s.base.join("vault")).unwrap();
        s.lib.db().execute("update roots set guard=?1", [guard]).unwrap();
        secure::encrypt(&s.lib, &QUIET).unwrap();
        secure::remove_originals(&s.lib, 0, true, &QUIET).unwrap();
    }

    #[test]
    fn a_vault_thats_still_being_copied_forgets_nothing() {
        let s = set("half");
        on(&s, ONLY);
        del(&s, &[id(&s.lib, "sea.png"), id(&s.lib, "hill.png")]);
        let bin = keys(&all(&s));
        // Only the folder itself has arrived yet.
        std::fs::rename(s.base.join("vault/files"), s.base.join("files")).unwrap();
        std::fs::create_dir_all(s.base.join("vault/files")).unwrap();
        secure::empty_trash(&s.lib, false).unwrap();
        let (list_, away) = list(&s.lib).unwrap();
        assert_eq!((list_.len(), away), (0, 2));
        std::fs::remove_dir(s.base.join("vault/files")).unwrap();
        std::fs::rename(s.base.join("files"), s.base.join("vault/files")).unwrap();
        assert_eq!(keys(&all(&s)), bin);
        done(s);
    }

    #[test]
    fn another_app_puts_it_back() {
        for (name, dated_) in [("sea.png", false), ("sea.png", true), ("sea (1).png", false), ("sea (1).png", true)] {
            let s = set(&format!("app{}{dated_}", name.len()));
            on(&s, COPY);
            let sea = id(&s.lib, "sea.png");
            del(&s, &[sea]);
            let e = all(&s).remove(0);
            std::fs::rename(&e.path, s.pics.join(name)).unwrap();
            if dated_ {
                dated(&s.pics.join(name), 1_600_000_000);
            }
            scan(&s.lib);
            // The same entry, with its favorite and its encrypted copy. Nothing is left in the bin.
            assert_eq!(n(&s.lib, &format!("select i.favorite from files f join items i on i.id=f.item_id where f.id={sea} and f.missing=0 and f.original=1 and f.blob is not null and f.name='{name}'")), 1, "{name} {dated_}");
            assert!(all(&s).is_empty() && n(&s.lib, "select count(*) from vault_trash") == 0);
            assert_eq!(n(&s.lib, "select count(*) from files"), 3);
            assert!(secure::same_as(&s.lib, sea, &s.pics.join(name)));
            done(s);
        }
    }

    #[test]
    fn a_picture_comes_back_before_its_earlier_version() {
        for guard in [0, ONLY] {
            let s = set(&format!("order{guard}"));
            let (sea, old, new) = (id(&s.lib, "sea.png"), std::fs::read(s.pics.join("sea.png")).unwrap(), png(50, 30));
            if guard > 0 {
                on(&s, guard);
                std::fs::create_dir_all(&s.pics).unwrap();
            }
            edit::save(&s.lib, sea, new.clone(), "png").unwrap();
            del(&s, &[sea]);
            let bin = all(&s);
            assert_eq!(bin.len(), 2);
            assert_eq!(restore(&s.lib, &keys(&bin), &from_bin).unwrap(), fine(2));
            scan(&s.lib);
            assert_eq!(n(&s.lib, &format!("select i.favorite from files f join items i on i.id=f.item_id where f.id={sea} and f.missing=0 and f.name='sea.png'")), 1);
            assert_eq!(edit::source(&s.lib, sea).unwrap(), new);
            let other = n(&s.lib, "select id from files where name='sea (2).png' and missing=0");
            assert_eq!(edit::source(&s.lib, other).unwrap(), old);
            assert_eq!(plain(&s).len(), if guard > 0 { 0 } else { 3 });
            done(s);
        }
    }

    #[test]
    fn its_folder_is_made_again() {
        let s = set("folder");
        let hill = id(&s.lib, "hill.png");
        assert_eq!(delete(&s.lib, &[hill], &|p, _| to_storage(&s, p), &|p| !p.exists(), &|_, _| {}).unwrap(), fine(1));
        std::fs::remove_dir(s.pics.join("deep")).unwrap();
        assert_eq!(restore(&s.lib, &keys(&all(&s)), &from_bin).unwrap(), fine(1));
        assert_eq!(std::fs::read(s.pics.join("deep").join("hill.png")).unwrap(), png(20, 31));
        done(s);
    }

    #[test]
    fn a_clock_that_jumps_only_makes_it_longer() {
        let s = set("jumps");
        on(&s, ONLY);
        let was = |k: &str, days: i64| s.lib.set_meta(k, Some(&(now() - days * db::DAY).to_string())).unwrap();
        let empty = || secure::empty_trash(&s.lib, false).unwrap();
        del(&s, &[id(&s.lib, "sea.png")]);
        let long_ago = || assert_eq!(s.lib.db().execute("update vault_trash set at=?1", [now() - 40 * db::DAY]).unwrap(), 1);
        assert!(s.lib.expires_before().is_some());
        // Once a month is no jump.
        was("clock", 31);
        assert!(s.lib.expires_before().is_some() && s.lib.meta("clock_reset").is_none());
        // The last time was 40 days ago, or the clock was set ahead by that. Also with Hizou open all the time.
        was("clock", 40);
        long_ago();
        assert_eq!((empty(), empty()), (0, 0));
        let e = all(&s).remove(0);
        assert!((e.until - now() - KEPT).abs() < 5000, "and the page says so");
        // 29 days later it's still there, and after 31 it goes.
        was("clock_reset", 29);
        assert_eq!(empty(), 0);
        was("clock_reset", 31);
        // But not if the clock was 5 days behind for a while, and is right again.
        was("clock_high", 1);
        was("clock", 6);
        assert_eq!((empty(), empty()), (0, 0));
        assert!(s.lib.meta("clock_high").is_none());
        // Nor while it's behind: the last time is in the future.
        was("clock_reset", 31);
        was("clock", -100);
        assert_eq!((empty(), empty()), (0, 0));
        assert!(s.lib.meta("clock_high").is_some());
        s.lib.set_meta("clock_high", None).unwrap();
        was("clock_reset", 31);
        assert_eq!(empty(), 1);
        // Deleted while it was ahead: the 30 days begin now.
        del(&s, &[id(&s.lib, "hill.png")]);
        s.lib.db().execute("update vault_trash set at=?1", [now() + 400 * db::DAY]).unwrap();
        empty();
        assert!((n(&s.lib, "select at from vault_trash") - now()).abs() < 5000);
        done(s);

        // The same for what Hizou hid itself, and for earlier versions.
        let s = set("jumps2");
        let sea = id(&s.lib, "sea.png");
        edit::save(&s.lib, sea, png(50, 30), "png").unwrap();
        let older = s.lib.media(&format!("older/{sea}.{}.png", now() - 40 * db::DAY));
        std::fs::write(&older, b"x").unwrap();
        del(&s, &[sea]);
        s.lib.db().execute("update hidden set until=?1", [now() - 5]).unwrap();
        let was = |k: &str, days: i64| s.lib.set_meta(k, Some(&(now() - days * db::DAY).to_string())).unwrap();
        was("clock", 40);
        for _ in 0..2 {
            forget_hidden(&s.lib).unwrap();
            edit::forget_old(&s.lib);
            assert!(older.exists() && names(&s.pics).iter().any(|n| n.starts_with(HIDDEN)));
        }
        was("clock_reset", 31);
        forget_hidden(&s.lib).unwrap();
        edit::forget_old(&s.lib);
        assert!(!older.exists() && !names(&s.pics).iter().any(|n| n.starts_with(HIDDEN)));
        done(s);
    }

    #[test]
    fn deleting_looks_at_the_clock() {
        let s = set("looks");
        on(&s, ONLY);
        std::fs::create_dir_all(&s.pics).unwrap();
        // The clock was set back 100 days after the start: as Hizou sees it, the last time is in the future.
        let back = || { s.lib.set_meta("clock_reset", None).unwrap(); s.lib.set_meta("clock_high", None).unwrap(); s.lib.set_meta("clock", Some(&(now() + 100 * db::DAY).to_string())).unwrap() };
        let noticed = || s.lib.meta("clock_reset").is_some() && s.lib.meta("clock_high").is_some();
        back();
        del(&s, &[id(&s.lib, "sea.png")]);
        assert!(noticed());
        back();
        edit::save(&s.lib, id(&s.lib, "hill.png"), png(5, 44), "png").unwrap();
        assert!(noticed());
        back();
        scan(&s.lib);
        assert!(noticed());
        done(s);
    }

    #[test]
    fn a_folder_somebody_emptied_can_be_tidied() {
        let s = set("emptied");
        on(&s, COPY);
        let sea = id(&s.lib, "sea.png");
        std::fs::remove_dir_all(&s.pics).unwrap();
        // Not there at all: it may be on a card that's out.
        assert_eq!(del(&s, &[sea]).failed, 1);
        std::fs::create_dir_all(&s.pics).unwrap();
        assert_eq!(del(&s, &[sea]), fine(1));
        assert_eq!(all(&s).len(), 1);
        done(s);
    }

    #[test]
    fn a_video_comes_back_while_its_copy_changes() {
        let s = set("twin");
        std::fs::copy(s.pics.join("clip.mp4"), s.pics.join("copy.mp4")).unwrap();
        scan(&s.lib);
        let (a, b) = (id(&s.lib, "clip.mp4"), id(&s.lib, "copy.mp4"));
        ready(&s);
        s.lib.db().execute_batch("update roots set guard=1").unwrap();
        del(&s, &[a]);
        // Both before the next look: the copy is changed, and another app puts this one back.
        std::fs::write(s.pics.join("copy.mp4"), vec![7u8; 210_000]).unwrap();
        let e = all(&s).remove(0);
        std::fs::rename(&e.path, s.pics.join("clip (1).mp4")).unwrap();
        scan(&s.lib);
        let item = |f: i64| n(&s.lib, &format!("select item_id from files where id={f} and missing=0 and main=1"));
        assert_ne!(item(a), item(b));
        done(s);
    }

    /* ---------- anything at all, in any order ---------- */

    struct Dice(u64);
    impl Dice {
        fn n(&mut self, m: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as usize % m
        }
    }

    /// Pictures come, go, come back and are cut off in the middle. Nothing may be lost that nobody deleted
    /// for good, and everything that's left has to be shown somewhere.
    fn history(seed: u64, guard: i64, kill: bool, samsung: bool) -> Vec<String> {
        let mut r = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let s = set(&format!("h{guard}{}{}-{seed}", kill as u8, samsung as u8));
        let ready = || s.lib.db().execute_batch(&format!("update items set media={}|1; update files set w=1,h=1,dur=1", crate::db::TRIED)).unwrap();
        ready();
        if guard > 0 {
            on(&s, guard);
        }
        std::fs::create_dir_all(&s.pics).unwrap();
        let put = |p: &[PathBuf], w: &[(u64, i64)]| if samsung { to_storage(&s, p) } else { to_bin(&s.lib, p, w) };
        let mut made: HashMap<Vec<u8>, String> = HashMap::from([(png(10, 30), "sea0".into()), (png(20, 31), "hill0".into())]);
        let there = || -> Vec<i64> { s.lib.db().prepare("select id from files where missing=0").unwrap().query_map([], |r| r.get(0)).unwrap().flatten().collect() };
        let (mut log, mut c): (Vec<String>, u32) = (Vec::new(), 0);
        for step in 0..28 {
            let readable = if guard == ONLY { plain(&s) } else { Vec::new() };
            match r.n(15) {
                0..=2 => {
                    c += 1;
                    let p = s.pics.join(["sea.png", "hill.png", "sea (2).png"][r.n(3)]);
                    if p.exists() {
                        continue;
                    }
                    // Often of the same size.
                    let mut b = png((c % 250) as u8, 40 + c);
                    b.resize(400 + 10 * r.n(3), 0);
                    std::fs::write(&p, &b).unwrap();
                    dated(&p, 1_600_000_000 + c as u64 * 1000 + seed * 7);
                    log.push(format!("new {} #{c}", p.file_name().unwrap().to_string_lossy()));
                    made.insert(b, format!("#{c}"));
                }
                3 | 4 => {
                    scan(&s.lib);
                    log.push("scan".into());
                }
                5 | 6 => {
                    let ids = there();
                    if ids.is_empty() {
                        continue;
                    }
                    let f = ids[r.n(ids.len())];
                    if kill && r.n(3) == 0 {
                        // Into the phone's bin, and then cut off.
                        if let Ok((p, None)) = library::reach(&s.lib, f) {
                            if let Some(w) = secure::stamp(&p) {
                                put(&[p], &[w]);
                            }
                        }
                        log.push(format!("delete {f}, cut off"));
                    } else {
                        let d = delete(&s.lib, &[f], &put, &|p| !p.exists(), &|_, _| {}).unwrap();
                        log.push(format!("delete {f} {d:?}"));
                    }
                }
                7 | 8 => {
                    let e = all(&s);
                    if e.is_empty() {
                        continue;
                    }
                    let x = &e[r.n(e.len())];
                    let k = [x.key.clone()];
                    let d = if kill && r.n(3) == 0 { restore(&s.lib, &k, &|_| Vec::new()) } else { restore(&s.lib, &k, &from_bin) };
                    log.push(format!("restore {} {} {d:?}", x.key, x.name));
                    if guard == ONLY && plain(&s) != readable {
                        return vec![format!("seed {seed} step {step}: something readable came back. {}", log.join(" | "))];
                    }
                }
                9 => {
                    let e = all(&s);
                    if e.is_empty() {
                        continue;
                    }
                    let x = &e[r.n(e.len())];
                    let c = shown(&s, x);
                    let d = delete_now(&s.lib, &[x.key.clone()]);
                    log.push(format!("for good {} {} {d:?}", x.key, x.name));
                    c.map(|c| made.remove(&c));
                }
                10 if guard > 0 => {
                    ready();
                    let _ = secure::encrypt(&s.lib, &QUIET);
                    log.push("encrypt".into());
                    if guard == ONLY {
                        let _ = secure::remove_originals(&s.lib, 0, true, &QUIET);
                        std::fs::create_dir_all(&s.pics).unwrap();
                    }
                }
                11 => {
                    let by = [100, 1500][r.n(2)];
                    for d in [s.pics.clone(), s.base.join(".trash-storage/pics")] {
                        for n in names(&d) {
                            if let Some((u, name)) = hidden(&n) {
                                let _ = std::fs::rename(d.join(&n), d.join(format!("{HIDDEN}{}-{name}", u / 1000 - by)));
                            }
                        }
                    }
                    s.lib.db().execute("update vault_trash set at=at-?1 where at>0", [by * 1000]).unwrap();
                    log.push(format!("{by} s later"));
                }
                12 => {
                    // Edited in Hizou
                    let ids: Vec<i64> = there().into_iter().filter(|i| n(&s.lib, &format!("select kind from items where id=(select item_id from files where id={i})")) == crate::db::IMAGE).collect();
                    if ids.is_empty() {
                        continue;
                    }
                    let f = ids[r.n(ids.len())];
                    c += 1;
                    let b = png((c % 250) as u8, 40 + c);
                    let d = edit::save(&s.lib, f, b.clone(), "png");
                    if d.is_ok() {
                        made.insert(b, format!("#{c}"));
                    }
                    log.push(format!("edit {f} #{c} {}", d.is_ok()));
                }
                13 => {
                    // Another app puts one back
                    let Some(e) = all(&s).into_iter().find(|e| e.android) else { continue };
                    let to = [e.name.clone(), e.name.replace(".png", " (1).png")].into_iter().map(|n| s.pics.join(n)).find(|p| !p.exists());
                    if let Some(to) = to.filter(|_| Path::new(&e.place) == s.pics) {
                        std::fs::rename(&e.path, &to).unwrap();
                        log.push(format!("another app puts back {}", to.display()));
                    }
                }
                14 => {
                    // Renamed by somebody
                    let here = plain(&s);
                    if here.is_empty() {
                        continue;
                    }
                    let from = &here[r.n(here.len())];
                    let to = s.pics.join(["sea.png", "hill.png", "lake.png"][r.n(3)]);
                    if from.ends_with(".png") && !to.exists() {
                        std::fs::rename(s.pics.join(from), &to).unwrap();
                        log.push(format!("renamed {from} to {}", to.display()));
                    }
                }
                _ => {}
            }
            if let Some((_, n)) = made.iter().find(|(b, _)| !holds(&s, b)) {
                return vec![format!("seed {seed} step {step}: {n} is lost. {}", log.join(" | "))];
            }
        }
        scan(&s.lib);
        let mut seen: HashSet<Vec<u8>> = all(&s).iter().filter_map(|e| shown(&s, e)).collect();
        seen.extend(there().iter().filter_map(|i| edit::source(&s.lib, *i).ok()));
        let bad = made.iter().filter(|(b, _)| !seen.contains(*b)).map(|(_, n)| format!("seed {seed}: {n} is there, but shown nowhere. {}", log.join(" | "))).collect();
        done(s);
        bad
    }

    /// `HIZOU_HISTORIES=200` for more of them. Each test does every second one, so they run beside each other.
    /// (`--nocapture` lists every case.)
    fn histories(first: u64, guard: i64, kill: bool, samsung: bool) {
        let many: u64 = std::env::var("HIZOU_HISTORIES").ok().and_then(|v| v.parse().ok()).unwrap_or(12);
        let mut bad = Vec::new();
        for seed in (first..=many).step_by(2) {
            println!("case: guard {guard}, kill {kill}, samsung {samsung}, seed {seed}");
            bad.extend(history(seed, guard, kill, samsung).into_iter().map(|b| format!("guard {guard} kill {kill} samsung {samsung} {b}")));
        }
        assert!(bad.is_empty(), "{} bad\n{}", bad.len(), bad.iter().take(6).cloned().collect::<Vec<_>>().join("\n"));
    }
    mod nothing_is_lost_whatever_the_order {
        use super::{histories, COPY, ONLY};
        macro_rules! each {
            ($($odd:ident, $even:ident: $guard:expr, $kill:literal, $samsung:literal;)*) => { $(#[test] fn $odd() { histories(1, $guard, $kill, $samsung); } #[test] fn $even() { histories(2, $guard, $kill, $samsung); })* };
        }
        each! {
            ordinary_odd, ordinary_even: 0, false, false;
            ordinary_cut_off_samsung_odd, ordinary_cut_off_samsung_even: 0, true, true;
            copies_samsung_odd, copies_samsung_even: COPY, false, true;
            copies_cut_off_odd, copies_cut_off_even: COPY, true, false;
            only_in_hizou_odd, only_in_hizou_even: ONLY, false, false;
            only_in_hizou_cut_off_samsung_odd, only_in_hizou_cut_off_samsung_even: ONLY, true, true;
        }
    }
}
