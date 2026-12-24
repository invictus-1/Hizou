//! Brings a Stash library across: plays, O-counts, resume points, tags, markers, links, groups,
//! covers, hover previews and scrubber sprites.
//!
//! Stash's own files are only ever read. The import runs in one transaction, so it either all
//! lands or none of it does. It can be run again later: history that came from Stash is replaced
//! with Stash's current history, and anything recorded in Hizou itself is kept.

use crate::words::key;
use crate::db::{self, err, Lib, HAS_COVER, HAS_PREVIEW, HAS_SPRITE, IMAGE, SRC_STASH, VIDEO};
use rayon::prelude::*;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// What a job tells the UI: what it's doing, how many are done, out of how many.
pub type Progress<'a> = &'a (dyn Fn(&str, usize, usize) + Sync);

#[derive(Serialize, Debug)]
pub struct Line {
    pub label: &'static str,
    pub stash: i64,
    pub hizou: i64,
}

#[derive(Serialize, Debug)]
pub struct Report {
    pub lines: Vec<Line>,
    /// Things Hizou has no place for yet. They stay readable in the archived Stash database.
    pub skipped: Vec<String>,
}

#[derive(Debug, Default, PartialEq)]
struct StashRoot {
    path: String,
    videos: bool,
    images: bool,
}

struct Config {
    database: PathBuf,
    generated: PathBuf,
    blobs: PathBuf,
    roots: Vec<StashRoot>,
}

fn unquote(v: &str) -> String {
    let v = v.trim();
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        return v[1..v.len() - 1].replace("\\\\", "\\").replace("\\\"", "\"");
    }
    if v.len() >= 2 && v.starts_with('\'') && v.ends_with('\'') {
        return v[1..v.len() - 1].replace("''", "'");
    }
    v.to_string()
}

/// The few settings needed from Stash's config.yml. Passwords and API keys are never looked at.
fn read_config(dir: &Path) -> Config {
    let text = std::fs::read_to_string(dir.join("config.yml")).unwrap_or_default();
    let mut top: HashMap<String, String> = HashMap::new();
    let mut roots: Vec<StashRoot> = Vec::new();
    let mut in_stash = false;
    for line in text.lines() {
        let body = line.trim_start();
        let item = body.starts_with("- ");
        if !line.starts_with([' ', '-']) {
            in_stash = line.trim_end() == "stash:";
            if let Some((k, v)) = line.split_once(':') {
                if ["database", "generated", "blobs_path"].contains(&k) {
                    top.insert(k.to_string(), unquote(v));
                }
            }
        } else if in_stash {
            if item {
                roots.push(StashRoot { path: String::new(), videos: true, images: true });
            }
            if let (Some((k, v)), Some(r)) = (body.trim_start_matches("- ").trim().split_once(':'), roots.last_mut()) {
                match k.trim() {
                    "path" => r.path = unquote(v),
                    "excludevideo" => r.videos = v.trim() != "true",
                    "excludeimage" => r.images = v.trim() != "true",
                    _ => {}
                }
            }
        }
    }
    roots.retain(|r| !r.path.is_empty());
    let at = |key: &str, default: &str| dir.join(top.get(key).filter(|v| !v.is_empty()).map(String::as_str).unwrap_or(default));
    Config { database: at("database", "stash-go.sqlite"), generated: at("generated", "generated"), blobs: at("blobs_path", "blobs"), roots }
}

/// Stash writes times as RFC 3339 text.
fn time(s: Option<String>) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(s?.trim()).ok().map(|t| t.timestamp_millis())
}

struct OldFile {
    folder: i64,
    name: String,
    main: bool,
    size: i64,
    mtime: i64,
    added: i64,
    w: Option<i64>,
    h: Option<i64>,
    dur: Option<f64>,
    fps: Option<f64>,
    bitrate: Option<i64>,
    format: Option<String>,
    vcodec: Option<String>,
    acodec: Option<String>,
    oshash: Option<String>,
    md5: Option<String>,
    phash: Option<i64>,
}

