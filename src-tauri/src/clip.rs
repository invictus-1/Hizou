//! Saving what was cut from videos (cut.rs): as a new video beside the old one, or in its place.
//!
//! Nothing gets lost on the way. The new video is written under a temporary name, read back and
//! compared packet for packet with what was meant to be in it. Only then does anything else change:
//! - a new video is renamed to a name that nothing has, and the library is told;
//! - one that takes the old one's place: the old one is put away first, then the new one is renamed over
//!   it, then the library is told. The old one waits in the bin for 30 days, in `media/older` or, with
//!   Maximum security on, encrypted in the vault.
//! Cut off before the rename, the next start sweeps up the temporary file (secure.rs). Cut off after it,
//! the next look through the folders finds a new or changed file (scan.rs).
//!
//! What only Hizou may read is never written as it is, not even for a moment: it's made in a scratch
//! file whose key nobody has (cut.rs), and encrypted from there.

use crate::cut::{self, Lent, Piece, Scratch, Video};
use crate::db::{self, Lib, VIDEO};
use crate::edit::{self, Pic};
use crate::secure::{self, Go, Sum};
use crate::{kept, library, make, media, vault};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tauri::{AppHandle, State};

type Res<T> = Result<T, String>;

fn err(e: impl ToString) -> String {
    e.to_string()
}

/// Where temporary files are being written, for after a crash.
pub const CUTTING: &str = "cutting";
/// Besides what a job needs.
const SPARE: u64 = 256 << 20;
const MOST: usize = 100;

/// From a moment to another (or to the end), in microseconds.
#[derive(Deserialize, Serialize, Clone, Copy, Debug)]
pub struct Part {
    pub file: i64,
    pub from: i64,
    pub to: Option<i64>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Wish {
    pub parts: Vec<Part>,
    /// Quarters, clockwise.
    #[serde(default)]
    pub turn: i32,
    #[serde(default)]
    pub mute: bool,
    /// In the old one's place, which is kept for 30 days.
    #[serde(default)]
    pub replace: bool,
    /// The video is made again, with this (make.rs). Otherwise its pieces are copied as they are.
    #[serde(default)]
    pub make: Option<make::Change>,
}

/// May this one be read, and something put beside it or in its place?
fn video(lib: &Lib, id: i64) -> Res<Pic> {
    let p = edit::pic(lib, id)?;
    if p.kind != VIDEO {
        return Err("Only videos can be cut.".into());
    }
    edit::may_touch(lib, &p)?;
    Ok(p)
}

/// Opens one for reading: the video, whether only Hizou has it, and how many bytes it has.
fn opened(lib: &Lib, id: i64) -> Res<(Video, bool, u64)> {
    let (path, sealed) = library::reach(lib, id)?;
    if sealed.is_some() {
        let s = secure::open(lib, id)?;
        let size = s.meta.size;
        return Ok((Video::open(Box::new(s), size)?, true, size));
    }
    let size = path.metadata().map_err(|e| format!("Couldn't read {}: {e}", path.display()))?.len();
    Ok((Video::file(&path)?, false, size))
}

/* ---------- names ---------- */

/// The kind of file it becomes, and how its name ends.
fn kind(name: &str, v: &Video) -> (i32, String) {
    let ext = edit::ext_of(name);
    let (all, other): (&[&str], &str) = match v.info.kind {
        cut::MP4 => (&["mp4", "m4v", "mov", "3gp"], "mp4"),
        cut::MOV => (&["mov", "mp4", "m4v"], "mov"),
        cut::TS => (&["ts", "m2ts", "mts"], "ts"),
        _ => (&["mkv", "webm"], "mkv"),
    };
    let ext = if all.contains(&ext.as_str()) { ext } else { other.to_string() };
    (if v.info.kind == cut::MKV && ext == "webm" { cut::WEBM } else { v.info.kind }, ext)
}

/// The same for a video that's made again, which is always H.264 or HEVC with AAC.
fn kind_made(name: &str) -> (i32, String) {
    let ext = edit::ext_of(name);
    match ext.as_str() {
        "mov" => (cut::MOV, ext),
        "mkv" => (cut::MKV, ext),
        "m4v" | "3gp" => (cut::MP4, ext),
        _ => (cut::MP4, "mp4".into()),
    }
}

/// A name nothing has in this folder, as like this one as possible.
fn free_name(db: &Connection, p: &Pic, name: &str) -> Res<String> {
    let known: bool = db.query_row("select exists(select 1 from files where folder_id=?1 and name=?2)", params![p.folder, name], |r| r.get(0)).map_err(err)?;
    if !known && std::fs::symlink_metadata(p.dir.join(name)).is_err() {
        return Ok(name.to_string());
    }
    crate::scan::another_name(db, p.folder, &p.dir.to_string_lossy(), name)
}

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |x| x.0)
}

/* ---------- markers ---------- */

#[derive(Clone)]
struct Mark {
    id: i64,
    title: String,
    at: f64,
    until: Option<f64>,
    tag: Option<i64>,
}

fn marks(db: &Connection, item: i64) -> Res<Vec<Mark>> {
    let mut st = db.prepare("select id,title,at,until,tag_id from markers where item_id=?1 order by at").map_err(err)?;
    let rows = st.query_map([item], |r| Ok(Mark { id: r.get(0)?, title: r.get(1)?, at: r.get(2)?, until: r.get(3)?, tag: r.get(4)? })).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// Where the markers are in the new video. Those in what was cut away are gone.
fn moved(old: &[Mark], part: &Part, before: f64, speed: f64) -> Vec<Mark> {
    let (from, to) = (part.from as f64 / 1e6, part.to.map_or(f64::INFINITY, |t| t as f64 / 1e6));
    old.iter()
        .filter(|m| m.at >= from - 0.0005 && m.at < to)
        .map(|m| Mark { at: (m.at - from).max(0.0) / speed + before, until: m.until.filter(|u| *u > m.at).map(|u| (u.min(to) - from) / speed + before), ..m.clone() })
        .collect()
}

fn write_marks(tx: &Connection, item: i64, all: &[Mark]) -> Res<()> {
    for m in all {
        tx.execute("insert into markers(item_id,title,at,until,tag_id) values(?1,?2,?3,?4,?5)", params![item, m.title, m.at, m.until, m.tag]).map_err(err)?;
    }
    Ok(())
}

/* ---------- the job ---------- */

/// What was made and proven, not in its place yet. Dropped, it's gone.
enum Made {
    Plain(PathBuf),
    Secret(Lent),
}

impl Drop for Made {
    fn drop(&mut self) {
        if let Made::Plain(p) = self {
            // (After it got its real name, there's nothing here any more.)
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Holds back what makes covers, which may have the old video open.
struct Turn<'a>(&'a Lib, bool);
impl Turn<'_> {
    fn take(lib: &Lib) -> Turn<'_> {
        let mine = || !lib.busy.swap(true, Ordering::SeqCst);
        let mut got = mine();
        if !got {
            media::YIELD.store(true, Ordering::SeqCst);
            let since = Instant::now();
            while !got && since.elapsed() < Duration::from_secs(60) {
                std::thread::sleep(Duration::from_millis(50));
                got = mine();
            }
            media::YIELD.store(false, Ordering::SeqCst);
        }
        Turn(lib, got)
    }
}
impl Drop for Turn<'_> {
    fn drop(&mut self) {
        if self.1 {
            self.0.busy.store(false, Ordering::SeqCst);
        }
    }
}

/// While this is here, the next start knows where to look for what wasn't finished. There can be several
/// at once (a frame is saved, or a video comes back from the bin, while another is cut): a line for each.
pub struct Writing<'a>(&'a Lib, String);
impl Writing<'_> {
    pub fn to<'a>(lib: &'a Lib, dir: &Path) -> Res<Writing<'a>> {
        let dir = dir.to_string_lossy().into_owned();
        lines(lib, |l| l.push(dir.clone()))?;
        Ok(Writing(lib, dir))
    }
}
impl Drop for Writing<'_> {
    fn drop(&mut self) {
        let _ = lines(self.0, |l| if let Some(i) = l.iter().position(|d| *d == self.1) { l.remove(i); });
    }
}
fn lines(lib: &Lib, change: impl FnOnce(&mut Vec<String>)) -> Res<()> {
    let db = lib.db();
    let now: Option<String> = db.query_row("select value from meta where key=?1", [CUTTING], |r| r.get(0)).optional().map_err(err)?;
    let mut all: Vec<String> = now.iter().flat_map(|n| n.lines()).map(str::to_string).collect();
    change(&mut all);
    if all.is_empty() { db.execute("delete from meta where key=?1", [CUTTING]) } else { db.execute("insert or replace into meta values(?1,?2)", params![CUTTING, all.join("\n")]) }.map(|_| ()).map_err(err)
}
/// The folders something was being written to when Hizou ended.
pub fn unfinished_in(lib: &Lib) -> Vec<String> {
    lib.meta(CUTTING).iter().flat_map(|n| n.lines()).map(str::to_string).collect()
}

/// Makes the new video and puts it in its place. Gives its file's number.
pub fn save(lib: &Lib, wish: &Wish, go: &Go) -> Res<i64> {
    lib.expires_before(); // keeps an eye on the clock
    if wish.parts.is_empty() || wish.parts.len() > MOST {
        return Err("There's nothing left to save.".into());
    }
    let mut ids: Vec<i64> = Vec::new();
    for p in &wish.parts {
        if !ids.contains(&p.file) {
            ids.push(p.file);
        }
    }
    if wish.replace && ids.len() > 1 {
        return Err("Joined videos are always saved as a new one.".into());
    }
    let pics: Vec<Pic> = ids.iter().map(|i| video(lib, *i)).collect::<Res<_>>()?;
    let home = &pics[0];
    let before = secure::stamp(&home.dir.join(&home.name));
    let (mut videos, mut sealed, mut sizes) = (Vec::new(), false, Vec::new());
    for i in &ids {
        if wish.make.is_some() {
            let (path, s) = library::reach(lib, *i)?;
            sealed |= s.is_some();
            sizes.push(if s.is_some() { secure::open(lib, *i)?.meta.size } else { path.metadata().map_err(|e| format!("Couldn't read {}: {e}", path.display()))?.len() });
            continue;
        }
        let (v, s, n) = opened(lib, *i)?;
        videos.push(v);
        sealed |= s;
        sizes.push(n);
    }
    // Nothing gets less protected by being joined.
    if pics.iter().any(|p| p.root != home.root && (p.private || p.guard == secure::ONLY)) {
        return Err("One of these is in a private folder, or in one that only Hizou keeps. Start with that one: the new video is saved beside the first.".into());
    }
    let inside = sealed || home.guard == secure::ONLY;
    if inside && lib.keys().is_none() {
        return Err("The vault is shut.".into());
    }
    if wish.replace {
        let plain = std::fs::metadata(home.dir.join(&home.name)).ok();
        // Only the encrypted one would be replaced, and the old video would stay there for anyone to see.
        if inside && plain.is_some() {
            return Err("The original of this video is still in its folder. Let Hizou encrypt the folder and remove the originals first, or save this as a new video.".into());
        }
        // Its drive may only be away. The old one would be back with it.
        if inside && secure::has_original(lib, home.id)? && !library::emptied(lib, home.id) {
            return Err("The original of this video can't be reached right now. Connect its drive first, or save this as a new video.".into());
        }
        if !inside && plain.is_some_and(|m| m.permissions().readonly()) {
            return Err("This video is marked as read-only, so it can't be replaced. Save it as a new video instead.".into());
        }
    }
    let plan = wish.make.map(|c| make::plan(lib, &wish.parts, wish.turn, wish.mute, c)).transpose()?;
    let parts: Vec<Part> = match &plan {
        Some(p) => p.kept.iter().map(|i| wish.parts[*i].clone()).collect(),
        None => wish.parts.clone(),
    };
    let (kind, ext) = if plan.is_some() { kind_made(&home.name) } else { kind(&home.name, &videos[0]) };
    let which = |id: i64| ids.iter().position(|i| *i == id).unwrap_or(0);
    let mut pieces: Vec<Piece> = parts.iter().map(|p| Piece { video: which(p.file), from: p.from, to: p.to.unwrap_or(cut::END) }).collect();

    // How long it'll be, and about how big.
    let long = |p: &Piece, videos: &[Video]| (p.to.min(videos[p.video].info.dur.max(p.from.saturating_add(1))).saturating_sub(p.from)).max(1);
    let size = match &plan {
        Some(p) => p.bytes,
        None => pieces.iter().map(|p| sizes[p.video] as f64 * (long(p, &videos) as f64 / videos[p.video].info.dur.max(1) as f64).min(1.0)).sum::<f64>() as u64,
    };
    let size = size + size / 50;
    let vault = if inside { Some(secure::vault_dir(lib)?) } else { None };
    let dir = vault.as_ref().map_or(home.dir.clone(), |v| v.1.clone());
    let times = 1 + inside as u64 + plan.is_some() as u64;
    if secure::free(&dir).is_some_and(|n| n < size * times + SPARE) {
        return Err("There isn't enough room on that drive for the new video.".into());
    }
    if wish.replace && !inside {
        room_for_old(lib, home, sizes[0], size)?;
    }

    // Of a thousand.
    let step = |what: &str, from: u64, share: u64, part: i64, of: i64| {
        (go.say)(what, [0, 1, from + (share as f64 * (part.max(0) as f64 / of.max(1) as f64).min(1.0)) as u64, 1000]);
        !(go.stop)()
    };
    let lead = if plan.is_some() { 800 } else { 0 };
    let last = (1000 - lead) * if inside { 4 } else if wish.replace { 3 } else { 0 } / 10;
    let (first, second) = ((1000 - lead - last) * 6 / 10, (1000 - lead - last) * 4 / 10);
    let _writing = Writing::to(lib, &dir)?;
    let tmp = vault::unfinished(&dir.join(&home.name))?;
    let mut how = cut::Wish { kind, turn: wish.turn.rem_euclid(4), mute: wish.mute };
    if let Some(plan) = plan {
        // From here on it's as if what was made just now had been cut: every part whole, one after another.
        let all = (plan.total * 1e6) as i64;
        let made = plan.make(&dir, &mut |t| step("Making the video", 0, lead, (t * 1e6) as i64, all))?;
        videos = made.into_iter().map(|s| { let n = s.len(); Video::open(Box::new(s), n) }).collect::<Res<_>>()?;
        for (i, (v, p)) in videos.iter_mut().zip(&mut pieces).enumerate() {
            v.for_apple();
            let from = v.points(0, 0)?.iter().find(|p| p.start && (i == 0 || p.more)).ok_or("The new video didn't come out right, so nothing was saved.")?.at;
            *p = Piece { video: i, from, to: cut::END };
        }
        how = cut::Wish { kind, turn: 0, mute: false };
    }
    let lens: Vec<i64> = pieces.iter().map(|p| long(p, &videos)).collect();
    let total: i64 = lens.iter().sum();
    let (made, sum) = if inside {
        let mut s = Lent::new(Scratch::new(&tmp)?);
        let sum = cut::cut(&mut videos, &pieces, &how, &mut s, |t| step("Cutting", lead, first, t, total))?;
        (Made::Secret(s), sum)
    } else {
        let mut f = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&tmp).map_err(|e| format!("Couldn't write to {}: {e}", dir.display()))?;
        let made = Made::Plain(tmp);
        let sum = cut::cut(&mut videos, &pieces, &how, &mut f, |t| step("Cutting", lead, first, t, total));
        let sum = sum.and_then(|s| f.sync_all().map(|_| s).map_err(err));
        drop(f); // before `made` takes it away, if it didn't work out
        (made, sum?)
    };
    // The old ones aren't needed any more, and have to be free.
    drop(videos);
    let mut back = match &made {
        Made::Plain(p) => Video::file(p)?,
        Made::Secret(s) => Video::open(Box::new(s.clone()), s.len())?,
    };
    cut::proven(&mut back, &sum, |t| step("Checking", lead + first, second, t, total))?;
    let info = back.info;
    drop(back);

    // Markers go where their moment is now.
    let (mut new_marks, mut at) = (Vec::new(), 0.0);
    let speed = wish.make.map_or(1.0, |c| c.speed);
    for (part, long) in parts.iter().zip(&lens) {
        let all = marks(&lib.db(), pics[which(part.file)].item)?;
        new_marks.extend(moved(&all, part, at, speed));
        at += *long as f64 / 1e6;
    }
    let save = Save { lib, home, made, info, marks: new_marks, before, ext, joined: ids.len() > 1, placed: false };
    let tell = |part: u64, of: u64| step(if inside { "Encrypting" } else { "Keeping the old one" }, 1000 - last, last, part as i64, of as i64);
    match (wish.replace, vault) {
        (false, None) => save.beside(),
        (false, Some(v)) => save.beside_in_vault(v, &tell),
        (true, None) => {
            let _covers = Turn::take(lib);
            save.over(&tell)
        }
        (true, Some(v)) => save.over_in_vault(v, &tell),
    }
}

