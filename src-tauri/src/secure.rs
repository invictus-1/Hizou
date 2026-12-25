//! Maximum security: turning encryption on and off, and everything done to files because of it.
//!
//! The rules here, in this order:
//! 1. Nothing is ever deleted until its encrypted copy has been read back from the disk, opened and
//!    compared with it. Originals are compared a second time right before they go.
//! 2. Every step is finished by one small change that either happened or didn't. Hizou can be closed,
//!    crash or lose power at any point, and the next time it carries on from there.
//! 3. The library isn't the only one who knows what's in the vault. Each encrypted file says itself
//!    what it is, so the library can be filled in again from the files (`adopt`).

use crate::db::{self, err, now, Lib, HAS_COVER, HAS_PREVIEW, HAS_SPRITE, TRIED};
use crate::library::Res;
use crate::problem_list::Problem;
use crate::vault::{self, KeyFile, Keys, Meta, KEY_FILE, STOPPED};
use crate::{gate, media, safe, vfs};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};

/// Only encrypted copies, beside the originals; or encrypted and nothing else.
pub const COPY: i64 = 1;
pub const ONLY: i64 = 2;

/// Files that were deleted or replaced stay in the vault this long.
#[cfg(test)]
const KEPT: i64 = 30 * 24 * 3600 * 1000;
/// Never fills a drive to the last byte.
pub const SPARE: u64 = 1 << 30;

const README: &str = "This folder holds files that Hizou encrypted.\r\n\r\n\
Don't rename, move or delete anything in here yourself. If the originals were removed, this is the only copy.\r\n\r\n\
To open the files, start Hizou and type your password or your recovery key.\r\n\r\n\
If Hizou itself doesn't work any more, \"Hizou Rescue.exe\" gets the files back without it. It's in this folder \
and in Hizou's own folder, and installing Hizou on any PC brings it too: https://github.com/invictus-1/Hizou/releases. It needs this folder and your password or recovery key.\r\n\r\n\
If this drive was out of your hands, take Hizou Rescue.exe from a freshly installed Hizou, not from here.\r\n\r\n\
Without the password and the recovery key nobody can open these files, and that includes the people who made Hizou.\r\n";

/// The same for the folder a phone keeps its own encrypted files in.
const README_PHONE: &str = "This folder holds photos and videos that Hizou encrypted on this phone.\r\n\r\n\
Don't rename, move or delete anything in here yourself. If the originals were removed, this is the only copy.\r\n\r\n\
To open the files, start Hizou and type your password or your recovery key. If Hizou was uninstalled, install it again: it finds this folder by itself.\r\n\r\n\
A copy of this whole folder on a PC is a good backup. There, \"Hizou Rescue.exe\" opens it without Hizou. It comes with Hizou for Windows: https://github.com/invictus-1/Hizou/releases. It needs this folder and your password or recovery key.\r\n\r\n\
Without the password and the recovery key nobody can open these files, and that includes the people who made Hizou.\r\n";

/// Tells a phone's own folder from one that was copied over from a PC.
pub const ON_PHONE: &str = ".hizou on this phone";

/* ---------- reading ---------- */

/// A sealed file that's read like any other. Nothing decrypted touches the disk.
pub fn open(lib: &Lib, file: i64) -> Res<vault::Sealed> {
    let (keys, at) = sealed_at(lib, file)?;
    vault::Sealed::open(&keys, &at)
}

/// What it takes to open one, also later and more than once.
pub fn sealed_at(lib: &Lib, file: i64) -> Res<(std::sync::Arc<vault::Keys>, PathBuf)> {
    let keys = lib.keys().ok_or("The vault is shut.")?;
    let at = {
        let db = lib.db();
        let blob: Option<String> = db.query_row("select blob from files where id=?1", [file], |r| r.get(0)).map_err(err)?;
        blob.and_then(|b| blob_path(&db, &b)).ok_or("This file isn't in the vault.")?
    };
    if !at.is_file() {
        return Err(format!("The encrypted file can't be reached. Is the drive connected? {}", at.display()));
    }
    Ok((keys, at))
}

/// Is the file at `path` exactly what was sealed?
pub fn same_as(lib: &Lib, file: i64, path: &Path) -> bool {
    let sealed = open(lib, file).map(|s| s.meta.sha256).ok();
    sealed.is_some() && vault::open_held(path).ok().and_then(|mut f| vault::sha256(&mut f, &mut |_| true).ok()) == sealed
}

/// Does the library say that the ordinary file is there too? It may be on a drive that's away.
pub fn has_original(lib: &Lib, file: i64) -> Res<bool> {
    lib.db().query_row("select original from files where id=?1", [file], |r| r.get(0)).map_err(err)
}

/// Is the file at `path` exactly what was sealed, and is the encrypted one whole? For when the encrypted
/// one is about to be the only one left: it's read to its end.
pub fn holds(lib: &Lib, file: i64, path: &Path) -> bool {
    let whole = || -> Option<bool> {
        let at = { let db = lib.db(); let blob: Option<String> = db.query_row("select blob from files where id=?1", [file], |r| r.get(0)).ok()?; blob_path(&db, &blob?)? };
        let meta = vault::check(&*lib.keys()?, &at, &mut |_| true).ok()?;
        Some(vault::sha256(&mut vault::open_held(path).ok()?, &mut |_| true).ok()? == meta.sha256)
    };
    whole().unwrap_or(false)
}

/// Is the file at `path` certainly something else than what was sealed?
pub fn differs(lib: &Lib, file: i64, path: &Path) -> bool {
    open(lib, file).is_ok() && !same_as(lib, file, path)
}

/// The encrypted copy of a deleted file that waits in the bin.
const WAITING: &str = "select blob from vault_trash where file_id=?1 and replaced=0 and at>0 order by at desc,blob limit 1";

/// Is the file at `path` the deleted one whose encrypted copy waits in the bin? None if that can't be opened.
pub fn same_as_waiting(lib: &Lib, file: i64, path: &Path) -> Option<bool> {
    let at = { let db = lib.db(); let blob: String = db.query_row(WAITING, [file], |r| r.get(0)).ok()?; blob_path(&db, &blob)? };
    let meta = vault::Sealed::open(&*lib.keys()?, &at).ok()?.meta;
    Some(path.metadata().is_ok_and(|m| m.len() == meta.size) && vault::open_held(path).ok().and_then(|mut f| vault::sha256(&mut f, &mut |_| true).ok()) == Some(meta.sha256))
}

/// A deleted file was put back by somebody else, and it's the same one: its encrypted copy is its own again.
pub fn take_back(db: &Connection, file: i64) -> Res<()> {
    let in_vault: bool = db.query_row("select r.guard>0 from files f join folders d on d.id=f.folder_id join roots r on r.id=d.root_id where f.id=?1 and f.blob is null", [file], |r| r.get(0)).optional().map_err(err)?.unwrap_or(false);
    let blob: Option<String> = db.query_row(WAITING, [file], |r| r.get(0)).optional().map_err(err)?;
    if let Some(b) = blob.filter(|_| in_vault) {
        db.execute("update files set blob=?2 where id=?1", params![file, b]).map_err(err)?;
        db.execute("delete from vault_trash where blob=?1", [b]).map_err(err)?;
    }
    Ok(())
}

/// Is a file's encrypted copy gone, with the vault there to say so?
pub fn lost(lib: &Lib, file: i64) -> bool {
    let db = lib.db();
    let blob: Option<String> = db.query_row("select blob from files where id=?1", [file], |r| r.get(0)).ok().flatten();
    blob.is_some_and(|b| gone(&db, &b))
}

pub fn gone(db: &Connection, blob: &str) -> bool {
    // <vault>/files/ab/ab12….hzv
    blob_path(db, blob).is_some_and(|p| !p.exists() && p.ancestors().nth(3).is_some_and(|d| d.join("files").is_dir()))
}

/// `hzv://12` is the twelfth file's encrypted copy, for the player and its previews.
pub const PROTOCOL: &str = "hzv";
static APP: std::sync::OnceLock<AppHandle> = std::sync::OnceLock::new();

pub fn serve_from(app: &AppHandle) {
    let _ = APP.set(app.clone());
}

pub fn stream(uri: &str) -> Option<(Box<dyn crate::mpv::Stream>, u64)> {
    let lib = APP.get()?.state::<Lib>();
    if lib.gate_shut() {
        return None;
    }
    let s = open(&lib, uri.strip_prefix(PROTOCOL)?.strip_prefix("://")?.trim_end_matches('/').parse().ok()?).ok()?;
    let n = s.meta.size;
    Some((Box::new(s), n))
}

/// What the page asks for with `http://vault.localhost/media/cover/12.jpg` or `/file/12`.
pub fn answer(lib: &Lib, request: &tauri::http::Request<Vec<u8>>) -> tauri::http::Response<Vec<u8>> {
    use tauri::http::{header, Response, StatusCode};
    // Nothing is kept by the browser, and only the page itself may read it.
    let new = |code: StatusCode| Response::builder().status(code).header(header::CACHE_CONTROL, "no-store").header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*");
    let none = || new(StatusCode::NOT_FOUND).body(Vec::new()).unwrap_or_default();
    let Some((bytes, kind)) = (if lib.gate_shut() { None } else { wanted(lib, request.uri().path()) }) else { return none() };
    let all = bytes.len();
    let made = match request.headers().get(header::RANGE).and_then(|r| r.to_str().ok()).and_then(|r| range(r, all)) {
        Some((from, to)) => new(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_TYPE, kind)
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CONTENT_RANGE, format!("bytes {from}-{to}/{all}"))
            .body(bytes[from..=to].to_vec()),
        None => new(StatusCode::OK).header(header::CONTENT_TYPE, kind).header(header::ACCEPT_RANGES, "bytes").body(bytes),
    };
    made.unwrap_or_else(|_| none())
}

/// "bytes=100-" or "bytes=100-199": the first and the last byte.
fn range(r: &str, all: usize) -> Option<(usize, usize)> {
    let (from, to) = r.strip_prefix("bytes=")?.split_once('-')?;
    let from: usize = from.parse().ok()?;
    let to = if to.is_empty() { all.checked_sub(1)? } else { to.parse::<usize>().ok()?.min(all.checked_sub(1)?) };
    (from <= to).then_some((from, to))
}

fn wanted(lib: &Lib, path: &str) -> Option<(Vec<u8>, &'static str)> {
    let open_ = lib.unlocked.load(Ordering::Relaxed);
    let mut parts = path.trim_start_matches('/').split('/');
    let (what, a, b) = (parts.next()?, parts.next()?, parts.next());
    if parts.next().is_some() {
        return None;
    }
    if what == "media" {
        let name = b?;
        if !["cover", "art", "preview", "sprite", "marker"].contains(&a) || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'.') {
            return None;
        }
        let id: i64 = name.split('.').next()?.parse().ok()?;
        let sql = "select exists(select 1 from files f join folders d on d.id=f.folder_id join roots r on r.id=d.root_id where r.private and f.item_id=(case when ?2 then (select item_id from markers where id=?1) else ?1 end))";
        if !open_ && lib.db().query_row(sql, params![id, a == "marker"], |r| r.get::<_, bool>(0)).unwrap_or(true) {
            return None;
        }
        let kind = match name.rsplit_once('.').map(|x| x.1) {
            Some("mp4") => "video/mp4",
            Some("vtt") => "text/vtt",
            _ => "image/jpeg",
        };
        return Some((lib.picture(&format!("{a}/{name}"))?, kind));
    }
    if what != "file" || b.is_some() {
        return None;
    }
    let id: i64 = a.parse().ok()?;
    let private: bool = lib.db().query_row("select r.private from files f join folders d on d.id=f.folder_id join roots r on r.id=d.root_id where f.id=?1", [id], |r| r.get(0)).ok()?;
    if private && !open_ {
        return None;
    }
    let (path, sealed) = crate::library::reach(lib, id).ok()?;
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let kind = match ext.as_str() {
        "jpg" | "jpeg" | "jfif" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "heic" | "heif" if cfg!(mobile) => "",
        _ => return None,
    };
    let bytes = if sealed.is_some() { open(lib, id).ok()?.all().ok()? } else { media::whole(&path)? };
    // No browser shows these, so Android turns them into something it does.
    if kind.is_empty() {
        return Some((media::by_android(&bytes, 6000)?.0, "image/jpeg"));
    }
    Some((bytes, kind))
}

/* ---------- where things are ---------- */

pub fn vault_dirs(db: &Connection) -> Vec<(i64, PathBuf)> {
    db.prepare("select id,path from vaults order by id").and_then(|mut s| s.query_map([], |r| Ok((r.get(0)?, PathBuf::from(r.get::<_, String>(1)?))))?.collect()).unwrap_or_default()
}

/// `3/ab12….hzv` is that file in the third vault folder.
pub fn blob_path(db: &Connection, blob: &str) -> Option<PathBuf> {
    let (id, name) = blob.split_once('/')?;
    let dir: String = db.query_row("select path from vaults where id=?1", [id.parse::<i64>().ok()?], |r| r.get(0)).ok()?;
    Some(vault::place(Path::new(&dir), name))
}

/// Key files are written by one at a time, so an older one never ends up over a newer one.
static WRITING: Mutex<()> = Mutex::new(());

/// Makes `file` the key file, everywhere it's kept. At least the two places in Hizou's own folder
/// have to work.
pub fn write_keys(lib: &Lib, file: &KeyFile) -> Res<()> {
    let others = other_keys(lib);
    let _one = held(&WRITING);
    for at in gate::key_files(lib) {
        put_key(file, &at)?;
    }
    *lib.key_file.lock().unwrap_or_else(|e| e.into_inner()) = Some(file.clone());
    for at in others {
        if key_fits(file, &at, true).is_ok() {
            let _ = file.write(&at);
        }
    }
    Ok(())
}

/// In Hizou's own folder. Another vault's key file there may be the only one it has, so it's kept.
fn put_key(file: &KeyFile, at: &Path) -> Res<()> {
    if KeyFile::read(at).is_ok_and(|k| !k.same_vault(file)) {
        std::fs::rename(at, old_key(at)).map_err(|e| format!("Couldn't move {}: {e}", at.display()))?;
    }
    file.write(at)
}

/// The key file as it is right now, in a vault folder or a backup.
fn place_key(lib: &Lib, at: &Path, ours: bool) -> Res<()> {
    let _one = held(&WRITING);
    let mine = sure_keys(lib)?;
    key_fits(&mine, at, ours)?;
    mine.write(at)
}

/// Where else this vault's key file is.
fn other_keys(lib: &Lib) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = vault_dirs(&lib.db()).into_iter().filter(|d| d.0 != db::FROM_PC).map(|d| d.1).collect();
    all.extend(lib.meta("vault_backup").map(PathBuf::from));
    all.into_iter().filter(|d| d.is_dir()).map(|d| d.join(KEY_FILE)).collect()
}

/// Was the key file damaged or changed? Then a copy that wasn't puts it right, recovery key included.
pub fn mend_keys(lib: &Lib, secret: &str) -> Res<()> {
    let Some(keys) = lib.keys() else { return Ok(()) };
    let mine = gate::key_file(lib)?;
    if mine.proven(&keys) {
        return Ok(());
    }
    let good = gate::key_files(lib).into_iter().chain(other_keys(lib)).filter_map(|p| KeyFile::read(&p).ok()).filter(|k| k.same_vault(&mine) && k.proven(&keys)).max_by_key(|k| k.turn());
    let Some(good) = good else { return Ok(()) };
    let file = mine.mended(&good, &keys, secret)?;
    let Some(new) = file.unlock(secret)?.filter(|k| *k == *keys) else { return Ok(()) };
    write_keys(lib, &file)?;
    lib.new_keys(new); // every sealed file carries the recovery part
    Ok(())
}

/// The key file, if it's certainly as Hizou wrote it. Nothing new is built on another.
pub fn sure_keys(lib: &Lib) -> Res<KeyFile> {
    let file = gate::key_file(lib)?;
    if lib.keys().is_some_and(|k| file.proven(&k)) {
        return Ok(file);
    }
    Err("The file vault.key was damaged or changed, so your recovery key may not work any more. Connect your vault folder or its backup and open the gates again: Hizou puts it right from there. If that doesn't help, put everything back, turn encryption off and on again.".into())
}

/// Can our key file go there? Not in the place of another vault's, or of one nobody can read.
fn key_fits(mine: &KeyFile, at: &Path, ours: bool) -> Res<()> {
    match KeyFile::read(at) {
        Ok(k) if !k.same_vault(mine) => Err("That folder holds another vault's files. Choose a different one.".into()),
        Err(e) if at.exists() && (!ours || e == vault::NEWER) => Err(format!("{e} Choose a different folder.")),
        _ => Ok(()),
    }
}

/// Every place has the newest key file: a drive that was away when the password changed, or one whose
/// copy got lost.
fn spread_keys(lib: &Lib) {
    let others = other_keys(lib); // a drive that's asleep takes its time
    let _one = held(&WRITING);
    let Some(file) = lib.key_file.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
    if !lib.keys().is_some_and(|k| file.proven(&k)) {
        return;
    }
    for p in gate::key_files(lib) {
        if KeyFile::read(&p).ok().as_ref() != Some(&file) {
            let _ = put_key(&file, &p);
        }
    }
    for p in others {
        if KeyFile::read(&p).ok().as_ref() != Some(&file) && key_fits(&file, &p, true).is_ok() {
            let _ = file.write(&p);
        }
    }
}

/// The space left for us on a folder's drive. None if it can't be reached.
#[cfg(not(windows))]
pub fn free(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let at = dir.ancestors().find(|d| d.is_dir())?;
    let c = std::ffi::CString::new(at.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(c.as_ptr(), &mut s) } == 0).then(|| s.f_bavail as u64 * s.f_frsize as u64)
}

