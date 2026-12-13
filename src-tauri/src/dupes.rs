//! Finding duplicates, and keeping one of them.
//!
//! Every picture gets a small print: how bright its 8 x 8 parts are and what colour its 4 x 4 parts
//! are. A video has five, taken at the same moments. Pictures whose prints nearly match are then
//! looked at closely, so versions of a drawing with a different face don't pass for the same one.
//! Prints and matches live in auto.db: they can always be made again. What you said isn't a
//! duplicate is in library.db.

use crate::db::{err, Lib, HAS_COVER, IMAGE, VIDEO};
use crate::import::Progress;
use crate::library::{reach, visible, Res};
use crate::media::{cores, frame, load, pool, stopping, tool};
use image::imageops::FilterType;
use image::DynamicImage;
use rayon::prelude::*;
use rusqlite::{params, Connection};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use tauri::{State, WebviewWindow};

const LUMA: usize = 64;
const PRINT: usize = LUMA + 32;
const MOMENTS: [f64; 5] = [0.1, 0.3, 0.5, 0.7, 0.9];
/// The close look: brightness at this size, compared in 4 x 4 parts.
const CLOSE: usize = 128;
/// Plays and counts that came from a duplicate. Importing from Stash again leaves them alone.
const SRC_MERGED: i64 = 2;

fn print(img: &DynamicImage) -> [u8; PRINT] {
    let mut out = [0; PRINT];
    // In two steps: the small copy is quick to make the others from.
    let img = img.resize_exact(64, 64, FilterType::Triangle).to_rgb8();
    let part = |size: u32, x: u32, y: u32| {
        let n = 64 / size;
        let mut sum = [0f32; 3];
        for py in 0..n {
            for px in 0..n {
                for (s, v) in sum.iter_mut().zip(img.get_pixel(x * n + px, y * n + py).0) {
                    *s += v as f32;
                }
            }
        }
        sum.map(|s| s / (n * n) as f32)
    };
    for i in 0..LUMA as u32 {
        let [r, g, b] = part(8, i % 8, i / 8);
        out[i as usize] = (0.299 * r + 0.587 * g + 0.114 * b) as u8;
    }
    for i in 0..16u32 {
        let [r, g, b] = part(4, i % 4, i / 4);
        out[LUMA + i as usize] = (128.0 - 0.169 * r - 0.331 * g + 0.5 * b) as u8;
        out[LUMA + 16 + i as usize] = (128.0 + 0.5 * r - 0.419 * g - 0.081 * b) as u8;
    }
    out
}

/// The average difference in brightness and the biggest difference in colour.
fn apart(a: &[u8], b: &[u8]) -> (f32, u8) {
    let luma: u32 = a[..LUMA].iter().zip(&b[..LUMA]).map(|(x, y)| x.abs_diff(*y) as u32).sum();
    if luma > 12 * LUMA as u32 {
        return (99.0, 255);
    }
    (luma as f32 / LUMA as f32, a[LUMA..PRINT].iter().zip(&b[LUMA..PRINT]).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0))
}

/// A black frame or a blank page looks like every other one.
fn blank(p: &[u8]) -> bool {
    let l = &p[..LUMA];
    l.iter().max().unwrap_or(&0) - l.iter().min().unwrap_or(&0) < 12
}

struct One {
    item: i64,
    kind: i64,
    path: PathBuf,
    cover: bool,
    size: i64,
    /// Width / height.
    shape: f64,
    dur: f64,
    stamp: i64,
    print: Vec<u8>,
}

