//! Makes what Stash didn't bring: details, covers, hover previews and scrubber sprites for new
//! videos, and thumbnails for new images. Runs in the background at low priority.
//!
//! Pictures that came from Stash are hard links to Stash's own files, so nothing here ever writes
//! into an existing file: each result is made under a temporary name and then renamed into place.

use crate::db::{err, Lib, HAS_COVER, HAS_PREVIEW, HAS_SPRITE, IMAGE, TRIED, VIDEO};
use crate::import::Progress;
use crate::vault::LARGEST;
use image::{imageops::FilterType, metadata::Orientation, DynamicImage, ImageDecoder, ImageReader, RgbImage};
use rayon::prelude::*;
use rusqlite::params;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// What a PNG's reader may use beside the picture itself: for its texts, its colour profile and one row. All of
/// that is unpacked while the file is only being opened, before it waits for its share of the memory (`Room`).
const BESIDE: u64 = 64 << 20;

/// A picture's file. Anything can call itself a picture, so one that would fill the memory isn't read.
pub fn whole(path: &Path) -> Option<Vec<u8>> {
    std::fs::metadata(path).ok().filter(|m| m.len() <= LARGEST)?;
    std::fs::read(path).ok()
}

/// On the phone, Android opens what can't be opened here: HEIC, and photos with 200 million pixels.
#[cfg(mobile)]
pub use crate::phone::own::picture as by_android;
#[cfg(not(mobile))]
pub fn by_android(_: &[u8], _: u32) -> Option<(Vec<u8>, u32, u32)> {
    None
}

/// Big enough to make a cover from.
const FOR_COVERS: u32 = 1600;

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
    decoder(std::io::BufReader::new(std::fs::File::open(path).map_err(|e| e.to_string())?))
}

fn decoder<'a, R: std::io::BufRead + std::io::Seek + 'a>(from: R) -> Result<(impl ImageDecoder + 'a, Orientation), String> {
    let mut r = ImageReader::new(from).with_guessed_format().map_err(|e| e.to_string())?;
    let mut most = image::Limits::default();
    most.max_alloc = Some(if r.format() == Some(image::ImageFormat::Png) { LARGEST.min(BESIDE) } else { LARGEST });
    // A picture a billion pixels wide and one high is small until it's resized.
    (most.max_image_width, most.max_image_height) = (Some(65_535), Some(65_535));
    r.limits(most);
    let mut d = r.into_decoder().map_err(|e| e.to_string())?;
    let turn = d.orientation().unwrap_or(Orientation::NoTransforms);
    Ok((d, turn))
}

/// A picture's share of the memory: `LARGEST` at most, and all that are open at once get twice that. Others wait until
/// there's room.
struct Room(u64);
static OPEN: Mutex<u64> = Mutex::new(0);
static LEFT: Condvar = Condvar::new();

impl Room {
    fn take(n: u64) -> Room {
        let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        while *open > 0 && *open + n > 2 * LARGEST {
            open = LEFT.wait(open).unwrap_or_else(|e| e.into_inner());
        }
        *open += n;
        Room(n)
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        *OPEN.lock().unwrap_or_else(|e| e.into_inner()) -= self.0;
        LEFT.notify_all();
    }
}

fn decode((d, turn): (impl ImageDecoder, Orientation)) -> Result<(DynamicImage, Room), String> {
    if d.total_bytes() > LARGEST {
        return Err("this picture is too big".into());
    }
    let room = Room::take(d.total_bytes());
    let mut img = DynamicImage::from_decoder(d).map_err(|e| e.to_string())?;
    img.apply_orientation(turn);
    Ok((img, room))
}

pub fn load(path: &Path) -> Result<DynamicImage, String> {
    decode(reader(path)?).map(|x| x.0)
}

/// One that's in memory, as it came out of the vault.
pub fn load_bytes(b: &[u8]) -> Result<DynamicImage, String> {
    decode(decoder(std::io::Cursor::new(b))?).map(|x| x.0)
}

fn load_small(jpg: &[u8]) -> Result<(DynamicImage, Room), String> {
    let d = decoder(std::io::Cursor::new(jpg))?;
    decode(d)
}

/// Width and height, the right way up.
fn dimensions((d, turn): (impl ImageDecoder, Orientation)) -> Result<(u32, u32), String> {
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
                 where i.kind=1 and f.missing=0 and f.original=1 and i.media&1 and (f.name like '%.jpg' or f.name like '%.jpeg' or f.name like '%.webp')",
            )
            .map_err(err)?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, Path::new(&r.get::<_, String>(1)?).join(r.get::<_, String>(2)?)))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    let done = AtomicUsize::new(0);
    let turned: Vec<i64> = pool(cores() / 2)?.install(|| all
        .par_iter()
        .filter(|(_, path)| {
            let n = done.fetch_add(1, Ordering::Relaxed) + 1;
            if n % 500 == 0 {
                progress("Checking which way up photos are", n, all.len());
            }
            !stopping() && std::panic::catch_unwind(|| crate::problems::quietly(|| reader(path).is_ok_and(|r| r.1 != Orientation::NoTransforms))).unwrap_or(false)
        })
        .map(|x| x.0)
        .collect());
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

