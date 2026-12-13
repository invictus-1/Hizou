//! Making a video again: what can't be done by copying pieces (cut.rs). Cutting at the exact picture,
//! cropping, another speed or volume, smaller, and joining clips that don't fit together.
//!
//! Hizou's own engine plays each part, unseen, into an encoder: the video chip's, or the processor's where
//! there's none. What comes out goes through a pipe into an encrypted temporary file, so nothing of a video
//! that only Hizou has is ever written down readably. clip.rs takes it from there, exactly as if it had been
//! cut: put into its file, read back, compared, and only then given its place.

use crate::clip::Part;
use crate::cut::{Lent, Scratch};
use crate::db::Lib;
use crate::eye::{self, Facts};
use crate::mpv::{Ev, Mpv, Stream};
use crate::{library, media, secure, vault};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Res<T> = Result<T, String>;

/// What the page turns into a question (cut.ts): this device can't keep the HDR colours.
pub const COLOURS: &str = "HDR can't be kept here.";
/// The same for ten bits without HDR.
pub const FINE: &str = "The fine colours can't be kept here.";
const STUCK: &str = "The video chip stopped answering, so nothing was saved.";
const BROKEN: &str = "The new video didn't come out right, so nothing was saved.";
const NO_OPEN: &str = "Hizou can't open this video.";

/// What to do besides cutting, turning and taking the sound away.
#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct Change {
    /// Left, top, width and height, in parts of the picture as it's seen once it's turned.
    pub crop: Option<[f64; 4]>,
    pub speed: f64,
    pub volume: f64,
    /// How long the short side may be.
    pub short: Option<u32>,
    /// HDR becomes ordinary colours.
    pub plain: bool,
}
impl Default for Change {
    fn default() -> Change {
        Change { crop: None, speed: 1.0, volume: 1.0, short: None, plain: false }
    }
}
impl Change {
    fn checked(mut self) -> Res<Change> {
        let sane = |v: f64, from: f64, to: f64| v.is_finite() && v >= from && v <= to;
        if !sane(self.speed, 0.1, 10.0) || !sane(self.volume, 0.0, 4.0) || self.short.is_some_and(|s| !(64..=8640).contains(&s)) {
            return Err("That can't be done with a video.".into());
        }
        if let Some([x, y, w, h]) = self.crop {
            if ![x, y, w, h].iter().all(|v| sane(*v, 0.0, 1.0)) || w < 0.01 || h < 0.01 || x + w > 1.001 || y + h > 1.001 {
                return Err("That can't be cropped.".into());
            }
            if w > 0.999 && h > 0.999 {
                self.crop = None;
            }
        }
        Ok(self)
    }
}

/* ---------- what's read ---------- */

type Open = Arc<dyn Fn() -> Option<(Box<dyn Stream>, u64)> + Send + Sync>;
pub const PROTOCOL: &str = "hzm";
static OPEN: Mutex<Option<HashMap<String, Open>>> = Mutex::new(None);

/// What the engine gets for `hzm://…`.
pub fn stream(uri: &str) -> Option<(Box<dyn Stream>, u64)> {
    let name = uri.strip_prefix(PROTOCOL)?.strip_prefix("://")?.trim_end_matches('/');
    let open = held().as_ref()?.get(name)?.clone();
    open()
}
fn held() -> std::sync::MutexGuard<'static, Option<HashMap<String, Open>>> {
    OPEN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Something the engine can read, for as long as this is here.
pub struct Source {
    pub at: String,
    name: Option<String>,
}
impl Source {
    fn of(open: Open) -> Res<Source> {
        let name = vault::hex(&vault::random::<16>()?);
        held().get_or_insert_default().insert(name.clone(), open);
        Ok(Source { at: format!("{PROTOCOL}://{name}"), name: Some(name) })
    }
    pub fn file(lib: &Lib, id: i64) -> Res<Source> {
        let (path, sealed) = library::reach(lib, id)?;
        if sealed.is_none() {
            // A list of addresses isn't a video, whatever it's called.
            if !media::genuine(&path) {
                return Err(NO_OPEN.into());
            }
            return Ok(Source { at: path.to_string_lossy().into_owned(), name: None });
        }
        let (keys, at) = secure::sealed_at(lib, id)?;
        Source::of(Arc::new(move || {
            let mut s = vault::Sealed::open(&keys, &at).ok()?;
            let genuine = media::genuine_in(&mut s);
            std::io::Seek::rewind(&mut s).ok()?;
            let n = s.meta.size;
            genuine.then(|| (Box::new(s) as Box<dyn Stream>, n))
        }))
    }
    pub fn made(s: &Lent) -> Res<Source> {
        let s = s.clone();
        Source::of(Arc::new(move || Some((Box::new(Reader { of: s.clone(), at: 0 }) as Box<dyn Stream>, s.len()))))
    }
}
impl Drop for Source {
    fn drop(&mut self) {
        if let (Some(n), Some(all)) = (&self.name, held().as_mut()) {
            all.remove(n);
        }
    }
}

