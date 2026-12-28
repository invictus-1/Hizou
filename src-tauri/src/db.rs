//! The library database.
//!
//! An *item* is one video or image together with everything known about it: plays, O-count,
//! resume point, tags, markers. A *file* is a place on disk where that item lives. Keeping the two
//! apart means a file can move, be renamed or be copied without its history going anywhere.
//!
//! Nothing here is ever deleted because a file went away: the file is marked missing.
//!
//! With a vault (secure.rs) the database is encrypted (vfs.rs). Then it can't be opened until the
//! password is given, and an empty one stands in for it: no command gets to it before that.

use crate::vault::{self, Keys};
use crate::vfs;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

pub const VIDEO: i64 = 0;
pub const IMAGE: i64 = 1;

/// Bits of `items.media`: which generated pictures exist in the media folder.
pub const HAS_COVER: i64 = 1;
pub const HAS_PREVIEW: i64 = 2;
pub const HAS_SPRITE: i64 = 4;
/// Making them was tried, so a broken file isn't tried again on every start.
pub const TRIED: i64 = 64;

/// Where a play or O came from.
pub const SRC_HIZOU: i64 = 0;
pub const SRC_STASH: i64 = 1;

pub struct Lib {
    pub dir: PathBuf,
    /// Private folders are left out of everything while this is false.
    pub unlocked: AtomicBool,
    /// There is a PIN. Kept here too, so hiding never waits for the database.
    pub has_pin: AtomicBool,
    /// There's a password on the gates (gate.rs), and it was given since they last shut.
    pub has_gate: AtomicBool,
    pub inside: AtomicBool,
    /// A scan, import or media run is going.
    pub busy: AtomicBool,
    /// Held while folders are looked through, and while files are moved or deleted.
    pub files: Mutex<()>,
    /// A job is moving files into the vault (safe.rs). What's written down as on its way isn't left over then.
    pub moving: AtomicBool,
    /// Wrong passwords in a row, and when the last one was.
    pub wrong: Mutex<(u32, i64)>,
    /// The same for the PIN.
    pub wrong_pin: Mutex<(u32, i64)>,
    /// The library is encrypted, so the password on the gates is the vault's.
    pub sealed: AtomicBool,
    /// What opens the vault, from the moment the password is given until Hizou closes.
    keys: RwLock<Option<Arc<Keys>>>,
    /// The key file as it was when the vault was opened. What's on the disk may be swapped while the
    /// gates are shut.
    pub key_file: Mutex<Option<vault::KeyFile>>,
    db: Mutex<Connection>,
    /// On the phone: where the covers of a vault from the PC are.
    pub pictures: RwLock<Option<PathBuf>>,
}

/// On the phone: the folder copied from the PC has this number among the vault folders. It's only ever
/// read. (The ones Hizou makes are numbered from 1.)
pub const FROM_PC: i64 = 0;
/// On the phone, what it adds itself is numbered from here, so it never gets mixed up with what came
/// from the PC, and keeps its numbers when a newer copy is opened.
pub const PHONE: i64 = 1 << 40;

/// Is the encrypted copy with this address in the folder from the PC?
pub fn from_pc(blob: &str) -> bool {
    blob.split_once('/').is_some_and(|b| b.0.parse() == Ok(FROM_PC))
}

/// For queries: is this library folder one of the PC's, seen from the phone? On the PC none are.
pub fn pc_root(roots: &str) -> String {
    format!("({roots}.id<{PHONE} and exists(select 1 from vaults where id={FROM_PC}))")
}

/// Is this one of the vault's own folders (safe.rs), here or on the PC?
pub fn in_safe(path: &str) -> bool {
    let path = path.strip_prefix('/').unwrap_or(path);
    path.strip_prefix("<Vault>").is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '\\']))
}

/// The same for queries, about a table of folders.
pub fn safe_root(roots: &str) -> String {
    format!("({roots}.path in ('<Vault>','/<Vault>') or substr({roots}.path,1,8)='<Vault>\\' or substr({roots}.path,1,9)='/<Vault>/')")
}

/// Makes everything that's added from now on be numbered from `PHONE`. What holds the place belongs to
/// a folder that isn't shown.
#[cfg(any(mobile, test))]
pub fn number_high(db: &Connection) -> Result<(), String> {
    db.execute_batch(&format!(
        "begin;
         insert or ignore into roots(id,path,videos,images) values({PHONE},'phone:',0,0);
         insert or ignore into folders(id,root_id,path,name) values({PHONE},{PHONE},'phone:','');
         insert or ignore into items(id,kind,added,media) values({PHONE},1,0,{TRIED});
         insert or ignore into files(id,item_id,folder_id,name,size,mtime,added,missing) values({PHONE},{PHONE},{PHONE},'',0,0,0,1);
         commit;"
    ))
    .map_err(err)
}

/// What an ordinary library.db says when the real one is encrypted, so that an older Hizou asks for
/// an update instead of starting over with an empty library.
pub const STUB: i64 = 1000;

const SCHEMA: &str = "
create table meta(key text primary key, value text) without rowid;
create table roots(id integer primary key, path text not null unique collate nocase,
  videos integer not null default 1, images integer not null default 1, private integer not null default 0);
create table folders(id integer primary key, root_id integer not null references roots(id),
  parent_id integer references folders(id), path text not null unique collate nocase, name text not null);
