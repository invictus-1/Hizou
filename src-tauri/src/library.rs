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

type Res<T> = Result<T, String>;

const ROW: &str = "select f.id,f.item_id,i.kind,f.main,f.folder_id,f.name,i.title,f.size,f.mtime,coalesce(f.btime,f.mtime),f.added,f.missing,f.w,f.h,f.dur,
  coalesce(p.n,0),p.last,coalesce(o.n,0),i.favorite,i.resume,i.watched,i.media
  from files f join items i on i.id=f.item_id join folders d on d.id=f.folder_id join roots r on r.id=d.root_id
  left join (select item_id,count(*) n,max(at) last from plays group by item_id) p on p.item_id=i.id
  left join (select item_id,count(*) n from os group by item_id) o on o.item_id=i.id";

/// The order here is the order `rowOf` in src/api.ts reads them in.
fn row(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    let int = |i| r.get::<_, Option<i64>>(i);
    Ok(json!([
        int(0)?, int(1)?, int(2)?, int(3)?, int(4)?, r.get::<_, String>(5)?, r.get::<_, Option<String>>(6)?, int(7)?, int(8)?, int(9)?, int(10)?, int(11)?,
        int(12)?, int(13)?, r.get::<_, Option<f64>>(14)?, int(15)?, int(16)?, int(17)?, int(18)?, r.get::<_, f64>(19)?, r.get::<_, f64>(20)?, int(21)?
    ]))
}

fn list(db: &Connection, sql: &str, args: impl rusqlite::Params, f: impl FnMut(&rusqlite::Row) -> rusqlite::Result<Value>) -> Res<Vec<Value>> {
    let mut st = db.prepare(sql).map_err(err)?;
    let rows = st.query_map(args, f).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

pub fn open(lib: &Lib) -> bool {
    lib.unlocked.load(Ordering::Relaxed)
}

/// `item_id in (...)` for items that may be shown right now.
fn visible(lib: &Lib) -> &'static str {
    if open(lib) {
        "(select id from items)"
    } else {
        "(select f.item_id from files f join folders d on d.id=f.folder_id join roots r on r.id=d.root_id group by f.item_id having max(r.private)=0)"
    }
}