fn items(db: &Connection) -> Res<Vec<One>> {
    let mut st = db
        .prepare(
            "select i.id,i.kind,d.path,f.name,i.media,f.w,f.h,f.dur,f.mtime+f.size,f.size,case when p.stamp=f.mtime+f.size then p.print end
             from items i join files f on f.item_id=i.id and f.main=1 join folders d on d.id=f.folder_id join roots r on r.id=d.root_id left join auto.prints p on p.item_id=i.id
             where f.missing=0 and (r.videos or r.images)",
        )
        .map_err(err)?;
    let rows = st
        .query_map([], |r| {
            let (w, h): (Option<f64>, Option<f64>) = (r.get(5)?, r.get(6)?);
            Ok((
                One {
                    item: r.get(0)?,
                    kind: r.get(1)?,
                    path: Path::new(&r.get::<_, String>(2)?).join(r.get::<_, String>(3)?),
                    cover: r.get::<_, i64>(4)? & HAS_COVER != 0,
                    shape: w.zip(h).filter(|s| s.1 > 0.0).map_or(0.0, |s| s.0 / s.1),
                    dur: r.get::<_, Option<f64>>(7)?.unwrap_or(0.0),
                    stamp: r.get(8)?,
                    size: r.get(9)?,
                    print: Vec::new(),
                },
                r.get::<_, Option<Vec<u8>>>(10)?,
            ))
        })
        .map_err(err)?;
    let mut out = Vec::new();
    for r in rows {
        let (mut one, print) = r.map_err(err)?;
        // 0 in `stamp` marks one whose print is here already.
        if let Some(p) = print {
            one.print = p;
            one.stamp = 0;
        }
        out.push(one);
    }
    Ok(out)
}

/// The picture to look at: the cover is quick, and the same for every size of original.
fn picture(lib: &Lib, o: &One) -> Option<DynamicImage> {
    let cover = || crate::media::load_bytes(&lib.picture(&format!("cover/{}.jpg", o.item))?).ok();
    if o.cover { cover() } else { None }.or_else(|| load(&o.path).ok())
}

fn make(lib: &Lib, o: &One, ffmpeg: Option<&Path>) -> Option<Vec<u8>> {
    if o.kind == IMAGE {
        return match picture(lib, o) {
            Some(p) => Some(print(&p).to_vec()),
            None => o.path.is_file().then(Vec::new), // broken, or on a drive that isn't connected
        };
    }
    if o.dur <= 0.0 || (ffmpeg.is_none() && !crate::eye::there()) {
        return None; // its length isn't known yet
    }
    let eye = if ffmpeg.is_none() { crate::eye::open_to_compare(&o.path) } else { None };
    let mut out = Vec::new();
    for m in MOMENTS {
        if stopping() {
            return None;
        }
        match ffmpeg.map_or_else(|| eye.as_ref()?.frame(o.dur * m, 160), |f| frame(f, &o.path, o.dur * m, 160)) {
            Some(f) => out.extend(print(&f)),
            None => return (o.path.is_file() && !stopping()).then(Vec::new), // a broken file: not tried again until it changes
        }
    }
    Some(out)
}

fn make_prints(lib: &Lib, all: &mut [One], progress: Progress) -> Res<()> {
    let ffmpeg = tool("ffmpeg");
    let todo = all.iter().filter(|o| o.stamp != 0).count();
    let done = AtomicUsize::new(0);
    let made: Mutex<Vec<(i64, i64, Vec<u8>)>> = Mutex::new(Vec::new());
    let save = |list: Vec<(i64, i64, Vec<u8>)>| -> Res<()> {
        let mut db = lib.db();
        let tx = db.transaction().map_err(err)?;
        for (item, stamp, print) in list {
            tx.execute("insert or replace into auto.prints values(?1,?2,?3)", params![item, stamp, print]).map_err(err)?;
        }
        tx.commit().map_err(err)
    };
    for (kind, threads) in [(IMAGE, cores() * 3 / 4), (VIDEO, (cores() / 4).min(6))] {
        pool(threads)?.install(|| {
            all.par_iter_mut().filter(|o| o.kind == kind && o.stamp != 0).for_each(|o| {
                if stopping() {
                    return;
                }
                let p = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::problems::quietly(|| make(lib, o, ffmpeg.as_deref())))).unwrap_or(Some(Vec::new()));
                if let Some(p) = p {
                    o.print = p.clone();
                    let mut m = made.lock().unwrap_or_else(|e| e.into_inner());
                    m.push((o.item, o.stamp, p));
                    if m.len() >= 500 {
                        let list = std::mem::take(&mut *m);
                        drop(m);
                        let _ = save(list);
                    }
                }
                progress("Looking for duplicates", done.fetch_add(1, Ordering::Relaxed) + 1, todo);
            })
        });
    }
    save(made.into_inner().unwrap_or_else(|e| e.into_inner()))
}

