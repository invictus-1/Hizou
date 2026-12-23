//! Saving an edited picture, and bringing an older version back.
//!
//! Nothing gets lost on the way. The picture as it was is put away first and read back, then the
//! new one is written under a temporary name and renamed into its place, then the library is told.
//! Cut off before the rename, the next start sweeps up the temporary file (secure.rs). Cut off
//! after it, the next look through the folders finds a changed file (scan.rs).
//!
//! The picture as it was is kept for 30 days, as an older version:
//! - when only Hizou has it ("Keep them only in Hizou"), its encrypted file goes to the vault's bin,
//!   marked as replaced (secure.rs), and the new picture is encrypted straight away;
//! - otherwise in `media/older`, named `<file>.<time>.<ext>`, encrypted like the covers when
//!   Maximum security is on. In a folder with encrypted copies, the copy follows the new picture.
//!
//! The page does the editing and sends the finished picture (src/edit). Hizou writes JPEG, PNG and
//! WebP. Anything else is saved as JPEG under the same name.
use crate::db::{self, Lib, HAS_COVER, HAS_PREVIEW, HAS_SPRITE, IMAGE, TRIED};
use crate::problem_list::Problem;
use crate::{exif, library, secure, vault};
use rusqlite::{params, Connection};
use serde::Serialize;
use rusqlite::OptionalExtension;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use tauri::State;

type Res<T> = Result<T, String>;

fn err(e: impl ToString) -> String {
    e.to_string()
}

/// How long an older version is kept.
pub const KEPT: i64 = 30 * 24 * 3600 * 1000;
/// Larger than any photo a phone takes today.
const MOST: usize = 400 << 20;
/// What Hizou writes as it is.
pub const OLDER: &str = "older";
const BUSY: &str = "Hizou is busy with the vault. Try again when it's done.";

pub fn ext_of(name: &str) -> String {
    name.rsplit_once('.').map(|x| x.1.to_ascii_lowercase()).unwrap_or_default()
}

fn jpeg(ext: &str) -> bool {
    matches!(ext, "jpg" | "jpeg" | "jfif" | "jpe")
}

/// One picture or video, as the library knows it.
pub struct Pic {
    pub id: i64,
    pub item: i64,
    pub folder: i64,
    pub dir: PathBuf,
    pub name: String,
    pub root: String,
    pub blob: Option<String>,
    pub guard: i64,
    pub private: bool,
    pub kind: i64,
    pub from_pc: bool,
}

pub fn pic(lib: &Lib, id: i64) -> Res<Pic> {
    let sql = format!(
        "select f.item_id,f.folder_id,d.path,f.name,r.path,f.blob,r.guard,r.private,i.kind,{} from files f join items i on i.id=f.item_id join folders d on d.id=f.folder_id join roots r on r.id=d.root_id where f.id=?1 and f.missing=0",
        db::pc_root("r")
    );
    lib.db()
        .query_row(&sql, [id], |r| {
            Ok(Pic {
                id,
                item: r.get(0)?,
                folder: r.get(1)?,
                dir: PathBuf::from(r.get::<_, String>(2)?),
                name: r.get(3)?,
                root: r.get(4)?,
                blob: r.get(5)?,
                guard: r.get(6)?,
                private: r.get(7)?,
                kind: r.get(8)?,
                from_pc: r.get(9)?,
            })
        })
        .map_err(|_| "That picture isn't in the library any more.".to_string())
}

/// Whether this picture may be changed at all.
fn may(lib: &Lib, p: &Pic) -> Res<()> {
    if p.kind != IMAGE {
        return Err("Only pictures can be edited.".into());
    }
    may_touch(lib, p)
}

/// The same for anything that changes a file or puts one beside it.
pub fn may_touch(lib: &Lib, p: &Pic) -> Res<()> {
    if p.private && !lib.unlocked.load(Ordering::Relaxed) {
        return Err("Unlock your private folders first.".into());
    }
    if p.from_pc || p.blob.as_deref().is_some_and(|b| b.starts_with(&format!("{}/", db::FROM_PC))) {
        return Err(secure::READ_ONLY.into());
    }
    Ok(())
}

/// The picture as it is now, whole, for the editor.
pub fn source(lib: &Lib, id: i64) -> Res<Vec<u8>> {
    let p = pic(lib, id)?;
    may(lib, &p)?;
    let (path, sealed) = library::reach(lib, id)?;
    let bytes = if sealed.is_some() { secure::open(lib, id)?.all().map_err(err)? } else { std::fs::read(&path).map_err(|e| format!("Couldn't read {}: {e}", path.display()))? };
    if bytes.len() > MOST {
        return Err("This picture is too large to edit.".into());
    }
    Ok(bytes)
}

/// Is `bytes` a whole picture of the kind `ext` says?
fn proper(bytes: &[u8], ext: &str) -> Res<()> {
    use image::ImageFormat as F;
    let want = match ext {
        e if jpeg(e) => F::Jpeg,
        "png" => F::Png,
        "webp" => F::WebP,
        _ => return Err(format!("Hizou can't save .{ext} files.")),
    };
    if bytes.len() > MOST {
        return Err("The edited picture is too large.".into());
    }
    let r = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(err)?;
    if r.format() != Some(want) {
        return Err("The edited picture didn't come out right, so nothing was saved.".into());
    }
    let (w, h) = r.into_dimensions().map_err(|_| "The edited picture didn't come out right, so nothing was saved.".to_string())?;
    if w == 0 || h == 0 {
        return Err("The edited picture is empty.".into());
    }
    Ok(())
}

/// Saves `bytes` (a picture of the kind `ext`) as the new version of picture `id`, keeping the old
/// one for 30 days. Returns the new file's modified time.
pub fn save(lib: &Lib, id: i64, bytes: Vec<u8>, ext: &str) -> Res<i64> {
    let ext = ext.to_ascii_lowercase();
    proper(&bytes, &ext)?;
    put(lib, id, bytes, &ext, None)
}

/// Puts `bytes` in the place of picture `id`. An edited one gets the photo information of the one it
/// replaces; one brought back (`back`: its dates) is written exactly as it was kept.
pub(crate) fn put(lib: &Lib, id: i64, bytes: Vec<u8>, ext: &str, back: Option<Dates>) -> Res<i64> {
    lib.expires_before(); // keeps an eye on the clock
    let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
    if secure::running() {
        return Err(BUSY.into());
    }
    let p = pic(lib, id)?;
    may(lib, &p)?;
    let (path, sealed) = library::reach(lib, id)?;
    // Its drive may only be away. The old one would be back with it, and nobody would see the edited one.
    if sealed.is_some() && secure::has_original(lib, id)? && !library::emptied(lib, id) {
        return Err("The original of this picture can't be reached right now. Connect its drive first.".into());
    }
    // A JPEG keeps its camera, date taken and so on.
    let bytes = if back.is_none() && jpeg(ext) && jpeg(&ext_of(&p.name)) {
        let old = if sealed.is_some() { secure::open(lib, id).ok().and_then(|mut s| s.all().ok()) } else { std::fs::read(&path).ok() };
        let size = image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok()).unwrap_or((0, 0));
        exif::carry(old.as_deref().and_then(exif::jpeg_exif), bytes, exif::Keep::All, size.0, size.1)
    } else {
        bytes
    };
    let name = new_name(lib, &p, ext)?;
    if sealed.is_some() { in_vault(lib, &p, &bytes, &name, back) } else { in_place(lib, &p, &path, &bytes, &name, back) }
}

