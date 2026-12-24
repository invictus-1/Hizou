//! The vault's own folders: files that were moved into it one by one, in folders that are on no disk.
//!
//! They are a library folder whose path can't exist (`vault::SAFE`), kept only encrypted, so everything
//! secure.rs does for encrypted files goes for them too. What's in here: moving files in and out, making,
//! renaming and moving the folders, and hiding some of them behind the PIN.
//!
//! An encrypted file is never written again for a new name. Where each one is now is in the library, and in
//! a small encrypted list beside the files (`vault::Places`), for a reinstall and for Hizou Rescue.
//!
//! No step can lose a file: before an original goes, what's about to happen is written down (`moving`), and
//! whoever finds that later looks at what's really on the disk (`recover`).

use crate::db::{self, err, now, Lib, TRIED};
use crate::secure::{self, blob_path, stamp, Go, Sum};
use crate::vault::{self, Keys, Places, SAFE, STOPPED};
use crate::{library, scan};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use tauri::{AppHandle, State};

type Res<T> = Result<T, String>;

/* ---------- the folders ---------- */

/// The library folder they're all in, made the first time it's needed.
pub fn root(db: &Connection) -> Res<i64> {
    let have: Option<i64> = db.query_row("select id from roots where path=?1", [SAFE], |r| r.get(0)).optional().map_err(err)?;
    let id = match have {
        Some(id) => id,
        None => {
            db.execute("insert into roots(path,guard) values(?1,2)", [SAFE]).map_err(err)?;
            let id = db.last_insert_rowid();
            cover(db)?;
            id
        }
    };
    // (The hidden ones in it too, if they were put away with the encryption.)
    let sql = format!("update roots set guard=2,videos=1,images=1 where guard<>2 and {} and not {}", db::safe_root("roots"), db::pc_root("roots"));
    db.execute(&sql, []).map_err(err)?;
    db.execute("insert or ignore into folders(root_id,path,name) values(?1,?2,'Vault')", params![id, SAFE]).map_err(err)?;
    Ok(id)
}

fn mine(path: &str) -> bool {
    db::within(path, SAFE)
}

struct Folder {
    id: i64,
    path: String,
}

/// One of the vault's folders, if it may be seen right now. None is the top one.
fn folder(lib: &Lib, id: Option<i64>) -> Res<Folder> {
    let open = library::open(lib);
    let db = lib.db();
    if id.is_none() {
        root(&db)?;
    }
    let found = db
        .query_row("select d.id,d.path from folders d join roots r on r.id=d.root_id where (d.id=?1 or (?1 is null and d.path=?2)) and (?3 or r.private=0)", params![id, SAFE, open], |r| Ok(Folder { id: r.get(0)?, path: r.get(1)? }))
        .optional()
        .map_err(err)?;
    found.filter(|f| mine(&f.path)).ok_or_else(|| "That folder isn't in the vault any more.".into())
}

/// A name someone typed, if a folder or a file can have it, here and on Windows.
fn fit(name: &str) -> Res<String> {
    let name = name.trim().trim_end_matches('.').trim_end();
    if name.is_empty() {
        return Err("Type a name.".into());
    }
    if name.chars().any(|c| c.is_control() || "<>:\"/\\|?*".contains(c)) {
        return Err("A name can't have any of these in it: < > : \" / \\ | ? *".into());
    }
    if name.starts_with('.') || name.chars().count() > 120 {
        return Err("Choose another name. It can't begin with a dot, and 120 letters is the longest.".into());
    }
    let stem = name.split('.').next().unwrap_or("").trim_end().to_uppercase();
    let numbered = |w: &str| stem.strip_prefix(w).is_some_and(|n| n.len() == 1 && n != "0" && n.bytes().all(|b| b.is_ascii_digit()));
    if ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || numbered("COM") || numbered("LPT") {
        return Err("Windows keeps that name for itself. Choose another one.".into());
    }
    Ok(name.into())
}

const TAKEN: &str = "There's something with that name already.";
const TOO_DEEP: &str = "That's too many folders inside each other.";

fn at(dir: &str, name: &str) -> String {
    db::join(dir, name)
}

/// Does a folder in the vault have that path, or a file? They'd be in each other's way once they're taken out.
fn known(db: &Connection, path: &str) -> Res<bool> {
    let folder: bool = db.query_row("select exists(select 1 from folders where path=?1 collate nocase)", [path], |r| r.get(0)).map_err(err)?;
    let Some((dir, name)) = db::halves(path) else { return Ok(folder) };
    let file = "select exists(select 1 from files f join folders d on d.id=f.folder_id where d.path=?1 collate nocase and f.name=?2 collate nocase)";
    Ok(folder || db.query_row(file, [dir, name], |r| r.get(0)).map_err(err)?)
}

pub fn make(lib: &Lib, up: Option<i64>, name: &str) -> Res<i64> {
    if !lib.sealed.load(Ordering::SeqCst) {
        return Err("Encryption isn't on.".into());
    }
    let (up, name) = (folder(lib, up)?, fit(name)?);
    let path = at(&up.path, &name);
    if path.chars().count() > 400 {
        return Err(TOO_DEEP.into());
    }
    let id = {
        let mut db = lib.db();
        let tx = db.transaction().map_err(err)?;
        if known(&tx, &path)? {
            return Err(TAKEN.into());
        }
        tx.execute("insert into folders(root_id,parent_id,path,name) select root_id,id,?2,?3 from folders where id=?1", params![up.id, path, name]).map_err(err)?;
        let id = tx.last_insert_rowid();
        tx.commit().map_err(err)?;
        id
    };
    keep(lib);
    Ok(id)
}

/// Gives a folder another name (`name`), or puts it in another one (`into`), with everything in it.
pub fn change(lib: &Lib, id: i64, name: Option<&str>, into: Option<i64>) -> Res<()> {
    let it = folder(lib, Some(id))?;
    let (up, was) = db::halves(&it.path).filter(|_| it.path != SAFE).ok_or("The vault itself stays as it is.")?;
    let up = match into {
        Some(to) => folder(lib, Some(to))?.path,
        None => up,
    };
    if db::within(&up, &it.path) {
        return Err("A folder can't go into itself.".into());
    }
    let name = name.map_or(Ok(was), fit)?;
    let new = at(&up, &name);
    if new == it.path {
        return Ok(());
    }
    {
        let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
        let mut db = lib.db();
        let tx = db.transaction().map_err(err)?;
        // (Only its capitals can change too.)
        if known(&tx, &new)? && new.to_lowercase() != it.path.to_lowercase() {
            return Err(TAKEN.into());
        }
        let all: Vec<(i64, String)> = {
            let mut st = tx.prepare("select id,path from folders").map_err(err)?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
            rows.collect::<Result<_, _>>().map_err(err)?
        };
        for (d, p) in all.into_iter().filter(|d| db::within(&d.1, &it.path)) {
            let to = format!("{new}{}", p.get(it.path.len()..).unwrap_or(""));
            if to.chars().count() > 600 {
                return Err(TOO_DEEP.into());
            }
            // A hidden one is a library folder of its own.
            tx.execute("update roots set path=?2 where path=?1", [&p, &to]).map_err(err)?;
            tx.execute("update folders set path=?2 where id=?1", params![d, to]).map_err(err)?;
        }
        tx.execute("update folders set name=?2,parent_id=(select id from folders where path=?3) where id=?1", params![id, name, up]).map_err(err)?;
        settle(&tx)?;
        tx.commit().map_err(err)?;
    }
    keep(lib);
    Ok(())
}

/// Takes away a folder with nothing in it.
pub fn remove(lib: &Lib, id: i64) -> Res<()> {
    let it = folder(lib, Some(id))?;
    if it.path == SAFE {
        return Err("The vault itself stays.".into());
    }
    if lib.moving.load(Ordering::SeqCst) {
        return Err(secure::BUSY.into());
    }
    {
        let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
        let mut db = lib.db();
        let tx = db.transaction().map_err(err)?;
        let any = "select exists(select 1 from files where folder_id=?1 and missing=0) or exists(select 1 from folders where parent_id=?1) or exists(select 1 from moving where folder_id=?1)";
        if tx.query_row(any, [id], |r| r.get(0)).map_err(err)? {
            return Err("This folder isn't empty. Move or delete what's in it first.".into());
        }
        // Deleted files still belong somewhere, for when they come back.
        let up: i64 = tx.query_row("select parent_id from folders where id=?1", [id], |r| r.get(0)).map_err(err)?;
        let left: Vec<(i64, String)> = {
            let mut st = tx.prepare("select id,name from files where folder_id=?1").map_err(err)?;
            let rows = st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
            rows.collect::<Result<_, _>>().map_err(err)?
        };
        if !left.is_empty() && private(&tx, id)? && !private(&tx, up)? {
            return Err("What was deleted from this hidden folder would show in the Bin without the PIN. Delete it there for good first.".into());
        }
        for (f, name) in left {
            let name = free_name(&tx, up, &name, None)?;
            tx.execute("update files set folder_id=?2,name=?3 where id=?1", params![f, up, name]).map_err(err)?;
        }
        tx.execute("delete from folders where id=?1", [id]).map_err(err)?;
        tx.execute("delete from roots where path=?1", [&it.path]).map_err(err)?;
        tx.commit().map_err(err)?;
    }
    keep(lib);
    Ok(())
}

fn private(db: &Connection, folder: i64) -> Res<bool> {
    db.query_row("select r.private from folders d join roots r on r.id=d.root_id where d.id=?1", [folder], |r| r.get(0)).map_err(err)
}

/// Hides a folder and everything in it until the PIN is typed, or shows it again.
pub fn hide(lib: &Lib, id: i64, on: bool) -> Res<()> {
    let it = folder(lib, Some(id))?;
    if it.path == SAFE {
        return Err("Hide the folders in the vault one by one.".into());
    }
    if on && !lib.has_pin.load(Ordering::Relaxed) {
        return Err("Set a PIN first.".into());
    }
    if !library::open(lib) {
        return Err("Unlock your private folders first.".into());
    }
    {
        let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
        let mut db = lib.db();
        let tx = db.transaction().map_err(err)?;
        if on {
            tx.execute("insert or ignore into roots(path,guard) values(?1,2)", [&it.path]).map_err(err)?;
            tx.execute("update roots set private=1,guard=2,videos=1,images=1 where path=?1", [&it.path]).map_err(err)?;
        } else {
            tx.execute("update roots set private=0 where path=?1", [&it.path]).map_err(err)?;
        }
        settle(&tx)?;
        if !on && private(&tx, id)? {
            return Err("It's hidden because the folder it's in is. Show that one, or move this one out of it.".into());
        }
        tx.commit().map_err(err)?;
    }
    keep(lib);
    Ok(())
}