/// Every Stash file of one kind, by the scene or image it belongs to; the main file first.
fn old_files(s: &Connection, kind: i64) -> rusqlite::Result<HashMap<i64, Vec<OldFile>>> {
    let (link, owner, info, cols) = if kind == VIDEO {
        ("scenes_files", "scene_id", "video_files", "i.width,i.height,i.duration,i.frame_rate,i.bit_rate,i.format,i.video_codec,i.audio_codec")
    } else {
        ("images_files", "image_id", "image_files", "i.width,i.height,null,null,null,i.format,null,null")
    };
    let fp = |t: &str| format!("(select fingerprint from files_fingerprints p where p.file_id=f.id and p.type='{t}')");
    let sql = format!(
        "select l.{owner}, f.parent_folder_id, f.basename, l.\"primary\", f.size, f.mod_time, f.created_at, {cols}, {}, {}, {}
         from {link} l join files f on f.id=l.file_id left join {info} i on i.file_id=f.id
         where f.zip_file_id is null order by l.\"primary\" desc, f.id",
        fp("oshash"),
        fp("md5"),
        fp("phash")
    );
    let mut out: HashMap<i64, Vec<OldFile>> = HashMap::new();
    let mut st = s.prepare(&sql)?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let added = time(r.get(6)?).unwrap_or_else(db::now);
        out.entry(r.get(0)?).or_default().push(OldFile {
            folder: r.get(1)?,
            name: r.get(2)?,
            main: r.get(3)?,
            size: r.get(4)?,
            mtime: time(r.get(5)?).unwrap_or(added),
            added,
            w: r.get(7)?,
            h: r.get(8)?,
            dur: r.get(9)?,
            fps: r.get(10)?,
            bitrate: r.get(11)?,
            format: r.get(12)?,
            vcodec: r.get(13)?,
            acodec: r.get(14)?,
            oshash: r.get::<_, Option<String>>(15)?.map(|h| h.to_lowercase()),
            md5: r.get::<_, Option<String>>(16)?.map(|h| h.to_lowercase()),
            phash: r.get(17)?,
        });
    }
    Ok(out)
}

/// Runs a query on the Stash database and hands each row to `f`.
fn each(s: &Connection, sql: &str, mut f: impl FnMut(&rusqlite::Row) -> rusqlite::Result<()>) -> rusqlite::Result<()> {
    let mut st = s.prepare(sql)?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        f(r)?;
    }
    Ok(())
}

fn count(c: &Connection, sql: &str) -> i64 {
    c.query_row(sql, [], |r| r.get(0)).unwrap_or(-1)
}

pub fn run(lib: &Lib, dir: &Path, progress: Progress) -> Result<Report, String> {
    let cfg = read_config(dir);
    if !cfg.database.is_file() {
        return Err(format!("There's no Stash database at {}. Choose the folder that has stash-go.sqlite in it.", cfg.database.display()));
    }
    let stash = db::open_readonly(&cfg.database)?;
    let version = count(&stash, "select version from schema_migrations");
    if version < 72 {
        return Err(format!("This Stash database is an older format ({version}). Open it once in a current Stash so it updates itself, then import again."));
    }

    progress("Keeping a copy of the Stash database", 0, 0);
    let stamp = chrono::Local::now().format("%Y-%m-%d %H%M%S");
    db::copy_db(&stash, &lib.dir.join("archive").join(format!("stash {stamp}.sqlite")))?;
    // Stash's own older backups can hold history that was since removed there.
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("stash-go.sqlite.") && !name.ends_with("-wal") && !name.ends_with("-shm") {
            let to = lib.dir.join("archive").join(&name);
            if !to.exists() {
                let _ = std::fs::copy(e.path(), to);
            }
        }
    }
    lib.backup_to(&lib.dir.join("backups").join(format!("before-import {stamp}.db")))?;

    // With an encrypted library these copies are too, before anything else happens.
    crate::secure::tidy(lib, &|w, a, b| progress(w, a as usize, b as usize), &|| false)?;

    progress("Reading your Stash library", 0, 0);
    {
        let mut guard = lib.db();
        let tx = guard.transaction().map_err(err)?;
        copy_library(&stash, &tx, &cfg).map_err(|e| format!("The import stopped and nothing was changed: {e}"))?;
        tx.commit().map_err(err)?;
    }
    link_media(lib, &stash, &cfg, progress)?;
    let _ = lib.set_meta("stash_dir", Some(&dir.to_string_lossy()));
    Ok(report(lib, &stash))
}

