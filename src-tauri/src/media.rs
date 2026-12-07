//! Makes what Stash didn't bring: details, covers, hover previews and scrubber sprites for new
//! videos, and thumbnails for new images. Runs in the background at low priority.
//!
//! Pictures that came from Stash are hard links to Stash's own files, so nothing here ever writes
//! into an existing file: each result is made under a temporary name and then renamed into place.

use crate::db::{err, Lib, HAS_COVER, HAS_PREVIEW, HAS_SPRITE, IMAGE, TRIED, VIDEO};
use crate::import::Progress;
use image::{imageops::FilterType, metadata::Orientation, ImageDecoder, ImageReader, RgbImage};
use rayon::prelude::*;
use rusqlite::params;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

const COVER_WIDTH: u32 = 640;

/// Set when Hizou is closing, so a long run stops at the next file.
pub static STOP: AtomicBool = AtomicBool::new(false);
/// Set when something more important wants a turn, such as looking through a folder just added.
pub static YIELD: AtomicBool = AtomicBool::new(false);

/// Covers made since the UI was last told: item, what it has now, width, height.
pub static MADE: Mutex<Vec<[i64; 4]>> = Mutex::new(Vec::new());

pub fn stopping() -> bool {
    STOP.load(Ordering::Relaxed) || YIELD.load(Ordering::Relaxed)
}

/// A picture's decoder, and how it has to be turned: phones often save photos on their side.
fn reader(path: &Path) -> Result<(impl ImageDecoder, Orientation), String> {
    let mut d = ImageReader::open(path).and_then(|r| r.with_guessed_format()).map_err(|e| e.to_string())?.into_decoder().map_err(|e| e.to_string())?;
    let turn = d.orientation().unwrap_or(Orientation::NoTransforms);
    Ok((d, turn))
}

pub fn load(path: &Path) -> Result<image::DynamicImage, String> {
    let (d, turn) = reader(path)?;
    let mut img = image::DynamicImage::from_decoder(d).map_err(|e| e.to_string())?;
    img.apply_orientation(turn);
    Ok(img)
}

/// Width and height, the right way up.
fn dimensions(path: &Path) -> Result<(u32, u32), String> {
    let (d, turn) = reader(path)?;
    let (w, h) = d.dimensions();
    Ok(if matches!(turn, Orientation::Rotate90 | Orientation::Rotate270 | Orientation::Rotate90FlipH | Orientation::Rotate270FlipH) { (h, w) } else { (w, h) })
}

/// Up to 0.7, photos that have to be turned got covers on their side. Once per library, those are
/// found and made again.
fn turn_covers(lib: &Lib, progress: Progress) -> Result<(), String> {
    if lib.meta("covers_turned").is_some() {
        return Ok(());
    }
    let all: Vec<(i64, PathBuf)> = {
        let db = lib.db();
        let mut st = db
            .prepare(
                "select i.id,d.path,f.name from items i join files f on f.item_id=i.id and f.main=1 join folders d on d.id=f.folder_id
                 where i.kind=1 and f.missing=0 and i.media&1 and (f.name like '%.jpg' or f.name like '%.jpeg' or f.name like '%.webp')",
            )
            .map_err(err)?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, Path::new(&r.get::<_, String>(1)?).join(r.get::<_, String>(2)?)))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    let done = AtomicUsize::new(0);
    let turned: Vec<i64> = all
        .par_iter()
        .filter(|(_, path)| {
            let n = done.fetch_add(1, Ordering::Relaxed) + 1;
            if n % 500 == 0 {
                progress("Checking which way up photos are", n, all.len());
            }
            !stopping() && std::panic::catch_unwind(|| reader(path).is_ok_and(|r| r.1 != Orientation::NoTransforms)).unwrap_or(false)
        })
        .map(|x| x.0)
        .collect();
    if stopping() {
        return Ok(()); // again next time
    }
    {
        let mut db = lib.db();
        let tx = db.transaction().map_err(err)?;
        for id in turned {
            tx.execute("update items set media=media&~?2 where id=?1", [id, HAS_COVER | TRIED]).map_err(err)?;
            tx.execute("update files set w=null,h=null where item_id=?1", [id]).map_err(err)?;
            tx.execute("delete from auto.prints where item_id=?1", [id]).map_err(err)?;
        }
        tx.commit().map_err(err)?;
    }
    lib.set_meta("covers_turned", Some("1"))
}