/// A hidden folder is a private library folder inside the vault's. This puts every folder where it belongs:
/// a hidden one inside a hidden one is just part of it, and one that isn't hidden any more goes back.
pub fn settle(db: &Connection) -> Res<()> {
    let Some(base) = db.query_row("select id from roots where path=?1", [SAFE], |r| r.get::<_, i64>(0)).optional().map_err(err)? else { return Ok(()) };
    let mut inner: Vec<(i64, String, bool)> = {
        let mut st = db.prepare("select id,path,private from roots where path<>?1").map_err(err)?;
        let rows = st.query_map([SAFE], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    inner.retain(|r| mine(&r.1));
    if inner.is_empty() {
        return Ok(());
    }
    let stays: Vec<&(i64, String, bool)> = inner.iter().filter(|r| r.2 && !inner.iter().any(|o| o.2 && o.0 != r.0 && db::within(&r.1, &o.1))).collect();
    let all: Vec<(i64, String, i64)> = {
        let mut st = db.prepare("select id,path,root_id from folders").map_err(err)?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    for (id, path, is) in all.iter().filter(|d| mine(&d.1)) {
        let to = stays.iter().find(|r| db::within(path, &r.1)).map_or(base, |r| r.0);
        if to != *is {
            db.execute("update folders set root_id=?2 where id=?1", [*id, to]).map_err(err)?;
        }
    }
    for r in &inner {
        db.execute("delete from roots where id=?1 and not exists(select 1 from folders where root_id=?1)", [r.0]).map_err(err)?;
    }
    Ok(())
}

/// A name nothing has in one of the vault's folders, except maybe the file itself.
fn free_name(db: &Connection, folder: i64, name: &str, except: Option<i64>) -> Res<String> {
    let (stem, ext) = name.rsplit_once('.').map_or((name, String::new()), |(s, e)| (s, format!(".{e}")));
    let taken = "select exists(select 1 from files where folder_id=?1 and name=?2 collate nocase and id is not ?3) or exists(select 1 from folders where parent_id=?1 and name=?2 collate nocase)";
    for n in 1..10_000 {
        let new = if n == 1 { name.to_string() } else { format!("{stem} ({n}){ext}") };
        if !db.query_row(taken, params![folder, new, except], |r| r.get::<_, bool>(0)).map_err(err)? {
            return Ok(new);
        }
    }
    Err("There are too many files with that name.".into())
}

/// Another name for a file in the vault. Its ending stays: it says what the file is.
pub fn rename(lib: &Lib, file: i64, name: &str) -> Res<()> {
    let name = fit(name)?;
    let f = one(lib, file)?.filter(|f| mine(&f.dir)).ok_or(GONE)?;
    let ext = f.name.rsplit_once('.').map_or("", |n| n.1);
    let typed = name.rsplit_once('.').filter(|n| n.1.eq_ignore_ascii_case(ext)).map_or(name.as_str(), |n| n.0);
    let new = if ext.is_empty() { typed.to_string() } else { format!("{typed}.{ext}") };
    {
        let db = lib.db();
        if free_name(&db, f.folder, &new, Some(file))? != new {
            return Err(TAKEN.into());
        }
        db.execute("update files set name=?2 where id=?1", params![file, new]).map_err(err)?;
    }
    keep(lib);
    Ok(())
}

/* ---------- the list beside the files ---------- */

/// `<Vault>\Trips\sea.jpg` is "Trips/sea.jpg" in it.
fn short(path: &str) -> String {
    let sep = db::separator(SAFE);
    let rest = path.get(SAFE.len()..).unwrap_or("").trim_matches(sep);
    if sep == '/' { rest.into() } else { rest.replace(sep, "/") }
}

/// And back.
fn long(base: &str, path: &str) -> String {
    vault::parts(path).iter().fold(base.to_string(), |p, n| at(&p, n))
}

/// What the list should say. None if there never was such a folder.
fn places(db: &Connection) -> Res<Option<Places>> {
    let text = |sql: &str| -> Res<Vec<String>> {
        let mut st = db.prepare(sql).map_err(err)?;
        let rows = st.query_map([], |r| r.get::<_, String>(0)).map_err(err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(err)
    };
    let all: Vec<String> = text("select path from folders order by path")?.into_iter().filter(|d| mine(d)).collect();
    if all.is_empty() {
        return Ok(None);
    }
    let mut p = Places { folders: all.iter().filter(|d| *d != SAFE).map(|d| short(d)).collect(), ..Default::default() };
    p.hidden = text("select path from roots where private=1 order by path")?.iter().filter(|r| mine(r) && *r != SAFE).map(|r| short(r)).collect();
    // Also what's in the bin: it comes back to where it was. And what's on its way: by the time its original goes, the
    // list has to know.
    let sql = "select f.blob,d.path,f.name,0 from files f join folders d on d.id=f.folder_id where f.blob is not null
        union all select t.blob,d.path,f.name,1 from vault_trash t join files f on f.id=t.file_id join folders d on d.id=f.folder_id where t.at>0
        union all select m.blob,d.path,m.name,0 from moving m join folders d on d.id=m.folder_id";
    let mut st = db.prepare(sql).map_err(err)?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, bool>(3)?))).map_err(err)?;
    for r in rows {
        let (blob, dir, name, bin) = r.map_err(err)?;
        if mine(&dir) && !db::from_pc(&blob) {
            let own = bare(&blob).to_lowercase();
            p.files.insert(own.clone(), format!("{}/{name}", short(&dir)).trim_start_matches('/').into());
            if bin {
                p.bin.insert(own);
            }
        }
    }
    Ok(Some(p))
}

/// An encrypted file's own name, without its vault folder's number.
pub fn bare(blob: &str) -> &str {
    blob.split_once('/').map_or(blob, |b| b.1)
}

static WRITING: Mutex<()> = Mutex::new(());

/// Writes the list wherever it isn't up to date. If that can't be done (the card is out), the next time does
/// it: the library itself knows where everything is.
pub fn keep(lib: &Lib) {
    let _ = keep_in(lib, None);
}

/// The same. Is the newest list in at least one place now, beside the library or in a vault folder?
fn kept(lib: &Lib) -> bool {
    let mut wrote = false;
    let _ = write_lists(lib, None, &mut wrote);
    wrote
}

/// The same for a moment when Hizou closes: also true if there's nothing to write, or if the library says already
/// that a list is waited for.
#[cfg(desktop)]
pub fn listed(lib: &Lib) -> bool {
    lib.keys().is_none() || kept(lib) || waits(&lib.db()).unwrap_or(false)
}

/// The same for a backup of the vault.
pub fn keep_in(lib: &Lib, backup: Option<&Path>) -> Res<()> {
    write_lists(lib, backup, &mut false)
}

fn write_lists(lib: &Lib, backup: Option<&Path>, wrote: &mut bool) -> Res<()> {
    let Some(keys) = lib.keys() else { return Ok(()) };
    if backup.is_some() {
        keep(lib);
    }
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    // First what the list knows and the library doesn't.
    // Never replace the evidence with an incomplete index and a higher turn.
    if !catch_up(lib, &keys)? {
        return Err("Reconnect the vault drive or review its unread list before saving a new list.".into());
    }
    let (want, beside, dirs) = {
        let db = lib.db();
        (places(&db)?, outside(lib, &db)?, own_dirs(&db))
    };
    let wait = pending(lib);
    let waits = |id: i64| wait.as_ref().is_some_and(|p| p.1.contains(&id));
    // (While one still has to be read, nothing is written beside the library: that would pass for everything.)
    let last = Beside::read(lib, &keys).filter(|_| wait.is_none());
    let mut out = Ok(());
    // What each of them says now, and whether that can be read. (One that still has to be read isn't written over.)
    let mut lists: Vec<(PathBuf, Option<Places>, bool)> = Vec::new();
    let to = match backup {
        Some(b) => vec![b.to_path_buf()],
        None => dirs.iter().filter(|d| !waits(d.0) && d.1.join("files").is_dir()).map(|d| d.1.clone()).collect(),
    };
    for dir in to {
        match (Places::sure(&keys, &dir), Places::look(&keys, &dir)) {
            (Ok(l), _) => lists.push((dir, l, true)),
            // It's damaged. A new one takes its place, unless that's all there ever was about some of the files.
            (_, Ok(l)) if backup.is_some() || !strangers(lib, &keys, &dir)? => lists.push((dir, l, false)),
            (Err(e), _) => out = Err(e),
        }
    }
    // A backup that may know more than this library does now: it's needed as it is.
    if let (Some(_), Some((base, _)), Some((_, Some(old), _))) = (backup, &wait, lists.first()) {
        if base.is_none_or(|b| old.turn > b) {
            return Ok(());
        }
    }
    let mut new = want.clone().unwrap_or_default();
    let top = lists.iter().filter_map(|l| l.1.as_ref()).chain(last.as_ref().map(|b| &b.places)).map(|l| l.turn).chain(turn(lib)).max().unwrap_or(0);
    {
        // What they say about files that the library doesn't know (it came from an older backup) isn't lost: they're
        // taken in next, or when their drive is back.
        let mut all: Vec<&Places> = lists.iter().filter_map(|l| l.1.as_ref()).chain(last.as_ref().map(|b| &b.places)).collect();
        all.sort_by_key(|l| std::cmp::Reverse(l.turn));
        let db = lib.db();
        let known: HashSet<String> = names(&db, "select blob from files where blob is not null")?;
        let gone: HashSet<String> = value(&db, WENT)?.map_or(HashSet::new(), |t| t.split(',').map(str::to_string).collect());
        let away = wait.is_some() || dirs.iter().any(|d| !d.1.join("files").is_dir());
        let there = |name: &str| dirs.iter().map(|d| d.1.as_path()).chain(backup).any(|d| vault::place(d, name).is_file());
        for l in all {
            let mut came = Vec::new();
            for (name, path) in l.files.iter().filter(|f| !known.contains(f.0)) {
                if !new.files.contains_key(name) && (there(name) || (away && !gone.contains(name))) {
                    new.files.insert(name.clone(), path.clone());
                    if l.bin.contains(name) {
                        new.bin.insert(name.clone());
                    }
                    came.push(path);
                }
            }
            for h in l.hidden.iter().filter(|h| came.iter().any(|p| inside_of(p, h))) {
                for l in [&mut new.hidden, &mut new.folders] {
                    if !l.contains(h) {
                        l.push(h.clone());
                        l.sort();
                    }
                }
            }
        }
        if !away {
            db.execute("delete from meta where key=?1", [WENT]).map_err(err)?;
        }
    }
    // The time, so that lists in several places can be told apart, but never less than what was written before.
    let mut newest = lists.iter().filter(|l| l.2).filter_map(|l| l.1.as_ref()).chain(last.as_ref().map(|b| &b.places)).filter(|l| l.turn == top).peekable();
    let still = newest.peek().is_some() && newest.all(|l| l.same(&new));
    new.turn = if still { top } else { (now().max(0) as u64).max(top + 1) };
    // Known first, then written: what's known is never older than a list this library made itself.
    if turn(lib) != Some(new.turn) {
        lib.set_meta(TURN, Some(&new.turn.to_string()))?;
    }
    if backup.is_none() && wait.is_none() {
        // Made from the others, while one couldn't be read that may know more.
        let lacks = last.as_ref().is_none_or(|b| b.lacks) && (out.is_err() || dirs.iter().any(|d| !d.1.join("files").is_dir()));
        let beside = Beside { places: new.clone(), lacks, ..beside };
        let done = if last.as_ref() == Some(&beside) { Ok(()) } else { beside.write(lib, &keys) };
        *wrote = done.is_ok();
        out = done.and(out);
    }
    if want.is_none() {
        return out;
    }
    for (dir, old, good) in lists {
        if backup.is_none() && !dir.join("files").is_dir() {
            continue;
        }
        if good && old.as_ref() == Some(&new) {
            *wrote = true;
            continue;
        }
        match new.write(&keys, &dir) {
            Ok(()) => *wrote = true,
            Err(e) => out = Err(e),
        }
    }
    out
}

/// The vault's folders on this device, and not the one from the PC.
fn own_dirs(db: &Connection) -> Vec<(i64, PathBuf)> {
    secure::vault_dirs(db).into_iter().filter(|d| d.0 != db::FROM_PC).collect()
}

/// The encrypted files' own names.
fn names(db: &Connection, sql: &str) -> Res<HashSet<String>> {
    let mut st = db.prepare(sql).map_err(err)?;
    let rows = st.query_map([], |r| r.get::<_, String>(0)).map_err(err)?;
    rows.map(|b| b.map(|b| bare(&b).to_lowercase()).map_err(err)).collect()
}

/// Everything the library knows of in the vault.
const ALL: &str = "select blob from files where blob is not null union all select blob from vault_trash union all select blob from moving";

/// Are there files in this vault folder that neither the library nor the list beside it knows? With a PIN, and no list
/// beside it that knows everything, in any of them: this one's list may say what's hidden in another one.
fn strangers(lib: &Lib, keys: &Keys, dir: &Path) -> Res<bool> {
    let mut known = names(&lib.db(), ALL)?;
    let beside = Beside::read(lib, keys).filter(|b| !b.lacks);
    let mut all = Vec::new();
    vault::find_sealed(&dir.join("files"), &mut all);
    if beside.is_none() && lib.meta("pin").is_some() {
        own_dirs(&lib.db()).iter().filter(|d| d.1 != dir).for_each(|d| vault::find_sealed(&d.1.join("files"), &mut all));
    }
    known.extend(beside.into_iter().flat_map(|b| b.places.files.into_keys()));
    Ok(all.iter().any(|p| !known.contains(&p.file_name().unwrap_or_default().to_string_lossy().to_lowercase())))
}

/* ---------- and beside the library ---------- */

/// What a backup of the library can't know: the newest list, and what else says who sees what. It's beside the
/// library, encrypted, and not in the backups. Hizou writes it before any other list, so after an older library
/// was put back, nothing has to wait for a drive that's away.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Debug)]
pub struct Beside {
    pub places: Places,
    /// It was made without one of the vault folders' lists, so that one may know better who sees what.
    #[serde(default)]
    pub lacks: bool,
    /// Every vault folder, and the one for new files.
    dirs: Vec<String>,
    now: Option<String>,
    /// The PIN as the library has it, never as it's typed. And the ordinary folders that only show with it.
    pin: Option<String>,
    private: Vec<String>,
    /// Which time the library was open when this was written (secure::count_run). Hizou writes it every time, so one
    /// from before that comes from an older Hizou's time, or couldn't be written since.
    run: Option<u64>,
    /// Files in hidden folders that were in an ordinary one first, and the folders they were in.
    came: Vec<Came>,
    from: Vec<String>,
}

/// An older library still has this one where it was.
#[derive(Clone, serde::Serialize, serde::Deserialize, PartialEq, Debug)]
struct Came {
    /// Its number in the library, which it keeps.
    id: i64,
    /// Which one of `from` it was in, and what it was like there.
    from: usize,
    size: i64,
    mtime: i64,
    /// Which one of `dirs` its encrypted file is in, and what that's called. None if it was deleted for good.
    now: Option<(usize, String)>,
}

pub const BESIDE: &str = "vault.list";
/// This is there while the list is being written. If it stays, the list is an old one that couldn't be replaced.
pub const BESIDE_OLD: &str = "vault.list.old";

/// Somebody may just be looking at a file: a virus scanner, or a backup.
pub fn patiently<T, E>(go: impl Fn() -> Result<T, E>) -> Result<T, E> {
    for _ in 0..8 {
        if let Ok(t) = go() {
            return Ok(t);
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    go()
}

impl Beside {
    pub fn read(lib: &Lib, keys: &Keys) -> Option<Beside> {
        if lib.dir.join(BESIDE_OLD).symlink_metadata().is_ok() {
            return None;
        }
        serde_json::from_slice(&vault::open_picture(keys, "beside", &std::fs::read(lib.dir.join(BESIDE)).ok()?)?).ok()
    }

    /// The same, if it's certainly from the last time the library was open.
    pub fn newest(lib: &Lib, keys: &Keys) -> Option<Beside> {
        Beside::read(lib, keys).filter(|b| b.run == secure::run_beside(lib))
    }

    fn write(&self, lib: &Lib, keys: &Keys) -> Res<()> {
        let (at, old) = (lib.dir.join(BESIDE), lib.dir.join(BESIDE_OLD));
        let sealed = serde_json::to_vec(self).map_err(|e| e.to_string()).and_then(|b| vault::seal_picture(keys, "beside", &b))?;
        let marked = vault::write_whole(&old, b"").is_ok();
        let done = patiently(|| vault::write_whole(&at, &sealed));
        // (Without the mark nobody could tell an old one from a new one, so it goes.)
        if done.is_err() && std::fs::remove_file(&at).is_err() && at.symlink_metadata().is_ok() {
            return done.and(if marked { Ok(()) } else { Err(format!("{} can't be replaced.", at.display())) });
        }
        patiently(|| match std::fs::remove_file(&old) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Couldn't delete {}: {e}", old.display())),
            _ => Ok(()),
        })?;
        done?;
        if Beside::read(lib, keys).as_ref() == Some(self) {
            return Ok(());
        }
        let _ = std::fs::remove_file(&at);
        Err(format!("{} wasn't written properly.", at.display()))
    }
}

fn outside(lib: &Lib, db: &Connection) -> Res<Beside> {
    let dirs = own_dirs(db);
    let now = value(db, "vault_dir")?.and_then(|v| v.parse::<i64>().ok());
    let text = |d: &(i64, PathBuf)| d.1.to_string_lossy().into_owned();
    let sql = format!("select path from roots where private=1 and not {} and not {} order by path", db::safe_root("roots"), db::pc_root("roots"));
    let mut st = db.prepare(&sql).map_err(err)?;
    let private = st.query_map([], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    let (mut came, mut from) = (Vec::new(), Vec::<String>::new());
    let sql = "select c.file_id,c.dir,coalesce(c.size,f.size),coalesce(c.mtime,f.mtime),coalesce(f.blob,(select t.blob from vault_trash t where t.file_id=f.id and t.replaced=0 limit 1)),d.path
        from came c join files f on f.id=c.file_id join folders d on d.id=f.folder_id join roots r on r.id=d.root_id where r.private=1 and r.path<>?1
        union all select m.file_id,o.path,m.size,m.mtime,m.blob,d.path from moving m join files f on f.id=m.file_id join folders o on o.id=f.folder_id
        join folders d on d.id=m.folder_id join roots r on r.id=d.root_id where r.private=1 and r.path<>?1 and not exists(select 1 from came where file_id=m.file_id) order by 2,1";
    let mut st = db.prepare(sql).map_err(err)?;
    let mut rows = st.query([SAFE]).map_err(err)?;
    while let Some(r) = rows.next().map_err(err)? {
        let (dir, blob): (String, Option<String>) = (r.get(1).map_err(err)?, r.get(4).map_err(err)?);
        if !mine(&r.get::<_, String>(5).map_err(err)?) || blob.as_deref().is_some_and(db::from_pc) {
            continue;
        }
        if from.last() != Some(&dir) {
            from.push(dir);
        }
        let now = blob.and_then(|b| {
            let (id, name) = b.split_once('/')?;
            Some((dirs.iter().position(|d| d.0.to_string() == id)?, name.to_lowercase()))
        });
        came.push(Came { id: r.get(0).map_err(err)?, from: from.len() - 1, size: r.get(2).map_err(err)?, mtime: r.get(3).map_err(err)?, now });
    }
    let now = dirs.iter().find(|d| Some(d.0) == now).map(text);
    Ok(Beside { places: Places::default(), now, dirs: dirs.iter().map(text).collect(), pin: value(db, "pin")?, private, run: secure::run_beside(lib), came, from, lacks: false })
}

/// Files that went into a hidden folder since: an older library has them where they were, with their covers. They go
/// where they are now, also while the drive with the encrypted files is away.
fn came_since(lib: &Lib, b: &Beside) -> Res<()> {
    let mut db = lib.db();
    let tx = db.transaction().map_err(err)?;
    let known = names(&tx, "select blob from files where blob is not null union all select blob from vault_trash")?;
    let vaults = own_dirs(&tx);
    for c in &b.came {
        let Some(f) = look_in(&tx, c.id, "1")?.filter(|f| !f.pc && !mine(&f.dir)) else { continue };
        let was = b.from.get(c.from).is_some_and(|d| d.to_lowercase() == f.dir.to_lowercase()) && f.size == c.size && (f.mtime - c.mtime).abs() < 1000;
        // (One that's there now was saved there again, and is an ordinary file. Another one that only has its name isn't it.)
        if !was || stamp(&f.path()).is_some_and(|(size, time)| size as i64 == c.size && (time - c.mtime).abs() < 1000) {
            continue;
        }
        let at = c.now.as_ref().and_then(|(dir, name)| {
            let (path, dir) = (b.places.files.get(name)?, b.dirs.get(*dir)?);
            let id = vaults.iter().find(|v| v.1.to_string_lossy() == dir.as_str())?.0;
            let (to, new) = db::halves(&long(SAFE, path)).filter(|h| mine(&h.0))?;
            Some((to, new, format!("{id}/{name}"), b.places.bin.contains(name)))
        });
        // An absent copy usually means it was taken out. A bin entry says
        // it was hidden and then discarded before the list could catch up.
        let absent = at.as_ref().is_some_and(|a| secure::gone(&tx, &a.2));
        if absent && at.as_ref().is_some_and(|a| !a.3) {
            continue;
        }
        // One that has an encrypted copy already is in the list like the others (fill_in).
        if f.blob.is_some() || at.as_ref().is_some_and(|a| known.contains(bare(&a.2))) {
            continue;
        }
        let gone = "update files set missing=1,original=1,blob=null where id=?1";
        if let Some((to, new, blob, bin)) = at {
            if bin {
                // A folder with only missing entries may already have been
                // pruned. Restore its privacy before restoring the entry.
                hide_as(&tx, &b.places, bare(&blob))?;
            }
            let base = root(&tx)?;
            let to = db::ensure_folder(&tx, base, SAFE, &to).map_err(err)?;
            entry_in(&tx, &One { name: new, ..f }, to, (!absent).then_some(blob.as_str()))?;
            if bin {
                // Keep only the missing entry in its private folder. Never
                // create a fresh trash record for a file that is already gone.
                if !absent {
                    secure::retire(&tx, c.id, false)?;
                }
                tx.execute(gone, [c.id]).map_err(err)?;
            }
        } else if let Some(to) = out_of_sight(&tx, 0)?.filter(|_| c.now.is_none()) {
            // Deleted for good. Only its name and its cover are left.
            entry_in(&tx, &f, to, None)?;
            tx.execute(gone, [c.id]).map_err(err)?;
        }
    }
    settle(&tx)?;
    tx.commit().map_err(err)
}

/// Every time the library is opened: is what's beside it newer, though it was open as often? Then it was put there by
/// hand, from a backup of the same day. A PIN that it has stays.
pub fn begin(lib: &Lib) -> Res<()> {
    restored(lib)?;
    let Some(keys) = lib.keys() else { return Ok(()) };
    let Some(mut b) = Beside::newest(lib, &keys).filter(|b| b.places.turn >= turn(lib).unwrap_or(0)) else { return Ok(()) };
    if (b.lacks && !unresolved(lib, &keys)?.is_empty()) || waits(&lib.db())? {
        return Ok(());
    }
    b.pin = lib.meta("pin").or(b.pin);
    hear(lib, &b)?;
    came_since(lib, &b)
}

/// An older library hears of the vault folders, the PIN and the private folders there are by now. It only ever hides.
fn hear(lib: &Lib, b: &Beside) -> Res<()> {
    {
        let mut db = lib.db();
        let tx = db.transaction().map_err(err)?;
        for d in &b.dirs {
            tx.execute("insert into vaults(path) select ?1 where not exists(select 1 from vaults where path=?1)", [d]).map_err(err)?;
        }
        if let Some(n) = &b.now {
            tx.execute("insert or replace into meta select 'vault_dir',id||'' from vaults where path=?1", [n]).map_err(err)?;
        }
        if let Some(p) = &b.pin {
            tx.execute("insert or replace into meta values('pin',?1)", [p]).map_err(err)?;
            for r in &b.private {
                tx.execute("update roots set private=1 where path=?1", [r]).map_err(err)?;
            }
        }
        tx.commit().map_err(err)?;
    }
    if b.pin.is_some() && !lib.has_pin.swap(true, Ordering::SeqCst) {
        lib.unlocked.store(false, Ordering::SeqCst);
    }
    Ok(())
}

/// When the newest list was written that the library knows of. One from later is ahead of the library, which
/// comes from a backup then.
const TURN: &str = "places_turn";
/// The library was put back, and the lists of these vault folders weren't read since: "turn|1,2". The turn is
/// the one the library knew then. (What's written meanwhile says nothing about what they know.)
const UNSURE: &str = "places_unsure";
/// Vault folders with files that nobody knows, and a list that can't be read: "1,2". They aren't taken in until it can.
const UNREAD: &str = "places_unread";
/// Entries of files on a drive that's away, which the newest list doesn't have: "12,15". They're looked at again.
const UNSEEN: &str = "places_unseen";
/// Encrypted files that were deleted while a drive was away. The lists can forget those.
const WENT: &str = "places_went";

fn turn(lib: &Lib) -> Option<u64> {
    lib.meta(TURN).and_then(|t| t.parse().ok())
}

fn pending(lib: &Lib) -> Option<(Option<u64>, Vec<i64>)> {
    let t = lib.meta(UNSURE)?;
    let (turn, ids) = t.split_once('|')?;
    Some((turn.parse().ok(), numbers(ids)))
}

fn numbers(t: &str) -> Vec<i64> {
    t.split(',').filter_map(|i| i.parse().ok()).collect()
}

/// These encrypted files were just deleted. While every drive is there, the lists see that for themselves.
pub fn went(db: &Connection, blobs: &[String]) -> Res<()> {
    if blobs.is_empty() || (!waits(db)? && own_dirs(db).iter().all(|d| d.1.join("files").is_dir())) {
        return Ok(());
    }
    let t = blobs.iter().map(|b| bare(b).to_lowercase()).collect::<Vec<_>>().join(",");
    db.execute("insert into meta values(?1,?2) on conflict(key) do update set value=value||','||excluded.value", [WENT, &t]).map(|_| ()).map_err(err)
}

/// An absent drive can carry the only current list of PIN-hidden folders.
/// Remember an explicit decision only for this address and only until it returns.
const ACCEPTED: &str = "places_accepted";
type Accepted = std::collections::BTreeMap<i64,PathBuf>;

fn accepted(db: &Connection) -> Res<Accepted> {
    Ok(value(db, ACCEPTED)?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default())
}

fn remember(db: &Connection, decisions: &Accepted) -> Res<()> {
    db.execute("insert or replace into meta values(?1,?2)",
        params![ACCEPTED,serde_json::to_string(decisions).map_err(|e|e.to_string())?]).map_err(err)?;
    Ok(())
}

fn releases(db:&Connection, dirs:&[(i64,PathBuf)]) -> Res<Accepted> {
    let mut chosen = accepted(db)?;
    let n = chosen.len();
    chosen.retain(|id,p| dirs.iter().any(|(i,d)| i==id && d==p && !there(d)));
    if n != chosen.len() { remember(db,&chosen)?; }
    Ok(chosen)
}

pub fn unresolved(lib:&Lib, keys:&Keys) -> Res<Vec<i64>> {
    let (pin,dirs,chosen) = {
        let db=lib.db();
        let dirs=own_dirs(&db);
        let chosen=releases(&db,&dirs)?;
        (value(&db,"pin")?.is_some(),dirs,chosen)
    };
    if !pin || Beside::newest(lib,keys).is_some_and(|b| !b.lacks) { return Ok(Vec::new()); }
    Ok(dirs.into_iter().filter(|(id,dir)| {
        if there(dir) { Places::sure(keys,dir).is_err() } else { chosen.get(id)!=Some(dir) }
    }).map(|d|d.0).collect())
}

/// Is the vault folder really there? (Without its drive, an empty folder can be in its place.)
fn there(dir: &Path) -> bool {
    dir.join("files").is_dir() || dir.join(vault::KEY_FILE).is_file()
}

/// After an older library was put back: the folders that were made since, the files that went into other ones,
/// and above all which folders are hidden. Nothing that's hidden here shows because of it.
/// False means a new list must not be published yet.
fn catch_up(lib: &Lib, keys: &Keys) -> Res<bool> {
    let known = |list: &Places| lib.set_meta(TURN, Some(&list.turn.max(turn(lib).unwrap_or(0)).to_string()));
    let mut beside = Beside::newest(lib, keys);
    // A rebuilt library has no previous turn. Even the names from an older
    // list can be private. Restored libraries have their own cover below.
    if pending(lib).is_none() {
        let blocked = unresolved(lib, keys)?;
        if !blocked.is_empty() {
            unread(lib, &blocked)?;
            return Ok(false);
        }
    }
    if let Some((mut base, ids)) = pending(lib) {
        // It's written before any other list, so it knows everything. Unless it's an older one itself.
        beside = beside.filter(|b| !b.lacks && base.is_none_or(|t| b.places.turn >= t));
        let mut away = Vec::new();
        let mut newest: Option<Places> = None;
        let had = places(&lib.db())?.is_some();
        for (id, dir) in own_dirs(&lib.db()).iter().filter(|d| ids.contains(&d.0)) {
            // (Looked for afterwards: the drive may go away meanwhile.)
            match Places::sure(keys, dir) {
                // (There was one once, and it would be here. Without folders in the vault there was none.)
                Ok(None) if base.is_some() && had => away.push(*id),
                Ok(list) if there(dir) => newest = newest.into_iter().chain(list).max_by_key(|l| l.turn),
                _ => away.push(*id),
            }
        }
        if let Some(b) = &beside {
            hear(lib, b)?;
            away.clear();
            newest = newest.into_iter().chain([b.places.clone()]).max_by_key(|l| l.turn);
        }
        if let Some(list) = newest.filter(|l| base.is_none_or(|b| l.turn > b)) {
            fill_in(lib, &list, false)?;
            known(&list)?;
            base = Some(list.turn);
        }
        beside.as_ref().map_or(Ok(()), |b| came_since(lib, b))?;
        if away.is_empty() {
            nothing_waits(lib)?;
        } else {
            lib.set_meta(UNSURE, Some(&unsure(base, &away)))?;
        }
    }
    let wait = pending(lib).map_or(Vec::new(), |p| p.1);
    let ahead = beside.clone().filter(|b| wait.is_empty() && turn(lib).is_none_or(|k| b.places.turn > k));
    ahead.as_ref().map_or(Ok(()), |b| hear(lib, b))?;
    let dirs = own_dirs(&lib.db());
    let pin = lib.meta("pin").is_some();
    let lists = dirs.iter().filter(|d| !wait.contains(&d.0) && d.1.join("files").is_dir()).filter_map(|d| if pin { Places::sure(keys, &d.1).ok()? } else { Places::look(keys, &d.1).ok()? });
    let newest = lists.chain(beside.filter(|_| wait.is_empty()).map(|b| b.places)).max_by_key(|l| l.turn);
    if let Some(list) = newest.filter(|l| turn(lib).is_none_or(|k| l.turn > k)) {
        fill_in(lib, &list, false)?;
        known(&list)?;
    }
    ahead.as_ref().map_or(Ok(()), |b| came_since(lib, b))?;
    look_for_unseen(lib)?;
    Ok(true)
}

/// Every list was read that there is.
fn nothing_waits(lib: &Lib) -> Res<()> {
    lib.db().execute("update roots set private=0 where path=?1", [SAFE]).map_err(err)?;
    lib.set_meta(UNSURE, None)
}

/// Their drive is back. Is there anything behind these entries?
fn look_for_unseen(lib: &Lib) -> Res<()> {
    let Some(ids) = lib.meta(UNSEEN) else { return Ok(()) };
    let mut db = lib.db();
    let tx = db.transaction().map_err(err)?;
    let mut left = Vec::new();
    for id in numbers(&ids) {
        let Some(f) = look_in(&tx, id, "1")? else { continue };
        let Some(blob) = f.blob.filter(|_| mine(&f.dir)) else { continue };
        if secure::gone(&tx, &blob) {
            tx.execute("update files set blob=null,original=1,missing=1 where id=?1", [id]).map_err(err)?;
        } else if blob_path(&tx, &blob).is_some_and(|p| !p.is_file()) {
            left.push(id.to_string());
        }
    }
    if left.is_empty() {
        tx.execute("delete from meta where key=?1", [UNSEEN]).map_err(err)?;
    } else {
        tx.execute("insert or replace into meta values(?1,?2)", [UNSEEN, &left.join(",")]).map_err(err)?;
    }
    tx.commit().map_err(err)
}

/// Everything that says where files are in the vault's folders, the newest first. If there's a PIN, the one before a
/// damaged one doesn't count: what was hidden last, it doesn't know.
pub fn lists(lib: &Lib, keys: &Keys) -> Vec<Places> {
    let dirs = own_dirs(&lib.db());
    let pin = lib.meta("pin").is_some();
    let mut all: Vec<Places> = dirs.iter().filter_map(|d| if pin { Places::sure(keys, &d.1).ok()? } else { Places::look(keys, &d.1).ok()? }).chain(Beside::read(lib, keys).map(|b| b.places)).collect();
    all.sort_by_key(|l| std::cmp::Reverse(l.turn));
    all
}

/// Vault folders with files that couldn't be taken in, because nobody knows whether they're hidden ones.
pub fn unread(lib: &Lib, ids: &[i64]) -> Res<()> {
    let t = ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
    lib.set_meta(UNREAD, Some(t.as_str()).filter(|t| !t.is_empty()))
}

/// What the page says about vault folders: the ones whose list has to be read before anything else, and the ones
/// with files that aren't shown.
pub fn told(db: &Connection) -> Res<(Vec<i64>, Vec<i64>)> {
    Ok((value(db, UNSURE)?.and_then(|t| Some(numbers(t.split_once('|')?.1))).unwrap_or_default(), value(db, UNREAD)?.map_or(Vec::new(), |t| numbers(&t))))
}

/// Vault folders that are away and that the library needs, though no file it knows is in them: their list wasn't read,
/// something was on its way there, or there are files somewhere that it doesn't know yet.
pub fn needed(lib: &Lib, keys: &Keys) -> Res<HashSet<i64>> {
    let beside = Beside::read(lib, keys);
    let db = lib.db();
    let dirs = own_dirs(&db);
    let (waiting,unread) = told(&db)?;
    let mut ids: HashSet<i64> = waiting.into_iter().chain(unread).collect();
    ids.extend(on_the_way(&db)?.iter().filter_map(|b| b.split_once('/')?.0.parse::<i64>().ok()));
    let known = names(&db, ALL)?;
    let gone: HashSet<String> = value(&db, WENT)?.map_or(HashSet::new(), |t| t.split(',').map(str::to_string).collect());
    if beside.is_some_and(|b| b.places.files.keys().any(|n| !known.contains(n) && !gone.contains(n) && !dirs.iter().any(|d| vault::place(&d.1, n).is_file()))) {
        ids.extend(dirs.iter().map(|d| d.0));
    }
    Ok(ids)
}

/// Somebody decided that this vault folder isn't waited for any longer, or that its list can't be read any more.
pub fn go_on(lib: &Lib, id: i64) -> Res<()> {
    if !library::open(lib) {
        return Err("Unlock your private folders first.".into());
    }
    let keys = lib.keys().ok_or("The vault is shut.")?;
    let dir = own_dirs(&lib.db()).into_iter().find(|d| d.0 == id).ok_or("That folder isn't one of the vault's any more.")?.1;
    {
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        if there(&dir) {
            // What can still be read of it counts: the one before, or that there's none.
            if !matches!(Places::sure(&keys, &dir), Ok(Some(_))) {
                Places::look(&keys, &dir).ok().flatten().unwrap_or_default().write(&keys, &dir)?;
            }
            catch_up(lib, &keys)?;
        }
        if let Some((turn, mut ids)) = pending(lib) {
            ids.retain(|i| *i != id);
            if ids.is_empty() { nothing_waits(lib)? } else { lib.set_meta(UNSURE, Some(&unsure(turn, &ids)))? }
        }
        if !there(&dir) {
            let db = lib.db();
            db.execute("delete from moving where blob like ?1||'/%'", [id]).map_err(err)?;
            let mut decisions = accepted(&db)?;
            if db.execute(secure::UNUSED, [id]).map_err(err)? == 0 {
                decisions.insert(id,dir.clone());
            } else {
                decisions.remove(&id);
            }
            remember(&db,&decisions)?;
        }
    }
    keep(lib);
    Ok(())
}

fn unsure(turn: Option<u64>, ids: &[i64]) -> String {
    format!("{}|{}", turn.map_or(String::new(), |t| t.to_string()), ids.iter().map(i64::to_string).collect::<Vec<_>>().join(","))
}

/// The same, whenever the vault is looked through.
pub fn restored(lib: &Lib) -> Res<()> {
    let Some(keys) = lib.keys() else { return Ok(()) };
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    catch_up(lib, &keys).map(|_| ())
}

/// For an older library that was put back, before anybody sees anything of it. Until every vault folder's list was
/// read, nobody can say which folders were hidden since. So all of them are, if there's a PIN.
pub fn behind(db: &Connection) -> Res<()> {
    let ids: Vec<i64> = secure::vault_dirs(db).into_iter().map(|d| d.0).filter(|i| *i != db::FROM_PC).collect();
    // (Also without any: there may be some by now, which the list beside the library knows.)
    let meta = |key: &str| value(db, key);
    let base = match meta(UNSURE)? {
        Some(t) => t.split('|').next().and_then(|t| t.parse().ok()),
        None => meta(TURN)?.and_then(|t| t.parse().ok()),
    };
    db.execute("insert or replace into meta values(?1,?2)", [UNSURE, &unsure(base, &ids)]).map_err(err)?;
    crate::edit::begin_anew(db)?;
    cover(db)
}

fn value(db: &Connection, key: &str) -> Res<Option<String>> {
    db.query_row("select value from meta where key=?1", [key], |r| r.get(0)).optional().map_err(err)
}

/// Is there a vault folder whose list still has to be read?
pub fn waits(db: &Connection) -> Res<bool> {
    Ok(value(db, UNSURE)?.is_some())
}

/// Hides everything in the vault for as long as that is, if there's a PIN.
pub fn cover(db: &Connection) -> Res<()> {
    if waits(db)? && value(db, "pin")?.is_some() {
        db.execute("update roots set private=1 where path=?1", [SAFE]).map_err(err)?;
    }
    Ok(())
}

/// Is "Trips/Japan/sea.jpg" in "Trips"?
fn inside_of(path: &str, folder: &str) -> bool {
    path.to_lowercase().strip_prefix(&folder.to_lowercase()).is_some_and(|r| r.starts_with('/'))
}

/// A file that the library doesn't know is about to be taken in where this list says. If it's in a hidden folder
/// there, the folder is hidden here too, however old the list is.
pub fn hide_as(db: &Connection, list: &Places, name: &str) -> Res<()> {
    let Some(path) = list.files.get(&name.to_lowercase()) else { return Ok(()) };
    for h in list.hidden.iter().filter(|h| inside_of(path, h)) {
        let at = long(SAFE, h);
        if db::within(SAFE, &at) {
            continue;
        }
        let base = root(db)?;
        db::ensure_folder(db, base, SAFE, &at).map_err(err)?;
        db.execute("insert or ignore into roots(path,guard) values(?1,2)", [&at]).map_err(err)?;
        db.execute("update roots set private=1 where path=?1", [&at]).map_err(err)?;
        settle(db)?;
    }
    Ok(())
}

/// Where the entries of deleted files go that nobody should see without the PIN: into a hidden folder, if there's one.
fn out_of_sight(db: &Connection, not: i64) -> Res<Option<i64>> {
    let sql = "select d.id from folders d join roots r on r.id=d.root_id and r.path=d.path where r.private=1 and r.path<>?1 and d.id<>?2 order by d.path";
    let mut st = db.prepare(sql).map_err(err)?;
    let mut rows = st.query(params![SAFE, not]).map_err(err)?;
    while let Some(r) = rows.next().map_err(err)? {
        let id: i64 = r.get(0).map_err(err)?;
        if mine(&db.query_row("select path from folders where id=?1", [id], |r| r.get::<_, String>(0)).map_err(err)?) {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

/// Two vault folders turned out to be one.
pub fn merged(db: &Connection, from: i64, to: i64) -> Res<()> {
    let Some(t) = db.query_row("select value from meta where key=?1", [UNSURE], |r| r.get::<_, String>(0)).optional().map_err(err)? else { return Ok(()) };
    let Some((turn, ids)) = t.split_once('|') else { return Ok(()) };
    let mut ids: Vec<i64> = ids.split(',').filter_map(|i| i.parse().ok()).map(|i| if i == from { to } else { i }).collect();
    ids.dedup();
    db.execute("update meta set value=?2 where key=?1", [UNSURE, &unsure(turn.parse().ok(), &ids)]).map(|_| ()).map_err(err)
}

/// An encrypted file that the library doesn't know, and that went into the vault's folders from an ordinary one
/// after the library was backed up. Its entry is still where it was then, so it's that one, with its tags.
pub fn follow(lib: &Lib, blob: &str, was: &vault::Meta, now: &vault::Meta) -> Res<bool> {
    let (Some((dir, new)), Some((_, name))) = (db::halves(&now.path).filter(|h| mine(&h.0)), db::halves(&was.path)) else { return Ok(false) };
    let mut db = lib.db();
    let tx = db.transaction().map_err(err)?;
    let ids: Vec<i64> = {
        let sql = "select id from files where blob is null and size=?1 and abs(mtime-?2)<1000 and name=?3 collate nocase
            and not exists(select 1 from moving where file_id=files.id) and not exists(select 1 from vault_trash where file_id=files.id)
            and not exists(select 1 from files o where o.blob is not null and substr(o.blob,instr(o.blob,'/')+1)=?4 collate nocase)
            and not exists(select 1 from vault_trash o where substr(o.blob,instr(o.blob,'/')+1)=?4 collate nocase)
            and not exists(select 1 from moving o where substr(o.blob,instr(o.blob,'/')+1)=?4 collate nocase) order by missing,id";
        let mut st = tx.prepare(sql).map_err(err)?;
        let rows = st.query_map(params![was.size as i64, was.mtime, name, bare(blob)], |r| r.get(0)).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    for id in ids {
        let Some(f) = look_in(&tx, id, "1")? else { continue };
        let path = f.path();
        // One that's still there was only copied. If its drive is away, nobody knows.
        if f.pc || mine(&f.dir) || !away(&path) || !secure::reachable(&path) {
            continue;
        }
        let base = root(&tx)?;
        let to = db::ensure_folder(&tx, base, SAFE, &dir).map_err(err)?;
        entry_in(&tx, &One { name: new, ..f }, to, Some(blob))?;
        settle(&tx)?;
        tx.commit().map_err(err)?;
        return Ok(true);
    }
    Ok(false)
}

/// For a file that's being taken in again: where it is now, if the list says so. `pc`: it's in the folder from
/// the PC, whose vault is another one than the phone's.
pub fn home(list: Option<&Places>, name: &str, m: &vault::Meta, pc: bool) -> vault::Meta {
    let mut m = m.clone();
    let base = if pc { "<Vault>" } else { SAFE };
    let first = || db::in_safe(&m.path).then(|| m.path.trim_start_matches('/')["<Vault>".len()..].replace(if m.path.starts_with('/') { '/' } else { '\\' }, "/"));
    if let Some(p) = list.and_then(|l| l.files.get(&name.to_lowercase())).cloned().or_else(first) {
        (m.path, m.root) = (long(base, &p), base.into());
    }
    m
}

/// Makes the vault's folders as the list says, and puts the files that the library knows where they are now.
/// `pc`: the ones of a vault from the PC, which came to the phone without its library.
pub fn fill_in(lib: &Lib, list: &Places, pc: bool) -> Res<()> {
    let top = if pc { "<Vault>" } else { SAFE };
    if list.folders.is_empty() && list.files.is_empty() {
        return Ok(());
    }
    let mut db = lib.db();
    let tx = db.transaction().map_err(err)?;
    let base = if pc {
        tx.execute("insert or ignore into roots(path,guard) values(?1,2)", [top]).map_err(err)?;
        tx.query_row("select id from roots where path=?1", [top], |r| r.get(0)).map_err(err)?
    } else {
        root(&tx)?
    };
    // Without a PIN these show. Once there is one, they're hidden again.
    for h in &list.hidden {
        let at = long(top, h);
        if db::within(top, &at) {
            continue; // (the vault itself)
        }
        db::ensure_folder(&tx, base, top, &at).map_err(err)?;
        tx.execute("insert or ignore into roots(path,guard) values(?1,2)", [&at]).map_err(err)?;
        tx.execute("update roots set private=1 where path=?1", [&at]).map_err(err)?;
        if pc {
            tx.execute("update folders set root_id=(select id from roots where path=?1) where path=?1", [&at]).map_err(err)?;
        }
    }
    if pc {
        return tx.commit().map_err(err); // the others are made as files come
    }
    for f in &list.folders {
        db::ensure_folder(&tx, base, top, &long(top, f)).map_err(err)?;
    }
    settle(&tx)?;
    let secret: Vec<String> = {
        let mut st = tx.prepare("select path from roots where private=1 and path<>?1").map_err(err)?;
        let rows = st.query_map([SAFE], |r| r.get(0)).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    let hidden = |dir: &str| secret.iter().any(|r| db::within(dir, r));
    // Also the ones that were in an ordinary folder then, or deleted.
    let here: Vec<(i64, String, String, String, bool)> = {
        let mut st = tx
            .prepare(
                "select f.id,f.blob,d.path,f.name,0 from files f join folders d on d.id=f.folder_id where f.blob is not null
                 union all select f.id,t.blob,d.path,f.name,1 from vault_trash t join files f on f.id=t.file_id join folders d on d.id=f.folder_id where t.replaced=0 and f.blob is null and f.missing=1",
            )
            .map_err(err)?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    // What was on its way in then has arrived since. It's taken in again from where it is now.
    let moving = on_the_way(&tx)?;
    for blob in moving.iter().filter(|b| !db::from_pc(b) && list.files.contains_key(&bare(b).to_lowercase())) {
        tx.execute("delete from moving where blob=?1", [blob]).map_err(err)?;
    }
    let mut unseen = value(&tx, UNSEEN)?.map_or(Vec::new(), |t| numbers(&t));
    for (file, blob, dir, name, deleted) in here.into_iter().filter(|f| !db::from_pc(&f.1)) {
        let own = bare(&blob).to_lowercase();
        let Some((to, new)) = list.files.get(&own).and_then(|p| db::halves(&long(top, p))) else {
            // Deleted for good since then, maybe out of a hidden folder. (If something else is in its place, it was
            // edited, and that's still it.)
            let place = short(&at(&dir, &name));
            let gone = secure::gone(&tx, &blob);
            if mine(&dir) && !deleted && !list.files.values().any(|p| p.eq_ignore_ascii_case(&place)) && (gone || blob_path(&tx, &blob).is_none_or(|p| !p.is_file())) {
                let Some(f) = look_in(&tx, file, "1")? else { continue };
                let to = if hidden(&dir) { f.folder } else { out_of_sight(&tx, 0)?.unwrap_or(f.folder) };
                let name = free_name(&tx, to, &name, Some(file))?;
                tx.execute("update files set folder_id=?2,name=?3 where id=?1", params![file, to, name]).map_err(err)?;
                if gone {
                    tx.execute("update files set blob=null,original=1,missing=1 where id=?1", [file]).map_err(err)?;
                } else {
                    // Its drive is away, so that can't be seen yet.
                    unseen.push(file);
                }
            }
            continue;
        };
        // It was in the bin, and came back since then.
        let back = deleted && !list.bin.contains(&own);
        let stays = (&to, &new) == (&dir, &name) || (hidden(&dir) && !hidden(&to));
        if !mine(&to) || (stays && !back) {
            continue;
        }
        let Some(f) = look_in(&tx, file, "1")? else { continue };
        let folder = if stays { f.folder } else { db::ensure_folder(&tx, base, top, &to).map_err(err)? };
        // (If a file is where it was before it went into the vault, that's another one: it's found by itself.)
        let alive = back || !deleted;
        entry_in(&tx, &One { name: if stays { name } else { new }, ..f }, folder, Some(&blob).filter(|_| alive).map(String::as_str))?;
        if alive {
            tx.execute("delete from vault_trash where blob=?1", [&blob]).map_err(err)?;
        }
    }
    if !unseen.is_empty() {
        let t = unseen.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        tx.execute("insert or replace into meta values(?1,?2)", [UNSEEN, &t]).map_err(err)?;
    }
    // Something else has taken the place of these, and they're waiting to go. But they're in the vault, and not in its
    // bin: they're taken in again as files of their own (secure::adopt).
    let older: Vec<(String, String)> = {
        let mut st = tx.prepare("select t.blob,coalesce(d.path,'') from vault_trash t left join files f on f.id=t.file_id left join folders d on d.id=f.folder_id where t.replaced=1 or coalesce(f.missing,0)=0").map_err(err)?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    for (blob, _) in older.iter().filter(|o| !db::from_pc(&o.0) && list.files.contains_key(&bare(&o.0).to_lowercase()) && (!mine(&o.1) || !list.bin.contains(&bare(&o.0).to_lowercase()))) {
        tx.execute("delete from vault_trash where blob=?1", [blob]).map_err(err)?;
    }
    // What had another name then: nothing is in it, and the name may be one that nobody should see.
    let mut old: Vec<(i64, String)> = {
        let mut st = tx.prepare("select id,path from folders").map_err(err)?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    let known: HashSet<String> = list.folders.iter().map(|f| long(top, f).to_lowercase()).collect();
    old.retain(|d| mine(&d.1) && d.1 != SAFE && !known.contains(&d.1.to_lowercase()));
    old.sort_by_key(|d| std::cmp::Reverse(d.1.len()));
    for (id, _) in old {
        let any = "select exists(select 1 from files where folder_id=?1 and missing=0) or exists(select 1 from folders where parent_id=?1) or exists(select 1 from moving where folder_id=?1)";
        if tx.query_row(any, [id], |r| r.get(0)).map_err(err)? {
            continue;
        }
        // Deleted files still belong somewhere. Nobody knows whether the folder is a hidden one now, so if there are
        // any, they go into one.
        let up: i64 = out_of_sight(&tx, id)?
            .map_or_else(|| tx.query_row("select id from folders where path=?1", [SAFE], |r| r.get(0)).map_err(err), Ok)?;
        let left: Vec<(i64, String)> = {
            let mut st = tx.prepare("select id,name from files where folder_id=?1").map_err(err)?;
            let rows = st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
            rows.collect::<Result<_, _>>().map_err(err)?
        };
        for (f, name) in left {
            let name = free_name(&tx, up, &name, None)?;
            tx.execute("update files set folder_id=?2,name=?3 where id=?1", params![f, up, name]).map_err(err)?;
        }
        tx.execute("delete from folders where id=?1", [id]).map_err(err)?;
    }
    settle(&tx)?;
    tx.commit().map_err(err)
}

/* ---------- moving in ---------- */

/// What happens to the originals.
pub enum Originals<'a> {
    Stay,
    Delete,
    /// Puts them in the bin, and gives the ones that are in it.
    Bin(&'a dyn Fn(&[PathBuf], &[(u64, i64)]) -> Vec<PathBuf>),
}

struct One {
    id: i64,
    item: i64,
    folder: i64,
    dir: String,
    name: String,
    size: i64,
    mtime: i64,
    blob: Option<String>,
    original: bool,
    pc: bool,
}

impl One {
    fn path(&self) -> PathBuf {
        PathBuf::from(at(&self.dir, &self.name))
    }
}

const GONE: &str = "This file isn't there any more.";

/// What the library says about a file now. None if it's gone, or in a private folder that's locked.
fn one(lib: &Lib, file: i64) -> Res<Option<One>> {
    look(lib, file, &format!("f.missing=0 and ({} or r.private=0)", i32::from(library::open(lib))))
}

fn look(lib: &Lib, file: i64, also: &str) -> Res<Option<One>> {
    look_in(&lib.db(), file, also)
}
fn look_in(db: &Connection, file: i64, also: &str) -> Res<Option<One>> {
    let sql = format!(
        "select f.id,f.item_id,f.folder_id,d.path,f.name,f.size,f.mtime,f.blob,f.original,{} from files f join folders d on d.id=f.folder_id join roots r on r.id=d.root_id where f.id=?1 and {also}",
        db::pc_root("r")
    );
    let read = |r: &rusqlite::Row| {
        let blob: Option<String> = r.get(7)?;
        let pc = r.get::<_, bool>(9)? || blob.as_deref().is_some_and(db::from_pc);
        Ok(One { id: r.get(0)?, item: r.get(1)?, folder: r.get(2)?, dir: r.get(3)?, name: r.get(4)?, size: r.get(5)?, mtime: r.get(6)?, blob, original: r.get(8)?, pc })
    };
    db.query_row(&sql, [file], read).optional().map_err(err)
}

/// Files are being moved in, until this goes (`Lib::moving`).
struct Busy<'a>(&'a Lib);
impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.moving.store(false, Ordering::SeqCst);
    }
}

/// On its way: encrypted and compared, and its original goes next.
struct Ready {
    f: One,
    blob: String,
    /// The encrypted copy was made for this, just now.
    made: bool,
    was: (u64, i64),
}

/// Moves files into one of the vault's folders. Each is encrypted, and read back and compared with its
/// original, before anything happens to that.
pub fn put_in(lib: &Lib, ids: &[i64], to: Option<i64>, originals: &Originals, go: &Go) -> Res<Sum> {
    let keys = lib.keys().ok_or("Encryption isn't on.")?;
    secure::sure_keys(lib)?;
    let (vault_id, dir) = secure::vault_dir(lib)?;
    recover(lib)?;
    if lib.moving.swap(true, Ordering::SeqCst) {
        return Err(secure::BUSY.into());
    }
    let busy = Busy(lib);
    // (From here on no folder is taken away.)
    let to = folder(lib, to)?;
    let mut seen = HashSet::new();
    let ids: Vec<i64> = ids.iter().copied().filter(|i| seen.insert(*i)).collect();
    let mut all = 0;
    for id in &ids {
        all += one(lib, *id)?.map_or(0, |f| f.size.max(0) as u64);
    }
    let mut sum = Sum::default();
    let mut ready: Vec<Ready> = Vec::new();
    let mut bytes = 0u64;
    let mut gone = None;
    for (n, id) in ids.iter().enumerate() {
        if (go.stop)() {
            sum.stopped = true;
            break;
        }
        let Some(f) = one(lib, *id)? else { continue };
        let before = bytes;
        bytes += f.size.max(0) as u64;
        if f.pc {
            sum.sorry(secure::READ_ONLY.into());
            continue;
        }
        // Only its place changes: nothing but Hizou has it already.
        if f.blob.is_some() && !f.original {
            if f.folder != to.id {
                settle_in(lib, &f, &to, None)?;
            }
            sum.add(f.size);
            continue;
        }
        let path = f.path();
        let Some(was) = stamp(&path).filter(|s| path.is_file() && s.0 as i64 == f.size && !scan::touched(s.1, f.mtime)) else {
            sum.sorry(format!("{} has changed or isn't there. Let Hizou look again first.", path.display()));
            continue;
        };
        let tell = |part: u64| {
            (go.say)("Moving into the vault", [n as u64, ids.len() as u64, before + part, all]);
            !(go.stop)()
        };
        let size = f.size as u64;
        let stay = matches!(originals, Originals::Stay);
        let (blob, made) = match f.blob.clone().filter(|_| !stay) {
            Some(b) => (b, false),
            None => {
                if secure::free(&dir).is_some_and(|n| n < size + secure::SPARE) {
                    sum.full = true;
                    break;
                }
                let mut noted = None;
                let sealed = vault::seal_told(&keys, &path, Path::new(&at(&to.path, &f.name)), SAFE, &dir, &mut |n| tell(n / 3), &mut |name| {
                    let blob = format!("{vault_id}/{name}");
                    note(lib, &blob, &f, &to, was, true)?;
                    noted = Some(blob);
                    Ok(())
                });
                match sealed {
                    Ok((name, _)) => (format!("{vault_id}/{name}"), true),
                    Err(e) => {
                        if let Some(b) = noted {
                            take_back(lib, &b, &path)?;
                        }
                        if e == STOPPED {
                            sum.stopped = true;
                            break;
                        }
                        // The drive has gone: the rest would all fail the same way.
                        if !dir.is_dir() {
                            gone = Some(e);
                            break;
                        }
                        sum.sorry(e);
                        continue;
                    }
                }
            }
        };
        if let Err(e) = same(lib, &keys, &blob, &path, &mut |n| tell(size / 3 + n / 3)) {
            if made {
                take_back(lib, &blob, &path)?;
            }
            if e == STOPPED {
                sum.stopped = true;
                break;
            }
            sum.sorry(e);
            continue;
        }
        if stay {
            match copied(lib, &f, &to, &blob) {
                Ok(()) => {
                    sum.add(f.size);
                    lib.set_meta("vault_newer", Some("1"))?; // than the backup
                }
                Err(e) => {
                    take_back(lib, &blob, &path)?;
                    sum.sorry(e);
                }
            }
            continue;
        }
        if !made {
            note(lib, &blob, &f, &to, was, false)?;
        }
        ready.push(Ready { f, blob, made, was });
        if ready.len() >= 25 || ready.iter().map(|r| r.was.0).sum::<u64>() > 2 << 30 {
            finish(lib, &keys, &mut ready, &to, originals, &mut sum)?;
        }
    }
    // Also when it was stopped: these are encrypted and compared, and only their originals are still to go.
    finish(lib, &keys, &mut ready, &to, originals, &mut sum)?;
    drop(busy);
    // What couldn't be settled, because its original went away by itself.
    recover(lib)?;
    scan::use_copies(&lib.db(), &[])?;
    keep(lib);
    gone.map_or(Ok(sum), Err)
}

/// Writes down what's about to happen, before it does.
fn note(lib: &Lib, blob: &str, f: &One, to: &Folder, was: (u64, i64), made: bool) -> Res<()> {
    let sql = "insert or replace into moving select ?1,?2,?3,?4,?5,?6,?7,?8 where exists(select 1 from folders where id=?3)";
    let there = lib.db().execute(sql, params![blob, f.id, to.id, f.name, f.path().to_string_lossy(), was.0 as i64, was.1, made]).map_err(err)?;
    if there == 1 { Ok(()) } else { Err("That folder isn't in the vault any more.".into()) }
}

/// Is the encrypted file whole, and exactly what's at `path`?
fn same(lib: &Lib, keys: &Keys, blob: &str, path: &Path, go: &mut dyn FnMut(u64) -> bool) -> Res<()> {
    let sealed = blob_path(&lib.db(), blob).ok_or_else(|| format!("The encrypted copy of {} is missing.", path.display()))?;
    let meta = vault::check(keys, &sealed, go)?;
    let mut held = vault::open_held(path).map_err(|e| format!("Couldn't read {}: {e}", path.display()))?;
    let now = vault::sha256(&mut held, &mut |n| go(meta.size + n))?;
    if now == meta.sha256 { Ok(()) } else { Err(format!("{} isn't the same as its encrypted copy, so it was kept.", path.display())) }
}

/// The originals of these go now, and their entries move into the vault.
fn finish(lib: &Lib, keys: &Keys, ready: &mut Vec<Ready>, to: &Folder, originals: &Originals, sum: &mut Sum) -> Res<()> {
    if ready.is_empty() {
        return Ok(());
    }
    // If an older library is ever put back, that's how it knows where they went, and that they're hidden.
    if !kept(lib) {
        let why = if waits(&lib.db())? { "It still waits for the list of a vault folder: Hizou's settings say which." } else { "Is another program using the vault folder?" };
        for r in ready.drain(..) {
            undo(lib, &r)?;
            sum.sorry(format!("Hizou can't write down where {} goes, so it stays where it is. {why}", r.f.name));
        }
        return Ok(());
    }
    // Nothing else touches the folders from the last look to the end.
    let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
    // Android takes its time to look at files it doesn't know yet. That comes before the last check.
    #[cfg(mobile)]
    if matches!(originals, Originals::Bin(_)) {
        crate::phone::own::known(&ready.iter().map(|r| r.f.path()).collect::<Vec<_>>());
    }
    let mut sure = Vec::new();
    for r in ready.drain(..) {
        let path = r.f.path();
        let still = one(lib, r.f.id)?.is_some_and(|n| n.path() == path && n.original && n.blob == r.f.blob);
        let there = blob_path(&lib.db(), &r.blob).is_some_and(|p| vault::Sealed::open(keys, &p).is_ok());
        if still && there && stamp(&path) == Some(r.was) {
            sure.push(r);
        } else if still && there && away(&path) && secure::reachable(&path) {
            // It went by itself just now. This is the only one left, then, and where it was meant to go.
            settle_in(lib, &r.f, to, Some(&r.blob))?;
            sum.add(r.f.size);
        } else {
            undo(lib, &r)?;
            sum.sorry(format!("{} changed just now, so it was kept.", path.display()));
        }
    }
    let paths: Vec<PathBuf> = sure.iter().map(|r| r.f.path()).collect();
    let kept = match originals {
        Originals::Bin(put) => put(&paths, &sure.iter().map(|r| r.was).collect::<Vec<_>>()),
        Originals::Delete => {
            paths.iter().for_each(|p| drop(std::fs::remove_file(p)));
            paths.clone()
        }
        Originals::Stay => Vec::new(),
    };
    for r in sure {
        let path = r.f.path();
        if path.exists() {
            undo(lib, &r)?;
            sum.sorry(format!("{} didn't delete {}, so it stays where it is.", if cfg!(mobile) { "Android" } else { "Windows" }, path.display()));
        } else if !secure::reachable(&path) {
            // Nobody can say now. It's written down, and looked at again the next time.
            sum.sorry(format!("{} can't be reached any more.", path.display()));
        } else {
            settle_in(lib, &r.f, to, Some(&r.blob))?;
            if kept.contains(&path) {
                sum.add(r.f.size);
            } else {
                sum.sorry(format!("{} is in the vault, but the bin doesn't have its original.", r.f.name));
            }
        }
    }
    lib.set_meta("vault_newer", Some("1"))
}

/// The entry goes into its new folder, with its tags and counts. `blob`: its original is gone just now.
fn settle_in(lib: &Lib, f: &One, to: &Folder, blob: Option<&str>) -> Res<()> {
    let mut db = lib.db();
    let tx = db.transaction().map_err(err)?;
    entry_in(&tx, f, to.id, blob)?;
    tx.commit().map_err(err)
}

fn entry_in(tx: &Connection, f: &One, to: i64, blob: Option<&str>) -> Res<()> {
    let name = free_name(tx, to, &f.name, Some(f.id))?;
    if !mine(&f.dir) {
        tx.execute("insert or replace into came values(?1,?2,?3,?4)", params![f.id, f.dir, f.size as i64, f.mtime]).map_err(err)?;
        // Another copy of the same file, in an ordinary folder, is a file of its own from here on. Otherwise
        // hiding this one would hide both.
        if tx.query_row("select exists(select 1 from files where item_id=?1 and id<>?2)", [f.item, f.id], |r| r.get(0)).map_err(err)? {
            crate::edit::on_its_own(tx, f.id, f.item)?;
        }
        tx.execute("update files set oshash=null,md5=null where id=?1", [f.id]).map_err(err)?;
    }
    if let Some(b) = blob {
        tx.execute("update files set blob=?2,original=0,missing=0 where id=?1", params![f.id, b]).map_err(err)?;
        tx.execute("delete from moving where blob=?1", [b]).map_err(err)?;
    }
    tx.execute("update files set folder_id=?2,name=?3 where id=?1", params![f.id, to, name]).map_err(err)?;
    // A cover that couldn't be made because the original was on its way: it's made from the encrypted one.
    tx.execute("update items set media=media&~?2 where media&1=0 and id=(select item_id from files where id=?1)", params![f.id, TRIED]).map(|_| ()).map_err(err)
}

/// A copy in the vault, with the original still where it was: an entry of its own, with the same tags.
fn copied(lib: &Lib, f: &One, to: &Folder, blob: &str) -> Res<()> {
    let mut db = lib.db();
    let tx = db.transaction().map_err(err)?;
    let name = free_name(&tx, to.id, &f.name, None)?;
    tx.execute(
        "insert into files(item_id,main,folder_id,name,size,mtime,btime,added,w,h,dur,fps,bitrate,format,vcodec,acodec,blob,original)
         select item_id,0,?2,?3,size,mtime,btime,?4,w,h,dur,fps,bitrate,format,vcodec,acodec,?5,0 from files where id=?1",
        params![f.id, to.id, name, now(), blob],
    )
    .map_err(err)?;
    let id = tx.last_insert_rowid();
    crate::edit::on_its_own(&tx, id, f.item)?;
    tx.execute("insert or replace into came values(?1,?2,?3,?4)", params![id, f.dir, f.size as i64, f.mtime]).map_err(err)?;
    tx.execute("delete from moving where blob=?1", [blob]).map_err(err)?;
    tx.commit().map_err(err)
}

/// The original is still there, so its way into the vault ends here.
fn undo(lib: &Lib, r: &Ready) -> Res<()> {
    if r.made { take_back(lib, &r.blob, &r.f.path()) } else { forget(lib, &r.blob) }
}

/// There's certainly no file any more.
fn away(path: &Path) -> bool {
    path.symlink_metadata().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

/// Takes away an encrypted file that was made for nothing, if there's an original at all. Without one that can
/// be opened it may be all that's left: it stays written down, and `recover` sees what becomes of it.
fn take_back(lib: &Lib, blob: &str, original: &Path) -> Res<()> {
    match vault::open_held(original) {
        // (Held meanwhile.)
        Ok(_held) => drop_made(lib, blob),
        Err(_) => Ok(()),
    }
}

fn forget(lib: &Lib, blob: &str) -> Res<()> {
    lib.db().execute("delete from moving where blob=?1", [blob]).map(|_| ()).map_err(err)
}

/// Takes away an encrypted file that was made for nothing. Only ever one that's written down as that, and that
/// nothing in the library needs.
fn drop_made(lib: &Lib, blob: &str) -> Res<()> {
    {
        let db = lib.db();
        let ours: bool = db.query_row("select exists(select 1 from moving where blob=?1 and made=1) and not exists(select 1 from vault_trash where blob=?1)", [blob], |r| r.get(0)).map_err(err)?;
        if ours && !secure::in_use(&db, blob)? {
            if let Some(p) = blob_path(&db, blob) {
                if std::fs::remove_file(&p).is_err() && p.exists() {
                    return Ok(()); // the next time
                }
            }
        }
    }
    forget(lib, blob)
}

/// Files that are on their way into the vault can't be deleted or moved meanwhile.
#[cfg_attr(mobile, allow(dead_code))]
pub fn at_rest(lib: &Lib, files: &[i64]) -> Res<()> {
    let db = lib.db();
    let mut st = db.prepare("select exists(select 1 from moving where file_id=?1)").map_err(err)?;
    for f in files {
        if lib.moving.load(Ordering::SeqCst) && st.query_row([f], |r| r.get(0)).map_err(err)? {
            return Err(secure::BUSY.into());
        }
    }
    Ok(())
}

/// A file that's in one of the vault's folders again: it says itself where it was first.
pub fn came_from(db: &Connection, blob: &str, was: &vault::Meta) -> Res<()> {
    let Some((dir, _)) = db::halves(&was.path).filter(|h| !db::in_safe(&h.0)) else { return Ok(()) };
    let sql = "insert or ignore into came select f.id,?2,?3,?4 from files f join folders d on d.id=f.folder_id join roots r on r.id=d.root_id where f.blob=?1 and ";
    db.execute(&(sql.to_string() + &db::safe_root("r")), params![blob, dir, was.size as i64, was.mtime]).map(|_| ()).map_err(err)
}

/// The encrypted files that are on their way. They're no news to the library.
pub fn on_the_way(db: &Connection) -> Res<Vec<String>> {
    let mut st = db.prepare("select blob from moving").map_err(err)?;
    let rows = st.query_map([], |r| r.get(0)).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// Files that were on their way into the vault when Hizou was cut off. If the original is still there, it
/// stays, and the copy made for it goes. If it's gone, the encrypted one is the file now.
pub fn recover(lib: &Lib) -> Res<()> {
    if lib.moving.load(Ordering::SeqCst) {
        return Ok(());
    }
    let Some(keys) = lib.keys() else { return Ok(()) };
    // Since the library was backed up, what was on its way may have arrived. The list says so, and until it was
    // read, nobody knows.
    restored(lib)?;
    if waits(&lib.db())? {
        return Ok(());
    }
    type Left = (String, i64, i64, String, bool);
    let left: Vec<Left> = {
        let db = lib.db();
        let mut st = db.prepare("select blob,file_id,folder_id,path,made from moving").map_err(err)?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    for (blob, file, to, path, made) in left {
        let path = PathBuf::from(path);
        let Some(sealed) = blob_path(&lib.db(), &blob) else {
            forget(lib, &blob)?;
            continue;
        };
        // Its drive or card is away. Nothing can be said until it's back.
        if !sealed.ancestors().nth(3).is_some_and(|d| d.join("files").is_dir()) || !secure::reachable(&path) {
            continue;
        }
        let meta = vault::Sealed::open(&keys, &sealed).ok().map(|s| s.meta);
        if path.is_file() {
            // Somebody has it open. Only when it can be read is it clear what it is.
            let Some(sha) = vault::open_held(&path).ok().and_then(|mut f| vault::sha256(&mut f, &mut |_| true).ok()) else { continue };
            // One that can't be opened is no good to anybody, with the original here.
            if made && meta.as_ref().is_none_or(|m| m.sha256 == sha) {
                drop_made(lib, &blob)?;
            } else {
                // Another file has that name now: the encrypted one is taken in as a file of its own (adopt).
                forget(lib, &blob)?;
            }
            continue;
        }
        // The original is gone, so this is the file now. If the library doesn't know it as it was any more,
        // it's taken in like any other that it doesn't know.
        let f = look(lib, file, "1")?.filter(|f| f.path() == path && f.original && (f.blob.is_none() || f.blob.as_deref() == Some(&blob)));
        match f.filter(|_| meta.is_some()) {
            Some(f) => {
                let mut db = lib.db();
                let tx = db.transaction().map_err(err)?;
                root(&tx)?;
                let to = tx.query_row("select id from folders where id=?1 or path=?2 order by id<>?1 limit 1", params![to, SAFE], |r| r.get(0)).map_err(err)?;
                entry_in(&tx, &f, to, Some(&blob))?;
                tx.commit().map_err(err)?;
            }
            None => forget(lib, &blob)?,
        }
    }
    Ok(())
}

/* ---------- taking out ---------- */

fn checkpoint(elapsed: std::time::Duration, write: impl FnOnce()) -> bool {
    if elapsed.as_secs() < 5 { return false; }
    write();
    true
}

/// Takes files out of the vault's folders again: into `to`, a folder that's in the library, or each into the
/// one it came from. The encrypted copy goes once the ordinary file is written and was read back.
pub fn put_out(lib: &Lib, ids: &[i64], to: Option<&str>, go: &Go) -> Res<Sum> {
    let keys = lib.keys().ok_or("Encryption isn't on.")?;
    let mut sum = Sum::default();
    let mut seen = HashSet::new();
    let mut todo = Vec::new();
    for id in ids.iter().filter(|i| seen.insert(**i)) {
        match one(lib, *id)? {
            Some(f) if f.pc => sum.sorry(secure::READ_ONLY.into()),
            Some(f) if mine(&f.dir) && f.blob.is_some() => todo.push(f),
            Some(f) => sum.sorry(format!("{} isn't in one of the vault's folders.", f.name)),
            None => {}
        }
    }
    let all = todo.iter().map(|f| f.size.max(0) as u64).sum();
    let mut bytes = 0u64;
    let mut told = std::time::Instant::now();
    for (n, f) in todo.iter().enumerate() {
        if (go.stop)() {
            sum.stopped = true;
            break;
        }
        let before = bytes;
        bytes += f.size.max(0) as u64;
        let mut tell = |part: u64| {
            (go.say)("Taking out of the vault", [n as u64, todo.len() as u64, before + part, all]);
            !(go.stop)()
        };
        let from = match to {
            Some(t) => Some(t.to_string()),
            None => lib.db().query_row("select dir from came where file_id=?1", [f.id], |r| r.get(0)).optional().map_err(err)?,
        };
        let Some(dir) = from else {
            sum.sorry(format!("Hizou doesn't know any more where {} came from. Choose a folder for it.", f.name));
            continue;
        };
        match out(lib, &keys, f, &dir, &mut tell) {
            Ok(true) => {
                sum.add(f.size);
                // Cut off later, the lists already know of these.
                if checkpoint(told.elapsed(), || keep(lib)) {
                    told = std::time::Instant::now();
                }
            }
            Ok(false) => {
                sum.full = true;
                break;
            }
            Err(e) if e == STOPPED => {
                sum.stopped = true;
                break;
            }
            Err(e) => sum.sorry(if e.contains(&f.name) { e } else { format!("{}: {e}", f.name) }),
        }
    }
    scan::use_copies(&lib.db(), &[])?;
    keep(lib);
    Ok(sum)
}

const LEAVING: &str = "leaving";
/// What's about to be an ordinary file again, written down right before it gets its name.
#[derive(serde::Serialize, serde::Deserialize)]
struct Leaving {
    file: i64,
    blob: String,
    folder: i64,
    name: String,
    path: String,
    size: i64,
    mtime: i64,
}

/// The library hears that the ordinary file is there.
fn came_out(db: &mut Connection, n: &Leaving, target: &Path) -> Res<()> {
    let m = target.metadata().map_err(|e| format!("Couldn't read {}: {e}", target.display()))?;
    let tx = db.transaction().map_err(err)?;
    // The encrypted one goes right after this, or else the next time (empty_trash).
    tx.execute("insert or ignore into vault_trash values(?1,?2,0,1)", params![n.blob, n.file]).map_err(err)?;
    tx.execute(
        "update files set blob=null,original=1,missing=0,folder_id=?2,name=?3,size=?4,mtime=?5,btime=?6 where id=?1",
        params![n.file, n.folder, n.name, n.size, crate::edit::ms(m.modified()), crate::edit::created(&m)],
    )
    .map_err(err)?;
    tx.execute("delete from came where file_id=?1", [n.file]).map_err(err)?;
    tx.execute("delete from meta where key=?1", [LEAVING]).map_err(err)?;
    tx.commit().map_err(err)
}

/// A file that had just come out when Hizou was cut off: the library hears of it now. Only if it's exactly
/// the one that was written, and nothing else has been done with either of them. Otherwise both stay.
pub fn finish_out(lib: &Lib) -> Res<()> {
    // One is being taken out right now.
    let _turn = match lib.files.try_lock() {
        Ok(t) => t,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return Ok(()),
    };
    let Some(n) = lib.meta(LEAVING) else { return Ok(()) };
    let Ok(n) = serde_json::from_str::<Leaving>(&n) else { return lib.set_meta(LEAVING, None) };
    let path = PathBuf::from(&n.path);
    if !secure::reachable(&path) {
        return Ok(()); // when its drive is back
    }
    let same = path.metadata().is_ok_and(|m| m.is_file() && m.len() as i64 == n.size && crate::edit::ms(m.modified()) == n.mtime);
    let mut db = lib.db();
    let waits: bool = db
        .query_row(
            "select exists(select 1 from files where id=?1 and blob=?2 and original=0) and exists(select 1 from folders where id=?3) and not exists(select 1 from files where folder_id=?3 and name=?4)",
            params![n.file, n.blob, n.folder, n.name],
            |r| r.get(0),
        )
        .map_err(err)?;
    if same && waits {
        return came_out(&mut db, &n, &path);
    }
    db.execute("delete from meta where key=?1", [LEAVING]).map(|_| ()).map_err(err)
}

/// False if there's no room.
fn out(lib: &Lib, keys: &Keys, f: &One, dir: &str, go: &mut dyn FnMut(u64) -> bool) -> Res<bool> {
    let dir = if dir.len() > 3 { dir.trim_end_matches(db::separator(dir)) } else { dir };
    if dir.split(['/', '\\']).any(|p| p == "..") {
        return Err("Choose another folder.".into());
    }
    let (root, root_path) = {
        let db = lib.db();
        let sql = format!("select r.id,r.path,r.guard,r.private,r.videos,r.images from roots r where (r.videos or r.images) and not {} and not {}", db::pc_root("r"), db::safe_root("r"));
        let mut st = db.prepare(&sql).map_err(err)?;
        let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, bool>(3)?, r.get::<_, bool>(4)?, r.get::<_, bool>(5)?))).map_err(err)?;
        let all: Vec<_> = rows.collect::<Result<_, _>>().map_err(err)?;
        let r = all.into_iter().find(|r| db::within(dir, &r.1) && (!r.3 || library::open(lib))).ok_or_else(|| format!("{dir} isn't in your library. Choose a folder that is, or use \"Save a copy\"."))?;
        if r.2 == secure::ONLY {
            return Err(format!("What's in {} is only kept in Hizou too. Choose another folder.", r.1));
        }
        // It would be out of the library with it.
        let video = scan::kind_of(&f.name) == Some(db::VIDEO);
        if !(if video { r.4 } else { r.5 }) {
            let (root, name) = (r.1, &f.name);
            return Err(if video {
                format!("Your library only shows pictures from {root}, so {name} would be gone from it. Choose another folder.")
            } else {
                format!("Your library only shows videos from {root}, so {name} would be gone from it. Choose another folder.")
            });
        }
        (r.0, r.1)
    };
    let blob = f.blob.clone().ok_or(GONE)?;
    let sealed = blob_path(&lib.db(), &blob).ok_or("The encrypted copy is missing.")?;
    let first = PathBuf::from(at(dir, &f.name));
    if !secure::reachable(&first) {
        return Err(format!("{dir} can't be reached right now."));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't create {dir}: {e}"))?;
    if secure::free(Path::new(dir)).is_some_and(|n| n < f.size as u64 + secure::SPARE) {
        return Ok(false);
    }
    // Made whole under a name of its own first, and read back.
    let tmp = vault::unfinished(&first)?;
    lib.set_meta("exporting", Some(dir))?;
    let meta = vault::unseal_file(keys, &sealed, &tmp, go)?;
    let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
    let written = (|| {
        if one(lib, f.id)?.is_none_or(|n| n.blob.as_deref() != Some(&blob) || n.path() != f.path()) {
            return Err(format!("{} changed just now. Try it again.", f.name));
        }
        let db = lib.db();
        let folder = db::ensure_folder(&db, root, &root_path, dir).map_err(err)?;
        let taken: bool = db.query_row("select exists(select 1 from files where folder_id=?1 and name=?2)", params![folder, f.name], |r| r.get(0)).map_err(err)?;
        // Nothing is ever overwritten.
        let name = if taken || first.exists() { scan::another_name(&db, folder, dir, &f.name)? } else { f.name.clone() };
        let target = PathBuf::from(at(dir, &name));
        let m = tmp.metadata().map_err(|e| format!("Couldn't read {}: {e}", tmp.display()))?;
        // Cut off right after this, the next start finishes it (finish_out), and the file isn't there twice.
        let note = Leaving { file: f.id, blob: blob.clone(), folder, name: name.clone(), path: target.to_string_lossy().into_owned(), size: meta.size as i64, mtime: crate::edit::ms(m.modified()) };
        db.execute("insert or replace into meta values(?1,?2)", params![LEAVING, serde_json::to_string(&note).map_err(|e| e.to_string())?]).map_err(err)?;
        vault::move_new(&tmp, &target).map_err(|e| format!("Couldn't write {}: {e}", target.display()))?;
        Ok((note, target))
    })();
    let (note, target) = match written {
        Ok(w) => w,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
    };
    #[cfg(test)]
    assert!(!tests::OUT_ONLY.take(), "the power goes");
    let mut db = lib.db();
    came_out(&mut db, &note, &target)?;
    if !secure::in_use(&db, &blob)? && std::fs::remove_file(sealed).is_ok() {
        went(&db, std::slice::from_ref(&blob))?;
        db.execute("delete from vault_trash where blob=?1", [&blob]).map_err(err)?;
    }
    #[cfg(mobile)]
    crate::phone::own::written(Some(&target), false);
    Ok(true)
}

/* ---------- what the page asks for ---------- */

/// `keep`: the originals stay. `for_good`: they're deleted and not put in the bin, so the password is asked for.
#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
pub fn safe_in(app: AppHandle, window: tauri::WebviewWindow, lib: State<Lib>, files: Vec<i64>, to: Option<i64>, keep: bool, for_good: bool, password: Option<String>) -> Res<()> {
    if for_good && !keep {
        crate::gate::check(&lib, &password.unwrap_or_default())?;
    }
    secure::vault_dir(&lib)?;
    folder(&lib, to)?;
    #[cfg(desktop)]
    let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    #[cfg(mobile)]
    drop(window);
    secure::start(&app, if keep { "copy" } else { "in" }, move |lib, go| {
        #[cfg(desktop)]
        let bin = |paths: &[PathBuf], _: &[(u64, i64)]| {
            crate::files::to_bin(owner, paths);
            paths.iter().filter(|p| !p.exists()).cloned().collect()
        };
        #[cfg(mobile)]
        let bin = |paths: &[PathBuf], was: &[(u64, i64)]| crate::phone::own::put_in_bin(lib, paths, was);
        put_in(lib, &files, to, &if keep { Originals::Stay } else if for_good { Originals::Delete } else { Originals::Bin(&bin) }, go)
    })
}

#[tauri::command(async)]
pub fn safe_out(app: AppHandle, files: Vec<i64>, to: Option<String>) -> Res<()> {
    secure::start(&app, "out", move |lib, go| put_out(lib, &files, to.as_deref(), go).map(|s| Sum { into: to.clone(), ..s }))
}

/// The vault folder isn't waited for any longer, and what's left of its list counts.
#[tauri::command(async)]
pub fn safe_go_on(lib: State<Lib>, id: i64) -> Res<()> {
    if secure::running() {
        return Err(secure::BUSY.into());
    }
    let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
    go_on(&lib, id)?;
    secure::adopt(&lib).map(|_| ())
}

#[tauri::command(async)]
pub fn safe_make(lib: State<Lib>, up: Option<i64>, name: String) -> Res<i64> {
    make(&lib, up, &name)
}

#[tauri::command(async)]
pub fn safe_change(lib: State<Lib>, id: i64, name: Option<String>, into: Option<i64>) -> Res<()> {
    change(&lib, id, name.as_deref(), into)
}

#[tauri::command(async)]
pub fn safe_remove(lib: State<Lib>, id: i64) -> Res<()> {
    remove(&lib, id)
}

#[tauri::command(async)]
pub fn safe_hide(lib: State<Lib>, id: i64, on: bool) -> Res<()> {
    hide(&lib, id, on)
}

#[tauri::command(async)]
pub fn safe_rename(lib: State<Lib>, file: i64, name: String) -> Res<()> {
    rename(&lib, file, &name)
}

#[cfg(test)]
#[path = "safe_test.rs"]
pub mod tests;