/// The space left for us on a folder's drive. None if it can't be reached.
#[cfg(windows)]
pub fn free(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    let at = dir.ancestors().find(|d| d.is_dir())?;
    let wide: Vec<u16> = at.as_os_str().encode_wide().chain([0]).collect();
    let mut n = 0u64;
    let ok = unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(wide.as_ptr(), &mut n, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(n)
}

/// Where new encrypted files go. Makes the folder the first time.
pub fn vault_dir(lib: &Lib) -> Res<(i64, PathBuf)> {
    let id = lib.meta("vault_dir").and_then(|v| v.parse::<i64>().ok()).ok_or("Choose a folder for the encrypted files first.")?;
    let dir = vault_dirs(&lib.db()).into_iter().find(|d| d.0 == id).ok_or("Choose a folder for the encrypted files first.")?.1;
    if !dir.is_dir() {
        return Err(format!("The vault folder can't be reached: {}", dir.display()));
    }
    // Another drive can have got its letter.
    key_fits(&gate::key_file(lib)?, &dir.join(KEY_FILE), true)?;
    if id == db::FROM_PC {
        return Err(READ_ONLY.into());
    }
    Ok((id, dir))
}

const RESCUE: &str = "Hizou Rescue.exe";
pub const READ_ONLY: &str = "That folder came from your PC, and Hizou only reads it here.";

/// The program that opens the files without Hizou, as it was installed.
fn rescue() -> Option<Vec<u8>> {
    std::fs::read(std::env::current_exe().ok()?.parent()?.join(RESCUE)).ok()
}

/// It goes where the files are, with a text about it. Somebody else may have had the drive, and people type their
/// password into this program. So every byte is compared, and what isn't Hizou's is replaced: under another name
/// first and then renamed, so that nothing is ever written through a link.
fn leave_rescue(dir: &Path, rescue: Option<&[u8]>, text: &str) -> Res<()> {
    let put = |name: &str, is: &[u8]| {
        let at = dir.join(name);
        let same = at.symlink_metadata().is_ok_and(|m| m.is_file() && m.len() == is.len() as u64) && std::fs::read(&at).is_ok_and(|b| b == is);
        if same { Ok(()) } else { vault::write_whole(&at, is) }
    };
    // (One that's running can't be replaced. Then it's done the next time.)
    let _ = rescue.map(|r| put(RESCUE, r));
    put("Read me.txt", text.as_bytes())
}

/// The same in every vault folder and backup that's there, when Hizou opens.
fn rescue_again(lib: &Lib, rescue: Option<&[u8]>) {
    let vaults = vault_dirs(&lib.db()).into_iter().filter(|d| d.0 != db::FROM_PC).map(|d| (d.1, if cfg!(mobile) { README_PHONE } else { README }));
    for (dir, text) in vaults.chain(lib.meta("vault_backup").map(|b| (PathBuf::from(b), README))).filter(|d| d.0.join(KEY_FILE).is_file()) {
        let _ = leave_rescue(&dir, rescue, text);
    }
}

/// Is what a file is stored on there right now, and may Hizou read it? Only then does a file that isn't
/// found count as gone.
pub fn reachable(path: &Path) -> bool {
    #[cfg(mobile)]
    return crate::phone::own::reachable(path);
    #[cfg(not(mobile))]
    path.ancestors().last().is_some_and(|d| d.is_dir())
}

/// Makes `dir` the vault folder for new files.
pub fn use_dir(lib: &Lib, dir: &Path) -> Res<()> {
    if !dir.is_absolute() {
        return Err("That folder can't be used.".into());
    }
    if vault_dirs(&lib.db()).iter().any(|d| d.0 == db::FROM_PC && (db::within(&dir.to_string_lossy(), &d.1.to_string_lossy()) || db::within(&d.1.to_string_lossy(), &dir.to_string_lossy()))) {
        return Err(READ_ONLY.into());
    }
    let inside: Option<String> = {
        let db = lib.db();
        let mut st = db.prepare("select path from roots where videos or images").map_err(err)?;
        let rows: Vec<String> = st.query_map([], |r| r.get(0)).map_err(err)?.flatten().collect();
        rows.into_iter().find(|r| db::within(&dir.to_string_lossy(), r))
    };
    if let Some(r) = inside {
        return Err(format!("Choose a folder outside {r}, which is in your library."));
    }
    let mine = sure_keys(lib)?;
    key_fits(&mine, &dir.join(KEY_FILE), vault_dirs(&lib.db()).iter().any(|d| d.1 == dir))?;
    std::fs::create_dir_all(dir.join("files")).map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;
    place_key(lib, &dir.join(KEY_FILE), true)?;
    #[cfg(mobile)]
    for n in [ON_PHONE, ".nomedia"] {
        vault::write_whole(&dir.join(n), b"")?;
    }
    leave_rescue(dir, rescue().as_deref(), if cfg!(mobile) { README_PHONE } else { README })?;
    let id: i64 = {
        let db = lib.db();
        db.execute("insert or ignore into vaults(path) values(?1)", [dir.to_string_lossy()]).map_err(err)?;
        db.query_row("select id from vaults where path=?1", [dir.to_string_lossy()], |r| r.get(0)).map_err(err)?
    };
    lib.set_meta("vault_dir", Some(&id.to_string()))
}

/// Was this folder made with the keys in use?
#[cfg(mobile)]
pub fn ours(lib: &Lib, dir: &Path) -> bool {
    dir.join(KEY_FILE).is_file() && sure_keys(lib).is_ok_and(|mine| key_fits(&mine, &dir.join(KEY_FILE), false).is_ok())
}

/* ---------- the library itself ---------- */

/// Are all the rows the same in both? `of` is the attached name in the first one.
fn same_rows(a: &Connection, of: &str, b: &Connection) -> Res<bool> {
    use ring::digest::{Context, SHA256};
    use rusqlite::types::ValueRef;
    let tables: Vec<String> = a.prepare(&format!("select name from {of}.sqlite_master where type='table' and name not like 'sqlite_%' order by name")).map_err(err)?.query_map([], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    let sum = |db: &Connection, from: &str| -> rusqlite::Result<Vec<u8>> {
        let mut h = Context::new(&SHA256);
        let mut st = db.prepare(&format!("select * from {from}"))?;
        let n = st.column_count();
        // Each on its own, added up, so the order they come in doesn't matter.
        let mut total = [0u64; 4];
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let mut one = Context::new(&SHA256);
            for i in 0..n {
                match r.get_ref(i)? {
                    ValueRef::Null => one.update(b"n"),
                    ValueRef::Integer(v) => one.update(&[&b"i"[..], &v.to_le_bytes()].concat()),
                    ValueRef::Real(v) => one.update(&[&b"r"[..], &v.to_le_bytes()].concat()),
                    ValueRef::Text(v) => one.update(&[&b"t"[..], &(v.len() as u64).to_le_bytes(), v].concat()),
                    ValueRef::Blob(v) => one.update(&[&b"b"[..], &(v.len() as u64).to_le_bytes(), v].concat()),
                }
            }
            for (t, c) in total.iter_mut().zip(one.finish().as_ref().chunks_exact(8)) {
                *t = t.wrapping_add(u64::from_le_bytes(c.try_into().unwrap()));
            }
        }
        total.iter().for_each(|t| h.update(&t.to_le_bytes()));
        Ok(h.finish().as_ref().to_vec())
    };
    for t in tables {
        if sum(a, &format!("{of}.\"{t}\"")).map_err(err)? != sum(b, &format!("\"{t}\"")).map_err(err)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Copies a whole database into a new file, encrypted or not, and makes sure nothing is missing.
fn convert(from: &Connection, of: &str, to: &Path, vfs: Option<&str>) -> Res<()> {
    let tmp = to.with_file_name(format!("{}.partial", to.file_name().unwrap_or_default().to_string_lossy()));
    let clear = || {
        for end in ["", "-wal", "-shm", "-journal"] {
            let _ = std::fs::remove_file(format!("{}{end}", tmp.display()));
        }
    };
    clear();
    let made = (|| -> Res<()> {
        {
            let mut dst = db::connect(&tmp, vfs)?;
            rusqlite::backup::Backup::new_with_names(from, of, &mut dst, "main").and_then(|b| b.run_to_completion(4096, Duration::ZERO, None)).map_err(err)?;
        }
        // Opened again: what counts is what's in the file.
        let dst = db::connect(&tmp, vfs)?;
        dst.execute_batch("pragma journal_mode=delete;").map_err(err)?;
        let ok: String = dst.query_row("pragma integrity_check", [], |r| r.get(0)).map_err(err)?;
        if ok != "ok" || !same_rows(from, of, &dst)? {
            return Err("The library couldn't be copied properly. Nothing was changed.".into());
        }
        drop(dst);
        let f = std::fs::OpenOptions::new().read(true).write(true).open(&tmp).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
        drop(f);
        vault::rename_flushed(&tmp, to).map_err(|e| format!("Couldn't save {}: {e}", to.display()))
    })();
    if made.is_err() {
        clear();
    }
    made
}

fn old_key(p: &Path) -> PathBuf {
    p.with_file_name(format!("{KEY_FILE} old {}", chrono::Local::now().format("%Y-%m-%d %H%M%S")))
}

/// Turns encryption on: from here on the library, its covers and its backups are encrypted. The
/// files themselves come after, when asked.
pub fn encrypt_library(lib: &Lib, file: &KeyFile, keys: Arc<Keys>) -> Res<()> {
    let vfs = vfs::register(&keys)?;
    let at = |n: &str| lib.dir.join(format!("{n}.vdb"));
    // Left over from a vault that was turned off. It isn't deleted, only put out of the way.
    for p in gate::key_files(lib).iter().filter(|p| p.exists()) {
        std::fs::rename(p, old_key(p)).map_err(|e| format!("Couldn't move {}: {e}", p.display()))?;
    }
    // Held until the new one has taken over, so nothing that's written meanwhile gets lost.
    let db = lib.db();
    {
        for n in ["library", "auto"] {
            for end in ["-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{end}", at(n).display()));
            }
        }
        let made = convert(&db, "auto", &at("auto"), Some(&vfs)).and_then(|_| convert(&db, "main", &at("library"), Some(&vfs)));
        // This is the step that counts: with the key file there, the encrypted library is the library.
        // It has to open first, or else this session would go on in one library and the next in another.
        let made = made.and_then(|_| db::open_db(&lib.dir, Some(&vfs))).and_then(|new| gate::key_files(lib).iter().try_for_each(|p| file.write(p)).map(|_| new));
        match made {
            Ok(new) => lib.swap(db, new, Some(keys))?,
            Err(e) => {
                let files = gate::key_files(lib).into_iter().chain(["library.vdb", "auto.vdb", "library.vdb-wal", "library.vdb-shm", "auto.vdb-wal", "auto.vdb-shm"].map(|n| lib.dir.join(n)));
                files.for_each(|p| drop(std::fs::remove_file(p)));
                return Err(e);
            }
        }
    }
    *lib.key_file.lock().unwrap_or_else(|e| e.into_inner()) = Some(file.clone());
    first_run(lib);
    Ok(())
}

/// Encrypts or removes everything ordinary that's still in Hizou's folder. Can be cut off anywhere
/// and done again.
pub fn tidy(lib: &Lib, say: &dyn Fn(&str, u64, u64), stop: &dyn Fn() -> bool) -> Res<()> {
    let Some(keys) = lib.keys() else { return Ok(()) };
    let vfs = vfs::register(&keys)?;
    let gone = |p: &Path| std::fs::remove_file(p).map_err(|e| format!("Couldn't delete {}: {e}", p.display()));
    let list = |d: &str| -> Vec<PathBuf> { std::fs::read_dir(lib.dir.join(d)).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect() };
    let ext = |p: &Path, x: &str| p.extension().is_some_and(|e| e == x);

    // The old library. The encrypted one has been open since, so it's good. If another program has
    // one of these open, everything else is still encrypted, and it's said at the end.
    let mut kept = Ok(());
    let old: &[&str] = if db::ordinary(&lib.dir) { &["library", "auto"] } else { &["auto"] };
    for name in old {
        for end in ["-wal", "-shm", ""] {
            let p = lib.dir.join(format!("{name}.db{end}"));
            if p.exists() {
                kept = kept.and(gone(&p));
            }
        }
    }
    // Half of an ordinary copy, from a time Hizou was cut off.
    for p in list(".").into_iter().chain(list("backups")).chain(list("archive")) {
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        // (Not the key, and what's beside the library: they may just be being written.)
        if name.contains(".partial") && !name.contains(".vdb.partial") && !name.starts_with("vault.") {
            gone(&p)?;
        }
    }
    if !lib.dir.join("library.db").exists() {
        let note = Connection::open(lib.dir.join("library.db")).map_err(err)?;
        note.execute_batch(&format!("pragma user_version={};", db::STUB)).map_err(err)?;
    }
    // Backups stay backups.
    for p in list("backups").into_iter().filter(|p| ext(p, "db")) {
        if stop() {
            return Err(STOPPED.into());
        }
        say("Encrypting your backups", 0, 0);
        let to = p.with_extension("vdb");
        // One that was damaged before can't be converted, and is kept as it is, encrypted.
        let done = to.exists() || db::open_readonly(&p).and_then(|old| convert(&old, "main", &to, Some(&vfs))).is_ok();
        if done {
            gone(&p)?;
        }
    }
    // What's left is kept as plain encrypted files: Stash's databases, damaged libraries.
    let left = list("archive").into_iter().chain(list("backups")).chain(list("."));
    for p in left {
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let archive = p.parent().is_some_and(|d| d.ends_with("archive")) && !ext(&p, vault::EXT);
        let backup = p.parent().is_some_and(|d| d.ends_with("backups")) && ext(&p, "db");
        let damaged = name.starts_with("library.db damaged") || name.starts_with("auto.db damaged");
        if archive || backup || damaged {
            let dir = lib.dir.join("archive");
            let (made, meta) = vault::seal_file(&keys, &p, "", &dir, &mut |_| true)?;
            if vault::check(&keys, &vault::place(&dir, &made), &mut |_| true)? != meta {
                return Err(format!("{} couldn't be encrypted properly.", p.display()));
            }
            gone(&p)?;
        }
    }
    // Covers and previews.
    let mut all = Vec::new();
    for kind in db::MEDIA {
        for p in list(&format!("media/{kind}")) {
            let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if name.ends_with(".partial") {
                // Being made right now, if anything is.
                if !lib.busy.load(Ordering::Relaxed) {
                    let _ = std::fs::remove_file(&p);
                }
            } else if kind == crate::edit::OLDER && crate::scan::kind_of(&name) == Some(db::VIDEO) {
                // Far too big for a picture: it goes to the vault's bin. Before there's a vault folder, what
                // it's a version of isn't encrypted either.
                if lib.meta("vault_dir").is_some() {
                    say("Encrypting an earlier version of a video", 0, 0);
                    kept = kept.and(seal_older_video(lib, &p, &name, stop));
                }
            } else if !ext(&p, db::PICTURE) {
                all.push(format!("{kind}/{name}"));
            }
        }
    }
    use rayon::prelude::*;
    let done = std::sync::atomic::AtomicU64::new(0);
    let bad: Mutex<Option<String>> = Mutex::new(None);
    for part in all.chunks(512) {
        if stop() {
            return Err(STOPPED.into());
        }
        say("Encrypting covers and previews", done.load(Ordering::Relaxed), all.len() as u64);
        part.par_iter().for_each(|rel| {
            if let Err(e) = lib.seal_picture(rel) {
                *bad.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
            }
            done.fetch_add(1, Ordering::Relaxed);
        });
    }
    bad.into_inner().unwrap_or_else(|e| e.into_inner()).map_or(kept, Err)
}

/// A video as it was before it was cut (clip.rs), from before there was a vault. Its 30 days go on.
fn seal_older_video(lib: &Lib, at: &Path, name: &str, stop: &dyn Fn() -> bool) -> Res<()> {
    let mut part = name.split('.');
    let (Some(id), Some(since)) = (part.next().and_then(|p| p.parse::<i64>().ok()), part.next().and_then(|p| p.parse::<i64>().ok())) else { return Ok(()) };
    let of: Option<(String, String, String)> = lib.db().query_row("select d.path,f.name,r.path from files f join folders d on d.id=f.folder_id join roots r on r.id=d.root_id where f.id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().map_err(err)?;
    // (It can have been another kind of file than it is now.)
    let home = of.as_ref().map_or_else(|| PathBuf::from(name), |(dir, n, _)| Path::new(dir).join(n).with_extension(at.extension().unwrap_or_default()));
    if !older_is_in(lib, id, at) {
        crate::clip::seal_old(lib, at, &home, of.as_ref().map_or("", |o| &o.2), (id, since), &mut |_| !stop())?;
    }
    std::fs::remove_file(at).map_err(|e| format!("Couldn't delete {}: {e}", at.display()))
}

/// Is the older version at `at` encrypted in the bin already, whole? Then it only couldn't be deleted the
/// last time, because another program had it open.
fn older_is_in(lib: &Lib, id: i64, at: &Path) -> bool {
    let look = || -> Option<bool> {
        let (keys, size) = (lib.keys()?, at.metadata().ok()?.len());
        let there: Vec<PathBuf> = {
            let db = lib.db();
            let blobs: Vec<String> = db.prepare("select blob from vault_trash where file_id=?1 and replaced=1 and at>0").ok()?.query_map([id], |r| r.get(0)).ok()?.flatten().collect();
            blobs.iter().filter_map(|b| blob_path(&db, b)).collect()
        };
        let mut sum = None;
        for p in there {
            if vault::Sealed::open(&keys, &p).is_ok_and(|s| s.meta.size == size) {
                if let Ok(m) = vault::check(&keys, &p, &mut |_| true) {
                    if sum.is_none() {
                        sum = Some(vault::sha256(&mut vault::open_held(at).ok()?, &mut |_| true).ok()?);
                    }
                    if sum.as_ref() == Some(&m.sha256) {
                        return Some(true);
                    }
                }
            }
        }
        Some(false)
    };
    look().unwrap_or(false)
}

/// Turns encryption off. If that doesn't work out, nothing readable stays behind.
fn turn_off(lib: &Lib, say: &dyn Fn(&str, u64, u64)) -> Res<usize> {
    let done = decrypt_library(lib, say);
    if done.is_err() && lib.keys().is_some() {
        let _ = tidy(lib, say, &|| false);
    }
    done
}

/// Only once every file is back: then the library follows. Says how many earlier versions of pictures
/// couldn't be opened, and stayed as they are.
pub fn decrypt_library(lib: &Lib, say: &dyn Fn(&str, u64, u64)) -> Res<usize> {
    let Some(keys) = lib.keys() else { return Err("Encryption isn't on.".into()) };
    if vault_dirs(&lib.db()).iter().any(|d| d.0 == db::FROM_PC) {
        return Err("The library from your PC is encrypted, so encryption stays on.".into());
    }
    adopt(lib)?;
    empty_trash(lib, false)?;
    if let Some(d) = vault_dirs(&lib.db()).into_iter().find(|d| !d.1.is_dir()) {
        return Err(format!("The vault folder can't be reached, so Hizou can't tell whether files are still in it: {}", d.1.display()));
    }
    // Deleted files whose encrypted copy isn't there any more either. Their folder is, so there's nothing to
    // wait for. (Not done any sooner: a vault folder that's still being copied is empty at first.)
    {
        let db = lib.db();
        let waiting: Vec<String> = db.prepare("select blob from vault_trash").map_err(err)?.query_map([], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
        for b in waiting.iter().filter(|b| gone(&db, b)) {
            db.execute("delete from vault_trash where blob=?1", [b]).map_err(err)?;
        }
    }
    let left: i64 = lib.db().query_row("select (select count(*) from files where blob is not null)+(select count(*) from vault_trash)", [], |r| r.get(0)).map_err(err)?;
    if left > 0 {
        let safe: bool = lib.db().query_row(&format!("select exists(select 1 from files f join folders d on d.id=f.folder_id join roots r on r.id=d.root_id where f.blob is not null and {})", db::safe_root("r")), [], |r| r.get(0)).map_err(err)?;
        return Err(if safe { "There are still files in the vault's own folders. Take them out or delete them first. Then encryption can be turned off." } else { "Put every folder back first, private ones too, and empty the deleted files. Then encryption can be turned off." }.into());
    }
    for (_, d) in vault_dirs(&lib.db()) {
        let mut all = Vec::new();
        vault::find_sealed(&d.join("files"), &mut all);
        if !all.is_empty() {
            return Err(format!("There are still {} encrypted files in {} that Hizou can't open. Move them somewhere safe first. Encryption stays on.", all.len(), d.display()));
        }
    }
    let vfs = vfs::register(&keys)?;
    let mut shut = 0;
    for kind in db::MEDIA {
        let all: Vec<PathBuf> = std::fs::read_dir(lib.dir.join("media").join(kind)).into_iter().flatten().flatten().map(|e| e.path()).collect();
        for (n, p) in all.iter().enumerate() {
            let Some(name) = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(&format!(".{}", db::PICTURE))) else { continue };
            let rel = format!("{kind}/{name}");
            let older = kind == crate::edit::OLDER;
            let read = safe::patiently(|| std::fs::read(p));
            // Nobody can make an earlier version again, and the keys are gone after this.
            if let (true, Err(e)) = (older, &read) {
                return Err(format!("Couldn't read {}: {e}", p.display()));
            }
            let open = read.ok().and_then(|b| vault::open_picture(&keys, &rel, &b));
            if older && open.is_none() {
                shut += 1;
                continue;
            }
            match open {
                Some(b) if !lib.media(&rel).exists() => vault::write_whole(&lib.media(&rel), &b)?,
                _ => {} // damaged: it's made again
            }
            if let (true, Ok(m)) = (older, p.metadata()) {
                crate::edit::Dates::of(&m).give_to(&lib.media(&rel));
            }
            let _ = std::fs::remove_file(p);
            if n % 100 == 0 {
                say("Putting covers back", n as u64, all.len() as u64);
            }
        }
    }
    say("Putting the library back", 0, 0);
    for e in std::fs::read_dir(lib.dir.join("backups")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "vdb")) {
        let done = db::connect(&e, Some(&vfs)).and_then(|old| convert(&old, "main", &e.with_extension("db"), None)).is_ok();
        if done {
            let _ = std::fs::remove_file(e);
        }
    }
    let mut archive = Vec::new();
    vault::find_sealed(&lib.dir.join("archive"), &mut archive);
    for p in archive {
        let name = vault::Sealed::open(&keys, &p).ok().and_then(|s| Some(Path::new(&s.meta.path).file_name()?.to_owned()));
        if let Some(to) = name.map(|n| lib.dir.join("archive").join(n)) {
            if vault::unseal_file(&keys, &p, &to, &mut |_| true).is_ok() {
                let _ = std::fs::remove_file(p);
            }
        }
    }
    let dirs = vault_dirs(&lib.db());
    let db = lib.db();
    for end in ["-wal", "-shm"] {
        for n in ["library", "auto"] {
            let _ = std::fs::remove_file(lib.dir.join(format!("{n}.db{end}")));
        }
    }
    convert(&db, "auto", &lib.dir.join("auto.db"), None)?;
    convert(&db, "main", &lib.dir.join("library.db"), None)?;
    let new = db::open_db(&lib.dir, None)?;
    lib.swap(db, new, None)?;
    // Once the encrypted library is gone, the ordinary one counts (db::is_sealed).
    // If something else has it open right now, the missing key file says the same.
    for p in [lib.dir.join("library.vdb"), lib.dir.join("auto.vdb"), lib.dir.join(KEY_FILE)] {
        for _ in 0..20 {
            if std::fs::remove_file(&p).is_ok() || !p.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    // One key file stays beside the backups. It opens nothing here any more, but it would a vault
    // folder that Hizou wasn't told about.
    for p in gate::key_files(lib).iter().filter(|p| p.exists()) {
        let _ = std::fs::rename(p, old_key(p));
    }
    if db::is_sealed(&lib.dir) {
        return Err(format!("Another program is using the files in {}, so encryption couldn't be turned off completely. Close that program and Hizou, rename library.vdb in that folder, and start Hizou again.", lib.dir.display()));
    }
    for (_, d) in dirs {
        for f in [KEY_FILE, "Read me.txt", RESCUE, ON_PHONE, ".nomedia"].into_iter().chain(vault::PLACES) {
            let _ = std::fs::remove_file(d.join(f));
        }
        remove_empty(&d.join("files"));
        let _ = std::fs::remove_dir(d);
    }
    let db = lib.db();
    // (The vault's own folders are there again, as they were, when there's a vault.)
    db.execute(&format!("update roots set videos=0,images=0 where {}", db::safe_root("roots")), []).map_err(err)?;
    db.execute_batch("delete from vaults; update roots set guard=0; delete from meta where key in ('vault_dir','vault_backup','vault_backup_at','vault_checked','vault_newer','places_unsure','places_unread','places_accepted','places_unseen','places_went','bin_stays');").map_err(err)?;
    for n in [safe::BESIDE, safe::BESIDE_OLD] {
        let _ = std::fs::remove_file(lib.dir.join(n));
    }
    Ok(shut)
}

/* ---------- the files ---------- */

struct File {
    id: i64,
    path: PathBuf,
    root: String,
    size: i64,
    mtime: i64,
    blob: String,
    private: bool,
}

const FILES: &str = "select f.id,d.path,f.name,r.path,f.size,f.mtime,coalesce(f.blob,''),r.private from files f join items i on i.id=f.item_id join folders d on d.id=f.folder_id join roots r on r.id=d.root_id";

fn files(lib: &Lib, rest: &str, args: impl rusqlite::Params) -> Res<Vec<File>> {
    let db = lib.db();
    let mut st = db.prepare(&format!("{FILES} where {rest}")).map_err(err)?;
    let rows = st
        .query_map(args, |r| {
            Ok(File { id: r.get(0)?, path: Path::new(&r.get::<_, String>(1)?).join(r.get::<_, String>(2)?), root: r.get(3)?, size: r.get(4)?, mtime: r.get(5)?, blob: r.get(6)?, private: r.get(7)? })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// What still has to be encrypted. A file's cover and preview are made first: afterwards nothing but
/// Hizou can read it.
fn to_do(lib: &Lib, ready: bool) -> String {
    let videos = media::tool("ffmpeg").is_some();
    let made = HAS_COVER | HAS_PREVIEW | HAS_SPRITE;
    let made = format!("(i.media&{TRIED}<>0 or (i.kind=1 and i.media&1<>0 and f.w is not null) or (i.kind=0 and ({} or (i.media&{made}={made} and f.dur is not null))))", u8::from(!videos));
    format!("r.guard>0 and (r.videos or r.images) and not {} and f.missing=0 and f.blob is null{} and {}{made} order by i.kind, f.added, f.id", db::pc_root("r"), seen(lib), if ready { "" } else { "not " })
}

/// While private folders are hidden, nothing is done to them and nothing said about them.
fn seen(lib: &Lib) -> &'static str {
    if lib.unlocked.load(Ordering::Relaxed) { "" } else { " and r.private=0" }
}

/// The private folders were locked while a job was on its way.
fn locked(lib: &Lib, f: &File) -> bool {
    f.private && !lib.unlocked.load(Ordering::Relaxed)
}

/// The same for what waits in the vault's bin.
fn seen_bin(lib: &Lib) -> &'static str {
    // (0 is the folder from the PC: db::FROM_PC)
    if lib.unlocked.load(Ordering::Relaxed) {
        " and blob not like '0/%'"
    } else {
        " and blob not like '0/%' and file_id not in (select f.id from files f join folders d on d.id=f.folder_id join roots r on r.id=d.root_id where r.private=1)"
    }
}

fn hidden(lib: &Lib, root: i64) -> Res<()> {
    let private: bool = lib.db().query_row("select private from roots where id=?1", [root], |r| r.get(0)).map_err(err)?;
    if private && !lib.unlocked.load(Ordering::Relaxed) { Err("Unlock your private folders first.".into()) } else { Ok(()) }
}

/// How a long job tells what it's doing, and hears whether to stop.
pub struct Go<'a> {
    /// What, files done, files in all, bytes done, bytes in all.
    pub say: &'a (dyn Fn(&str, [u64; 4]) + Sync),
    pub stop: &'a (dyn Fn() -> bool + Sync),
}

/// What a job did, for a sentence at the end.
#[derive(Default, Serialize, Debug, PartialEq, Clone)]
pub struct Sum {
    pub done: usize,
    pub bytes: u64,
    /// Not done, with why, for the first few.
    pub failed: usize,
    pub why: Vec<String>,
    /// Encrypted files that were damaged and came back from the backup.
    pub repaired: usize,
    /// And the other way around: copies in the backup that had gone bad.
    pub renewed: usize,
    pub stopped: bool,
    /// There was no more room.
    pub full: bool,
    /// Other files in the folders, which aren't Hizou's.
    pub others: usize,
    /// The new file's number (clip.rs).
    pub made: Option<i64>,
    /// The folder that was picked for them (safe.rs).
    pub into: Option<String>,
}

impl Sum {
    pub fn add(&mut self, size: i64) {
        (self.done, self.bytes) = (self.done + 1, self.bytes + size.max(0) as u64);
    }

    pub fn sorry(&mut self, e: String) {
        self.failed += 1;
        if self.why.len() < 20 {
            self.why.push(e);
        }
    }
}

fn ms(t: std::io::Result<std::time::SystemTime>) -> i64 {
    t.ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64)
}

/// Is the file on disk still the one the library knows?
fn unchanged(f: &File) -> bool {
    f.path.metadata().is_ok_and(|m| m.is_file() && m.len() as i64 == f.size && (ms(m.modified()) - f.mtime).abs() < 1000)
}

/// Encrypts every file in the protected folders that isn't yet. Ordinary files aren't touched.
pub fn encrypt(lib: &Lib, go: &Go) -> Res<Sum> {
    let keys = lib.keys().ok_or("Encryption isn't on.")?;
    sure_keys(lib)?;
    tidy(lib, &|w, a, b| (go.say)(w, [a, b, 0, 0]), go.stop)?;
    let (vault_id, dir) = vault_dir(lib)?;
    clear_partial(&dir);
    {
        // Cut off right after a file was encrypted and before it was written down: that one is done.
        let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
        adopt(lib)?;
    }
    let mut sum = Sum::default();
    let mut tried: HashSet<i64> = HashSet::new();
    loop {
        // Asked again each round: covers get finished and files come in while this runs.
        let todo: Vec<File> = files(lib, &to_do(lib, true), [])?.into_iter().filter(|f| !tried.contains(&f.id)).collect();
        if todo.is_empty() {
            if files(lib, &to_do(lib, false), [])?.is_empty() || !lib.busy.load(Ordering::Relaxed) || (go.stop)() {
                break;
            }
            (go.say)("Waiting for covers to be made", [sum.done as u64, sum.done as u64, 0, 0]);
            std::thread::sleep(Duration::from_millis(500));
            continue;
        }
        let total = [todo.len() as u64 + sum.done as u64, sum.bytes + todo.iter().map(|f| f.size.max(0) as u64).sum::<u64>()];
        for f in todo {
            if (go.stop)() {
                sum.stopped = true;
                return Ok(sum);
            }
            if locked(lib, &f) {
                continue;
            }
            tried.insert(f.id);
            if !unchanged(&f) {
                sum.sorry(format!("{} has changed or isn't there. Check for changes first.", f.path.display()));
                continue;
            }
            if free(&dir).is_some_and(|n| n < f.size as u64 + SPARE) {
                sum.full = true;
                return Ok(sum);
            }
            let before = (sum.done as u64, sum.bytes);
            let mut tell = |part: u64| {
                (go.say)("Encrypting", [before.0, total[0], before.1 + part, total[1]]);
                !(go.stop)()
            };
            match encrypt_one(lib, &keys, vault_id, &dir, &f, &mut tell) {
                Ok(()) => {
                    sum.done += 1;
                    sum.bytes += f.size as u64;
                }
                Err(e) if e == STOPPED => {
                    sum.stopped = true;
                    return Ok(sum);
                }
                // The drive has gone: the rest would all fail the same way.
                Err(e) if !dir.is_dir() => return Err(e),
                Err(e) => sum.sorry(e),
            }
        }
    }
    Ok(sum)
}

/// Something comes into the vault that its backup doesn't have.
pub fn newer(db: &Connection) -> Res<()> {
    db.execute("insert or ignore into meta values('vault_newer','1')", []).map(|_| ()).map_err(err)
}

fn encrypt_one(lib: &Lib, keys: &Keys, vault_id: i64, dir: &Path, f: &File, go: &mut dyn FnMut(u64) -> bool) -> Res<()> {
    let (name, meta) = vault::seal_file(keys, &f.path, &f.root, dir, &mut |n| go(n / 2))?;
    let at = vault::place(dir, &name);
    let half = meta.size / 2;
    let proven = vault::check(keys, &at, &mut |n| go(half + n / 2)).and_then(|m| if m == meta && unchanged(f) { Ok(()) } else { Err(format!("{} changed while it was being encrypted.", f.path.display())) });
    let db = lib.db();
    let blob = format!("{vault_id}/{name}");
    let saved = proven.and_then(|_| {
        // Looking through the folders just now, Hizou may have come across it already (adopt).
        if db.query_row("select exists(select 1 from files where id=?1 and blob=?2)", params![f.id, blob], |r| r.get(0)).map_err(err)? {
            return Ok(());
        }
        newer(&db)?;
        // Only if the library still says the same about it: it may have been deleted or changed meanwhile.
        let n = db
            .execute("update files set blob=?2,original=1 where id=?1 and blob is null and missing=0 and size=?3 and mtime=?4", params![f.id, blob, f.size, f.mtime])
            .map_err(err)?;
        if n == 1 { Ok(()) } else { Err(format!("{} changed while it was being encrypted.", f.path.display())) }
    });
    // Made just now: only if nothing knows of it.
    if saved.is_err() && !db.query_row("select exists(select 1 from files where blob=?1) or exists(select 1 from vault_trash where blob=?1)", [&blob], |r| r.get(0)).unwrap_or(true) {
        let _ = std::fs::remove_file(at);
    }
    drop(db);
    saved
}

/// Encrypts one file now, such as one that was just edited in a folder with encrypted copies.
pub fn encrypt_now(lib: &Lib, id: i64) -> Res<()> {
    let keys = lib.keys().ok_or("Encryption isn't on.")?;
    let (vault_id, dir) = vault_dir(lib)?;
    let f = files(lib, "f.id=?1 and f.blob is null and f.missing=0", [id])?.pop().ok_or("Nothing to encrypt.")?;
    encrypt_one(lib, &keys, vault_id, &dir, &f, &mut |_| true)
}

/// Half-written files from a time Hizou was cut off.
fn clear_partial(dir: &Path) {
    for d in std::fs::read_dir(dir.join("files")).into_iter().flatten().flatten() {
        for e in std::fs::read_dir(d.path()).into_iter().flatten().flatten() {
            if e.path().extension().is_some_and(|x| x == "partial") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// The size and date, to tell whether someone saved it again.
pub fn stamp(p: &Path) -> Option<(u64, i64)> {
    p.metadata().ok().map(|m| (m.len(), ms(m.modified())))
}

#[cfg(test)]
pub fn remove_originals(lib: &Lib, owner: isize, for_good: bool, go: &Go) -> Res<Sum> {
    remove_in(lib, owner, None, for_good, go)
}

/// Removes the originals in folders that are only to be kept encrypted. Each one is compared with its
/// encrypted copy once more, from the disk, and only goes if they're the same to the last byte.
/// `only`: the folders the person was told about. Another may have turned up since, on a card or a drive.
pub fn remove_in(lib: &Lib, owner: isize, only: Option<&[i64]>, for_good: bool, go: &Go) -> Res<Sum> {
    let keys = lib.keys().ok_or("Encryption isn't on.")?;
    let named: HashSet<String> = match only {
        Some(ids) => {
            let db = lib.db();
            ids.iter().filter_map(|id| db.query_row("select path from roots where id=?1", [id], |r| r.get(0)).ok()).collect()
        }
        None => HashSet::new(),
    };
    let mut todo = files(lib, &format!("r.guard=2 and f.blob is not null and f.original=1 and f.missing=0 and not {}{} order by d.path,f.name", db::pc_root("r"), seen(lib)), [])?;
    todo.retain(|f| only.is_none() || named.contains(&f.root));
    let total = [todo.len() as u64, todo.iter().map(|f| f.size as u64).sum::<u64>()];
    let mut sum = Sum::default();
    type Waiting<'a> = Vec<(&'a File, Option<(u64, i64)>)>;
    let mut bin: Waiting = Vec::new();
    let roots: HashSet<&str> = todo.iter().map(|f| f.root.as_str()).collect();
    let gone = |f: &File| lib.db().execute("update files set original=0 where id=?1 and blob=?2", params![f.id, f.blob]).map_err(err);
    // Comparing takes a while. Right before a file goes, with nothing else touching the folders: is it
    // still the one that was compared, and is that still its encrypted copy?
    let still = |f: &File, was: Option<(u64, i64)>| -> Res<bool> {
        let now = files(lib, "f.id=?1 and f.blob is not null and f.original=1 and f.missing=0 and r.guard=2", [f.id])?.pop();
        Ok(was.is_some() && stamp(&f.path) == was && now.is_some_and(|n| n.path == f.path && n.blob == f.blob))
    };
    let turn = || lib.files.lock().unwrap_or_else(|e| e.into_inner());
    const CHANGED: &str = "changed just now, so it was kept.";
    // Windows takes a while for each go at the Recycle Bin, so they go a few at a time.
    let empty = |bin: &mut Waiting, sum: &mut Sum| -> Res<()> {
        let _turn = turn();
        let mut go = Vec::new();
        // Android takes its time to look at files it doesn't know yet. That comes before the last check.
        #[cfg(mobile)]
        crate::phone::own::known(&bin.iter().map(|b| b.0.path.clone()).collect::<Vec<_>>());
        for (f, was) in bin.drain(..).filter(|b| !locked(lib, b.0)) {
            if still(f, was)? { go.push(f) } else { sum.sorry(format!("{} {CHANGED}", f.path.display())) }
        }
        let paths: Vec<PathBuf> = go.iter().map(|f| f.path.clone()).collect();
        #[cfg(mobile)]
        let was: Vec<_> = go.iter().map(|f| stamp(&f.path).unwrap_or_default()).collect();
        #[cfg(windows)]
        crate::files::to_bin(owner, &paths);
        #[cfg(mobile)]
        let kept = crate::phone::own::to_bin((owner, &paths).1, &was);
        #[cfg(not(any(windows, mobile)))]
        let _ = (owner, paths);
        for f in go {
            if f.path.exists() {
                sum.sorry(format!("{} didn't delete {}", if cfg!(mobile) { "Android" } else { "Windows" }, f.path.display()));
            } else if !reachable(&f.path) {
                sum.sorry(format!("{} can't be reached any more.", f.path.display()));
            } else {
                gone(f)?;
                #[cfg(mobile)]
                if !kept.contains(&f.path) {
                    sum.sorry(format!("{} is gone, but Android's bin doesn't have it. Its encrypted copy is in Hizou.", f.path.display()));
                    continue;
                }
                (sum.done, sum.bytes) = (sum.done + 1, sum.bytes + f.size as u64);
            }
        }
        Ok(())
    };
    let mut seen = [0u64; 2];
    for f in &todo {
        if (go.stop)() {
            sum.stopped = true;
            break;
        }
        let before = seen;
        seen = [seen[0] + 1, seen[1] + f.size as u64];
        if locked(lib, f) {
            continue;
        }
        if !f.path.exists() {
            // Gone already. Only believed if its folder's drive is there.
            if reachable(&f.path) {
                gone(f)?;
            }
            continue;
        }
        let mut tell = |part: u64| {
            (go.say)("Comparing and removing originals", [before[0], total[0], before[1] + part / 2, total[1]]);
            !(go.stop)()
        };
        let was = stamp(&f.path);
        match identical(lib, &keys, f, &mut tell) {
            Ok(()) if for_good => {
                let _turn = turn();
                if !still(f, was)? {
                    sum.sorry(format!("{} {CHANGED}", f.path.display()));
                    continue;
                }
                match std::fs::remove_file(&f.path) {
                    Ok(()) => {
                        gone(f)?;
                        (sum.done, sum.bytes) = (sum.done + 1, sum.bytes + f.size as u64);
                    }
                    Err(e) => sum.sorry(format!("Couldn't delete {}: {e}", f.path.display())),
                }
            }
            Ok(()) => {
                bin.push((f, was));
                if bin.len() >= 50 || bin.iter().map(|(f, _)| f.size).sum::<i64>() > 2 << 30 {
                    empty(&mut bin, &mut sum)?;
                }
            }
            Err(e) if e == STOPPED => {
                sum.stopped = true;
                break;
            }
            Err(e) => sum.sorry(e),
        }
    }
    empty(&mut bin, &mut sum)?;
    for r in roots {
        if cfg!(mobile) { clear_out(Path::new(r)) } else { remove_empty(Path::new(r)) }
        sum.others += count_files(Path::new(r));
    }
    Ok(sum)
}

/// On the phone: takes away the empty folders inside one of the library's. The folder itself stays,
/// and so do hidden ones and those the camera and other apps put their pictures in (DCIM/Camera,
/// Pictures/Screenshots).
fn clear_out(root: &Path) {
    let others = ["dcim", "pictures", "movies", "download"];
    for e in std::fs::read_dir(root).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && !e.file_name().to_string_lossy().starts_with('.')) {
        // A copied vault in there isn't ours to tidy up.
        if e.path().join(KEY_FILE).exists() || e.path().join("library").join(KEY_FILE).exists() {
            continue;
        }
        clear_out(&e.path());
        if !root.file_name().is_some_and(|n| others.contains(&n.to_string_lossy().to_lowercase().as_str())) {
            let _ = std::fs::remove_dir(e.path()); // refused unless it's empty
        }
    }
}

/// Is the encrypted copy whole, and exactly what the original is right now?
fn identical(lib: &Lib, keys: &Keys, f: &File, go: &mut dyn FnMut(u64) -> bool) -> Res<()> {
    let at = blob_path(&lib.db(), &f.blob).ok_or_else(|| format!("The encrypted copy of {} is missing.", f.path.display()))?;
    let meta = vault::check(keys, &at, go)?;
    let mut held = vault::open_held(&f.path).map_err(|e| format!("Couldn't read {}: {e}", f.path.display()))?;
    let size = meta.size;
    let now = vault::sha256(&mut held, &mut |n| go(size + n))?;
    if now != meta.sha256 {
        return Err(format!("{} isn't the same as its encrypted copy, so it was kept.", f.path.display()));
    }
    Ok(())
}

/// Takes away folders with nothing in them, from the inside out. Windows refuses any that isn't empty.
fn remove_empty(dir: &Path) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            remove_empty(&e.path());
        }
    }
    let _ = std::fs::remove_dir(dir);
}