create table items(id integer primary key, kind integer not null, title text, details text, date text, code text,
  director text, added integer not null, favorite integer not null default 0, organized integer not null default 0,
  rating integer, resume real not null default 0, watched real not null default 0, media integer not null default 0,
  stash_id integer, unique(kind, stash_id));
create table files(id integer primary key, item_id integer not null references items(id), main integer not null default 1,
  folder_id integer not null references folders(id), name text not null collate nocase, size integer not null,
  mtime integer not null, btime integer, added integer not null, missing integer not null default 0,
  w integer, h integer, dur real, fps real, bitrate integer, format text, vcodec text, acodec text,
  oshash text, md5 text, phash integer, unique(folder_id, name));
create index files_item on files(item_id);
create index files_oshash on files(oshash);
create index files_size on files(size);
create table plays(id integer primary key, item_id integer not null references items(id), at integer not null, src integer not null default 0);
create index plays_item on plays(item_id);
create table os(id integer primary key, item_id integer not null references items(id), at integer, src integer not null default 0);
create index os_item on os(item_id);
create table tags(id integer primary key, name text not null unique collate nocase, description text, favorite integer not null default 0);
create table tag_parents(parent_id integer not null, child_id integer not null, primary key(parent_id, child_id)) without rowid;
create table item_tags(item_id integer not null, tag_id integer not null, primary key(item_id, tag_id)) without rowid;
create table markers(id integer primary key, item_id integer not null, title text not null, at real not null, until real, tag_id integer, stash_id integer unique);
create table urls(item_id integer not null, pos integer not null, url text not null, primary key(item_id, pos)) without rowid;
create table ext_ids(item_id integer not null, endpoint text not null, ext_id text not null, primary key(item_id, endpoint)) without rowid;
create table collections(id integer primary key, name text not null, details text, stash_id integer unique);
create table collection_items(collection_id integer not null, item_id integer not null, pos integer, primary key(collection_id, item_id)) without rowid;
";

impl Lib {
    pub fn open(dir: &Path) -> Result<Lib, String> {
        // SQLite would make a new one, and nobody would hear that there are backups.
        if !is_sealed(dir) && newest_backup(dir, false).is_some() && empty(&dir.join("library.db")) {
            return Err(LOST.into());
        }
        Lib::start(dir)
    }

    fn start(dir: &Path) -> Result<Lib, String> {
        for d in ["backups", "archive", "media/cover", "media/art", "media/preview", "media/sprite", "media/marker"] {
            std::fs::create_dir_all(dir.join(d)).map_err(|e| format!("Couldn't create {}: {e}", dir.join(d).display()))?;
        }
        let sealed = is_sealed(dir);
        let db = if sealed { blank()? } else { open_db(dir, None)? };
        let lib = Lib {
            dir: dir.to_path_buf(),
            unlocked: AtomicBool::new(false),
            has_pin: AtomicBool::new(true),
            has_gate: AtomicBool::new(true),
            inside: AtomicBool::new(false),
            busy: AtomicBool::new(false),
            files: Mutex::new(()),
            moving: AtomicBool::new(false),
            wrong: Mutex::new(crate::gate::tries(dir)),
            wrong_pin: Mutex::default(),
            key_file: Mutex::default(),
            sealed: AtomicBool::new(sealed),
            keys: RwLock::new(None),
            db: Mutex::new(db),
            pictures: RwLock::new(None),
        };
        if !sealed {
            lib.settle()?;
        }
        Ok(lib)
    }

    /// Reads whether there's a PIN and a password. Not knowing mustn't pass for not having one.
    fn settle(&self) -> Result<(), String> {
        let has = |key: &str| self.db().query_row("select 1 from meta where key=?1", [key], |_| Ok(())).optional().map(|v| v.is_some()).map_err(err);
        let (pin, gate) = (has("pin")?, has("gate")? || self.sealed.load(Ordering::SeqCst));
        self.unlocked.store(!pin, Ordering::SeqCst);
        self.has_pin.store(pin, Ordering::SeqCst);
        self.has_gate.store(gate, Ordering::SeqCst);
        Ok(())
    }

    /// The library is encrypted and nobody has given the password yet.
    pub fn waiting(&self) -> bool {
        self.sealed.load(Ordering::SeqCst) && self.keys().is_none()
    }