/// The same name, unless the kind of file changes. Then another one if that's taken.
fn new_name(lib: &Lib, p: &Pic, ext: &str) -> Res<String> {
    let old = ext_of(&p.name);
    if old == ext || (jpeg(&old) && jpeg(ext)) {
        return Ok(p.name.clone());
    }
    let stem = p.name.rsplit_once('.').map_or(p.name.as_str(), |x| x.0);
    let name = format!("{stem}.{ext}");
    let db = lib.db();
    let known: bool = db.query_row("select exists(select 1 from files where folder_id=?1 and name=?2)", params![p.folder, name], |r| r.get(0)).map_err(err)?;
    if !known && !p.dir.join(&name).exists() {
        return Ok(name);
    }
    crate::scan::another_name(&db, p.folder, &p.dir.to_string_lossy(), &name)
}

/// A picture in a folder: the old one is put away, the new one takes its place.
fn in_place(lib: &Lib, p: &Pic, path: &Path, bytes: &[u8], name: &str, back: Option<Dates>) -> Res<i64> {
    // Through a link, the real file is changed and the link stays.
    let real = if std::fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink()) { std::fs::canonicalize(path).map_err(err)? } else { path.to_path_buf() };
    // Its encrypted copy is the older version, if it's exactly this picture. Otherwise a copy of it is kept.
    let copied = p.blob.is_some() && secure::holds(lib, p.id, &real);
    if !copied {
        keep(lib, p.id, &real)?;
    }
    let to = if name == p.name { real.clone() } else { real.with_file_name(name) };
    // Through a link, the real folder may have a file of that name that the library doesn't know.
    if to != real && std::fs::symlink_metadata(&to).is_ok() {
        return Err(format!("There's already a file called {} beside the one this links to, so nothing was saved.", to.file_name().unwrap_or_default().to_string_lossy()));
    }
    let tmp = vault::unfinished(&to)?;
    lib.set_meta("editing", Some(&to.parent().unwrap_or(Path::new("")).to_string_lossy()))?;
    let written = (|| {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(bytes)?;
        if let Some(d) = back {
            d.give(&f);
        }
        f.sync_all()?;
        drop(f);
        // Over the old one, in one step.
        vault::rename_flushed(&tmp, &to)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        let _ = lib.set_meta("editing", None);
        return Err(format!("Couldn't save {}: {e}", to.display()));
    }
    let _ = lib.set_meta("editing", None);
    if to != real {
        // It's kept, so the one with the old kind of file can go.
        let _ = std::fs::remove_file(&real);
    }
    let m = std::fs::metadata(&to).map_err(err)?;
    let mtime = ms(m.modified());
    {
        let mut db = lib.db();
        let tx = db.transaction().map_err(err)?;
        // The encrypted copy is of the picture before. It waits in the vault's bin.
        secure::retire(&tx, p.id, true)?;
        tx.execute("update files set name=?2,size=?3,mtime=?4,btime=?5,original=1,missing=0 where id=?1", params![p.id, name, m.len() as i64, mtime, created(&m)]).map_err(err)?;
        made_again(&tx, p)?;
        tx.commit().map_err(err)?;
    }
    // In a folder with encrypted copies, the copy follows.
    if p.guard == secure::COPY && lib.keys().is_some() {
        let _ = secure::encrypt_now(lib, p.id);
    }
    #[cfg(mobile)]
    crate::phone::own::known(&[to.clone(), real.clone()]);
    Ok(mtime)
}

/// A picture only Hizou has: the new one is encrypted, the old encrypted one goes to the vault's bin.
fn in_vault(lib: &Lib, p: &Pic, bytes: &[u8], name: &str, back: Option<Dates>) -> Res<i64> {
    let keys = lib.keys().ok_or("The vault is shut.")?;
    let (vault_id, dir) = secure::vault_dir(lib)?;
    if secure::free(&dir).is_some_and(|n| n < bytes.len() as u64 + (64 << 20)) {
        return Err("The drive with the vault is full.".into());
    }
    let when = back.unwrap_or_else(Dates::now);
    let meta = vault::Meta { path: p.dir.join(name).to_string_lossy().into_owned(), root: p.root.clone(), size: 0, mtime: when.mtime, btime: when.btime, sha256: String::new() };
    let (made, meta) = vault::seal_bytes(&keys, bytes, meta, &dir)?;
    let at = vault::place(&dir, &made);
    let blob = format!("{vault_id}/{made}");
    let saved = vault::check(&keys, &at, &mut |_| true).and_then(|m| if m == meta { Ok(()) } else { Err("The edited picture couldn't be encrypted properly, so nothing was saved.".into()) }).and_then(|_| {
        let mut db = lib.db();
        let tx = db.transaction().map_err(err)?;
        secure::newer(&tx)?;
        secure::retire(&tx, p.id, true)?;
        tx.execute("update files set blob=?2,name=?3,size=?4,mtime=?5,btime=?6,original=0,missing=0 where id=?1", params![p.id, blob, name, bytes.len() as i64, when.mtime, when.btime]).map_err(err)?;
        made_again(&tx, p)?;
        tx.commit().map_err(err)
    });
    if let Err(e) = saved {
        // Made just now, and nothing knows of it.
        let _ = std::fs::remove_file(&at);
        return Err(e);
    }
    crate::safe::keep(lib);
    Ok(when.mtime)
}

/// Its details, cover and automatic tags are made again. Its own tags, favorite and history stay. When
/// other files share its entry, the edited one becomes a picture of its own: tags and favorite go with
/// it, while plays and the rest stay with the copies that didn't change. Gives the entry it has now.
pub fn made_again(tx: &Connection, p: &Pic) -> Res<i64> {
    tx.execute("update files set oshash=null,md5=null,phash=null,dur=null,w=null,h=null where id=?1", [p.id]).map_err(err)?;
    let shared: bool = tx.query_row("select exists(select 1 from files where item_id=?1 and id<>?2)", [p.item, p.id], |r| r.get(0)).map_err(err)?;
    let item = if shared { own_entry(tx, p.id, p.item)? } else { p.item };
    fresh_look(tx, item).map(|_| item)
}