#[tauri::command(async)]
pub fn library(lib: State<Lib>) -> Res<tauri::ipc::Response> {
    let all = open(&lib);
    let see = visible(&lib);
    let has_pin = lib.meta("pin").is_some();
    let stash = lib.meta("stash_dir");
    let db = lib.db();
    let v = json!({
        "locked": !all,
        "hasPin": has_pin,
        "stashDir": stash,
        "roots": list(&db, "select id,path,private,videos,images from roots where ?1 or private=0 order by path", [all], |r| {
            Ok(json!({ "id": r.get::<_, i64>(0)?, "path": r.get::<_, String>(1)?, "private": r.get::<_, bool>(2)?, "videos": r.get::<_, bool>(3)?, "images": r.get::<_, bool>(4)? }))
        })?,
        "folders": list(&db, "select d.id,d.root_id,d.parent_id,d.name,d.path from folders d join roots r on r.id=d.root_id where ?1 or r.private=0", [all], |r| {
            Ok(json!([r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<i64>>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?]))
        })?,
        "rows": list(&db, &format!("{ROW} where (?1 or r.private=0) and f.item_id in {see}"), [all], row)?,
        "tags": list(&db, &format!("select t.id,t.name,(select count(*) from item_tags it where it.tag_id=t.id and it.item_id in {see}) n from tags t where ?1 or n>0 order by t.name"), [all], |r| {
            Ok(json!({ "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)? }))
        })?,
        "itemTags": list(&db, &format!("select item_id,tag_id from item_tags where item_id in {see}"), [], |r| Ok(json!([r.get::<_, i64>(0)?, r.get::<_, i64>(1)?])))?,
        "collections": list(&db, &format!("select c.id,c.name from collections c where exists(select 1 from collection_items ci where ci.collection_id=c.id and ci.item_id in {see}) order by c.name"), [], |r| {
            Ok(json!({ "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)? }))
        })?,
        "collectionItems": list(&db, &format!("select collection_id,item_id from collection_items where item_id in {see} order by collection_id,pos,item_id"), [], |r| {
            Ok(json!([r.get::<_, i64>(0)?, r.get::<_, i64>(1)?]))
        })?,
    });
    Ok(tauri::ipc::Response::new(v.to_string()))
}

/// Tells the UI that an item's plays, O-count, resume point or favourite changed.
pub fn changed(app: &AppHandle, item: i64) {
    let lib = app.state::<Lib>();
    let rows = list(&lib.db(), &format!("{ROW} where f.item_id=?1"), [item], row);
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

#[tauri::command(async)]
pub fn details(lib: State<Lib>, file: i64) -> Res<Value> {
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
        "copies": list(&db, "select d.path||'\\'||f.name from files f join folders d on d.id=f.folder_id where f.item_id=?1 and f.id<>?2", [item, file], |r| Ok(json!(r.get::<_, String>(0)?)))?,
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

/// Adds (creating it if needed) or removes a tag. Returns the tag's id.
#[tauri::command(async)]
pub fn tag_item(lib: State<Lib>, item: i64, name: String, on: bool) -> Res<i64> {
    let name = name.trim();
    if name.is_empty() {
        return Err("A tag needs a name.".into());
    }
    let db = lib.db();
    if on {
        db.execute("insert into tags(name) values(?1) on conflict(name) do nothing", [name]).map_err(err)?;
    }
    let tag: i64 = db.query_row("select id from tags where name=?1", [name], |r| r.get(0)).map_err(err)?;
    let sql = if on { "insert or ignore into item_tags values(?1,?2)" } else { "delete from item_tags where item_id=?1 and tag_id=?2" };
    db.execute(sql, [item, tag]).map_err(err)?;
    Ok(tag)
}

#[tauri::command(async)]
pub fn stats(lib: State<Lib>) -> Res<Value> {
    let see = visible(&lib);
    let db = lib.db();
    let month = |t: &str| {
        list(&db, &format!("select strftime('%Y-%m',at/1000,'unixepoch','localtime') m,count(*) from {t} where at>0 and item_id in {see} group by m order by m"), [], |r| {
            Ok(json!([r.get::<_, String>(0)?, r.get::<_, i64>(1)?]))
        })
    };
    Ok(json!({ "plays": month("plays")?, "os": month("os")? }))
}

#[tauri::command(async)]
pub fn add_root(lib: State<Lib>, path: String) -> Res<()> {
    let path = if path.len() > 3 { path.trim_end_matches('\\').to_string() } else { path };
    if !Path::new(&path).is_dir() {
        return Err("That folder can't be opened.".into());
    }
    let db = lib.db();
    let mut st = db.prepare("select path from roots").map_err(err)?;
    let others: Vec<String> = st.query_map([], |r| r.get(0)).map_err(err)?.flatten().collect();
    if let Some(o) = others.iter().find(|o| within(&path, o) || within(o, &path)) {
        return Err(format!("That overlaps a folder already in your library: {o}"));
    }
    db.execute("insert into roots(path) values(?1)", [path]).map(|_| ()).map_err(err)
}

#[tauri::command(async)]
pub fn set_root(lib: State<Lib>, id: i64, private: bool, videos: bool, images: bool) -> Res<()> {
    if private && lib.meta("pin").is_none() {
        return Err("Set a PIN first, then make folders private.".into());
    }
    lib.db().execute("update roots set private=?2,videos=?3,images=?4 where id=?1", params![id, private, videos, images]).map(|_| ()).map_err(err)
}

fn check_pin(lib: &Lib, pin: &str) -> bool {
    use argon2::{Argon2, PasswordHash, PasswordVerifier};
    match lib.meta("pin") {
        Some(h) => PasswordHash::new(&h).is_ok_and(|h| Argon2::default().verify_password(pin.as_bytes(), &h).is_ok()),
        None => true,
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
    if new.is_empty() {
        lib.db().execute("update roots set private=0", []).map_err(err)?;
        lib.set_meta("pin", None)?;
    } else {
        let salt = SaltString::generate(&mut OsRng);
        let hash = Argon2::default().hash_password(new.as_bytes(), &salt).map_err(|e| e.to_string())?;
        lib.set_meta("pin", Some(&hash.to_string()))?;
    }
    lib.unlocked.store(true, Ordering::Relaxed);
    Ok(())
}

#[tauri::command(async)]
pub fn unlock(lib: State<Lib>, pin: String) -> Res<()> {
    if !check_pin(&lib, &pin) {
        return Err("Wrong PIN.".into());
    }
    lib.unlocked.store(true, Ordering::Relaxed);
    Ok(())
}

#[tauri::command(async)]
pub fn show_in_folder(lib: State<Lib>, file: i64) -> Res<()> {
    use std::os::windows::process::CommandExt;
    let (_, path) = file_path(&lib, file)?;
    if !path.exists() {
        return Err("This file isn't there any more.".into());
    }
    // A file name can't contain a quote on Windows, so this can't break out of the argument.
    std::process::Command::new(r"C:\Windows\explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn open_doga(lib: State<Lib>, file: i64) -> Res<()> {
    crate::player::open_in_doga(&file_path(&lib, file)?.1)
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
    lib.db().query_row("select 1 from roots limit 1", [], |_| Ok(())).optional().ok().flatten().is_none()
}