fn copy_library(s: &Connection, h: &Connection, cfg: &Config) -> rusqlite::Result<()> {
    // Folders
    let mut old_folders: HashMap<i64, (String, Option<i64>)> = HashMap::new();
    each(s, "select id,path,parent_folder_id from folders where zip_file_id is null", |r| {
        old_folders.insert(r.get(0)?, (r.get(1)?, r.get(2)?));
        Ok(())
    })?;
    let now = || -> rusqlite::Result<Vec<(i64, String)>> {
        let mut all = Vec::new();
        // The longest first: a file belongs to the closest one.
        each(h, "select id,path from roots order by length(path) desc", |r| {
            all.push((r.get(0)?, r.get(1)?));
            Ok(())
        })?;
        Ok(all)
    };
    for r in &cfg.roots {
        let path = if r.path.len() > 3 { r.path.trim_end_matches('\\') } else { &r.path };
        let all = now()?;
        // Part of a folder Hizou has already. The other way round, it takes over the ones inside.
        if all.iter().any(|o| db::within(path, &o.1)) {
            continue;
        }
        let private: i64 = h.query_row("select count(*) from roots where private", [], |r| r.get(0))?;
        let inside = all.iter().filter(|o| private == 0 && db::within(&o.1, path)).map(|o| (o.0, o.1.as_str()));
        let id = crate::library::take_over(h, path, inside)?;
        h.execute("update roots set videos=?2,images=?3 where id=?1", params![id, r.videos, r.images])?;
    }
    let mut roots = now()?;
    let mut folders: HashMap<i64, i64> = HashMap::new();
    for (id, (path, _)) in &old_folders {
        let root = match roots.iter().find(|(_, r)| db::within(path, r)) {
            Some(r) => r.clone(),
            None => {
                // Known to Stash but no longer one of its library folders: keep its top folder.
                let mut top = id;
                while let Some((_, Some(up))) = old_folders.get(top) {
                    if !old_folders.contains_key(up) {
                        break;
                    }
                    top = up;
                }
                let p = old_folders[top].0.clone();
                h.execute("insert into roots(path) values(?1)", [&p])?;
                roots.push((h.last_insert_rowid(), p));
                roots[roots.len() - 1].clone()
            }
        };
        folders.insert(*id, db::ensure_folder(h, root.0, &root.1, path)?);
    }

    // Scenes and images, with their files
    let mut scenes: HashMap<i64, i64> = HashMap::new();
    let mut images: HashMap<i64, i64> = HashMap::new();
    for kind in [VIDEO, IMAGE] {
        let files = old_files(s, kind)?;
        let sql = if kind == VIDEO {
            "select id,title,details,date,code,director,created_at,organized,rating,resume_time,play_duration from scenes"
        } else {
            "select id,title,details,date,code,photographer,created_at,organized,rating,0.0,0.0 from images"
        };
        let map = if kind == VIDEO { &mut scenes } else { &mut images };
        let mut same_place = h.prepare(
            "select f.item_id from files f join items i on i.id=f.item_id where f.folder_id=?1 and f.name=?2 and i.kind=?3 and i.stash_id is null",
        )?;
        let mut add_file = h.prepare(
            "insert into files(item_id,main,folder_id,name,size,mtime,added,w,h,dur,fps,bitrate,format,vcodec,acodec,oshash,md5,phash)
             values(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18) on conflict(folder_id,name) do nothing",
        )?;
        each(s, sql, |r| {
            let old: i64 = r.get(0)?;
            let none = Vec::new();
            let mine = files.get(&old).unwrap_or(&none);
            let known: Option<i64> = h.query_row("select id from items where kind=?1 and stash_id=?2", [kind, old], |r| r.get(0)).optional()?;
            // Hizou may have scanned the same file itself since the last import.
            let scanned = match (known, mine.first()) {
                (None, Some(f)) => same_place.query_row(params![folders[&f.folder], f.name, kind], |r| r.get(0)).optional()?,
                _ => None,
            };
            let id = match (known, scanned) {
                (Some(id), _) => id,
                (_, Some(id)) => {
                    // What was set in Hizou stays; Stash fills in the rest.
                    h.execute(
                        "update items set stash_id=?2,title=coalesce(title,nullif(?3,'')),details=coalesce(details,nullif(?4,'')),date=coalesce(date,?5),
                         code=coalesce(code,nullif(?6,'')),director=coalesce(director,nullif(?7,'')),organized=max(organized,?8),rating=coalesce(rating,?9),
                         resume=case when resume=0 then ?10 else resume end,watched=watched+?11 where id=?1",
                        params![
                            id,
                            old,
                            r.get::<_, Option<String>>(1)?,
                            r.get::<_, Option<String>>(2)?,
                            r.get::<_, Option<String>>(3)?,
                            r.get::<_, Option<String>>(4)?,
                            r.get::<_, Option<String>>(5)?,
                            r.get::<_, bool>(7)?,
                            r.get::<_, Option<i64>>(8)?,
                            r.get::<_, Option<f64>>(9)?.unwrap_or(0.0),
                            r.get::<_, Option<f64>>(10)?.unwrap_or(0.0)
                        ],
                    )?;
                    id
                }
                _ => {
                    h.execute(
                        "insert into items(kind,stash_id,title,details,date,code,director,added,organized,rating,resume,watched)
                         values(?1,?2,nullif(?3,''),nullif(?4,''),?5,nullif(?6,''),nullif(?7,''),?8,?9,?10,?11,?12)",
                        params![
                            kind,
                            old,
                            r.get::<_, Option<String>>(1)?,
                            r.get::<_, Option<String>>(2)?,
                            r.get::<_, Option<String>>(3)?,
                            r.get::<_, Option<String>>(4)?,
                            r.get::<_, Option<String>>(5)?,
                            time(r.get(6)?).unwrap_or_else(db::now),
                            r.get::<_, bool>(7)?,
                            r.get::<_, Option<i64>>(8)?,
                            r.get::<_, Option<f64>>(9)?.unwrap_or(0.0),
                            r.get::<_, Option<f64>>(10)?.unwrap_or(0.0)
                        ],
                    )?;
                    h.last_insert_rowid()
                }
            };
            map.insert(old, id);
            // Files are only filled in the first time; after that Hizou's own scan keeps track.
            if known.is_none() {
                for f in mine {
                    add_file.execute(params![
                        id, f.main, folders[&f.folder], f.name, f.size, f.mtime, f.added, f.w, f.h, f.dur, f.fps, f.bitrate, f.format, f.vcodec,
                        f.acodec, f.oshash, f.md5, f.phash
                    ])?;
                }
            }
            Ok(())
        })?;
    }

    // History. Stash can hold several entries with the very same second; every one counts.
    h.execute("delete from plays where src=?1", [SRC_STASH])?;
    h.execute("delete from os where src=?1", [SRC_STASH])?;
    let mut play = h.prepare("insert into plays(item_id,at,src) values(?1,?2,1)")?;
    each(s, "select scene_id,view_date from scenes_view_dates", |r| play.execute(params![scenes[&r.get(0)?], time(r.get(1)?).unwrap_or(0)]).map(|_| ()))?;
    let mut o = h.prepare("insert into os(item_id,at,src) values(?1,?2,1)")?;
    each(s, "select scene_id,o_date from scenes_o_dates", |r| o.execute(params![scenes[&r.get(0)?], time(r.get(1)?)]).map(|_| ()))?;
    each(s, "select id,o_counter from images where o_counter>0", |r| {
        for _ in 0..r.get::<_, i64>(1)? {
            o.execute(params![images[&r.get(0)?], None::<i64>])?;
        }
        Ok(())
    })?;

    // Tags
    let mut tags: HashMap<i64, i64> = HashMap::new();
    each(s, "select id,name,description,favorite from tags", |r| {
        let name: String = r.get(1)?;
        h.execute(
            "insert into tags(name,description,favorite) values(?1,nullif(?2,''),?3) on conflict(name) do nothing",
            params![name, r.get::<_, Option<String>>(2)?, r.get::<_, bool>(3)?],
        )?;
        tags.insert(r.get(0)?, h.query_row("select coalesce(alias_of,id) from tags where name=?1", [&name], |r| r.get(0))?);
        Ok(())
    })?;
    each(s, "select parent_id,child_id from tags_relations", |r| {
        h.execute("insert or ignore into tag_parents values(?1,?2)", [tags[&r.get(0)?], tags[&r.get(1)?]]).map(|_| ())
    })?;
    h.execute("insert or replace into meta values('stash_tag_count',?1)", [tags.len().to_string()])?;
    // Except the ones removed in Hizou since.
    let tag = "insert or ignore into item_tags(item_id,tag_id,src) select ?1,id,1 from tags where id=?2 and blocked=0 and not exists(select 1 from meta where key='stash_tags' and value='off') and not exists(select 1 from not_tags where item_id=?1 and tag_id=?2)";
    for (sql, map) in [("select scene_id,tag_id from scenes_tags", &scenes), ("select image_id,tag_id from images_tags", &images)] {
        each(s, sql, |r| h.execute(tag, [map[&r.get(0)?], tags[&r.get(1)?]]).map(|_| ()))?;
    }

    // Markers, links and StashDB ids
    each(s, "select id,scene_id,title,seconds,end_seconds,primary_tag_id from scene_markers", |r| {
        h.execute(
            "insert into markers(stash_id,item_id,title,at,until,tag_id) values(?1,?2,?3,?4,?5,?6) on conflict(stash_id) do nothing",
            params![
                r.get::<_, i64>(0)?,
                scenes[&r.get(1)?],
                r.get::<_, String>(2)?,
                r.get::<_, f64>(3)?,
                r.get::<_, Option<f64>>(4)?,
                r.get::<_, Option<i64>>(5)?.and_then(|t| tags.get(&t))
            ],
        )
        .map(|_| ())
    })?;
    for (sql, map) in [("select scene_id,position,url from scene_urls", &scenes), ("select image_id,position,url from image_urls", &images)] {
        each(s, sql, |r| {
            h.execute("insert or ignore into urls values(?1,?2,?3)", params![map[&r.get(0)?], r.get::<_, i64>(1)?, r.get::<_, String>(2)?]).map(|_| ())
        })?;
    }
    each(s, "select scene_id,endpoint,stash_id from scene_stash_ids", |r| {
        h.execute("insert or ignore into ext_ids values(?1,?2,?3)", params![scenes[&r.get(0)?], r.get::<_, String>(1)?, r.get::<_, String>(2)?]).map(|_| ())
    })?;

    // Groups become collections
    let mut groups: HashMap<i64, i64> = HashMap::new();
    each(s, "select id,name,description from groups", |r| {
        let old: i64 = r.get(0)?;
        h.execute(
            "insert into collections(stash_id,name,details) values(?1,?2,nullif(?3,'')) on conflict(stash_id) do nothing",
            params![old, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?],
        )?;
        groups.insert(old, h.query_row("select id from collections where stash_id=?1", [old], |r| r.get(0))?);
        Ok(())
    })?;
    each(s, "select group_id,scene_id,scene_index from groups_scenes", |r| {
        h.execute(
            "insert or ignore into collection_items values(?1,?2,?3)",
            params![groups[&r.get(0)?], scenes[&r.get(1)?], r.get::<_, Option<i64>>(2)?],
        )
        .map(|_| ())
    })
}

