//! Tags: added by hand, brought from Stash, or found by the tagger.
//!
//! Tags someone chose are in library.db with everything else that can't be replaced. What the tagger
//! found is in auto.db: one small blob per item, so 200,000 images load in a moment and don't weigh
//! down every backup. Losing auto.db only means tagging again.
//!
//! A `tags` row is never deleted. Removing a tag blocks it and renaming leaves the old name pointing
//! at the new one, so the tagger follows both from then on.

#[cfg(desktop)]
use crate::ai;
use crate::db::{err, Lib, PHONE};
use crate::library::{list, visible, Res};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use tauri::State;

/// Where an `item_tags` row came from.
const HAND: i64 = 0;
const STASH: i64 = 1;

/* ---------- auto.db ---------- */

/// One found tag: the word, how sure (0 to 65535), and where in the video (65535: not a video).
struct Found {
    word: u32,
    score: u16,
    at: u16,
}

fn pack(tags: &[Found]) -> Vec<u8> {
    let mut out = Vec::with_capacity(tags.len() * 8);
    for t in tags {
        out.extend(t.word.to_le_bytes());
        out.extend(t.score.to_le_bytes());
        out.extend(t.at.to_le_bytes());
    }
    out
}

fn unpack(blob: &[u8]) -> impl Iterator<Item = Found> + '_ {
    blob.chunks_exact(8).map(|b| Found {
        word: u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        score: u16::from_le_bytes([b[4], b[5]]),
        at: u16::from_le_bytes([b[6], b[7]]),
    })
}

/// Saves what the tagger found, with each video's length. An answer with an error is kept as
/// "nothing", so a broken file isn't tried again every time.
#[cfg(desktop)]
pub fn save(lib: &Lib, answers: &[(ai::Answer, Option<f64>)]) -> Res<()> {
    let mut db = lib.db();
    let tx = db.transaction().map_err(err)?;
    for (a, dur) in answers {
        // Tagging again: what was there stays until something better is in.
        let again = tx.prepare_cached("delete from auto.redo where item_id=?1").map_err(err)?.execute([a.item]).map_err(err)? > 0;
        if again && a.error.is_some() {
            continue;
        }
        let mut tags = Vec::with_capacity(a.tags.len());
        for t in &a.tags {
            let known = tx.prepare_cached("select id from auto.words where name=?1").map_err(err)?.query_row([&t.name], |r| r.get(0)).optional().map_err(err)?;
            let word = match known {
                Some(id) => id,
                None => {
                    tx.execute("insert into auto.words(name,kind) values(?1,?2)", params![t.name, t.kind]).map_err(err)?;
                    tx.last_insert_rowid() as u32
                }
            };
            let at = t.at.zip(*dur).map_or(u16::MAX, |(at, dur)| (at / dur * 65534.0) as u16);
            tags.push(Found { word, score: (t.score * 65535.0) as u16, at });
        }
        let real = a.error.is_none().then_some(a.real);
        tx.prepare_cached("insert or replace into auto.found(item_id,real,tags) values(?1,?2,?3)").map_err(err)?.execute(params![a.item, real, pack(&tags)]).map_err(err)?;
    }
    tx.commit().map_err(err)
}