pub fn cores() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get())
}

/// Threads that let everything else on the PC go first.
pub fn pool(threads: usize) -> Result<rayon::ThreadPool, String> {
    rayon::ThreadPoolBuilder::new().num_threads(threads.max(2)).start_handler(|_| crate::win::background_thread()).build().map_err(|e| e.to_string())
}

fn save_jpg(img: &RgbImage, to: &Path) -> Result<(), String> {
    let tmp = to.with_extension("partial");
    let f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::BufWriter::new(f), 84).encode_image(img).map_err(|e| e.to_string())?;
    std::fs::rename(tmp, to).map_err(|e| e.to_string())
}

/// A grid-sized copy of a picture, so scrolling never decodes full-size art.
pub fn shrink(from: &Path, to: &Path) -> Result<(), String> {
    save_jpg(&shrunk(decode(reader(from)?)?), to)
}

fn shrunk((img, _room): (DynamicImage, Room)) -> RgbImage {
    let img = if img.width() > COVER_WIDTH { img.resize(COVER_WIDTH, COVER_WIDTH * 4, FilterType::Triangle) } else { img };
    img.to_rgb8()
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

/// Runs ffmpeg or ffprobe and returns what it wrote, and whether it was happy. One that hangs is
/// stopped, and so is one that's still going when Hizou closes.
fn finish(mut c: Command, secs: u64) -> Option<(Vec<u8>, bool)> {
    use std::io::Read;
    use std::sync::mpsc::{channel, RecvTimeoutError};
    let mut child = c.stdout(Stdio::piped()).spawn().ok()?;
    let mut from = child.stdout.take()?;
    let (send, wrote) = channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = from.read_to_end(&mut out);
        let _ = send.send(out);
    });
    let start = Instant::now();
    let out = loop {
        match wrote.recv_timeout(Duration::from_millis(100)) {
            Ok(out) => break Some(out),
            Err(RecvTimeoutError::Timeout) if !STOP.load(Ordering::Relaxed) && start.elapsed().as_secs() < secs => {}
            Err(_) => {
                let _ = child.kill();
                break None;
            }
        }
    };
    let happy = child.wait().ok()?.success();
    Some((out?, happy))
}

/// A "video" can really be a list of other files or web addresses, and opening it would contact them.
/// These go before every file ffmpeg opens: only formats that hold the video themselves, only from disk.
/// (srt and ass are subtitles inside an avi.)
const ONLY_VIDEOS: [&str; 4] = [
    "-protocol_whitelist",
    "file",
    "-format_whitelist",
    VIDEOS,
];
pub const VIDEOS: &str = "mov,mp4,matroska,webm,avi,asf,asf_o,flv,live_flv,mpeg,mpegts,mpegvideo,m4v,h264,hevc,obu,ivf,ogg,rm,dv,mxf,wtv,nut,nsv,swf,srt,ass,\
     gif,apng,image2,bmp_pipe,gif_pipe,jpeg_pipe,jpegls_pipe,j2k_pipe,jpegxl_pipe,jpegxl_anim,png_pipe,tiff_pipe,webp_pipe,webp_anim,qoi_pipe";

/// The same, seen from the first bytes, for the player too. Lists are text, and no real video or
/// picture starts like that.
pub fn genuine(path: &Path) -> bool {
    std::fs::File::open(path).is_ok_and(genuine_in)
}

pub fn genuine_in(f: impl std::io::Read) -> bool {
    use std::io::Read;
    let mut head = Vec::new();
    f.take(64).read_to_end(&mut head).is_ok() && !is_text(&head)
}

fn is_text(head: &[u8]) -> bool {
    if head.starts_with(&[0xff, 0xfe]) || head.starts_with(&[0xfe, 0xff]) {
        return true;
    }
    let head = head.strip_prefix(b"\xef\xbb\xbf").unwrap_or(head);
    let space = |b: &u8| matches!(b, 9..=13 | 32);
    let first = head.iter().find(|b| !space(b));
    matches!(first, Some(b'#' | b'[')) || (first.is_some() && head.iter().all(|b| space(b) || (*b > 32 && *b != 127)))
}

