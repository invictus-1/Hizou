//! What the UI reads and changes. The whole library goes over in one compact list at startup; the
//! UI sorts and filters it in memory, so nothing it does waits on the database.
//!
//! While locked, private folders are left out here, at the source: their files, folders, tags,
//! plays and stats never reach the UI.

use crate::db::{err, now, within, Lib, SRC_HIZOU};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, Manager, State};

pub type Res<T> = Result<T, String>;

const ROW: &str = "select f.id,f.item_id,i.kind,f.main,f.folder_id,f.name,i.title,f.size,f.mtime,coalesce(f.btime,f.mtime),f.added,f.missing,f.w,f.h,f.dur,
  coalesce(p.n,0),p.last,coalesce(o.n,0),i.favorite,i.resume,i.watched,i.media,a.real,case when f.blob is null then 0 when f.original=1 then 1 else 2 end
  from files f join items i on i.id=f.item_id join folders d on d.id=f.folder_id join roots r on r.id=d.root_id
  left join (select item_id,count(*) n,max(at) last from plays group by item_id) p on p.item_id=i.id
  left join (select item_id,count(*) n from os group by item_id) o on o.item_id=i.id
  left join auto.found a on a.item_id=i.id";

/// The order here is the order `rowOf` in src/api.ts reads them in.
fn row(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    let int = |i| r.get::<_, Option<i64>>(i);
    Ok(json!([
        int(0)?, int(1)?, int(2)?, int(3)?, int(4)?, r.get::<_, String>(5)?, r.get::<_, Option<String>>(6)?, int(7)?, int(8)?, int(9)?, int(10)?, int(11)?,
        int(12)?, int(13)?, r.get::<_, Option<f64>>(14)?, int(15)?, int(16)?, int(17)?, int(18)?, r.get::<_, f64>(19)?, r.get::<_, f64>(20)?, int(21)?, int(22)?, int(23)?
    ]))
}

pub fn list(db: &Connection, sql: &str, args: impl rusqlite::Params, f: impl FnMut(&rusqlite::Row) -> rusqlite::Result<Value>) -> Res<Vec<Value>> {
    let mut st = db.prepare(sql).map_err(err)?;
    let rows = st.query_map(args, f).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

pub fn open(lib: &Lib) -> bool {
    lib.unlocked.load(Ordering::Relaxed)
}

/// "1": screenshots are allowed. Nothing: they aren't.
#[cfg_attr(desktop, allow(dead_code))]
pub const SHOTS: &str = "phone_shots";

/// May screenshots and recordings show what Hizou shows right now? Only if somebody allowed it, past the password,
/// and while the private folders are out of sight. (phone/shade.rs)
#[cfg_attr(desktop, allow(dead_code))]
pub fn may_be_seen(lib: &Lib) -> bool {
    !lib.waiting() && !lib.gate_shut() && !(lib.has_pin.load(Ordering::SeqCst) && lib.unlocked.load(Ordering::SeqCst)) && lib.meta(SHOTS).as_deref() == Some("1")
}

/// `item_id in (...)` for items that may be shown right now.
pub fn visible(open: bool) -> &'static str {
    if open {
        "(select id from items)"
    } else {
        "(select f.item_id from files f join folders d on d.id=f.folder_id join roots r on r.id=d.root_id group by f.item_id having max(r.private)=0)"
    }
}

/// Adds each row's place when sorted by name, so the UI never has to compare 200,000 names.
pub fn in_order(mut rows: Vec<Value>) -> Vec<Value> {
    use rayon::prelude::*;
    let mut names: Vec<(Vec<u16>, usize)> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let file = r[5].as_str().unwrap_or("");
            let name = r[6].as_str().unwrap_or_else(|| file.rsplit_once('.').map_or(file, |x| x.0));
            (name.encode_utf16().chain([0]).collect(), i)
        })
        .collect();
    names.par_sort_by(|a, b| crate::win::explorer_order(&a.0, &b.0).then(a.1.cmp(&b.1)));
    for (at, (_, i)) in names.iter().enumerate() {
        if let Some(r) = rows[*i].as_array_mut() {
            r.push(at.into());
        }
    }
    rows
}