/// A hard link takes no space and outlives the original. Across drives it has to be a copy.
fn link(from: &Path, to: &Path) -> bool {
    // Copied under another name first: one that's cut off never counts as done.
    let copy = || {
        let tmp = to.with_extension("partial");
        std::fs::copy(from, &tmp).is_ok() && std::fs::rename(tmp, to).is_ok()
    };
    to.exists() || (from.is_file() && (std::fs::hard_link(from, to).is_ok() || copy()))
}

struct MediaJob {
    item: i64,
    kind: i64,
    hash: Option<String>,
    blob: Option<String>,
}

fn link_media(lib: &Lib, s: &Connection, cfg: &Config, progress: Progress) -> Result<(), String> {
    let mut covers: HashMap<i64, String> = HashMap::new();
    each(s, "select id,cover_blob from scenes where cover_blob is not null", |r| {
        covers.insert(r.get(0)?, r.get(1)?);
        Ok(())
    })
    .map_err(err)?;
    let mut jobs: Vec<MediaJob> = Vec::new();
    let mut markers: Vec<(i64, String, i64)> = Vec::new();
    {
        let h = lib.db();
        each(&h, "select i.id,i.kind,i.stash_id,f.oshash,f.md5 from items i join files f on f.item_id=i.id and f.main=1 where i.stash_id is not null", |r| {
            let kind: i64 = r.get(1)?;
            let hash = if kind == VIDEO { r.get(3)? } else { r.get(4)? };
            let blob = if kind == VIDEO { covers.get(&r.get(2)?).cloned() } else { None };
            jobs.push(MediaJob { item: r.get(0)?, kind, hash, blob });
            Ok(())
        })
        .map_err(err)?;
        each(&h, "select m.id,f.oshash,cast(m.at as integer) from markers m join files f on f.item_id=m.item_id and f.main=1 where m.stash_id is not null and f.oshash is not null", |r| {
            markers.push((r.get(0)?, r.get(1)?, r.get(2)?));
            Ok(())
        })
        .map_err(err)?;
    }
    // Covers kept inside the database rather than as files (a Stash setting).
    let mut inline: HashMap<String, Vec<u8>> = HashMap::new();
    each(s, "select checksum,blob from blobs where blob is not null", |r| {
        inline.insert(r.get(0)?, r.get(1)?);
        Ok(())
    })
    .map_err(err)?;

    // With an encrypted library each is encrypted as soon as it's here. (What fails is tried again right after,
    // and said then: secure::tidy.)
    let seal = |rel: String| {
        let _ = lib.seal_picture(&rel);
    };
    let (done, total) = (AtomicUsize::new(0), jobs.len());
    let found: Vec<(i64, i64)> = jobs
        .par_iter()
        .map(|j| {
            let mut has = 0;
            let cover = lib.media(&format!("cover/{}.jpg", j.item));
            if j.kind == VIDEO {
                if let Some(h) = &j.hash {
                    if link(&cfg.generated.join(format!("screenshots/{h}.mp4")), &lib.media(&format!("preview/{}.mp4", j.item))) {
                        has |= HAS_PREVIEW;
                    }
                    if link(&cfg.generated.join(format!("vtt/{h}_sprite.jpg")), &lib.media(&format!("sprite/{}.jpg", j.item)))
                        && link(&cfg.generated.join(format!("vtt/{h}_thumbs.vtt")), &lib.media(&format!("sprite/{}.vtt", j.item)))
                    {
                        has |= HAS_SPRITE;
                    }
                }
                if let Some(b) = j.blob.as_ref().filter(|b| b.len() > 4 && b.is_ascii()) {
                    let art = lib.media(&format!("art/{}", j.item));
                    let ok = match inline.get(b) {
                        Some(bytes) => std::fs::write(art.with_extension("partial"), bytes).is_ok() && std::fs::rename(art.with_extension("partial"), &art).is_ok(),
                        None => link(&cfg.blobs.join(&b[..2]).join(&b[2..4]).join(b), &art),
                    };
                    if ok && (cover.exists() || crate::media::shrink(&art, &cover).is_ok()) {
                        has |= HAS_COVER;
                    }
                }
            } else if let Some(h) = j.hash.as_ref().filter(|h| h.len() > 4 && h.is_ascii()) {
                if link(&cfg.generated.join("thumbnails").join(&h[..2]).join(&h[2..4]).join(format!("{h}_640.jpg")), &cover) {
                    has |= HAS_COVER;
                }
            }
            for (kind, end) in [("cover", ".jpg"), ("preview", ".mp4"), ("sprite", ".jpg"), ("sprite", ".vtt"), ("art", "")] {
                seal(format!("{kind}/{}{end}", j.item));
            }
            let n = done.fetch_add(1, Ordering::Relaxed) + 1;
            if n % 100 == 0 {
                progress("Bringing over covers and previews", n, total);
            }
            (j.item, has)
        })
        .collect();
    for (id, hash, at) in markers {
        link(&cfg.generated.join("markers").join(hash).join(format!("{at}.mp4")), &lib.media(&format!("marker/{id}.mp4")));
        seal(format!("marker/{id}.mp4"));
    }
    let mut h = lib.db();
    let tx = h.transaction().map_err(err)?;
    for (id, has) in found {
        tx.execute("update items set media=media|?2 where id=?1", [id, has]).map_err(err)?;
    }
    tx.commit().map_err(err)
}