/// A place of its own in a file that several read.
struct Reader {
    of: Lent,
    at: u64,
}
impl Read for Reader {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        let n = self.of.read_at(self.at, b)?;
        self.at += n as u64;
        Ok(n)
    }
}
impl std::io::Seek for Reader {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        let at = match to {
            std::io::SeekFrom::Start(n) => n as i128,
            std::io::SeekFrom::Current(n) => self.at as i128 + n as i128,
            std::io::SeekFrom::End(n) => self.of.len() as i128 + n as i128,
        };
        self.at = u64::try_from(at).map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
        Ok(self.at)
    }
}

/// Set when the page doesn't want to wait for `clip::ready` any more.
pub static CANCEL: AtomicBool = AtomicBool::new(false);
/// Only these end it. Something that wants a turn (media::YIELD) has to wait: this may have taken an hour.
fn halted() -> bool {
    media::STOP.load(Ordering::Relaxed) || CANCEL.load(Ordering::SeqCst) || secure::stopped()
}
fn unless_halted<T>(r: Option<T>, why: &str) -> Res<T> {
    r.ok_or_else(|| if halted() { vault::STOPPED.into() } else { why.to_string() })
}

/// How a video is, as the engine sees it.
pub fn look(lib: &Lib, id: i64) -> Res<Facts> {
    let s = Source::file(lib, id)?;
    unless_halted(eye::facts(&s.at, halted).filter(|f| f.dur > 0.0 && f.w > 0 && f.h > 0), NO_OPEN)
}

/* ---------- the plan ---------- */

/// An encoder, and what it's told.
type Encoder = (&'static str, &'static str);
#[cfg(desktop)]
const H264: &[Encoder] = &[("h264_nvenc", "rc=vbr,preset=p5"), ("h264_amf", "usage=transcoding,quality=quality,rc=vbr_peak"), ("h264_qsv", "preset=slower"), ("libx264", "preset=fast")];
#[cfg(desktop)]
const HEVC: &[Encoder] = &[("hevc_nvenc", "rc=vbr,preset=p5"), ("hevc_amf", "usage=transcoding,quality=quality,rc=vbr_peak"), ("hevc_qsv", "preset=slower"), ("libx265", "preset=fast,x265-params=log-level=error")];
#[cfg(mobile)]
const H264: &[Encoder] = &[("h264_mediacodec", "bitrate_mode=vbr")];
#[cfg(mobile)]
const HEVC: &[Encoder] = &[("hevc_mediacodec", "bitrate_mode=vbr")];

#[derive(Clone)]
struct Piece {
    src: usize,
    from: f64,
    to: Option<f64>,
    /// How long it is in the new video.
    long: f64,
    /// All but what changes the time.
    filter: String,
    /// The engine makes silence for one without sound, if others have some.
    silent: bool,
    /// The colours' labels, which the engine doesn't pass on.
    labels: String,
}

pub struct Plan {
    sources: Vec<Source>,
    pieces: Vec<Piece>,
    /// Which of the wished parts these are. Crumbs of less than a tenth of a second are left out.
    pub kept: Vec<usize>,
    hevc: bool,
    ten: bool,
    hdr: bool,
    bits: u64,
    fps: f64,
    /// Pictures are left out, or shown twice, to have that many a second.
    capped: bool,
    sound: Option<&'static str>,
    speed: f64,
    volume: f64,
    /// About how big it'll be.
    pub bytes: u64,
    /// How long, in seconds.
    pub total: f64,
}

const fn even(n: u32) -> u32 {
    if n < 2 { 2 } else { n & !1 }
}