/// Can it be made again like this, here? Tries it with the first moment, so the page hears before it's left.
fn ready(lib: &Lib, wish: &Wish) -> Res<()> {
    let Some(change) = wish.make else { return Ok(()) };
    if secure::running() {
        return Err(secure::BUSY.into());
    }
    make::CANCEL.store(false, Ordering::SeqCst);
    for p in &wish.parts {
        video(lib, p.file)?;
    }
    let p = video(lib, wish.parts.first().ok_or("There's nothing left to save.")?.file)?;
    let inside = p.guard == secure::ONLY || library::reach(lib, p.id)?.1.is_some();
    let dir = if inside { secure::vault_dir(lib)?.1 } else { p.dir };
    let plan = make::plan(lib, &wish.parts, wish.turn, wish.mute, change)?;
    let _writing = Writing::to(lib, &dir)?;
    plan.encoder(&dir).map(|_| ())
}

/// Where the old one is kept needs room, unless it can stay on its drive.
fn room_for_old(lib: &Lib, p: &Pic, old: u64, new: u64) -> Res<()> {
    let to = if lib.keys().is_some() { secure::vault_dir(lib)?.1 } else { lib.media(edit::OLDER) };
    if p.blob.is_some() || (lib.keys().is_none() && same_drive(&p.dir, &to)) {
        return Ok(());
    }
    // On one drive the two add up.
    let need = old + SPARE + if secure::free(&to) == secure::free(&p.dir) { new } else { 0 };
    if secure::free(&to).is_some_and(|n| n < need) {
        return Err(if lib.keys().is_some() {
            "There isn't enough room on the drive with the vault to keep the old video for 30 days. Save it as a new video instead."
        } else {
            "There isn't enough room on the drive with Hizou's library to keep the old video for 30 days. Save it as a new video instead."
        }
        .into());
    }
    Ok(())
}

/// Can a file be in both folders at once, without being there twice?
fn same_drive(a: &Path, b: &Path) -> bool {
    let _ = std::fs::create_dir_all(b);
    let (Ok(x), Ok(y)) = (vault::unfinished(&a.join("x")), vault::unfinished(&b.join("x"))) else { return false };
    probe(&x, &y, || std::fs::File::create_new(&x).ok(), || link(&x, &y), |p| { let _ = std::fs::remove_file(p); })
}

// Never clean up a name we failed to reserve.
fn probe<T>(x: &Path, y: &Path, create: impl FnOnce() -> Option<T>, connect: impl FnOnce() -> bool, mut finish: impl FnMut(&Path)) -> bool {
    let Some(created) = create() else { return false };
    let linked = connect();
    drop(created);
    finish(x);
    if linked { finish(y); }
    linked
}

#[test]
fn occupied_probe_names_stay_untouched() {
    let (x, y) = (Path::new("x"), Path::new("y"));
    assert!(!probe(x, y, || None::<()>, || panic!("no first file"), |_| panic!("not ours")));
    let mut seen = Vec::new();
    assert!(!probe(x, y, || Some(()), || false, |p| seen.push(p.to_owned())));
    assert_eq!(seen, [x]);
}

#[cfg(test)]
thread_local!(static NO_LINKS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

/// Gives a file a second name on the same drive.
fn link(from: &Path, to: &Path) -> bool {
    #[cfg(test)]
    if NO_LINKS.get() {
        return false;
    }
    std::fs::hard_link(from, to).is_ok()
}

struct Save<'a> {
    lib: &'a Lib,
    home: &'a Pic,
    made: Made,
    info: cut::Info,
    marks: Vec<Mark>,
    /// The old file's size and date when this began.
    before: Option<(u64, i64)>,
    ext: String,
    joined: bool,
    /// The new one has the old one's name now, so what was kept of the old one is all there is of it.
    placed: bool,
}

type Tell<'a> = &'a dyn Fn(u64, u64) -> bool;