fn count_files(dir: &Path) -> usize {
    // (Android's bin keeps files where they were, under a hidden name.)
    let seen = |e: &std::fs::DirEntry| !cfg!(mobile) || !e.file_name().to_string_lossy().starts_with('.');
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter(seen).map(|e| if e.file_type().is_ok_and(|t| t.is_dir()) { count_files(&e.path()) } else { 1 }).sum()
}

/// Ordinary copies that were never finished, from a time Hizou was cut off. Other apps could read them.
pub(crate) fn sweep(dir: &Path) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        let middle = n.strip_prefix(vault::UNFINISHED).and_then(|n| n.strip_suffix(".partial"));
        if middle.is_some_and(|m| m.len() == 16 && m.bytes().all(|b| b.is_ascii_hexdigit())) && e.file_type().is_ok_and(|t| t.is_file()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// `sweep`, everywhere Hizou may have been writing one.
pub(crate) fn sweep_all(lib: &Lib) {
    let _ = safe::finish_out(lib); // before anybody looks through the folders
    let mut dirs: Vec<String> = ["exporting", "editing"].iter().filter_map(|w| lib.meta(w)).chain(crate::clip::unfinished_in(lib)).collect();
    dirs.extend(lib.db().prepare("select d.path from folders d join roots r on r.id=d.root_id where r.guard>0").and_then(|mut s| s.query_map([], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()).unwrap_or_default());
    dirs.iter().for_each(|d| sweep(Path::new(d)));
    let _ = lib.set_meta("exporting", None);
    let _ = lib.set_meta("editing", None);
    let _ = lib.set_meta(crate::clip::CUTTING, None);
}

/// The vault's own folders are on no disk, so there's nothing to choose about how they're kept (safe.rs).
fn not_safe(lib: &Lib, root: i64) -> Res<()> {
    let safe: bool = lib.db().query_row(&format!("select {} from roots r where id=?1", db::safe_root("r")), [root], |r| r.get(0)).map_err(err)?;
    if safe { Err("This folder is only in the vault. Select its files to take them out.".into()) } else { Ok(()) }
}

/// Makes a folder ordinary again: every file back where it was, and the encrypted copies gone.
pub fn put_back(lib: &Lib, root: i64, go: &Go) -> Res<Sum> {
    let keys = lib.keys().ok_or("Encryption isn't on.")?;
    let todo = files(lib, "r.id=?1 and f.blob is not null order by d.path,f.name", [root])?;
    if todo.iter().any(|f| db::from_pc(&f.blob)) || lib.db().query_row(&format!("select {} from roots r where id=?1", db::pc_root("r")), [root], |r| r.get(0)).map_err(err)? {
        return Err(READ_ONLY.into());
    }
    not_safe(lib, root)?;
    let total = [todo.len() as u64, todo.iter().map(|f| f.size as u64).sum::<u64>()];
    if cfg!(mobile) && todo.first().is_some_and(|f| !reachable(Path::new(&f.root))) {
        return Err("The storage this folder was on can't be reached. Is the SD card in?".into());
    }
    if let Some(d) = todo.first().and_then(|f| Path::new(&f.root).ancestors().last()).filter(|d| !d.is_dir()) {
        return Err(format!("The drive {} isn't there. Connect it, or select the files and use \"Save a copy\" to put them somewhere else.", d.display()));
    }
    todo.iter().filter_map(|f| f.path.parent()).collect::<HashSet<_>>().into_iter().for_each(sweep);
    let mut sum = Sum::default();
    let mut seen = [0u64; 2];
    for f in &todo {
        if (go.stop)() || locked(lib, f) {
            sum.stopped = true;
            return Ok(sum);
        }
        let before = seen;
        seen = [seen[0] + 1, seen[1] + f.size as u64];
        let mut tell = |part: u64| {
            (go.say)("Putting files back", [before[0], total[0], before[1] + part.min(f.size as u64), total[1]]);
            !(go.stop)()
        };
        match put_back_one(lib, &keys, f, &mut tell) {
            Ok(true) => (sum.done, sum.bytes) = (sum.done + 1, sum.bytes + f.size as u64),
            Ok(false) => {
                sum.full = true;
                return Ok(sum);
            }
            Err(e) if e == STOPPED => {
                sum.stopped = true;
                return Ok(sum);
            }
            Err(e) => sum.sorry(named(&f.path.to_string_lossy(), e)),
        }
    }
    if sum.failed == 0 {
        lib.db().execute("update roots set guard=0 where id=?1", [root]).map_err(err)?;
    }
    Ok(sum)
}

/// An encrypted file's own name says nothing. This says which one it is.
fn named(path: &str, e: String) -> String {
    if path.is_empty() || e.contains(path) { e } else { format!("{path}: {e}") }
}

fn name_of(lib: &Lib, blob: &str) -> String {
    let sql = format!("select {} from files f join folders d on d.id=f.folder_id where f.blob=?1 or f.id=(select file_id from vault_trash where blob=?1) limit 1", db::WHOLE);
    lib.db().query_row(&sql, [blob], |r| r.get(0)).unwrap_or_default()
}

/// False if there's no room.
fn put_back_one(lib: &Lib, keys: &Keys, f: &File, go: &mut dyn FnMut(u64) -> bool) -> Res<bool> {
    let at = blob_path(&lib.db(), &f.blob).ok_or_else(|| format!("The encrypted copy of {} is missing.", f.path.display()))?;
    let was = stamp(&f.path);
    let there = was.is_some() && identical(lib, keys, f, go).is_ok();
    // The encrypted copy is no good, but the original never left.
    if !there {
        if let Err(e) = vault::check(keys, &at, go) {
            if e == STOPPED {
                return Err(e);
            }
            if drop_bad(lib, keys, f, &at)? {
                return Ok(true);
            }
        }
    }
    // Made whole under a name of its own first. Only the last step has to have the folders to itself.
    let (ready, meta) = if there {
        (None, vault::Sealed::open(keys, &at)?.meta)
    } else {
        if free(&f.path).is_some_and(|n| n < f.size as u64 + SPARE) {
            return Ok(false);
        }
        let tmp = vault::unfinished(&f.path)?;
        let meta = vault::unseal_file(keys, &at, &tmp, go)?;
        (Some(tmp), meta)
    };
    let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
    let clear = |why: String| -> Res<bool> {
        ready.iter().for_each(|p| drop(std::fs::remove_file(p)));
        Err(why)
    };
    let now = files(lib, "f.id=?1 and f.blob is not null", [f.id])?.pop();
    if now.is_none_or(|n| n.path != f.path || n.blob != f.blob) || (there && stamp(&f.path) != was) {
        return clear(format!("{} changed just now. Try it again.", f.path.display()));
    }
    let (mut to, mut name) = (f.path.clone(), None);
    if let Some(tmp) = &ready {
        // Something else has its name now. Nothing is ever overwritten.
        if to.exists() {
            let (dir, was) = (to.parent().unwrap_or(&to).to_string_lossy().into_owned(), to.file_name().unwrap_or_default().to_string_lossy().into_owned());
            let db = lib.db();
            let folder: i64 = db.query_row("select folder_id from files where id=?1", [f.id], |r| r.get(0)).map_err(err)?;
            let new = crate::scan::another_name(&db, folder, &dir, &was)?;
            to = f.path.with_file_name(&new);
            name = Some(new);
        }
        if let Err(e) = vault::move_new(tmp, &to) {
            return clear(format!("Couldn't write {}: {e}", to.display()));
        }
    }
    let seen = to.metadata().map_err(|e| format!("Couldn't read {}: {e}", to.display()))?;
    {
        let mut db = lib.db();
        let tx = db.transaction().map_err(err)?;
        // The encrypted one goes right after this, or else the next time (empty_trash).
        tx.execute("insert or ignore into vault_trash values(?1,?2,0,1)", params![f.blob, f.id]).map_err(err)?;
        tx.execute(
            "update files set blob=null,original=1,missing=0,size=?2,mtime=?3,btime=?4,name=coalesce(?5,name) where id=?1",
            params![f.id, meta.size as i64, ms(seen.modified()), ms(seen.created()), name],
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
    }
    // (empty_trash takes it off the list if another entry still needs it.)
    let db = lib.db();
    if !db::from_pc(&f.blob) && !in_use(&db, &f.blob)? && std::fs::remove_file(at).is_ok() {
        db.execute("delete from vault_trash where blob=?1", [&f.blob]).map_err(err)?;
    }
    #[cfg(mobile)]
    crate::phone::own::written(Some(&to), false);
    Ok(true)
}

/// Lets go of an encrypted copy that's damaged or gone, if the original is there and good. It's an
/// ordinary file again then. False if nothing was done.
fn drop_bad(lib: &Lib, keys: &Keys, f: &File, at: &Path) -> Res<bool> {
    if !unchanged(f) || !at.ancestors().nth(3).is_some_and(|d| d.is_dir()) {
        return Ok(false);
    }
    let was = stamp(&f.path);
    let Ok(sha) = vault::open_held(&f.path).map_err(|e| e.to_string()).and_then(|mut o| vault::sha256(&mut o, &mut |_| true)) else { return Ok(false) };
    // What the original was can often still be read: then it has to be exactly that.
    if vault::Sealed::open(keys, at).is_ok_and(|s| s.meta.sha256 != sha) {
        return Ok(false);
    }
    let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
    let mut db = lib.db();
    let tx = db.transaction().map_err(err)?;
    if stamp(&f.path) != was || tx.execute("update files set blob=null where id=?1 and blob=?2 and original=1 and missing=0", params![f.id, f.blob]).map_err(err)? == 0 {
        return Ok(false);
    }
    // Goes at the next chance, and doesn't count any more until then.
    tx.execute("insert or ignore into vault_trash values(?1,?2,0,1)", params![f.blob, f.id]).map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(true)
}

/// Does the library have a file with this encrypted copy, whatever address its vault folder has there?
pub fn in_use(db: &Connection, blob: &str) -> Res<bool> {
    db.query_row("select exists(select 1 from files where substr(blob,instr(blob,'/')+1)=substr(?1,instr(?1,'/')+1) collate nocase)", [blob], |r| r.get(0)).map_err(err)
}

/// Writes ordinary copies of some files to a folder. The encrypted ones stay.
pub fn export(lib: &Lib, ids: &[i64], to: &Path, go: &Go) -> Res<Sum> {
    if !to.is_dir() {
        return Err("That folder can't be opened.".into());
    }
    lib.set_meta("exporting", Some(&to.to_string_lossy()))?;
    let mut sum = Sum::default();
    for (n, id) in ids.iter().enumerate() {
        if (go.stop)() {
            sum.stopped = true;
            break;
        }
        let Some(f) = files(lib, &format!("f.id=?1{}", self::seen(lib)), [id])?.pop() else { continue };
        let name = f.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let (stem, ext) = name.rsplit_once('.').map_or((name.as_str(), String::new()), |(s, e)| (s, format!(".{e}")));
        let free_name = (1..10_000).map(|n| to.join(if n == 1 { name.clone() } else { format!("{stem} ({n}){ext}") })).find(|p| !p.exists());
        let Some(target) = free_name else { continue };
        if free(to).is_some_and(|n| n < f.size as u64 + SPARE) {
            sum.full = true;
            break;
        }
        (go.say)("Saving copies", [n as u64, ids.len() as u64, 0, 0]);
        // The original, while it's there. The drive with the encrypted one may be away.
        let made = match (crate::library::reach(lib, f.id)?.1, lib.keys()) {
            (Some(b), Some(k)) => vault::unseal_file(&k, &b, &target, &mut |_| !(go.stop)()).map(|_| ()),
            _ => vault::unfinished(&target).and_then(|tmp| {
                // Under its own name only once it's whole.
                let made = std::fs::copy(&f.path, &tmp).and_then(|_| vault::move_new(&tmp, &target));
                made.map_err(|e| {
                    let _ = std::fs::remove_file(&tmp);
                    format!("Couldn't copy {}: {e}", f.path.display())
                })
            }),
        };
        match made {
            Ok(()) => {
                #[cfg(mobile)]
                crate::phone::own::written(Some(&target), false);
                (sum.done, sum.bytes) = (sum.done + 1, sum.bytes + f.size as u64)
            }
            Err(e) if e == STOPPED => sum.stopped = true,
            Err(e) => sum.sorry(e),
        }
    }
    Ok(sum)
}

/* ---------- looking after it ---------- */

/// Every encrypted file the library knows, and how big each is.
fn known(lib: &Lib) -> Res<Vec<(String, PathBuf, u64)>> {
    let db = lib.db();
    let dirs: HashMap<i64, PathBuf> = vault_dirs(&db).into_iter().collect();
    let mut st = db.prepare("select blob,size from files where blob is not null union select t.blob,f.size from vault_trash t join files f on f.id=t.file_id where t.at>0").map_err(err)?;
    let rows: Vec<(String, i64)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    Ok(rows
        .into_iter()
        .filter_map(|(b, n)| {
            let (id, name) = b.split_once('/')?;
            let at = vault::place(dirs.get(&id.parse().ok()?)?, name);
            Some((b, at, n.max(0) as u64))
        })
        .collect())
}

/// Reads every encrypted file from the disk and makes sure it's whole. One that's damaged or missing
/// is put back from the backup, if there's a good one there.
pub fn check_all(lib: &Lib, go: &Go) -> Res<Sum> {
    let keys = lib.keys().ok_or("Encryption isn't on.")?;
    let all = known(lib)?;
    let spare = lib.meta("vault_backup").map(PathBuf::from);
    let both = spare.as_ref().filter(|s| s.join("files").is_dir());
    let total = [all.len() as u64, all.iter().map(|a| a.2).sum::<u64>() * if both.is_some() { 2 } else { 1 }];
    let mut sum = Sum::default();
    let mut seen = 0;
    for (n, (blob, at, size)) in all.iter().enumerate() {
        let before = seen;
        seen += if both.is_some() { size * 2 } else { *size };
        let first = std::cell::Cell::new(0);
        let mut tell = |part: u64| {
            (go.say)("Checking encrypted files", [n as u64, total[0], before + first.get() + part, total[1]]);
            !(go.stop)()
        };
        match vault::check(&keys, at, &mut tell) {
            Ok(_) => (sum.done, sum.bytes) = (sum.done + 1, sum.bytes + size),
            Err(e) if e == STOPPED => {
                sum.stopped = true;
                return Ok(sum);
            }
            Err(e) => match spare.as_ref().filter(|_| !db::from_pc(blob) && at.ancestors().nth(3).is_some_and(|d| d.is_dir())).and_then(|s| repair(&keys, at, s)) {
                Some(()) => sum.repaired += 1,
                None => {
                    let e = named(&name_of(lib, blob), e);
                    // The original is still there: it only has to be encrypted again.
                    let f = files(lib, "f.blob=?1 and f.original=1 and f.missing=0", [blob])?.pop();
                    if f.map_or(Ok(false), |f| drop_bad(lib, &keys, &f, at))? {
                        sum.sorry(format!("{e} The original is still there, so encrypt it again."));
                    } else {
                        sum.sorry(e);
                    }
                    continue;
                }
            },
        }
        // A backup that has gone bad is no use on the day it's needed.
        first.set(*size);
        if let Some(copy) = both.map(|s| vault::place(s, &at.file_name().unwrap_or_default().to_string_lossy())).filter(|p| p.exists()) {
            match vault::check(&keys, &copy, &mut tell) {
                Ok(_) => {}
                Err(e) if e == STOPPED => {
                    sum.stopped = true;
                    return Ok(sum);
                }
                Err(e) => match copy_proven(&keys, at, &copy, &mut |_| true) {
                    Ok(()) => sum.renewed += 1,
                    Err(_) => sum.sorry(format!("In the backup: {e}")),
                },
            }
        }
    }
    lib.set_meta("vault_checked", Some(&now().to_string()))?;
    Ok(sum)
}

/// Copies a file and makes sure the copy is whole before it takes its place.
fn copy_proven(keys: &Keys, from: &Path, to: &Path, go: &mut dyn FnMut(u64) -> bool) -> Res<()> {
    let tmp = to.with_extension("partial"); // keeps its own name in front, which check looks at
    let made = (|| {
        let io = |e: std::io::Error| format!("Couldn't write {}: {e}", to.display());
        std::fs::create_dir_all(to.parent().unwrap_or(to)).map_err(io)?;
        if free(to).zip(from.metadata().ok()).is_some_and(|(n, m)| n < m.len() + SPARE) {
            return Err(format!("There isn't enough room for {}.", to.display()));
        }
        std::fs::copy(from, &tmp).map_err(io)?;
        std::fs::OpenOptions::new().write(true).open(&tmp).and_then(|f| f.sync_all()).map_err(io)?;
        vault::check(keys, &tmp, go)?;
        vault::rename_flushed(&tmp, to).map_err(io)
    })();
    if made.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    made
}

fn repair(keys: &Keys, at: &Path, spare: &Path) -> Option<()> {
    let from = vault::place(spare, at.file_name()?.to_str()?);
    vault::check(keys, &from, &mut |_| true).ok()?;
    // The damaged one is kept until the good one is there.
    copy_proven(keys, &from, at, &mut |_| true).ok()
}

/// A second copy of everything, still encrypted, in another place. Only what's new is copied.
pub fn back_up(lib: &Lib, to: &Path, go: &Go) -> Res<Sum> {
    let keys = lib.keys().ok_or("Encryption isn't on.")?;
    let vfs = vfs::register(&keys)?;
    let dirs = vault_dirs(&lib.db());
    if dirs.iter().any(|d| db::within(&to.to_string_lossy(), &d.1.to_string_lossy()) || db::within(&d.1.to_string_lossy(), &to.to_string_lossy())) {
        return Err("Choose a folder outside the vault, best on another drive.".into());
    }
    let io = |e: std::io::Error| format!("Couldn't write to {}: {e}", to.display());
    let mine = sure_keys(lib)?;
    key_fits(&mine, &to.join(KEY_FILE), lib.meta("vault_backup").is_some_and(|b| Path::new(&b) == to))?;
    std::fs::create_dir_all(to.join("library/media")).map_err(io)?;
    place_key(lib, &to.join(KEY_FILE), true)?;
    place_key(lib, &to.join("library").join(KEY_FILE), true)?;
    leave_rescue(to, rescue().as_deref(), README)?;
    safe::keep_in(lib, Some(to))?;
    (go.say)("Backing up the library", [0, 0, 0, 0]);
    {
        let own = db::connect(&lib.dir.join("library.vdb"), Some(&vfs))?;
        own.execute_batch("pragma busy_timeout=5000;").map_err(err)?;
        db::copy_db(&own, &to.join("library/library.vdb"))?;
        // What the tagger found. It can all be made again, but not on a phone.
        let found = lib.dir.join("auto.vdb");
        if found.is_file() {
            // The problem log isn't copied: what's deleted from it has to be gone.
            let _log = crate::trouble::Held::new(lib).ok_or("The library is still busy, so nothing was backed up. Try it again in a moment.")?;
            let auto = db::connect(&found, Some(&vfs))?;
            auto.execute_batch("pragma busy_timeout=5000;").map_err(err)?;
            db::copy_db(&auto, &to.join("library/auto.vdb"))?;
        }
    }
    for kind in db::MEDIA {
        let (from, out) = (lib.dir.join("media").join(kind), to.join("library/media").join(kind));
        std::fs::create_dir_all(&out).map_err(io)?;
        for e in std::fs::read_dir(from).into_iter().flatten().flatten() {
            let (p, o) = (e.path(), out.join(e.file_name()));
            let same = |a: &Path, b: &Path| a.metadata().ok().zip(b.metadata().ok()).is_some_and(|(a, b)| a.len() == b.len() && ms(a.modified()) <= ms(b.modified()));
            if p.extension().is_some_and(|x| x == db::PICTURE) && !same(&p, &o) {
                // Never over what's there: it may be a link that somebody left, and lead to another file.
                let tmp = out.join(format!("{}.partial", e.file_name().to_string_lossy()));
                let _ = std::fs::remove_file(&tmp);
                std::fs::copy(&p, &tmp).and_then(|_| std::fs::rename(&tmp, &o)).map_err(io)?;
            }
            if (go.stop)() {
                return Ok(Sum { stopped: true, ..Default::default() });
            }
        }
    }
    let all = known(lib)?;
    let total = [all.len() as u64, all.iter().map(|a| a.2).sum::<u64>()];
    let mut sum = Sum::default();
    let mut seen = 0;
    for (n, (_, at, size)) in all.iter().enumerate() {
        let before = seen;
        seen += size;
        if (go.stop)() {
            sum.stopped = true;
            return Ok(sum);
        }
        let out = vault::place(to, &at.file_name().unwrap_or_default().to_string_lossy());
        if out.metadata().ok().zip(at.metadata().ok()).is_some_and(|(a, b)| a.len() == b.len()) && vault::same_front(at, &out) {
            continue; // an encrypted file never changes
        }
        if free(to).is_some_and(|n| n < size + SPARE) {
            sum.full = true;
            return Ok(sum);
        }
        (go.say)("Backing up encrypted files", [n as u64, total[0], before, total[1]]);
        match copy_proven(&keys, at, &out, &mut |_| !(go.stop)()) {
            Ok(()) => (sum.done, sum.bytes) = (sum.done + 1, sum.bytes + size),
            Err(e) if e == STOPPED => {
                sum.stopped = true;
                return Ok(sum);
            }
            Err(e) => sum.sorry(e),
        }
    }
    lib.set_meta("vault_backup", Some(&to.to_string_lossy()))?;
    if sum.failed == 0 {
        lib.set_meta("vault_backup_at", Some(&now().to_string()))?;
        lib.set_meta("vault_newer", None)?;
    }
    Ok(sum)
}

/// Files in the vault that the library doesn't know: it came from an older backup, or is new. Each
/// says itself what it is, so they're filled in again. Returns how many.
pub fn adopt(lib: &Lib) -> Res<usize> {
    adopt_from(lib, false)
}

/// On the phone, the folder from the PC is gone through once, if it came without a library.
pub fn adopt_from(lib: &Lib, pc: bool) -> Res<usize> {
    let Some(keys) = lib.keys() else { return Ok(0) };
    // What the lists say comes first. After that nothing on its way is where it was then.
    safe::restored(lib)?;
    safe::recover(lib)?;
    let dirs: Vec<_> = vault_dirs(&lib.db()).into_iter().filter(|d| pc || d.0 != db::FROM_PC).collect();
    // The newest list first: a file can be in one vault folder, and where it belongs in another one's.
    let lists = safe::lists(lib, &keys);
    let waits = safe::waits(&lib.db())?;
    // With a PIN, and a list that can't be read: another one may be older, and not know what was hidden since.
    let damaged = safe::unresolved(lib,&keys)?;
    let mut unread = if waits { Vec::new() } else { damaged.clone() };
    // By the file's own name, which is never used twice: one vault folder can have several addresses.
    let mut known: HashMap<String, String> = {
        let db = lib.db();
        let mut st = db.prepare("select blob from vault_trash union all select blob from files where blob is not null").map_err(err)?;
        let rows: Vec<String> = st.query_map([], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
        rows.into_iter().chain(safe::on_the_way(&db)?).filter_map(|b| Some((b.split_once('/')?.1.to_lowercase(), b))).collect()
    };
    let mut new = 0;
    for (id, dir) in dirs {
        let own = id != db::FROM_PC;
        let pcs = if own { None } else {
            // Nobody knows what's hidden there, then.
            vault::Places::sure(&keys, &dir).map_err(|e| format!("{e} It says which files are hidden, so Hizou doesn't open this folder without it. Copy it from your PC again, or open it with Hizou on a PC."))?
        };
        pcs.as_ref().map_or(Ok(()), |l| safe::fill_in(lib, l, true))?;
        // Files that no list knows are only taken in once there's no list that can't be read. (One that's damaged says
        // nothing any more. Without a PIN nothing is hidden, so nothing can show that shouldn't.)
        let blind = own && (waits || (vault::Places::sure(&keys, &dir).is_err() && (lib.meta("pin").is_some() || vault::Places::look(&keys, &dir).is_err())));
        let mut all = Vec::new();
        vault::find_sealed(&dir.join("files"), &mut all);
        for p in all {
            let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let blob = format!("{id}/{name}");
            if let Some(old) = known.get(&name.to_lowercase()) {
                // The same file, where the vault folder is now.
                if *old != blob {
                    let db = lib.db();
                    if blob_path(&db, old).is_none_or(|p| !p.exists()) && vault::Sealed::open(&keys, &p).is_ok() {
                        db.execute("update files set blob=?2 where blob=?1", [old, &blob]).map_err(err)?;
                        for t in ["vault_trash", "moving"] {
                            db.execute(&format!("update or ignore {t} set blob=?2 where blob=?1"), [old, &blob]).map_err(err)?;
                        }
                        new += 1;
                    }
                }
                continue;
            }
            if own && !waits && !damaged.is_empty() {
                continue;
            }
            let list = if own { lists.iter().find(|l| l.files.contains_key(&name.to_lowercase())) } else { pcs.as_ref() };
            if blind && list.is_none() {
                if !waits && !unread.contains(&id) {
                    unread.push(id);
                }
                continue;
            }
            let Ok(was) = vault::Sealed::open(&keys, &p).map(|s| s.meta) else { continue };
            let meta = safe::home(list, &name, &was, !own);
            if let Some(l) = list.filter(|_| own) {
                safe::hide_as(&lib.db(), l, &name)?;
            }
            if own && p.is_file() && safe::follow(lib, &blob, &was, &meta)? {
                new += 1;
                known.insert(name.to_lowercase(), blob);
                continue;
            }
            let mut db = lib.db();
            // It may have been in the middle of something just now.
            if p.is_file() && take_in(&mut db, &blob, &meta)? {
                safe::came_from(&db, &blob, &was)?;
                show_roots(&db)?;
                new += 1;
                known.insert(name.to_lowercase(), blob);
            }
        }
    }
    safe::unread(lib, &unread)?;
    // An old address that leads nowhere, with nothing left that needs it.
    let away: Vec<i64> = vault_dirs(&lib.db()).into_iter().filter(|d| !d.1.is_dir()).map(|d| d.0).collect();
    let mut forgot = 0;
    if !away.is_empty() {
        let needed = safe::needed(lib, &keys)?;
        let db = lib.db();
        for id in away.iter().filter(|i| !needed.contains(i)) {
            forgot += db.execute(UNUSED, [id]).map_err(err)?;
        }
    }
    // (Or else the list beside the library brings the address back at the next start.)
    if new > 0 || forgot > 0 {
        safe::keep(lib);
    }
    Ok(new)
}

/// Forgets a vault folder that the library knows nothing in, and that isn't the one for new files.
pub const UNUSED: &str = "delete from vaults where id=?1 and not exists(select 1 from files where blob like ?1||'/%') and not exists(select 1 from vault_trash where blob like ?1||'/%')
    and not exists(select 1 from meta where key='vault_dir' and value=?1||'')";

pub fn take_in(db: &mut Connection, blob: &str, m: &Meta) -> Res<bool> {
    let path = Path::new(&m.path);
    let Some((dir, name)) = db::halves(&m.path).filter(|h| !h.1.is_empty()) else { return Ok(false) };
    let Some(kind) = crate::scan::kind_of(&name) else { return Ok(false) };
    let tx = db.transaction().map_err(err)?;
    // Encrypted only just now, while the folder was being looked through.
    if in_use(&tx, blob)? || tx.query_row("select exists(select 1 from vault_trash where substr(blob,instr(blob,'/')+1)=substr(?1,instr(?1,'/')+1)) or exists(select 1 from moving where substr(blob,instr(blob,'/')+1)=substr(?1,instr(?1,'/')+1))", [blob], |r| r.get(0)).map_err(err)? {
        return Ok(false);
    }
    newer(&tx)?;
    // What has its name now may be another picture. Only the same one counts as its original: one that's
    // taken for an edited version would send this, maybe the only copy, to the older versions.
    let now_there = stamp(path).filter(|_| path.is_file());
    let there = now_there.is_some_and(|(size, time)| {
        size == m.size && ((time - m.mtime).abs() < 1000 || std::fs::File::open(path).is_ok_and(|mut f| vault::sha256(&mut f, &mut |_| true).is_ok_and(|h| h == m.sha256)))
    });
    let other = now_there.is_some() && !there;
    // The library still has the file, from before it was encrypted.
    let row: Option<(i64, Option<String>, bool)> = tx
        .query_row("select f.id,f.blob,f.size=?3 and abs(f.mtime-?4)<1000 from files f join folders d on d.id=f.folder_id where d.path=?1 collate nocase and f.name=?2 collate nocase", params![dir, name, m.size as i64, m.mtime], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()
        .map_err(err)?;
    let mut taken = other;
    if let Some((id, has, same)) = row {
        if has.is_none() && same && !other {
            tx.execute("update files set blob=?2,missing=0,original=?3 where id=?1", params![id, blob, there]).map_err(err)?;
            tx.execute("update roots set guard=max(guard,?2) where id=(select d.root_id from files f join folders d on d.id=f.folder_id where f.id=?1)", params![id, if there { COPY } else { ONLY }]).map_err(err)?;
            tx.commit().map_err(err)?;
            return Ok(true);
        }
        // Its encrypted copy is gone, and this one came after: the library is from an older backup.
        if has.is_some_and(|b| gone(&tx, &b)) && !there && !other {
            tx.execute("update files set blob=?2,missing=0,original=0,size=?3,mtime=?4,btime=?5,oshash=null,md5=null,phash=null where id=?1", params![id, blob, m.size as i64, m.mtime, m.btime]).map_err(err)?;
            tx.commit().map_err(err)?;
            return Ok(true);
        }
        // Another version of it, or another file that had the same name once. Never thrown away: it
        // comes in under a name of its own.
        taken = true;
    }
    let root = if m.root.is_empty() { dir.clone() } else { m.root.clone() };
    let found: Option<(i64, String)> = {
        let mut st = tx.prepare("select id,path from roots").map_err(err)?;
        let rows: Vec<(i64, String)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.flatten().collect();
        // (A hidden folder in the vault is inside another one.)
        rows.into_iter().filter(|r| db::within(&dir, &r.1)).max_by_key(|r| r.1.len())
    };
    let (root_id, root) = match found {
        Some(r) => r,
        None if root == vault::SAFE => (safe::root(&tx)?, root),
        None => {
            // Nobody can say any more whether it was a private one.
            tx.execute("insert into roots(path,guard,private) values(?1,?2,exists(select 1 from meta where key='pin'))", params![root, ONLY]).map_err(err)?;
            (tx.last_insert_rowid(), root)
        }
    };
    let folder = db::ensure_folder(&tx, root_id, &root, &dir).map_err(err)?;
    let name = if taken { crate::scan::another_name(&tx, folder, &dir, &name)? } else { name };
    tx.execute("insert into items(kind,added) values(?1,?2)", [kind, now()]).map_err(err)?;
    tx.execute(
        "insert into files(item_id,folder_id,name,size,mtime,btime,added,blob,original) values(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![tx.last_insert_rowid(), folder, name, m.size as i64, m.mtime, m.btime, now(), blob, there && !taken],
    )
    .map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(true)
}

/// A picture that comes into a folder only Hizou keeps: it's never written there as an ordinary file.
pub fn seal_new(lib: &Lib, home: &Path, root: &str, bytes: &[u8], when: crate::edit::Dates) -> Res<()> {
    let meta = Meta { path: home.to_string_lossy().into_owned(), root: root.into(), size: 0, mtime: when.mtime, btime: when.btime, sha256: String::new() };
    bring_in(lib, bytes.len() as u64, &|keys, dir| vault::seal_bytes(keys, bytes, meta.clone(), dir))
}

/// The same for a whole file that's somewhere else now. It stays there.
pub fn seal_from(lib: &Lib, from: &Path, home: &Path, root: &str) -> Res<()> {
    let size = from.metadata().map_err(|e| format!("Couldn't read {}: {e}", from.display()))?.len();
    bring_in(lib, size, &|keys, dir| vault::seal_as(keys, from, home, root, dir, &mut |_| true))
}

/// Encrypts something new, reads it back, and takes it into the library.
fn bring_in(lib: &Lib, size: u64, seal: &dyn Fn(&Keys, &Path) -> Res<(String, Meta)>) -> Res<()> {
    let keys = lib.keys().ok_or("The vault is shut.")?;
    let (id, dir) = vault_dir(lib)?;
    if free(&dir).is_some_and(|n| n < size + (64 << 20)) {
        return Err("The drive with the vault is full.".into());
    }
    let (made, meta) = seal(&keys, &dir)?;
    let at = vault::place(&dir, &made);
    let whole = vault::check(&keys, &at, &mut |_| true).is_ok_and(|m| m == meta);
    let saved = if whole { take_in(&mut lib.db(), &format!("{id}/{made}"), &meta) } else { Ok(false) };
    if matches!(saved, Ok(true)) {
        return Ok(());
    }
    // Made just now. If nothing knows of it, it can go.
    if matches!(in_use(&lib.db(), &format!("{id}/{made}")), Ok(false)) {
        let _ = std::fs::remove_file(&at);
    }
    Err(saved.err().unwrap_or("It couldn't be encrypted properly, so it stays in the bin.".into()))
}

/// A deleted or replaced file's encrypted copy waits here, in case.
pub fn retire(db: &Connection, file: i64, replaced: bool) -> Res<()> {
    db.execute("insert or ignore into vault_trash select blob,id,?2,?3 from files where id=?1 and blob is not null", params![file, now(), replaced]).map_err(err)?;
    // (What gets this name next is an ordinary file.)
    db.execute("update files set blob=null,original=1 where id=?1", [file]).map(|_| ()).map_err(err)
}

/// Deletes what has waited long enough, or everything that waits.
pub fn empty_trash(lib: &Lib, all: bool) -> Res<usize> {
    empty_some(lib, all, None)
}

/// The same for only these encrypted copies, however long they've waited.
pub fn empty_these(lib: &Lib, blobs: &HashSet<String>) -> Res<usize> {
    empty_some(lib, true, Some(blobs))
}

fn empty_some(lib: &Lib, all: bool, only: Option<&HashSet<String>>) -> Res<usize> {
    let old = if all { None } else { lib.expires_before() };
    // Nothing goes that a list says is in the vault.
    safe::restored(lib)?;
    let db = lib.db();
    // And nothing at all while one of them couldn't be read.
    if safe::waits(&db)? {
        return Ok(0);
    }
    // Whatever it says here, a file the library still has is never deleted.
    db.execute_batch("delete from vault_trash where substr(blob,instr(blob,'/')+1) in (select substr(blob,instr(blob,'/')+1) from files where blob is not null);").map_err(err)?;
    // Deleted while the clock was wrong: the 30 days begin now.
    if !all && now() >= db::SANE {
        db.execute("update vault_trash set at=?1 where at>0 and (at<?2 or at>?1+?3)", [now(), db::SANE, db::DAY]).map_err(err)?;
    }
    // (Those at 0 were to go right away.)
    let limit = if all { i64::MAX } else { old.unwrap_or(1) };
    let old: Vec<String> = db.prepare(&format!("select blob from vault_trash where at<?1{}", if all { seen_bin(lib) } else { "" })).map_err(err)?.query_map([limit], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    let stays = staying(&db)?;
    let mut went = Vec::new();
    for b in old.into_iter().filter(|b| !db::from_pc(b) && only.is_none_or(|o| o.contains(b)) && (all || !stays.contains(safe::bare(b)))) {
        let Some(p) = blob_path(&db, &b) else { continue };
        // First it's written down that it goes: cut off now, the next start does the rest.
        let at: i64 = db.query_row("select at from vault_trash where blob=?1", [&b], |r| r.get(0)).map_err(err)?;
        if p.is_file() {
            db.execute("update vault_trash set at=0 where blob=?1", [&b]).map_err(err)?;
        }
        // Not while its drive is away: it would come back as a file nobody knows.
        if std::fs::remove_file(&p).is_ok() || (!p.exists() && p.ancestors().nth(3).is_some_and(|d| d.is_dir())) {
            db.execute("delete from vault_trash where blob=?1", [&b]).map_err(err)?;
            went.push(b);
        } else {
            db.execute("update vault_trash set at=?2 where blob=?1", params![b, at]).map_err(err)?;
        }
    }
    safe::went(&db, &went)?;
    drop(db);
    if !went.is_empty() {
        safe::keep(lib);
    }
    Ok(went.len())
}

/// The library was put back from somewhere: everything in the bin gets its 30 days again. Also what was to go
/// right away, unless it's certainly gone: an older version that was only just being put away looks like that too
/// (clip::seal_old), and by now it may be the only one.
pub fn begin_anew(db: &Connection) -> Res<()> {
    let soon: Vec<String> = db.prepare("select blob from vault_trash where at<=0").map_err(err)?.query_map([], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    db.execute("update vault_trash set at=?1 where at>0", [now()]).map_err(err)?;
    for b in soon.iter().filter(|b| !gone(db, b)) {
        db.execute("update vault_trash set at=?2 where blob=?1", params![b, now()]).map_err(err)?;
    }
    db.execute("insert or replace into meta select ?1,group_concat(substr(blob,instr(blob,'/')+1)) from vault_trash where at>0 having count(*)>0", [STAYS]).map(|_| ()).map_err(err)
}

/// What was in the bin of a library that was put back: it may have come back from there since, and then it's the only
/// one. So it never goes by itself, only when somebody deletes it.
pub const STAYS: &str = "bin_stays";

/// The ones of those that are still in the bin, by their own names: the vault folder can have another address by now.
pub fn staying(db: &Connection) -> Res<HashSet<String>> {
    let all: Option<String> = db.query_row("select value from meta where key=?1", [STAYS], |r| r.get(0)).optional().map_err(err)?;
    let Some(all) = all else { return Ok(HashSet::new()) };
    let mut st = db.prepare("select blob from vault_trash where at>0").map_err(err)?;
    let there: HashSet<String> = st.query_map([], |r| r.get::<_, String>(0)).map_err(err)?.map(|b| b.map(|b| safe::bare(&b).to_lowercase()).map_err(err)).collect::<Res<_>>()?;
    let left: HashSet<String> = all.split(',').filter(|b| there.contains(&b.to_lowercase())).map(str::to_string).collect();
    if left.is_empty() {
        db.execute("delete from meta where key=?1", [STAYS]).map_err(err)?;
    } else if left.len() < all.split(',').count() {
        db.execute("insert or replace into meta values(?1,?2)", [STAYS, &left.iter().cloned().collect::<Vec<_>>().join(",")]).map_err(err)?;
    }
    Ok(left)
}

/// Counts the times the library was opened, in it and beside it. One that's behind was put back from
/// somewhere: what it says was deleted long ago may have been brought back since, so the time starts anew.
pub fn count_run(lib: &Lib) -> Res<()> {
    count(lib, true)
}

/// How often it was opened, as it says beside the library.
pub fn run_beside(lib: &Lib) -> Option<u64> {
    // (Another program may just be looking at it. That isn't the same as none.)
    let read = || match std::fs::read_to_string(lib.dir.join("vault.run")) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        other => Ok(other.ok()),
    };
    safe::patiently(read).ok().flatten().and_then(|v| v.trim().parse::<u64>().ok())
}

/// Encryption was turned on just now, or a library came from the PC. This counts as the first time: the next start isn't one after a backup.
pub fn first_run(lib: &Lib) {
    let n = (lib.meta("vault_run").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0).max(run_beside(lib).unwrap_or(0)) + 1).to_string();
    if vault::write_whole(&lib.dir.join("vault.run"), n.as_bytes()).is_ok() {
        let _ = lib.set_meta("vault_run", Some(&n));
    }
}

fn count(lib: &Lib, opened: bool) -> Res<()> {
    let beside = lib.dir.join("vault.run");
    let here = lib.meta("vault_run").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    let there = run_beside(lib);
    if there.is_none_or(|n| n > here) {
        begin_anew(&lib.db())?;
        safe::behind(&lib.db())?;
        let _ = safe::restored(lib);
    } else if opened {
        let _ = safe::begin(lib);
    }
    let next = here.max(there.unwrap_or(0)) + 1;
    lib.set_meta("vault_run", Some(&next.to_string()))?;
    vault::write_whole(&beside, next.to_string().as_bytes())
}

/// Brings deleted files back into the library: all of them, or only these.
pub fn undelete(lib: &Lib, only: Option<&HashSet<String>>) -> Res<usize> {
    let wanted = |b: &str| only.is_none_or(|o| o.contains(b));
    lib.expires_before(); // keeps an eye on the clock
    count(lib, false)?; // a backup from before this mustn't count as the same
    let mut db = lib.db();
    let tx = db.transaction().map_err(err)?;
    let all: Vec<(String, i64)> = tx.prepare(&format!("select blob,file_id from vault_trash where replaced=0{} order by at desc", seen_bin(lib))).map_err(err)?.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    let mut n = 0;
    for (blob, id) in all.into_iter().filter(|b| wanted(&b.0)) {
        if tx.execute("update files set blob=?2,missing=0,original=0 where id=?1 and blob is null and missing=1", params![id, blob]).map_err(err)? == 1 {
            tx.execute("delete from vault_trash where blob=?1", [&blob]).map_err(err)?;
            crate::edit::apart(&tx, id)?;
            n += 1;
        }
    }
    crate::scan::use_copies(&tx, &[])?;
    tx.commit().map_err(err)?;
    // Older versions come back beside the newer one, under another name. So does a file whose place was
    // taken since.
    let older: Vec<String> = db.prepare(&format!("select blob from vault_trash where at>0{}", seen_bin(lib))).map_err(err)?.query_map([], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    let keys = lib.keys().ok_or("Encryption isn't on.")?;
    for blob in older.into_iter().filter(|b| wanted(b)) {
        let Some(mut meta) = blob_path(&db, &blob).and_then(|p| vault::Sealed::open(&keys, &p).ok()).map(|s| s.meta) else { continue };
        // In the vault's own folders it goes where the newer one is now, and not where it was then.
        let now_in: Option<(String, String)> = db.query_row("select d.path,f.name from vault_trash t join files f on f.id=t.file_id join folders d on d.id=f.folder_id where t.blob=?1", [&blob], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(err)?;
        if let Some((dir, name)) = now_in.filter(|n| db::in_safe(&n.0)) {
            (meta.path, meta.root) = (db::join(&dir, &name), vault::SAFE.into());
        }
        db.execute("delete from vault_trash where blob=?1", [&blob]).map_err(err)?;
        if take_in(&mut db, &blob, &meta)? {
            n += 1;
        } else if !in_use(&db, &blob)? {
            db.execute("insert or ignore into vault_trash values(?1,0,?2,1)", params![blob, now()]).map_err(err)?;
        }
    }
    show_roots(&db)?;
    drop(db);
    // (If one of them is deleted again, that's 30 days like any other.)
    staying(&lib.db())?;
    // Right away: an older library that's put back would still have them in the bin, and that's emptied.
    safe::keep(lib);
    Ok(n)
}

/// A folder that was taken out of Hizou is in it again once it has encrypted files. They're nowhere else.
fn show_roots(db: &Connection) -> Res<()> {
    db.execute_batch(&format!(
        "update roots set videos=1,images=1,guard=max(guard,{ONLY}) where videos=0 and images=0
         and exists(select 1 from files f join folders d on d.id=f.folder_id where d.root_id=roots.id and f.blob is not null and f.missing=0);"
    ))
    .map_err(err)
}

/// The vault folder is somewhere else now: its drive got another letter, or it was moved.
pub fn repoint(lib: &Lib, id: i64, to: &Path) -> Res<()> {
    let mine = gate::key_file(lib)?;
    let there = KeyFile::read(&to.join(KEY_FILE)).map_err(|_| "That isn't a vault folder. It should have a file called vault.key in it.")?;
    if !there.same_vault(&mine) {
        return Err("That folder holds another vault's files.".into());
    }
    let mut db = lib.db();
    let tx = db.transaction().map_err(err)?;
    // That folder may be in the list already: then the two become one.
    let same: Option<i64> = tx.query_row("select id from vaults where path=?1 and id<>?2", params![to.to_string_lossy(), id], |r| r.get(0)).optional().map_err(err)?;
    if let Some(other) = same {
        for t in ["files", "vault_trash", "moving"] {
            tx.execute(&format!("update or ignore {t} set blob=?1||substr(blob,instr(blob,'/')) where blob like ?2||'/%'"), [other, id]).map_err(err)?;
        }
        tx.execute("update meta set value=?1||'' where key='vault_dir' and value=?2||''", [other, id]).map_err(err)?;
        tx.execute("delete from vaults where id=?1", [id]).map_err(err)?;
        safe::merged(&tx, id, other)?;
    } else {
        tx.execute("update vaults set path=?2 where id=?1", params![id, to.to_string_lossy()]).map_err(err)?;
    }
    tx.commit().map_err(err)
}

/* ---------- what the page asks for ---------- */

static RUNNING: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
/// The job that runs was stopped because Hizou closes, not by anyone who wants it stopped.
static LEAVING: AtomicBool = AtomicBool::new(false);
static NOW: Mutex<Option<Value>> = Mutex::new(None);
/// Made, and waiting for the recovery key to be typed back.
struct Pending {
    file: KeyFile,
    keys: Arc<Keys>,
    recovery: String,
    /// Only if the gates don't have one yet. It's set when the key was typed back, not before: nobody
    /// is left with a password whose key they never saw.
    password: Option<String>,
}
static PENDING: Mutex<Option<Pending>> = Mutex::new(None);

/// Nobody is going to type that key back any more.
#[cfg(mobile)]
#[tauri::command]
pub fn vault_cancel() {
    *held(&PENDING) = None;
}

fn held<T>(m: &'static Mutex<T>) -> std::sync::MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What runs now (`start`).
static WHAT: Mutex<&str> = Mutex::new("");
/// These go on where they were the next time, so nothing is lost if they stop.
const GOES_ON: [&str; 7] = ["encrypt", "remove", "back", "check", "backup", "practise", "tidy"];

/// Hizou is about to close (leave.rs): a job that can go on another time stops where it's safe, any other one goes
/// on to its end. Says what it is, or None if nothing runs.
#[cfg(desktop)]
pub fn winding_down() -> Option<String> {
    if !running() {
        return None;
    }
    let job = *held(&WHAT);
    let stops = GOES_ON.contains(&job);
    if stops {
        LEAVING.store(true, Ordering::SeqCst);
        STOP.store(true, Ordering::SeqCst);
    }
    let what = held(&NOW).as_ref().and_then(|n| n["what"].as_str().map(str::to_string)).unwrap_or_else(|| "Your encrypted files".into());
    Some(if job == "encrypt" { format!("{what}: Hizou stops at a safe place, and goes on the next time.") } else if stops { format!("{what}: Hizou stops at a safe place. It can go on the next time.") } else { format!("{what}: Hizou finishes this first.") })
}

/// Does Hizou close, rather than somebody want the job stopped?
pub fn closing() -> bool {
    LEAVING.load(Ordering::SeqCst) || media::STOP.load(Ordering::Relaxed)
}

/// Was the job that's running told to stop?
pub fn stopped() -> bool {
    RUNNING.load(Ordering::SeqCst) && STOP.load(Ordering::SeqCst)
}
pub fn running() -> bool {
    RUNNING.load(Ordering::SeqCst)
}

pub const BUSY: &str = "Hizou is still busy with your encrypted files. Wait until that's done, or stop it.";

/// While this is held, no job begins.
#[cfg_attr(desktop, allow(dead_code))]
pub struct Quiet;
#[cfg_attr(desktop, allow(dead_code))]
impl Quiet {
    pub fn take() -> Res<Quiet> {
        if RUNNING.swap(true, Ordering::SeqCst) { Err(BUSY.into()) } else { Ok(Quiet) }
    }
}
impl Drop for Quiet {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::SeqCst);
    }
}

/// Runs a long job in the background, one at a time. The page hears how it's going ("vault"), and
/// what came of it ("vault-done").
pub fn start(app: &AppHandle, what: &'static str, work: impl FnOnce(&Lib, &Go) -> Res<Sum> + Send + 'static) -> Res<()> {
    #[cfg(mobile)]
    crate::phone::own::may_read()?;
    if RUNNING.swap(true, Ordering::SeqCst) {
        return Err(BUSY.into());
    }
    STOP.store(false, Ordering::SeqCst);
    LEAVING.store(false, Ordering::SeqCst);
    *held(&WHAT) = what;
    *held(&NOW) = Some(json!({ "what": "Starting", "done": 0, "total": 0, "bytes": 0, "all": 0 }));
    #[cfg(mobile)]
    crate::phone::own::hold(app);
    let app = app.clone();
    std::thread::spawn(move || {
        let lib = app.state::<Lib>();
        let last = Mutex::new((String::new(), Instant::now() - Duration::from_secs(1)));
        let say = |w: &str, n: [u64; 4]| {
            let mut l = last.lock().unwrap_or_else(|e| e.into_inner());
            if l.0 != w || l.1.elapsed() > Duration::from_millis(200) {
                *l = (w.to_string(), Instant::now());
                let v = json!({ "what": w, "done": n[0], "total": n[1], "bytes": n[2], "all": n[3] });
                *held(&NOW) = Some(v.clone());
                if !lib.gate_shut() {
                    let _ = app.emit("vault", v);
                }
            }
        };
        let go = Go { say: &say, stop: &|| STOP.load(Ordering::SeqCst) || media::STOP.load(Ordering::Relaxed) };
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&lib, &go))).unwrap_or_else(|_| Err("Something went wrong in Hizou. Nothing was deleted by that.".into()));
        #[cfg(mobile)]
        crate::phone::own::written(None, true);
        *held(&NOW) = None;
        RUNNING.store(false, Ordering::SeqCst);
        let out = match out {
            Ok(s) => json!({ "what": what, "sum": quiet(&lib, s) }),
            Err(e) => {
                crate::trouble::job(if what.starts_with("cut") { Problem::Cut } else { Problem::Work }, &e);
                // (A path can be in it.)
                let secret = e.contains(['/', '\\']) && !lib.unlocked.load(Ordering::Relaxed);
                json!({ "what": what, "error": if secret { "It didn't work. Unlock your private folders and try again to see why.".into() } else { e } })
            }
        };
        if lib.gate_shut() {
            *held(&LAST) = Some(out);
        } else {
            let _ = app.emit("vault-done", out);
        }
    });
    Ok(())
}
/// While private folders are locked, no names.
fn quiet(lib: &Lib, mut s: Sum) -> Sum {
    if !s.why.is_empty() && !lib.unlocked.load(Ordering::Relaxed) {
        s.why = vec!["Unlock your private folders and try again to see which.".into()];
    }
    s
}

/// What a job that ended behind shut gates has to say.
static LAST: Mutex<Option<Value>> = Mutex::new(None);

#[tauri::command(async)]
pub fn vault_status(lib: State<Lib>) -> Res<Value> {
    // False if someone or something changed the key file: the recovery key may not work any more.
    let sure = lib.keys().is_none_or(|k| lib.key_file.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_none_or(|f| f.proven(&k)));
    let on = lib.sealed.load(Ordering::SeqCst);
    let here = lib.meta("vault_dir").and_then(|v| v.parse::<i64>().ok());
    let open = lib.unlocked.load(Ordering::Relaxed);
    let int = |k: &str| lib.meta(k).and_then(|v| v.parse::<i64>().ok());
    let backed_up = lib.meta("vault_backup_at").is_some() && lib.meta("vault_newer").is_none();
    let (checked, backup, backup_at) = (int("vault_checked"), lib.meta("vault_backup"), int("vault_backup_at"));
    let db = lib.db();
    let (waits, unread) = safe::told(&db)?;
    let used = |id: i64| db.query_row("select exists(select 1 from files where blob like ?1||'/%') or exists(select 1 from vault_trash where blob like ?1||'/%') or exists(select 1 from moving where blob like ?1||'/%')", [id], |r| r.get::<_, bool>(0)).map_err(err);
    let dirs = vault_dirs(&db).into_iter().map(|(id, p)| Ok(json!({ "id": id, "path": p.to_string_lossy(), "here": p.is_dir(), "now": Some(id) == here, "free": free(&p), "waits": waits.contains(&id), "unread": unread.contains(&id), "used": used(id)? }))).collect::<Res<Vec<Value>>>()?;
    let ready = to_do(&lib, false).replace(" order by i.kind, f.added, f.id", "");
    let roots = crate::library::list(
        &db,
        "select r.id,r.path,r.guard,count(f.id),coalesce(sum(f.size),0),count(f.blob),coalesce(sum(case when f.blob is not null then f.size end),0),coalesce(sum(f.blob is not null and f.original),0)
         from roots r left join folders d on d.root_id=r.id left join files f on f.folder_id=d.id and f.missing=0 where (r.videos or r.images) and (?1 or r.private=0) group by r.id order by r.path",
        [open],
        |r| {
            Ok(json!({ "id": r.get::<_, i64>(0)?, "path": r.get::<_, String>(1)?, "guard": r.get::<_, i64>(2)?, "files": r.get::<_, i64>(3)?, "bytes": r.get::<_, i64>(4)?,
                "safe": db::in_safe(&r.get::<_, String>(1)?), "sealed": r.get::<_, i64>(5)?, "sealedBytes": r.get::<_, i64>(6)?, "originals": r.get::<_, i64>(7)? }))
        },
    )?;
    let one = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0)).map_err(err);
    let untagged = "select count(*) from items i join files f on f.item_id=i.id and f.main=1 join folders d on d.id=f.folder_id join roots r on r.id=d.root_id
        where r.guard>0 and f.missing=0 and f.blob is null and (i.kind=1 or f.dur>0) and not exists(select 1 from auto.found a where a.item_id=i.id) and exists(select 1 from meta where key='tagger' and value='on')";
    Ok(json!({
        "on": on, "dirs": dirs, "roots": roots, "checked": checked, "backup": backup, "backupAt": backup_at, "backedUp": backed_up, "keysSure": sure,
        "waiting": one(&format!("select count(*) from files f join items i on i.id=f.item_id join folders d on d.id=f.folder_id join roots r on r.id=d.root_id where {ready}"))?,
        "untagged": one(untagged)?,
        "deleted": one(&format!("select count(*) from vault_trash where replaced=0{}", seen_bin(&lib)))?, "replaced": one(&format!("select count(*) from vault_trash where replaced=1{}", seen_bin(&lib)))?,
        "running": if running() { held(&NOW).clone() } else { None }, // (none while somebody only holds `Quiet`)
        "last": held(&LAST).take(),
    }))
}

/// The first step: makes the keys and shows the recovery key. Nothing has happened yet.
#[tauri::command(async)]
pub fn vault_begin(lib: State<Lib>, password: String) -> Res<String> {
    if lib.sealed.load(Ordering::SeqCst) {
        return Err("Encryption is on already.".into());
    }
    let first = !lib.has_gate.load(Ordering::SeqCst);
    if first && !cfg!(mobile) {
        return Err("Set a password on the gates first.".into());
    }
    if !first {
        gate::check(&lib, &password)?;
    }
    if !first && !gate::fits(&lib, "gate", &password) {
        return Err("That's your recovery key. Type your password here.".into());
    }
    if password.chars().count() < vault::SHORTEST {
        return Err(format!("Your password is too short to protect files. Change it to at least {} characters first.", vault::SHORTEST));
    }
    let recovery = vault::new_recovery_key()?;
    let (file, keys) = KeyFile::create(&password, &recovery)?;
    // Both ways in are tried before anything depends on them.
    if file.unlock(&password)?.is_none() || file.unlock(&recovery)?.is_none() {
        return Err("The keys couldn't be made properly. Try again.".into());
    }
    *held(&PENDING) = Some(Pending { file, keys: Arc::new(keys), recovery: recovery.clone(), password: first.then_some(password) });
    Ok(recovery)
}

/// The second: the recovery key typed back proves it was written down. Then the library is encrypted.
#[tauri::command(async)]
pub fn vault_confirm(app: AppHandle, lib: State<Lib>, recovery: String) -> Res<()> {
    let pending = held(&PENDING).as_ref().filter(|p| vault::plain(&p.recovery) == vault::plain(&recovery)).map(|p| (p.file.clone(), p.keys.clone(), p.recovery.clone(), p.password.clone()));
    let Some((file, keys, key, password)) = pending else { return Err("That isn't the recovery key you were shown. Check it letter by letter.".into()) };
    if lib.busy.swap(true, Ordering::SeqCst) {
        return Err("Hizou is still busy with your library. Try again when it's done.".into());
    }
    let done = (|| {
        let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
        #[cfg(mobile)]
        if let Some(p) = &password {
            // Before the library, which takes it along. Cut off in between, the key on the screen still works.
            gate::first(&lib, p, Some(&key))?;
            return encrypt_library(&lib, &file, keys).inspect_err(|_| drop(gate::first(&lib, p, None)));
        }
        let _ = password;
        encrypt_library(&lib, &file, keys)?;
        gate::remember(&lib, None, Some(&key))
    })();
    lib.busy.store(false, Ordering::SeqCst);
    // Whatever came of the rest.
    if lib.sealed.load(Ordering::SeqCst) {
        crate::trouble::moved(&lib);
    }
    done?;
    *held(&PENDING) = None;
    if let Some(w) = app.get_webview_window("main") {
        #[cfg(desktop)]
        crate::folderhost::forget_pictures(&w);
        #[cfg(mobile)]
        drop(w);
    }
    let _ = Lib::daily_backup(&lib.dir, lib.keys());
    start(&app, "tidy", |lib, go| tidy(lib, &|w, a, b| (go.say)(w, [a, b, 0, 0]), go.stop).map(|_| Sum::default()))
}

/// The folder itself if it's empty or has a vault in it already. Otherwise one of its own inside, so
/// nothing gets mixed up.
fn own_folder(dir: &Path, name: &str) -> PathBuf {
    let empty = std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_none());
    if empty || dir.join(KEY_FILE).exists() { dir.to_path_buf() } else { dir.join(name) }
}