    pub fn keys(&self) -> Option<Arc<Keys>> {
        self.keys.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Opens the encrypted library. With `new`, one that isn't there is made, empty.
    pub fn enter(&self, keys: Arc<Keys>, new: bool) -> Result<(), String> {
        if !new && !self.dir.join("library.vdb").is_file() {
            return Err(GONE.into());
        }
        let db = open_db(&self.dir, Some(&vfs::register(&keys)?))?;
        self.put(db, Some(keys))
    }

    /// Goes on with another database, encrypted if there are keys for it.
    fn put(&self, db: Connection, keys: Option<Arc<Keys>>) -> Result<(), String> {
        self.swap(self.db(), db, keys)
    }

    /// `put`, for when the old one has been held since it was copied: nothing written to it in
    /// between can get lost.
    pub fn swap(&self, mut now: MutexGuard<'_, Connection>, db: Connection, keys: Option<Arc<Keys>>) -> Result<(), String> {
        self.sealed.store(keys.is_some(), Ordering::SeqCst);
        if keys.is_none() {
            *self.key_file.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        *self.keys.write().unwrap_or_else(|e| e.into_inner()) = keys;
        *now = db;
        drop(now);
        self.settle()
    }

    /// `enter`, after putting back the newest backup. The damaged library is kept beside it.
    pub fn enter_restored(&self, keys: Arc<Keys>) -> Result<(), String> {
        let newest = newest_backup(&self.dir, true).ok_or("There is no backup.")?;
        let (file, new) = (self.dir.join("library.vdb"), self.dir.join("library-back.vdb"));
        for end in ["-wal", "-shm", ""] {
            let _ = std::fs::remove_file(format!("{}{end}", new.display()));
        }
        std::fs::copy(newest, &new).map_err(|e| e.to_string())?;
        // It's all written into it before it's the library, so that being cut off changes nothing about it.
        {
            let db = connect(&new, Some(&vfs::register(&keys)?))?;
            db.execute_batch("pragma journal_mode=delete; pragma synchronous=full;").map_err(err)?;
            // What it says was deleted may have been brought back since then.
            crate::secure::begin_anew(&db)?;
            // Folders in the vault that were hidden since then mustn't show.
            crate::safe::behind(&db)?;
        }
        set_aside(&file)?;
        std::fs::rename(&new, &file).map_err(|e| e.to_string())?;
        self.enter(keys, false)?;
        // (What can't be read yet stays hidden, and is read later.)
        let _ = crate::safe::restored(self);
        Ok(())
    }

    /// Do these keys open the encrypted library that's here?
    pub fn opens(&self, keys: &Keys) -> bool {
        let at = self.dir.join("library.vdb");
        let open = || -> Result<i64, String> { connect(&at, Some(&vfs::register(keys)?))?.query_row("select count(*) from sqlite_master", [], |r| r.get(0)).map_err(err) };
        at.is_file() && open().is_ok()
    }

    /// Do these keys open the newest backup of the encrypted library? None if there isn't one.
    pub fn opens_backup(&self, keys: &Keys) -> Option<bool> {
        let p = newest_backup(&self.dir, true)?;
        let open = || -> Result<i64, String> { connect(&p, Some(&vfs::register(keys)?))?.query_row("select count(*) from meta", [], |r| r.get(0)).map_err(err) };
        Some(open().is_ok())
    }

    /// The same keys, with the recovery part put right (secure.rs, mend_keys).
    pub fn new_keys(&self, keys: Keys) {
        *self.keys.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(keys));
    }

    /// Nothing goes to the page now but the gate itself.
    pub fn gate_shut(&self) -> bool {
        self.has_gate.load(Ordering::SeqCst) && !self.inside.load(Ordering::SeqCst)
    }

    /// `open`, after putting back the newest backup. The damaged library is kept beside it.
    pub fn restore(dir: &Path) -> Result<Lib, String> {
        Lib::put_back(dir, &newest_backup(dir, false).ok_or("There is no backup.")?)
    }

    /// The backup is whole and on the disk before it's the library. Cut off anywhere, the next start finds
    /// the library as it was, or none and its backups.
    fn put_back(dir: &Path, backup: &Path) -> Result<Lib, String> {
        let (file, new) = (dir.join("library.db"), dir.join("library-back.db"));
        for end in ["-wal", "-shm", ""] {
            let _ = std::fs::remove_file(format!("{}{end}", new.display()));
        }
        let made = || {
            std::fs::copy(backup, &new).map_err(|e| e.to_string())?;
            {
                let db = connect(&new, None)?;
                db.execute_batch("pragma journal_mode=delete; pragma synchronous=full;").map_err(err)?;
                let ok: String = db.query_row("pragma quick_check(1)", [], |r| r.get(0)).map_err(err)?;
                if ok != "ok" || empty(&new) {
                    return Err("The backup is malformed.".to_string());
                }
            }
            std::fs::OpenOptions::new().write(true).open(&new).and_then(|f| f.sync_all()).map_err(|e| e.to_string())
        };
        made().inspect_err(|_| drop(std::fs::remove_file(&new)))?;
        set_aside(&file)?;
        vault::rename_flushed(&new, &file).map_err(|e| e.to_string())?;
        Lib::open(dir)
    }

    /// `open` on the phone, where nobody can get at this folder to put anything right. A damaged library is
    /// put back from its newest backup that's whole, and without one Hizou begins with an empty library. The
    /// damaged one is kept either way. Also says what happened, for whoever opens Hizou.
    #[cfg(any(mobile, test))]
    pub fn begin(dir: &Path) -> Result<(Lib, Option<String>), String> {
        match Lib::open(dir) {
            Err(e) if damaged(&e) => {}
            lib => return lib.map(|l| (l, None)),
        }
        for b in backups(dir, false).iter().rev() {
            match Lib::put_back(dir, b) {
                Err(e) if damaged(&e) => {}
                lib => {
                    let day = b.file_stem().unwrap_or_default().to_string_lossy().replace("library-", "");
                    return lib.map(|l| (l, Some(restored(&day))));
                }
            }
        }
        set_aside(&dir.join("library.db"))?;
        Lib::start(dir).map(|l| (l, Some("Hizou's library was damaged and there was no good backup of it, so Hizou starts with an empty one. Add your folders again. Your pictures and videos weren't touched.".into())))
    }

    /// A poisoned lock only means another thread panicked; SQLite itself rolled back.
    pub fn db(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn media(&self, rel: &str) -> PathBuf {
        self.dir.join("media").join(rel)
    }

    /// A cover, preview or sprite, whether it's encrypted or not.
    pub fn picture(&self, rel: &str) -> Option<Vec<u8>> {
        if let Some(k) = self.keys() {
            let name = format!("{rel}.{PICTURE}");
            let elsewhere = || self.pictures.read().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|p| std::fs::read(p.join(&name)).ok());
            if let Some(b) = std::fs::read(self.media(&name)).ok().or_else(elsewhere) {
                return vault::open_picture(&k, rel, &b);
            }
        }
        std::fs::read(self.media(rel)).ok()
    }

    /// With a vault: encrypts one that was just made, and takes away the ordinary one.
    pub fn seal_picture(&self, rel: &str) -> Result<(), String> {
        let (Some(k), from) = (self.keys(), self.media(rel)) else { return Ok(()) };
        let Ok(plain) = std::fs::read(&from) else { return Ok(()) };
        let to = self.media(&format!("{rel}.{PICTURE}"));
        vault::write_whole(&to, &vault::seal_picture(&k, rel, &plain)?)?;
        if std::fs::read(&to).ok().and_then(|b| vault::open_picture(&k, rel, &b)).as_deref() != Some(&plain[..]) {
            return Err(format!("{} wasn't saved properly.", to.display()));
        }
        // An older version says when its picture was changed (edit.rs).
        if let (true, Ok(m)) = (rel.starts_with(crate::edit::OLDER), from.metadata()) {
            crate::edit::Dates::of(&m).give_to(&to);
        }
        match std::fs::remove_file(&from) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Couldn't delete {}: {e}", from.display())),
            _ => Ok(()),
        }
    }