fn save_jpg(img: &RgbImage, to: &Path) -> Result<(), String> {
    let tmp = to.with_extension("partial");
    let f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::BufWriter::new(f), 84).encode_image(img).map_err(|e| e.to_string())?;
    std::fs::rename(tmp, to).map_err(|e| e.to_string())
}

/// A grid-sized copy of a picture, so scrolling never decodes full-size art.
pub fn shrink(from: &Path, to: &Path) -> Result<(), String> {
    let img = load(from)?;
    let img = if img.width() > COVER_WIDTH { img.resize(COVER_WIDTH, COVER_WIDTH * 4, FilterType::Triangle) } else { img };
    save_jpg(&img.to_rgb8(), to)
}

/// Full paths only: asking Windows for a bare "ffmpeg" would also look in the current folder.
pub fn tool(name: &str) -> Option<PathBuf> {
    let exe = format!("{name}.exe");
    std::env::split_paths(&std::env::var_os("PATH")?).filter(|d| d.is_absolute()).map(|d| d.join(&exe)).find(|p| p.is_file())
}

fn quiet(exe: &Path) -> Command {
    let mut c = Command::new(exe);
    c.stdin(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        const BELOW_NORMAL: u32 = 0x4000;
        c.creation_flags(NO_WINDOW | BELOW_NORMAL);
    }
    c
}

struct Job {
    item: i64,
    file: i64,
    kind: i64,
    path: PathBuf,
    media: i64,
    dur: Option<f64>,
    wide: Option<i64>,
}

fn probe(ffprobe: &Path, j: &mut Job, lib: &Lib) -> Option<()> {
    let out = quiet(ffprobe).args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams"]).arg(&j.path).output().ok()?;
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let stream = |t: &str| v["streams"].as_array()?.iter().find(|s| s["codec_type"] == t && s["disposition"]["attached_pic"] != 1);
    let video = stream("video")?;
    let num = |x: &serde_json::Value| x.as_str().and_then(|s| s.parse::<f64>().ok());
    let fps = video["avg_frame_rate"].as_str().and_then(|s| s.split_once('/')).and_then(|(a, b)| Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?)).filter(|f| f.is_finite());
    let (mut w, mut h) = (video["width"].as_i64(), video["height"].as_i64());
    // Phone videos are often stored on their side.
    let turn = video["side_data_list"].as_array().and_then(|l| l.iter().find_map(|d| d["rotation"].as_f64())).unwrap_or(0.0);
    if (turn.abs() / 90.0).round() as i64 % 2 == 1 {
        std::mem::swap(&mut w, &mut h);
    }
    j.dur = num(&v["format"]["duration"]).or_else(|| num(&video["duration"]));
    j.wide = w;
    lib.db()
        .execute(
            "update files set w=?2,h=?3,dur=?4,fps=?5,bitrate=?6,format=?7,vcodec=?8,acodec=?9 where id=?1",
            params![
                j.file,
                w,
                h,
                j.dur.unwrap_or(0.0),
                fps,
                num(&v["format"]["bit_rate"]).map(|b| b as i64),
                v["format"]["format_name"].as_str().and_then(|f| f.split(',').next()),
                video["codec_name"].as_str(),
                stream("audio").and_then(|a| a["codec_name"].as_str())
            ],
        )
        .ok()?;
    Some(())
}

pub fn frame(ffmpeg: &Path, path: &Path, at: f64, width: u32) -> Option<image::DynamicImage> {
    let out = quiet(ffmpeg)
        .args(["-v", "error", "-ss", &format!("{at:.3}"), "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-vf", &format!("scale='min({width},iw)':-2"), "-f", "image2pipe", "-c:v", "png", "-"])
        .output()
        .ok()?;
    image::load_from_memory(&out.stdout).ok()
}