/// The file gets an entry of its own, with the same tags. Its copies stay as they were.
fn own_entry(tx: &Connection, id: i64, item: i64) -> Res<i64> {
    tx.execute("insert into items(kind,title,details,date,code,director,added,favorite,organized,rating) select kind,title,details,date,code,director,added,favorite,organized,rating from items where id=?1", [item]).map_err(err)?;
    let new = tx.last_insert_rowid();
    tx.execute("insert into item_tags(item_id,tag_id,src) select ?2,tag_id,src from item_tags where item_id=?1", [item, new]).map_err(err)?;
    tx.execute("insert into not_tags(item_id,tag_id) select ?2,tag_id from not_tags where item_id=?1", [item, new]).map_err(err)?;
    tx.execute("update files set item_id=?2,main=1 where id=?1", [id, new]).map_err(err)?;
    tx.execute("update files set main=1 where id=(select min(id) from files where item_id=?1) and not exists(select 1 from files where item_id=?1 and main=1)", [item]).map_err(err)?;
    Ok(new)
}

/// A deleted copy of a video is back. If the copies that stayed were changed meanwhile, it isn't one of
/// them any more.
pub fn apart(tx: &Connection, id: i64) -> Res<()> {
    let item: Option<i64> = tx
        .query_row("select f.item_id from files f where f.id=?1 and f.oshash is not null and exists(select 1 from files g where g.item_id=f.item_id and g.id<>f.id and g.missing=0 and g.oshash is not null)
            and not exists(select 1 from files g where g.item_id=f.item_id and g.id<>f.id and g.missing=0 and g.oshash=f.oshash and g.size=f.size)", [id], |r| r.get(0))
        .optional()
        .map_err(err)?;
    let Some(item) = item else { return Ok(()) };
    let new = own_entry(tx, id, item)?;
    fresh_look(tx, new)
}

/// A copy that's kept by itself from now on (safe.rs).
pub fn on_its_own(tx: &Connection, id: i64, item: i64) -> Res<()> {
    let new = own_entry(tx, id, item)?;
    fresh_look(tx, new)
}

/// The entry's cover and automatic tags are made again.
fn fresh_look(tx: &Connection, item: i64) -> Res<()> {
    tx.execute("update items set media=media&~?2 where id=?1", params![item, HAS_COVER | HAS_PREVIEW | HAS_SPRITE | TRIED]).map_err(err)?;
    for sql in ["delete from auto.found where item_id=?1", "delete from auto.prints where item_id=?1", "delete from auto.alike where a=?1 or b=?1"] {
        tx.execute(sql, [item]).map_err(err)?;
    }
    Ok(())
}

pub fn ms(t: std::io::Result<std::time::SystemTime>) -> i64 {
    t.ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64)
}

pub fn created(m: &std::fs::Metadata) -> Option<i64> {
    m.created().ok().map(|t| ms(Ok(t)))
}

/// When a file was changed and made, so that it can say the same after it was kept and brought back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dates {
    pub mtime: i64,
    pub btime: Option<i64>,
}

impl Dates {
    pub fn now() -> Dates {
        let now = db::now();
        Dates { mtime: now, btime: Some(now) }
    }

    pub fn of(m: &std::fs::Metadata) -> Dates {
        Dates { mtime: ms(m.modified()), btime: created(m) }
    }

    /// Gives them to a file. If that doesn't work, it only looks newer than it is.
    pub fn give(&self, f: &std::fs::File) {
        let at = |ms: i64| std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms.max(0) as u64);
        #[allow(unused_mut)]
        let mut all = std::fs::FileTimes::new().set_modified(at(self.mtime));
        #[cfg(windows)]
        if let Some(b) = self.btime {
            all = std::os::windows::fs::FileTimesExt::set_created(all, at(b));
        }
        let _ = f.set_times(all);
    }

    /// The same for a file that's there already.
    pub fn give_to(&self, path: &Path) {
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(path) {
            self.give(&f);
        }
    }
}

/* ---------- older versions ---------- */

/// Keeps a copy of the picture at `path` as an older version of file `id`, and reads it back.
fn keep(lib: &Lib, id: i64, path: &Path) -> Res<()> {
    let read = |e| format!("Couldn't read {}: {e}", path.display());
    let when = Dates::of(&path.metadata().map_err(read)?);
    let plain = std::fs::read(path).map_err(read)?;
    let ext = ext_of(&path.file_name().unwrap_or_default().to_string_lossy());
    let ext = if ext.is_empty() || !ext.bytes().all(|b| b.is_ascii_alphanumeric()) { "bin".to_string() } else { ext };
    keep_this(lib, id, &ext, &plain, when)
}

/// The kept file has the dates of the picture, encrypted or not.
fn keep_this(lib: &Lib, id: i64, ext: &str, plain: &[u8], when: Dates) -> Res<()> {
    std::fs::create_dir_all(lib.media(OLDER)).map_err(err)?;
    let mut at = db::now();
    let rel = loop {
        let rel = format!("{OLDER}/{id}.{at}.{ext}");
        let sealed = lib.media(&format!("{rel}.{}", db::PICTURE));
        if !lib.media(&rel).exists() && !sealed.exists() {
            break rel;
        }
        at += 1;
    };
    // With Maximum security on, it's never on the disk as it is.
    let to = match lib.keys() {
        Some(k) => {
            let to = lib.media(&format!("{rel}.{}", db::PICTURE));
            vault::write_whole(&to, &vault::seal_picture(&k, &rel, plain)?)?;
            to
        }
        None => {
            vault::write_whole(&lib.media(&rel), plain)?;
            lib.media(&rel)
        }
    };
    if lib.picture(&rel).as_deref() != Some(plain) {
        return Err("The picture as it was couldn't be kept, so nothing was changed.".into());
    }
    when.give_to(&to);
    Ok(())
}

#[derive(Serialize)]
pub struct Older {
    /// "v:<blob>" for one in the vault's bin, "k:<name>" for one in `media/older`.
    key: String,
    at: i64,
    ext: String,
}

/// The older versions of picture `id`, newest first.
pub fn older(lib: &Lib, id: i64) -> Res<Vec<Older>> {
    let p = pic(lib, id)?;
    may(lib, &p)?;
    let mut all: Vec<Older> = Vec::new();
    {
        let db = lib.db();
        let mut st = db.prepare("select blob,at from vault_trash where file_id=?1 and replaced=1 and at>0").map_err(err)?;
        let rows = st.query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))).map_err(err)?;
        for (blob, at) in rows.flatten() {
            if secure::blob_path(&db, &blob).is_some_and(|p| p.is_file()) {
                all.push(Older { key: format!("v:{blob}"), at, ext: String::new() });
            }
        }
    }
    for (name, at, ext) in kept(lib).into_iter().filter(|k| k.0.starts_with(&format!("{id}.")) && is_of(lib, id, k.1)) {
        all.push(Older { key: format!("k:{name}"), at, ext });
    }
    all.sort_by_key(|o| -o.at);
    Ok(all)
}