    /// What was deleted before this has waited its 30 days. None if nothing may go for its age right now:
    /// the clock can't be right, or it jumped. Then everything waits another 30 days from here, because
    /// nobody can say which of the dates are true. More than 35 days since the last time also counts as a
    /// jump: an empty battery or a clock set ahead looks just the same. Whatever
    /// deletes or replaces something asks too, so that a jump around that moment is noticed. (Never call it
    /// while holding `db()`.)
    pub fn expires_before(&self) -> Option<i64> {
        const KEPT: i64 = 30 * DAY;
        let now = now();
        if now < SANE || self.waiting() {
            return None;
        }
        let get = |k: &str| self.meta(k).and_then(|v| v.parse::<i64>().ok());
        let set = |k: &str, v: i64| self.set_meta(k, Some(&v.to_string())).ok();
        let (seen, high) = (get("clock"), get("clock_high"));
        let back = seen.filter(|s| now < s - DAY);
        // Back where it was before it went back: what was deleted in between has a date that's too early.
        let again = back.is_none() && high.is_some_and(|h| now >= h - DAY);
        if back.is_some() || again || seen.is_some_and(|s| now > s + 35 * DAY) {
            set("clock_reset", now)?;
            match back {
                Some(s) => set("clock_high", s.max(high.unwrap_or(0)))?,
                None if again => self.set_meta("clock_high", None).ok()?,
                None => {}
            }
        }
        if seen != Some(now) {
            set("clock", now)?;
        }
        get("clock_reset").is_none_or(|r| r < now - KEPT).then_some(now - KEPT)
    }

    pub fn meta(&self, key: &str) -> Option<String> {
        self.db().query_row("select value from meta where key=?1", [key], |r| r.get(0)).ok()
    }

    /// Writes something small that may be lost if the power goes in the next moment, but never damages anything: it
    /// doesn't wait until the drive has it, which can take seconds on a busy one.
    pub fn lightly(&self, sql: &str, what: impl rusqlite::Params) -> Result<(), String> {
        let db = self.db();
        db.execute_batch("pragma main.synchronous=normal").map_err(err)?;
        let done = db.execute(sql, what);
        db.execute_batch("pragma main.synchronous=full").map_err(err)?;
        done.map(|_| ()).map_err(err)
    }

    pub fn set_meta(&self, key: &str, value: Option<&str>) -> Result<(), String> {
        let db = self.db();
        match value {
            Some(v) => db.execute("insert or replace into meta values(?1,?2)", params![key, v]),
            None => db.execute("delete from meta where key=?1", [key]),
        }
        .map(|_| ())
        .map_err(err)
    }

    /// Keeps one backup a day: the newest fourteen, and the last one of each month for a year. Has its
    /// own connection, so nothing waits for it.
    pub fn daily_backup(dir: &Path, keys: Option<Arc<Keys>>) -> Result<(), String> {
        let vfs = keys.map(|k| vfs::register(&k)).transpose()?;
        let ext = ext(vfs.is_some());
        let to = dir.join("backups").join(format!("library-{}.{ext}", chrono::Local::now().format("%Y-%m-%d")));
        if to.exists() {
            return Ok(());
        }
        let db = connect(&dir.join(format!("library.{ext}")), vfs.as_deref())?;
        db.execute_batch("pragma busy_timeout=5000;").map_err(err)?;
        copy_db(&db, &to)?;
        for p in surplus(&backups(dir, vfs.is_some())) {
            let _ = std::fs::remove_file(p);
        }
        Ok(())
    }

    /// Written under a temporary name first, so a half-finished copy is never taken for a backup.
    pub fn backup_to(&self, to: &Path) -> Result<(), String> {
        let to = if self.sealed.load(Ordering::SeqCst) { to.with_extension("vdb") } else { to.to_path_buf() };
        copy_db(&self.db(), &to)
    }
}