struct Job {
    item: i64,
    file: i64,
    kind: i64,
    path: PathBuf,
    media: i64,
    dur: Option<f64>,
    wide: Option<i64>,
    /// There's only the encrypted copy.
    sealed: bool,
}

/// Files the player couldn't make a cover of. They get another try the next time Hizou starts.
static GAVE_UP: Mutex<Vec<i64>> = Mutex::new(Vec::new());

impl Job {
    /// Is there something the player can do for this video without ffmpeg?
    fn for_the_eye(&self) -> bool {
        const BOTH: i64 = HAS_COVER | HAS_SPRITE;
        crate::eye::there() && (self.dur.is_none() || self.media & BOTH != BOTH) && !GAVE_UP.lock().unwrap_or_else(|e| e.into_inner()).contains(&self.item)
    }
}

/// Everything but the hover preview, with the player's engine. That one stays untried, so it's made
/// if ffmpeg gets installed.
fn make_by_eye(lib: &Lib, j: &mut Job) -> Option<i64> {
    let before = (j.media, j.dur);
    let mut has = j.media;
    let eye = if j.sealed { crate::eye::open_sealed(j.file) } else { crate::eye::open(&j.path) };
    if let Some(eye) = eye {
        if let Some(d) = eye.details().filter(|_| j.dur.is_none()) {
            let saved = lib.db().execute(
                "update files set w=?2,h=?3,dur=?4,fps=?5,bitrate=?6,format=?7,vcodec=?8,acodec=?9 where id=?1",
                params![j.file, d.w, d.h, eye.dur, d.fps, d.bitrate, d.format, d.video, d.audio],
            );
            j.dur = saved.is_ok().then_some(eye.dur);
        }
        if has & HAS_COVER == 0 && eye.frame(eye.dur * 0.2, COVER_WIDTH).is_some_and(|f| store_jpg(lib, &f.to_rgb8(), &format!("cover/{}.jpg", j.item)).is_ok()) {
            has |= HAS_COVER;
        }
        if has & HAS_SPRITE == 0 && eye.dur > 0.0 && sprite(|at| eye.frame(at, 160), j, eye.dur, lib).is_some() {
            has |= HAS_SPRITE;
        }
    }
    j.media = has;
    if !stopping() && (j.sealed || j.path.is_file()) && j.for_the_eye() {
        GAVE_UP.lock().unwrap_or_else(|e| e.into_inner()).push(j.item);
    }
    (before != (has, j.dur)).then_some(has)
}