fn preview(ffmpeg: &Path, j: &Job, dur: f64, to: &Path) -> Option<()> {
    const PARTS: usize = 12;
    const EACH: f64 = 0.75;
    let mut c = quiet(ffmpeg);
    c.args(["-v", "error", "-y"]);
    let parts = if dur > PARTS as f64 * EACH * 1.5 { PARTS } else { 1 };
    for i in 0..parts {
        let len = if parts == 1 { 9.0 } else { EACH };
        c.args(["-ss", &format!("{:.3}", dur * i as f64 / parts as f64), "-t", &format!("{len}"), "-i"]).arg(&j.path);
    }
    let mut graph = String::new();
    for i in 0..parts {
        graph += &format!("[{i}:v:0]scale=640:-2,setsar=1,fps=30,format=yuv420p[v{i}];");
    }
    for i in 0..parts {
        graph += &format!("[v{i}]");
    }
    graph += &format!("concat=n={parts}:v=1:a=0[v]");
    let tmp = to.with_extension("partial");
    c.args(["-filter_complex", &graph, "-map", "[v]", "-c:v", "libx264", "-crf", "23", "-preset", "fast", "-movflags", "+faststart", "-f", "mp4"]).arg(&tmp);
    (c.status().ok()?.success() && std::fs::metadata(&tmp).ok()?.len() > 1000).then_some(())?;
    std::fs::rename(tmp, to).ok()
}

/// A sheet of frames plus the index that says which one belongs to which moment (Stash's format).
fn sprite(ffmpeg: &Path, j: &Job, dur: f64, lib: &Lib) -> Option<()> {
    const SIDE: u32 = 6;
    let n = SIDE * SIDE;
    let mut sheet: Option<(RgbImage, u32, u32)> = None;
    let mut vtt = String::from("WEBVTT\n\n");
    let clock = |t: f64| format!("{:02}:{:02}:{:06.3}", (t / 3600.0) as u64, (t / 60.0) as u64 % 60, t % 60.0);
    for i in 0..n {
        if stopping() {
            return None;
        }
        let step = dur / n as f64;
        let img = frame(ffmpeg, &j.path, step * (i as f64 + 0.5), 160).map(|f| f.to_rgb8());
        if let (None, Some(f)) = (&sheet, &img) {
            sheet = Some((RgbImage::new(f.width() * SIDE, f.height() * SIDE), f.width(), f.height()));
        }
        let (s, w, h) = sheet.as_mut()?;
        let (x, y) = (i % SIDE * *w, i / SIDE * *h);
        if let Some(f) = img {
            image::imageops::replace(s, &f, x as i64, y as i64);
        }
        vtt += &format!("{} --> {}\nsprite.jpg#xywh={x},{y},{w},{h}\n\n", clock(step * i as f64), clock(step * (i + 1) as f64));
    }
    save_jpg(&sheet?.0, &lib.media(&format!("sprite/{}.jpg", j.item))).ok()?;
    let to = lib.media(&format!("sprite/{}.vtt", j.item));
    std::fs::write(to.with_extension("partial"), vtt).ok()?;
    std::fs::rename(to.with_extension("partial"), to).ok()
}