/// How an encrypted picture's name goes on.
pub const PICTURE: &str = "hzp";
/// The folders of `media`: covers and the like, and older versions of edited pictures (edit.rs).
pub const MEDIA: [&str; 6] = ["cover", "art", "preview", "sprite", "marker", "older"];
pub const GONE: &str = "The encrypted library is missing.";
/// Counts as damaged.
const LOST: &str = "The library is missing, but there are backups of it.";

/// Not there, or nothing in it.
fn empty(file: &Path) -> bool {
    file.metadata().map_or_else(|e| e.kind() == std::io::ErrorKind::NotFound, |m| m.len() == 0)
}

pub fn ext(sealed: bool) -> &'static str {
    if sealed { "vdb" } else { "db" }
}

/// Is there an ordinary library in this folder, and not just the note for older versions?
pub fn ordinary(dir: &Path) -> bool {
    let at = dir.join("library.db");
    let version = || open_readonly(&at).and_then(|d| d.query_row("pragma user_version", [], |r| r.get::<_, i64>(0)).map_err(err));
    // One that can't be read is a damaged one.
    at.exists() && version().map_or(true, |v| v != STUB && v != 0)
}

/// Is the library in this folder encrypted? While it's being turned into one or back, both kinds are
/// there: then the encrypted one counts if it has everything it needs.
pub fn is_sealed(dir: &Path) -> bool {
    let key = dir.join(vault::KEY_FILE).exists() || dir.join("backups").join(vault::KEY_FILE).exists();
    let library = dir.join("library.vdb").exists();
    if ordinary(dir) { key && library } else { key || library }
}

pub fn connect(file: &Path, vfs: Option<&str>) -> Result<Connection, String> {
    match vfs {
        Some(v) => vfs::connect(file, v),
        None => Connection::open(file),
    }
    .map_err(err)
}

/// Stands in for an encrypted library that isn't open yet.
pub fn blank() -> Result<Connection, String> {
    let db = Connection::open_in_memory().map_err(err)?;
    upgrade(&db, None)?;
    attach_auto(&db, ":memory:")?;
    Ok(db)
}

/// The library and what can be made again beside it, brought up to date.
pub fn open_db(dir: &Path, vfs: Option<&str>) -> Result<Connection, String> {
    let ext = ext(vfs.is_some());
    let db = connect(&dir.join(format!("library.{ext}")), vfs)?;
    db.execute_batch("pragma journal_mode=wal; pragma synchronous=full; pragma foreign_keys=on; pragma busy_timeout=5000;").map_err(err)?;
    upgrade(&db, Some((&dir.join("backups"), ext)))?;
    let auto = dir.join(format!("auto.{ext}"));
    if let Err(e) = attach_auto(&db, &auto.to_string_lossy()) {
        if !damaged(&e) {
            return Err(e);
        }
        // It can all be made again, so a damaged one only costs time.
        let _ = db.execute("detach auto", []);
        set_aside(&auto)?;
        attach_auto(&db, &auto.to_string_lossy())?;
    }
    Ok(db)
}

/// Brings an older library up to date, after keeping a copy of it as it was.
fn upgrade(db: &Connection, backups: Option<(&Path, &str)>) -> Result<(), String> {
        let keep = |v: i64| backups.map_or(Ok(()), |(dir, ext)| copy_db(db, &dir.join(format!("before-version-{v}.{ext}"))));
        let version: i64 = db.query_row("pragma user_version", [], |r| r.get(0)).map_err(err)?;
        match version {
            0 => db.execute_batch(&format!("begin; {SCHEMA} pragma user_version=1; commit;")).map_err(err)?,
            1..=7 => {}
            STUB => return Err("This library is encrypted, and its key file is missing (vault.key).".into()),
            v => return Err(format!("This library was made by a newer Hizou (version {v}). Update Hizou to open it.")),
        }
        // Version 2: tags know where they came from.
        if version == 1 {
            keep(2)?;
        }
        if version < 2 {
            db.execute_batch(
                "begin;
                 alter table tags add column kind integer not null default 0;
                 alter table tags add column blocked integer not null default 0;
                 alter table tags add column alias_of integer;
                 alter table item_tags add column src integer not null default 1;
                 create index item_tags_tag on item_tags(tag_id);
                 pragma user_version=2; commit;",
            )
            .map_err(err)?;
        }
        // Version 3: tags taken off single items stay off when they're tagged again.
        if version == 2 {
            keep(3)?;
        }
        if version < 3 {
            db.execute_batch("begin; create table not_tags(item_id integer not null, tag_id integer not null, primary key(item_id, tag_id)) without rowid; pragma user_version=3; commit;").map_err(err)?;
        }
        // Version 4: saved searches, and what you said isn't a duplicate.
        if version == 3 {
            keep(4)?;
        }
        if version < 4 {
            db.execute_batch(
                "begin;
                 create table smart(id integer primary key, name text not null, rule text not null, private integer not null default 0);
                 create table not_same(a integer not null, b integer not null, primary key(a, b)) without rowid;
                 pragma user_version=4; commit;",
            )
            .map_err(err)?;
        }
        // Version 5: encrypted files (secure.rs). `guard`: 0 nothing, 1 encrypted copies beside the
        // originals, 2 only encrypted. `blob` is the vault folder's id and the encrypted file's name.
        if version == 4 {
            keep(5)?;
        }
        if version < 5 {
            db.execute_batch(
                "begin;
                 create table vaults(id integer primary key, path text not null unique collate nocase);
                 create table vault_trash(blob text primary key, file_id integer not null, at integer not null, replaced integer not null default 0) without rowid;
                 alter table roots add column guard integer not null default 0;
                 alter table files add column blob text;
                 alter table files add column original integer not null default 1;
                 create index files_blob on files(blob) where blob is not null;
                 pragma user_version=5; commit;",
            )
            .map_err(err)?;
        }
        // Version 6: the vault's own folders (safe.rs). `came`: where a file in them was before. `moving`: what
        // is on its way in right now. An older Hizou would take those folders for ones on a disk.
        if version == 5 {
            keep(6)?;
        }
        if version < 6 {
            db.execute_batch(
                "begin;
                 create table came(file_id integer primary key, dir text not null);
                 create table moving(blob text primary key, file_id integer not null, folder_id integer not null, name text not null, path text not null,
                   size integer not null, mtime integer not null, made integer not null) without rowid;
                 pragma user_version=6; commit;",
            )
            .map_err(err)?;
        }
        // Version 7: how the original was when it went in. The bin doesn't show those, also if what's in the vault
        // was changed since.
        if version < 7 {
            db.execute_batch("begin; alter table came add column size integer; alter table came add column mtime integer; pragma user_version=7; commit;").map_err(err)?;
        }
        Ok(())
}