/// How a picture gets from how it's stored to how it's wanted.
struct Shape {
    steps: Vec<String>,
    w: u32,
    h: u32,
}
impl Shape {
    fn of(f: &Facts, turn: i32, crop: Option<[f64; 4]>) -> Shape {
        let mut steps = Vec::new();
        let (mut w, mut h) = (even(f.w), even(f.h));
        if f.lines {
            steps.push("bwdif=mode=send_frame:deint=interlaced".into());
        }
        // Recorded TV can change its size part of the way through, and an encoder can't. So it always goes into
        // the first one's, with bars if it has another shape then. Usually that's the size it has already.
        let fit = |one: &str, all: u32, other: u32, dar: &str| format!("{one}='if(lt(abs(dar*{h}/{w}-1),0.03),{all},trunc(min({all},{other}{dar})/2)*2)'");
        steps.push(format!("scale={}:{}:flags=lanczos,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1", fit("w", w, h, "*dar"), fit("h", h, w, "/dar")));
        let turn = (f.turn + turn).rem_euclid(4);
        match turn {
            1 => steps.push("transpose=clock".into()),
            2 => steps.push("hflip,vflip".into()),
            3 => steps.push("transpose=cclock".into()),
            _ => {}
        }
        if turn % 2 != 0 {
            std::mem::swap(&mut w, &mut h);
        }
        if let Some([x, y, cw, ch]) = crop {
            let px = |part: f64, of: u32| (part * of as f64).round() as u32;
            let (nw, nh) = (even(px(cw, w).min(w)), even(px(ch, h).min(h)));
            let (x, y) = (px(x, w).min(w.saturating_sub(nw)) & !1, px(y, h).min(h.saturating_sub(nh)) & !1);
            steps.push(format!("crop={nw}:{nh}:{x}:{y}"));
            (w, h) = (nw, nh);
        }
        Shape { steps, w, h }
    }
    /// The size it has with a short side no longer than this.
    fn sized(&self, short: Option<u32>) -> (u32, u32) {
        let is = self.w.min(self.h).max(1);
        let to = |n: u32, s: u32| even((n as f64 * s as f64 / is as f64).round() as u32);
        match short.filter(|s| *s < is) {
            Some(s) => (to(self.w, s), to(self.h, s)),
            None => (even(self.w), even(self.h)),
        }
    }
    /// Into this size, with black bars if the shape is another one.
    fn into(mut self, w: u32, h: u32) -> Vec<String> {
        if (self.w, self.h) != (w, h) {
            let like = (self.w as f64 * h as f64 / (self.h as f64 * w as f64) - 1.0).abs() < 0.02;
            self.steps.push(if like {
                format!("scale={w}:{h}:flags=lanczos,setsar=1")
            } else {
                format!("scale={w}:{h}:force_original_aspect_ratio=decrease:force_divisible_by=2:flags=lanczos,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1")
            });
        }
        self.steps
    }
}

/// How errors about the drive begin, here and in cut.rs.
const NO_WRITE: &str = "Couldn't write";
/// How long nothing may happen.
const PATIENCE: Duration = Duration::from_secs(90);

/// FFmpeg's names for the engine's.
fn labels(f: &Facts, plain: bool) -> String {
    if plain {
        return "color_primaries=bt709,color_trc=bt709".into();
    }
    let p = match f.primaries.as_str() {
        "bt.709" => "bt709",
        "bt.2020" => "bt2020",
        "bt.601-525" => "smpte170m",
        "bt.601-625" => "bt470bg",
        "display-p3" => "smpte432",
        _ => "",
    };
    let t = match f.gamma.as_str() {
        "bt.1886" => "bt709",
        "srgb" => "iec61966-2-1",
        "pq" => "smpte2084",
        "hlg" => "arib-std-b67",
        _ => "",
    };
    [("color_primaries", p), ("color_trc", t)].iter().filter(|x| !x.1.is_empty()).map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(",")
}

/// Bits per second: about as good as it was, and no more than there's something to show for.
fn bits(was: f64, pixels: f64, hevc: bool, smaller: bool) -> u64 {
    let most = pixels
        * match (hevc, smaller) {
            (false, false) => 0.20,
            (false, true) => 0.10,
            (true, false) => 0.13,
            (true, true) => 0.065,
        };
    let least = (pixels * 0.02).min(400_000.0);
    (if was > 0.0 { (was * 1.25).min(most) } else { most }).max(least).clamp(100_000.0, 240e6) as u64
}