#[tauri::command(async)]
pub fn library(lib: State<Lib>) -> Res<tauri::ipc::Response> {
    loop {
        let all = open(&lib);
        let mut v = everything(&lib, all)?;
        // After letting go of the database: this is the slow part.
        v["rows"] = match v["rows"].take() {
            Value::Array(rows) => in_order(rows).into(),
            none => none,
        };
        // Locked in the meantime (F9): this has private folders in it.
        if open(&lib) == all {
            return Ok(tauri::ipc::Response::new(v.to_string()));
        }
    }
}

pub fn everything(lib: &Lib, all: bool) -> Res<Value> {
    let see = visible(all);
    let stash = lib.meta("stash_dir");
    let db = lib.db();
    Ok(json!({
        "locked": !all,
        "hasPin": lib.has_pin.load(Ordering::Relaxed),
        "ffmpeg": crate::media::tool("ffmpeg").is_some() && crate::media::tool("ffprobe").is_some(),
        "hasGate": lib.has_gate.load(Ordering::Relaxed),
        "sealed": lib.sealed.load(Ordering::Relaxed),
        "stashDir": stash,
        "roots": list(&db, "select id,path,private,videos,images from roots where (?1 or private=0) and (videos or images) order by path", [all], |r| {
            Ok(json!({ "id": r.get::<_, i64>(0)?, "path": r.get::<_, String>(1)?, "private": r.get::<_, bool>(2)?, "videos": r.get::<_, bool>(3)?, "images": r.get::<_, bool>(4)? }))
        })?,
        "folders": list(&db, "select d.id,d.root_id,d.parent_id,d.name,d.path from folders d join roots r on r.id=d.root_id where (?1 or r.private=0) and (r.videos or r.images)", [all], |r| {
            Ok(json!([r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<i64>>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?]))
        })?,
        "rows": list(&db, &format!("{ROW} where (?1 or r.private=0) and (r.videos or r.images) and f.item_id in {see}"), [all], row)?,
        "collections": list(&db, &format!("select c.id,c.name from collections c where exists(select 1 from collection_items ci where ci.collection_id=c.id and ci.item_id in {see}) order by c.name"), [], |r| {
            Ok(json!({ "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)? }))
        })?,
        "smart": list(&db, "select id,name,rule from smart where ?1 or private=0 order by name collate nocase", [all], |r| {
            Ok(json!({ "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "rule": r.get::<_, String>(2)? }))
        })?,
        "collectionItems": list(&db, &format!("select collection_id,item_id from collection_items where item_id in {see} order by collection_id,pos,item_id"), [], |r| {
            Ok(json!([r.get::<_, i64>(0)?, r.get::<_, i64>(1)?]))
        })?,
    }))
}

/// Tells the UI that an item's plays, O-count, resume point or favourite changed.
pub fn changed(app: &AppHandle, item: i64) {
    let lib = app.state::<Lib>();
    if lib.gate_shut() {
        return;
    }
    let rows = list(&lib.db(), &format!("{ROW} where f.item_id=?1 and f.item_id in {}", visible(open(&lib))), [item], row);
    if let Ok(rows) = rows {
        let _ = app.emit("rows", rows);
    }
}

pub fn file_path(lib: &Lib, file: i64) -> Res<(i64, PathBuf)> {
    lib.db()
        .query_row("select f.item_id,d.path,f.name from files f join folders d on d.id=f.folder_id where f.id=?1", [file], |r| {
            Ok((r.get(0)?, Path::new(&r.get::<_, String>(1)?).join(r.get::<_, String>(2)?)))
        })
        .map_err(err)
}

/// What can't be done with a file that has no original any more.
pub const SEALED: &str = "This is only in Hizou's vault, so other programs can't open it. Use \"Save a copy\" to take it out.";

/// The file's path, and where its encrypted copy is if that's all there is.
pub fn reach(lib: &Lib, file: i64) -> Res<(PathBuf, Option<PathBuf>)> {
    let path = file_path(lib, file)?.1;
    let db = lib.db();
    let (blob, original): (Option<String>, bool) = db.query_row("select blob,original from files where id=?1", [file], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
    // The original, while it's there: it's the quicker one.
    let sealed = blob.filter(|_| !original || !path.is_file()).and_then(|b| crate::secure::blob_path(&db, &b));
    Ok((path, sealed))
}

/// Is the library folder a file is in there, but empty? Looking through it never finds out that the originals
/// are gone, because a drive that isn't connected can look like that too.
pub fn emptied(lib: &Lib, file: i64) -> bool {
    let root: Result<String, _> = lib.db().query_row("select r.path from files f join folders d on d.id=f.folder_id join roots r on r.id=d.root_id where f.id=?1", [file], |r| r.get(0));
    root.is_ok_and(|r| std::fs::read_dir(r).is_ok_and(|mut d| d.next().is_none()))
}

/// For handing a file to Windows or another program.
pub fn on_disk(lib: &Lib, file: i64) -> Res<PathBuf> {
    match reach(lib, file)? {
        (_, Some(_)) => Err(SEALED.into()),
        (p, None) => Ok(p),
    }
}

/// Commands that show or change single files ask this first: nothing in a private folder while they're locked.
pub fn may_see(lib: &Lib, files: &[i64]) -> Res<()> {
    if open(lib) {
        return Ok(());
    }
    let db = lib.db();
    let mut st = db.prepare("select exists(select 1 from files f join folders d on d.id=f.folder_id join roots r on r.id=d.root_id where f.id=?1 and r.private)").map_err(err)?;
    for f in files {
        if st.query_row([f], |r| r.get(0)).map_err(err)? {
            return Err(LOCKED.into());
        }
    }
    Ok(())
}
const LOCKED: &str = "Unlock your private folders first.";

/// The same for a library folder.
fn may_change(lib: &Lib, root: i64) -> Res<()> {
    if !open(lib) && lib.db().query_row("select exists(select 1 from roots where id=?1 and private)", [root], |r| r.get(0)).map_err(err)? { Err(LOCKED.into()) } else { Ok(()) }
}

#[tauri::command(async)]
pub fn details(lib: State<Lib>, file: i64) -> Res<Value> {
    may_see(&lib, &[file])?;
    let (item, path) = file_path(&lib, file)?;
    let db = lib.db();
    let times = |t: &str| list(&db, &format!("select at from {t} where item_id=?1 order by at desc"), [item], |r| Ok(json!(r.get::<_, Option<i64>>(0)?)));
    Ok(json!({
        "path": path.to_string_lossy(),
        "plays": times("plays")?,
        "os": times("os")?,
        "markers": list(&db, "select id,title,at from markers where item_id=?1 order by at", [item], |r| {
            Ok(json!({ "id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)?, "at": r.get::<_, f64>(2)? }))
        })?,
        "urls": list(&db, "select url from urls where item_id=?1 order by pos", [item], |r| Ok(json!(r.get::<_, String>(0)?)))?,
        "tags": crate::tags::of_item(&db, item, db.query_row("select dur from files where id=?1", [file], |r| r.get(0)).map_err(err)?)?,
        "copies": list(&db, &format!("select {} from files f join folders d on d.id=f.folder_id where f.item_id=?1 and f.id<>?2", crate::db::WHOLE), [item, file], |r| Ok(json!(r.get::<_, String>(0)?)))?,
        "info": db.query_row("select f.vcodec,f.acodec,f.fps,f.bitrate,i.details,i.date from files f join items i on i.id=f.item_id where f.id=?1", [file], |r| {
            Ok(json!({ "vcodec": r.get::<_, Option<String>>(0)?, "acodec": r.get::<_, Option<String>>(1)?, "fps": r.get::<_, Option<f64>>(2)?,
                "bitrate": r.get::<_, Option<i64>>(3)?, "details": r.get::<_, Option<String>>(4)?, "date": r.get::<_, Option<String>>(5)? }))
        }).map_err(err)?,
    }))
}

/// Adds one to the O-count, or takes back the newest one.
pub fn bump_o(lib: &Lib, item: i64, up: bool) -> Res<()> {
    let db = lib.db();
    if up {
        db.execute("insert into os(item_id,at,src) values(?1,?2,?3)", [item, now(), SRC_HIZOU])
    } else {
        // Only ones counted in Hizou: imported history isn't undone by a slip of the finger.
        db.execute("delete from os where id=(select max(id) from os where item_id=?1 and src=?2)", [item, SRC_HIZOU])
    }
    .map(|_| ())
    .map_err(err)
}

#[tauri::command(async)]
pub fn count_o(app: AppHandle, lib: State<Lib>, item: i64, up: bool) -> Res<()> {
    bump_o(&lib, item, up)?;
    changed(&app, item);
    Ok(())
}

#[tauri::command(async)]
pub fn set_favorite(app: AppHandle, lib: State<Lib>, item: i64, on: bool) -> Res<()> {
    lib.db().execute("update items set favorite=?2 where id=?1", params![item, on]).map_err(err)?;
    changed(&app, item);
    Ok(())
}

#[tauri::command(async)]
pub fn set_title(app: AppHandle, lib: State<Lib>, item: i64, title: String) -> Res<()> {
    lib.db().execute("update items set title=nullif(trim(?2),'') where id=?1", params![item, title]).map_err(err)?;
    changed(&app, item);
    Ok(())
}

/// Saves a search as a smart collection, or changes one. One made while private folders are open
/// stays out of sight while they're locked: its name may say what's in them.
#[tauri::command(async)]
pub fn save_smart(lib: State<Lib>, id: Option<i64>, name: String, rule: String) -> Res<i64> {
    let private = lib.has_pin.load(Ordering::Relaxed) && open(&lib);
    let db = lib.db();
    match id {
        Some(id) => db.execute("update smart set name=?2,rule=?3,private=private or ?4 where id=?1", params![id, name.trim(), rule, private]).map(|_| id),
        None => db.execute("insert into smart(name,rule,private) values(?1,?2,?3)", params![name.trim(), rule, private]).map(|_| db.last_insert_rowid()),
    }
    .map_err(err)
}

#[tauri::command(async)]
pub fn delete_smart(lib: State<Lib>, id: i64) -> Res<()> {
    lib.db().execute("delete from smart where id=?1", [id]).map(|_| ()).map_err(err)
}

#[tauri::command(async)]
pub fn stats(lib: State<Lib>) -> Res<Value> {
    let see = visible(open(&lib));
    let db = lib.db();
    let month = |t: &str| {
        list(&db, &format!("select strftime('%Y-%m',at/1000,'unixepoch','localtime') m,count(*) from {t} where at>0 and item_id in {see} group by m order by m"), [], |r| {
            Ok(json!([r.get::<_, String>(0)?, r.get::<_, i64>(1)?]))
        })
    };
    Ok(json!({ "plays": month("plays")?, "os": month("os")? }))
}

/// A library folder that can't be reached and whose files are all at `path` now: its drive got another
/// letter, or it was moved. Returns its id and where it was.
fn moved_from(lib: &Lib, path: &str) -> Option<(i64, String)> {
    let roots: Vec<(i64, String)> = {
        let db = lib.db();
        let all: Vec<(i64, String, bool)> = db.prepare(&format!("select id,path,private from roots where not {}", crate::db::pc_root("roots"))).ok()?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).ok()?.flatten().collect();
        if all.iter().any(|r| within(path, &r.1) || within(&r.1, path)) {
            return None;
        }
        all.into_iter().filter(|r| open(lib) || !r.2).map(|r| (r.0, r.1)).collect()
    };
    roots.into_iter().find(|(id, root)| {
        if Path::new(root).is_dir() {
            return false;
        }
        let some: Vec<(String, String, i64)> = lib
            .db()
            .prepare("select d.path,f.name,f.size from files f join folders d on d.id=f.folder_id where d.root_id=?1 and f.missing=0 and f.original=1 order by random() limit 50")
            .and_then(|mut st| st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect())
            .unwrap_or_default();
        let here = |(dir, name, size): &&(String, String, i64)| rebase(dir, root, path).and_then(|d| std::fs::metadata(Path::new(&d).join(name)).ok()).is_some_and(|m| m.len() as i64 == *size);
        !some.is_empty() && some.iter().filter(here).count() * 10 >= some.len() * 9
    })
}

/// `E:\Art\New`, when `E:\Art` is now `F:\Art`.
fn rebase(dir: &str, from: &str, to: &str) -> Option<String> {
    let sep = crate::db::separator(from);
    let rest = dir.get(from.trim_end_matches(sep).len()..)?.trim_matches(sep);
    Some(if rest.is_empty() { to.to_string() } else { crate::db::join(to, rest) })
}

/// Without a slash at the end, except where that's all there is ("C:\\").
fn bare(path: &str) -> &str {
    if path.len() > 3 { path.trim_end_matches(crate::db::separator(path)) } else { path }
}

/// Everything known about the folder goes along to its new place.
fn move_root(db: &mut Connection, id: i64, from: &str, to: &str) -> Res<()> {
    let tx = db.transaction().map_err(err)?;
    let dirs: Vec<(i64, String)> = {
        let mut st = tx.prepare("select id,path from folders where root_id=?1").map_err(err)?;
        let rows = st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    for (dir, path) in dirs {
        let new = rebase(&path, from, to).ok_or("That folder can't be added.")?;
        let name = Path::new(&new).file_name().map_or(new.clone(), |n| n.to_string_lossy().into_owned());
        tx.execute("update folders set path=?2,name=?3 where id=?1", params![dir, new, name]).map_err(err)?;
    }
    // One that was taken out is wanted again.
    tx.execute("update roots set path=?2,images=images or not videos,videos=videos or not images where id=?1", params![id, to]).map_err(err)?;
    tx.commit().map_err(err)
}

/// Adds a folder and everything in it. One that holds folders already in the library takes them over,
/// history and all. One that was taken out earlier comes back as it was.
fn add(db: &mut Connection, path: &str, open: bool) -> Res<()> {
    let path = bare(path);
    if !Path::new(path).is_dir() {
        return Err("That folder can't be opened.".into());
    }
    let tx = db.transaction().map_err(err)?;
    let others: Vec<(i64, String, bool, bool, bool)> = {
        let mut st = tx.prepare("select id,path,private,videos or images,guard>0 from roots").map_err(err)?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    // Which private folders there are isn't said while they're locked.
    if !open && others.iter().any(|o| o.2 && (within(path, &o.1) || within(&o.1, path))) {
        return Err("Unlock your private folders first, then add this one.".into());
    }
    if let Some((id, p, _, on, _)) = others.iter().find(|o| within(path, &o.1)) {
        if *on {
            return Err(format!("{path} is already in your library."));
        }
        if within(p, path) {
            tx.execute("update roots set videos=1,images=1 where id=?1", [id]).map_err(err)?;
            return tx.commit().map_err(err);
        }
        return Err(format!("That's inside {p}, which you removed from Hizou. Add that folder back instead."));
    }
    let inside: Vec<_> = others.iter().filter(|o| within(&o.1, path)).collect();
    if let Some(o) = inside.iter().find(|o| o.2) {
        return Err(format!("It holds a private folder, {}. Untick Private for that one first.", o.1));
    }
    if let Some(o) = inside.iter().find(|o| o.4) {
        return Err(format!("It holds an encrypted folder, {}. Put that one back first.", o.1));
    }
    take_over(&tx, path, inside.into_iter().map(|o| (o.0, o.1.as_str()))).map_err(err)?;
    tx.commit().map_err(err)
}

/// A new library folder that takes the place of the ones inside it. Returns its id.
pub fn take_over<'a>(db: &Connection, path: &str, inside: impl Iterator<Item = (i64, &'a str)>) -> rusqlite::Result<i64> {
    db.execute("insert into roots(path) values(?1)", [path])?;
    let root = db.last_insert_rowid();
    for (id, p) in inside {
        db.execute("update folders set root_id=?2 where root_id=?1", [id, root])?;
        if let Some(up) = Path::new(p).parent() {
            let up = crate::db::ensure_folder(db, root, path, &up.to_string_lossy())?;
            db.execute("update folders set parent_id=?2 where path=?1", params![p, up])?;
        }
        db.execute("delete from roots where id=?1", [id])?;
    }
    Ok(root)
}

/// Adds a folder. If it's one from the library in a new place, returns where that was.
fn add_or_move(lib: &Lib, path: &str) -> Res<Option<String>> {
    let _turn = lib.files.try_lock().map_err(|_| "Hizou is looking through your folders. Try again in a moment.")?;
    let path = bare(path);
    if let Some((id, from)) = moved_from(lib, path) {
        move_root(&mut lib.db(), id, &from, path)?;
        return Ok(Some(from));
    }
    add(&mut lib.db(), path, open(lib))?;
    Ok(None)
}

#[tauri::command(async)]
pub fn add_root(lib: State<Lib>, path: String) -> Res<Option<String>> {
    add_or_move(&lib, &path)
}

/// Takes a folder out of Hizou. The files stay where they are, and the history waits here in case
/// it's added again.
#[tauri::command(async)]
pub fn remove_root(lib: State<Lib>, id: i64) -> Res<()> {
    may_change(&lib, id)?;
    let db = lib.db();
    if db.query_row(&format!("select {} from roots r where id=?1", crate::db::safe_root("r")), [id], |r| r.get(0)).map_err(err)? {
        return Err("The vault's own folders stay in Hizou. Take their files out, or delete them.".into());
    }
    let sealed: bool = db.query_row("select exists(select 1 from files f join folders d on d.id=f.folder_id where d.root_id=?1 and f.blob is not null)", [id], |r| r.get(0)).map_err(err)?;
    if sealed {
        return Err("This folder has encrypted files. Put it back first, under Maximum security.".into());
    }
    db.execute("update roots set videos=0,images=0,guard=0 where id=?1", [id]).map_err(err)?;
    crate::scan::use_copies(&db, &[])
}

#[tauri::command(async)]
pub fn set_root(lib: State<Lib>, id: i64, private: bool, videos: bool, images: bool) -> Res<()> {
    if private && !lib.has_pin.load(Ordering::Relaxed) {
        return Err("Set a PIN first, then make folders private.".into());
    }
    if !videos && !images {
        return Err("To take this folder out of Hizou, click Remove.".into());
    }
    may_change(&lib, id)?;
    let db = lib.db();
    if db.query_row(&format!("select {} from roots r where id=?1", crate::db::safe_root("r")), [id], |r| r.get(0)).map_err(err)? {
        return Err("Hide or show the vault's folders where they are, under Folders.".into());
    }
    db.execute("update roots set private=?2,videos=?3,images=?4 where id=?1", params![id, private, videos, images]).map_err(err)?;
    drop(db);
    crate::safe::keep(&lib);
    Ok(())
}

fn check_pin(lib: &Lib, pin: &str) -> bool {
    use argon2::{Argon2, PasswordHash, PasswordVerifier};
    match lib.meta("pin") {
        Some(h) => PasswordHash::new(&h).is_ok_and(|h| Argon2::default().verify_password(pin.as_bytes(), &h).is_ok()),
        None => !lib.has_pin.load(Ordering::Relaxed),
    }
}

/// Sets, changes or (with an empty `new`) removes the PIN. Removing it makes every folder visible.
#[tauri::command(async)]
pub fn set_pin(lib: State<Lib>, old: String, new: String) -> Res<()> {
    use argon2::password_hash::{rand_core::OsRng, SaltString};
    use argon2::{Argon2, PasswordHasher};
    if !check_pin(&lib, &old) {
        return Err("That isn't the current PIN.".into());
    }
    #[cfg(mobile)]
    let _shade = crate::phone::shade::before(&lib)?;
    if new.is_empty() {
        {
            let mut db = lib.db();
            let tx = db.transaction().map_err(err)?;
            tx.execute("update roots set private=0", []).map_err(err)?;
            crate::safe::settle(&tx)?;
            tx.execute("delete from meta where key='pin'", []).map_err(err)?;
            tx.commit().map_err(err)?;
        }
    } else {
        let salt = SaltString::generate(&mut OsRng);
        let hash = Argon2::default().hash_password(new.as_bytes(), &salt).map_err(|e| e.to_string())?;
        lib.set_meta("pin", Some(&hash.to_string()))?;
        crate::safe::cover(&lib.db())?;
    }
    lib.has_pin.store(!new.is_empty(), Ordering::Relaxed);
    lib.unlocked.store(true, Ordering::Relaxed);
    crate::safe::keep(&lib);
    Ok(())
}

#[tauri::command(async)]
pub fn unlock(lib: State<Lib>, pin: String) -> Res<()> {
    if !check_pin(&lib, &pin) {
        return Err("Wrong PIN.".into());
    }
    #[cfg(mobile)]
    let _shade = crate::phone::shade::before(&lib)?;
    lib.unlocked.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(windows)]
#[tauri::command(async)]
pub fn show_in_folder(lib: State<Lib>, file: i64) -> Res<()> {
    use std::os::windows::process::CommandExt;
    may_see(&lib, &[file])?;
    let path = on_disk(&lib, file)?;
    if !path.exists() {
        return Err("This file isn't there any more.".into());
    }
    // A file name can't contain a quote on Windows, so this can't break out of the argument.
    std::process::Command::new(r"C:\Windows\explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn open_doga(lib: State<Lib>, file: i64) -> Res<()> {
    may_see(&lib, &[file])?;
    crate::player::open_in_doga(&on_disk(&lib, file)?)
}

/// Where Stash probably is: where it was last time, or a usual place.
#[tauri::command(async)]
pub fn guess_stash(lib: State<Lib>) -> Option<String> {
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    lib.meta("stash_dir")
        .into_iter()
        .chain([format!(r"{home}\.stash"), format!(r"{home}\Downloads\Stash"), format!(r"{home}\Stash"), r"C:\Stash".into()])
        .find(|d| Path::new(d).join("stash-go.sqlite").is_file())
}

pub fn is_empty(lib: &Lib) -> bool {
    lib.db().query_row("select 1 from roots where id<>?1 limit 1", [crate::db::PHONE], |_| Ok(())).optional().ok().flatten().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenshots_only_when_allowed_and_nothing_hidden_shows() {
        let base = std::env::temp_dir().join(format!("hizou-shots-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let lib = Lib::open(&base).unwrap();
        let set = |gate: bool, inside: bool, pin: bool, unlocked: bool| {
            lib.has_gate.store(gate, Ordering::SeqCst);
            lib.inside.store(inside, Ordering::SeqCst);
            lib.has_pin.store(pin, Ordering::SeqCst);
            lib.unlocked.store(unlocked, Ordering::SeqCst);
            may_be_seen(&lib)
        };
        for chosen in [None, Some("0"), Some("x")] {
            lib.set_meta("phone_shots", chosen).unwrap();
            assert!(!set(false, false, false, true));
        }
        lib.set_meta("phone_shots", Some("1")).unwrap();
        assert!(set(false, false, false, true), "no password and no PIN");
        assert!(set(true, true, true, false), "past the password, private folders out of sight");
        assert!(!set(true, true, true, true), "private folders show");
        assert!(!set(true, false, true, false) && !set(true, false, false, true), "the gates are shut");
        drop(lib);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_bigger_folder_takes_over_the_ones_inside() {
        let base = std::env::temp_dir().join(format!("hizou-roots-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (data, all) = (base.join("data"), base.join("pics"));
        let deep = all.join("art").join("new");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("a.png"), b"x").unwrap();
        std::fs::write(all.join("b.png"), b"y").unwrap();
        let lib = Lib::open(&data).unwrap();
        let put = |p: &Path| add(&mut lib.db(), &p.to_string_lossy(), true);
        let scan = || crate::scan::run(&lib, &|_, _, _| {}).unwrap();
        let q = |sql: &str| lib.db().query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        put(&all.join("art")).unwrap();
        assert_eq!(scan().added, 1);
        assert!(put(&deep).is_err());
        put(&all).unwrap();
        let s = scan();
        assert_eq!((s.added, s.missing, s.moved), (1, 0, 0));
        assert_eq!((q("select count(*) from roots"), q("select count(*) from folders where parent_id is null"), q("select count(*) from files")), (1, 1, 2));
        // taken out, and back in with everything as it was
        lib.db().execute("update roots set videos=0,images=0", []).unwrap();
        assert_eq!(scan(), Default::default());
        put(&all).unwrap();
        assert_eq!(scan(), Default::default());
        assert_eq!(q("select count(*) from files where missing=0"), 2);
        // on another drive now: the same folder, with everything as it was
        let new = base.join("elsewhere");
        std::fs::rename(&all, &new).unwrap();
        assert_eq!(add_or_move(&lib, &new.to_string_lossy()).unwrap(), Some(all.to_string_lossy().into_owned()));
        assert_eq!(scan(), Default::default());
        assert_eq!((q("select count(*) from roots"), q("select count(*) from files where missing=0")), (1, 2));
        assert_eq!(q("select count(*) from folders where name in ('elsewhere','art','new')"), 3);
        // a folder of other files is just a new one
        let other = base.join("other");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::rename(&new, &all).unwrap();
        std::fs::write(other.join("b.png"), b"different").unwrap();
        assert_eq!(add_or_move(&lib, &other.to_string_lossy()).unwrap(), None);
        drop(lib);
        let _ = std::fs::remove_dir_all(base);
    }
}