fn report(lib: &Lib, s: &Connection) -> Report {
    let h = lib.db();
    let line = |label, a: &str, b: &str| Line { label, stash: count(s, a), hizou: count(&h, b) };
    let files = |dir: &str, ext: &str| {
        std::fs::read_dir(lib.media(dir)).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().trim_end_matches(&format!(".{}", db::PICTURE)).ends_with(ext)).count() as i64
    };
    let mut lines = vec![
        line("Videos", "select count(*) from scenes", "select count(*) from items where kind=0 and stash_id is not null"),
        line("Images", "select count(*) from images", "select count(*) from items where kind=1 and stash_id is not null"),
        line("Plays", "select count(*) from scenes_view_dates", "select count(*) from plays where src=1 and at>0"),
        line("Videos with plays", "select count(distinct scene_id) from scenes_view_dates", "select count(distinct item_id) from plays where src=1"),
        line("O-count", "select (select count(*) from scenes_o_dates)+(select coalesce(sum(o_counter),0) from images)", "select count(*) from os where src=1"),
        line("Resume points", "select count(*) from scenes where resume_time>0", "select count(*) from items where resume>0 and stash_id is not null"),
        line("Tags", "select count(*) from tags", "select cast(value as integer) from meta where key='stash_tag_count'"),
        line("Markers", "select count(*) from scene_markers", "select count(*) from markers where stash_id is not null"),
        line("Links", "select (select count(*) from scene_urls)+(select count(*) from image_urls)", "select count(*) from urls"),
        line("Videos in collections", "select count(*) from groups_scenes", "select count(*) from collection_items ci join collections c on c.id=ci.collection_id where c.stash_id is not null"),
        line("Video covers", "select count(cover_blob) from scenes", "select count(*) from items where kind=0 and media&1 and stash_id is not null"),
        line("Hover previews", "select count(*) from scenes", "select count(*) from items where media&2 and stash_id is not null"),
        line("Scrubber pictures", "select count(*) from scenes", "select count(*) from items where media&4 and stash_id is not null"),
        line("Image thumbnails", "select count(*) from images", "select count(*) from items where kind=1 and media&1 and stash_id is not null"),
    ];
    lines.push(Line { label: "Marker clips", stash: count(s, "select count(*) from scene_markers"), hizou: files("marker", ".mp4") });
    let mut skipped = Vec::new();
    for (table, what) in [("performers", key("{n} performers")), ("studios", key("{n} studios")), ("saved_filters", key("{n} saved filters")), ("galleries_tags", key("{n} gallery tags"))] {
        let n = count(s, &format!("select count(*) from {table}"));
        if n > 0 {
            skipped.push(what.replace("{n}", &n.to_string()));
        }
    }
    let zipped = count(s, "select count(*) from files where zip_file_id is not null");
    if zipped > 0 {
        skipped.push(format!("{zipped} images inside zip files"));
    }
    Report { lines, skipped }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_the_parts_of_config_it_needs() {
        let dir = std::env::temp_dir().join(format!("hizou-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("config.yml"),
            "api_key: secret\nblobs_path: 'C:\\it''s\\blobs'\ngenerated: gen\nstash:\n    - excludeimage: true\n      excludevideo: false\n      path: E:\\A b\n- path: \"E:\\\\B\"\n  excludevideo: true\nui:\n  path: no\n",
        )
        .unwrap();
        let c = read_config(&dir);
        assert_eq!(c.blobs, PathBuf::from(r"C:\it's\blobs"));
        assert_eq!(c.generated, dir.join("gen"));
        assert_eq!(c.database, dir.join("stash-go.sqlite"));
        assert_eq!(
            c.roots,
            vec![StashRoot { path: r"E:\A b".into(), videos: true, images: false }, StashRoot { path: r"E:\B".into(), videos: false, images: true }]
        );
        let _ = std::fs::remove_dir_all(dir);
    }
    /// An encrypted library: no cover, preview or picture that came from Stash can be read in Hizou's folder, not
    /// even if the import ends right there. Stash's own files stay.
    #[test]
    fn covers_from_stash_are_encrypted_as_they_come() {
        let base = std::env::temp_dir().join(format!("hizou-covers-{}-{}", std::process::id(), db::now()));
        let gen = base.join("stash/generated");
        for d in ["screenshots", "vtt", "markers/aabbccdd"] {
            std::fs::create_dir_all(gen.join(d)).unwrap();
        }
        let secret = b"what a private video shows";
        for f in ["screenshots/aabbccdd.mp4", "vtt/aabbccdd_sprite.jpg", "vtt/aabbccdd_thumbs.vtt", "markers/aabbccdd/5.mp4"] {
            std::fs::write(gen.join(f), secret).unwrap();
        }
        let stash = Connection::open_in_memory().unwrap();
        stash.execute_batch("create table scenes(id integer, cover_blob text); create table blobs(checksum text, blob blob); insert into scenes values(7,'abcdef')").unwrap();
        let mut jpg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpg).encode_image(&image::RgbImage::new(64, 36)).unwrap();
        stash.execute("insert into blobs values('abcdef',?1)", [&jpg]).unwrap();
        let cfg = Config { database: base.join("none"), generated: gen.clone(), blobs: base.join("none"), roots: vec![] };

        for sealed in [false, true] {
            let lib = Lib::open(&base.join(format!("data-{sealed}"))).unwrap();
            lib.db()
                .execute_batch(
                    "insert into roots(id,path) values(1,'E:\\v'); insert into folders(id,root_id,path,name) values(1,1,'E:\\v','v');
                    insert into items(id,kind,added,stash_id) values(1,0,0,7);
                    insert into files(id,item_id,folder_id,name,size,mtime,added,oshash) values(1,1,1,'a.mp4',1,0,0,'aabbccdd');
                    insert into markers(id,item_id,at,title,stash_id) values(3,1,5.2,'x',9);",
                )
                .unwrap();
            if sealed {
                let (file, keys) = crate::vault::KeyFile::create("a good password", "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01").unwrap();
                crate::secure::encrypt_library(&lib, &file, std::sync::Arc::new(keys)).unwrap();
            }
            link_media(&lib, &stash, &cfg, &|_, _, _| {}).unwrap();
            let mut there: Vec<String> = db::MEDIA.iter().flat_map(|k| std::fs::read_dir(lib.dir.join("media").join(k)).into_iter().flatten().flatten()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            there.sort();
            let end = if sealed { ".hzp" } else { "" };
            assert_eq!(there, ["1", "1.jpg", "1.jpg", "1.mp4", "1.vtt", "3.mp4"].map(|n| format!("{n}{end}")));
            let read = |rel: &str| std::fs::read(lib.media(&format!("{rel}{end}"))).unwrap();
            assert_eq!(read("preview/1.mp4") == secret, !sealed);
            if let Some(k) = lib.keys() {
                assert_eq!(crate::vault::open_picture(&k, "preview/1.mp4", &read("preview/1.mp4")).as_deref(), Some(&secret[..]));
            }
            assert_eq!(lib.db().query_row("select media from items where id=1", [], |r| r.get::<_, i64>(0)).unwrap(), HAS_COVER | HAS_PREVIEW | HAS_SPRITE);
        }
        assert_eq!(std::fs::read(gen.join("screenshots/aabbccdd.mp4")).unwrap(), secret);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn times_keep_their_offset() {
        assert_eq!(time(Some("2024-09-23T17:40:09-06:00".into())), time(Some("2024-09-23T23:40:09Z".into())));
        assert_eq!(time(Some("junk".into())), None);
    }
}