/// Works out how the new video will be. Reads the sources, but makes nothing yet.
pub fn plan(lib: &Lib, parts: &[Part], turn: i32, mute: bool, change: Change) -> Res<Plan> {
    let change = change.checked()?;
    let mut ids: Vec<i64> = Vec::new();
    for p in parts {
        if !ids.contains(&p.file) {
            ids.push(p.file);
        }
    }
    let (mut sources, mut facts, mut was) = (Vec::new(), Vec::new(), Vec::new());
    for id in &ids {
        let f = look(lib, *id)?;
        let size: i64 = lib.db().query_row("select size from files where id=?1", [id], |r| r.get(0)).map_err(crate::db::err)?;
        let sound = if f.sounds.is_empty() { 0.0 } else { 160_000.0 };
        was.push((size as f64 * 8.0 / f.dur - sound).max(0.0));
        sources.push(Source::file(lib, *id)?);
        facts.push(f);
    }
    if facts.is_empty() {
        return Err("There's nothing left to save.".into());
    }
    // Colours can't change in the middle of a video.
    let hdr = facts.iter().any(Facts::hdr);
    let mixed = facts.iter().any(|f| f.hdr() != hdr || (hdr && (&f.gamma, &f.primaries) != (&facts[0].gamma, &facts[0].primaries)));
    if hdr && !change.plain && mixed || facts.iter().any(|f| f.only_dolby) {
        return Err(if facts.iter().any(|f| f.only_dolby) { "This video only has Dolby Vision's own colours, and those can't be made again.".into() } else { COLOURS.into() });
    }
    let keeps_hdr = hdr && !change.plain;
    let deep = !hdr && !change.plain && facts.iter().any(|f| f.ten);
    let hevc = keeps_hdr || deep || matches!(facts[0].codec.as_str(), "hevc" | "av1");
    let ten = keeps_hdr || deep;

    let shapes: Vec<Shape> = facts.iter().map(|f| Shape::of(f, turn, change.crop)).collect();
    let (w, h) = shapes[0].sized(change.short);
    let pixels = w as f64 * h as f64;
    // Faster doesn't need more pictures a second than there were, or 30.
    let top = facts.iter().map(|f| f.fps).fold(0.0, f64::max);
    let joined = facts.len() > 1;
    let real = top * change.speed;
    // Slower: some are shown twice. Encoders that count pictures would spend far too little on each otherwise.
    let fps = if joined { facts[0].fps.clamp(10.0, 60.0) } else if change.speed == 1.0 { top } else { real.clamp(30.0, top.max(30.0)) };
    // A recorded screen has no pictures while nothing moves. One that begins there would begin with the next
    // picture, and without the sound up to it. So what stands still is written out then.
    let mut still = false;
    for p in parts.iter().filter(|p| p.from > 0 && !joined && change.speed == 1.0) {
        let (src, from) = (ids.iter().position(|i| *i == p.file).unwrap_or(0), p.from as f64 / 1e6);
        still |= unless_halted(eye::shown(&sources[src].at, from, halted), NO_OPEN)? > from + (2.5 / facts[src].fps).max(0.1);
    }
    let fps = if still { top.clamp(30.0, 60.0) } else { fps };
    let capped = joined || still || change.speed != 1.0;
    // What the old one spent on as many pixels.
    let spent = facts.iter().zip(&was).map(|(f, b)| b * (pixels * fps / (f.w as f64 * f.h as f64 * f.fps)).min(1.0).powf(0.75)).fold(0.0, f64::max);
    let spent = if matches!(facts[0].codec.as_str(), "vp9" | "av1") && !hevc { spent * 1.6 } else { spent };
    let bits = bits(spent, pixels * fps, hevc, change.short.is_some());

    let loud = !mute && change.volume > 0.0 && facts.iter().any(|f| !f.sounds.is_empty());
    let sound = loud.then(|| match facts[0].sounds.first() {
        Some(1) if !joined => "mono",
        Some(6) if !joined => "5.1",
        _ => "stereo",
    });
    let plain = hdr && change.plain;
    // Joined ones have to be labelled alike, or they don't fit together after all.
    let alike = joined && !keeps_hdr;
    let filter = |s: Shape, f: &Facts| {
        let mut all = s.into(w, h);
        if plain && f.hdr() {
            all.push("scale=out_color_matrix=bt709:out_primaries=bt709:out_transfer=bt709:out_range=tv:intent=perceptual".into());
        } else if alike {
            all.push("scale=out_color_matrix=bt709:out_range=tv".into());
        }
        all.push(format!("format={}", if ten { "p010le" } else { "nv12" }));
        all.join(",")
    };
    let filters: Vec<String> = shapes.into_iter().zip(&facts).map(|(s, f)| filter(s, f)).collect();
    let (mut pieces, mut kept) = (Vec::new(), Vec::new());
    for (i, p) in parts.iter().enumerate() {
        let src = ids.iter().position(|i| *i == p.file).unwrap_or(0);
        let f = &facts[src];
        let (from, to) = (p.from.max(0) as f64 / 1e6, p.to.map(|t| t as f64 / 1e6).filter(|t| *t < f.dur - 0.001));
        let long = (to.unwrap_or(f.dur) - from) / change.speed;
        if long < 0.1 {
            // Not all that's wanted of a video, though.
            if parts.iter().filter(|o| o.file == p.file).count() > 1 {
                continue;
            }
            return Err("There's nothing left to save.".into());
        }
        kept.push(i);
        pieces.push(Piece { src, from, to, long, filter: filters[src].clone(), silent: sound.is_some() && f.sounds.is_empty(), labels: labels(f, plain || alike) });
    }
    if pieces.is_empty() {
        return Err("There's nothing left to save.".into());
    }
    let total: f64 = pieces.iter().map(|p| p.long).sum();
    let bytes = (total * (bits as f64 * 1.1 + 200_000.0) / 8.0) as u64;
    Ok(Plan { sources, pieces, kept, hevc, ten, hdr: keeps_hdr, bits, fps, capped, sound, speed: change.speed, volume: change.volume, bytes, total })
}