#[tauri::command(async)]
pub fn vault_folder(lib: State<Lib>, path: String, id: Option<i64>) -> Res<()> {
    if running() {
        return Err(BUSY.into());
    }
    match id {
        Some(id) => repoint(&lib, id, Path::new(&path)),
        None => use_dir(&lib, &own_folder(Path::new(&path), "Hizou Vault")),
    }?;
    safe::keep(&lib);
    Ok(())
}

/// How a folder is kept. Going back to ordinary files is `vault_put_back`.
#[tauri::command(async)]
pub fn vault_guard(lib: State<Lib>, root: i64, guard: i64) -> Res<()> {
    hidden(&lib, root)?;
    not_safe(&lib, root)?;
    let db = lib.db();
    if guard == 0 {
        let any: bool = db.query_row("select exists(select 1 from files f join folders d on d.id=f.folder_id where d.root_id=?1 and f.blob is not null)", [root], |r| r.get(0)).map_err(err)?;
        if any {
            return Err("This folder has encrypted files. Put it back first.".into());
        }
    } else if !lib.sealed.load(Ordering::SeqCst) || !(COPY..=ONLY).contains(&guard) {
        return Err("Turn on encryption first.".into());
    }
    if guard == COPY {
        let only: bool = db.query_row("select exists(select 1 from files f join folders d on d.id=f.folder_id where d.root_id=?1 and f.blob is not null and f.original=0)", [root], |r| r.get(0)).map_err(err)?;
        if only {
            return Err("The originals in this folder are gone already. Put the folder back to have them again.".into());
        }
    }
    db.execute("update roots set guard=?2 where id=?1", [root, guard]).map(|_| ()).map_err(err)
}