/// Pairs that may be the same, as places in `all`. Sorted by shape (or length) first, so each is only
/// held against others that could match.
fn candidates(all: &[One], kind: i64) -> Vec<(u32, u32)> {
    let key = |o: &One| if kind == IMAGE { o.shape } else { o.dur };
    let size = if kind == IMAGE { PRINT } else { PRINT * MOMENTS.len() };
    let mut order: Vec<u32> = (0..all.len() as u32).filter(|i| { let o = &all[*i as usize]; o.kind == kind && o.print.len() == size && key(o) > 0.0 }).collect();
    order.sort_by(|a, b| key(&all[*a as usize]).total_cmp(&key(&all[*b as usize])));
    if kind == IMAGE {
        order.retain(|i| !blank(&all[*i as usize].print));
    }
    (0..order.len())
        .into_par_iter()
        .flat_map_iter(|i| {
            let a = &all[order[i] as usize];
            let far = if kind == IMAGE { a.shape * 1.03 } else { a.dur + (a.dur * 0.005).max(1.0) };
            let mut out = Vec::new();
            for j in &order[i + 1..] {
                let b = &all[*j as usize];
                if key(b) > far || out.len() >= 200 {
                    break;
                }
                if if kind == IMAGE { alike(&a.print, &b.print) } else { alike_videos(a, b) } {
                    out.push((order[i], *j));
                }
            }
            out
        })
        .collect()
}

fn alike(a: &[u8], b: &[u8]) -> bool {
    let (luma, color) = apart(a, b);
    luma <= 5.0 && color <= 14
}

fn alike_videos(a: &One, b: &One) -> bool {
    if a.shape > 0.0 && b.shape > 0.0 && (a.shape / b.shape - 1.0).abs() > 0.04 {
        return false;
    }
    // Frames that say something, and how many of those match.
    let (mut seen, mut same) = (0, 0);
    for (x, y) in a.print.chunks(PRINT).zip(b.print.chunks(PRINT)) {
        if blank(x) && blank(y) {
            continue;
        }
        seen += 1;
        let (luma, color) = apart(x, y);
        same += (luma <= 7.0 && color <= 18) as usize;
    }
    seen >= 2 && same + (seen > 3) as usize >= seen
}

fn closely(img: &DynamicImage) -> Vec<u8> {
    img.resize_exact(CLOSE as u32, CLOSE as u32, FilterType::Triangle).to_luma8().into_raw()
}

/// None: different. Some(false): the same picture. Some(true): the same but for small changes.
fn compare(a: &[u8], b: &[u8]) -> Option<bool> {
    const N: usize = CLOSE / 4;
    let mut parts = [0i32; N * N];
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        parts[i / CLOSE / 4 * N + i % CLOSE / 4] += *x as i32 - *y as i32;
    }
    let most = parts.iter().map(|p| p.abs()).max().unwrap_or(0) as f32 / 16.0;
    let mean = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y) as u32).sum::<u32>() as f32 / a.len() as f32;
    if mean > 7.0 { None } else { Some(most > 16.0 || mean > 4.0) }
}

/// Looks closely at each pair. Goes group by group, so only a few pictures are open at a time.
fn check(lib: &Lib, all: &[One], pairs: Vec<(u32, u32)>, progress: Progress) -> Vec<(i64, i64, bool)> {
    let mut groups: HashMap<u32, Vec<(u32, u32)>> = HashMap::new();
    for p in pairs {
        groups.entry(p.0).or_default().push(p);
    }
    let (done, total) = (AtomicUsize::new(0), groups.len());
    groups
        .into_par_iter()
        .flat_map_iter(|(first, list)| {
            let look = |i: u32| std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::problems::quietly(|| picture(lib, &all[i as usize]).map(|p| closely(&p))))).ok().flatten();
            let a = if stopping() { None } else { look(first) };
            let out: Vec<_> = a.map_or(Vec::new(), |a| {
                list.iter().filter_map(|(_, j)| Some((all[first as usize].item, all[*j as usize].item, compare(&a, &look(*j)?)?))).collect()
            });
            progress("Comparing what looks alike", done.fetch_add(1, Ordering::Relaxed) + 1, total);
            out
        })
        .collect()
}