impl Save<'_> {
    fn new_name(&self) -> Res<String> {
        let stem = stem(&self.home.name);
        // Not "clip clip clip".
        let word = if self.joined { " joined" } else { " clip" };
        let stem = stem.strip_suffix(word).unwrap_or(stem);
        free_name(&self.lib.db(), self.home, &format!("{stem}{word}.{}", self.ext))
    }

    /// The old one's name, unless the kind of file changes.
    fn same_name(&self) -> Res<String> {
        let p = self.home;
        if edit::ext_of(&p.name) == self.ext {
            return Ok(p.name.clone());
        }
        free_name(&self.lib.db(), p, &format!("{}.{}", stem(&p.name), self.ext))
    }

    /// The old one is still what it was when this began.
    fn unchanged(&self) -> Res<()> {
        let p = self.home;
        let now = edit::pic(self.lib, p.id)?;
        if (now.item, &now.name, &now.dir, &now.blob, now.guard) != (p.item, &p.name, &p.dir, &p.blob, p.guard) || secure::stamp(&p.dir.join(&p.name)) != self.before {
            return Err(format!("{} changed in the meantime, so nothing was saved.", p.name));
        }
        edit::may_touch(self.lib, &now)
    }

    /// What the library can say about it already. (The rest is read when its cover is made.)
    fn describe(&self, tx: &Connection, file: i64) -> Res<()> {
        let (w, h) = if self.info.turn % 2 == 1 { (self.info.h, self.info.w) } else { (self.info.w, self.info.h) };
        tx.execute("update files set w=?2,h=?3 where id=?1", params![file, w, h]).map(|_| ()).map_err(err)
    }

    /// A new entry gets the old one's tags and so on. Not its history, and it isn't a favorite yet.
    fn like(&self, tx: &Connection, item: i64) -> Res<()> {
        let old = self.home.item;
        let word = if self.joined { " (joined)" } else { " (clip)" };
        tx.execute(
            "update items as i set title=case when coalesce(o.title,'')='' then o.title else o.title||?3 end,details=o.details,date=o.date,code=o.code,director=o.director from items as o where i.id=?2 and o.id=?1",
            params![old, item, word],
        )
        .map_err(err)?;
        tx.execute("insert or ignore into item_tags(item_id,tag_id,src) select ?2,tag_id,src from item_tags where item_id=?1", [old, item]).map_err(err)?;
        tx.execute("insert or ignore into not_tags(item_id,tag_id) select ?2,tag_id from not_tags where item_id=?1", [old, item]).map_err(err)?;
        write_marks(tx, item, &self.marks)
    }

    /// As a new file in the same folder.
    fn beside(self) -> Res<i64> {
        let (lib, p) = (self.lib, self.home);
        let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
        self.still_home()?;
        let name = self.new_name()?;
        let to = p.dir.join(&name);
        let Made::Plain(tmp) = &self.made else { return Err("Nothing was made.".into()) };
        vault::move_new(tmp, &to).map_err(|e| format!("Couldn't write {}: {e}", to.display()))?;
        let id = new_file(lib, p, VIDEO, &to, &name, |tx, id, item| {
            self.describe(tx, id)?;
            self.like(tx, item)
        })?;
        Ok(id)
    }

    /// Is the folder still what it was, for a new file? It may have been locked or made private.
    fn still_home(&self) -> Res<()> {
        let now = edit::pic(self.lib, self.home.id)?;
        if (now.folder, now.guard, &now.root) != (self.home.folder, self.home.guard, &self.home.root) {
            return Err(format!("The folder of {} changed in the meantime, so nothing was saved.", self.home.name));
        }
        edit::may_touch(self.lib, &now)
    }

    /// Encrypts what was made and reads it back. Gives the encrypted file's name and details.
    fn seal(&self, (vault_id, dir): &(i64, PathBuf), name: &str, tell: Tell) -> Res<(String, PathBuf, vault::Meta)> {
        let keys = self.lib.keys().ok_or("The vault is shut.")?;
        let Made::Secret(s) = &self.made else { return Err("Nothing was made.".into()) };
        let (mut s, size, now) = (s.clone(), s.len(), db::now());
        std::io::Seek::rewind(&mut s).map_err(err)?;
        let meta = vault::Meta { path: self.home.dir.join(name).to_string_lossy().into_owned(), root: self.home.root.clone(), size, mtime: now, btime: Some(now), sha256: String::new() };
        let (made, meta) = vault::seal_read(&keys, &mut s, meta, dir, &mut |n| tell(n / 2, size))?;
        let at = vault::place(dir, &made);
        match vault::check(&keys, &at, &mut |n| tell(size / 2 + n / 2, size)) {
            Ok(m) if m == meta => Ok((format!("{vault_id}/{made}"), at, meta)),
            bad => {
                self.unsealed(&format!("{vault_id}/{made}"), &at);
                Err(bad.err().unwrap_or("The new video couldn't be encrypted properly, so nothing was saved.".into()))
            }
        }
    }

    /// An encrypted file that was made just now isn't needed after all. Only if nothing knows of it.
    fn unsealed(&self, blob: &str, at: &Path) {
        if matches!(secure::in_use(&self.lib.db(), blob), Ok(false)) {
            let _ = std::fs::remove_file(at);
        }
    }

    /// As a new file that only Hizou has.
    fn beside_in_vault(self, vault: (i64, PathBuf), tell: Tell) -> Res<i64> {
        let lib = self.lib;
        let name = self.new_name()?;
        let (blob, at, meta) = self.seal(&vault, &name, tell)?;
        let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
        let known = self.still_home().and_then(|_| {
            let mut db = lib.db();
            // (Looking through the folders just now, Hizou may have come across it already.)
            secure::take_in(&mut db, &blob, &meta)?;
            db.query_row("select id,item_id from files where blob=?1", [&blob], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).map_err(|_| "The new video couldn't be added to the library, so nothing was saved.".to_string())
        });
        let (id, item) = known.inspect_err(|_| self.unsealed(&blob, &at))?;
        let mut db = lib.db();
        let tx = db.transaction().map_err(err)?;
        self.describe(&tx, id)?;
        self.like(&tx, item)?;
        tx.commit().map_err(err)?;
        drop(db);
        crate::safe::keep(lib);
        Ok(id)
    }

    /// The library hears that the file isn't the same video any more. Its tags, plays and favorite stay.
    fn changed(&self, tx: &Connection) -> Res<i64> {
        let item = edit::made_again(tx, self.home)?;
        self.describe(tx, self.home.id)?;
        if item == self.home.item {
            tx.execute("delete from markers where item_id=?1", [item]).map_err(err)?;
            tx.execute("update items set resume=0 where id=?1", [item]).map_err(err)?;
        }
        write_marks(tx, item, &self.marks)?;
        Ok(item)
    }

    /// The old one's cover, preview and marker clips can show what was cut away.
    fn forget_pictures(&self, item: i64, marks: &[i64]) {
        if item != self.home.item {
            return; // they belong to its copies now
        }
        let all = [format!("cover/{item}.jpg"), format!("preview/{item}.mp4"), format!("sprite/{item}.jpg"), format!("sprite/{item}.vtt")];
        for rel in all.into_iter().chain(marks.iter().map(|m| format!("marker/{m}.mp4"))) {
            let _ = std::fs::remove_file(self.lib.media(&rel));
            let _ = std::fs::remove_file(self.lib.media(&format!("{rel}.{}", db::PICTURE)));
        }
    }

    fn old_marks(&self) -> Res<Vec<i64>> {
        Ok(marks(&self.lib.db(), self.home.item)?.iter().map(|m| m.id).collect())
    }

    /// In the place of an ordinary file, which is put away first.
    fn over(mut self, tell: Tell) -> Res<i64> {
        let (lib, p) = (self.lib, self.home);
        self.unchanged()?;
        let path = p.dir.join(&p.name);
        // Through a link, the real file is changed and the link stays.
        let real = if std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_symlink()) { std::fs::canonicalize(&path).map_err(err)? } else { path };
        // Its encrypted copy is the older version, if it's exactly this video. Otherwise it's kept now.
        // That can take a while, so nothing else is held up by it.
        let copied = p.blob.is_some() && secure::holds(lib, p.id, &real);
        let old = if copied { Old::Copied } else { put_away(lib, p, &real, tell)? };
        let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
        let done = self.over_now(&real);
        if !self.placed {
            old.not_needed(lib);
        }
        let (_to, item, marks) = done?;
        self.forget_pictures(item, &marks);
        if p.guard == secure::COPY && lib.keys().is_some() {
            let _ = secure::encrypt_now(lib, p.id); // if not now, then with the next round
        }
        #[cfg(mobile)]
        crate::phone::own::known(&[_to, real]);
        Ok(p.id)
    }

    fn over_now(&mut self, real: &Path) -> Res<(PathBuf, i64, Vec<i64>)> {
        let (lib, p) = (self.lib, self.home);
        self.unchanged()?;
        let name = self.same_name()?;
        let to = if name == p.name { real.to_path_buf() } else { real.with_file_name(&name) };
        if to != real && std::fs::symlink_metadata(&to).is_ok() {
            return Err(format!("There's already a file called {name} beside the one this links to, so nothing was saved."));
        }
        let marks = self.old_marks()?;
        let Made::Plain(made) = &self.made else { return Err("Nothing was made.".into()) };
        // Through a link it can be another drive, and renaming only works on one.
        let mut tmp = made.clone();
        let mut _there = None;
        if tmp.parent() != to.parent() {
            tmp = vault::unfinished(&to)?;
            _there = Some(Writing::to(lib, to.parent().unwrap_or(Path::new("")))?);
            copy_proven(made, &tmp, &mut |_| true)?;
        }
        // Over the old one, in one step. (A player or a virus scanner may still be letting go of it.) Another
        // program may be saving it at any moment, so nobody can while it's looked at for the last time.
        let size = tmp.metadata().map_err(err)?.len();
        let mut tries = 0;
        let still = loop {
            let one = vault::open_still(real).and_then(|still| {
                let changed = self.unchanged();
                if changed.is_err() {
                    return Ok(Err(changed));
                }
                if to != real {
                    // Under a new name, and never in the place of a file that got there meanwhile.
                    let Err(e) = vault::move_new(&tmp, &to) else { return Ok(Ok(Some(still))) };
                    return match (std::fs::symlink_metadata(&tmp).is_ok(), std::fs::symlink_metadata(&to)) {
                        // Moved, only not flushed.
                        (false, Ok(m)) if m.len() == size => Ok(Ok(Some(still))),
                        (_, Ok(_)) => Ok(Err(Err(format!("There's a new file called {name} in the folder, so nothing was saved.")))),
                        // Somebody took the new one away. The old one stays where it is.
                        (false, Err(_)) => Ok(Err(Err("The new video is gone, so nothing was changed. A virus scanner may have taken it away.".into()))),
                        (true, Err(_)) => Err(e),
                    };
                }
                if std::fs::rename(&tmp, &to).is_ok() {
                    return Ok(Ok(Some(still)));
                }
                // Some drives (exFAT) don't replace a file that's open, also not by us.
                drop(still);
                let changed = self.unchanged();
                if changed.is_err() {
                    return Ok(Err(changed));
                }
                std::fs::rename(&tmp, &to).map(|_| Ok(None))
            });
            match one {
                Ok(Ok(still)) => break still,
                Ok(Err(changed)) => {
                    let _ = std::fs::remove_file(&tmp);
                    changed?;
                }
                Err(e) => {
                    tries += 1;
                    if tries > 20 {
                        let _ = std::fs::remove_file(&tmp);
                        return Err(format!("Couldn't save {}: {e}. Another program may be using it.", to.display()));
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
        };
        self.placed = true;
        let _ = std::fs::OpenOptions::new().write(true).open(&to).and_then(|f| f.sync_all());
        if to != real {
            // It's kept, so the one with the old kind of file can go.
            let _ = std::fs::remove_file(real);
        }
        drop(still);
        let m = std::fs::metadata(&to).map_err(err)?;
        let mut db = lib.db();
        let tx = db.transaction().map_err(err)?;
        // The encrypted copy is of the video before. It waits in the vault's bin.
        secure::retire(&tx, p.id, true)?;
        tx.execute("update files set name=?2,size=?3,mtime=?4,btime=?5,original=1,missing=0 where id=?1", params![p.id, name, m.len() as i64, edit::ms(m.modified()), edit::created(&m)]).map_err(err)?;
        let item = self.changed(&tx)?;
        tx.commit().map_err(err)?;
        Ok((to, item, marks))
    }

    /// In the place of one that only Hizou has. The old encrypted one goes to the vault's bin.
    fn over_in_vault(self, vault: (i64, PathBuf), tell: Tell) -> Res<i64> {
        let (lib, p) = (self.lib, self.home);
        self.unchanged()?;
        let name = self.same_name()?;
        let (blob, at, meta) = self.seal(&vault, &name, tell)?;
        // Nothing may still be making covers of the old one.
        let _covers = Turn::take(lib);
        let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
        let saved = self.unchanged().and_then(|_| self.old_marks()).and_then(|marks| {
            let mut db = lib.db();
            // While it was being encrypted, Hizou may have taken it for a new file (secure::adopt).
            let tx = db.transaction().map_err(err)?;
            let twin: Option<(i64, i64)> = tx.query_row("select id,item_id from files where blob=?1 and id<>?2", params![blob, p.id], |r| Ok((r.get(0)?, r.get(1)?))).ok();
            if let Some((file, item)) = twin {
                tx.execute("delete from files where id=?1", [file]).map_err(err)?;
                tx.execute("delete from items where id=?1 and not exists(select 1 from files where item_id=?1)", [item]).map_err(err)?;
            }
            secure::newer(&tx)?;
            secure::retire(&tx, p.id, true)?;
            tx.execute("update files set blob=?2,name=?3,size=?4,mtime=?5,btime=?5,original=0,missing=0 where id=?1", params![p.id, blob, name, meta.size as i64, meta.mtime]).map_err(err)?;
            let item = self.changed(&tx)?;
            tx.commit().map_err(err)?;
            Ok((item, marks))
        });
        let (item, marks) = saved.inspect_err(|_| self.unsealed(&blob, &at))?;
        crate::safe::keep(lib);
        self.forget_pictures(item, &marks);
        Ok(p.id)
    }
}

/// The library gets a file that's in its folder already, with an entry of its own.
fn new_file(lib: &Lib, p: &Pic, kind: i64, to: &Path, name: &str, more: impl FnOnce(&Connection, i64, i64) -> Res<()>) -> Res<i64> {
    let m = std::fs::metadata(to).map_err(err)?;
    let id = {
        let mut db = lib.db();
        let tx = db.transaction().map_err(err)?;
        tx.execute("insert into items(kind,added) values(?1,?2)", [kind, db::now()]).map_err(err)?;
        let item = tx.last_insert_rowid();
        tx.execute(
            "insert into files(item_id,main,folder_id,name,size,mtime,btime,added) values(?1,1,?2,?3,?4,?5,?6,?7)",
            params![item, p.folder, name, m.len() as i64, edit::ms(m.modified()), edit::created(&m), db::now()],
        )
        .map_err(err)?;
        let id = tx.last_insert_rowid();
        more(&tx, id, item)?;
        tx.commit().map_err(err)?;
        id
    };
    if p.guard == secure::COPY && lib.keys().is_some() {
        let _ = secure::encrypt_now(lib, id); // if not now, then with the next round
    }
    #[cfg(mobile)]
    crate::phone::own::written(Some(to), true);
    Ok(id)
}

/* ---------- the old one ---------- */

/// Where the old video is kept.
enum Old {
    /// Its encrypted copy is exactly it.
    Copied,
    /// In `media/older`.
    Kept(PathBuf),
    /// Encrypted in the vault, just now.
    Sealed { blob: String, at: PathBuf },
}

impl Old {
    /// Nothing was replaced after all, so the old one is still where it was.
    fn not_needed(&self, lib: &Lib) {
        match self {
            Old::Copied => {}
            Old::Kept(p) => drop(std::fs::remove_file(p)),
            Old::Sealed { blob, at } => unlist(lib, blob, at),
        }
    }
}

/// Deletes an encrypted older version that isn't needed. If another program has it open, it stays on the
/// list as one that goes as soon as possible (secure::empty_trash): a file that nobody knows would be taken
/// for the video's encrypted copy.
fn unlist(lib: &Lib, blob: &str, at: &Path) {
    let db = lib.db();
    if !matches!(secure::in_use(&db, blob), Ok(false)) || db.execute("update vault_trash set at=0 where blob=?1", [blob]).is_err() {
        return;
    }
    if std::fs::remove_file(at).is_ok() || std::fs::symlink_metadata(at).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
        let _ = db.execute("delete from vault_trash where blob=?1", [blob]);
    }
}

/// Keeps the video at `real` as it is, as an older version of `p`, and makes sure it's whole.
fn put_away(lib: &Lib, p: &Pic, real: &Path, tell: Tell) -> Res<Old> {
    let size = real.metadata().map_err(err)?.len();
    if lib.keys().is_some() {
        // With Maximum security on, it's never in Hizou's folder as it is.
        let (blob, at) = seal_old(lib, real, &p.dir.join(&p.name), &p.root, (p.id, db::now()), &mut |n| tell(n, size))?;
        return Ok(Old::Sealed { blob, at });
    }
    let ext = edit::ext_of(&p.name);
    let ext = if ext.is_empty() || !ext.bytes().all(|b| b.is_ascii_alphanumeric()) { "bin".to_string() } else { ext };
    std::fs::create_dir_all(lib.media(edit::OLDER)).map_err(err)?;
    let mut now = db::now();
    let to = loop {
        let to = lib.media(&format!("{}/{}.{now}.{ext}", edit::OLDER, p.id));
        if std::fs::symlink_metadata(&to).is_err() {
            break to;
        }
        now += 1;
    };
    // On the same drive it's only a second name for the same file, which stays when the first one goes.
    if !link(real, &to) {
        let tmp = to.with_extension("partial");
        copy_proven(real, &tmp, &mut |n| tell(n, size))?;
        edit::Dates::of(&real.metadata().map_err(err)?).give_to(&tmp);
        vault::move_new(&tmp, &to).map_err(err).inspect_err(|_| drop(std::fs::remove_file(&tmp)))?;
    }
    if to.metadata().map(|m| m.len()).ok() != Some(size) {
        let _ = std::fs::remove_file(&to);
        return Err("The old video couldn't be kept, so nothing was changed.".into());
    }
    Ok(Old::Kept(to))
}

/// Encrypts a file that's being put away as an older version of `of` (a file, since when), and reads it
/// back. It's on the bin's list before it's there: cut off in between, Hizou would take it for the file's
/// encrypted copy, and the folder for an encrypted one. Until it was read back, the list says that it's to
/// go (0), so the next start clears it away.
pub fn seal_old(lib: &Lib, from: &Path, home: &Path, root: &str, of: (i64, i64), go: &mut dyn FnMut(u64) -> bool) -> Res<(String, PathBuf)> {
    let keys = lib.keys().ok_or("The vault is shut.")?;
    let (vault_id, dir) = secure::vault_dir(lib)?;
    let half = from.metadata().map_err(err)?.len() / 2;
    let told = std::cell::RefCell::new(String::new());
    let forget = || unlist(lib, &told.borrow(), &vault::place(&dir, told.borrow().split_once('/').map_or("", |b| b.1)));
    let (name, meta) = vault::seal_told(&keys, from, home, root, &dir, &mut |n| go(n / 2), &mut |name| {
        *told.borrow_mut() = format!("{vault_id}/{name}");
        lib.db().execute("insert into vault_trash(blob,file_id,at,replaced) values(?1,?2,0,1)", params![*told.borrow(), of.0]).map(|_| ()).map_err(err)
    })
    .inspect_err(|_| if !told.borrow().is_empty() { forget() })?;
    let at = vault::place(&dir, &name);
    match vault::check(&keys, &at, &mut |n| go(half + n / 2)) {
        Ok(m) if m == meta && lib.db().execute("update vault_trash set at=?2 where blob=?1", params![*told.borrow(), of.1]) == Ok(1) => Ok((told.take(), at)),
        bad => {
            forget();
            Err(bad.err().unwrap_or("The old video couldn't be kept, so nothing was changed.".into()))
        }
    }
}

/// Copies a file of any size, and reads the copy back. `to` mustn't be there yet.
pub fn copy_proven(from: &Path, to: &Path, go: &mut dyn FnMut(u64) -> bool) -> Res<()> {
    use std::io::{Seek, Write};
    let write = |e: std::io::Error| format!("Couldn't write {}: {e}", to.display());
    let read = |e: std::io::Error| format!("Couldn't read {}: {e}", from.display());
    let mut a = vault::open_held(from).map_err(read)?;
    let mut b = std::fs::OpenOptions::new().write(true).create_new(true).open(to).map_err(write)?;
    let mut copy = || {
        let (mut buf, mut n) = (vec![0u8; 1 << 20], 0);
        loop {
            let k = vault::fill(&mut a, &mut buf).map_err(read)?;
            if k == 0 {
                return b.sync_all().map_err(write);
            }
            b.write_all(&buf[..k]).map_err(write)?;
            n += k as u64;
            if !go(n) {
                return Err(vault::STOPPED.into());
            }
        }
    };
    let done = copy();
    drop(b);
    let mut same = || Ok::<_, String>(a.rewind().map_err(read).and_then(|_| vault::sha256(&mut a, &mut |_| true))? == vault::sha256_on_disk(to)?);
    let done = done.and_then(|_| same()).and_then(|same| if same { Ok(()) } else { Err(format!("{} wasn't written properly.", to.display())) });
    if done.is_err() {
        let _ = std::fs::remove_file(to);
    }
    done
}

/* ---------- a frame as a picture ---------- */

/// Saves what the player shows at a moment (a JPEG) as a picture beside the video. Where only Hizou keeps
/// the video or what's in the folder, it's encrypted straight away. Gives the new file's number.
pub fn save_frame(lib: &Lib, id: i64, at: f64, jpg: &[u8]) -> Res<i64> {
    if secure::running() {
        return Err(secure::BUSY.into());
    }
    let p = video(lib, id)?;
    let sealed = library::reach(lib, id)?.1.is_some();
    let _turn = lib.files.lock().unwrap_or_else(|e| e.into_inner());
    let t = at.max(0.0) as u64;
    let clock = if t >= 3600 { format!("{}.{:02}.{:02}", t / 3600, t / 60 % 60, t % 60) } else { format!("{}.{:02}", t / 60, t % 60) };
    let name = free_name(&lib.db(), &p, &format!("{} at {clock}.jpg", stem(&p.name)))?;
    let to = p.dir.join(&name);
    if sealed || p.guard == secure::ONLY {
        secure::seal_new(lib, &to, &p.root, jpg, edit::Dates::now())?;
        return lib.db().query_row("select id from files where folder_id=?1 and name=?2", params![p.folder, name], |r| r.get(0)).map_err(err);
    }
    let _writing = Writing::to(lib, &p.dir)?;
    let tmp = vault::unfinished(&to)?;
    let made = (|| {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(jpg)?;
        f.sync_all()?;
        drop(f);
        vault::move_new(&tmp, &to)
    })();
    if let Err(e) = made {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("Couldn't write {}: {e}", to.display()));
    }
    new_file(lib, &p, db::IMAGE, &to, &name, |_, _, _| Ok(()))
}