/// What the tagger found (tags.rs) and what looks alike (dupes.rs).
fn attach_auto(db: &Connection, file: &str) -> Result<(), String> {
    db.execute("attach ?1 as auto", [file]).map_err(err)?;
    db.execute_batch(
        "pragma auto.journal_mode=wal; pragma auto.synchronous=normal;
         create table if not exists auto.words(id integer primary key, name text not null unique collate nocase, kind integer not null);
         create table if not exists auto.found(item_id integer primary key, real integer, tags blob not null);
         create table if not exists auto.redo(item_id integer primary key);
         create table if not exists auto.prints(item_id integer primary key, stamp integer not null, print blob not null);
         create table if not exists auto.alike(a integer not null, b integer not null, near integer not null, primary key(a, b)) without rowid;",
    )
    .map_err(err)?;
    // After going back to an older library.db, new items get numbers that were used before.
    for t in ["found", "redo", "prints"] {
        db.execute(&format!("delete from auto.{t} where item_id>(select coalesce(max(id),0) from items)"), []).map_err(err)?;
    }
    Ok(())
}

fn surplus(all: &[PathBuf]) -> Vec<&PathBuf> {
    let month = |p: &PathBuf| p.file_name().unwrap_or_default().to_string_lossy().chars().take("library-2026-12".len()).collect::<String>();
    let mut months: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for (n, p) in all.iter().rev().enumerate() {
        let last = months.last() != Some(&month(p));
        if last {
            months.push(month(p));
        }
        if n >= 14 && !(last && months.len() <= 13) {
            out.push(p);
        }
    }
    out
}

/// What the phone says after that.
#[cfg(any(mobile, test))]
pub fn restored(day: &str) -> String {
    format!("Hizou's library was damaged, so the backup from {day} was put back. Plays, tags and other changes since then are missing. Your pictures and videos weren't touched.")
}

pub fn damaged(e: &str) -> bool {
    e.contains("malformed") || e.contains("not a database") || e == LOST
}

pub fn newest_backup(dir: &Path, sealed: bool) -> Option<PathBuf> {
    backups(dir, sealed).pop()
}

/// The daily ones, oldest first.
fn backups(dir: &Path, sealed: bool) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(dir.join("backups"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("library-")) && p.extension().is_some_and(|x| x == ext(sealed)))
        .collect();
    all.sort();
    all
}

/// Renames a database and its helper files out of the way, never over one that was put there before.
fn set_aside(file: &Path) -> Result<(), String> {
    let stamp = chrono::Local::now().format("%Y-%m-%d %H%M%S");
    let ends = ["-wal", "-shm", ""];
    let to = |n: u32, end: &str| PathBuf::from(format!("{} damaged {stamp}{}{end}", file.display(), if n == 1 { String::new() } else { format!(" ({n})") }));
    let n = (1..100).find(|n| ends.iter().all(|end| !to(*n, end).exists())).unwrap_or(100);
    for end in ends {
        let from = PathBuf::from(format!("{}{end}", file.display()));
        if from.exists() {
            std::fs::rename(&from, to(n, end)).map_err(|e| format!("Couldn't move {}: {e}", from.display()))?;
        }
    }
    Ok(())
}

/// A compact, consistent copy of a database, even while something else is writing to it.
pub fn copy_db(db: &Connection, to: &Path) -> Result<(), String> {
    // library-2026-01-31.vdb.partial: the end says whether it's an encrypted one (secure.rs, tidy).
    let tmp = to.with_file_name(format!("{}.partial", to.file_name().unwrap_or_default().to_string_lossy()));
    let _ = std::fs::remove_file(&tmp);
    db.execute("vacuum into ?1", [tmp.to_string_lossy()]).map_err(err)?;
    vault::rename_flushed(&tmp, to).map_err(|e| e.to_string())
}