pub fn find(lib: &Lib, progress: Progress) -> Res<usize> {
    // Prints are made from covers, and sizes are only known once those are made.
    crate::media::run(lib, progress)?;
    let mut all = items(&lib.db())?;
    make_prints(lib, &mut all, progress)?;
    if stopping() {
        return Err("Stopped. What's been looked at is kept, so it carries on from here.".into());
    }
    progress("Comparing what looks alike", 0, 0);
    // The same size and the same print: a plain copy. One stands in for all of them from here on.
    let mut first: HashMap<(i64, &[u8]), i64> = HashMap::new();
    let mut found: Vec<(i64, i64, bool)> = Vec::new();
    let mut copies: HashSet<i64> = HashSet::new();
    for o in all.iter().filter(|o| o.kind == IMAGE && o.print.len() == PRINT && !blank(&o.print)) {
        let one = *first.entry((o.size, &o.print)).or_insert(o.item);
        if one != o.item {
            found.push((one, o.item, false));
            copies.insert(o.item);
        }
    }
    drop(first);
    all.retain(|o| !copies.contains(&o.item));
    let pool = pool(cores())?;
    found.extend(pool.install(|| check(lib, &all, candidates(&all, IMAGE), progress)));
    found.extend(pool.install(|| candidates(&all, VIDEO)).into_iter().map(|(a, b)| (all[a as usize].item, all[b as usize].item, false)));
    if stopping() {
        return Err("Stopped. What's been looked at is kept, so it carries on from here.".into());
    }
    {
        let mut db = lib.db();
        let tx = db.transaction().map_err(err)?;
        tx.execute("delete from auto.alike", []).map_err(err)?;
        for (a, b, near) in &found {
            tx.execute("insert or ignore into auto.alike values(?1,?2,?3)", params![a.min(b), a.max(b), near]).map_err(err)?;
        }
        tx.commit().map_err(err)?;
    }
    lib.set_meta("dupes_at", Some(&crate::db::now().to_string()))?;
    Ok(found.len())
}

/// When they were last looked for, and the pairs: two items and whether they only nearly match.
#[tauri::command(async)]
pub fn duplicates(lib: State<Lib>) -> Res<serde_json::Value> {
    // The + keeps SQLite from trying every item with every other one.
    let see = visible(crate::library::open(&lib));
    let at = lib.meta("dupes_at").and_then(|v| v.parse::<i64>().ok());
    let db = lib.db();
    let pairs = crate::library::list(
        &db,
        &format!("select a,b,near from auto.alike x where +a in {see} and +b in {see} and not exists(select 1 from not_same n where n.a=x.a and n.b=x.b)"),
        [],
        |r| Ok(serde_json::json!([r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, bool>(2)?])),
    )?;
    Ok(serde_json::json!({ "at": at, "pairs": pairs }))
}

/// These are different things: don't show them together again.
#[tauri::command(async)]
pub fn not_duplicates(lib: State<Lib>, items: Vec<i64>) -> Res<()> {
    let mut db = lib.db();
    let tx = db.transaction().map_err(err)?;
    for a in &items {
        for b in items.iter().filter(|b| *b > a) {
            tx.execute("insert or ignore into not_same values(?1,?2)", [a, b]).map_err(err)?;
        }
    }
    tx.commit().map_err(err)
}

#[derive(serde::Deserialize)]
pub struct Group {
    keep: i64,
    drop: Vec<i64>,
}