/// Was an older version, kept at `at`, made of the file that has this number now? A library that came from a backup
/// gives numbers again that it had given since. Such a file is newer than the version. (Not so if its own date can't
/// be right.)
pub fn is_of(lib: &Lib, id: i64, at: i64) -> bool {
    let again = lib.meta(AGAIN).is_some_and(|t| t.split(',').filter_map(|e| e.split_once('|')).any(|(last, when)| last.parse().is_ok_and(|l: i64| id > l) && when.parse().is_ok_and(|w: i64| at <= w)));
    !again && lib.db().query_row("select added from files where id=?1", [id], |r| r.get::<_, i64>(0)).is_ok_and(|added| added <= at || added > db::now())
}

/// "900|1797000000000": a library whose last file had number 900 was put back then. Higher ones were given again, so
/// what was kept before then isn't theirs, whatever date they have.
pub const AGAIN: &str = "numbers_again";

pub fn begin_anew(db: &Connection) -> Res<()> {
    let last: i64 = db.query_row("select coalesce(max(id),0) from files", [], |r| r.get(0)).map_err(err)?;
    let all: Option<String> = db.query_row("select value from meta where key=?1", [AGAIN], |r| r.get(0)).optional().map_err(err)?;
    let mut all: Vec<String> = all.iter().flat_map(|t| t.split(',')).filter(|e| e.split_once('|').is_some_and(|e| e.0 != last.to_string())).map(str::to_string).collect();
    all.push(format!("{last}|{}", db::now()));
    db.execute("insert or replace into meta values(?1,?2)", [AGAIN, &all.join(",")]).map(|_| ()).map_err(err)
}

/// Everything in `media/older`: its name (without the sealed ending), time and kind.
pub fn kept(lib: &Lib) -> Vec<(String, i64, String)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(lib.media(OLDER)).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        let name = n.strip_suffix(&format!(".{}", db::PICTURE)).unwrap_or(&n).to_string();
        let mut parts = name.split('.');
        let (Some(_), Some(at), Some(ext), None) = (parts.next().and_then(|i| i.parse::<i64>().ok()), parts.next().and_then(|a| a.parse::<i64>().ok()), parts.next(), parts.next()) else { continue };
        let ext = ext.to_string();
        out.push((name, at, ext));
    }
    out
}

/// The dates of the picture that's kept as this in `media/older`.
pub fn kept_dates(lib: &Lib, name: &str) -> Dates {
    let at = lib.media(&format!("{OLDER}/{name}"));
    let sealed = lib.media(&format!("{OLDER}/{name}.{}", db::PICTURE));
    at.metadata().or_else(|_| sealed.metadata()).map_or_else(|_| Dates::now(), |m| Dates::of(&m))
}

/// An older version's picture, its kind and its dates.
pub fn older_bytes(lib: &Lib, id: i64, key: &str) -> Res<(Vec<u8>, String, Dates)> {
    let p = pic(lib, id)?;
    may(lib, &p)?;
    let gone = || "That older version isn't there any more.".to_string();
    if let Some(blob) = key.strip_prefix("v:") {
        let keys = lib.keys().ok_or("The vault is shut.")?;
        let at = {
            let db = lib.db();
            let ours: bool = db.query_row("select exists(select 1 from vault_trash where blob=?1 and file_id=?2 and replaced=1)", params![blob, id], |r| r.get(0)).map_err(err)?;
            if !ours {
                return Err(gone());
            }
            secure::blob_path(&db, blob).ok_or_else(gone)?
        };
        let mut s = vault::Sealed::open(&keys, &at)?;
        let ext = ext_of(&s.meta.path);
        return Ok((s.all().map_err(err)?, ext, Dates { mtime: s.meta.mtime, btime: s.meta.btime }));
    }
    let name = key.strip_prefix("k:").ok_or_else(gone)?;
    let (_, _, ext) = kept(lib).into_iter().find(|k| k.0 == name && name.starts_with(&format!("{id}.")) && is_of(lib, id, k.1)).ok_or_else(gone)?;
    Ok((lib.picture(&format!("{OLDER}/{name}")).ok_or_else(gone)?, ext, kept_dates(lib, name)))
}

/// Brings an older version back. The picture as it is now becomes an older version itself.
pub fn bring_back(lib: &Lib, id: i64, key: &str) -> Res<i64> {
    let (bytes, ext, when) = older_bytes(lib, id, key)?;
    // Exactly as it was kept: any kind of picture, with its own photo information.
    let mtime = put(lib, id, bytes, &ext.to_ascii_lowercase(), Some(when))?;
    // It's the picture now, so its older copy can go.
    if let Some(name) = key.strip_prefix("k:") {
        let _ = std::fs::remove_file(lib.media(&format!("{OLDER}/{name}")));
        let _ = std::fs::remove_file(lib.media(&format!("{OLDER}/{name}.{}", db::PICTURE)));
    }
    Ok(mtime)
}

/// When a library opens: older versions past their 30 days go, and a picture that was being written
/// when Hizou was stopped is cleared away. (An encrypted library does this once it's open: secure.rs.)
pub fn tidy_up(lib: &Lib) {
    forget_old(lib);
    for dir in lib.meta("editing").into_iter().chain(crate::clip::unfinished_in(lib)) {
        secure::sweep(Path::new(&dir));
    }
    let _ = lib.set_meta("editing", None);
    let _ = lib.set_meta(crate::clip::CUTTING, None);
}