/// Which tag each of the tagger's words stands for now. Blocked ones aren't in here.
fn words(db: &Connection) -> Res<HashMap<u32, i64>> {
    db.execute("insert or ignore into tags(name,kind) select name,kind from auto.words w where not exists(select 1 from tags t where t.name=w.name)", []).map_err(err)?;
    let mut st = db
        .prepare("select w.id,coalesce(n.id,t.id) from auto.words w join tags t on t.name=w.name left join tags n on n.id=t.alias_of where coalesce(n.blocked,t.blocked)=0")
        .map_err(err)?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// Tags taken off single items, by item.
fn removed(db: &Connection) -> Res<HashMap<i64, Vec<i64>>> {
    let mut out: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut st = db.prepare("select item_id,tag_id from not_tags").map_err(err)?;
    let mut rows = st.query([]).map_err(err)?;
    while let Some(r) = rows.next().map_err(err)? {
        out.entry(r.get(0).map_err(err)?).or_default().push(r.get(1).map_err(err)?);
    }
    Ok(out)
}

/* ---------- reading ---------- */

/// Every visible item's tags in one go. All numbers are 4 bytes: the length of some JSON (the tags
/// themselves), that JSON, how many offsets there are, how many of those are for the items numbered
/// from 0 (the rest are for the phone's own, from `PHONE`), the offsets, and the tag ids they point into. `loadTags` in src/model.ts reads it.
#[tauri::command(async)]
pub fn tags(lib: State<Lib>) -> Res<tauri::ipc::Response> {
    let see = visible(crate::library::open(&lib));
    let all = crate::library::open(&lib);
    let db = lib.db();
    let words = words(&db)?;
    let removed = removed(&db)?;
    let mut by: Vec<(i64, u32)> = Vec::new();
    {
        let mut st = db.prepare(&format!("select item_id,tag_id from item_tags where item_id in {see}")).map_err(err)?;
        let mut rows = st.query([]).map_err(err)?;
        while let Some(r) = rows.next().map_err(err)? {
            by.push((r.get(0).map_err(err)?, r.get(1).map_err(err)?));
        }
        let only = if all { String::new() } else { format!("where item_id in {see}") };
        let mut st = db.prepare(&format!("select item_id,tags from auto.found {only}")).map_err(err)?;
        let mut rows = st.query([]).map_err(err)?;
        while let Some(r) = rows.next().map_err(err)? {
            let item: i64 = r.get(0).map_err(err)?;
            let blob = r.get_ref(1).map_err(err)?.as_blob().unwrap_or(&[]);
            let off = removed.get(&item);
            by.extend(unpack(blob).filter_map(|t| words.get(&t.word)).filter(|t| off.is_none_or(|o| !o.contains(t))).map(|t| (item, *t as u32)));
        }
    }
    let named = list(&db, "select id,name,kind,favorite,blocked from tags where alias_of is null order by name", [], |r| {
        Ok(json!([r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, bool>(3)?, r.get::<_, bool>(4)?]))
    })?;
    drop(db);
    by.sort_unstable();
    by.dedup();
    // While locked, a tag that's only on private items stays out of sight too.
    let used: HashSet<u32> = by.iter().map(|b| b.1).collect();
    let named: Vec<Value> = named.into_iter().filter(|t| all || used.contains(&(t[0].as_i64().unwrap_or(0) as u32))).collect();
    let mut json = Value::from(named).to_string().into_bytes();
    json.resize(json.len().next_multiple_of(4), b' ');
    let (low, slots) = slots(by.iter().map(|b| b.0));
    let slot = |item: i64| if item < PHONE { item as usize } else { low + (item - PHONE) as usize };
    let mut at = vec![0u32; slots + 1];
    for (item, _) in &by {
        at[slot(*item) + 1] += 1;
    }
    for i in 1..at.len() {
        at[i] += at[i - 1];
    }
    let mut out = Vec::with_capacity(12 + json.len() + (at.len() + by.len()) * 4);
    out.extend((json.len() as u32).to_le_bytes());
    out.extend(json);
    out.extend((at.len() as u32).to_le_bytes());
    out.extend((low as u32).to_le_bytes());
    out.extend(at.iter().flat_map(|n| n.to_le_bytes()));
    out.extend(by.iter().flat_map(|b| b.1.to_le_bytes()));
    Ok(tauri::ipc::Response::new(out))
}

/// One item's tags for the details panel: [id, how sure (none if someone chose it), seconds in].
pub fn of_item(db: &Connection, item: i64, dur: Option<f64>) -> Res<Vec<Value>> {
    let words = words(db)?;
    let mut out = list(db, "select tag_id from item_tags where item_id=?1", [item], |r| Ok(json!([r.get::<_, i64>(0)?, null, null])))?;
    let blob: Option<Vec<u8>> = db.query_row("select tags from auto.found where item_id=?1", [item], |r| r.get(0)).optional().map_err(err)?;
    let off = list(db, "select tag_id from not_tags where item_id=?1", [item], |r| Ok(json!(r.get::<_, i64>(0)?)))?;
    for t in unpack(&blob.unwrap_or_default()) {
        let Some(id) = words.get(&t.word).filter(|id| !off.contains(&json!(id))) else { continue };
        let at = dur.filter(|_| t.at != u16::MAX).map(|d| d * t.at as f64 / 65534.0);
        match out.iter_mut().find(|o| o[0] == *id) {
            None => out.push(json!([id, t.score as f32 / 65535.0, at])),
            Some(o) if o[2].is_null() => o[2] = json!(at),
            _ => {}
        }
    }
    Ok(out)
}

/* ---------- changing ---------- */

/// The tag with this name, following a rename. With `make` it's created, and no longer blocked.
fn named(db: &Connection, name: &str, make: bool) -> Res<i64> {
    let name = name.trim();
    if name.is_empty() {
        return Err("A tag needs a name.".into());
    }
    if make {
        db.execute("insert into tags(name) values(?1) on conflict(name) do nothing", [name]).map_err(err)?;
    }
    let id: i64 = db.query_row("select coalesce(alias_of,id) from tags where name=?1", [name], |r| r.get(0)).map_err(err)?;
    if make {
        db.execute("update tags set blocked=0 where id=?1", [id]).map_err(err)?;
    }
    Ok(id)
}

/// Adds or removes a tag on many items at once. Returns the tag's id.
fn put(db: &mut Connection, items: &[i64], name: &str, on: bool) -> Res<i64> {
    let words = words(db)?;
    let tx = db.transaction().map_err(err)?;
    let tag = named(&tx, name, on)?;
    for item in items {
        let run = |sql: &str| tx.prepare_cached(sql).map_err(err)?.execute([item, &tag]).map_err(err);
        if on {
            run("delete from not_tags where item_id=?1 and tag_id=?2")?;
            run("insert or ignore into item_tags(item_id,tag_id,src) values(?1,?2,0)")?;
            continue;
        }
        run("delete from item_tags where item_id=?1 and tag_id=?2")?;
        let blob: Option<Vec<u8>> = tx.prepare_cached("select tags from auto.found where item_id=?1").map_err(err)?.query_row([item], |r| r.get(0)).optional().map_err(err)?;
        if unpack(&blob.unwrap_or_default()).any(|t| words.get(&t.word) == Some(&tag)) {
            run("insert or ignore into not_tags(item_id,tag_id) values(?1,?2)")?; // the tagger was wrong about this one
        }
    }
    tx.commit().map_err(err)?;
    Ok(tag)
}

#[tauri::command(async)]
pub fn tag_items(lib: State<Lib>, items: Vec<i64>, name: String, on: bool) -> Res<i64> {
    put(&mut lib.db(), &items, &name, on)
}

/// Has the tagger look at these again, or at everything. Their tags stay until the new ones are in.
#[tauri::command(async)]
pub fn tag_again(app: tauri::AppHandle, lib: State<Lib>, items: Option<Vec<i64>>) -> Res<()> {
    {
        let mut db = lib.db();
        let tx = db.transaction().map_err(err)?;
        match items {
            Some(items) => {
                for i in items {
                    tx.execute("insert or ignore into auto.redo select item_id from auto.found where item_id=?1", [i]).map_err(err)?;
                }
            }
            None => {
                tx.execute("insert or ignore into auto.redo select item_id from auto.found", []).map_err(err)?;
            }
        }
        tx.commit().map_err(err)?;
    }
    #[cfg(desktop)]
    return crate::tagger::set_tagger(app, true);
    #[cfg(mobile)]
    Ok(drop(app))
}

/// Renames a tag. If the new name is taken, the two become one.
fn rename(db: &mut Connection, id: i64, name: &str) -> Res<i64> {
    let name = name.trim();
    let tx = db.transaction().map_err(err)?;
    let (old, kind, fav): (String, i64, bool) = tx.query_row("select name,kind,favorite from tags where id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?;
    if old.eq_ignore_ascii_case(name) {
        // Only capitals changed.
        tx.execute("update tags set name=?2 where id=?1", params![id, name]).map_err(err)?;
        tx.commit().map_err(err)?;
        return Ok(id);
    }
    // Going back to an earlier name: that row stops being an alias and takes over again.
    tx.execute("update tags set alias_of=null where name=?1 and alias_of=?2", params![name, id]).map_err(err)?;
    let fresh = tx.query_row("select 1 from tags where name=?1", [name], |_| Ok(())).optional().map_err(err)?.is_none();
    let to = named(&tx, name, true)?;
    if fresh {
        tx.execute("update tags set kind=?2 where id=?1", [to, kind]).map_err(err)?;
    }
    if fav {
        tx.execute("update tags set favorite=1 where id=?1", [to]).map_err(err)?;
    }
    for sql in ["update or ignore item_tags set tag_id=?2 where tag_id=?1", "update or ignore not_tags set tag_id=?2 where tag_id=?1", "update markers set tag_id=?2 where tag_id=?1", "update tags set alias_of=?2 where alias_of=?1 or id=?1"] {
        tx.execute(sql, [id, to]).map_err(err)?;
    }
    tx.execute("delete from item_tags where tag_id=?1", [id]).map_err(err)?; // already had the other
    tx.commit().map_err(err)?;
    Ok(to)
}

#[tauri::command(async)]
pub fn rename_tag(lib: State<Lib>, id: i64, name: String) -> Res<i64> {
    rename(&mut lib.db(), id, &name)
}

/// Takes a tag off everything and keeps the tagger from using it, or allows it again.
#[tauri::command(async)]
pub fn block_tag(lib: State<Lib>, id: i64, on: bool) -> Res<()> {
    let db = lib.db();
    db.execute("update tags set blocked=?2 where id=?1", params![id, on]).map_err(err)?;
    if on {
        db.execute("delete from item_tags where tag_id=?1", [id]).map_err(err)?;
    }
    Ok(())
}

#[tauri::command(async)]
pub fn pin_tag(lib: State<Lib>, id: i64, on: bool) -> Res<()> {
    lib.db().execute("update tags set favorite=?2 where id=?1", params![id, on]).map(|_| ()).map_err(err)
}

/// How many different tags are still there from Stash.
pub fn from_stash(db: &Connection) -> i64 {
    db.query_row("select count(distinct tag_id) from item_tags where src=?1", [STASH], |r| r.get(0)).unwrap_or(0)
}

fn clear_stash(db: &mut Connection) -> Res<()> {
    let tx = db.transaction().map_err(err)?;
    // Nor does a later import bring them back.
    tx.execute("insert or replace into meta values('stash_tags','off')", []).map_err(err)?;
    tx.execute("update tags set favorite=0 where id in (select tag_id from item_tags where src=?1) and id not in (select tag_id from item_tags where src=?2)", [STASH, HAND]).map_err(err)?;
    tx.execute("delete from item_tags where src=?1", [STASH]).map_err(err)?;
    tx.commit().map_err(err)
}

/// Removes every tag that came from Stash, after making a backup.
#[tauri::command(async)]
pub fn clear_stash_tags(lib: State<Lib>) -> Res<()> {
    lib.backup_to(&lib.dir.join("backups").join("before-removing-stash-tags.db"))?;
    clear_stash(&mut lib.db())
}

/// A place for each item: those numbered from 0 first, then the ones from `PHONE`. Returns how many the
/// first have, and how many there are in all. The items come in order.
fn slots(items: impl Iterator<Item = i64>) -> (usize, usize) {
    let (mut low, mut high) = (1, 0);
    for i in items {
        if i < PHONE { low = i as usize + 1 } else { high = (i - PHONE) as usize + 1 }
    }
    (low, low + high)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_phones_numbers_take_no_room() {
        assert_eq!(slots([].into_iter()), (1, 1));
        assert_eq!(slots([3, 9].into_iter()), (10, 10));
        assert_eq!(slots([3, 9, PHONE + 1, PHONE + 4].into_iter()), (10, 15));
    }


    #[test]
    fn renaming_merging_and_blocking_stick() {
        let dir = std::env::temp_dir().join(format!("hizou-tags-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let lib = Lib::open(&dir).unwrap();
        lib.db().execute_batch("insert into items(id,kind,added) values(1,0,0),(2,1,0)").unwrap();
        let found = |item: i64, names: &[&str]| {
            let video = item == 1;
            let tags = names.iter().map(|n| ai::Tag { name: n.to_string(), kind: 0, score: 0.5, at: video.then_some(50.0) }).collect();
            (ai::Answer { item, real: false, tags, error: None }, video.then_some(100.0))
        };
        save(&lib, &[found(1, &["blue hair", "sky"]), found(2, &["blue hair", "aqua hair"])]).unwrap();
        let names = |item| -> Vec<String> {
            let db = lib.db();
            let tags = of_item(&db, item, Some(100.0)).unwrap();
            let mut v: Vec<String> = tags.iter().map(|t| db.query_row("select name from tags where id=?1", [t[0].as_i64()], |r| r.get(0)).unwrap()).collect();
            v.sort();
            v
        };
        let id = |name: &str| named(&lib.db(), name, false).unwrap();
        assert_eq!(names(1), ["blue hair", "sky"]);
        let at = of_item(&lib.db(), 1, Some(100.0)).unwrap()[0][2].as_f64().unwrap();
        assert!((at - 50.0).abs() < 0.1, "{at}");
        // merge, then rename what's left; the tagger's old words follow
        let (aqua, blue) = (id("aqua hair"), id("blue hair"));
        rename(&mut lib.db(), aqua, "blue hair").unwrap();
        assert_eq!(names(2), ["blue hair"]);
        rename(&mut lib.db(), blue, "Azure").unwrap();
        assert_eq!(id("aqua hair"), id("Azure"));
        save(&lib, &[found(2, &["aqua hair", "sky"])]).unwrap();
        assert_eq!(names(2), ["Azure", "sky"]);
        // and back
        let azure = id("Azure");
        rename(&mut lib.db(), azure, "blue hair").unwrap();
        assert_eq!((names(1), id("Azure"), id("aqua hair")), (vec!["blue hair".to_string(), "sky".into()], blue, blue));
        // taken off one item, which a new look doesn't undo; a new look that fails changes nothing
        put(&mut lib.db(), &[2], "sky", false).unwrap();
        lib.db().execute_batch("insert into auto.redo values(1),(2)").unwrap();
        save(&lib, &[found(2, &["aqua hair", "sky", "cloud"]), (ai::Answer { item: 1, real: false, tags: vec![], error: Some("x".into()) }, None)]).unwrap();
        assert_eq!((names(1), names(2)), (vec!["blue hair".to_string(), "sky".into()], vec!["blue hair".to_string(), "cloud".into()]));
        put(&mut lib.db(), &[2], "cloud", false).unwrap();
        put(&mut lib.db(), &[2], "sky", true).unwrap();
        assert_eq!(names(2), ["blue hair", "sky"]);
        lib.db().execute_batch("delete from item_tags").unwrap();
        // blocked everywhere, then allowed again by using it
        lib.db().execute("update tags set blocked=1 where name='sky'", []).unwrap();
        assert_eq!(names(2), ["blue hair"]);
        named(&lib.db(), "sky", true).unwrap();
        assert_eq!(names(2), ["blue hair", "sky"]);
        // Stash's go, the others stay
        lib.db().execute_batch("insert into tags(id,name) values(900,'old'),(901,'mine'); insert into item_tags(item_id,tag_id,src) values(2,900,1),(2,901,0)").unwrap();
        clear_stash(&mut lib.db()).unwrap();
        assert_eq!(names(2), ["blue hair", "mine", "sky"]);
        drop(lib);
        let _ = std::fs::remove_dir_all(dir);
    }
}