#[tauri::command(async)]
pub fn vault_encrypt(app: AppHandle) -> Res<()> {
    start(&app, "encrypt", encrypt_on)
}

/// In the library while encrypting is on its way.
const ON_ITS_WAY: &str = "vault_encrypting";

/// `encrypt`, and it's written down for as long as it isn't through. Someone who presses Stop, a full drive and an error
/// end it. Hizou closing, or a PC that goes off, doesn't: the next start goes on (`wake`).
fn encrypt_on(lib: &Lib, go: &Go) -> Res<Sum> {
    lib.set_meta(ON_ITS_WAY, Some("1"))?;
    let out = encrypt(lib, go);
    let closing = closing();
    if !closing && !(out.as_ref().is_ok_and(|s| !s.stopped && !s.full) && private_left(lib)) {
        lib.set_meta(ON_ITS_WAY, None)?;
    }
    out
}

/// Whether private folders that are locked now still have something to encrypt. It goes on once they're unlocked.
fn private_left(lib: &Lib) -> bool {
    !lib.unlocked.load(Ordering::Relaxed)
        && lib
            .db()
            .query_row(
                "select exists(select 1 from files f join folders d on d.id=f.folder_id join roots r on r.id=d.root_id where r.guard>0 and r.private=1 and f.blob is null and f.missing=0)",
                [],
                |r| r.get(0),
            )
            .unwrap_or(false)
}

/// Encrypting was cut off, and there's something it can do now.
fn cut_off(lib: &Lib) -> bool {
    lib.meta(ON_ITS_WAY).is_some() && lib.keys().is_some() && [true, false].into_iter().any(|ready| files(lib, &to_do(lib, ready), []).is_ok_and(|f| !f.is_empty()))
}

/// Encrypting goes on, if it was cut off.
pub fn go_on(app: &AppHandle) {
    if cut_off(&app.state::<Lib>()) {
        let _ = start(app, "encrypt", encrypt_on);
    }
}

/// Asks for the password once more: this is the one step that takes something away.
#[tauri::command(async)]
pub fn vault_remove_originals(app: AppHandle, window: WebviewWindow, lib: State<Lib>, password: String, for_good: bool, roots: Option<Vec<i64>>) -> Res<()> {
    gate::check(&lib, &password)?;
    #[cfg(desktop)]
    let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    #[cfg(mobile)]
    let owner = (window, 0).1;
    start(&app, "remove", move |lib, go| remove_in(lib, owner, roots.as_deref(), for_good, go))
}

#[tauri::command(async)]
pub fn vault_put_back(app: AppHandle, lib: State<Lib>, root: i64) -> Res<()> {
    hidden(&lib, root)?;
    start(&app, "back", move |lib, go| put_back(lib, root, go))
}

#[tauri::command(async)]
pub fn vault_check(app: AppHandle) -> Res<()> {
    start(&app, "check", check_all)
}

#[tauri::command(async)]
pub fn vault_backup(app: AppHandle, to: String) -> Res<()> {
    start(&app, "backup", move |lib, go| back_up(lib, &own_folder(Path::new(&to), "Hizou Vault backup"), go))
}

/// The Rescue program while it practises. It ends with this.
#[cfg(windows)]
struct Practice {
    child: std::process::Child,
    /// Windows ends it with Hizou, however Hizou ends.
    _tied: Option<crate::win::Tied>,
    lines: std::sync::mpsc::Receiver<String>,
}

#[cfg(windows)]
impl Drop for Practice {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Has the Rescue program open the backup, and gives back how many files it found. The password only goes through the
/// pipe between the two. (The one in the backup is the same to the last byte. Hizou's own is started, because beside
/// the other one somebody could have put something.)
#[cfg(windows)]
fn rehearse(own: &Path, backup: &Path, secret: &str) -> Res<(Practice, usize)> {
    use std::io::{BufRead, Write};
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    const NO_WINDOW: u32 = 0x0800_0000;
    const BELOW_NORMAL: u32 = 0x4000;
    if secret.contains(['\r', '\n']) {
        return Err(NOT_THIS.into());
    }
    let is = std::fs::read(own).map_err(|_| "The Rescue program is missing in Hizou's own folder. Install Hizou again, then try it.")?;
    if !std::fs::read(backup.join(RESCUE)).is_ok_and(|b| b == is) {
        return Err("The Rescue program in the backup is missing, or isn't the one of this Hizou. Back up again, then try it.".into());
    }
    let mut child = Command::new(own)
        .arg(backup)
        .arg("--practise")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(NO_WINDOW | BELOW_NORMAL)
        .spawn()
        .map_err(|e| format!("The Rescue program couldn't be started: {e}"))?;
    let (input, output) = (child.stdin.take(), child.stdout.take());
    let (send, lines) = std::sync::mpsc::channel();
    let p = Practice { _tied: crate::win::Tied::to_us(&child), child, lines };
    let (mut input, output) = input.zip(output).ok_or("The Rescue program couldn't be started.")?;
    std::thread::spawn(move || std::io::BufReader::new(output).lines().map_while(Result::ok).try_for_each(|l| send.send(l)));
    writeln!(input, "{secret}").map_err(|_| CUT_SHORT)?;
    drop(input);
    // A big backup on a slow drive takes a while to look through.
    let next = || p.lines.recv_timeout(Duration::from_secs(300)).map_err(|_| CUT_SHORT);
    let files = next()?.strip_prefix("files ").and_then(|n| n.parse().ok()).ok_or(CUT_SHORT)?;
    if files == 0 {
        return Err("There are no encrypted files in the backup. Back up again, then try it.".into());
    }
    if next()? != "open" {
        return Err(NOT_THIS.into());
    }
    Ok((p, files))
}
#[cfg(windows)]
const CUT_SHORT: &str = "The Rescue program ended before it was done, so this says nothing about your backup. Try it again.";
#[cfg(windows)]
const NOT_THIS: &str = "That doesn't open the backup. Type the password or the recovery key you had when you last backed up.";

/// Listens to the Rescue program until it has tried every file. `lacks`: how many files the backup doesn't have yet.
#[cfg(windows)]
fn practise(lines: &std::sync::mpsc::Receiver<String>, files: usize, lacks: usize, go: &Go) -> Res<Sum> {
    use std::sync::mpsc::RecvTimeoutError::Timeout;
    let mut sum = Sum { others: lacks, ..Default::default() };
    let mut bad = 0;
    loop {
        (go.say)("Practising a rescue", [(sum.done + bad) as u64, files as u64, 0, 0]);
        if (go.stop)() {
            return Ok(Sum { stopped: true, ..Default::default() });
        }
        match lines.recv_timeout(Duration::from_millis(250)) {
            Ok(l) if l == "bad" => bad += 1,
            Ok(l) if l == "end" && sum.done + bad == files => break,
            Ok(l) => sum.add(l.strip_prefix("good ").and_then(|n| n.parse().ok()).ok_or(CUT_SHORT)?),
            Err(Timeout) => {}
            Err(_) => return Err(CUT_SHORT.into()),
        }
    }
    if bad > 0 {
        return Err(format!("The practice found something: the Rescue program couldn't open {bad} of the {files} files in your backup. Choose “Check every file”. It makes damaged ones in the backup again."));
    }
    Ok(sum)
}

/// Tries whether the backup really opens without Hizou. Nothing is written, neither there nor anywhere else.
#[cfg(windows)]
#[tauri::command(async)]
pub fn vault_practise(app: AppHandle, lib: State<Lib>, password: String) -> Res<()> {
    if running() {
        return Err(BUSY.into());
    }
    let backup = lib.meta("vault_backup").map(PathBuf::from).ok_or("There is no backup yet.")?;
    if !backup.is_dir() {
        return Err("The backup can't be reached right now. Connect its drive, then try again.".into());
    }
    let own = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name(RESCUE);
    let (p, files) = rehearse(&own, &backup, &password)?;
    start(&app, "practise", move |lib, go| {
        let lacks = known(lib)?.iter().filter(|(_, at, _)| !vault::place(&backup, &at.file_name().unwrap_or_default().to_string_lossy()).is_file()).count();
        practise(&p.lines, files, lacks, go)
    })
}

#[tauri::command(async)]
pub fn vault_export(app: AppHandle, files: Vec<i64>, to: String) -> Res<()> {
    start(&app, "export", move |lib, go| export(lib, &files, Path::new(&to), go))
}

#[tauri::command(async)]
pub fn vault_deleted(lib: State<Lib>, back: bool) -> Res<usize> {
    if running() {
        return Err(BUSY.into());
    }
    let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
    if back { undelete(&lib, None) } else { empty_trash(&lib, true) }
}

#[tauri::command(async)]
pub fn vault_off(app: AppHandle, lib: State<Lib>, password: String) -> Res<()> {
    gate::check(&lib, &password)?;
    // A vault that was opened again after a reinstall only knows what was typed then.
    #[cfg(mobile)]
    if lib.sealed.load(Ordering::SeqCst) {
        let pw = gate::key_file(&lib)?.is_password(&password);
        gate::remember(&lib, pw.then_some(&password), (!pw).then_some(&password))?;
    }
    if lib.busy.swap(true, Ordering::SeqCst) {
        return Err("Hizou is still busy with your library. Try again when it's done.".into());
    }
    let window = app.get_webview_window("main");
    let begun = start(&app, "off", move |lib, go| {
        struct Done<'a>(&'a Lib);
        impl Drop for Done<'_> {
            fn drop(&mut self) {
                self.0.busy.store(false, Ordering::SeqCst);
            }
        }
        let _done = Done(lib);
        let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
        let mut sum = Sum::default();
        {
            // Not decrypted with the rest: nobody could take it out of there again for good.
            let Some(_log) = crate::trouble::Held::new(lib) else { return Err("Hizou is still busy with your library. Try again in a moment.".into()) };
            for _ in 0..turn_off(lib, &|w, a, b| (go.say)(w, [a, b, 0, 0]))? {
                sum.sorry("An earlier version of a picture couldn't be opened. It's damaged, or was encrypted with other keys, so it stays as it is.".into());
            }
        }
        // Pictures come from their folders again, which the page has to be loaded for.
        if let Some(w) = window {
            #[cfg(desktop)]
            crate::folderhost::start(&w);
            #[cfg(mobile)]
            drop(w);
        }
        Ok(sum)
    });
    if begun.is_err() {
        lib.busy.store(false, Ordering::SeqCst);
    }
    begun
}

#[tauri::command]
pub fn vault_stop() {
    STOP.store(true, Ordering::SeqCst);
}