/* ---------- making it ---------- */

impl Plan {
    /// The first encoder here that works for this, tried with a moment of the first part.
    pub fn encoder(&self, dir: &Path) -> Res<Encoder> {
        let mut p = self.pieces[0].clone();
        p.long = p.long.min(0.5);
        p.to = Some(p.from + p.long * self.speed);
        for e in if self.hevc { HEVC } else { H264 } {
            match self.run(&p, *e, dir, &mut |_| !halted()) {
                Ok(s) if crate::cut::Video::open(Box::new(s.clone()), s.len()).is_ok() => return Ok(*e),
                // That isn't the encoder's fault.
                Err(e) if e.starts_with(NO_WRITE) => return Err(e),
                _ => {}
            }
            if halted() {
                return Err(vault::STOPPED.into());
            }
        }
        Err(if self.hdr { COLOURS.into() } else if self.ten { FINE.into() } else { "This device can't make a video of this size. Choose a smaller one.".into() })
    }

    /// Makes each part, in order. `go` hears how many seconds of the new video there are.
    pub fn make(&self, dir: &Path, go: &mut dyn FnMut(f64) -> bool) -> Res<Vec<Lent>> {
        let encoder = self.encoder(dir)?;
        let (mut out, mut before) = (Vec::new(), 0.0);
        for p in &self.pieces {
            let s = self.run(p, encoder, dir, &mut |t| go(before + t))?;
            self.right(p, &s)?;
            before += p.long;
            out.push(s);
        }
        Ok(out)
    }