/// Opens someone else's database without leaving anything behind. SQLite normally puts helper
/// files next to a database even to read it; when the other app isn't using it (no -wal file),
/// opening it as immutable avoids that.
pub fn open_readonly(path: &Path) -> Result<Connection, String> {
    let idle = !PathBuf::from(format!("{}-wal", path.display())).metadata().is_ok_and(|m| m.len() > 0);
    let mut uri = String::from("file:/");
    if path.to_string_lossy().starts_with(r"\\") {
        uri.push('/'); // a network path has two more of its own
    }
    for b in path.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/").bytes() {
        if b.is_ascii_alphanumeric() || b"/:-_.~".contains(&b) {
            uri.push(b as char);
        } else {
            uri += &format!("%{b:02X}");
        }
    }
    uri += if idle { "?immutable=1" } else { "?mode=ro" };
    let c = Connection::open_with_flags(uri, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(err)?;
    c.execute_batch("pragma busy_timeout=5000;").map_err(err)?;
    Ok(c)
}

pub fn err(e: rusqlite::Error) -> String {
    format!("Library database: {e}")
}

/// The first of January 2026. No Hizou that keeps deleted files is older, so a clock that says less is
/// wrong, and so is a date from before it. Nothing is deleted for its age by one of those.
pub const SANE: i64 = 1_767_225_600_000;
pub const DAY: i64 = 24 * 3600 * 1000;

pub fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// The folder row for `path`, creating it and the folders between it and its root.
pub fn ensure_folder(db: &Connection, root_id: i64, root: &str, path: &str) -> rusqlite::Result<i64> {
    if let Ok(id) = db.query_row("select id from folders where path=?1", [path], |r| r.get(0)) {
        return Ok(id);
    }
    let parts = halves(path);
    let parent = match &parts {
        Some((up, _)) if path.len() > root.len() => Some(ensure_folder(db, root_id, root, up)?),
        _ => None,
    };
    let name = parts.map(|p| p.1).filter(|n| !n.is_empty()).unwrap_or_else(|| path.to_string());
    db.execute("insert into folders(root_id,parent_id,path,name) values(?1,?2,?3,?4)", params![root_id, parent, path, name])?;
    Ok(db.last_insert_rowid())
}

/// The folder something is in, and its name there.
pub fn halves(path: &str) -> Option<(String, String)> {
    if cfg!(windows) {
        let p = Path::new(path);
        return Some((p.parent()?.to_string_lossy().into_owned(), p.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned())));
    }
    split(path)
}

/// `halves` on the phone, where a library from the PC still has Windows' paths in it.
fn split(path: &str) -> Option<(String, String)> {
    let sep = separator(path);
    let at = path.trim_end_matches(sep).rfind(sep)?;
    // "C:\" and "/" keep theirs.
    let top = at == 0 || (at == 2 && path.as_bytes()[1] == b':');
    Some((path[..at + usize::from(top)].into(), path[at + 1..].trim_end_matches(sep).into()))
}

pub fn separator(path: &str) -> char {
    if path.starts_with('/') { '/' } else { '\\' }
}

/// A file's whole path, written the way its folder is: Windows' or the phone's.
pub fn join(dir: &str, name: &str) -> String {
    let sep = separator(dir);
    format!("{}{sep}{name}", dir.trim_end_matches(sep))
}

/// The same in a query, with `folders d` and `files f`.
pub const WHOLE: &str = "d.path||case when d.path like '/%' then '/' else '\\' end||f.name";