/// Deletes older versions that waited 30 days. (Those in the vault's bin go with it: secure.rs.)
pub fn forget_old(lib: &Lib) {
    let limit = lib.expires_before().unwrap_or(0);
    let now = db::now();
    for e in std::fs::read_dir(lib.media(OLDER)).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        let at = n.split('.').nth(1).and_then(|a| a.parse::<i64>().ok());
        if at.is_some_and(|a| (db::SANE..limit).contains(&a)) || n.ends_with(".partial") {
            let _ = std::fs::remove_file(e.path());
        } else if now >= db::SANE && at.is_some_and(|a| a < db::SANE || a > now + db::DAY) {
            // Kept while the clock was wrong: the 30 days begin now. (Each is sealed to its name, so it's
            // kept again under the right one, and goes only when that was read back.)
            let name = n.strip_suffix(&format!(".{}", db::PICTURE)).unwrap_or(&n);
            let part: Vec<&str> = name.split('.').collect();
            // An ordinary one only needs the new name. (A video is far too big to read it all. With Maximum
            // security on, secure::tidy puts those in the vault, and pictures are sealed here.)
            let video = crate::scan::kind_of(name) == Some(db::VIDEO);
            if let (&[id, _, ext], true) = (&part[..], name == n && (video || lib.keys().is_none())) {
                let _ = (now..now + 1000).map(|at| lib.media(&format!("{OLDER}/{id}.{at}.{ext}"))).find(|to| !to.exists()).map(|to| vault::move_new(&e.path(), &to));
                continue;
            }
            if let (&[id, _, ext], Some(b)) = (&part[..], lib.picture(&format!("{OLDER}/{name}"))) {
                if id.parse().is_ok_and(|id| keep_this(lib, id, ext, &b, kept_dates(lib, name)).is_ok()) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }
}

/* ---------- for the page ---------- */

#[tauri::command(async)]
pub fn edit_source(lib: State<Lib>, id: i64) -> Res<tauri::ipc::Response> {
    source(&lib, id).map(tauri::ipc::Response::new)
}

/// The finished picture comes as it is, with `file` and `ext` in the headers.
#[tauri::command]
pub async fn edit_save(app: tauri::AppHandle, request: tauri::ipc::Request<'_>) -> Res<i64> {
    use tauri::Manager;
    let head = |k: &str| request.headers().get(k).and_then(|v| v.to_str().ok()).map(str::to_string);
    let id: i64 = head("file").and_then(|v| v.parse().ok()).ok_or("Which picture?")?;
    let ext = head("ext").ok_or("What kind of picture?")?;
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else { return Err("The picture didn't arrive.".into()) };
    let bytes = bytes.clone();
    tauri::async_runtime::spawn_blocking(move || save(&app.state::<Lib>(), id, bytes, &ext).inspect_err(|e| crate::trouble::job(Problem::Edit, e))).await.map_err(err)?
}

#[cfg_attr(not(mobile), allow(dead_code))]
/// The same on the phone, where the page can't send bytes as they are: they come as base64 text.
#[tauri::command(async)]
pub fn edit_save_text(lib: State<Lib>, id: i64, ext: String, data: String) -> Res<i64> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data.as_bytes()).map_err(|_| "The picture didn't arrive whole.".to_string())?;
    drop(data);
    save(&lib, id, bytes, &ext).inspect_err(|e| crate::trouble::job(Problem::Edit, e))
}

#[tauri::command(async)]
pub fn edit_older(lib: State<Lib>, id: i64) -> Res<Vec<Older>> {
    older(&lib, id)
}

#[tauri::command(async)]
pub fn edit_older_picture(lib: State<Lib>, id: i64, key: String) -> Res<tauri::ipc::Response> {
    older_bytes(&lib, id, &key).map(|b| tauri::ipc::Response::new(b.0))
}