    fn run(&self, p: &Piece, encoder: Encoder, dir: &Path, go: &mut dyn FnMut(f64) -> bool) -> Res<Lent> {
        let out = Lent::new(Scratch::new(&vault::unfinished(&dir.join("x"))?)?);
        let (pipe, mut from) = pipe::new()?;
        let failed = Arc::new(AtomicBool::new(false));
        let filled = Arc::new(AtomicU64::new(0));
        let reader = {
            let (mut to, failed, filled) = (out.clone(), failed.clone(), filled.clone());
            std::thread::spawn(move || {
                let mut b = vec![0u8; 1 << 18];
                loop {
                    match from.read(&mut b) {
                        Ok(0) => break,
                        Ok(n) => {
                            // After an error it goes on reading, or the engine would wait forever.
                            if !failed.load(Ordering::SeqCst) && to.write_all(&b[..n]).is_err() {
                                failed.store(true, Ordering::SeqCst);
                            }
                            filled.fetch_add(n as u64, Ordering::SeqCst);
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(_) => break,
                    }
                }
            })
        };
        // The engine has a thread of its own. An encoder that's stuck never lets go of it, and then it's left behind.
        let (opts, what) = (self.options(p, encoder, &pipe.at), self.sources[p.src].at.clone());
        let (quit, ended, reached) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(0)));
        let (tell, done) = std::sync::mpsc::channel();
        {
            let (quit, ended, reached) = (quit.clone(), ended.clone(), reached.clone());
            let from = p.from;
            std::thread::spawn(move || {
                let r = play(&opts, &what, &quit, &ended, &mut |t| reached.store((t - from).max(0.0).to_bits(), Ordering::SeqCst));
                drop(pipe); // the last one that could write
                let _ = reader.join();
                let _ = tell.send(r);
            });
        }
        let done = Running { quit: quit.clone(), done };
        let (mut at, mut was, mut moved, mut left) = (0.0f64, 0, Instant::now(), None::<Instant>);
        let done = loop {
            match done.done.recv_timeout(Duration::from_millis(25)) {
                Ok(r) => break r,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break Err(BROKEN.into()),
                Err(_) => {}
            }
            let (now, bytes) = (f64::from_bits(reached.load(Ordering::SeqCst)).min(p.long), filled.load(Ordering::SeqCst));
            if now > at + 0.001 || bytes > was {
                (at, was, moved) = (at.max(now), bytes, Instant::now());
            }
            if left.is_none() && (!go(at) || failed.load(Ordering::SeqCst)) {
                quit.store(true, Ordering::SeqCst);
                left = Some(Instant::now());
            }
            // The rest is written once it's at the end, and the processor can need long for that.
            let patience = PATIENCE * if ended.load(Ordering::SeqCst) { 4 } else { 1 };
            if moved.elapsed() > patience || left.is_some_and(|l| l.elapsed() > Duration::from_secs(15)) {
                quit.store(true, Ordering::SeqCst);
                let full = failed.swap(true, Ordering::SeqCst);
                out.give_up();
                return Err(if full { format!("{NO_WRITE} to {}. Is there enough room?", dir.display()) } else if left.is_some() { vault::STOPPED.into() } else { STUCK.into() });
            }
        };
        if failed.load(Ordering::SeqCst) {
            return Err(format!("{NO_WRITE} to {}. Is there enough room?", dir.display()));
        }
        done?;
        if left.is_some() {
            return Err(vault::STOPPED.into());
        }
        Ok(out)
    }

    /// What the engine is told for one part.
    fn options(&self, p: &Piece, (name, how): Encoder, to: &str) -> Vec<(&'static str, String)> {
        const ALWAYS: &[(&str, &str)] = &[
            ("config", "no"),
            ("load-scripts", "no"),
            ("osc", "no"),
            ("ytdl", "no"),
            ("terminal", "no"),
            ("idle", "yes"),
            ("force-window", "no"),
            ("sid", "no"),
            ("audio-display", "no"),
            ("sub-auto", "no"),
            ("audio-file-auto", "no"),
            ("access-references", "no"),
            ("cache", "no"),
            ("load-stats-overlay", "no"),
            ("load-console", "no"),
            ("load-auto-profiles", "no"),
            ("load-select", "no"),
            ("load-positioning", "no"),
            ("load-commands", "no"),
            ("load-context-menu", "no"),
            ("save-position-on-quit", "no"),
            ("resume-playback", "no"),
            ("keep-open", "no"),
            ("pause", "no"),
            ("video-rotate", "no"),
            ("hr-seek", "yes"),
            ("hwdec", "auto-copy-safe"),
            ("vo", "lavc"),
            ("ao", "lavc"),
            ("of", "mov"),
            ("ofopts", "movflags=+frag_keyframe+empty_moov+default_base_moof"),
            ("oac", "aac"),
        ];
        let mut opts: Vec<(&'static str, String)> = ALWAYS.iter().map(|(k, v)| (*k, v.to_string())).collect();
        let every = (self.fps * 2.0).round().clamp(10.0, 250.0);
        let mut codec = format!("b={},maxrate={most},bufsize={most},g={every},bf=0,{how}", self.bits, most = self.bits * 2);
        if !p.labels.is_empty() {
            codec += &format!(",{}", p.labels);
        }
        if cfg!(mobile) && self.ten {
            codec += ",profile=main10";
        }
        opts.push(("o", to.into()));
        opts.push(("ovc", name.into()));
        opts.push(("ovcopts", codec));
        // The engine counts in the time that comes out of the filters, so the beginning stays where it is.
        let mut vf = p.filter.clone();
        if self.speed != 1.0 {
            vf += &format!(",setpts=(PTS-{f:.6}/TB)/{}+{f:.6}/TB", self.speed, f = p.from);
        }
        if self.capped {
            vf += &format!(",fps={:.4}", self.fps);
            opts.push(("hr-seek-framedrop", "no".into())); // it needs the one before, too
        }
        opts.push(("vf", format!("{base},lavfi=[{vf}],{base}", base = eye::BASE)));
        if p.from > 0.0005 {
            opts.push(("start", format!("{:.6}", p.from)));
        }
        if p.to.is_some() {
            opts.push(("end", format!("{:.6}", p.from + p.long)));
        }
        let Some(channels) = self.sound else {
            opts.push(("aid", "no".into()));
            return opts;
        };
        let rate = match channels {
            "mono" => 96_000,
            "5.1" => 384_000,
            _ => 192_000,
        };
        opts.push(("oacopts", format!("b={rate}")));
        opts.push(("audio-channels", channels.into()));
        // The same everywhere, or the parts don't fit together.
        opts.push(("audio-samplerate", "48000".into()));
        let mut af = Vec::new();
        let mut left = self.speed;
        if left != 1.0 && p.from > 0.0005 {
            af.push(format!("atrim=start={:.6}", p.from));
        }
        // It goes down to half in one step, and no further.
        while left < 0.5 {
            af.push("atempo=0.5".to_string());
            left /= 0.5;
        }
        if left != 1.0 {
            af.push(format!("atempo={left}"));
        }
        if self.volume != 1.0 {
            af.push(format!("volume={}", self.volume));
        }
        if self.volume > 1.0 {
            af.push("alimiter=limit=0.97:level=false".into());
        }
        if !af.is_empty() {
            opts.push(("af", format!("lavfi=[{}]", af.join(","))));
        }
        if !p.silent {
            opts.push(("aid", "1".into())); // the page says it's the first one
        } else {
            let end = p.to.unwrap_or(p.from + p.long * self.speed);
            opts.push(("lavfi-complex", format!("[vid1]null[vo];anullsrc=r=48000:cl=stereo,atrim=0:{end:.6}[ao]")));
        }
        opts
    }

    /// Is it as long as it should be, and does it show what the old one shows? A faulty video chip can make
    /// something that's whole and only green.
    fn right(&self, p: &Piece, s: &Lent) -> Res<()> {
        let made = Source::made(s)?;
        let f = unless_halted(eye::facts(&made.at, halted), BROKEN)?;
        if f.sounds.is_empty() != self.sound.is_none() {
            return Err(BROKEN.into());
        }
        // Picture and sound each have to go on to the end, whatever the file says about its length.
        let mut v = crate::cut::Video::open(Box::new(s.clone()), s.len())?;
        let (sum, video) = (v.sum(|_| !halted())?, v.info.video as usize);
        let play = 0.35 + 3.0 / self.fps.max(1.0);
        for (i, t) in sum.track[..sum.tracks.clamp(0, 32) as usize].iter().enumerate() {
            let ends = t.last as f64 / 1e6;
            if t.packets == 0 || ends > p.long + 1.0 {
                return Err(BROKEN.into());
            }
            if ends > p.long - play {
                continue;
            }
            // Maybe the old one ends early there, too, or nothing moves in it.
            let sound = i != video;
            if sound && p.silent {
                return Err(BROKEN.into());
            }
            let was = unless_halted(eye::last(&self.sources[p.src].at, sound, p.to, halted), BROKEN)?;
            if (was - p.from) / self.speed > ends + play {
                return Err(BROKEN.into());
            }
        }
        let long = p.long.min(sum.track[video].last as f64 / 1e6).max(0.0); // as far as there are pictures
        // The first one, and more the longer it is.
        let n = (5.0 + long / 60.0).min(30.0) as usize;
        let new: Vec<f64> = std::iter::once(0.0).chain((0..n).map(|i| (i as f64 + 0.5) / n as f64 * long)).collect();
        let old: Vec<f64> = new.iter().map(|t| p.from + t * self.speed).collect();
        let a = unless_halted(eye::small(&self.sources[p.src].at, &format!("lavfi=[{}]", p.filter), &old, halted), BROKEN)?;
        // Where nothing moves for a while, or in a file without a table of contents, that may be a later picture
        // than the one asked for. The same one is wanted of the new video then.
        let a: Vec<(f64, Vec<u8>)> = a.into_iter().flatten().map(|(t, a)| ((t - p.from) / self.speed, a)).filter(|a| a.0 > -0.1 && a.0 < long + 0.01).collect();
        let b = unless_halted(eye::small(&made.at, "", &a.iter().map(|a| a.0.max(0.0)).collect::<Vec<_>>(), halted), BROKEN)?;
        let mut seen = 0;
        for ((at, a), b) in a.iter().zip(&b) {
            let b = b.as_ref().ok_or(BROKEN)?;
            seen += 1;
            if alike(a, &b.1) {
                continue;
            }
            // Right at a cut, or where everything moves, the one beside it can be a very different one.
            let beside: Vec<f64> = [-1.0, 1.0, -2.0, 2.0, -3.0, 3.0].iter().map(|n| (at + n / self.fps.max(1.0)).clamp(0.0, long)).collect();
            let near = unless_halted(eye::small(&made.at, "", &beside, halted), BROKEN)?;
            if !near.iter().flatten().any(|b| alike(a, &b.1)) {
                return Err(BROKEN.into());
            }
        }
        if halted() {
            return Err(vault::STOPPED.into());
        }
        if seen == 0 { Err(BROKEN.into()) } else { Ok(()) }
    }
}