/* ---------- for the page ---------- */

#[derive(Serialize)]
pub struct Look {
    dur: i64,
    /// TS files can't be turned.
    turns: bool,
    w: i32,
    h: i32,
    turn: i32,
    sounds: i32,
    subs: i32,
    /// The places around the beginning. The first one is where the video can begin.
    points: Vec<cut::Point>,
    /// The new video will be encrypted, and only Hizou has it.
    secret: bool,
    /// Only by making it again (make.rs).
    again: bool,
}

/// What the page needs to begin: whether Hizou can cut this one at all, and how it is.
#[tauri::command(async)]
pub fn cut_look(lib: State<Lib>, id: i64) -> Res<Look> {
    let p = video(&lib, id)?;
    make::CANCEL.store(false, Ordering::SeqCst);
    let whole = opened(&lib, id).and_then(|(mut v, sealed, _)| {
        let i = v.info;
        let points = v.points(0, 0)?;
        if i.dur <= 0 || !points.iter().any(|p| p.start) {
            return Err(cut::KIND.into());
        }
        Ok(Look { dur: i.dur, turns: i.kind != cut::TS, w: i.wide, h: i.h, turn: i.turn, sounds: i.sounds, subs: i.subs, points, secret: sealed || p.guard == secure::ONLY, again: false })
    });
    let Err(why) = whole else { return whole };
    let f = make::look(&lib, id).map_err(|_| why)?;
    Ok(Look {
        dur: (f.dur * 1e6) as i64,
        turns: true,
        w: f.w as i32,
        h: f.h as i32,
        turn: f.turn,
        sounds: f.sounds.len() as i32,
        subs: f.subs as i32,
        points: vec![cut::Point { at: 0, start: true, more: false, end: false }],
        secret: p.guard == secure::ONLY || library::reach(&lib, id)?.1.is_some(),
        again: true,
    })
}

/// The picture at a moment, to choose a part of it. No bigger than a screen.
#[tauri::command(async)]
pub fn cut_still(lib: State<Lib>, id: i64, at: f64) -> Res<tauri::ipc::Response> {
    video(&lib, id)?;
    let (path, sealed) = library::reach(&lib, id)?;
    let img = crate::eye::still(id, sealed.is_none().then_some(path.as_path()), at).ok_or("Hizou couldn't get a picture from this video.")?;
    let img = image::DynamicImage::ImageRgb8(img);
    let img = if img.width().max(img.height()) > 1600 { img.resize(1600, 1600, image::imageops::FilterType::Triangle) } else { img };
    let mut jpg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 88).encode_image(&img.to_rgb8()).map_err(err)?;
    Ok(tauri::ipc::Response::new(jpg))
}

/// Where it can be cut between two moments (two minutes at most), with at least one place before and after.
#[tauri::command(async)]
pub fn cut_points(lib: State<Lib>, id: i64, from: i64, to: i64) -> Res<Vec<cut::Point>> {
    video(&lib, id)?;
    opened(&lib, id)?.0.points(from, to.min(from.saturating_add(120_000_000)))
}

/// Do these fit together as they are? Gives each of them whole, from where it can begin.
#[tauri::command(async)]
pub fn cut_fits(lib: State<Lib>, ids: Vec<i64>, mute: bool) -> Res<Vec<Part>> {
    fits(&lib, &ids, mute)
}

pub fn fits(lib: &Lib, ids: &[i64], mute: bool) -> Res<Vec<Part>> {
    if ids.len() > MOST {
        return Err(format!("Up to {MOST} videos can be joined at once."));
    }
    let mut first: Option<Video> = None;
    let mut out = Vec::new();
    for id in ids {
        let name = video(lib, *id)?.name;
        let (mut v, ..) = opened(lib, *id).map_err(|e| format!("{name}: {e}"))?;
        if first.as_ref().is_some_and(|f| !f.fits(&v, mute)) {
            return Err(format!("{name} doesn't fit. {}", cut::NO_MATCH));
        }
        let at = v.points(0, 0)?.iter().find(|p| p.start && (first.is_none() || p.more)).ok_or_else(|| format!("{name} can't be joined without making it again."))?.at;
        out.push(Part { file: *id, from: at, to: None });
        first.get_or_insert(v);
    }
    Ok(out)
}

/// Opens it in the player, for the page to show in its own place.
#[tauri::command(async)]
pub fn cut_open(app: AppHandle, lib: State<Lib>, id: i64) -> Res<()> {
    video(&lib, id)?;
    crate::player::start(&app)?.cut(&app, id)
}

/// Where the video is: x, y, width and height, in parts of the window.
#[tauri::command]
pub fn cut_place(app: AppHandle, at: [f64; 4]) {
    if let Some(p) = crate::player::get(&app) {
        p.place(at);
    }
}

/// Shows only this part of the turned picture.
#[tauri::command(async)]
pub fn cut_crop(app: AppHandle, crop: Option<[f64; 4]>, turn: i32) {
    if let Some(p) = crate::player::get(&app) {
        p.cut_crop(crop, turn);
    }
}

#[tauri::command(async)]
pub fn cut_do(app: AppHandle, what: String, value: f64) -> Res<()> {
    crate::player::get(&app).map_or(Ok(()), |p| p.cut_do(&app, &what, value))
}

/// Saves the picture at a moment beside the video. Gives its name.
#[tauri::command(async)]
pub fn cut_frame(lib: State<Lib>, id: i64, at: f64) -> Res<String> {
    let (path, sealed) = library::reach(&lib, id)?;
    let img = crate::eye::still(id, sealed.is_none().then_some(path.as_path()), at).ok_or("Hizou couldn't get a picture from this video.")?;
    let mut jpg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 95).encode_image(&img).map_err(err)?;
    let new = save_frame(&lib, id, at, &jpg)?;
    let name = lib.db().query_row("select name from files where id=?1", [new], |r| r.get(0)).map_err(err)?;
    Ok(name)
}

/// While `cut_save` still tries whether it can be done: the page doesn't want to wait.
#[tauri::command]
pub fn cut_cancel() {
    make::CANCEL.store(true, Ordering::SeqCst);
}

/// `save`, and what was chosen for it stays written down until it's done (kept.rs).
fn kept(lib: &Lib, wish: &Wish, go: &Go) -> Res<i64> {
    let files: Vec<i64> = wish.parts.iter().map(|p| p.file).collect();
    kept::while_made(lib, &files, || save(lib, wish, go), |r| match r {
        Ok(_) => Some(true),
        Err(e) if e == vault::STOPPED => None,
        Err(_) => Some(false),
    })
}