/// Is `path` the folder `root` or inside it? Case doesn't matter, as on Windows.
pub fn within(path: &str, root: &str) -> bool {
    let sep = separator(root);
    let (p, r) = (path.to_lowercase(), root.trim_end_matches(sep).to_lowercase());
    p == r || p.strip_prefix(&r).is_some_and(|rest| rest.starts_with(sep))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reading_another_database_leaves_nothing_behind() {
        let dir = std::env::temp_dir().join(format!("hizou ro #é {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("x.sqlite");
        Connection::open(&file).unwrap().execute_batch("pragma journal_mode=wal; create table t(a); insert into t values(7);").unwrap();
        let n: i64 = open_readonly(&file).unwrap().query_row("select a from t", [], |r| r.get(0)).unwrap();
        assert_eq!((n, std::fs::read_dir(&dir).unwrap().count()), (7, 1));
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn a_damaged_library_comes_back_from_its_backup() {
        let dir = std::env::temp_dir().join(format!("hizou-restore-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let lib = Lib::open(&dir).unwrap();
        lib.set_meta("mine", Some("yes")).unwrap();
        Lib::daily_backup(&dir, None).unwrap();
        drop(lib);
        for f in ["library.db", "auto.db"] {
            std::fs::write(dir.join(f), vec![7u8; 9000]).unwrap();
        }
        assert!(Lib::open(&dir).is_err_and(|e| damaged(&e)));
        let lib = Lib::restore(&dir).unwrap();
        assert_eq!(lib.meta("mine").as_deref(), Some("yes"));
        drop(lib);
        let _ = std::fs::remove_dir_all(dir);
    }
    /// The library as it was when it was damaged, kept beside the new one.
    fn aside(dir: &Path) -> Vec<Vec<u8>> {
        let all = std::fs::read_dir(dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("library.db damaged"));
        all.map(|e| std::fs::read(e.path()).unwrap()).collect()
    }
    #[test]
    fn a_library_that_is_gone_is_not_a_new_one() {
        let dir = std::env::temp_dir().join(format!("hizou-lost-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let lib = Lib::open(&dir).unwrap();
        lib.set_meta("mine", Some("yes")).unwrap();
        Lib::daily_backup(&dir, None).unwrap();
        drop(lib);
        // Cut off while the backup was being put back: moved away, or a file without anything in it.
        for left in [None, Some("")] {
            std::fs::remove_file(dir.join("library.db")).unwrap();
            if let Some(b) = left {
                std::fs::write(dir.join("library.db"), b).unwrap();
            }
            assert!(Lib::open(&dir).is_err_and(|e| damaged(&e)));
            let lib = Lib::restore(&dir).unwrap();
            assert_eq!(lib.meta("mine").as_deref(), Some("yes"));
        }
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn a_backup_only_takes_over_when_it_is_whole() {
        let dir = std::env::temp_dir().join(format!("hizou-whole-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        drop(Lib::open(&dir).unwrap());
        let mine = vec![7u8; 9000];
        std::fs::write(dir.join("library.db"), &mine).unwrap();
        let backup = dir.join("backups").join("library-2026-12-01.db");
        for bad in [vec![8u8; 9000], vec![]] {
            std::fs::write(&backup, bad).unwrap();
            assert!(Lib::restore(&dir).is_err_and(|e| damaged(&e)));
            assert_eq!((std::fs::read(dir.join("library.db")).unwrap(), aside(&dir).len()), (mine.clone(), 0), "nothing was moved");
            assert!(!dir.join("library-back.db").exists());
        }
        // Twice in the same second: the first one isn't replaced by the second.
        for n in 1..=3u8 {
            std::fs::write(dir.join("library.db"), [n; 10]).unwrap();
            set_aside(&dir.join("library.db")).unwrap();
        }
        let mut all = aside(&dir);
        all.sort();
        assert_eq!(all, [[1u8; 10], [2; 10], [3; 10]]);
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn the_phone_always_starts() {
        let dir = std::env::temp_dir().join(format!("hizou-begin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (lib, said) = Lib::begin(&dir).unwrap();
        assert!(said.is_none());
        lib.set_meta("mine", Some("yes")).unwrap();
        drop(lib);
        // Without a backup: an empty one, and the damaged one is still there.
        let good = std::fs::read(dir.join("library.db")).unwrap();
        std::fs::write(dir.join("library.db"), vec![7u8; 9000]).unwrap();
        let (lib, said) = Lib::begin(&dir).unwrap();
        assert!(said.is_some_and(|s| s.contains("empty")) && lib.meta("mine").is_none());
        assert_eq!(aside(&dir), [vec![7u8; 9000]]);
        drop(lib);
        assert!(Lib::begin(&dir).unwrap().1.is_none(), "it's only said once");
        // The newest backup is damaged too, the one before isn't.
        std::fs::write(dir.join("backups").join("library-2026-12-01.db"), good).unwrap();
        std::fs::write(dir.join("backups").join("library-2026-12-02.db"), vec![9u8; 9000]).unwrap();
        std::fs::write(dir.join("library.db"), vec![6u8; 9000]).unwrap();
        let (lib, said) = Lib::begin(&dir).unwrap();
        assert!(said.is_some_and(|s| s.contains("2026-12-01")));
        assert_eq!(lib.meta("mine").as_deref(), Some("yes"));
        drop(lib);
        // None of them is whole.
        std::fs::write(dir.join("backups").join("library-2026-12-01.db"), vec![9u8; 9000]).unwrap();
        std::fs::remove_file(dir.join("library.db")).unwrap();
        assert!(Lib::begin(&dir).unwrap().1.is_some_and(|s| s.contains("empty")));
        assert_eq!(aside(&dir).len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn backups_go_back_a_year() {
        let all: Vec<PathBuf> = (1..=12).flat_map(|m| (1..=28).map(move |d| PathBuf::from(format!("library-2026-{m:02}-{d:02}.db")))).collect();
        let gone = surplus(&all);
        assert_eq!(all.len() - gone.len(), 14 + 11);
        assert!(!gone.contains(&&PathBuf::from("library-2026-03-28.db")) && gone.contains(&&PathBuf::from("library-2026-03-27.db")));
    }
    #[test]
    fn within_needs_a_whole_folder_name() {
        assert!(within(r"E:\Videos\Anime", r"e:\videos"));
        assert!(within(r"E:\Videos", r"E:\Videos\"));
        assert!(within(r"E:\x", r"E:\"));
        assert!(!within(r"E:\Videos2", r"E:\Videos"));
        assert!(within("/storage/emulated/0/DCIM/Camera", "/storage/emulated/0/DCIM") && !within("/storage/emulated/0/DCIM2", "/storage/emulated/0/DCIM"));
    }
    #[test]
    fn the_phone_splits_paths_as_windows_does() {
        for p in [r"C:\Videos\Anime\one two.mp4", r"C:\one.mp4", r"C:\Videos", r"\\nas\share\deep\one.mp4", r"C:\漢字\é.png"] {
            assert_eq!(split(p), halves(p), "{p}");
        }
        assert_eq!(split("/storage/a.jpg"), Some(("/storage".into(), "a.jpg".into())));
        assert_eq!(split("/a.jpg"), Some(("/".into(), "a.jpg".into())));
        assert_eq!((split(r"C:\"), split("/")), (None, None));
    }
}