#[tauri::command(async)]
pub fn edit_bring_back(lib: State<Lib>, id: i64, key: String) -> Res<i64> {
    bring_back(&lib, id, &key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secure::{Go, COPY, ONLY};
    use crate::vault::KeyFile;
    use std::sync::Arc;

    const QUIET: Go = Go { say: &|_, _| {}, stop: &|| false };

    /// A picture of one colour, in the kind `ext` says.
    fn picture(ext: &str, shade: u8, w: u32) -> Vec<u8> {
        let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(w, 20, image::Rgb([shade, 100, 200])));
        let mut out = std::io::Cursor::new(Vec::new());
        let f = match ext {
            "png" => image::ImageFormat::Png,
            "bmp" => image::ImageFormat::Bmp,
            "webp" => image::ImageFormat::WebP,
            _ => image::ImageFormat::Jpeg,
        };
        img.write_to(&mut out, f).unwrap();
        out.into_inner()
    }

    struct Set {
        base: PathBuf,
        lib: Lib,
        pics: PathBuf,
    }

    fn set(name: &str) -> Set {
        let base = std::env::temp_dir().join(format!("hizou-edit-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let pics = base.join("pics");
        std::fs::create_dir_all(&pics).unwrap();
        std::fs::write(pics.join("sea.png"), picture("png", 10, 30)).unwrap();
        std::fs::write(pics.join("old.bmp"), picture("bmp", 20, 30)).unwrap();
        std::fs::write(pics.join("clip.mp4"), vec![1u8; 5000]).unwrap();
        let lib = Lib::open(&base.join("data")).unwrap();
        lib.db().execute("insert into roots(path) values(?1)", [pics.to_string_lossy()]).unwrap();
        scan(&lib);
        lib.db().execute_batch(&format!("update items set media={TRIED}|1; insert into tags(name) values('beach'); insert into item_tags(item_id,tag_id) select item_id,1 from files where name='sea.png'; update items set favorite=1;")).unwrap();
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
    fn on(s: &Set, guard: i64) -> Arc<vault::Keys> {
        let (file, keys) = KeyFile::create("a good password", "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01").unwrap();
        let keys = Arc::new(keys);
        secure::encrypt_library(&s.lib, &file, keys.clone()).unwrap();
        secure::tidy(&s.lib, &|_, _, _| {}, &|| false).unwrap();
        secure::use_dir(&s.lib, &s.base.join("vault")).unwrap();
        s.lib.db().execute("update roots set guard=?1", [guard]).unwrap();
        keys
    }
    /// Every file in `media/older`, as it is on the disk.
    fn kept_files(s: &Set) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(s.lib.media(OLDER)).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    #[test]
    fn an_edit_takes_the_place_and_the_old_one_is_kept() {
        let s = set("plain");
        let sea = id(&s.lib, "sea.png");
        let (before, after) = (std::fs::read(s.pics.join("sea.png")).unwrap(), picture("png", 99, 40));
        save(&s.lib, sea, after.clone(), "png").unwrap();
        assert_eq!(std::fs::read(s.pics.join("sea.png")).unwrap(), after);
        // The same entry, with its tags and favorite. Its cover and details are made again.
        assert_eq!(n(&s.lib, &format!("select count(*) from item_tags t join files f on f.item_id=t.item_id where f.id={sea}")), 1);
        assert_eq!(n(&s.lib, &format!("select i.favorite+(i.media&{HAS_COVER})+coalesce(f.w,0) from files f join items i on i.id=f.item_id where f.id={sea}")), 1);
        assert_eq!(n(&s.lib, &format!("select size from files where id={sea}")), after.len() as i64);
        let old = older(&s.lib, sea).unwrap();
        assert_eq!(old.len(), 1);
        let was = older_bytes(&s.lib, sea, &old[0].key).unwrap();
        assert_eq!((was.0, was.1.as_str()), (before.clone(), "png"));
        // Nothing left over, and looking through the folders finds nothing new.
        assert_eq!(std::fs::read_dir(&s.pics).unwrap().count(), 3);
        assert_eq!(scan(&s.lib), crate::scan::Summary::default());

        // Bringing it back keeps the edited one.
        bring_back(&s.lib, sea, &old[0].key).unwrap();
        assert_eq!(std::fs::read(s.pics.join("sea.png")).unwrap(), before);
        let old = older(&s.lib, sea).unwrap();
        assert_eq!(old.len(), 1);
        assert_eq!(older_bytes(&s.lib, sea, &old[0].key).unwrap().0, after);
    }

    #[test]
    fn another_kind_of_file_is_saved_as_jpeg() {
        let s = set("kind");
        std::fs::write(s.pics.join("old.jpg"), b"someone else's").unwrap();
        scan(&s.lib);
        let bmp = id(&s.lib, "old.bmp");
        let before = std::fs::read(s.pics.join("old.bmp")).unwrap();
        save(&s.lib, bmp, picture("jpg", 5, 30), "jpg").unwrap();
        assert!(!s.pics.join("old.bmp").exists());
        assert_eq!(std::fs::read(s.pics.join("old.jpg")).unwrap(), b"someone else's");
        assert!(s.pics.join("old (2).jpg").is_file());
        assert_eq!(n(&s.lib, &format!("select count(*) from files where id={bmp} and name='old (2).jpg'")), 1);
        let old = older(&s.lib, bmp).unwrap();
        let was = older_bytes(&s.lib, bmp, &old[0].key).unwrap();
        assert_eq!((was.0, was.1.as_str()), (before.clone(), "bmp"));
        assert_eq!(scan(&s.lib), crate::scan::Summary::default());
        // It comes back exactly as it was, as a BMP again.
        bring_back(&s.lib, bmp, &old[0].key).unwrap();
        assert_eq!(std::fs::read(s.pics.join("old (2).bmp")).unwrap(), before);
        assert!(!s.pics.join("old (2).jpg").exists());
        assert_eq!(n(&s.lib, &format!("select count(*) from files where id={bmp} and name='old (2).bmp'")), 1);
        assert_eq!(scan(&s.lib), crate::scan::Summary::default());
    }

    #[test]
    fn what_isnt_a_proper_picture_is_refused() {
        let s = set("refused");
        let (sea, clip) = (id(&s.lib, "sea.png"), id(&s.lib, "clip.mp4"));
        let before = std::fs::read(s.pics.join("sea.png")).unwrap();
        assert!(save(&s.lib, sea, b"not a picture".to_vec(), "png").is_err());
        assert!(save(&s.lib, sea, picture("jpg", 1, 10), "png").is_err());
        assert!(save(&s.lib, sea, picture("png", 1, 10), "gif").is_err());
        assert!(save(&s.lib, clip, picture("png", 1, 10), "png").is_err());
        s.lib.db().execute("update roots set private=1", []).unwrap();
        s.lib.unlocked.store(false, Ordering::Relaxed);
        assert!(save(&s.lib, sea, picture("png", 1, 10), "png").is_err());
        assert!(older(&s.lib, sea).is_err());
        assert_eq!(std::fs::read(s.pics.join("sea.png")).unwrap(), before);
        assert!(kept_files(&s).is_empty());
    }

    #[test]
    fn with_maximum_security_the_old_one_is_kept_encrypted() {
        let s = set("sealed");
        on(&s, 0);
        let sea = id(&s.lib, "sea.png");
        let before = std::fs::read(s.pics.join("sea.png")).unwrap();
        save(&s.lib, sea, picture("png", 77, 30), "png").unwrap();
        let files = kept_files(&s);
        assert_eq!(files.len(), 1);
        assert!(files[0].ends_with(".hzp"));
        assert!(!std::fs::read(s.lib.media(&format!("{OLDER}/{}", files[0]))).unwrap().windows(4).any(|w| w == &before[..4]));
        let old = older(&s.lib, sea).unwrap();
        assert_eq!(older_bytes(&s.lib, sea, &old[0].key).unwrap().0, before);
    }

    #[test]
    fn an_encrypted_copy_follows_the_edit() {
        let s = set("copy");
        on(&s, COPY);
        assert_eq!(secure::encrypt(&s.lib, &QUIET).unwrap().done, 3);
        let sea = id(&s.lib, "sea.png");
        let old_blob: String = s.lib.db().query_row("select blob from files where id=?1", [sea], |r| r.get(0)).unwrap();
        let after = picture("png", 55, 30);
        save(&s.lib, sea, after, "png").unwrap();
        // The encrypted copy of what it was is the older version: no other copy is made.
        assert!(kept_files(&s).is_empty());
        let old = older(&s.lib, sea).unwrap();
        assert_eq!(old.len(), 1);
        assert_eq!(old[0].key, format!("v:{old_blob}"));
        // And the new one has its own encrypted copy already.
        let blob: String = s.lib.db().query_row("select blob from files where id=?1", [sea], |r| r.get(0)).unwrap();
        assert_ne!(blob, old_blob);
        assert!(secure::same_as(&s.lib, sea, &s.pics.join("sea.png")));
    }

    /// `sea.png` was changed and made years ago, and the library knows.
    fn long_ago(s: &Set) -> (i64, Dates) {
        let at = s.pics.join("sea.png");
        Dates { mtime: 1_577_880_000_123, btime: Some(1_546_344_000_456) }.give_to(&at);
        scan(&s.lib);
        s.lib.db().execute(&format!("update items set media={TRIED}|1"), []).unwrap();
        let sea = id(&s.lib, "sea.png");
        let then = Dates::of(&at.metadata().unwrap());
        assert_eq!((then.mtime, known(&s.lib, sea)), (1_577_880_000_123, then));
        #[cfg(windows)]
        assert_eq!(then.btime, Some(1_546_344_000_456));
        (sea, then)
    }
    fn known(lib: &Lib, id: i64) -> Dates {
        lib.db().query_row("select mtime,btime from files where id=?1", [id], |r| Ok(Dates { mtime: r.get(0)?, btime: r.get(1)? })).unwrap()
    }

    #[test]
    fn what_comes_back_has_its_dates_again() {
        let s = set("dates");
        let (sea, then) = long_ago(&s);
        let at = s.pics.join("sea.png");
        let now = |s: &Set| (Dates::of(&at.metadata().unwrap()), known(&s.lib, sea));
        save(&s.lib, sea, picture("png", 55, 30), "png").unwrap();
        assert!(now(&s).0.mtime > then.mtime, "the edited one is new");
        bring_back(&s.lib, sea, &older(&s.lib, sea).unwrap()[0].key).unwrap();
        assert_eq!(now(&s), (then, then));
        assert_eq!(scan(&s.lib), Default::default());
        // Kept, then encrypted with the library, kept again, and decrypted with it.
        save(&s.lib, sea, picture("png", 56, 30), "png").unwrap();
        let first = |s: &Set| older(&s.lib, sea).unwrap().into_iter().map(|o| o.key).find(|k| kept_dates(&s.lib, &k[2..]) == then);
        assert!(first(&s).is_some());
        on(&s, 0);
        assert!(kept_files(&s).iter().all(|n| n.ends_with(".hzp")) && first(&s).is_some(), "{:?}", kept_files(&s));
        bring_back(&s.lib, sea, &first(&s).unwrap()).unwrap();
        assert_eq!(now(&s), (then, then));
        save(&s.lib, sea, picture("png", 57, 30), "png").unwrap();
        assert_eq!(secure::decrypt_library(&s.lib, &|_, _, _| {}).unwrap(), 0);
        assert!(kept_files(&s).iter().all(|n| n.ends_with(".png")));
        // The file is gone, so it comes back out of the bin as one of its own.
        let key = first(&s).unwrap();
        std::fs::remove_file(&at).unwrap();
        scan(&s.lib);
        assert_eq!(crate::trash::restore(&s.lib, &[key], &|_| Vec::new()).unwrap().done, 1);
        // (Windows gives a name that was free for a moment its old date of creation again.)
        assert_eq!(Dates::of(&at.metadata().unwrap()).mtime, then.mtime);
    }

    #[test]
    fn what_comes_back_in_the_vault_has_its_dates_again() {
        for guard in [COPY, ONLY] {
            let s = set(&format!("dates-{guard}"));
            let (sea, then) = long_ago(&s);
            on(&s, guard);
            assert_eq!(secure::encrypt(&s.lib, &QUIET).unwrap().done, 3);
            if guard == ONLY {
                let sum = secure::remove_originals(&s.lib, 0, true, &QUIET).unwrap();
                assert_eq!(sum.done, 3, "{:?}", sum.why);
            }
            save(&s.lib, sea, picture("png", 55, 30), "png").unwrap();
            assert!(known(&s.lib, sea).mtime > then.mtime);
            bring_back(&s.lib, sea, &older(&s.lib, sea).unwrap()[0].key).unwrap();
            assert_eq!(known(&s.lib, sea), then);
            let meta = secure::open(&s.lib, sea).unwrap().meta;
            assert_eq!(Dates { mtime: meta.mtime, btime: meta.btime }, then);
            assert_eq!(secure::put_back(&s.lib, 1, &QUIET).unwrap().failed, 0);
            assert_eq!(Dates::of(&s.pics.join("sea.png").metadata().unwrap()).mtime, then.mtime);
        }
    }

    #[test]
    fn while_the_original_is_away_nothing_is_edited() {
        let s = set("away");
        on(&s, COPY);
        assert_eq!(secure::encrypt(&s.lib, &QUIET).unwrap().done, 3);
        let sea = id(&s.lib, "sea.png");
        let (blob, before) = (|| s.lib.db().query_row("select blob from files where id=?1", [sea], |r| r.get::<_, String>(0)).unwrap(), source(&s.lib, sea).unwrap());
        let was = blob();
        // The drive isn't connected.
        std::fs::rename(&s.pics, s.base.join("away")).unwrap();
        assert!(save(&s.lib, sea, picture("png", 55, 30), "png").unwrap_err().contains("can't be reached"));
        assert_eq!((blob(), source(&s.lib, sea).unwrap()), (was, before.clone()));
        // Connected again, it's edited there.
        std::fs::rename(s.base.join("away"), &s.pics).unwrap();
        let after = picture("png", 55, 30);
        save(&s.lib, sea, after.clone(), "png").unwrap();
        assert_eq!(std::fs::read(s.pics.join("sea.png")).unwrap(), after);
        // Somebody emptied the folder: there's nothing to wait for.
        for f in std::fs::read_dir(&s.pics).unwrap().flatten() {
            std::fs::remove_file(f.path()).unwrap();
        }
        save(&s.lib, sea, before, "png").unwrap();
    }

    #[test]
    fn after_an_edit_the_backup_is_behind() {
        for guard in [COPY, ONLY] {
            let s = set(&format!("behind-{guard}"));
            on(&s, guard);
            assert_eq!(secure::encrypt(&s.lib, &QUIET).unwrap().done, 3);
            if guard == ONLY {
                assert_eq!(secure::remove_originals(&s.lib, 0, true, &QUIET).unwrap().done, 3);
            }
            secure::back_up(&s.lib, &s.base.join("spare"), &QUIET).unwrap();
            assert!(s.lib.meta("vault_newer").is_none());
            save(&s.lib, id(&s.lib, "sea.png"), picture("png", 55, 30), "png").unwrap();
            assert_eq!(s.lib.meta("vault_newer").as_deref(), Some("1"));
            // The same for one that's new in there.
            secure::back_up(&s.lib, &s.base.join("spare"), &QUIET).unwrap();
            assert!(s.lib.meta("vault_newer").is_none());
            secure::seal_new(&s.lib, &s.pics.join("new.png"), &s.pics.to_string_lossy(), &picture("png", 77, 30), Dates::now()).unwrap();
            assert_eq!(s.lib.meta("vault_newer").as_deref(), Some("1"));
        }
    }

    #[test]
    fn a_picture_only_hizou_has_stays_that_way() {
        let s = set("only");
        on(&s, ONLY);
        assert_eq!(secure::encrypt(&s.lib, &QUIET).unwrap().done, 3);
        assert_eq!(secure::remove_originals(&s.lib, 0, true, &QUIET).unwrap().done, 3);
        let sea = id(&s.lib, "sea.png");
        let before = source(&s.lib, sea).unwrap();
        let after = picture("webp", 33, 30);
        save(&s.lib, sea, after.clone(), "webp").unwrap();
        // Nothing appears in the folder, and the name says what it is now.
        assert!(!s.pics.join("sea.png").exists() && !s.pics.join("sea.webp").exists());
        assert_eq!(n(&s.lib, &format!("select count(*) from files where id={sea} and name='sea.webp' and original=0 and blob is not null")), 1);
        assert_eq!(source(&s.lib, sea).unwrap(), after);
        assert!(kept_files(&s).is_empty());
        let old = older(&s.lib, sea).unwrap();
        let was = older_bytes(&s.lib, sea, &old[0].key).unwrap();
        assert_eq!((was.0, was.1.as_str()), (before.clone(), "png"));
        bring_back(&s.lib, sea, &old[0].key).unwrap();
        assert_eq!(source(&s.lib, sea).unwrap(), before);
        assert_eq!(older(&s.lib, sea).unwrap().len(), 2);
        assert_eq!(scan(&s.lib).added, 0);
        assert!(!s.pics.join("sea.png").exists());
    }

    #[test]
    fn cut_off_anywhere_nothing_is_lost() {
        let s = set("cut");
        let sea = id(&s.lib, "sea.png");
        let before = std::fs::read(s.pics.join("sea.png")).unwrap();
        // After the old one was kept: only an extra older version.
        keep(&s.lib, sea, &s.pics.join("sea.png")).unwrap();
        assert_eq!(scan(&s.lib), crate::scan::Summary::default());
        assert_eq!(std::fs::read(s.pics.join("sea.png")).unwrap(), before);
        // Half-way through writing: swept up the next time.
        let half = vault::unfinished(&s.pics.join("sea.png")).unwrap();
        std::fs::write(&half, b"half").unwrap();
        s.lib.set_meta("editing", Some(&s.pics.to_string_lossy())).unwrap();
        secure::sweep_all(&s.lib);
        assert!(!half.exists());
        assert_eq!(std::fs::read_dir(&s.pics).unwrap().count(), 3);
        // After the new one took its place, before the library was told: it's found as changed.
        std::fs::write(s.pics.join("sea.png"), picture("png", 1, 50)).unwrap();
        assert_eq!(scan(&s.lib).changed, 1);
        assert_eq!(older_bytes(&s.lib, sea, &older(&s.lib, sea).unwrap()[0].key).unwrap().0, before);
    }

    #[test]
    fn a_library_without_a_vault_is_tidied_too() {
        let s = set("tidy");
        let half = vault::unfinished(&s.pics.join("sea.png")).unwrap();
        std::fs::write(&half, b"half").unwrap();
        s.lib.set_meta("editing", Some(&s.pics.to_string_lossy())).unwrap();
        tidy_up(&s.lib);
        assert!(!half.exists());
        assert_eq!(s.lib.meta("editing"), None);
        assert_eq!(std::fs::read_dir(&s.pics).unwrap().count(), 3);
    }

    #[test]
    fn older_versions_go_after_30_days() {
        let s = set("days");
        let sea = id(&s.lib, "sea.png");
        save(&s.lib, sea, picture("png", 2, 30), "png").unwrap();
        let name = kept_files(&s).pop().unwrap();
        forget_old(&s.lib);
        assert_eq!(kept_files(&s).len(), 1);
        let old = format!("{sea}.{}.png", db::now() - KEPT - 1000);
        std::fs::rename(s.lib.media(&format!("{OLDER}/{name}")), s.lib.media(&format!("{OLDER}/{old}"))).unwrap();
        forget_old(&s.lib);
        assert!(kept_files(&s).is_empty());
    }

    #[test]
    fn older_versions_with_a_wrong_date_wait_from_today() {
        for sealed in [false, true] {
            let s = set(if sealed { "wrong-sealed" } else { "wrong" });
            if sealed {
                on(&s, 0);
            }
            let sea = id(&s.lib, "sea.png");
            let was = std::fs::read(s.pics.join("sea.png")).unwrap();
            // Two of the same picture, so that they'd get the same name: one from 2010, one from next year.
            for at in [1_262_304_000_000, db::now() + 365 * db::DAY] {
                let rel = format!("{OLDER}/{sea}.{at}.png");
                std::fs::create_dir_all(s.lib.media(OLDER)).unwrap();
                match s.lib.keys() {
                    Some(k) => std::fs::write(s.lib.media(&format!("{rel}.{}", db::PICTURE)), vault::seal_picture(&k, &rel, &was).unwrap()).unwrap(),
                    None => std::fs::write(s.lib.media(&rel), &was).unwrap(),
                }
            }
            forget_old(&s.lib);
            let files = kept_files(&s);
            assert_eq!(files.len(), 2, "{files:?}");
            for n in &files {
                let at: i64 = n.split('.').nth(1).unwrap().parse().unwrap();
                assert!((at - db::now()).abs() < db::DAY);
                assert_eq!(n.ends_with(db::PICTURE), sealed);
                assert_eq!(s.lib.picture(&format!("{OLDER}/{}", n.trim_end_matches(&format!(".{}", db::PICTURE)))).unwrap(), was);
            }
            // The next time, they stay as they are.
            forget_old(&s.lib);
            assert_eq!(kept_files(&s), files);
        }
    }

    #[test]
    fn a_copy_keeps_its_entry_and_the_edited_one_its_tags() {
        let s = set("twin");
        std::fs::copy(s.pics.join("sea.png"), s.pics.join("twin.png")).unwrap();
        scan(&s.lib);
        // (Hizou knows them as the same picture.)
        s.lib.db().execute_batch("update files set item_id=(select item_id from files where name='sea.png') where name='twin.png'").unwrap();
        let (sea, twin) = (id(&s.lib, "sea.png"), id(&s.lib, "twin.png"));
        save(&s.lib, sea, picture("png", 3, 30), "png").unwrap();
        assert_ne!(n(&s.lib, &format!("select item_id from files where id={sea}")), n(&s.lib, &format!("select item_id from files where id={twin}")));
        for f in [sea, twin] {
            assert_eq!(n(&s.lib, &format!("select count(*) from item_tags t join files f on f.item_id=t.item_id where f.id={f}")), 1);
            assert_eq!(n(&s.lib, &format!("select main from files where id={f}")), 1);
        }
    }

    #[test]
    fn a_jpeg_keeps_its_photo_information() {
        let s = set("exif");
        // A JPEG with an APP1 "Exif" block: Make = "HizouCam".
        let mut tiff = b"II*\x00\x08\x00\x00\x00\x01\x00\x0f\x01\x02\x00\x09\x00\x00\x00\x1a\x00\x00\x00\x00\x00\x00\x00HizouCam\x00".to_vec();
        tiff.resize(tiff.len(), 0);
        let plain = picture("jpg", 4, 30);
        let with = [&plain[..2], &[0xFF, 0xE1], &((tiff.len() + 8) as u16).to_be_bytes(), b"Exif\0\0", &tiff, &plain[2..]].concat();
        std::fs::write(s.pics.join("cam.jpg"), &with).unwrap();
        scan(&s.lib);
        let cam = id(&s.lib, "cam.jpg");
        save(&s.lib, cam, picture("jpg", 9, 30), "jpg").unwrap();
        let now = std::fs::read(s.pics.join("cam.jpg")).unwrap();
        assert!(now.windows(8).any(|w| w == b"HizouCam"));
        // Brought back, it's byte for byte what it was: no second block of photo information.
        bring_back(&s.lib, cam, &older(&s.lib, cam).unwrap()[0].key).unwrap();
        assert_eq!(std::fs::read(s.pics.join("cam.jpg")).unwrap(), with);
    }
}