fn probe(ffprobe: &Path, j: &mut Job, lib: &Lib) -> Option<()> {
    if !genuine(&j.path) {
        return None;
    }
    let mut c = quiet(ffprobe);
    c.args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams"]).args(ONLY_VIDEOS).arg(&j.path);
    let v: serde_json::Value = serde_json::from_slice(&finish(c, 120)?.0).ok()?;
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

pub fn frame(ffmpeg: &Path, path: &Path, at: f64, width: u32) -> Option<DynamicImage> {
    if !genuine(path) {
        return None;
    }
    let mut c = quiet(ffmpeg);
    c.args(["-v", "error"]).args(ONLY_VIDEOS).args(["-ss", &format!("{at:.3}"), "-i"]).arg(path).args(["-frames:v", "1", "-vf", &format!("scale='min({width},iw)':-2"), "-f", "image2pipe", "-c:v", "png", "-"]);
    image::load_from_memory(&finish(c, 120)?.0).ok()
}

fn preview(ffmpeg: &Path, j: &Job, dur: f64, to: &Path) -> Option<()> {
    const PARTS: usize = 12;
    const EACH: f64 = 0.75;
    if !genuine(&j.path) {
        return None;
    }
    let mut c = quiet(ffmpeg);
    c.args(["-v", "error", "-y"]);
    let parts = if dur > PARTS as f64 * EACH * 1.5 { PARTS } else { 1 };
    for i in 0..parts {
        let len = if parts == 1 { 9.0 } else { EACH };
        c.args(ONLY_VIDEOS).args(["-ss", &format!("{:.3}", dur * i as f64 / parts as f64), "-t", &format!("{len}"), "-i"]).arg(&j.path);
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
    (finish(c, 900)?.1 && std::fs::metadata(&tmp).ok()?.len() > 1000).then_some(())?;
    std::fs::rename(tmp, to).ok()
}

/// A sheet of frames plus the index that says which one belongs to which moment (Stash's format).
fn sprite(look: impl Fn(f64) -> Option<DynamicImage>, j: &Job, dur: f64, lib: &Lib) -> Option<()> {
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
        let img = look(step * (i as f64 + 0.5)).map(|f| f.to_rgb8());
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
    store_jpg(lib, &sheet?.0, &format!("sprite/{}.jpg", j.item)).ok()?;
    store(lib, vtt.as_bytes(), &format!("sprite/{}.vtt", j.item)).ok()
}

/// Something that was made of a video or picture. With a vault, it's never on the disk as it is, not even
/// for a moment. (Only the preview of an ordinary video is, until it's encrypted: ffmpeg needs a file. See `seal`.)
fn store(lib: &Lib, bytes: &[u8], rel: &str) -> Result<(), String> {
    match lib.keys() {
        Some(keys) => crate::vault::write_whole(&lib.media(&format!("{rel}.{}", crate::db::PICTURE)), &crate::vault::seal_picture(&keys, rel, bytes)?),
        None => crate::vault::write_whole(&lib.media(rel), bytes),
    }
}

fn store_jpg(lib: &Lib, img: &RgbImage, rel: &str) -> Result<(), String> {
    let mut jpg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 84).encode_image(img).map_err(|e| e.to_string())?;
    store(lib, &jpg, rel)
}

/// The cover of an ordinary file.
fn store_cover(lib: &Lib, img: &RgbImage, item: i64) -> Result<(), String> {
    let rel = format!("cover/{item}.jpg");
    if lib.keys().is_some() { store_jpg(lib, img, &rel) } else { save_jpg(img, &lib.media(&rel)) }
}

/// What there is for an item now: file, item, width, height (0 if they were known) and `media`.
type Made = [i64; 5];

fn save_made(lib: &Lib, list: Vec<Made>) -> Result<(), String> {
    let mut db = lib.db();
    let tx = db.transaction().map_err(err)?;
    for [file, item, w, h, media] in list {
        if w > 0 {
            tx.execute("update files set w=?2,h=?3 where id=?1", [file, w, h]).map_err(err)?;
        }
        tx.execute("update items set media=?2 where id=?1", [item, media]).map_err(err)?;
    }
    tx.commit().map_err(err)
}

/// With a vault, nothing that was made stays readable.
fn seal(lib: &Lib, item: i64) {
    for p in [format!("cover/{item}.jpg"), format!("preview/{item}.mp4"), format!("sprite/{item}.jpg"), format!("sprite/{item}.vtt")] {
        let _ = lib.seal_picture(&p); // what can't be sealed now is tidied up later (secure.rs)
    }
}

/// A picture that's only in the vault. Its details were lost with the library, or never made.
fn make_sealed(lib: &Lib, j: &Job) -> Option<Made> {
    let mut file = crate::secure::open(lib, j.file).ok()?;
    if file.meta.size > LARGEST {
        return Some([j.file, j.item, 0, 0, j.media | TRIED]);
    }
    let bytes = file.all().ok()?;
    let from = || decoder(std::io::Cursor::new(&bytes[..]));
    let (mut w, mut h) = from().and_then(dimensions).unwrap_or((0, 0));
    // Never on the disk as it is, not even for a moment.
    let rel = format!("cover/{}.jpg", j.item);
    let opened = from().and_then(decode).or_else(|e| {
        let (jpg, aw, ah) = by_android(&bytes, FOR_COVERS).ok_or(e)?;
        (w, h) = (aw, ah);
        load_small(&jpg)
    });
    let made = opened.and_then(|p| {
        lib.keys().ok_or("The vault is shut.")?;
        store_jpg(lib, &shrunk(p), &rel)
    });
    let made = made.is_ok();
    Some([j.file, j.item, w as i64, h as i64, j.media | TRIED | if made { HAS_COVER } else { 0 }])
}

/// None if it couldn't be tried: there's nothing to do it with, Hizou is closing, or the drive isn't connected.
fn make(lib: &Lib, j: &mut Job, ffmpeg: Option<&Path>, ffprobe: Option<&Path>) -> Option<Made> {
    if j.sealed && j.kind == IMAGE {
        return make_sealed(lib, j);
    }
    // A video that was cut in the vault (clip.rs). Only the player can read it there.
    if j.sealed {
        return make_by_eye(lib, j).map(|has| [j.file, j.item, 0, 0, has]);
    }
    if !j.path.is_file() {
        return None;
    }
    let mut has = j.media;
    let mut size = (0, 0);
    if j.kind == IMAGE {
        if j.wide.is_none() {
            if let Ok((w, h)) = reader(&j.path).and_then(dimensions) {
                size = (w as i64, h as i64);
            }
        }
        if has & HAS_COVER == 0 {
            let made = reader(&j.path).and_then(decode).and_then(|p| store_cover(lib, &shrunk(p), j.item)).is_ok()
                || ffmpeg.and_then(|f| frame(f, &j.path, 0.0, COVER_WIDTH)).is_some_and(|f| store_cover(lib, &f.to_rgb8(), j.item).is_ok())
                || whole(&j.path).and_then(|b| by_android(&b, FOR_COVERS)).is_some_and(|(jpg, w, h)| {
                    size = (w as i64, h as i64);
                    load_small(&jpg).and_then(|p| store_cover(lib, &shrunk(p), j.item)).is_ok()
                });
            has |= if made { HAS_COVER } else { 0 };
        }
    } else {
        let (Some(ffmpeg), Some(ffprobe)) = (ffmpeg, ffprobe) else {
            let made = make_by_eye(lib, j);
            seal(lib, j.item);
            return made.filter(|_| j.path.is_file()).map(|has| [j.file, j.item, 0, 0, has]);
        };
        if j.dur.is_none() {
            let _ = probe(ffprobe, j, lib);
        }
        let dur = j.dur.unwrap_or(0.0);
        if has & HAS_COVER == 0 && frame(ffmpeg, &j.path, dur * 0.2, COVER_WIDTH).is_some_and(|f| store_cover(lib, &f.to_rgb8(), j.item).is_ok()) {
            has |= HAS_COVER;
        }
        if dur > 0.0 {
            if has & HAS_PREVIEW == 0 && preview(ffmpeg, j, dur, &lib.media(&format!("preview/{}.mp4", j.item))).is_some() {
                has |= HAS_PREVIEW;
            }
            if has & HAS_SPRITE == 0 && sprite(|at| frame(ffmpeg, &j.path, at, 160), j, dur, lib).is_some() {
                has |= HAS_SPRITE;
            }
        }
    }
    seal(lib, j.item);
    if stopping() || !j.path.is_file() {
        return None; // interrupted isn't the same as failed
    }
    if j.kind == IMAGE {
        MADE.lock().unwrap_or_else(|e| e.into_inner()).push([j.item, has | TRIED, size.0, size.1]);
    }
    Some([j.file, j.item, size.0, size.1, has | TRIED])
}

/// Returns how many items were worked on.
pub fn run(lib: &Lib, progress: Progress) -> Result<usize, String> {
    turn_covers(lib, progress)?;
    let mut jobs: Vec<Job> = {
        let db = lib.db();
        let mut st = db
            .prepare(
                "select i.id,f.id,i.kind,d.path,f.name,i.media,f.dur,f.w,f.original=0 from items i join files f on f.item_id=i.id and f.main=1 join folders d on d.id=f.folder_id join roots r on r.id=d.root_id
                 where f.missing=0 and (f.original=1 or i.kind=1 or (f.blob not like '0/%' and (i.media&5<>5 or f.dur is null))) and (r.videos or r.images) and i.media&64=0 and ((i.kind=0 and (i.media&7<>7 or f.dur is null)) or (i.kind=1 and (i.media&1=0 or f.w is null)))
                 order by i.kind, f.added desc",
            )
            .map_err(err)?;
        let rows = st
            .query_map([], |r| {
                let dir: String = r.get(3)?;
                let name: String = r.get(4)?;
                Ok(Job { item: r.get(0)?, file: r.get(1)?, kind: r.get(2)?, path: Path::new(&dir).join(name), media: r.get(5)?, dur: r.get(6)?, wide: r.get(7)?, sealed: r.get(8)? })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    let (ffmpeg, ffprobe) = (tool("ffmpeg"), tool("ffprobe"));
    if ffmpeg.is_none() || ffprobe.is_none() {
        jobs.retain(|j| j.kind == IMAGE || j.for_the_eye());
    }
    jobs.retain(|j| !j.sealed || j.kind == IMAGE || j.for_the_eye());
    let (done, total) = (AtomicUsize::new(0), jobs.len());
    if total == 0 {
        return Ok(0);
    }
    // Images first, on half the cores. ffmpeg uses several by itself, so videos go a few at a time.
    let (mut images, mut videos): (Vec<Job>, Vec<Job>) = jobs.drain(..).partition(|j| j.kind == IMAGE);
    // Images are written down many at a time: each time waits for the disk.
    let made: Mutex<Vec<Made>> = Mutex::new(Vec::new());
    progress("Making covers and previews", 0, total);
    for (list, threads) in [(&mut images, cores() / 2), (&mut videos, if cfg!(mobile) { 2 } else { 3 })] {
        pool(threads)?.install(|| {
            list.par_iter_mut().for_each(|j| {
                if stopping() {
                    return;
                }
                // A broken picture can make a decoder panic; that only costs this one.
                let broken = Some([j.file, j.item, 0, 0, j.media | TRIED]);
                if let Some(m) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::problems::quietly(|| make(lib, j, ffmpeg.as_deref(), ffprobe.as_deref())))).unwrap_or(broken) {
                    let mut list = made.lock().unwrap_or_else(|e| e.into_inner());
                    list.push(m);
                    if j.kind == VIDEO || list.len() >= 200 {
                        let list = std::mem::take(&mut *list);
                        let _ = save_made(lib, list);
                    }
                }
                let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                if j.kind == VIDEO || n % 25 == 0 {
                    progress("Making covers and previews", n, total);
                }
            })
        });
    }
    save_made(lib, made.into_inner().unwrap_or_else(|e| e.into_inner()))?;
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture that's small itself, with a colour profile that isn't.
    fn heavy(w: u32, h: u32, profile: usize) -> Vec<u8> {
        use image::ImageEncoder;
        let mut out = Vec::new();
        let mut e = image::codecs::png::PngEncoder::new(&mut out);
        if profile > 0 {
            e.set_icc_profile(vec![0; profile]).unwrap();
        }
        e.write_image(&vec![7; w as usize * h as usize * 8], w, h, image::ExtendedColorType::Rgba16).unwrap();
        out
    }

    #[test]
    fn a_small_picture_cant_take_all_the_memory() {
        let bomb = heavy(1, 1, 100 << 20);
        assert!(bomb.len() < 1 << 20, "{}", bomb.len());
        let long = decoder(std::io::Cursor::new(&bomb[..])).map(|(mut d, _)| d.icc_profile().ok().flatten().map_or(0, |p| p.len()));
        assert!(long.is_err() || long.is_ok_and(|n| n == 0), "the profile was unpacked");
        // An ordinary profile stays, and big pictures open as before: very wide ones, and more than 64 MB of pixels.
        let (mut d, _) = decoder(std::io::Cursor::new(heavy(1, 1, 3 << 20))).unwrap();
        assert_eq!(d.icc_profile().unwrap().unwrap().len(), 3 << 20);
        for (w, h) in [(65_535, 3), (4000, 3000)] {
            let img = load_bytes(&heavy(w, h, 0)).unwrap();
            assert_eq!((img.width(), img.height()), (w, h));
        }
    }

    /// An encrypted library with one ordinary picture and one that's only in the vault.
    #[test]
    fn covers_are_never_readable_with_a_vault() {
        let base = std::env::temp_dir().join(format!("hizou-covers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("pics")).unwrap();
        let lib = Lib::open(&base.join("data")).unwrap();
        let (file, keys) = crate::vault::KeyFile::create("a good password", "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01").unwrap();
        crate::secure::encrypt_library(&lib, &file, std::sync::Arc::new(keys)).unwrap();
        let path = base.join("pics").join("sea.png");
        std::fs::write(&path, heavy(30, 20, 0)).unwrap();
        // Where it would be written readably, nothing can be.
        for p in ["cover/7.jpg", "cover/7.partial"] {
            std::fs::create_dir_all(lib.media(p)).unwrap();
        }
        let mut j = Job { item: 7, file: 1, kind: IMAGE, path, media: 0, dur: None, wide: None, sealed: false };
        assert_eq!(make(&lib, &mut j, None, None), Some([1, 7, 30, 20, HAS_COVER | TRIED]));
        assert!(load_bytes(&lib.picture("cover/7.jpg").unwrap()).is_ok());

        // One that's only in the vault and says it's larger than any picture: it isn't read, and not tried again.
        crate::secure::use_dir(&lib, &base.join("vault")).unwrap();
        lib.db().execute("insert into roots(path,guard) values(?1,2)", [base.join("pics").to_string_lossy()]).unwrap();
        let says = crate::vault::Meta { path: base.join("pics").join("huge.png").to_string_lossy().into_owned(), root: base.join("pics").to_string_lossy().into_owned(), size: LARGEST + 1, mtime: 5, btime: None, sha256: "0".repeat(64) };
        let (id, dir) = crate::secure::vault_dir(&lib).unwrap();
        let name = crate::vault::seal_nothing(&lib.keys().unwrap(), &says, &dir).unwrap();
        assert!(crate::secure::take_in(&mut lib.db(), &format!("{id}/{name}"), &says).unwrap());
        let (file, item): (i64, i64) = lib.db().query_row("select id,item_id from files where name='huge.png'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert!(crate::secure::open(&lib, file).unwrap().all().unwrap_err().to_string().contains("too big"));
        let mut j = Job { item, file, kind: IMAGE, path: base.join("pics").join("huge.png"), media: 0, dur: None, wide: None, sealed: true };
        assert_eq!(make(&lib, &mut j, None, None), Some([file, item, 0, 0, TRIED]));
        drop(lib);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn lists_are_not_videos() {
        for t in [&b"#EXTM3U\nhttp://x"[..], b"\xef\xbb\xbf  #EXTM3U\n\0\0", b"[playlist]\nFile1=x", b"ffconcat version 1.0\nfile x", b"# mpv EDL v0\nx", b"\xff\xfe#\0", b"http://example.com/a"] {
            assert!(is_text(t));
        }
        for v in [&b"\x1a\x45\xdf\xa3\x01"[..], b"\0\0\0\x23ftypisom\0\0", b"RIFF1234AVI LIST8888hdrlavih8\0\0\0", b"OggS\0\x02", b"FLV\x01\x05", b"G@\0\x10\0", b"\0\0\x01\xba", b"\x89PNG\r\n\x1a\n", b""] {
            assert!(!is_text(v));
        }
    }

    /// A web stream's list with an empty music tag in front isn't text by its first bytes. ffmpeg itself has to refuse it.
    #[test]
    fn a_disguised_list_contacts_nobody() {
        let Some(ffmpeg) = tool("ffmpeg") else { return };
        let web = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        web.set_nonblocking(true).unwrap();
        let at = std::env::temp_dir().join(format!("hizou-list-{}.mp4", std::process::id()));
        let mut b = b"ID3\x03\0\0\0\0\0\0".to_vec();
        b.extend(format!(r#"<?xml version="1.0"?><MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" profiles="urn:mpeg:dash:profile:isoff-on-demand:2011" mediaPresentationDuration="PT10S"><Period><AdaptationSet contentType="video" mimeType="video/mp4"><Representation id="1" bandwidth="1000" codecs="avc1.4d401e" width="64" height="64"><BaseURL>http://{}/</BaseURL><SegmentTemplate media="s$Number$.m4s" initialization="init.mp4" duration="10" startNumber="1"/></Representation></AdaptationSet></Period></MPD>"#, web.local_addr().unwrap()).bytes());
        std::fs::write(&at, b).unwrap();
        assert!(genuine(&at) && frame(&ffmpeg, &at, 0.0, 64).is_none());
        let _ = crate::eye::ENGINE.set(Path::new(env!("CARGO_MANIFEST_DIR")).join("../vendor/mpv/libmpv-2.dll"));
        assert!(crate::eye::open(&at).is_none());
        assert!(web.accept().is_err());
        let _ = std::fs::remove_file(at);
    }

    /// What the player sees is what ffmpeg sees.
    #[test]
    fn the_eye_sees_the_same() {
        let Some(ffmpeg) = tool("ffmpeg") else { return };
        let _ = crate::eye::ENGINE.set(Path::new(env!("CARGO_MANIFEST_DIR")).join("../vendor/mpv/libmpv-2.dll"));
        let at = |n: &str| std::env::temp_dir().join(format!("hizou-eye-{}-{n}", std::process::id()));
        let make = |args: &[&str], to: &Path| {
            let mut c = quiet(&ffmpeg);
            c.args(["-v", "error", "-y"]).args(args).arg(to);
            assert!(finish(c, 60).is_some_and(|x| x.1), "{args:?}");
        };
        let (wide, side, small, sound) = (at("ネ, 'wide' [1].mp4"), at("side.mp4"), at("small.mkv"), at("sound.mp4"));
        make(&["-f", "lavfi", "-i", "testsrc2=s=1280x720:r=25:d=10", "-f", "lavfi", "-i", "sine=d=10", "-pix_fmt", "yuv420p", "-c:v", "libx264", "-g", "250", "-c:a", "aac"], &wide);
        make(&["-display_rotation", "90", "-i", &wide.to_string_lossy(), "-c", "copy"], &side);
        make(&["-f", "lavfi", "-i", "testsrc2=s=320x180:r=25:d=2", "-pix_fmt", "yuv420p", "-c:v", "libx264"], &small);
        make(&["-f", "lavfi", "-i", "sine=d=2", "-c:a", "aac"], &sound);
        for (p, w, h, dur, (cw, ch)) in [(&wide, 1280, 720, 10.0, (640, 360)), (&side, 720, 1280, 10.0, (640, 1138)), (&small, 320, 180, 2.0, (320, 180))] {
            let eye = crate::eye::open(p).unwrap();
            let d = eye.details().unwrap();
            assert!((d.w, d.h) == (w, h) && (eye.dur - dur).abs() < 0.1 && d.video.as_deref() == Some("h264") && d.fps == Some(25.0), "{d:?} {}", eye.dur);
            assert_eq!(d.audio.is_some(), p != &small);
            for share in [0.2, 0.7, 0.1, 0.95] {
                let (a, b) = (eye.frame(dur * share, 640).unwrap().to_rgb8(), frame(&ffmpeg, p, dur * share, 640).unwrap().to_rgb8());
                assert!((a.width(), a.height()).abs_diff((cw, ch)) <= 2 && b.dimensions().abs_diff(a.dimensions()) <= 2, "{:?} {:?}", a.dimensions(), b.dimensions());
                let b = image::imageops::resize(&b, a.width(), a.height(), FilterType::Triangle);
                let off: u64 = a.iter().zip(b.iter()).map(|(x, y)| x.abs_diff(*y) as u64).sum::<u64>() / a.len() as u64;
                assert!(off < 12, "{p:?} at {share}: {off}");
            }
            drop(eye);
            std::fs::rename(p, p.with_extension("moved")).expect("the file is free again");
            std::fs::remove_file(p.with_extension("moved")).unwrap();
        }
        assert!(crate::eye::open(&sound).is_none());
        // A smaller copy has the same colors as its original, though neither says what they are.
        let (big, copy) = (at("big.mp4"), at("copy.mkv"));
        make(&["-f", "lavfi", "-i", "testsrc2=s=1280x720:r=25:d=4", "-pix_fmt", "yuv420p", "-c:v", "libx264"], &big);
        make(&["-i", &big.to_string_lossy(), "-vf", "scale=640:-2", "-c:v", "libx264"], &copy);
        let seen = [&big, &copy].map(|p| crate::eye::open_to_compare(p).unwrap().frame(2.0, 160).unwrap().to_rgb8());
        let off = seen[0].iter().zip(seen[1].iter()).map(|(x, y)| x.abs_diff(*y) as u64).sum::<u64>() / seen[0].len() as u64;
        assert!(off < 4, "{off}");
        [big, copy].iter().for_each(|p| std::fs::remove_file(p).unwrap());
        let _ = std::fs::remove_file(sound);
        // Nothing but files that hold the video themselves
        let list = at("list.mp4");
        std::fs::write(&list, b"ID3\x03\0\0\0\0\0\0<?xml version=\"1.0\"?><MPD xmlns=\"urn:mpeg:dash:schema:mpd:2011\"></MPD>").unwrap();
        assert!(genuine(&list) && crate::eye::open(&list).is_none());
        let _ = std::fs::remove_file(list);
    }

    trait Near {
        fn abs_diff(self, other: Self) -> u32;
    }
    impl Near for (u32, u32) {
        fn abs_diff(self, o: Self) -> u32 {
            self.0.abs_diff(o.0).max(self.1.abs_diff(o.1))
        }
    }

    /// A real picture and a real video still open.
    #[test]
    fn real_files_still_open() {
        let Some(ffmpeg) = tool("ffmpeg") else { return };
        for (name, codec) in [("mp4", "mpeg4"), ("mkv", "mpeg4"), ("avi", "mpeg4"), ("wmv", "wmv2"), ("flv", "flv"), ("ts", "mpeg2video"), ("mpg", "mpeg2video"), ("webm", "libvpx"), ("gif", "gif"), ("png", "png"), ("jpg", "mjpeg"), ("webp", "libwebp"), ("avif", "libaom-av1"), ("bmp", "bmp")] {
            let at = std::env::temp_dir().join(format!("hizou-real-{}.{name}", std::process::id()));
            let mut c = quiet(&ffmpeg);
            c.args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=s=64x64:r=25:d=1", "-pix_fmt", if name == "gif" { "rgb8" } else if matches!(name, "png" | "bmp") { "bgr24" } else if name == "jpg" { "yuvj420p" } else { "yuv420p" }, "-c:v", codec]);
            if matches!(name, "png" | "jpg" | "webp" | "avif" | "bmp") {
                c.args(["-frames:v", "1"]);
            }
            c.arg(&at);
            if name == "png" {
                c = quiet(&ffmpeg);
                c.args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=s=64x64:r=25:d=1", "-frames:v", "1"]).arg(&at);
            }
            assert!(finish(c, 60).is_some_and(|x| x.1), "making a {name}");
            assert!(frame(&ffmpeg, &at, 0.0, 64).is_some(), "{name}");
            let _ = std::fs::remove_file(at);
        }
    }

    /// 60 bytes that say they're a picture of 4 billion pixels.
    #[test]
    fn a_giant_picture_is_refused() {
        let at = std::env::temp_dir().join(format!("hizou-giant-{}.bmp", std::process::id()));
        let mut b = b"BM".to_vec();
        b.extend([60u32, 0, 54, 40, 65_000, 65_000].iter().flat_map(|n| n.to_le_bytes()));
        b.extend([1, 0, 24, 0]);
        b.resize(60, 0);
        std::fs::write(&at, b).unwrap();
        assert!(load(&at).is_err());
        // And a real one that is far too wide.
        RgbImage::new(70_000, 1).save_with_format(&at, image::ImageFormat::Png).unwrap();
        assert!(load(&at).is_err());
        let _ = std::fs::remove_file(at);
    }
}