/// After the password, in the background: finishes what was cut off, and clears out old deleted files.
pub fn wake(app: &AppHandle) {
    let lib = app.state::<Lib>();
    if count_run(&lib).is_ok() {
        let _ = empty_trash(&lib, false);
    }
    crate::edit::forget_old(&lib);
    let on = cut_off(&lib);
    let begun = start(app, if on { "encrypt" } else { "tidy" }, move |lib, go| {
        // First: what's beside the library only counts if it's from this time.
        safe::keep(lib);
        sweep_all(lib);
        spread_keys(lib);
        rescue_again(lib, rescue().as_deref());
        let _ = safe::recover(lib);
        safe::keep(lib);
        if on {
            return encrypt_on(lib, go);
        }
        tidy(lib, &|w, a, b| (go.say)(w, [a, b, 0, 0]), go.stop).map(|_| Sum::default())
    });
    if begun.is_err() {
        safe::keep(&lib);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUIET: Go = Go { say: &|_, _| {}, stop: &|| false };
    const REC: &str = "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01";

    struct Set {
        base: PathBuf,
        lib: Lib,
        pics: PathBuf,
    }

    #[test]
    fn encrypting_that_was_cut_off_goes_on_and_a_stopped_one_does_not() {
        let s = set("goes-on");
        on(&s, COPY);
        s.lib.unlocked.store(true, Ordering::SeqCst);
        // Hizou closes in the middle.
        LEAVING.store(true, Ordering::SeqCst);
        let out = encrypt_on(&s.lib, &Go { say: &|_, _| {}, stop: &|| true }).unwrap();
        assert!(out.stopped && cut_off(&s.lib));
        // Someone presses Stop.
        LEAVING.store(false, Ordering::SeqCst);
        encrypt_on(&s.lib, &Go { say: &|_, _| {}, stop: &|| true }).unwrap();
        assert!(!cut_off(&s.lib) && s.lib.meta(ON_ITS_WAY).is_none());
        // Private folders that are locked say nothing, and are done once they're unlocked.
        s.lib.db().execute("update roots set private=1", []).unwrap();
        s.lib.unlocked.store(false, Ordering::SeqCst);
        assert_eq!(encrypt_on(&s.lib, &QUIET).unwrap().done, 0);
        assert!(!cut_off(&s.lib) && s.lib.meta(ON_ITS_WAY).is_some());
        s.lib.unlocked.store(true, Ordering::SeqCst);
        assert!(cut_off(&s.lib));
        assert_eq!(encrypt_on(&s.lib, &QUIET).unwrap().done, 3);
        assert!(s.lib.meta(ON_ITS_WAY).is_none());
        done(s);
    }

    #[cfg(windows)]
    #[test]
    fn a_tied_program_ends_with_its_tie() {
        let mut child = std::process::Command::new("ping").args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let tied = crate::win::Tied::to_us(&child).expect("Windows ties it");
        assert!(child.try_wait().unwrap().is_none());
        drop(tied);
        let since = Instant::now();
        while child.try_wait().unwrap().is_none() {
            assert!(since.elapsed() < Duration::from_secs(5), "it still runs");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_practice_only_counts_when_every_file_was_tried() {
        let hear = |lines: &[&str], stop: bool| {
            let (send, lines_in) = std::sync::mpsc::channel();
            lines.iter().for_each(|l| send.send(l.to_string()).unwrap());
            drop(send);
            practise(&lines_in, 2, 1, &Go { say: &|_, _| {}, stop: &|| stop })
        };
        let s = hear(&["good 5", "good 7", "end"], false).unwrap();
        assert_eq!((s.done, s.bytes, s.others, s.failed), (2, 12, 1, 0));
        assert!(hear(&["good 5", "bad", "end"], false).unwrap_err().contains("1 of the 2 files"));
        for early in [&["good 5", "good 7"][..], &["good 5", "end"], &["good 5", "something else"], &[]] {
            assert_eq!(hear(early, false).unwrap_err(), CUT_SHORT);
        }
        assert!(hear(&["good 5"], true).unwrap().stopped);
    }

    /// The real Rescue program, if it was built (`cargo build --bin hizou-rescue`), on the sample vault.
    #[cfg(windows)]
    #[test]
    fn a_practice_with_the_real_program() {
        let exe = std::env::current_exe().unwrap().ancestors().nth(2).unwrap().join("hizou-rescue.exe");
        if !exe.is_file() {
            return;
        }
        let (old, to) = (Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/vault-1"), std::env::temp_dir().join(format!("hizou-practise-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&to);
        std::fs::create_dir_all(&to).unwrap();
        let mut files = Vec::new();
        vault::find_sealed(&old, &mut files);
        for f in files.iter().chain([&old.join(KEY_FILE)]) {
            let copy = to.join(f.strip_prefix(&old).unwrap());
            std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
            std::fs::copy(f, copy).unwrap();
        }
        let secret = "the sample's password";
        assert!(rehearse(&exe, &to, secret).is_err_and(|e| e.contains("missing, or isn't the one")));
        std::fs::write(to.join(RESCUE), b"another program").unwrap();
        assert!(rehearse(&exe, &to, secret).is_err_and(|e| e.contains("missing, or isn't the one")));
        std::fs::copy(&exe, to.join(RESCUE)).unwrap();
        assert_eq!(rehearse(&exe, &to, "not the password").err().unwrap(), NOT_THIS);
        let (p, n) = rehearse(&exe, &to, secret).unwrap();
        let s = practise(&p.lines, n, 0, &QUIET).unwrap();
        assert_eq!((n, s.done, s.bytes), (2, 2, 150_015));
        // Stopped: the program is gone with it.
        let (mut p, _) = rehearse(&exe, &to, secret).unwrap();
        p.child.kill().unwrap();
        assert!(p.child.wait().is_ok());
        drop(p);
        std::fs::remove_dir_all(&to).unwrap();
    }

    /// A library with two videos and a picture, and a vault beside it.
    fn set(name: &str) -> Set {
        let base = std::env::temp_dir().join(format!("hizou-secure-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let pics = base.join("pics");
        std::fs::create_dir_all(pics.join("deep")).unwrap();
        std::fs::write(pics.join("one.mp4"), vec![1u8; 200_000]).unwrap();
        std::fs::write(pics.join(r"deep\two.mp4"), vec![2u8; 70_000]).unwrap();
        std::fs::write(pics.join(r"deep\three.png"), b"a picture").unwrap();
        std::fs::write(pics.join(r"deep\notes.txt"), b"mine").unwrap();
        let lib = Lib::open(&base.join("data")).unwrap();
        lib.db().execute("insert into roots(path) values(?1)", [pics.to_string_lossy()]).unwrap();
        scan(&lib);
        lib.db().execute_batch(&format!("update items set media={TRIED}|1; insert into plays(item_id,at) values(1,5); insert into auto.words(name,kind) values('SECRETWORD',0);")).unwrap();
        for i in 1..=3 {
            std::fs::write(lib.media(&format!("cover/{i}.jpg")), format!("cover {i}")).unwrap();
        }
        std::fs::write(lib.dir.join("archive/stash x.sqlite"), b"SECRETWORD stash").unwrap();
        Lib::daily_backup(&lib.dir, None).unwrap();
        Set { base, lib, pics }
    }
    fn scan(lib: &Lib) -> crate::scan::Summary {
        crate::scan::run(lib, &|_, _, _| {}).unwrap()
    }
    fn on(s: &Set, guard: i64) -> Arc<Keys> {
        let (file, keys) = KeyFile::create("a good password", REC).unwrap();
        let keys = Arc::new(keys);
        encrypt_library(&s.lib, &file, keys.clone()).unwrap();
        tidy(&s.lib, &|_, _, _| {}, &|| false).unwrap();
        use_dir(&s.lib, &s.base.join("vault")).unwrap();
        s.lib.db().execute("update roots set guard=?1", [guard]).unwrap();
        keys
    }
    fn n(lib: &Lib, sql: &str) -> i64 {
        lib.db().query_row(sql, [], |r| r.get(0)).unwrap()
    }
    fn everything(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.path().is_dir() { everything(&e.path(), out) } else { out.push(e.path()) }
        }
    }
    fn has(b: &[u8], w: &[u8]) -> bool {
        b.windows(w.len()).any(|x| x == w)
    }
    fn done(s: Set) {
        drop(s.lib);
        let _ = std::fs::remove_dir_all(s.base);
    }

    /// The phone's own files and the PC's, side by side in one library.
    #[test]
    fn the_phones_own_files_stay() {
        use crate::bring::{bring, here};
        let s = set("phone-own");
        on(&s, ONLY);
        encrypt(&s.lib, &QUIET).unwrap();
        let copy = s.base.join("copy");
        back_up(&s.lib, &copy, &QUIET).unwrap();
        let state = |dir: &Path| {
            let mut all = vec![];
            everything(dir, &mut all);
            all.sort();
            all.into_iter().map(|p| (std::fs::read(&p).unwrap(), p)).collect::<Vec<_>>()
        };
        let before = state(&copy);

        // A phone with photos of its own, and one video that's on the PC too. Then the PC's vault comes.
        let dcim = s.base.join("dcim");
        std::fs::create_dir_all(&dcim).unwrap();
        std::fs::write(dcim.join("mine.png"), b"a photo").unwrap();
        std::fs::write(dcim.join("clip.mp4"), vec![9u8; 80_000]).unwrap();
        std::fs::write(dcim.join("same.mp4"), vec![1u8; 200_000]).unwrap();
        let phone = Lib::open(&s.base.join("phone")).unwrap();
        db::number_high(&phone.db()).unwrap();
        assert!(crate::library::is_empty(&phone));
        phone.db().execute("insert into roots(path) values(?1)", [dcim.to_string_lossy()]).unwrap();
        assert_eq!(scan(&phone).added, 3);
        let own = "select count(*) from files f join folders d on d.id=f.folder_id where d.path like '%dcim' and f.missing=0";
        let id = n(&phone, "select item_id from files where name='mine.png'");
        assert!(id > db::PHONE);
        phone.db().execute_batch(&format!("update items set media={TRIED}|1; update items set favorite=1 where id={id}; insert into plays(item_id,at) values({id},7); insert into tags(name) values('sea'); insert into item_tags(item_id,tag_id) select {id},id from tags where name='sea';")).unwrap();
        let mine = |p: &Lib| {
            assert_eq!(n(p, own), 3);
            assert_eq!(n(p, &format!("select count(*) from items i join plays l on l.item_id=i.id join item_tags x on x.item_id=i.id join tags t on t.id=x.tag_id where i.id={id} and i.favorite=1 and t.name='sea'")), 1);
            assert_eq!((n(p, "select count(*) from files where missing=0"), here(p).unwrap().len()), (6, 6));
            assert_eq!(n(p, "select count(*) from (select item_id from files group by item_id having sum(main)<>1)"), 0);
            assert_eq!(n(p, "select count(*) from pragma_foreign_key_check"), 0);
        };
        bring(&phone, &copy, "a good password").unwrap();
        mine(&phone);
        assert_eq!(scan(&phone), crate::scan::Summary::default(), "the PC's folders aren't looked for");

        // Nothing goes into the PC's folder, and its files aren't the phone's to change.
        assert!(encrypt(&phone, &QUIET).is_err() && use_dir(&phone, &copy).is_err() && use_dir(&phone, &copy.join("x")).is_err());
        use_dir(&phone, &s.base.join("own")).unwrap();
        phone.db().execute(&format!("update roots set guard=2 where id>{}", db::PHONE), []).unwrap();
        phone.db().execute("update items set media=65", []).unwrap();
        assert_eq!(encrypt(&phone, &QUIET).unwrap(), Sum { done: 3, bytes: 280_007, ..Default::default() });
        assert_eq!(remove_originals(&phone, 0, true, &QUIET).unwrap().done, 3);
        assert!(!dcim.join("mine.png").exists() && s.pics.join("one.mp4").exists(), "only the phone's");
        mine(&phone);
        let pc = n(&phone, "select min(id) from roots");
        assert_eq!(put_back(&phone, pc, &QUIET).unwrap_err(), READ_ONLY);
        assert!(decrypt_library(&phone, &|_, _, _| {}).is_err());
        phone.db().execute("insert into vault_trash select blob,id,1,0 from files where blob like '0/%' limit 1", []).unwrap();
        phone.db().execute("update files set blob=null,missing=1 where blob in (select blob from vault_trash)", []).unwrap();
        assert_eq!((empty_trash(&phone, false).unwrap(), empty_trash(&phone, true).unwrap()), (0, 0));

        // A newer copy, opened with a new password: the encrypted ones still open.
        let (file, _) = KeyFile::unlock_any(&[copy.join(KEY_FILE)], "a good password").unwrap().unwrap();
        assert_eq!(state(&copy), before, "the folder from the PC is as it was");
        let newer = file.with_password(&s.lib.keys().unwrap(), "another password").unwrap();
        newer.write(&copy.join(KEY_FILE)).unwrap();
        newer.write(&copy.join("library").join(KEY_FILE)).unwrap();
        let before = state(&copy);
        bring(&phone, &copy, "another password").unwrap();
        mine(&phone);
        let photo = n(&phone, "select id from files where name='mine.png'");
        assert_eq!(open(&phone, photo).unwrap().all().unwrap(), b"a photo");
        assert_eq!(KeyFile::read(&s.base.join("own").join(KEY_FILE)).unwrap(), newer);

        // The phone's clock was wrong: what's in its bin waits another 30 days, also with a newer library.
        let reset = now().to_string();
        for (k, v) in [("clock", &reset), ("clock_high", &(now() + 90 * db::DAY).to_string()), ("clock_reset", &reset)] {
            phone.set_meta(k, Some(v)).unwrap();
        }
        bring(&phone, &copy, "another password").unwrap();
        assert_eq!(phone.meta("clock_reset"), Some(reset));
        assert!(phone.meta("clock").is_some() && phone.meta("clock_high").is_some());
        assert!(phone.expires_before().is_none());
        for k in ["clock_high", "clock_reset"] {
            phone.set_meta(k, None).unwrap();
        }
        // Another vault would lock the phone out of its own files, so it's refused and nothing changes.
        let t = set("phone-other");
        let (file, keys) = KeyFile::create("a good password", REC).unwrap();
        encrypt_library(&t.lib, &file, Arc::new(keys)).unwrap();
        use_dir(&t.lib, &t.base.join("vault")).unwrap();
        t.lib.db().execute("update roots set guard=2", []).unwrap();
        encrypt(&t.lib, &QUIET).unwrap();
        back_up(&t.lib, &t.base.join("copy"), &QUIET).unwrap();
        assert!(bring(&phone, &t.base.join("copy"), "a good password").unwrap_err().starts_with("This is a different vault"));
        mine(&phone);
        assert!(bring(&phone, &s.base.join("own"), "another password").is_err(), "its own folder isn't one from the PC");

        // The library is lost: a copy without one, and the phone's files come back out of their folder.
        std::fs::remove_dir_all(copy.join("library")).unwrap();
        bring(&phone, &copy, "another password").unwrap();
        mine(&phone);
        let root = n(&phone, &format!("select max(id) from roots where id>{}", db::PHONE));
        assert_eq!(put_back(&phone, root, &QUIET).unwrap().done, 3);
        assert_eq!(std::fs::read(dcim.join("mine.png")).unwrap(), b"a photo");
        let left: Vec<_> = before.into_iter().filter(|b| !b.1.starts_with(copy.join("library"))).collect();
        assert_eq!(state(&copy), left, "the folder from the PC is as it was");
        drop(phone);
        done(t);
        done(s);
    }

    /// Somebody had the drive with the vault and the one with the backup.
    #[test]
    fn a_changed_rescue_program_is_replaced() {
        let s = set("rescue");
        on(&s, COPY);
        encrypt(&s.lib, &QUIET).unwrap();
        let spare = s.base.join("spare");
        back_up(&s.lib, &spare, &QUIET).unwrap();
        let (vault, ours) = (s.base.join("vault"), b"the installed program".to_vec());
        rescue_again(&s.lib, Some(&ours));
        for dir in [&vault, &spare] {
            assert_eq!(std::fs::read(dir.join(RESCUE)).unwrap(), ours);
            assert!(std::fs::read_to_string(dir.join("Read me.txt")).unwrap().contains("out of your hands"));
        }
        // Changed without changing its length, and a link to somebody's own file.
        std::fs::write(vault.join(RESCUE), b"THE INSTALLED PROGRAM").unwrap();
        std::fs::write(vault.join("Read me.txt"), b"Type your password here").unwrap();
        let mine = s.base.join("mine.txt");
        std::fs::write(&mine, b"my own text").unwrap();
        std::fs::remove_file(spare.join(RESCUE)).unwrap();
        for n in [RESCUE.to_string(), format!("{RESCUE}.partial"), "Read me.txt.partial".into()] {
            std::fs::hard_link(&mine, spare.join(n)).unwrap();
        }
        rescue_again(&s.lib, Some(&ours));
        for dir in [&vault, &spare] {
            assert_eq!(std::fs::read(dir.join(RESCUE)).unwrap(), ours);
            assert_eq!(std::fs::read(dir.join("Read me.txt")).unwrap(), README.as_bytes());
        }
        assert_eq!(std::fs::read(&mine).unwrap(), b"my own text");
        // The same for a cover in the backup.
        let cover = spare.join("library/media/cover/1.jpg.hzp");
        std::fs::remove_file(&cover).unwrap();
        std::fs::hard_link(&mine, &cover).unwrap();
        std::fs::hard_link(&mine, cover.with_file_name("1.jpg.hzp.partial")).unwrap();
        back_up(&s.lib, &spare, &QUIET).unwrap();
        assert_eq!(std::fs::read(&mine).unwrap(), b"my own text");
        assert_eq!(std::fs::read(&cover).unwrap(), std::fs::read(s.lib.media("cover/1.jpg.hzp")).unwrap());
        // A folder that isn't there isn't made.
        std::fs::rename(&spare, s.base.join("away")).unwrap();
        rescue_again(&s.lib, Some(&ours));
        assert!(!spare.exists());
        done(s);
    }

    #[test]
    fn a_copy_is_saved_without_the_vaults_drive() {
        let s = set("export");
        on(&s, COPY);
        encrypt(&s.lib, &QUIET).unwrap();
        let out = s.base.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let one = n(&s.lib, "select id from files where name='one.mp4'");
        std::fs::rename(s.base.join("vault"), s.base.join("vault away")).unwrap();
        assert_eq!(export(&s.lib, &[one], &out, &QUIET).unwrap(), Sum { done: 1, bytes: 200_000, ..Default::default() });
        assert_eq!(std::fs::read(out.join("one.mp4")).unwrap(), vec![1u8; 200_000]);
        // And without the original's. Nothing half is ever left.
        std::fs::rename(s.base.join("vault away"), s.base.join("vault")).unwrap();
        std::fs::rename(&s.pics, s.base.join("pics away")).unwrap();
        assert_eq!(export(&s.lib, &[one], &out, &QUIET).unwrap().done, 1);
        assert_eq!(std::fs::read(out.join("one (2).mp4")).unwrap(), vec![1u8; 200_000]);
        std::fs::rename(s.base.join("vault"), s.base.join("vault away")).unwrap();
        assert_eq!(export(&s.lib, &[one], &out, &QUIET).unwrap().failed, 1);
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 2);
        done(s);
    }

    /// Earlier versions in Hizou's folder only open with the keys they were kept with.
    #[test]
    fn another_vault_waits_for_earlier_versions() {
        use crate::bring::bring;
        let png = |c: u8| {
            let mut o = std::io::Cursor::new(Vec::new());
            image::RgbImage::from_pixel(8, 8, image::Rgb([c, c, c])).write_to(&mut o, image::ImageFormat::Png).unwrap();
            o.into_inner()
        };
        // The PC's.
        let s = set("older-pc");
        on(&s, ONLY);
        encrypt(&s.lib, &QUIET).unwrap();
        let copy = s.base.join("copy");
        back_up(&s.lib, &copy, &QUIET).unwrap();
        // A phone with its own keys, and one picture that was edited in an ordinary folder.
        let dcim = s.base.join("dcim");
        std::fs::create_dir_all(&dcim).unwrap();
        std::fs::write(dcim.join("mine.png"), png(10)).unwrap();
        let phone = Lib::open(&s.base.join("phone")).unwrap();
        db::number_high(&phone.db()).unwrap();
        phone.db().execute("insert into roots(path) values(?1)", [dcim.to_string_lossy()]).unwrap();
        scan(&phone);
        let (file, keys) = KeyFile::create("another password", REC).unwrap();
        encrypt_library(&phone, &file, Arc::new(keys)).unwrap();
        let mine = n(&phone, "select id from files where name='mine.png'");
        crate::edit::save(&phone, mine, png(200), "png").unwrap();
        assert!(bring(&phone, &copy, "a good password").unwrap_err().contains("earlier versions"));
        // Nothing was changed, and it still opens.
        let kept = crate::edit::kept(&phone);
        assert_eq!(kept.len(), 1);
        assert_eq!(crate::edit::older_bytes(&phone, mine, &format!("k:{}", kept[0].0)).unwrap().0, png(10));
        // Once it's out of the bin, the other vault can come. (One that opens with no key here isn't waited for.)
        crate::trash::delete_now(&phone, &[format!("k:{}", kept[0].0)]).unwrap();
        std::fs::write(phone.media(&format!("older/{mine}.{}.png.hzp", now())), b"of nobody").unwrap();
        bring(&phone, &copy, "a good password").unwrap();
        assert_eq!(n(&phone, "select count(*) from files where name='mine.png'"), 1);
        drop(phone);
        done(s);
    }

    /// What was kept with other keys can't be opened, and isn't deleted with the rest.
    #[test]
    fn turning_it_off_leaves_what_it_cant_open() {
        let s = set("off-other");
        let keys = on(&s, 0);
        let (_, other) = KeyFile::create("another password", REC).unwrap();
        let name = |id: i64| format!("older/{id}.{}.png", now());
        let (ours, theirs) = (name(3), name(2));
        std::fs::create_dir_all(s.lib.media("older")).unwrap();
        for (k, rel) in [(&*keys, &ours), (&other, &theirs)] {
            std::fs::write(s.lib.media(&format!("{rel}.hzp")), vault::seal_picture(k, rel, b"as it was").unwrap()).unwrap();
        }
        let before = std::fs::read(s.lib.media(&format!("{theirs}.hzp"))).unwrap();
        assert_eq!(decrypt_library(&s.lib, &|_, _, _| {}).unwrap(), 1);
        assert_eq!(std::fs::read(s.lib.media(&ours)).unwrap(), b"as it was");
        assert!(!s.lib.media(&format!("{ours}.hzp")).exists() && !s.lib.media(&theirs).exists());
        assert_eq!(std::fs::read(s.lib.media(&format!("{theirs}.hzp"))).unwrap(), before);
        done(s);
    }

    /// Cut off between encrypting a file and writing that down. It isn't encrypted a second time.
    #[test]
    fn an_encrypted_file_nobody_wrote_down_is_taken_in() {
        let s = set("unwritten");
        on(&s, ONLY);
        encrypt(&s.lib, &QUIET).unwrap();
        let id = n(&s.lib, "select id from files where name='one.mp4'");
        s.lib.db().execute("update files set blob=null where id=?1", [id]).unwrap();
        assert_eq!(encrypt(&s.lib, &QUIET).unwrap().done, 0);
        scan(&s.lib);
        assert_eq!((n(&s.lib, "select count(*) from files"), n(&s.lib, "select count(*) from files where blob is not null and original=1")), (3, 3));
        let mut all = vec![];
        everything(&s.base.join("vault/files"), &mut all);
        assert_eq!(all.len(), 3);
        done(s);
    }

    /// Hizou is uninstalled on the phone: its library is gone, and the folder with encrypted files stays.
    #[test]
    fn the_phones_vault_opens_again() {
        use crate::bring::{bring, reopen};
        let s = set("phone-again");
        // Encrypted on the phone: one folder with the originals removed, one with copies beside them.
        let (dcim, movies, own) = (s.base.join("DCIM"), s.base.join("trips"), s.base.join("own"));
        let files = [dcim.join("Camera").join("a.png"), dcim.join("Camera").join("b.mp4"), movies.join("2024").join("c.mp4")];
        for (i, f) in files.iter().enumerate() {
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, vec![i as u8 + 1; 50_000 + i]).unwrap();
        }
        let phone = Lib::open(&s.base.join("phone")).unwrap();
        db::number_high(&phone.db()).unwrap();
        for r in [&dcim, &movies] {
            phone.db().execute("insert into roots(path) values(?1)", [r.to_string_lossy()]).unwrap();
        }
        scan(&phone);
        gate::set(&phone, "", "a good password").unwrap();
        let (file, keys) = KeyFile::create("a good password", REC).unwrap();
        encrypt_library(&phone, &file, Arc::new(keys)).unwrap();
        use_dir(&phone, &own).unwrap();
        phone.db().execute_batch(&format!("update items set media={TRIED}|1; update roots set guard=1+(path like '%DCIM');")).unwrap();
        assert_eq!(encrypt(&phone, &QUIET).unwrap().done, 3);
        assert_eq!(remove_originals(&phone, 0, true, &QUIET).unwrap().done, 2);
        assert!(!files[0].exists() && !files[1].exists() && files[2].exists());
        drop(phone);

        let state = || {
            let mut all = vec![];
            everything(&own.join("files"), &mut all);
            all.sort();
            all.into_iter().map(|p| (std::fs::read(&p).unwrap(), p)).collect::<Vec<_>>()
        };
        let before = state();
        let new = |name: &str| {
            let l = Lib::open(&s.base.join(name)).unwrap();
            db::number_high(&l.db()).unwrap();
            l
        };
        let phone = new("phone 2");
        assert_eq!(reopen(&phone, &own, "a bad password").unwrap_err(), "That's not it.");
        assert!(!db::is_sealed(&phone.dir));
        reopen(&phone, &own, "a good password").unwrap();
        assert!(state() == before && db::is_sealed(&phone.dir));
        assert_eq!((n(&phone, "select count(*) from files where missing=0 and blob like '%/%'"), n(&phone, &format!("select count(*) from files where id<{}", db::PHONE))), (3, 0));
        assert_eq!(n(&phone, "select count(*) from roots where path like '%DCIM' and guard=2"), 1);
        assert_eq!(n(&phone, "select count(*) from roots where path like '%trips' and guard=1"), 1);
        assert_eq!(n(&phone, "select sum(original) from files where blob is not null"), 1);
        scan(&phone);
        assert_eq!(n(&phone, "select count(*) from files where missing=0 and blob is not null"), 3);
        let root = n(&phone, "select id from roots where path like '%DCIM'");
        assert_eq!(put_back(&phone, root, &QUIET).unwrap().done, 2);
        assert_eq!(std::fs::read(&files[0]).unwrap(), vec![1u8; 50_000]);
        assert_eq!(std::fs::read(&files[1]).unwrap(), vec![2u8; 50_001]);
        // With the recovery key too. Then the password is whatever it was.
        let again = new("phone 3");
        reopen(&again, &own, REC).unwrap();
        assert!(gate::check(&again, "a good password").is_ok());

        // Another vault is open already: nothing changes.
        on(&s, ONLY);
        encrypt(&s.lib, &QUIET).unwrap();
        back_up(&s.lib, &s.base.join("copy"), &QUIET).unwrap();
        let other = new("phone 4");
        bring(&other, &s.base.join("copy"), "a good password").unwrap();
        let had = n(&other, "select count(*) from files");
        if !s.lib.keys().unwrap().eq(&phone.keys().unwrap()) {
            assert!(reopen(&other, &own, "a good password").unwrap_err().starts_with("These files were encrypted with other keys"));
        }
        assert_eq!((n(&other, "select count(*) from files"), n(&other, "select count(*) from vaults")), (had, 1));
        drop((phone, again, other));
        done(s);
    }

    /// After a reinstall the camera starts counting anew, and makes another picture with an old name. Both
    /// stay. And the key file was changed by something: it's put right before anything is built on it.
    #[test]
    fn another_picture_took_the_name_meanwhile() {
        use crate::bring::reopen;
        let s = set("phone-names");
        let (dcim, trips, own) = (s.base.join("DCIM"), s.base.join("trips"), s.base.join("own"));
        let files = [dcim.join("a.png"), dcim.join("b.png"), trips.join("c.png"), trips.join("d.png")];
        for (i, f) in files.iter().enumerate() {
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, vec![i as u8 + 1; 50_000]).unwrap();
        }
        let new = |name: &str| {
            let l = Lib::open(&s.base.join(name)).unwrap();
            db::number_high(&l.db()).unwrap();
            l
        };
        let phone = new("phone");
        for r in [&dcim, &trips] {
            phone.db().execute("insert into roots(path) values(?1)", [r.to_string_lossy()]).unwrap();
        }
        scan(&phone);
        gate::set(&phone, "", "a good password").unwrap();
        let (file, keys) = KeyFile::create("a good password", REC).unwrap();
        encrypt_library(&phone, &file, Arc::new(keys)).unwrap();
        use_dir(&phone, &own).unwrap();
        phone.db().execute_batch(&format!("update items set media={TRIED}|1; update roots set guard=2;")).unwrap();
        encrypt(&phone, &QUIET).unwrap();
        // Only the folder that was named, though the other one is to be emptied as well.
        let dcim_id = n(&phone, "select id from roots where path like '%DCIM'");
        assert_eq!(remove_in(&phone, 0, Some(&[dcim_id]), true, &QUIET).unwrap().done, 2);
        assert!(!files[0].exists() && !files[1].exists() && files[2].exists() && files[3].exists());
        drop(phone);

        std::fs::create_dir_all(&dcim).unwrap();
        std::fs::write(&files[0], vec![9u8; 50_000]).unwrap(); // the same size, another picture
        // Later than the first one, also when this runs fast: within a second it would count as the same.
        std::fs::File::options().write(true).open(&files[0]).unwrap().set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(60)).unwrap();
        std::fs::write(&files[1], vec![9u8; 70_000]).unwrap();
        std::fs::remove_file(&files[3]).unwrap(); // deleted in the gallery
        let at = own.join(KEY_FILE);
        let was: serde_json::Value = serde_json::from_slice(&std::fs::read(&at).unwrap()).unwrap();
        let mut bad = was.clone();
        bad["recovery"]["sealed"] = was["password"]["sealed"].clone();
        std::fs::write(&at, bad.to_string()).unwrap();

        let phone = new("phone 2");
        reopen(&phone, &own, "a good password").unwrap();
        for _ in 0..2 {
            scan(&phone);
        }
        assert_eq!(n(&phone, "select count(*) from vault_trash"), 0, "nothing waits to be deleted");
        assert_eq!((n(&phone, "select count(*) from files where missing=0"), n(&phone, "select count(*) from files where blob is not null and missing=0")), (6, 4));
        assert_eq!(n(&phone, "select count(*) from roots where path like '%trips' and guard=1"), 1, "an original is still there: nobody is offered to remove it");
        let mut sealed = vec![];
        everything(&own.join("files"), &mut sealed);
        assert_eq!(sealed.len(), 4);
        // The recovery key opens it again, also after another reinstall.
        assert!(KeyFile::read(&at).unwrap().unlock(REC).unwrap().is_some());
        drop(phone);
        let phone = new("phone 3");
        reopen(&phone, &own, REC).unwrap();
        scan(&phone);
        assert_eq!(put_back(&phone, n(&phone, "select id from roots where path like '%DCIM'"), &QUIET).unwrap().done, 2);
        assert_eq!((std::fs::read(&files[0]).unwrap(), std::fs::read(&files[1]).unwrap()), (vec![9u8; 50_000], vec![9u8; 70_000]));
        let mut back: Vec<u8> = std::fs::read_dir(&dcim).unwrap().flatten().map(|e| std::fs::read(e.path()).unwrap()[0]).collect();
        back.sort();
        assert_eq!(back, [1, 2, 9, 9]);
        drop(phone);
        done(s);
    }

    /// Cut off while one library took over from another.
    #[test]
    fn a_half_taken_library_is_put_back() {
        use crate::bring::mend;
        let s = set("phone-half");
        let names = ["library.vdb", "auto.vdb", KEY_FILE];
        // How many of the old ones had moved, and how many of the new ones had come.
        for (moved, came) in [(0, 0), (1, 0), (2, 0), (3, 0), (3, 1), (3, 3)] {
            let dir = s.base.join(format!("half {moved} {came}"));
            std::fs::create_dir_all(dir.join("before")).unwrap();
            std::fs::create_dir_all(dir.join("backups")).unwrap();
            for (i, n) in names.iter().enumerate() {
                std::fs::write(if i < moved { dir.join("before").join(n) } else { dir.join(n) }, b"old").unwrap();
                if i < came {
                    std::fs::write(dir.join(n), b"new").unwrap();
                }
            }
            mend(&dir);
            for n in names {
                assert_eq!(std::fs::read(dir.join(n)).unwrap(), b"old", "{moved} {came} {n}");
            }
        }
        done(s);
    }

    /// Cut off while an ordinary copy was written: it doesn't stay there for other apps to read.
    #[test]
    fn half_copies_are_swept_up() {
        let s = set("sweep");
        on(&s, ONLY);
        let out = s.base.join("out");
        std::fs::create_dir_all(&out).unwrap();
        s.lib.set_meta("exporting", Some(&out.to_string_lossy())).unwrap();
        let half = [vault::unfinished(&out.join("x.jpg")).unwrap(), vault::unfinished(&s.pics.join("x.jpg")).unwrap()];
        let mine = [out.join(".hizou-notes.partial"), out.join("film.partial")];
        half.iter().chain(&mine).for_each(|p| std::fs::write(p, b"half").unwrap());
        sweep_all(&s.lib);
        assert!(half.iter().all(|p| !p.exists()) && mine.iter().all(|p| p.exists()) && s.lib.meta("exporting").is_none());
        done(s);
    }

    /// Only empty folders go, and never the ones Android's own apps use.
    #[test]
    fn the_phone_keeps_its_own_folders() {
        let base = std::env::temp_dir().join(format!("hizou-clear-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        for d in ["DCIM/Camera/empty", "DCIM/Screenshots", "trips/2024/deep", "trips/2025", "trips/.hidden"] {
            std::fs::create_dir_all(base.join(d)).unwrap();
        }
        std::fs::write(base.join("trips/2025/notes.txt"), b"mine").unwrap();
        clear_out(&base.join("DCIM"));
        clear_out(&base.join("trips"));
        let there = |d: &str| base.join(d).exists();
        assert!(there("DCIM/Camera") && there("DCIM/Screenshots") && !there("DCIM/Camera/empty"));
        assert!(there("trips/2025/notes.txt") && there("trips/.hidden") && !there("trips/2024"));
        clear_out(&base.join("trips/2025"));
        assert!(there("trips/2025/notes.txt"));
        std::fs::remove_dir_all(base).unwrap();
    }

    /// The PC's side of it, then the phone's, on one PC: the backup is copied and the original vault is gone.
    #[test]
    fn a_backup_opens_on_the_phone() {
        use crate::bring::{bring, here, is_vault, place};
        let s = set("phone");
        on(&s, ONLY);
        encrypt(&s.lib, &QUIET).unwrap();
        let copy = s.base.join("copy");
        back_up(&s.lib, &copy, &QUIET).unwrap();
        remove_originals(&s.lib, 0, true, &QUIET).unwrap();
        std::fs::rename(s.base.join("vault"), s.base.join("vault gone")).unwrap();
        let before = {
            let mut all = vec![];
            everything(&copy, &mut all);
            all.into_iter().map(|p| (std::fs::read(&p).unwrap(), p)).collect::<Vec<_>>()
        };

        let phone = Lib::open(&s.base.join("phone")).unwrap();
        assert!(is_vault(&copy) && !is_vault(&s.base) && !phone.gate_shut());
        assert_eq!(bring(&phone, &copy, "a bad password").unwrap_err(), "That's not it.");
        assert!(bring(&phone, &s.base, "a good password").is_err());
        assert!(!db::is_sealed(&phone.dir) && place(&phone).is_none(), "a wrong password changes nothing");
        bring(&phone, &copy, "a good password").unwrap();
        assert_eq!((n(&phone, "select count(*) from files where missing=0"), n(&phone, "select count(*) from plays"), n(&phone, "select count(*) from auto.words")), (3, 1, 1));
        assert_eq!(place(&phone).unwrap(), copy);
        assert_eq!(here(&phone).unwrap().len(), 3);
        for i in 1..=3 {
            let mut f = open(&phone, i).unwrap();
            let (m, b) = (f.meta.clone(), f.all().unwrap());
            assert_eq!((b.len() as u64, vault::hex(ring::digest::digest(&ring::digest::SHA256, &b).as_ref())), (m.size, m.sha256));
        }
        assert!(phone.picture("cover/2.jpg").is_none());
        *phone.pictures.write().unwrap() = Some(copy.join("library/media"));
        assert_eq!(phone.picture("cover/2.jpg").unwrap(), b"cover 2");
        phone.db().execute("update items set favorite=1 where id=1", []).unwrap();

        // Only some of the files were copied.
        let blob: String = phone.db().query_row("select blob from files where id=2", [], |r| r.get(0)).unwrap();
        let one = blob_path(&phone.db(), &blob).unwrap();
        std::fs::rename(&one, s.base.join("aside")).unwrap();
        assert_eq!(here(&phone).unwrap(), HashSet::from([1, 3]));
        std::fs::rename(s.base.join("aside"), &one).unwrap();

        // Closed and opened again
        let dir = phone.dir.clone();
        drop(phone);
        let phone = Lib::open(&dir).unwrap();
        assert!(phone.waiting() && phone.gate_shut());
        phone.enter(gate::check(&phone, "a good password").unwrap().unwrap(), false).unwrap();
        assert_eq!((n(&phone, "select count(*) from items where favorite"), here(&phone).unwrap().len()), (1, 3));

        // Brought again: the PC's library takes over. One that can't be read changes nothing.
        let (good, at) = (std::fs::read(copy.join("library/library.vdb")).unwrap(), copy.join("library/library.vdb"));
        std::fs::write(&at, vec![7u8; 9000]).unwrap();
        assert!(bring(&phone, &copy, "a good password").is_err());
        assert_eq!(n(&phone, "select count(*) from items where favorite"), 1);
        std::fs::write(&at, good).unwrap();
        bring(&phone, &copy, &REC.to_lowercase()).unwrap();
        assert_eq!((n(&phone, "select count(*) from items where favorite"), n(&phone, "select count(*) from files where missing=0")), (0, 3));

        // Something goes wrong at the very last step: the old one is still there and still open.
        phone.db().execute("update items set favorite=1 where id=2", []).unwrap();
        let blocked = phone.dir.join("backups").join(KEY_FILE);
        std::fs::remove_file(&blocked).unwrap();
        std::fs::create_dir_all(blocked.join("x")).unwrap();
        assert!(bring(&phone, &copy, "a good password").is_err());
        assert_eq!((n(&phone, "select count(*) from items where favorite"), n(&phone, "select count(*) from files where missing=0")), (1, 3));
        std::fs::remove_dir_all(&blocked).unwrap();
        bring(&phone, &copy, "a good password").unwrap();

        // Nothing in the copied folder was touched.
        for (b, p) in before {
            assert!(std::fs::read(&p).unwrap() == b, "{}", p.display());
        }
        let mut all = vec![];
        everything(&phone.dir, &mut all);
        assert!(!db::ordinary(&phone.dir) && !all.iter().any(|p| p.components().any(|c| c.as_os_str() == "arriving" || c.as_os_str() == "before")));

        // Just the files, without a library: each says itself what it is.
        std::fs::rename(copy.join("library"), s.base.join("library gone")).unwrap();
        let bare = Lib::open(&s.base.join("bare")).unwrap();
        bring(&bare, &copy, REC).unwrap();
        assert_eq!((n(&bare, "select count(*) from files where original=0"), here(&bare).unwrap().len()), (3, 3));
        assert_eq!(n(&bare, &format!("select count(*) from folders where root_id<{}", db::PHONE)), 2);
        drop((phone, bare));
        done(s);
    }

    #[test]
    fn there_and_back_again() {
        let s = set("round");
        let keys = on(&s, ONLY);
        assert_eq!(n(&s.lib, "select count(*) from plays"), 1);
        assert_eq!(s.lib.picture("cover/2.jpg").unwrap(), b"cover 2");
        let sum = encrypt(&s.lib, &QUIET).unwrap();
        assert_eq!((sum.done, sum.failed, sum.bytes), (3, 0, 270_009), "{:?}", sum.why);
        assert!(s.pics.join("one.mp4").exists(), "encrypting removes nothing");
        assert_eq!(scan(&s.lib), Default::default());
        // Nothing readable is left in Hizou's folder or the vault.
        s.lib.db().execute_batch("pragma wal_checkpoint(truncate);").unwrap();
        let mut all = vec![];
        everything(&s.lib.dir, &mut all);
        everything(&s.base.join("vault"), &mut all);
        for p in all {
            let b = std::fs::read(&p).unwrap();
            for w in [&b"one.mp4"[..], b"deep", b"SECRETWORD", b"cover 1", b"a picture"] {
                assert!(!has(&b, w), "{} in {}", String::from_utf8_lossy(w), p.display());
            }
        }
        // The originals go, what isn't Hizou's stays.
        let sum = remove_originals(&s.lib, 0, true, &QUIET).unwrap();
        assert_eq!((sum.done, sum.failed, sum.others), (3, 0, 1), "{:?}", sum.why);
        assert!(!s.pics.join("one.mp4").exists() && s.pics.join(r"deep\notes.txt").exists());
        assert_eq!(scan(&s.lib), Default::default());
        assert_eq!(n(&s.lib, "select count(*) from files where missing=0 and original=0"), 3);
        std::fs::remove_dir_all(&s.pics).unwrap();
        assert_eq!(scan(&s.lib), Default::default(), "a folder that's only in the vault isn't missing");
        assert_eq!(check_all(&s.lib, &QUIET).unwrap().done, 3);
        // Closed and opened again
        let dir = s.lib.dir.clone();
        drop(s.lib);
        let lib = Lib::open(&dir).unwrap();
        assert!(lib.waiting() && lib.gate_shut() && n(&lib, "select count(*) from files") == 0);
        assert!(gate::check(&lib, "wrong password").is_err());
        lib.enter(gate::check(&lib, "a good password").unwrap().unwrap(), false).unwrap();
        assert_eq!((n(&lib, "select count(*) from files"), n(&lib, "select count(*) from plays")), (3, 1));
        // And everything back
        let sum = put_back(&lib, 1, &QUIET).unwrap();
        assert_eq!((sum.done, sum.failed), (3, 0), "{:?}", sum.why);
        assert_eq!(std::fs::read(s.pics.join("one.mp4")).unwrap(), vec![1u8; 200_000]);
        assert_eq!(std::fs::read(s.pics.join(r"deep\three.png")).unwrap(), b"a picture");
        assert_eq!(scan(&lib), Default::default());
        decrypt_library(&lib, &|_, _, _| {}).unwrap();
        assert!(!db::is_sealed(&dir) && !s.base.join("vault").exists());
        assert_eq!(lib.picture("cover/2.jpg").unwrap(), b"cover 2");
        assert_eq!(std::fs::read(dir.join("archive/stash x.sqlite")).unwrap(), b"SECRETWORD stash");
        drop(lib);
        let lib = Lib::open(&dir).unwrap();
        assert_eq!((n(&lib, "select count(*) from files where blob is null"), n(&lib, "select count(*) from plays"), n(&lib, "select count(*) from auto.words")), (3, 1, 1));
        assert!(db::newest_backup(&dir, false).is_some());
        drop((lib, keys));
        let _ = std::fs::remove_dir_all(s.base);
    }

    #[test]
    fn an_original_that_differs_is_never_removed() {
        let s = set("differs");
        on(&s, ONLY);
        encrypt(&s.lib, &QUIET).unwrap();
        // Same size and date, other content
        let p = s.pics.join("one.mp4");
        let when = p.metadata().unwrap().modified().unwrap();
        std::fs::write(&p, vec![9u8; 200_000]).unwrap();
        std::fs::OpenOptions::new().write(true).open(&p).unwrap().set_modified(when).unwrap();
        // And an encrypted copy that has gone bad
        let blob: String = s.lib.db().query_row("select blob from files where name='two.mp4'", [], |r| r.get(0)).unwrap();
        let at = blob_path(&s.lib.db(), &blob).unwrap();
        let mut b = std::fs::read(&at).unwrap();
        let last = b.len() - 1;
        b[last] ^= 1;
        std::fs::write(&at, b).unwrap();
        for good in [false, true] {
            let sum = remove_originals(&s.lib, 0, good, &QUIET).unwrap();
            assert_eq!(sum.failed, 2, "{:?}", sum.why);
            assert!(p.exists() && s.pics.join(r"deep\two.mp4").exists());
        }
        assert!(!s.pics.join(r"deep\three.png").exists());
        assert_eq!(check_all(&s.lib, &QUIET).unwrap().failed, 1);
        done(s);
    }

    #[test]
    fn a_backup_repairs_what_is_damaged() {
        let s = set("repair");
        let keys = on(&s, COPY);
        encrypt(&s.lib, &QUIET).unwrap();
        let spare = s.base.join("spare");
        assert!(back_up(&s.lib, &s.base.join(r"vault\inside"), &QUIET).is_err());
        assert_eq!(back_up(&s.lib, &spare, &QUIET).unwrap().done, 3);
        assert_eq!(back_up(&s.lib, &spare, &QUIET).unwrap().done, 0, "only what's new");
        let all = known(&s.lib).unwrap();
        std::fs::write(&all[0].1, b"ruined").unwrap();
        std::fs::remove_file(&all[1].1).unwrap();
        let sum = check_all(&s.lib, &QUIET).unwrap();
        assert_eq!((sum.done, sum.repaired, sum.failed), (1, 2, 0), "{:?}", sum.why);
        assert_eq!(check_all(&s.lib, &QUIET).unwrap().done, 3);
        // The backup by itself is a whole library.
        let lib = Lib::open(&spare.join("library")).unwrap();
        lib.enter(keys, false).unwrap();
        assert_eq!(n(&lib, "select count(*) from files where blob is not null"), 3);
        assert_eq!(lib.picture("cover/1.jpg").unwrap(), b"cover 1");
        drop(lib);
        done(s);
    }

    #[test]
    fn the_vault_can_fill_in_a_lost_library() {
        let s = set("adopt");
        let keys = on(&s, ONLY);
        // A backup from before the files were encrypted
        std::fs::copy(db::newest_backup(&s.lib.dir, true).unwrap(), s.base.join("old.vdb")).unwrap();
        encrypt(&s.lib, &QUIET).unwrap();
        remove_originals(&s.lib, 0, true, &QUIET).unwrap();
        let dir = s.lib.dir.clone();
        drop(s.lib);
        let fresh = |f: &dyn Fn()| {
            for e in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(dir.join(format!("library.vdb{e}")));
            }
            f();
            let lib = Lib::open(&dir).unwrap();
            assert_eq!(lib.enter(keys.clone(), false).is_err(), !dir.join("library.vdb").exists());
            lib.enter(keys.clone(), true).unwrap();
            use_dir(&lib, &s.base.join("vault")).unwrap();
            let sum = scan(&lib);
            assert_eq!(n(&lib, "select count(*) from files where blob is not null and missing=0 and original=0"), 3);
            assert_eq!(n(&lib, "select count(*) from files"), 3);
            assert_eq!(scan(&lib), Default::default());
            assert_eq!(check_all(&lib, &QUIET).unwrap().done, 3);
            (n(&lib, "select count(*) from plays"), sum)
        };
        assert_eq!(fresh(&|| assert!(std::fs::copy(s.base.join("old.vdb"), dir.join("library.vdb")).unwrap() > 0)).0, 1, "the history in it stays");
        assert_eq!(fresh(&|| {}).0, 0, "even with nothing but the vault");
        let _ = std::fs::remove_dir_all(s.base);
    }

    #[test]
    fn it_can_be_cut_off_anywhere() {
        let s = set("cut");
        let (file, keys) = KeyFile::create("a good password", REC).unwrap();
        // While the library is being copied: it's still the ordinary one.
        std::fs::write(s.lib.dir.join("library.vdb.partial"), b"half").unwrap();
        assert!(!db::is_sealed(&s.lib.dir));
        encrypt_library(&s.lib, &file, Arc::new(keys)).unwrap();
        // Before anything was tidied up: the old one is still there, and goes the next time.
        assert!(db::ordinary(&s.lib.dir));
        let dir = s.lib.dir.clone();
        drop(s.lib);
        let lib = Lib::open(&dir).unwrap();
        lib.enter(gate::check(&lib, REC).unwrap().unwrap(), false).unwrap();
        tidy(&lib, &|_, _, _| {}, &|| false).unwrap();
        assert!(!db::ordinary(&dir) && dir.join("library.db").exists());
        assert!(!dir.join("auto.db").exists() && !lib.media("cover/1.jpg").exists());
        // Stopped after every possible step, then on to the end.
        use_dir(&lib, &s.base.join("vault")).unwrap();
        lib.db().execute("update roots set guard=2", []).unwrap();
        for limit in 0..40 {
            let left = std::sync::atomic::AtomicI64::new(limit);
            let stop = || left.fetch_sub(1, Ordering::SeqCst) <= 0;
            let go = Go { say: &|_, _| {}, stop: &stop };
            let _ = encrypt(&lib, &go);
            let left = std::sync::atomic::AtomicI64::new(limit);
            let stop = || left.fetch_sub(1, Ordering::SeqCst) <= 0;
            let _ = remove_originals(&lib, 0, true, &Go { say: &|_, _| {}, stop: &stop });
            // Each file is in at least one place, whole.
            for f in files(&lib, "1", []).unwrap() {
                let sealed = blob_path(&lib.db(), &f.blob).is_some_and(|p| vault::check(&lib.keys().unwrap(), &p, &mut |_| true).is_ok());
                assert!(sealed || f.path.exists(), "{limit}");
            }
        }
        assert_eq!(n(&lib, "select count(*) from files where blob is not null and original=0"), 3);
        drop(lib);
        let _ = std::fs::remove_dir_all(s.base);
    }

    #[test]
    fn turning_it_off_can_be_cut_off_too() {
        let s = set("off");
        let keys = on(&s, COPY);
        encrypt(&s.lib, &QUIET).unwrap();
        assert!(decrypt_library(&s.lib, &|_, _, _| {}).is_err(), "not while files are in it");
        put_back(&s.lib, 1, &QUIET).unwrap();
        let dir = s.lib.dir.clone();
        let there = |f: &str| dir.join(f);
        // What's on the disk right before the encrypted library goes
        let before = s.base.join("before");
        std::fs::create_dir_all(before.join("backups")).unwrap();
        s.lib.db().execute_batch("pragma wal_checkpoint(truncate);").unwrap();
        for f in ["library.vdb", "auto.vdb", "vault.key", "backups/vault.key"] {
            std::fs::copy(there(f), before.join(f)).unwrap();
        }
        decrypt_library(&s.lib, &|_, _, _| {}).unwrap();
        s.lib.db().execute_batch("pragma wal_checkpoint(truncate);").unwrap();
        drop(s.lib);
        // Everything of both kinds is there: it's still the encrypted one, and it opens.
        for f in ["library.vdb", "auto.vdb", "vault.key", "backups/vault.key"] {
            std::fs::copy(before.join(f), there(f)).unwrap();
        }
        assert!(db::is_sealed(&dir));
        // One step on, it's the ordinary one, with the key file still there.
        std::fs::remove_file(there("library.vdb")).unwrap();
        assert!(!db::is_sealed(&dir));
        let lib = Lib::open(&dir).unwrap();
        assert_eq!((n(&lib, "select count(*) from files where blob is null"), n(&lib, "select count(*) from plays")), (3, 1));
        // A new vault doesn't get mixed up with what's left of the old one.
        let (file, new) = KeyFile::create("another password", REC).unwrap();
        encrypt_library(&lib, &file, Arc::new(new)).unwrap();
        drop(lib);
        let lib = Lib::open(&dir).unwrap();
        assert!(gate::check(&lib, "a good password").is_err());
        lib.enter(gate::check(&lib, "another password").unwrap().unwrap(), false).unwrap();
        assert_eq!(n(&lib, "select count(*) from files"), 3);
        drop((lib, keys));
        let _ = std::fs::remove_dir_all(s.base);
    }

    #[test]
    fn originals_can_be_moved_and_brought_back_by_hand() {
        let s = set("hand");
        on(&s, COPY);
        encrypt(&s.lib, &QUIET).unwrap();
        // Moved in Explorer: the same entry, with its encrypted copy.
        std::fs::rename(s.pics.join("one.mp4"), s.pics.join(r"deep\uno.mp4")).unwrap();
        assert_eq!(scan(&s.lib), crate::scan::Summary { moved: 1, ..Default::default() });
        assert_eq!(n(&s.lib, "select count(*) from files where blob is not null and original=1"), 3);
        assert_eq!(scan(&s.lib), Default::default());
        // Deleted in Explorer: it's still in the vault, and can still be read.
        let was = std::fs::read(s.pics.join(r"deep\uno.mp4")).unwrap();
        std::fs::remove_file(s.pics.join(r"deep\uno.mp4")).unwrap();
        assert_eq!(scan(&s.lib), Default::default());
        let id = n(&s.lib, "select id from files where name='uno.mp4' and original=0 and missing=0");
        assert_eq!(open(&s.lib, id).unwrap().all().unwrap(), was);
        assert!(crate::library::on_disk(&s.lib, id).is_err());
        // Out of the Recycle Bin again
        std::fs::write(s.pics.join(r"deep\uno.mp4"), &was).unwrap();
        assert_eq!(scan(&s.lib).changed, 1);
        assert_eq!(n(&s.lib, "select count(*) from files where blob is not null and original=1"), 3);
        assert_eq!(remove_originals(&s.lib, 0, true, &QUIET).unwrap().done, 0, "only in folders that are to be only in the vault");
        done(s);
    }

    fn blobs(lib: &Lib) -> Vec<PathBuf> {
        let mut all: Vec<PathBuf> = files(lib, "f.blob is not null order by f.id", []).unwrap().iter().filter_map(|f| blob_path(&lib.db(), &f.blob)).collect();
        all.sort();
        all
    }

    /// The vault's drive got another letter, and instead of saying where it is now, someone chose it
    /// as a new folder. Nothing may end up in the bin for that.
    #[test]
    fn a_vault_that_moved_can_be_chosen_again() {
        let s = set("again");
        on(&s, ONLY);
        encrypt(&s.lib, &QUIET).unwrap();
        remove_originals(&s.lib, 0, true, &QUIET).unwrap();
        let (old, new) = (s.base.join("vault"), s.base.join("elsewhere"));
        std::fs::rename(&old, &new).unwrap();
        use_dir(&s.lib, &new).unwrap();
        scan(&s.lib);
        assert_eq!((n(&s.lib, "select count(*) from vault_trash"), n(&s.lib, "select count(*) from files"), n(&s.lib, "select count(*) from vaults")), (0, 3, 1));
        assert_eq!(empty_trash(&s.lib, true).unwrap(), 0);
        assert_eq!(check_all(&s.lib, &QUIET).unwrap().done, 3);
        // The same folder under two addresses, with both of them there
        let twice = s.base.join("x").join("..").join("elsewhere");
        std::fs::create_dir_all(s.base.join("x")).unwrap();
        use_dir(&s.lib, &twice).unwrap();
        scan(&s.lib);
        assert_eq!((n(&s.lib, "select count(*) from vault_trash"), n(&s.lib, "select count(*) from files"), n(&s.lib, "select count(*) from vaults")), (0, 3, 2));
        // And one said to be where the other is
        let id = n(&s.lib, "select min(id) from vaults");
        repoint(&s.lib, id, &twice).unwrap();
        assert_eq!(n(&s.lib, "select count(*) from vaults"), 1);
        assert_eq!(check_all(&s.lib, &QUIET).unwrap().done, 3);
        done(s);
    }

    #[test]
    fn the_bin_never_takes_a_file_that_is_in_use() {
        let s = set("bin");
        on(&s, ONLY);
        encrypt(&s.lib, &QUIET).unwrap();
        remove_originals(&s.lib, 0, true, &QUIET).unwrap();
        s.lib.db().execute_batch("insert into vaults(path) values('Z:/not there'); insert into vault_trash select blob,id,1,1 from files; insert into vault_trash select replace(blob,'1/','2/'),id,1,1 from files;").unwrap();
        assert_eq!(empty_trash(&s.lib, true).unwrap(), 0);
        assert_eq!((check_all(&s.lib, &QUIET).unwrap().done, n(&s.lib, "select count(*) from vault_trash")), (3, 0));
        done(s);
    }

    /// Looking through the folders again and again while files are encrypted, removed and put back.
    #[test]
    fn everything_at_once() {
        let s = set("busy");
        for i in 0..47 {
            std::fs::write(s.pics.join(format!("small {i}.png")), format!("picture {i}")).unwrap();
        }
        scan(&s.lib);
        s.lib.db().execute("update items set media=media|?1", [TRIED]).unwrap();
        on(&s, ONLY);
        let over = AtomicBool::new(false);
        struct End<'a>(&'a AtomicBool);
        impl Drop for End<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        std::thread::scope(|t| {
            let _end = End(&over);
            t.spawn(|| {
                while !over.load(Ordering::SeqCst) {
                    scan(&s.lib);
                    std::thread::sleep(Duration::from_millis(5));
                }
            });
            for _ in 0..3 {
                let sum = encrypt(&s.lib, &QUIET).unwrap();
                assert_eq!(sum.failed, 0, "{:?}", sum.why);
                let sum = remove_originals(&s.lib, 0, true, &QUIET).unwrap();
                assert_eq!((sum.done, sum.failed), (50, 0), "{:?}", sum.why);
                assert_eq!((n(&s.lib, "select count(*) from files"), n(&s.lib, "select count(*) from vault_trash")), (50, 0));
                assert_eq!(check_all(&s.lib, &QUIET).unwrap().done, 50);
                let sum = put_back(&s.lib, 1, &QUIET).unwrap();
                assert_eq!((sum.done, sum.failed), (50, 0), "{:?}", sum.why);
                s.lib.db().execute("update roots set guard=2", []).unwrap();
            }
        });
        scan(&s.lib);
        assert_eq!((n(&s.lib, "select count(*) from files where missing=0 and name not like '% (2)%'"), n(&s.lib, "select count(*) from files")), (50, 50));
        assert_eq!(std::fs::read(s.pics.join("small 7.png")).unwrap(), b"picture 7");
        assert!(blobs(&s.lib).is_empty() && n(&s.lib, "select count(*) from vault_trash") == 0);
        done(s);
    }

    #[test]
    fn an_older_library_throws_no_newer_version_away() {
        let s = set("older");
        let keys = on(&s, ONLY);
        encrypt(&s.lib, &QUIET).unwrap();
        s.lib.backup_to(&s.base.join("old.db")).unwrap();
        // Saved again, encrypted again, removed
        let p = s.pics.join(r"deep\three.png");
        std::fs::write(&p, b"a better picture").unwrap();
        scan(&s.lib);
        s.lib.db().execute("update items set media=media|?1", [TRIED]).unwrap();
        encrypt(&s.lib, &QUIET).unwrap();
        remove_originals(&s.lib, 0, true, &QUIET).unwrap();
        let back = |name: &str, purge: bool| {
            if purge {
                assert_eq!(empty_trash(&s.lib, true).unwrap(), 1);
            }
            let dir = s.base.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            for f in [KEY_FILE, "library.db"] {
                std::fs::copy(s.lib.dir.join(f), dir.join(f)).unwrap();
            }
            std::fs::copy(s.base.join("old.vdb"), dir.join("library.vdb")).unwrap();
            let lib = Lib::open(&dir).unwrap();
            lib.enter(keys.clone(), false).unwrap();
            scan(&lib);
            scan(&lib);
            assert_eq!(n(&lib, "select count(*) from vault_trash"), 0);
            let mut all: Vec<Vec<u8>> = files(&lib, "i.kind=1 and f.missing=0", []).unwrap().iter().map(|f| open(&lib, f.id).unwrap().all().unwrap()).collect();
            all.sort();
            all
        };
        assert_eq!(back("both", false), [&b"a better picture"[..], b"a picture"], "both versions are there");
        assert_eq!(back("one", true), [&b"a better picture"[..]], "the older one was thrown away since");
        done(s);
    }

    #[test]
    fn the_longest_names_come_back_out() {
        let s = set("long");
        let name = format!("{}.png", "n".repeat(251));
        std::fs::write(s.pics.join(&name), b"long").unwrap();
        std::fs::write(s.pics.join("one.mp4.partial"), b"somebody else's").unwrap();
        scan(&s.lib);
        s.lib.db().execute("update items set media=media|?1", [TRIED]).unwrap();
        on(&s, ONLY);
        assert_eq!(encrypt(&s.lib, &QUIET).unwrap().done, 4);
        assert_eq!(remove_originals(&s.lib, 0, true, &QUIET).unwrap().done, 4);
        let sum = put_back(&s.lib, 1, &QUIET).unwrap();
        assert_eq!((sum.done, sum.failed), (4, 0), "{:?}", sum.why);
        assert_eq!(std::fs::read(s.pics.join(&name)).unwrap(), b"long");
        assert_eq!(std::fs::read(s.pics.join("one.mp4.partial")).unwrap(), b"somebody else's");
        done(s);
    }

    #[test]
    fn swapped_files_and_bad_backups_are_noticed() {
        let s = set("swap");
        on(&s, COPY);
        encrypt(&s.lib, &QUIET).unwrap();
        let spare = s.base.join("spare");
        back_up(&s.lib, &spare, &QUIET).unwrap();
        let all = blobs(&s.lib);
        // One in another's place, and one in the backup that went bad
        std::fs::copy(&all[0], &all[1]).unwrap();
        let third = vault::place(&spare, &all[2].file_name().unwrap().to_string_lossy());
        let mut b = std::fs::read(&third).unwrap();
        *b.last_mut().unwrap() ^= 1;
        std::fs::write(&third, b).unwrap();
        let sum = check_all(&s.lib, &QUIET).unwrap();
        assert_eq!((sum.done, sum.repaired, sum.renewed, sum.failed), (2, 1, 1, 0), "{:?}", sum.why);
        let sum = check_all(&s.lib, &QUIET).unwrap();
        assert_eq!((sum.done, sum.repaired, sum.renewed, sum.failed), (3, 0, 0, 0), "{:?}", sum.why);
        done(s);
    }

    #[test]
    fn someone_elses_key_file_opens_nothing() {
        let s = set("planted");
        on(&s, COPY);
        s.lib.inside.store(false, Ordering::SeqCst);
        // While Hizou runs, with the gates shut: a key file with a password they know, as new as can be.
        let (mut theirs, _) = KeyFile::create("their password", "AAAA").unwrap();
        let k = theirs.unlock("their password").unwrap().unwrap();
        for _ in 0..5 {
            theirs = theirs.with_password(&k, "their password").unwrap();
        }
        let good = std::fs::read(s.lib.dir.join(KEY_FILE)).unwrap();
        for p in gate::key_files(&s.lib) {
            theirs.write(&p).unwrap();
        }
        assert!(gate::check(&s.lib, "their password").is_err());
        assert!(gate::check(&s.lib, "a good password").is_ok(), "and the real one still works");
        // The same without the one it remembers
        *s.lib.key_file.lock().unwrap() = None;
        assert!(gate::check(&s.lib, "their password").is_err());
        // Hizou starts with one good copy beside a planted one.
        std::fs::write(s.lib.dir.join(KEY_FILE), &good).unwrap();
        let dir = s.lib.dir.clone();
        drop(s.lib);
        let lib = Lib::open(&dir).unwrap();
        lib.enter(gate::check(&lib, "a good password").unwrap().unwrap(), false).unwrap();
        // A recovery part that was tampered with is told apart.
        let text = String::from_utf8(good).unwrap();
        let at = text.rfind("\"sealed\": \"").unwrap() + 12;
        let mut bad = text.clone().into_bytes();
        bad[at] = if bad[at] == b'0' { b'1' } else { b'0' };
        std::fs::write(dir.join("x.key"), bad).unwrap();
        let (f, k) = KeyFile::unlock_any(&[dir.join("x.key")], "a good password").unwrap().unwrap();
        assert!(!f.proven(&k));
        std::fs::write(dir.join("y.key"), text).unwrap();
        let (f, k) = KeyFile::unlock_any(&[dir.join("x.key"), dir.join("y.key")], "a good password").unwrap().unwrap();
        assert!(f.proven(&k), "the good copy is taken");
        // And every place gets the good one again, but never in another vault's place.
        std::fs::remove_file(s.base.join("vault").join(KEY_FILE)).unwrap();
        spread_keys(&lib);
        assert!(KeyFile::read(&s.base.join("vault").join(KEY_FILE)).unwrap().proven(&k));
        drop(lib);
        let _ = std::fs::remove_dir_all(s.base);
    }

    #[test]
    fn a_restored_library_doesnt_empty_the_bin() {
        let s = set("rebin");
        let long_ago = now() - KEPT - 864_000_000;
        let keys = on(&s, ONLY);
        encrypt(&s.lib, &QUIET).unwrap();
        remove_originals(&s.lib, 0, true, &QUIET).unwrap();
        count_run(&s.lib).unwrap();
        // Deleted long ago, backed up, and brought back
        {
            let db = s.lib.db();
            retire(&db, 1, false).unwrap();
            db.execute_batch(&format!("update files set missing=1 where id=1; update vault_trash set at={long_ago};")).unwrap();
        }
        Lib::daily_backup(&s.lib.dir, s.lib.keys()).unwrap();
        s.lib.backup_to(&s.base.join("old.db")).unwrap();
        assert_eq!(undelete(&s.lib, None).unwrap(), 1);
        let (dir, all) = (s.lib.dir.clone(), blobs(&s.lib));
        assert_eq!(all.len(), 3);
        drop(s.lib);
        // The backup comes back, by hand
        for e in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(dir.join(format!("library.vdb{e}")));
        }
        std::fs::copy(s.base.join("old.vdb"), dir.join("library.vdb")).unwrap();
        let lib = Lib::open(&dir).unwrap();
        lib.enter(keys.clone(), false).unwrap();
        count_run(&lib).unwrap();
        assert_eq!(empty_trash(&lib, false).unwrap(), 0);
        assert!(all.iter().all(|p| p.exists()));
        // Or Hizou puts it back
        lib.db().execute("update vault_trash set at=?1", [long_ago]).unwrap();
        std::fs::remove_file(db::newest_backup(&dir, true).unwrap()).unwrap(); // from before
        Lib::daily_backup(&dir, lib.keys()).unwrap();
        drop(lib);
        let lib = Lib::open(&dir).unwrap();
        lib.enter_restored(keys).unwrap();
        assert_eq!(empty_trash(&lib, false).unwrap(), 0);
        assert!(all.iter().all(|p| p.exists()));
        // An ordinary start still empties it.
        count_run(&lib).unwrap();
        lib.db().execute("update vault_trash set at=?1", [long_ago]).unwrap();
        count_run(&lib).unwrap();
        assert_eq!(empty_trash(&lib, false).unwrap(), 0, "not what was in there then");
        lib.set_meta(STAYS, None).unwrap();
        assert_eq!(empty_trash(&lib, false).unwrap(), 1);
        drop(lib);
        let _ = std::fs::remove_dir_all(s.base);
    }

    #[test]
    fn a_changed_key_file_is_mended_or_refused() {
        let s = set("mend");
        on(&s, COPY);
        let (vault, dir) = (s.base.join("vault"), s.lib.dir.clone());
        let old = std::fs::read(vault.join(KEY_FILE)).unwrap();
        gate::set(&s.lib, "a good password", "a newer password").unwrap();
        drop(s.lib);
        let spoil = |p: &Path| {
            let text = std::fs::read_to_string(p).unwrap();
            let at = text.rfind("\"sealed\": \"").unwrap() + 11;
            let mut b = text.into_bytes();
            b[at] = if b[at] == b'0' { b'1' } else { b'0' };
            std::fs::write(p, b).unwrap();
        };
        spoil(&dir.join(KEY_FILE));
        spoil(&dir.join("backups").join(KEY_FILE));
        let away = s.base.join("away");
        std::fs::rename(&vault, &away).unwrap();
        // No good copy to be found: nothing new is built on it.
        let lib = Lib::open(&dir).unwrap();
        lib.enter(gate::check(&lib, "a newer password").unwrap().unwrap(), false).unwrap();
        mend_keys(&lib, "a newer password").unwrap();
        assert!(sure_keys(&lib).is_err() && encrypt(&lib, &QUIET).is_err() && use_dir(&lib, &s.base.join("v2")).is_err());
        assert!(gate::set(&lib, "a newer password", "yet another password").is_err());
        // The vault folder is back, with the key file from before the password changed.
        std::fs::rename(&away, &vault).unwrap();
        std::fs::write(vault.join(KEY_FILE), old).unwrap();
        mend_keys(&lib, "a newer password").unwrap();
        sure_keys(&lib).unwrap();
        encrypt(&lib, &QUIET).unwrap();
        for p in gate::key_files(&lib).into_iter().chain([vault.join(KEY_FILE)]) {
            let f = KeyFile::read(&p).unwrap();
            assert!(f.unlock(REC).unwrap().is_some() && f.unlock("a newer password").unwrap().is_some() && f.unlock("a good password").unwrap().is_none());
        }
        // Files made from now on can be opened with the recovery key alone.
        let k = vault::keys_from_file(&blobs(&lib)[0], REC).unwrap().unwrap();
        assert!(vault::check(&k, &blobs(&lib)[0], &mut |_| true).is_ok());
        drop(lib);
        let _ = std::fs::remove_dir_all(s.base);
    }

    #[test]
    fn one_vault_under_two_addresses_counts_once() {
        let s = set("twice");
        on(&s, ONLY);
        encrypt(&s.lib, &QUIET).unwrap();
        remove_originals(&s.lib, 0, true, &QUIET).unwrap();
        std::fs::create_dir_all(s.base.join("x")).unwrap();
        use_dir(&s.lib, &s.base.join("x").join("..").join("vault")).unwrap();
        s.lib.db().execute_batch("delete from files;").unwrap();
        assert_eq!(adopt(&s.lib).unwrap(), 3);
        assert_eq!(n(&s.lib, "select count(*) from files"), 3);
        // Even if two entries did share one, putting one back leaves the other's alone.
        s.lib.db().execute_batch("insert into files(item_id,folder_id,name,size,mtime,added,blob,original) select item_id,folder_id,'other.mp4',size,mtime,added,'9'||substr(blob,instr(blob,'/')),0 from files where name='one.mp4'; insert or ignore into vaults(id,path) values(9,'Z:/no');").unwrap();
        let f = files(&s.lib, "f.name='one.mp4'", []).unwrap().pop().unwrap();
        let at = blob_path(&s.lib.db(), &f.blob).unwrap();
        assert!(put_back_one(&s.lib, &s.lib.keys().unwrap(), &f, &mut |_| true).unwrap());
        assert!(at.exists() && s.pics.join("one.mp4").exists());
        done(s);
    }

    #[test]
    fn everything_in_the_bin_comes_back() {
        let s = set("allback");
        on(&s, ONLY);
        encrypt(&s.lib, &QUIET).unwrap();
        remove_originals(&s.lib, 0, true, &QUIET).unwrap();
        let id = n(&s.lib, "select id from files where name='one.mp4'");
        {
            let db = s.lib.db();
            retire(&db, id, false).unwrap();
            db.execute("update files set missing=1 where id=?1", [id]).unwrap();
        }
        // Another file takes its name meanwhile.
        std::fs::create_dir_all(&s.pics).unwrap();
        std::fs::write(s.pics.join("one.mp4"), vec![7u8; 200_000]).unwrap();
        scan(&s.lib);
        undelete(&s.lib, None).unwrap();
        assert_eq!(n(&s.lib, "select count(*) from vault_trash"), 0);
        let all: Vec<Vec<u8>> = files(&s.lib, "f.blob is not null", []).unwrap().iter().map(|f| open(&s.lib, f.id).unwrap().all().unwrap()).collect();
        assert!(all.iter().any(|b| b.len() == 200_000 && b[0] == 1), "the deleted one is there again");
        assert_eq!(std::fs::read(s.pics.join("one.mp4")).unwrap()[0], 7, "and the new one wasn't touched");
        done(s);
    }

    #[test]
    fn a_bad_copy_beside_a_good_original() {
        let s = set("badcopy");
        on(&s, COPY);
        encrypt(&s.lib, &QUIET).unwrap();
        let spoil = |name: &str| {
            let f = files(&s.lib, "f.name=?1", [name]).unwrap().pop().unwrap();
            let p = blob_path(&s.lib.db(), &f.blob).unwrap();
            let mut b = std::fs::read(&p).unwrap();
            *b.last_mut().unwrap() ^= 1;
            std::fs::write(&p, b).unwrap();
        };
        // Found by the check: encrypting makes it again.
        spoil("one.mp4");
        assert_eq!(check_all(&s.lib, &QUIET).unwrap().failed, 1);
        assert_eq!(encrypt(&s.lib, &QUIET).unwrap().done, 1);
        assert_eq!(check_all(&s.lib, &QUIET).unwrap().done, 3);
        // Found while putting back: the original is all that's needed.
        spoil("two.mp4");
        let sum = put_back(&s.lib, 1, &QUIET).unwrap();
        assert_eq!((sum.done, sum.failed), (3, 0), "{:?}", sum.why);
        assert_eq!(std::fs::read(s.pics.join(r"deep\two.mp4")).unwrap(), vec![2u8; 70_000]);
        // A vault folder that isn't there isn't built anew from the backup.
        s.lib.db().execute("update roots set guard=1", []).unwrap();
        encrypt(&s.lib, &QUIET).unwrap();
        back_up(&s.lib, &s.base.join("spare"), &QUIET).unwrap();
        std::fs::rename(s.base.join("vault"), s.base.join("away")).unwrap();
        assert_eq!(check_all(&s.lib, &QUIET).unwrap().failed, 3);
        assert!(!s.base.join("vault").exists());
        assert_eq!(n(&s.lib, "select count(*) from files where blob is not null"), 3);
        done(s);
    }

    #[test]
    fn another_picture_never_gets_someones_copy() {
        let s = set("twin");
        on(&s, COPY);
        encrypt(&s.lib, &QUIET).unwrap();
        let (old, new) = (s.pics.join(r"deep\three.png"), s.pics.join("four.png"));
        let when = old.metadata().unwrap().modified().unwrap();
        std::fs::remove_file(&old).unwrap();
        std::fs::write(&new, b"another!!").unwrap();
        std::fs::OpenOptions::new().write(true).open(&new).unwrap().set_modified(when).unwrap();
        scan(&s.lib);
        assert_eq!(n(&s.lib, "select count(*) from files where name='three.png' and blob is not null and original=0"), 1);
        assert_eq!(n(&s.lib, "select count(*) from files where name='four.png' and blob is null"), 1);
        done(s);
    }

    #[test]
    fn nothing_is_ever_overwritten() {
        let s = set("over");
        let (a, b) = (s.base.join("a.txt"), s.base.join(format!("{}.txt", "b".repeat(200))));
        std::fs::write(&a, b"a").unwrap();
        std::fs::write(&b, b"b").unwrap();
        assert!(vault::move_new(&a, &b).is_err());
        assert_eq!((std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap()), (b"a".to_vec(), b"b".to_vec()));
        std::fs::remove_file(&b).unwrap();
        vault::move_new(&a, &b).unwrap();
        assert_eq!(std::fs::read(&b).unwrap(), b"a");
        done(s);
    }

    #[test]
    fn the_wrong_keys_leave_the_library_alone() {
        let s = set("wrongkeys");
        on(&s, COPY);
        encrypt(&s.lib, &QUIET).unwrap();
        let dir = s.lib.dir.clone();
        // As after a crash: the last changes are only in the log.
        s.lib.db().execute_batch("pragma wal_autocheckpoint=0; pragma wal_checkpoint(truncate); insert into plays(item_id,at) values(1,77);").unwrap();
        let after = s.base.join("after");
        std::fs::create_dir_all(after.join("backups")).unwrap();
        for f in ["library.db", "library.vdb", "library.vdb-wal", "auto.vdb", KEY_FILE, "backups/vault.key"] {
            std::fs::copy(dir.join(f), after.join(f)).unwrap();
        }
        assert!(after.join("library.vdb-wal").metadata().unwrap().len() > 0);
        // Another vault's key file in its place, newer, and with the same password
        let (mut theirs, k) = KeyFile::create("a good password", "AAAA").unwrap();
        for _ in 0..3 {
            theirs = theirs.with_password(&k, "a good password").unwrap();
        }
        theirs.write(&after.join(KEY_FILE)).unwrap();
        let lib = Lib::open(&after).unwrap();
        assert!(!lib.opens(&k) && lib.enter(Arc::new(k), false).is_err());
        drop(lib);
        assert!(after.join("library.vdb-wal").metadata().unwrap().len() > 0, "the log is still there");
        // The good copy beside the backups is found.
        let lib = Lib::open(&after).unwrap();
        lib.enter(gate::check(&lib, "a good password").unwrap().unwrap(), false).unwrap();
        assert_eq!(n(&lib, "select count(*) from plays where at=77"), 1);
        spread_keys(&lib);
        assert!(KeyFile::read(&after.join(KEY_FILE)).unwrap().proven(&lib.keys().unwrap()));
        let kept = std::fs::read_dir(&after).unwrap().flatten().find(|e| e.file_name().to_string_lossy().starts_with("vault.key old")).unwrap();
        assert!(KeyFile::read(&kept.path()).unwrap() == theirs, "theirs isn't lost either");
        drop(lib);
        done(s);
    }

    #[test]
    fn another_vault_at_the_same_address_is_left_alone() {
        let s = set("letter");
        on(&s, COPY);
        let (theirs, _) = KeyFile::create("their password", "AAAA").unwrap();
        theirs.write(&s.base.join("vault").join(KEY_FILE)).unwrap();
        assert!(encrypt(&s.lib, &QUIET).is_err());
        gate::set(&s.lib, "a good password", "a newer password").unwrap();
        spread_keys(&s.lib);
        assert!(KeyFile::read(&s.base.join("vault").join(KEY_FILE)).unwrap() == theirs);
        assert!(gate::check(&s.lib, "a newer password").is_ok());
        done(s);
    }

    #[test]
    fn a_removed_folder_comes_back_with_its_files() {
        let s = set("removed");
        on(&s, ONLY);
        encrypt(&s.lib, &QUIET).unwrap();
        remove_originals(&s.lib, 0, true, &QUIET).unwrap();
        {
            let db = s.lib.db();
            for id in 1..=3 {
                retire(&db, id, false).unwrap();
            }
            db.execute_batch("update files set missing=1; update roots set videos=0,images=0,guard=0;").unwrap();
        }
        assert_eq!(undelete(&s.lib, None).unwrap(), 3);
        assert_eq!(n(&s.lib, "select count(*) from roots where videos and images and guard=2"), 1);
        assert_eq!(put_back(&s.lib, 1, &QUIET).unwrap().done, 3);
        done(s);
    }

    #[test]
    fn a_damaged_file_is_called_by_its_name() {
        let s = set("named");
        on(&s, ONLY);
        encrypt(&s.lib, &QUIET).unwrap();
        remove_originals(&s.lib, 0, true, &QUIET).unwrap();
        let f = files(&s.lib, "f.name='one.mp4'", []).unwrap().pop().unwrap();
        std::fs::write(blob_path(&s.lib.db(), &f.blob).unwrap(), b"ruined").unwrap();
        for sum in [check_all(&s.lib, &QUIET).unwrap(), put_back(&s.lib, 1, &QUIET).unwrap()] {
            assert!(sum.failed == 1 && sum.why[0].contains("one.mp4"), "{:?}", sum.why);
        }
        done(s);
    }

    #[test]
    fn turning_it_off_in_vain_leaves_nothing_readable() {
        let s = set("vain");
        on(&s, COPY);
        // Something stands where the ordinary library should go.
        std::fs::create_dir_all(s.lib.dir.join("auto.db").join("x")).unwrap();
        assert!(turn_off(&s.lib, &|_, _, _| {}).is_err());
        assert!(s.lib.keys().is_some() && !s.lib.media("cover/1.jpg").exists());
        assert_eq!(s.lib.picture("cover/1.jpg").unwrap(), b"cover 1");
        assert!(std::fs::read_dir(s.lib.dir.join("backups")).unwrap().flatten().all(|e| e.path().extension().is_none_or(|x| x != "db")));
        done(s);
    }

    #[test]
    fn hidden_folders_are_left_alone() {
        let s = set("hidden");
        on(&s, ONLY);
        s.lib.db().execute("update roots set private=1", []).unwrap();
        s.lib.unlocked.store(false, Ordering::SeqCst);
        assert_eq!(encrypt(&s.lib, &QUIET).unwrap(), Sum::default());
        s.lib.unlocked.store(true, Ordering::SeqCst);
        assert_eq!(encrypt(&s.lib, &QUIET).unwrap().done, 3);
        s.lib.unlocked.store(false, Ordering::SeqCst);
        assert_eq!(remove_originals(&s.lib, 0, true, &QUIET).unwrap(), Sum::default());
        assert_eq!(export(&s.lib, &[1], &s.base, &QUIET).unwrap(), Sum::default());
        assert!(hidden(&s.lib, 1).is_err() && s.pics.join("one.mp4").exists());
        // Locked in the middle of a job: it leaves the rest alone, and says no names.
        s.lib.unlocked.store(true, Ordering::SeqCst);
        let calls = std::sync::atomic::AtomicI64::new(0);
        let lock = |_: &str, _: [u64; 4]| {
            if calls.fetch_add(1, Ordering::SeqCst) == 3 {
                s.lib.unlocked.store(false, Ordering::SeqCst);
            }
        };
        let sum = remove_originals(&s.lib, 0, true, &Go { say: &lock, stop: &|| false }).unwrap();
        assert!(sum.done < 3 && sum.failed == 0, "{sum:?}");
        assert_eq!(quiet(&s.lib, Sum { failed: 1, why: vec![r"C:\secret.png".into()], ..Default::default() }).why.concat().find("secret"), None);
        // Nor is its bin emptied.
        retire(&s.lib.db(), 1, false).unwrap();
        assert_eq!(empty_trash(&s.lib, true).unwrap(), 0);
        s.lib.unlocked.store(true, Ordering::SeqCst);
        assert_eq!(empty_trash(&s.lib, true).unwrap(), 1);
        done(s);
    }

    #[test]
    fn it_stays_on_while_files_are_in_the_vault() {
        let s = set("stays");
        on(&s, ONLY);
        encrypt(&s.lib, &QUIET).unwrap();
        remove_originals(&s.lib, 0, true, &QUIET).unwrap();
        // The library knows nothing of them, as after starting over
        s.lib.db().execute_batch("delete from files;").unwrap();
        assert!(decrypt_library(&s.lib, &|_, _, _| {}).is_err());
        assert_eq!(n(&s.lib, "select count(*) from files"), 3, "and now it does");
        std::fs::rename(s.base.join("vault"), s.base.join("away")).unwrap();
        s.lib.db().execute_batch("delete from files;").unwrap();
        assert!(decrypt_library(&s.lib, &|_, _, _| {}).unwrap_err().contains("reached"));
        done(s);
    }

    #[test]
    fn the_page_only_gets_what_it_may_see() {
        let s = set("page");
        on(&s, ONLY);
        encrypt(&s.lib, &QUIET).unwrap();
        remove_originals(&s.lib, 0, true, &QUIET).unwrap();
        let pic = n(&s.lib, "select id from files where name='three.png'");
        let ask = |path: &str, range: Option<&str>| {
            let mut r = tauri::http::Request::builder().uri(format!("http://vault.localhost{path}"));
            if let Some(x) = range {
                r = r.header("Range", x);
            }
            let a = answer(&s.lib, &r.body(Vec::new()).unwrap());
            (a.status().as_u16(), a.into_body())
        };
        let file = format!("/file/{pic}");
        assert_eq!(ask(&file, None).0, 404, "the gates are shut");
        s.lib.inside.store(true, Ordering::SeqCst);
        assert_eq!(ask(&file, None), (200, b"a picture".to_vec()));
        assert_eq!(ask("/media/cover/2.jpg", None), (200, b"cover 2".to_vec()));
        assert_eq!(ask(&file, Some("bytes=2-4")), (206, b"pic".to_vec()));
        assert_eq!(ask(&file, Some("bytes=2-")), (206, b"picture".to_vec()));
        assert_eq!(ask(&file, Some("bytes=50-")).0, 200);
        for p in ["/media/cover/../../vault.key", "/media/../1", "/media/backups/1.jpg", "/media/cover/%2e%2e", "/file/abc", "/file/1/2", "/", "/file/99"] {
            assert_eq!(ask(p, None).0, 404, "{p}");
        }
        let video = n(&s.lib, "select id from files where name='one.mp4'");
        assert_eq!(ask(&format!("/file/{video}"), None).0, 404, "videos go to the player");
        s.lib.db().execute_batch("update roots set private=1").unwrap();
        s.lib.unlocked.store(false, Ordering::SeqCst);
        assert_eq!((ask(&file, None).0, ask("/media/cover/2.jpg", None).0), (404, 404), "private folders are locked");
        done(s);
    }

    #[test]
    fn deleted_and_replaced_files_wait() {
        let s = set("trash");
        on(&s, ONLY);
        encrypt(&s.lib, &QUIET).unwrap();
        remove_originals(&s.lib, 0, true, &QUIET).unwrap();
        let id = n(&s.lib, "select id from files where name='two.mp4'");
        assert_eq!(crate::files::delete(&s.lib, 0, &[id]).unwrap().done, 1);
        assert_eq!(n(&s.lib, "select missing from files where name='two.mp4'"), 1);
        assert_eq!(scan(&s.lib), Default::default(), "it isn't taken in again");
        assert_eq!(empty_trash(&s.lib, false).unwrap(), 0);
        assert_eq!(undelete(&s.lib, None).unwrap(), 1);
        assert_eq!(n(&s.lib, "select count(*) from files where blob is not null and missing=0"), 3);
        // Another file where one was: both are kept.
        std::fs::create_dir_all(&s.pics).unwrap();
        std::fs::write(s.pics.join("one.mp4"), vec![7u8; 5000]).unwrap();
        scan(&s.lib);
        assert_eq!(n(&s.lib, "select count(*) from files where missing=0"), 4);
        assert_eq!(n(&s.lib, "select count(*) from files where blob is not null and missing=0"), 3);
        assert_eq!(n(&s.lib, "select size from files where name='one.mp4'"), 5000);
        // An original that was edited while both were there: the old one waits.
        done(s);
        let s = set("edited");
        on(&s, COPY);
        encrypt(&s.lib, &QUIET).unwrap();
        std::fs::write(s.pics.join("one.mp4"), vec![7u8; 5000]).unwrap();
        scan(&s.lib);
        assert_eq!((n(&s.lib, "select count(*) from vault_trash where replaced=1"), n(&s.lib, "select count(*) from files where blob is null and size=5000")), (1, 1));
        s.lib.db().execute_batch(&format!("update items set media={TRIED}|1")).unwrap();
        assert_eq!(encrypt(&s.lib, &QUIET).unwrap().done, 1);
        assert_eq!(empty_trash(&s.lib, true).unwrap(), 1);
        assert_eq!(check_all(&s.lib, &QUIET).unwrap().done, 3);
        done(s);
    }
}