fn make(lib: &Lib, j: &mut Job, ffmpeg: Option<&Path>, ffprobe: Option<&Path>) {
    let mut has = j.media;
    let mut size = (0, 0);
    let cover = lib.media(&format!("cover/{}.jpg", j.item));
    if j.kind == IMAGE {
        if j.wide.is_none() {
            if let Ok((w, h)) = dimensions(&j.path) {
                size = (w as i64, h as i64);
                let _ = lib.db().execute("update files set w=?2,h=?3 where id=?1", params![j.file, w, h]);
            }
        }
        if has & HAS_COVER == 0 {
            let made = shrink(&j.path, &cover).is_ok()
                || ffmpeg.and_then(|f| frame(f, &j.path, 0.0, COVER_WIDTH)).is_some_and(|f| save_jpg(&f.to_rgb8(), &cover).is_ok());
            has |= if made { HAS_COVER } else { 0 };
        }
    } else {
        // Without ffmpeg nothing can be made; leave it untried so installing it later works.
        let (Some(ffmpeg), Some(ffprobe)) = (ffmpeg, ffprobe) else { return };
        if j.dur.is_none() {
            let _ = probe(ffprobe, j, lib);
        }
        let dur = j.dur.unwrap_or(0.0);
        if has & HAS_COVER == 0 && frame(ffmpeg, &j.path, dur * 0.2, COVER_WIDTH).is_some_and(|f| save_jpg(&f.to_rgb8(), &cover).is_ok()) {
            has |= HAS_COVER;
        }
        if dur > 0.0 {
            if has & HAS_PREVIEW == 0 && preview(ffmpeg, j, dur, &lib.media(&format!("preview/{}.mp4", j.item))).is_some() {
                has |= HAS_PREVIEW;
            }
            if has & HAS_SPRITE == 0 && sprite(ffmpeg, j, dur, lib).is_some() {
                has |= HAS_SPRITE;
            }
        }
    }
    if stopping() {
        return; // interrupted isn't the same as failed
    }
    let _ = lib.db().execute("update items set media=?2 where id=?1", [j.item, has | TRIED]);
    if j.kind == IMAGE {
        MADE.lock().unwrap_or_else(|e| e.into_inner()).push([j.item, has | TRIED, size.0, size.1]);
    }
}

/// Returns how many items were worked on.
pub fn run(lib: &Lib, progress: Progress) -> Result<usize, String> {
    turn_covers(lib, progress)?;
    let mut jobs: Vec<Job> = {
        let db = lib.db();
        let mut st = db
            .prepare(
                "select i.id,f.id,i.kind,d.path,f.name,i.media,f.dur,f.w from items i join files f on f.item_id=i.id and f.main=1 join folders d on d.id=f.folder_id join roots r on r.id=d.root_id
                 where f.missing=0 and (r.videos or r.images) and i.media&64=0 and ((i.kind=0 and (i.media&7<>7 or f.dur is null)) or (i.kind=1 and (i.media&1=0 or f.w is null)))
                 order by i.kind, f.added desc",
            )
            .map_err(err)?;
        let rows = st
            .query_map([], |r| {
                let dir: String = r.get(3)?;
                let name: String = r.get(4)?;
                Ok(Job { item: r.get(0)?, file: r.get(1)?, kind: r.get(2)?, path: Path::new(&dir).join(name), media: r.get(5)?, dur: r.get(6)?, wide: r.get(7)? })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    let (ffmpeg, ffprobe) = (tool("ffmpeg"), tool("ffprobe"));
    let (done, total) = (AtomicUsize::new(0), jobs.len());
    if total == 0 {
        return Ok(0);
    }
    // Images first, on half the cores. ffmpeg uses several by itself, so videos go a few at a time.
    let (mut images, mut videos): (Vec<Job>, Vec<Job>) = jobs.drain(..).partition(|j| j.kind == IMAGE);
    let half = std::thread::available_parallelism().map_or(4, |n| n.get() / 2).max(2);
    progress("Making covers and previews", 0, total);
    for (list, threads) in [(&mut images, half), (&mut videos, 3)] {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).start_handler(|_| crate::win::background_thread()).build().map_err(|e| e.to_string())?;
        pool.install(|| {
            list.par_iter_mut().for_each(|j| {
                if stopping() {
                    return;
                }
                // A broken picture can make a decoder panic; that only costs this one.
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make(lib, j, ffmpeg.as_deref(), ffprobe.as_deref()))).is_err() {
                    let _ = lib.db().execute("update items set media=media|?2 where id=?1", [j.item, TRIED]);
                }
                let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                if j.kind == VIDEO || n % 25 == 0 {
                    progress("Making covers and previews", n, total);
                }
            })
        });
    }
    Ok(total)
}