/// Makes it in the background. The page hears "vault" and "vault-done", as with every long job.
#[tauri::command(async)]
pub fn cut_save(app: AppHandle, lib: State<Lib>, wish: Wish) -> Res<()> {
    ready(&lib, &wish)?;
    if make::CANCEL.swap(false, Ordering::SeqCst) {
        return Err(vault::STOPPED.into());
    }
    secure::start(&app, if wish.replace { "cut-over" } else { "cut" }, move |lib, go| match kept(lib, &wish, go) {
        Ok(id) => Ok(Sum { done: 1, made: Some(id), ..Default::default() }),
        Err(e) if e == vault::STOPPED => Ok(Sum { stopped: true, ..Default::default() }),
        Err(e) => Err(e),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cut::tests::make;
    use crate::secure::{COPY, ONLY};
    use crate::trash;
    use crate::vault::KeyFile;
    use std::sync::Arc;

    const QUIET: Go = Go { say: &|_, _| {}, stop: &|| false };
    const X264: &[&str] = &["-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-g", "30", "-bf", "3", "-c:a", "aac"];

    struct Set {
        base: PathBuf,
        lib: Lib,
        pics: PathBuf,
    }

    /// A folder with two videos that fit together, one of them with a tag, a title, markers and a cover.
    fn set(name: &str) -> Set {
        NO_LINKS.set(false);
        let base = std::env::temp_dir().join(format!("hizou-clip-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let pics = base.join("pics");
        make(&pics, "day.mp4", X264);
        make(&pics, "night.mp4", &[X264, &["-metadata", "title=other"]].concat());
        let lib = Lib::open(&base.join("data")).unwrap();
        lib.db().execute("insert into roots(path) values(?1)", [pics.to_string_lossy()]).unwrap();
        scan(&lib);
        let s = Set { base, lib, pics };
        let day = n(&s.lib, "select item_id from files where name='day.mp4'");
        s.lib.db()
            .execute_batch(&format!(
                "update items set media={}|7,favorite=1,title='A day',resume=4 where id={day};
                 insert into tags(name) values('beach'); insert into item_tags(item_id,tag_id) values({day},1);
                 insert into plays(item_id,at) values({day},5);
                 insert into markers(item_id,title,at,until) values({day},'early',1,2),({day},'kept',4,5.5),({day},'long',5.5,9.5),({day},'late',9,null);",
                db::TRIED
            ))
            .unwrap();
        for rel in [format!("cover/{day}.jpg"), format!("preview/{day}.mp4"), format!("sprite/{day}.jpg"), "marker/1.mp4".into()] {
            std::fs::write(s.lib.media(&rel), b"shows what was cut away").unwrap();
        }
        s
    }
    fn scan(lib: &Lib) -> crate::scan::Summary {
        crate::scan::run(lib, &|_, _, _| {}).unwrap()
    }
    fn n(lib: &Lib, sql: &str) -> i64 {
        lib.db().query_row(sql, [], |r| r.get(0)).unwrap()
    }
    fn id(s: &Set, name: &str) -> i64 {
        n(&s.lib, &format!("select id from files where name='{name}'"))
    }
    fn item(s: &Set, file: i64) -> i64 {
        n(&s.lib, &format!("select item_id from files where id={file}"))
    }
    fn on(s: &Set, guard: i64) {
        let (file, keys) = KeyFile::create("a good password", "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01").unwrap();
        secure::encrypt_library(&s.lib, &file, Arc::new(keys)).unwrap();
        secure::tidy(&s.lib, &|_, _, _| {}, &|| false).unwrap();
        secure::use_dir(&s.lib, &s.base.join("vault")).unwrap();
        s.lib.db().execute("update roots set guard=?1", [guard]).unwrap();
        if guard > 0 {
            s.lib.db().execute_batch("update items set media=71; update files set dur=10").unwrap();
            assert_eq!(secure::encrypt(&s.lib, &QUIET).unwrap().done, 2);
        }
        if guard == ONLY {
            assert_eq!(secure::remove_originals(&s.lib, 0, true, &QUIET).unwrap().done, 2);
        }
    }
    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }
    /// From 3 s to 7 s.
    fn middle(file: i64, replace: bool) -> Wish {
        Wish { parts: vec![Part { file, from: 3_000_000, to: Some(7_000_000) }], turn: 0, mute: false, replace, make: None }
    }
    fn markers(s: &Set, item: i64) -> Vec<(String, f64, Option<f64>)> {
        marks(&s.lib.db(), item).unwrap().into_iter().map(|m| (m.title, m.at, m.until)).collect()
    }
    fn kept() -> Vec<(String, f64, Option<f64>)> {
        vec![("kept".into(), 1.0, Some(2.5)), ("long".into(), 2.5, Some(4.0))]
    }
    fn dur(lib: &Lib, file: i64) -> f64 {
        opened(lib, file).unwrap().0.info.dur as f64 / 1e6
    }
    fn bin(s: &Set) -> Vec<trash::Entry> {
        trash::list(&s.lib).unwrap().0
    }
    fn restore(s: &Set, key: &str) -> trash::Done {
        trash::restore(&s.lib, &[key.to_string()], &|_| Vec::new()).unwrap()
    }
    /// Every file below a folder that holds 40 bytes from the middle of a video.
    fn readable(dir: &Path, video: &[u8]) -> Vec<PathBuf> {
        let at = video.windows(4).position(|w| w == b"mdat").unwrap();
        // Several places of the part that stays, because the rest isn't in every file.
        let some: Vec<&[u8]> = (0..40).map(|i| at + 4000 + i * (video.len() - at - 8000) / 40).map(|a| &video[a..a + 40]).collect();
        let mut out = Vec::new();
        let mut dirs = vec![dir.to_path_buf()];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                if e.path().is_dir() {
                    dirs.push(e.path());
                } else if std::fs::read(e.path()).is_ok_and(|b| some.iter().any(|p| b.windows(40).any(|w| w == *p))) {
                    out.push(e.path());
                }
            }
        }
        out
    }

    #[test]
    fn a_new_clip_comes_beside_and_the_old_video_isnt_touched() {
        let s = set("beside");
        let day = id(&s, "day.mp4");
        let before = std::fs::read(s.pics.join("day.mp4")).unwrap();
        let new = save(&s.lib, &middle(day, false), &QUIET).unwrap();
        assert_eq!(names(&s.pics), ["day clip.mp4", "day.mp4", "night.mp4"]);
        assert_eq!(std::fs::read(s.pics.join("day.mp4")).unwrap(), before);
        assert_eq!(new, id(&s, "day clip.mp4"));
        assert!((dur(&s.lib, new) - 4.0).abs() < 0.1, "{}", dur(&s.lib, new));
        let i = item(&s, new);
        assert_ne!(i, item(&s, day));
        assert_eq!(markers(&s, i), kept());
        assert_eq!(markers(&s, item(&s, day)).len(), 4);
        assert_eq!(n(&s.lib, &format!("select count(*) from item_tags where item_id={i}")), 1);
        assert_eq!(n(&s.lib, &format!("select count(*) from items where id={i} and title='A day (clip)' and favorite=0 and resume=0 and media=0")), 1);
        assert_eq!(n(&s.lib, &format!("select count(*) from plays where item_id={i}")), 0);
        assert_eq!(n(&s.lib, &format!("select w*1000+h from files where id={new}")), 320_180);
        // The library knows all about it already, and nothing is left over.
        assert_eq!(scan(&s.lib), crate::scan::Summary::default());
        assert!(bin(&s).is_empty() && s.lib.meta(CUTTING).is_none());
        // A second one gets another name, also when it's made from the first. Turned, it's as wide as it was high.
        let again = save(&s.lib, &Wish { parts: vec![Part { file: new, from: 0, to: None }], turn: 1, mute: true, replace: false, make: None }, &QUIET).unwrap();
        assert_eq!(again, id(&s, "day clip (2).mp4"));
        assert_eq!(n(&s.lib, &format!("select w*1000+h from files where id={again}")), 180_320);
        assert_eq!(opened(&s.lib, again).unwrap().0.info.sounds, 0);
        assert_eq!(markers(&s, item(&s, again)), kept());
        let _ = std::fs::remove_dir_all(s.base);
    }

    #[test]
    fn one_that_takes_the_old_ones_place_leaves_it_in_the_bin() {
        for links in [true, false] {
            let s = set(&format!("over-{links}"));
            NO_LINKS.set(!links); // as if Hizou's library were on another drive
            let day = id(&s, "day.mp4");
            let before = std::fs::read(s.pics.join("day.mp4")).unwrap();
            assert_eq!(save(&s.lib, &middle(day, true), &QUIET).unwrap(), day);
            assert_eq!(names(&s.pics), ["day.mp4", "night.mp4"]);
            assert!((dur(&s.lib, day) - 4.0).abs() < 0.1);
            let i = item(&s, day);
            assert_eq!(markers(&s, i), kept());
            // Its tags, plays and favorite stay. Its cover is made again, and the old one shows nobody what's gone.
            assert_eq!(n(&s.lib, &format!("select cast(favorite*100+resume*10+media as integer) from items where id={i}")), 100);
            assert_eq!(n(&s.lib, &format!("select (select count(*) from item_tags where item_id={i})+(select count(*) from plays where item_id={i})")), 2);
            for rel in ["cover", "preview", "sprite", "marker"] {
                assert!(names(&s.lib.media(rel)).is_empty(), "{rel}");
            }
            assert_eq!(scan(&s.lib), crate::scan::Summary::default());
            // The old one waits, whole, and comes back beside the new one.
            let b = bin(&s);
            assert_eq!(b.len(), 1);
            assert!(b[0].video && b[0].older && b[0].here && b[0].name == "day.mp4" && b[0].size == before.len() as i64);
            assert!(trash::picture(&s.lib, &b[0].key, 300).unwrap_err().contains("restored"));
            assert_eq!(std::fs::read(s.lib.media(edit::OLDER).join(&names(&s.lib.media(edit::OLDER))[0])).unwrap(), before);
            assert_eq!(restore(&s, &b[0].key).done, 1);
            assert_eq!(names(&s.pics), ["day (2).mp4", "day.mp4", "night.mp4"]);
            assert_eq!(std::fs::read(s.pics.join("day (2).mp4")).unwrap(), before);
            assert!(bin(&s).is_empty() && names(&s.lib.media(edit::OLDER)).is_empty());
            assert_eq!(scan(&s.lib).added, 1);
            let _ = std::fs::remove_dir_all(s.base);
        }
    }

    #[test]
    fn whatever_goes_wrong_the_old_video_stays() {
        let s = set("wrong");
        let day = id(&s, "day.mp4");
        let at = s.pics.join("day.mp4");
        let before = std::fs::read(&at).unwrap();
        let as_before = |what: &str| {
            assert_eq!(std::fs::read(&at).unwrap(), before, "{what}");
            assert_eq!(names(&s.pics), ["day.mp4", "night.mp4"], "{what}");
            assert!(bin(&s).is_empty() && names(&s.lib.media(edit::OLDER)).is_empty() && s.lib.meta(CUTTING).is_none(), "{what}");
            assert_eq!(n(&s.lib, "select count(*) from files"), 2, "{what}");
            assert_eq!(markers(&s, item(&s, day)).len(), 4, "{what}");
            assert_eq!(scan(&s.lib), crate::scan::Summary::default(), "{what}");
        };
        // Stopped while it's cut, checked, or the old one is kept.
        NO_LINKS.set(true);
        for word in ["Cutting", "Checking", "Keeping"] {
            let now = std::sync::atomic::AtomicBool::new(false);
            let go = Go { say: &|w, _| if w.starts_with(word) { now.store(true, Ordering::SeqCst) }, stop: &|| now.load(Ordering::SeqCst) };
            assert_eq!(save(&s.lib, &middle(day, true), &go).unwrap_err(), vault::STOPPED, "{word}");
            as_before(word);
        }
        NO_LINKS.set(false);
        // Somebody else has it open and won't let go. (On Windows.)
        #[cfg(windows)]
        {
            let held = vault::open_held(&at).unwrap();
            assert!(save(&s.lib, &middle(day, true), &QUIET).unwrap_err().contains("Another program"));
            drop(held);
            as_before("held");
        }
        // Places where it can't be cut, nothing at all, and things that aren't videos of the library.
        for parts in [vec![], vec![Part { file: day, from: 3_100_000, to: None }], vec![Part { file: day, from: 5_000_000, to: Some(4_000_000) }], vec![Part { file: 99, from: 0, to: None }], vec![Part { file: day, from: i64::MIN, to: Some(i64::MAX) }]] {
            assert!(save(&s.lib, &Wish { parts, turn: 0, mute: false, replace: true, make: None }, &QUIET).is_err());
            as_before("nonsense");
        }
        let both = vec![Part { file: day, from: 0, to: None }, Part { file: id(&s, "night.mp4"), from: 0, to: None }];
        assert!(save(&s.lib, &Wish { parts: both, turn: 0, mute: false, replace: true, make: None }, &QUIET).is_err());
        as_before("both");
        // Another program changed it while the new one was being made.
        let other = [&before[..], b"and more"].concat();
        let go = Go { say: &|w, _| if w == "Checking" { std::fs::write(&at, &other).unwrap() }, stop: &|| false };
        assert!(save(&s.lib, &middle(day, true), &go).unwrap_err().contains("changed in the meantime"));
        assert_eq!(std::fs::read(&at).unwrap(), other);
        assert!(names(&s.lib.media(edit::OLDER)).is_empty() && names(&s.pics).len() == 2);
        // Cut off in the middle by a crash: only what Hizou didn't finish is swept up.
        let half = vault::unfinished(&at).unwrap();
        std::fs::write(&half, b"half").unwrap();
        std::fs::write(s.pics.join("mine.partial"), b"mine").unwrap();
        s.lib.set_meta(CUTTING, Some(&s.pics.to_string_lossy())).unwrap();
        edit::tidy_up(&s.lib);
        assert_eq!(names(&s.pics), ["day.mp4", "mine.partial", "night.mp4"]);
        assert!(s.lib.meta(CUTTING).is_none());
        let _ = std::fs::remove_dir_all(s.base);
    }

    #[test]
    fn what_only_hizou_has_stays_that_way() {
        only_hizou_has(false);
    }
    #[test]
    fn also_when_its_made_again() {
        let _ = crate::eye::ENGINE.set(Path::new(env!("CARGO_MANIFEST_DIR")).join("../vendor/mpv/libmpv-2.dll"));
        only_hizou_has(true);
    }
    fn only_hizou_has(again: bool) {
        let middle = |file, replace| Wish { make: again.then(make::Change::default), ..middle(file, replace) };
        let steps: Vec<&str> = ["Making the video", "Cutting", "Checking", "Encrypting"].into_iter().skip(!again as usize).collect();
        let s = set(if again { "only-again" } else { "only" });
        let before = std::fs::read(s.pics.join("day.mp4")).unwrap();
        on(&s, ONLY);
        assert!(names(&s.pics).is_empty());
        let day = id(&s, "day.mp4");
        // Nothing readable, also while it's being made.
        let seen = std::sync::Mutex::new(Vec::new());
        let look = |w: &str, _: [u64; 4]| {
            let mut l = seen.lock().unwrap();
            if l.last().map(String::as_str) != Some(w) {
                l.push(w.to_string());
                assert_eq!(readable(&s.base, &before), Vec::<PathBuf>::new(), "{w}");
            }
        };
        let go = Go { say: &look, stop: &|| false };
        let clip = save(&s.lib, &middle(day, false), &go).unwrap();
        assert_eq!(*seen.lock().unwrap(), steps);
        assert_eq!(n(&s.lib, &format!("select count(*) from files where id={clip} and name='day clip.mp4' and original=0 and blob is not null and missing=0")), 1);
        assert_eq!(markers(&s, item(&s, clip)), kept());
        assert_eq!(n(&s.lib, &format!("select count(*) from item_tags where item_id={}", item(&s, clip))), 1);
        assert!((dur(&s.lib, clip) - 4.0).abs() < 0.1);
        // In its place: the old one waits in the vault's bin.
        assert_eq!(save(&s.lib, &middle(day, true), &go).unwrap(), day);
        assert!((dur(&s.lib, day) - 4.0).abs() < 0.1);
        assert_eq!(markers(&s, item(&s, day)), kept());
        let b = bin(&s);
        assert!(b.len() == 1 && b[0].video && b[0].older && b[0].here && b[0].key.starts_with("v:"));
        assert!(names(&s.pics).is_empty() && names(&s.lib.media(edit::OLDER)).is_empty());
        assert_eq!(readable(&s.base, &before), Vec::<PathBuf>::new());
        assert_eq!(restore(&s, &b[0].key).done, 1);
        let mut old = secure::open(&s.lib, id(&s, "day (2).mp4")).unwrap();
        assert_eq!(old.all().unwrap(), before);
        // Stopped anywhere, nothing is left that nobody knows of.
        let count = |s: &Set| { let mut v = Vec::new(); vault::find_sealed(&s.base.join("vault"), &mut v); v.len() };
        let had = (count(&s), names(&s.base.join("vault")));
        let whole = id(&s, "day (2).mp4");
        for word in steps {
            for replace in [false, true] {
                let now = std::sync::atomic::AtomicBool::new(false);
                let go = Go { say: &|w, _| if w == word { now.store(true, Ordering::SeqCst) }, stop: &|| now.load(Ordering::SeqCst) };
                assert_eq!(save(&s.lib, &middle(whole, replace), &go).unwrap_err(), vault::STOPPED, "{word}");
                assert_eq!((count(&s), names(&s.base.join("vault"))), had, "{word}");
            }
        }
        assert_eq!(n(&s.lib, "select count(*) from files"), 4);
        assert_eq!(secure::check_all(&s.lib, &QUIET).unwrap().failed, 0);
        assert_eq!(scan(&s.lib), crate::scan::Summary::default());
        let _ = std::fs::remove_dir_all(s.base);
    }

    #[test]
    fn with_maximum_security_the_old_one_is_kept_encrypted() {
        for guard in [0, COPY] {
            let s = set(&format!("copy-{guard}"));
            let before = std::fs::read(s.pics.join("day.mp4")).unwrap();
            on(&s, guard);
            let day = id(&s, "day.mp4");
            assert_eq!(save(&s.lib, &middle(day, true), &QUIET).unwrap(), day);
            assert!(names(&s.lib.media(edit::OLDER)).is_empty());
            assert_eq!(names(&s.pics), ["day.mp4", "night.mp4"]);
            // (The new one is an ordinary file here, and has the same pictures in it.)
            assert_eq!(readable(&s.base.join("data"), &before), Vec::<PathBuf>::new());
            assert_eq!(readable(&s.base.join("vault"), &before), Vec::<PathBuf>::new());
            // With encrypted copies, the copy follows the new one.
            assert_eq!(n(&s.lib, &format!("select blob is not null from files where id={day}")), (guard == COPY) as i64);
            if guard == COPY {
                assert!(secure::same_as(&s.lib, day, &s.pics.join("day.mp4")));
            }
            let b = bin(&s);
            assert!(b.len() == 1 && b[0].video && b[0].older && b[0].key.starts_with("v:"), "{b:?}");
            let d = restore(&s, &b[0].key);
            assert_eq!((d.done, d.only, d.sealed), (1, 0, 1), "only Hizou has it, and says so");
            assert_eq!(secure::open(&s.lib, id(&s, "day (2).mp4")).unwrap().all().unwrap(), before);
            // It's encrypted only, so what's made of it is too, in the same folder.
            let clip = save(&s.lib, &middle(id(&s, "day (2).mp4"), false), &QUIET).unwrap();
            assert_eq!(n(&s.lib, &format!("select original from files where id={clip}")), 0);
            assert!(!names(&s.pics).iter().any(|f| f.contains("clip")));
            // One that can't be replaced: the encrypted old one isn't left behind either.
            #[cfg(windows)]
            {
                let count = || { let mut v = Vec::new(); vault::find_sealed(&s.base.join("vault"), &mut v); v.len() };
                let (night, had) = (id(&s, "night.mp4"), count());
                let held = vault::open_held(&s.pics.join("night.mp4")).unwrap();
                assert!(save(&s.lib, &middle(night, true), &QUIET).is_err());
                drop(held);
                assert!(count() == had && bin(&s).is_empty());
            }
            assert_eq!(scan(&s.lib), crate::scan::Summary::default());
            let _ = std::fs::remove_dir_all(s.base);
        }
    }

    /// An old video from before Maximum security was turned on.
    #[test]
    fn an_old_one_thats_waiting_is_encrypted_with_the_rest() {
        let s = set("later");
        let before = std::fs::read(s.pics.join("day.mp4")).unwrap();
        let day = id(&s, "day.mp4");
        save(&s.lib, &middle(day, true), &QUIET).unwrap();
        let was = bin(&s);
        let (file, keys) = KeyFile::create("a good password", "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01").unwrap();
        secure::encrypt_library(&s.lib, &file, Arc::new(keys)).unwrap();
        secure::tidy(&s.lib, &|_, _, _| {}, &|| false).unwrap();
        // Before there's a folder for the vault, it stays where it is, and in the bin.
        assert!(bin(&s).len() == 1 && bin(&s)[0].key.starts_with("k:"));
        secure::use_dir(&s.lib, &s.base.join("vault")).unwrap();
        secure::tidy(&s.lib, &|_, _, _| {}, &|| false).unwrap();
        assert!(names(&s.lib.media(edit::OLDER)).is_empty());
        let b = bin(&s);
        assert!(b.len() == 1 && b[0].key.starts_with("v:") && b[0].video && b[0].older);
        assert_eq!((b[0].at, b[0].until), (was[0].at, was[0].until), "its 30 days go on");
        assert_eq!(restore(&s, &b[0].key).done, 1);
        assert_eq!(secure::open(&s.lib, id(&s, "day (2).mp4")).unwrap().all().unwrap(), before);
        // And after its 30 days it goes.
        save(&s.lib, &middle(id(&s, "night.mp4"), true), &QUIET).unwrap();
        s.lib.db().execute("update vault_trash set at=?1", [db::now() - edit::KEPT - 1000]).unwrap();
        assert_eq!(secure::empty_trash(&s.lib, false).unwrap(), 1);
        assert!(bin(&s).is_empty());
        let _ = std::fs::remove_dir_all(s.base);
    }

    #[test]
    fn an_old_one_waits_30_days_and_no_longer() {
        let s = set("expiry");
        let day = id(&s, "day.mp4");
        save(&s.lib, &middle(day, true), &QUIET).unwrap();
        let dir = s.lib.media(edit::OLDER);
        let name = names(&dir)[0].clone();
        edit::forget_old(&s.lib);
        assert_eq!(names(&dir), [name.clone()]);
        // Kept while the clock was wrong: the 30 days begin now, and the file itself is only renamed.
        let size = dir.join(&name).metadata().unwrap().len();
        std::fs::rename(dir.join(&name), dir.join(format!("{day}.1000.mp4"))).unwrap();
        edit::forget_old(&s.lib);
        let now = names(&dir);
        assert!(now.len() == 1 && now[0] != format!("{day}.1000.mp4") && (bin(&s)[0].at - db::now()).abs() < 5000);
        assert_eq!(dir.join(&now[0]).metadata().unwrap().len(), size);
        std::fs::rename(dir.join(&now[0]), dir.join(format!("{day}.{}.mp4", db::now() - edit::KEPT - 1000))).unwrap();
        edit::forget_old(&s.lib);
        assert!(names(&dir).is_empty() && s.pics.join("day.mp4").is_file());
        let _ = std::fs::remove_dir_all(s.base);
    }

    #[test]
    fn joining_keeps_the_markers_and_never_opens_a_private_folder() {
        let s = set("join");
        let (day, night) = (id(&s, "day.mp4"), id(&s, "night.mp4"));
        let there = item(&s, night);
        s.lib.db().execute("insert into markers(item_id,title,at) values(?1,'moon',2)", [there]).unwrap();
        let parts = fits(&s.lib, &[day, night], false).unwrap();
        let new = save(&s.lib, &Wish { parts: parts.clone(), turn: 0, mute: false, replace: false, make: None }, &QUIET).unwrap();
        assert_eq!(new, id(&s, "day joined.mp4"));
        assert!((dur(&s.lib, new) - 20.0).abs() < 0.3, "{}", dur(&s.lib, new));
        let m = markers(&s, item(&s, new));
        assert!(m.len() == 5 && m[4].0 == "moon" && (m[4].1 - 12.0).abs() < 0.1, "{m:?}");
        // The middle cut out: what's after it moves forward, and a marker that reaches into it ends there.
        let cut = Wish { parts: vec![Part { file: day, from: 0, to: Some(5_000_000) }, Part { file: day, from: 8_000_000, to: None }], turn: 0, mute: false, replace: true, make: None };
        save(&s.lib, &cut, &QUIET).unwrap();
        assert_eq!(markers(&s, item(&s, day)), [("early".into(), 1.0, Some(2.0)), ("kept".into(), 4.0, Some(5.0)), ("late".into(), 6.0, None)]);
        assert!((dur(&s.lib, day) - 7.0).abs() < 0.2);
        // Another folder, and a private one.
        let secret = s.base.join("secret");
        make(&secret, "x.mp4", X264);
        s.lib.db().execute("insert into roots(path,private) values(?1,1)", [secret.to_string_lossy()]).unwrap();
        scan(&s.lib);
        let x = id(&s, "x.mp4");
        s.lib.unlocked.store(false, Ordering::Relaxed);
        assert!(fits(&s.lib, &[x, night], false).unwrap_err().contains("Unlock"));
        assert!(save(&s.lib, &middle(x, false), &QUIET).unwrap_err().contains("Unlock"));
        s.lib.unlocked.store(true, Ordering::Relaxed);
        let whole = |file| Part { file, from: 0, to: None };
        assert!(save(&s.lib, &Wish { parts: vec![whole(night), whole(x)], turn: 0, mute: false, replace: false, make: None }, &QUIET).unwrap_err().contains("Start with that one"));
        save(&s.lib, &Wish { parts: vec![whole(x), whole(night)], turn: 0, mute: false, replace: false, make: None }, &QUIET).unwrap();
        assert_eq!(names(&secret), ["x joined.mp4", "x.mp4"]);
        let _ = std::fs::remove_dir_all(s.base);
    }

    #[test]
    fn the_name_follows_the_real_kind_and_copies_keep_their_entry() {
        let s = set("kind");
        make(&s.pics, "real.mkv", X264);
        std::fs::rename(s.pics.join("real.mkv"), s.pics.join("film.mp4")).unwrap();
        std::fs::copy(s.pics.join("day.mp4"), s.pics.join("same.mp4")).unwrap();
        scan(&s.lib);
        let film = id(&s, "film.mp4");
        let before = std::fs::read(s.pics.join("film.mp4")).unwrap();
        save(&s.lib, &middle(film, true), &QUIET).unwrap();
        assert!(!s.pics.join("film.mp4").exists() && s.pics.join("film.mkv").is_file() && id(&s, "film.mkv") == film);
        assert_eq!(restore(&s, &bin(&s)[0].key).done, 1);
        // (It comes back with the name that says what kind of file it was called.)
        assert_eq!(std::fs::read(s.pics.join("film.mp4")).unwrap(), before);
        // Two copies of one video share an entry. The one that's cut gets its own.
        let (day, same) = (id(&s, "day.mp4"), id(&s, "same.mp4"));
        let shared = item(&s, day);
        assert_eq!(item(&s, same), shared);
        save(&s.lib, &middle(same, true), &QUIET).unwrap();
        assert_eq!(item(&s, day), shared);
        assert_ne!(item(&s, same), shared);
        assert_eq!((markers(&s, shared).len(), markers(&s, item(&s, same))), (4, kept()));
        assert!(s.lib.media(&format!("cover/{shared}.jpg")).is_file());
        let _ = std::fs::remove_dir_all(s.base);
    }

    #[test]
    fn a_frame_is_saved_as_a_picture() {
        let s = set("frame");
        let mut jpg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpg).encode_image(&image::RgbImage::new(32, 18)).unwrap();
        let day = id(&s, "day.mp4");
        let one = save_frame(&s.lib, day, 63.4, &jpg).unwrap();
        assert_eq!(one, id(&s, "day at 1.03.jpg"));
        save_frame(&s.lib, day, 63.9, &jpg).unwrap();
        assert_eq!(std::fs::read(s.pics.join("day at 1.03 (2).jpg")).unwrap(), jpg);
        assert_eq!(scan(&s.lib), crate::scan::Summary::default());
        std::fs::remove_file(s.pics.join("day at 1.03.jpg")).unwrap();
        std::fs::remove_file(s.pics.join("day at 1.03 (2).jpg")).unwrap();
        scan(&s.lib);
        on(&s, ONLY);
        let two = save_frame(&s.lib, day, 4000.0, &jpg).unwrap();
        assert!(names(&s.pics).is_empty());
        assert_eq!(secure::open(&s.lib, two).unwrap().all().unwrap(), jpg);
        assert_eq!(two, id(&s, "day at 1.06.40.jpg"));
        let _ = std::fs::remove_dir_all(s.base);
    }

    /// In the vault's own folders, which are on no disk.
    #[test]
    fn cutting_in_the_vaults_own_folders() {
        let s = set("own-folders");
        let before = std::fs::read(s.pics.join("day.mp4")).unwrap();
        on(&s, 0);
        let (day, night) = (id(&s, "day.mp4"), id(&s, "night.mp4"));
        let trips = crate::safe::make(&s.lib, None, "Trips").unwrap();
        assert_eq!(crate::safe::put_in(&s.lib, &[day], Some(trips), &crate::safe::Originals::Delete, &QUIET).unwrap().done, 1);
        assert_eq!(markers(&s, item(&s, day)).len(), 4);
        let clip = save(&s.lib, &middle(day, false), &QUIET).unwrap();
        assert_eq!(save(&s.lib, &middle(day, true), &QUIET).unwrap(), day);
        let both = Wish { parts: vec![Part { file: day, from: 0, to: None }, Part { file: night, from: 0, to: None }], turn: 0, mute: false, replace: false, make: None };
        let long = save(&s.lib, &both, &QUIET).unwrap();
        let shot = save_frame(&s.lib, day, 1.0, b"\xff\xd8\xff\xe0 not much of a picture").unwrap();
        for f in [day, clip, long, shot] {
            assert_eq!(n(&s.lib, &format!("select count(*) from files where id={f} and folder_id={trips} and original=0 and blob is not null and missing=0")), 1);
        }
        assert_eq!(names(&s.pics), ["night.mp4"]);
        assert_eq!(readable(&s.base, &before), [s.pics.join("night.mp4")], "only the other one, which shows the same");
        let b = bin(&s);
        assert_eq!((b.len(), restore(&s, &b[0].key).done), (1, 1));
        assert_eq!(secure::open(&s.lib, id(&s, "day (2).mp4")).unwrap().all().unwrap(), before);
        assert_eq!(n(&s.lib, &format!("select count(*) from files where folder_id={trips}")), 5);
        assert_eq!(scan(&s.lib).missing, 0);
        assert_eq!(secure::check_all(&s.lib, &QUIET).unwrap().failed, 0);
        let _ = std::fs::remove_dir_all(s.base);
    }

    /// The folder is to be "only in Hizou", but that hasn't been done yet: the old video lies there as it
    /// was. Replacing only the encrypted one would leave what was cut away for anyone to see.
    #[test]
    fn nothing_is_replaced_beside_a_readable_original() {
        for encrypted in [true, false] {
            let s = set(&format!("soon-{encrypted}"));
            let day = s.pics.join("day.mp4");
            let before = std::fs::read(&day).unwrap();
            on(&s, if encrypted { COPY } else { 0 });
            s.lib.db().execute("update roots set guard=2", []).unwrap();
            let said = save(&s.lib, &middle(id(&s, "day.mp4"), true), &QUIET).unwrap_err();
            assert!(said.contains("original"), "{said}");
            assert!(std::fs::read(&day).unwrap() == before && bin(&s).is_empty());
            // As a new one it goes, and nothing readable comes of it.
            save(&s.lib, &middle(id(&s, "day.mp4"), false), &QUIET).unwrap();
            assert_eq!(names(&s.pics), ["day.mp4", "night.mp4"]);
            let _ = std::fs::remove_dir_all(s.base);
        }
    }

    /// The encrypted copy would become the only one left of the old video, but it's damaged.
    #[test]
    fn a_damaged_copy_is_not_relied_on() {
        let s = set("damaged");
        on(&s, COPY);
        let (day, before) = (id(&s, "day.mp4"), std::fs::read(s.pics.join("day.mp4")).unwrap());
        let blob: String = s.lib.db().query_row("select blob from files where id=?1", [day], |r| r.get(0)).unwrap();
        let at = secure::blob_path(&s.lib.db(), &blob).unwrap();
        let mut b = std::fs::read(&at).unwrap();
        let half = b.len() / 2;
        b[half] ^= 1;
        std::fs::write(&at, b).unwrap();
        save(&s.lib, &middle(day, true), &QUIET).unwrap();
        let keys = s.lib.keys().unwrap();
        let whole = bin(&s).iter().filter_map(|e| e.key.strip_prefix("v:").map(str::to_string)).filter_map(|b| vault::Sealed::open(&keys, &secure::blob_path(&s.lib.db(), &b).unwrap()).ok()?.all().ok()).filter(|b| b[..] == before[..]).count();
        assert_eq!(whole, 1, "the old one is kept whole");
        let _ = std::fs::remove_dir_all(s.base);
    }

    /// Cut off right after the old video was encrypted: nothing in the folder changes by that.
    #[test]
    fn cut_off_after_the_old_one_was_put_away() {
        for guard in [0, COPY] {
            let s = set(&format!("put-{guard}"));
            on(&s, guard);
            let all = || -> Vec<(i64, String, i64)> { s.lib.db().prepare("select f.id,f.name,r.guard from files f join folders d on d.id=f.folder_id join roots r on r.id=d.root_id order by f.id").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().flatten().collect() };
            let before = all();
            let p = edit::pic(&s.lib, id(&s, "day.mp4")).unwrap();
            put_away(&s.lib, &p, &s.pics.join("day.mp4"), &|_, _| true).unwrap();
            scan(&s.lib);
            assert_eq!(all(), before);
            assert_eq!(bin(&s).len(), 1);
            // Not needed after all, or stopped in the middle: it's off the list again.
            let old = put_away(&s.lib, &p, &s.pics.join("day.mp4"), &|_, _| true).unwrap();
            assert_eq!(bin(&s).len(), 2);
            old.not_needed(&s.lib);
            assert!(put_away(&s.lib, &p, &s.pics.join("day.mp4"), &|n, _| n < 1000).is_err());
            assert_eq!((bin(&s).len(), n(&s.lib, "select count(*) from vault_trash")), (1, 1));
            let _ = std::fs::remove_dir_all(s.base);
        }
    }

    /// Another program has the video open when it's to be replaced, and saves it then.
    #[cfg(windows)]
    #[test]
    fn what_another_program_saves_meanwhile_stays() {
        use std::io::Write;
        use std::os::windows::fs::OpenOptionsExt;
        for (links, wait) in [(true, 700), (false, 700), (true, 0), (false, 0), (true, 5), (false, 5), (false, 250), (false, 252), (false, 255)] {
            let s = set(&format!("waiting-{links}-{wait}"));
            NO_LINKS.set(!links);
            let (at, older) = (s.pics.join("day.mp4"), s.lib.media(edit::OLDER));
            let stop = std::sync::atomic::AtomicBool::new(false);
            let (done, wrote) = std::thread::scope(|t| {
                let other = t.spawn(|| {
                    while !std::fs::read_dir(&older).into_iter().flatten().flatten().any(|e| e.file_name().to_string_lossy().ends_with(".mp4")) {
                        if stop.load(Ordering::SeqCst) {
                            return false;
                        }
                        std::thread::yield_now();
                    }
                    let Ok(mut f) = std::fs::OpenOptions::new().append(true).share_mode(1).open(&at) else { return false };
                    std::thread::sleep(Duration::from_millis(wait));
                    f.write_all(b"SAVED MEANWHILE").is_ok()
                });
                let done = save(&s.lib, &middle(id(&s, "day.mp4"), true), &QUIET);
                stop.store(true, Ordering::SeqCst);
                (done, other.join().unwrap())
            });
            // (If the other one came too late, there was nothing to lose.)
            if wrote && done.is_err() {
                let why = done.unwrap_err();
                assert!(why.contains("changed in the meantime") || why.contains("nothing was changed"), "{why}");
            }
            if wrote {
                assert!(std::fs::read(&at).unwrap().ends_with(b"SAVED MEANWHILE"), "links {links}");
            }
            assert!(s.lib.meta(CUTTING).is_none() && !names(&s.pics).iter().any(|n| n.ends_with(".partial")));
            let _ = std::fs::remove_dir_all(s.base);
        }
        NO_LINKS.set(false);
    }

    #[cfg(windows)]
    #[test]
    #[allow(clippy::permissions_set_readonly_false)]
    fn a_read_only_video_is_not_replaced() {
        let s = set("readonly");
        let at = s.pics.join("day.mp4");
        let lock = |on| { let mut p = at.metadata().unwrap().permissions(); p.set_readonly(on); std::fs::set_permissions(&at, p).unwrap(); };
        lock(true);
        assert!(save(&s.lib, &middle(id(&s, "day.mp4"), true), &QUIET).unwrap_err().contains("read-only"));
        assert!(bin(&s).is_empty());
        save(&s.lib, &middle(id(&s, "day.mp4"), false), &QUIET).unwrap();
        lock(false);
        let _ = std::fs::remove_dir_all(s.base);
    }

    #[test]
    fn several_folders_are_remembered() {
        let s = set("several");
        let (a, b) = (s.base.join("a"), s.base.join("b"));
        let first = Writing::to(&s.lib, &a).unwrap();
        let second = Writing::to(&s.lib, &b).unwrap();
        let again = Writing::to(&s.lib, &a).unwrap();
        drop(first);
        assert_eq!(unfinished_in(&s.lib), [b.to_string_lossy(), a.to_string_lossy()]);
        drop((second, again));
        assert!(s.lib.meta(CUTTING).is_none());
        let _ = std::fs::remove_dir_all(s.base);
    }

    #[test]
    fn off_survives_a_crash_while_decrypting() {
        let _one = crate::problems::ONE.lock().unwrap_or_else(|e| e.into_inner());
        let base = std::env::temp_dir().join(format!("hizou-clip-off-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        crate::trouble::early(&base);
        let lib = Lib::open(&base).unwrap();
        assert!(crate::problems::is_on());
        assert!(crate::trouble::record(&lib, false));
        let (file, keys) = KeyFile::create("a good password", "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01").unwrap();
        secure::encrypt_library(&lib, &file, Arc::new(keys)).unwrap();
        crate::trouble::moved(&lib);
        assert!(crate::problems::is_switched_off());
        // vault_off, ended by a power cut after the library was decrypted and before the log went back.
        std::mem::forget(crate::trouble::Held::new(&lib).unwrap());
        secure::decrypt_library(&lib, &|_, _, _| {}).unwrap();
        drop(lib);
        // The next start, as desktop.rs does it.
        crate::trouble::early(&base);
        let lib = Lib::open(&base).unwrap();
        crate::trouble::as_chosen(&lib);
        assert!(!lib.waiting());
        crate::problems::note(crate::problem_list::Problem::Cut, crate::problems::Detail::None);
        let (on, none) = (crate::problems::is_on(), crate::problems::list().is_empty());
        crate::problems::stop();
        drop(lib);
        let _ = std::fs::remove_dir_all(&base);
        assert!(!on && none, "it was switched off");
    }

    #[test]
    fn a_backup_while_the_library_is_busy_has_no_list() {
        let _one = crate::problems::ONE.lock().unwrap_or_else(|e| e.into_inner());
        let s = set("backup");
        on(&s, COPY);
        crate::trouble::unlocked(&s.lib);
        crate::problems::note(crate::problem_list::Problem::Cut, crate::problems::Detail::None);
        let vfs = crate::vfs::register(&s.lib.keys().unwrap()).unwrap();
        let busy = db::connect(&s.lib.dir.join("auto.vdb"), Some(&vfs)).unwrap();
        busy.execute_batch("begin immediate").unwrap();
        let to = s.base.join("backup");
        assert!(secure::back_up(&s.lib, &to, &QUIET).unwrap_err().contains("still busy"));
        assert!(!to.join("library/auto.vdb").exists());
        busy.execute_batch("rollback").unwrap();
        drop(busy);
        assert_eq!(secure::back_up(&s.lib, &to, &QUIET).unwrap().failed, 0);
        assert!(!crate::problems::list().is_empty(), "it's still in the library itself");
        let copy = db::connect(&to.join("library/auto.vdb"), Some(&vfs)).unwrap();
        let rows: Vec<String> = copy.prepare("select name||': '||text from problems").map(|mut q| q.query_map([], |r| r.get(0)).unwrap().flatten().collect()).unwrap_or_default();
        crate::problems::stop();
        drop(copy);
        let _ = std::fs::remove_dir_all(&s.base);
        assert!(rows.is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn an_old_video_that_cant_go_is_not_encrypted_again_and_again() {
        let s = set("again");
        save(&s.lib, &middle(id(&s, "day.mp4"), true), &QUIET).unwrap();
        let (file, keys) = KeyFile::create("a good password", "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01").unwrap();
        secure::encrypt_library(&s.lib, &file, Arc::new(keys)).unwrap();
        secure::use_dir(&s.lib, &s.base.join("vault")).unwrap();
        let older = s.lib.media(edit::OLDER);
        let held = vault::open_held(&older.join(&names(&older)[0])).unwrap();
        for _ in 0..3 {
            assert!(secure::tidy(&s.lib, &|_, _, _| {}, &|| false).unwrap_err().contains("Couldn't delete"));
            assert_eq!(n(&s.lib, "select count(*) from vault_trash"), 1);
        }
        drop(held);
        secure::tidy(&s.lib, &|_, _, _| {}, &|| false).unwrap();
        assert!(names(&older).is_empty() && bin(&s).len() == 1 && n(&s.lib, "select count(*) from vault_trash") == 1);
        let _ = std::fs::remove_dir_all(&s.base);
    }

    #[test]
    fn cut_off_just_before_its_name() {
        let s = set("name");
        on(&s, COPY);
        let ((vault_id, dir), day, count) = (secure::vault_dir(&s.lib).unwrap(), id(&s, "day.mp4"), || { let mut v = Vec::new(); vault::find_sealed(&s.base.join("vault"), &mut v); v.len() });
        let had = count();
        // The power goes while the old one is put away: just before it has its name, and just after.
        for after in [false, true] {
            let keys = s.lib.keys().unwrap();
            let cut = vault::seal_told(&keys, &s.pics.join("day.mp4"), &s.pics.join("day.mp4"), "", &dir, &mut |_| true, &mut |name| {
                s.lib.db().execute("insert into vault_trash(blob,file_id,at,replaced) values(?1,?2,0,1)", params![format!("{vault_id}/{name}"), day]).unwrap();
                if after { Ok(()) } else { Err("cut off".into()) }
            });
            assert_eq!((cut.is_ok(), count()), (after, had + after as usize));
            // Nothing is missing, and the next start clears it away.
            assert_eq!(secure::check_all(&s.lib, &QUIET).unwrap().failed, 0);
            assert!(trash::list(&s.lib).is_ok_and(|l| l.0.is_empty() && l.1 == 0));
            secure::empty_trash(&s.lib, false).unwrap();
            assert_eq!((count(), n(&s.lib, "select count(*) from vault_trash")), (had, 0));
        }
        let _ = std::fs::remove_dir_all(&s.base);
    }

    #[test]
    fn a_crash_is_told_also_with_a_strange_file_in_the_folder() {
        let _one = crate::problems::ONE.lock().unwrap_or_else(|e| e.into_inner());
        for strange in [false, true] {
            let s = set(&format!("strange-{strange}"));
            on(&s, 0);
            let data = s.lib.dir.clone();
            if strange {
                std::fs::create_dir_all(data.join("Problems")).unwrap();
                std::fs::write(data.join("Problems/desktop.ini"), b"x").unwrap();
            }
            let _ = crate::trouble::problem_crashed();
            crate::trouble::unlocked(&s.lib);
            // Ended without closing: the sign stays. Simulated by putting it back after stop().
            let sign: String = s.lib.db().query_row("select text from auto.problems where name='open'", [], |r| r.get(0)).unwrap();
            crate::problems::stop();
            s.lib.db().execute("insert or replace into auto.problems values('open',?1)", [sign]).unwrap();
            crate::trouble::unlocked(&s.lib);
            assert!(crate::trouble::problem_crashed() && !crate::problems::list().is_empty(), "strange file {strange}");
            crate::problems::stop();
            let _ = std::fs::remove_dir_all(&s.base);
        }
    }

    #[cfg(windows)]
    #[test]
    fn an_unneeded_copy_that_cant_go_changes_nothing() {
        use std::os::windows::fs::OpenOptionsExt;
        let s = set("unneeded");
        on(&s, 0);
        let p = edit::pic(&s.lib, id(&s, "day.mp4")).unwrap();
        let old = put_away(&s.lib, &p, &s.pics.join("day.mp4"), &|_, _| true).unwrap();
        let Old::Sealed { at, .. } = &old else { panic!() };
        // Another program reads the new encrypted file just then (a virus scanner, a backup).
        let held = std::fs::OpenOptions::new().read(true).share_mode(3).open(at).unwrap();
        old.not_needed(&s.lib);
        drop(held);
        scan(&s.lib);
        assert_eq!((n(&s.lib, "select guard from roots"), n(&s.lib, "select count(*) from files where blob is not null"), bin(&s).len()), (0, 0, 0));
        // It goes at the next start.
        assert!(at.exists());
        secure::empty_trash(&s.lib, false).unwrap();
        assert!(!at.exists() && n(&s.lib, "select count(*) from vault_trash") == 0);
        let _ = std::fs::remove_dir_all(&s.base);
    }

    #[test]
    fn replaced_while_the_drive_with_the_original_is_away() {
        let s = set("away");
        let before = std::fs::read(s.pics.join("day.mp4")).unwrap();
        on(&s, COPY);
        s.lib.db().execute("update roots set guard=2", []).unwrap();
        let day = id(&s, "day.mp4");
        assert!(save(&s.lib, &middle(day, true), &QUIET).unwrap_err().contains("original"));
        let away = s.base.join("unplugged");
        std::fs::rename(&s.pics, &away).unwrap();
        assert!(save(&s.lib, &middle(day, true), &QUIET).unwrap_err().contains("can't be reached"));
        std::fs::rename(&away, &s.pics).unwrap();
        scan(&s.lib);
        assert!(std::fs::read(s.pics.join("day.mp4")).unwrap() == before && bin(&s).is_empty() && names(&s.pics) == ["day.mp4", "night.mp4"]);
        let _ = std::fs::remove_dir_all(&s.base);
    }

    #[test]
    fn power_cut_between_the_rename_and_the_library() {
        for how in ["plain", "sealed", "copied"] {
            for ext in ["mp4", "mov"] {
                for gone in [false, true] {
                    if ext == "mp4" && gone { continue; }
                    let s = set(&format!("cut-{how}-{ext}-{gone}"));
                    let before = std::fs::read(s.pics.join("day.mp4")).unwrap();
                    let clip = save(&s.lib, &middle(id(&s, "day.mp4"), false), &QUIET).unwrap();
                    let new = std::fs::read(s.pics.join("day clip.mp4")).unwrap();
                    std::fs::remove_file(s.pics.join("day clip.mp4")).unwrap();
                    s.lib.db().execute("delete from files where id=?1", [clip]).unwrap();
                    if how != "plain" { on(&s, if how == "copied" { COPY } else { 0 }); }
                    let guard = n(&s.lib, "select guard from roots");
                    let p = edit::pic(&s.lib, id(&s, "day.mp4")).unwrap();
                    let real = s.pics.join("day.mp4");
                    if !(p.blob.is_some() && secure::holds(&s.lib, p.id, &real)) {
                        put_away(&s.lib, &p, &real, &|_, _| true).unwrap();
                    }
                    let _w = std::mem::ManuallyDrop::new(Writing::to(&s.lib, &s.pics).unwrap());
                    let tmp = vault::unfinished(&real).unwrap();
                    std::fs::write(&tmp, &new).unwrap();
                    std::fs::rename(&tmp, s.pics.join(format!("day.{ext}"))).unwrap();
                    if gone { std::fs::remove_file(&real).unwrap(); }
                    // The next start.
                    if how == "plain" { edit::tidy_up(&s.lib) } else { secure::empty_trash(&s.lib, false).unwrap(); edit::forget_old(&s.lib); secure::sweep_all(&s.lib); secure::tidy(&s.lib, &|_, _, _| {}, &|| false).unwrap(); }
                    scan(&s.lib);
                    assert_eq!(n(&s.lib, "select guard from roots"), guard);
                    // Is the old one whole anywhere: in its folder, in older, in the vault?
                    let mut whole = 0;
                    for d in [s.pics.clone(), s.lib.media(edit::OLDER)] { for f in names(&d) { if std::fs::read(d.join(&f)).unwrap() == before { whole += 1; } } }
                    if let Some(k) = s.lib.keys() { let mut v = Vec::new(); vault::find_sealed(&s.base.join("vault"), &mut v); for f in v { if vault::Sealed::open(&k, &f).unwrap().all().unwrap() == before { whole += 1; } } }
                    assert!(whole > 0);
                    let _ = std::fs::remove_dir_all(&s.base);
                }
            }
        }
    }

    /// The finished one is taken away (by a virus scanner, say) while another program still has the old one.
    #[cfg(windows)]
    #[test]
    fn the_old_one_stays_if_the_new_one_is_taken_away() {
        use std::os::windows::fs::OpenOptionsExt;
        for same in [true, false] {
            let s = set(&format!("taken-{same}"));
            make(&s.pics, "real.mkv", X264);
            let film = if same { "film.mkv" } else { "film.mp4" };
            std::fs::rename(s.pics.join("real.mkv"), s.pics.join(film)).unwrap();
            scan(&s.lib);
            let (file, at, before) = (id(&s, film), s.pics.join(film), std::fs::read(s.pics.join(film)).unwrap());
            // Held so that it can be read, but not replaced.
            let held = std::fs::OpenOptions::new().append(true).share_mode(3).open(&at).unwrap();
            let done = std::thread::scope(|t| {
                let saving = t.spawn(|| save(&s.lib, &middle(file, true), &QUIET));
                let older = s.lib.media(edit::OLDER);
                let since = Instant::now();
                while !saving.is_finished() && names(&older).is_empty() && since.elapsed() < Duration::from_secs(20) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                std::thread::sleep(Duration::from_millis(300));
                let new: Vec<_> = names(&s.pics).into_iter().filter(|n| n.ends_with(".partial")).collect();
                new.iter().for_each(|n| std::fs::remove_file(s.pics.join(n)).unwrap());
                drop(held);
                (saving.join().unwrap(), new.len())
            });
            assert!(done.0.is_err(), "{done:?}");
            assert!(std::fs::read(&at).unwrap() == before && bin(&s).is_empty(), "{same} {done:?} {:?}", names(&s.pics));
            let _ = std::fs::remove_dir_all(&s.base);
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_file_that_appears_under_the_new_name() {
        let s = set("new-name");
        make(&s.pics, "real.mkv", X264);
        std::fs::rename(s.pics.join("real.mkv"), s.pics.join("film.mp4")).unwrap();
        scan(&s.lib);
        let (film, at, theirs, older) = (id(&s, "film.mp4"), s.pics.join("film.mp4"), s.pics.join("film.mkv"), s.lib.media(edit::OLDER));
        let stop = std::sync::atomic::AtomicBool::new(false);
        let done = std::thread::scope(|t| {
            let turn = s.lib.files.lock().unwrap();
            let (go, wait) = std::sync::mpsc::channel();
            let (older, at, theirs, stop) = (&older, &at, &theirs, &stop);
            let other = t.spawn(move || {
                while names(older).is_empty() {
                    if stop.load(Ordering::SeqCst) { return false; }
                    std::thread::yield_now();
                }
                // Another program has the video open for writing for a moment, and a new file comes beside it.
                let Some(f) = (0..200).find_map(|_| std::fs::OpenOptions::new().append(true).open(at).inspect_err(|_| { std::thread::sleep(Duration::from_millis(10)) }).ok()) else { return false };
                go.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(400));
                let made = std::fs::OpenOptions::new().write(true).create_new(true).open(theirs).and_then(|mut f| std::io::Write::write_all(&mut f, b"SOMEBODY ELSE'S")).is_ok();
                std::thread::sleep(Duration::from_millis(200));
                drop(f);
                made
            });
            let saving = t.spawn(|| save(&s.lib, &middle(film, true), &QUIET));
            let _ = wait.recv_timeout(Duration::from_secs(15));
            drop(turn);
            let d = saving.join().unwrap();
            stop.store(true, Ordering::SeqCst);
            (d, other.join().unwrap())
        });
        let kept = std::fs::read(&theirs).is_ok_and(|b| b == b"SOMEBODY ELSE'S");
        let _ = std::fs::remove_dir_all(&s.base);
        assert!(!done.1 || (kept && done.0.is_err()));
    }

    #[test]
    fn a_backup_while_an_older_video_is_sealed() {
        let s = set("back");
        on(&s, 0);
        let (dir, keys, day) = (s.lib.dir.clone(), s.lib.keys().unwrap(), id(&s, "day.mp4"));
        let (since, mut took) = (db::now(), false);
        let (_, at) = seal_old(&s.lib, &s.pics.join("day.mp4"), &s.pics.join("day.mp4"), "", (day, since), &mut |_| {
            if !took && n(&s.lib, "select count(*) from vault_trash") == 1 {
                took = true;
                while let Some(p) = db::newest_backup(&dir, true) { std::fs::remove_file(p).unwrap(); }
                Lib::daily_backup(&dir, Some(keys.clone())).unwrap();
            }
            true
        }).unwrap();
        assert!(took && at.exists());
        assert_eq!(n(&s.lib, "select count(*) from vault_trash where at>0"), 1);
        let Set { base, lib, .. } = s;
        drop(lib);
        let lib = Lib::open(&dir).unwrap();
        lib.enter_restored(keys).unwrap();
        secure::empty_trash(&lib, false).unwrap();
        let there = at.exists();
        drop(lib);
        let _ = std::fs::remove_dir_all(&base);
        assert!(there);
    }

    #[test]
    fn the_originals_were_removed_by_hand() {
        let s = set("hand");
        image::RgbImage::new(32, 18).save(s.pics.join("pic.png")).unwrap();
        scan(&s.lib);
        on_all(&s);
        for f in names(&s.pics) { std::fs::remove_file(s.pics.join(f)).unwrap(); }
        for _ in 0..3 { scan(&s.lib); }
        let (day, pic) = (id(&s, "day.mp4"), id(&s, "pic.png"));
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(16, 9).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let (a, b) = (save(&s.lib, &middle(day, true), &QUIET), edit::save(&s.lib, pic, png.into_inner(), "png"));
        let _ = std::fs::remove_dir_all(&s.base);
        assert!(a.is_ok() && b.is_ok());
    }
    fn on_all(s: &Set) {
        let (file, keys) = KeyFile::create("a good password", "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01").unwrap();
        secure::encrypt_library(&s.lib, &file, Arc::new(keys)).unwrap();
        secure::use_dir(&s.lib, &s.base.join("vault")).unwrap();
        s.lib.db().execute_batch("update roots set guard=1; update items set media=71; update files set dur=10").unwrap();
        assert_eq!(secure::encrypt(&s.lib, &QUIET).unwrap().done, 3);
    }
}