/// However `run` ends, the engine is told.
struct Running {
    quit: Arc<AtomicBool>,
    done: std::sync::mpsc::Receiver<Res<()>>,
}
impl Drop for Running {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::SeqCst);
        if std::thread::panicking() {
            let _ = self.done.recv_timeout(Duration::from_secs(15));
        }
    }
}

/// Plays one part to its end. `at` hears where it is.
fn play(opts: &[(&'static str, String)], what: &str, quit: &AtomicBool, ended: &AtomicBool, at: &mut dyn FnMut(f64)) -> Res<()> {
    let dll: &PathBuf = eye::ENGINE.get().ok_or("Hizou's player is missing.")?;
    let m = Mpv::load(dll)?;
    opts.iter().for_each(|(k, v)| m.opt(k, v));
    m.initialize()?;
    m.serve(PROTOCOL, stream);
    // Only files that hold the video themselves (eye.rs).
    m.set_prop("demuxer", "lavf");
    m.set_prop("demuxer-lavf-o", &format!("protocol_whitelist=file,format_whitelist=%{}%{}", media::VIDEOS.len(), media::VIDEOS));
    m.command(&["loadfile", what, "replace"])?;
    let done = loop {
        match m.wait(0.2) {
            Ev::EndFile(true) => break Ok(()), // whether it's all there is looked at after
            Ev::EndFile(false) | Ev::Shutdown => break Err(BROKEN.into()),
            _ => {}
        }
        if quit.load(Ordering::SeqCst) {
            break Err(vault::STOPPED.into());
        }
        if let Some(t) = m.get_prop("time-pos").and_then(|t| t.parse::<f64>().ok()) {
            at(t);
        }
    };
    ended.store(true, Ordering::SeqCst);
    drop(m); // writes the rest
    done
}

/// Do two tiny pictures show the same, in each of the three colours? The less there is to see, the less they may differ.
fn alike(a: &[u8], b: &[u8]) -> bool {
    let n = (a.len() / 3).max(1) as f64;
    a.len() == b.len()
        && (0..3).all(|c| {
            let of = |x: &[u8]| x.iter().skip(c).step_by(3).map(|v| *v as f64).collect::<Vec<_>>();
            let (a, b) = (of(a), of(b));
            let mean = a.iter().sum::<f64>() / n;
            let spread = a.iter().map(|v| (v - mean).abs()).sum::<f64>() / n;
            let apart = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).sum::<f64>() / n;
            apart <= 5.0 + (spread * 0.1).min(8.0)
        })
}

/* ---------- the pipe ---------- */

#[cfg(windows)]
mod pipe {
    use std::fs::File;
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND};
    use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT};

    /// Where the engine writes to. Nothing can be read from it, and only one program can write.
    pub struct Pipe {
        pub at: String,
    }
    pub struct End {
        f: File,
        met: bool,
    }
    pub fn new() -> super::Res<(Pipe, End)> {
        let at = format!(r"\\.\pipe\hizou-{}", crate::vault::hex(&crate::vault::random::<16>()?));
        let wide: Vec<u16> = at.encode_utf16().chain([0]).collect();
        let kind = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
        let h = unsafe { CreateNamedPipeW(wide.as_ptr(), PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE, kind, 1, 0, 1 << 20, 0, std::ptr::null()) };
        if h == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok((Pipe { at }, End { f: unsafe { File::from_raw_handle(h as _) }, met: false }))
    }
    impl std::io::Read for End {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            if !self.met {
                // (It says no if somebody is there already, which is fine.)
                unsafe { ConnectNamedPipe(self.f.as_raw_handle() as _, std::ptr::null_mut()) };
                self.met = true;
            }
            match self.f.read(b) {
                Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => Ok(0),
                r => r,
            }
        }
    }
    impl Drop for Pipe {
        fn drop(&mut self) {
            // If the engine never came, the other end is still waiting for somebody.
            let _ = std::fs::OpenOptions::new().write(true).open(&self.at);
        }
    }
}

#[cfg(not(windows))]
mod pipe {
    use std::fs::File;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    /// The engine writes to its number.
    pub struct Pipe {
        pub at: String,
        _to: OwnedFd,
    }
    pub fn new() -> super::Res<(Pipe, File)> {
        let mut ends = [0; 2];
        if unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let (from, to) = unsafe { (File::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1])) };
        Ok((Pipe { at: format!("pipe:{}", to.as_raw_fd()), _to: to }, from))
    }
}

#[cfg(test)]
#[path = "make_test.rs"]
mod tests;