/// Could `a` and `b` be one file? A network drive can be reached by several names, and only Windows'
/// own locks tell: while one name is held, the other can't be opened.
fn maybe_same(a: &Path, b: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    let network = |p: &Path| p.to_string_lossy().starts_with(r"\\?\UNC\");
    if a == b {
        return true;
    }
    if !network(a) && !network(b) {
        return false;
    }
    match std::fs::OpenOptions::new().read(true).share_mode(0).open(a) {
        Ok(_held) => std::fs::File::open(b).is_err(),
        Err(_) => true,
    }
}

/// The file itself, or its encrypted copy if that's all there is, and how long it is.
fn open(lib: &Lib, file: i64) -> Res<(Box<dyn Read>, u64)> {
    let (path, sealed) = reach(lib, file)?;
    if sealed.is_some() {
        let s = crate::secure::open(lib, file)?;
        let n = s.meta.size;
        return Ok((Box::new(s), n));
    }
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let n = f.metadata().map_err(|e| e.to_string())?.len();
    Ok((Box::new(f), n))
}

fn identical((mut x, mut left): (impl Read, u64), (mut y, other): (impl Read, u64)) -> std::io::Result<bool> {
    if left != other {
        return Ok(false);
    }
    let (mut p, mut q) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    while left > 0 {
        let n = left.min(1 << 20) as usize;
        x.read_exact(&mut p[..n])?;
        y.read_exact(&mut q[..n])?;
        if p[..n] != q[..n] {
            return Ok(false);
        }
        left -= n as u64;
    }
    Ok(true)
}

/// What was known about a deleted duplicate goes to the one that's kept.
fn merge(db: &Connection, from: i64, to: i64) -> rusqlite::Result<()> {
    for t in ["plays", "os"] {
        db.execute(&format!("update {t} set item_id=?2,src=?3 where item_id=?1"), [from, to, SRC_MERGED])?;
    }
    db.execute(
        "update items set favorite=max(items.favorite,o.favorite),title=coalesce(items.title,o.title),details=coalesce(items.details,o.details),date=coalesce(items.date,o.date),rating=coalesce(items.rating,o.rating),
           resume=case when items.resume>0 then items.resume else o.resume end,watched=items.watched+o.watched from (select * from items where id=?1) o where items.id=?2",
        [from, to],
    )?;
    db.execute("update items set watched=0,resume=0 where id=?1", [from])?;
    db.execute("insert or ignore into item_tags(item_id,tag_id,src) select ?2,tag_id,src from item_tags where item_id=?1 and tag_id not in (select tag_id from not_tags where item_id=?2)", [from, to])?;
    db.execute("insert or ignore into collection_items select collection_id,?2,pos from collection_items where item_id=?1", [from, to])?;
    for t in ["markers", "urls"] {
        db.execute(&format!("update {t} set item_id=?2 where item_id=?1 and not exists(select 1 from {t} where item_id=?2)"), [from, to])?;
    }
    Ok(())
}

/// Puts the others in the Recycle Bin. With `exact`, only those that are the same to the last byte.
fn keep(lib: &Lib, owner: isize, groups: &[Group], exact: bool) -> Res<crate::files::Done> {
    let mut go: Vec<(i64, i64)> = Vec::new(); // file, the one kept instead
    let mut skipped = 0;
    for g in groups {
        // Two ways to the same file would mean deleting the one that's kept.
        let real = |f: i64| -> Res<Option<std::path::PathBuf>> {
            Ok(match reach(lib, f)? {
                (_, Some(sealed)) => crate::secure::open(lib, f).ok().map(|_| sealed),
                (path, None) => std::fs::canonicalize(path).ok(),
            })
        };
        let Some(kept) = real(g.keep)? else {
            skipped += g.drop.len();
            continue;
        };
        for f in g.drop.iter().filter(|f| **f != g.keep) {
            let other = real(*f)?.is_some_and(|p| !maybe_same(&kept, &p));
            let same = || open(lib, g.keep).and_then(|a| Ok((a, open(lib, *f)?))).is_ok_and(|(a, b)| identical(a, b).unwrap_or(false));
            if other && (!exact || same()) {
                go.push((*f, g.keep));
            } else {
                skipped += 1;
            }
        }
    }
    if go.is_empty() {
        return Err(if exact { "Nothing was deleted: none of them turned out to be exact copies." } else { "Nothing was deleted: the one to keep, or the others, aren't on disk any more." }.into());
    }
    let mut done = crate::files::delete(lib, owner, &go.iter().map(|g| g.0).collect::<Vec<_>>())?;
    done.failed += skipped;
    let mut db = lib.db();
    let tx = db.transaction().map_err(err)?;
    for (f, kept) in go {
        let item = |id: i64| tx.query_row("select item_id from files where id=?1", [id], |r| r.get::<_, i64>(0)).map_err(err);
        let (from, to) = (item(f)?, item(kept)?);
        let gone: bool = tx.query_row("select not exists(select 1 from files where item_id=?1 and missing=0)", [from], |r| r.get(0)).map_err(err)?;
        if from != to && gone {
            merge(&tx, from, to).map_err(err)?;
        }
    }
    tx.commit().map_err(err)?;
    Ok(done)
}

#[tauri::command(async)]
pub fn keep_one(window: WebviewWindow, lib: State<Lib>, groups: Vec<Group>, exact: bool) -> Res<crate::files::Done> {
    keep(&lib, window.hwnd().map_err(|e| e.to_string())?.0 as isize, &groups, exact)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    /// Something with shapes in it. `face` changes a small part.
    fn drawing(w: u32, h: u32, seed: u32, face: bool) -> RgbImage {
        RgbImage::from_fn(w, h, |x, y| {
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            let wave = ((u * (5.0 + seed as f32)).sin() * (v * 7.0 + seed as f32).cos() * 100.0 + 128.0) as u8;
            if face && (0.45..0.53).contains(&u) && (0.4..0.48).contains(&v) {
                return Rgb([255 - wave, 255 - wave, 20]);
            }
            Rgb([wave, (u * 255.0) as u8, (v * 200.0) as u8])
        })
    }

    #[test]
    fn finds_resized_copies_and_keeps_history() {
        let base = std::env::temp_dir().join(format!("hizou-dupes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let pics = base.join("pics");
        std::fs::create_dir_all(pics.join("b")).unwrap();
        drawing(1200, 800, 1, false).save(pics.join("big.png")).unwrap();
        drawing(500, 333, 1, false).save(pics.join("small.jpg")).unwrap();
        drawing(1200, 800, 1, true).save(pics.join("face.png")).unwrap();
        for n in 2..6 {
            drawing(1200, 800, n, false).save(pics.join(format!("other{n}.png"))).unwrap();
        }
        for n in ["blank1.png", "blank2.png"] {
            RgbImage::from_pixel(600, if n == "blank1.png" { 400 } else { 401 }, Rgb([250, 250, 250])).save(pics.join(n)).unwrap();
        }
        std::fs::copy(pics.join("other2.png"), pics.join(r"b\copy.png")).unwrap();
        let lib = Lib::open(&base.join("data")).unwrap();
        lib.db().execute("insert into roots(path) values(?1)", [pics.to_string_lossy()]).unwrap();
        crate::scan::run(&lib, &|_, _, _| {}).unwrap();
        crate::media::run(&lib, &|_, _, _| {}).unwrap();
        let file = |name: &str| lib.db().query_row("select id,item_id from files where name=?1", [name], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).unwrap();
        find(&lib, &|_, _, _| {}).unwrap();
        let pairs = |near: bool| -> Vec<(i64, i64)> {
            let db = lib.db();
            let mut st = db.prepare("select a,b from auto.alike where near=?1").unwrap();
            let v = st.query_map([near], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().flatten().collect();
            v
        };
        let (big, small, face) = (file("big.png"), file("small.jpg"), file("face.png"));
        let (copy, two) = (file("copy.png"), file("other2.png"));
        let pair = |a: i64, b: i64| (a.min(b), a.max(b));
        let mut want = vec![pair(big.1, small.1)];
        if copy.1 != two.1 {
            want.push(pair(copy.1, two.1));
        }
        want.sort();
        assert_eq!(pairs(false), want);
        assert!(pairs(true).iter().all(|p| p.0 == face.1 || p.1 == face.1) && !pairs(true).is_empty());
        // the history goes to the one that's kept
        lib.db().execute("insert into plays(item_id,at) values(?1,5)", [small.1]).unwrap();
        lib.db().execute("update items set favorite=1,title='Mine' where id=?1", [small.1]).unwrap();
        // not the same bytes, so the careful way leaves it
        assert!(keep(&lib, 0, &[Group { keep: big.0, drop: vec![small.0] }], true).is_err());
        assert!(pics.join("small.jpg").exists());
        assert_eq!(keep(&lib, 0, &[Group { keep: big.0, drop: vec![small.0, big.0] }], false).unwrap().done, 1);
        assert!(!pics.join("small.jpg").exists() && pics.join("big.png").exists());
        let kept: (i64, String, i64) = lib.db().query_row("select favorite,title,(select count(*) from plays where item_id=?1) from items where id=?1", [big.1], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
        assert_eq!(kept, (1, "Mine".into(), 1));
        // an exact copy, checked byte by byte
        assert_eq!(keep(&lib, 0, &[Group { keep: file("other2.png").0, drop: vec![file("copy.png").0] }], true).unwrap().done, 1);
        assert!(pics.join("other2.png").exists() && !pics.join(r"b\copy.png").exists());
        drop(lib);
        let _ = std::fs::remove_dir_all(base);
    }
}
