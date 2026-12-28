//! Scrub-preview thumbnails.
//!
//! A second, hidden libmpv instance (no window, no audio, paused) runs on its own thread.
//! The UI asks for a slot ("key") on the timeline; the worker seeks that instance to the
//! nearest keyframe, scales the frame to preview size in the filter chain, grabs it as BGRA
//! and hands the UI a pointer it can show with `overlay-add`. The newest request always
//! wins; when idle it fills the neighbouring slots so scanning along the bar is instant.
//! The main player never waits on any of this.
//!
//! It also keeps the strip under the video: one long picture with a moment of the video every few
//! pixels, of which the UI shows the part it has scrolled to. It starts as what's on the sheet Hizou made
//! for the video anyway, so it's there at once, and gets a sharp picture for every moment, nearest first.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::mpv::{Ev, Mpv};

#[derive(Clone, Debug)]
pub struct Req {
    pub path: String,
    pub key: i64,
    pub step: f64,
    pub w: u32,
    pub h: u32,
    /// Goes back with the answer: the UI takes only answers to its newest question.
    pub ask: u64,
}

/// The strip under a video: so many pictures of one size, with room between them.
#[derive(Clone, Debug, PartialEq)]
pub struct StripReq {
    pub path: String,
    pub n: usize,
    pub gap: usize,
    pub w: usize,
    pub h: usize,
    pub dur: f64,
    /// As in `Req`.
    pub ask: u64,
}

/// A sheet of little pictures (media.rs), and the text that says which is where.
pub type Sheet = (Vec<u8>, Vec<u8>);

pub enum Ask {
    One(Req),
    Strip(StripReq, Option<Sheet>),
    /// The strip was scrolled to this picture.
    Look(i64),
    /// The player closed: let go of the file, so it can be moved or deleted.
    Stop,
}

/// What a strip may take in memory. A hundred and twenty pictures on a 4K screen are a quarter of it.
const MOST_STRIP: usize = 128 << 20;

impl StripReq {
    /// `hz-strip <path> <pictures> <room between> <w> <h> <seconds> <question>` from the UI script.
    pub fn parse(args: &[String]) -> Option<StripReq> {
        let num = |i: usize| args.get(i)?.parse::<usize>().ok();
        let r = StripReq { path: args.get(1)?.clone(), n: num(2)?, gap: num(3)?, w: num(4)?, h: num(5)?, dur: args.get(6)?.parse().ok()?, ask: number(args.get(7)) };
        let fits = (1..=400).contains(&r.n) && (2..=1024).contains(&r.w) && (2..=1024).contains(&r.h) && r.gap <= 64 && r.dur.is_finite() && r.dur > 0.0;
        (fits && r.stride().checked_mul(r.h)? <= MOST_STRIP).then_some(r)
    }
    fn same(&self, other: &StripReq) -> bool {
        *self == StripReq { ask: self.ask, ..other.clone() }
    }
    /// Bytes from one line to the next.
    fn stride(&self) -> usize {
        (self.n * (self.w + self.gap) - self.gap) * 4
    }
    /// The moment picture `i` shows.
    fn time(&self, i: usize) -> f64 {
        (i as f64 + 0.5) * self.dur / self.n as f64
    }
}

struct Strip {
    req: StripReq,
    /// See-through between the pictures.
    buf: Box<[u8]>,
    done: Vec<bool>,
    at: usize,
    /// When it was asked for.
    since: Instant,
}

impl Strip {
    fn new(req: StripReq, sheet: Option<&Sheet>) -> Strip {
        let mut s = Strip { buf: vec![0; req.stride() * req.h].into_boxed_slice(), done: vec![false; req.n], at: 0, since: Instant::now(), req };
        if let Some((jpg, vtt)) = sheet {
            s.from_sheet(jpg, vtt);
        }
        s
    }

    /// Every picture from the moment on the sheet that's nearest.
    fn from_sheet(&mut self, jpg: &[u8], vtt: &[u8]) -> Option<()> {
        let shots = shots(std::str::from_utf8(vtt).ok()?);
        let sheet = image::load_from_memory_with_format(jpg, image::ImageFormat::Jpeg).ok()?.to_rgb8();
        let each = self.req.dur / self.req.n as f64;
        let mut last: Option<(usize, Vec<u8>)> = None;
        for i in 0..self.req.n {
            // The sheet's times are where each picture's part begins. The picture itself is from its middle.
            let at = (i as f64 + 0.5) * each;
            let k = shots.iter().rposition(|s| s.0 <= at).unwrap_or(0);
            let &(_, [x, y, w, h]) = shots.get(k)?;
            if x.checked_add(w)? > sheet.width() || y.checked_add(h)? > sheet.height() || w == 0 || h == 0 {
                return None;
            }
            if last.as_ref().is_none_or(|l| l.0 != k) {
                let small = image::imageops::resize(&*image::imageops::crop_imm(&sheet, x, y, w, h), self.req.w as u32, self.req.h as u32, image::imageops::FilterType::Triangle);
                last = Some((k, small.pixels().flat_map(|p| [p[2], p[1], p[0], 255]).collect()));
            }
            let bgra = last.take()?;
            self.put(i, &bgra.1);
            last = Some(bgra);
        }
        Some(())
    }

    fn put(&mut self, i: usize, bgra: &[u8]) {
        let (w, stride) = (self.req.w * 4, self.req.stride());
        if i >= self.req.n || bgra.len() != w * self.req.h {
            return;
        }
        let left = i * (w + self.req.gap * 4);
        for (y, line) in bgra.chunks_exact(w).enumerate() {
            self.buf[y * stride + left..][..w].copy_from_slice(line);
        }
    }

    /// The nearest picture to where it's scrolled that isn't sharp yet.
    fn next(&self) -> Option<usize> {
        (0..self.req.n).filter(|i| !self.done[*i]).min_by_key(|i| i.abs_diff(self.at))
    }
}

/// When each picture on a sheet begins, and its place there.
fn shots(vtt: &str) -> Vec<(f64, [u32; 4])> {
    let clock = |s: &str| s.trim().split(':').try_fold(0.0, |t, p| Some(t * 60.0 + p.parse::<f64>().ok()?));
    let mut at = None;
    vtt.lines()
        .filter_map(|l| {
            if let Some((from, _)) = l.split_once("-->") {
                at = clock(from);
                return None;
            }
            let place: Vec<u32> = l.split_once("#xywh=")?.1.split(',').filter_map(|n| n.trim().parse().ok()).collect();
            Some((at?, place.try_into().ok()?))
        })
        .collect()
}

fn number(arg: Option<&String>) -> u64 {
    arg.and_then(|a| a.parse().ok()).unwrap_or(0)
}

impl Req {
    /// `hz-thumb <path> <key> <step> <w> <h> <question>` from the UI script.
    pub fn parse(args: &[String]) -> Option<Req> {
        Some(Req {
            path: args.get(1)?.clone(),
            key: args.get(2)?.parse().ok()?,
            step: args.get(3)?.parse().ok()?,
            w: args.get(4)?.parse().ok()?,
            h: args.get(5)?.parse().ok()?,
            ask: number(args.get(6)),
        })
    }
    fn time(&self) -> f64 {
        (self.key as f64 + 0.5) * self.step
    }
}

/// How many slots either side of the last request to fill while idle.
const PREFETCH: i64 = 16;
/// Upper bound on cached thumbnails for one file (a 1.5× preview is ~190 KB each).
const MAX_CACHED: usize = 400;

pub fn spawn(main: Arc<Mpv>, dll: PathBuf) -> Sender<Ask> {
    let (tx, rx) = channel();
    let _ = std::thread::Builder::new().name("hizou-thumbs".into()).spawn(move || run(main, dll, rx));
    tx
}

struct Engine {
    mpv: Mpv,
    path: String,
    ok: bool,
    dur: f64,
    size: (u32, u32),
}

pub(crate) fn start_engine(dll: &PathBuf) -> Option<Mpv> {
    let m = Mpv::load(dll).ok()?;
    for (k, v) in [
        ("config", "no"),
        ("load-scripts", "no"),
        ("osc", "no"),
        ("ytdl", "no"),
        ("terminal", "no"),
        ("idle", "yes"),
        ("force-window", "no"),
        ("vo", "null"),
        ("ao", "null"),
        ("aid", "no"),
        ("sid", "no"),
        ("pause", "yes"),
        ("keep-open", "always"),
        ("hr-seek", "no"),
        ("hwdec", "auto-copy-safe"),
        ("vd-lavc-skiploopfilter", "all"),
        ("vd-lavc-threads", "2"),
        ("cache", "no"),
        ("demuxer-readahead-secs", "0"),
        ("demuxer-max-bytes", "16MiB"),
        ("demuxer-max-back-bytes", "0"),
        ("load-stats-overlay", "no"),
        ("load-console", "no"),
        ("load-auto-profiles", "no"),
        ("load-select", "no"),
        ("load-positioning", "no"),
        ("load-commands", "no"),
        ("load-context-menu", "no"),
        ("save-position-on-quit", "no"),
        ("resume-playback", "no"),
        ("audio-display", "no"),
        ("sub-auto", "no"),
        ("audio-file-auto", "no"),
        ("access-references", "no"),
    ] {
        m.opt(k, v);
    }
    m.initialize().ok()?;
    m.serve(crate::secure::PROTOCOL, crate::secure::stream);
    m.serve(crate::make::PROTOCOL, crate::make::stream);
    Some(m)
}

/// Wait for one of `want` events, up to `timeout`.
pub(crate) fn wait_for(m: &Mpv, timeout: Duration, mut want: impl FnMut(&Ev) -> Option<bool>) -> bool {
    let t0 = Instant::now();
    while t0.elapsed() < timeout {
        let ev = m.wait(0.1);
        if let Some(ok) = want(&ev) {
            return ok;
        }
    }
    false
}

/// Every picture in memory. The UI knows them by their address.
#[derive(Default)]
struct Pictures {
    cache: HashMap<i64, Box<[u8]>>,
    /// Buffers of earlier files/sizes stay alive one generation, in case the UI still shows one.
    graveyard: VecDeque<HashMap<i64, Box<[u8]>>>,
    /// The file and size `cache` is for. The UI keeps using its pictures until one of them changes.
    kept: (String, u32, u32),
    strip: Option<Strip>,
    old_strips: VecDeque<Strip>,
}

/// How long nothing may be asked for after a video was closed before its pictures go, and how long the UI then has
/// to forget them.
const REST: Duration = Duration::from_secs(5);

/// Empties the memory a while after the player closed, in two steps: the UI is told first, and only then they go.
#[derive(Default)]
struct Rest {
    at: Option<Instant>,
    going: Option<Pictures>,
    /// Another video was closed while they were going.
    again: Option<Instant>,
}

impl Rest {
    fn closed(&mut self, now: Instant) {
        if self.going.is_none() {
            self.at = Some(now + REST);
        } else {
            self.again = Some(now + REST);
        }
    }

    /// Another video is there.
    fn asked(&mut self) {
        self.again = None;
        if self.going.is_none() {
            self.at = None;
        }
    }

    /// True if the UI has to be told now.
    fn step(&mut self, now: Instant, all: &mut Pictures) -> bool {
        if self.at.is_none_or(|at| now < at) {
            return false;
        }
        let tell = self.going.is_none();
        self.going = tell.then(|| std::mem::take(all));
        self.at = if tell { Some(now + REST) } else { self.again.take() };
        tell
    }
}

fn run(main: Arc<Mpv>, dll: PathBuf, rx: Receiver<Ask>) {
    let mut eng: Option<Engine> = None;
    let mut all = Pictures::default();
    let mut rest = Rest::default();
    let mut prefetch: VecDeque<i64> = VecDeque::new();
    let mut base: Option<Req> = None;

    loop {
        if rest.step(Instant::now(), &mut all) {
            let _ = main.command(&["script-message-to", "player", "hz-pictures-gone"]);
        }
        let Pictures { cache, graveyard, kept, strip, old_strips } = &mut all;
        // Newest explicit request wins; otherwise keep prefetching, then the strip; otherwise sleep.
        let (mut latest, mut stop): (Option<Req>, bool) = (None, false);
        let idle = prefetch.is_empty() && strip.as_ref().is_none_or(|s| s.next().is_none());
        let mut news = if let (true, Some(at)) = (idle, rest.at) {
            match rx.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Ok(a) => Some(a),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else if idle {
            match rx.recv() {
                Ok(a) => Some(a),
                Err(_) => return,
            }
        } else {
            None
        };
        while let Some(a) = news.take().or_else(|| rx.try_recv().ok()) {
            match a {
                Ask::One(r) => (latest, stop) = (Some(r), false),
                Ask::Look(at) => {
                    if let Some(s) = strip {
                        s.at = at.max(0) as usize;
                    }
                }
                Ask::Strip(r, sheet) => {
                    if let Some(s) = strip.as_mut().filter(|s| s.req.same(&r)) {
                        s.req.ask = r.ask;
                    } else {
                        let new = Strip::new(r, sheet.as_ref());
                        old_strips.extend(strip.replace(new));
                        if old_strips.len() > 1 {
                            old_strips.pop_front();
                        }
                    }
                    stop = false;
                    strip_ready(&main, strip.as_ref());
                }
                Ask::Stop => (latest, stop) = (None, true),
            }
        }
        if stop {
            rest.closed(Instant::now());
            prefetch.clear();
            base = None;
            old_strips.extend(strip.take());
            if old_strips.len() > 1 {
                old_strips.pop_front();
            }
            if let Some(e) = &mut eng {
                let _ = e.mpv.command(&["stop"]);
                if e.ok {
                    wait_for(&e.mpv, Duration::from_secs(2), |ev| matches!(ev, Ev::EndFile(_)).then_some(true));
                }
                e.path.clear();
                e.ok = false;
            }
            continue;
        }
        let mut slot = None;
        rest.asked();
        let job = if let Some(r) = latest {
            prefetch = (1..=PREFETCH).flat_map(|d| [r.key + d, r.key - d]).collect();
            base = Some(r.clone());
            r
        } else if let (Some(k), Some(b)) = (prefetch.pop_front(), base.as_ref()) {
            Req { key: k, ..b.clone() }
        } else if let Some((s, i)) = strip.as_mut().and_then(|s| s.next().map(|i| (s, i))) {
            // The video itself first: until its picture is there, this one leaves it the PC. (Not for ever.)
            if eng.as_ref().is_none_or(|e| e.path != s.req.path) && s.since.elapsed() < Duration::from_secs(5) && main.get_prop("video-out-params/w").is_none() {
                std::thread::sleep(Duration::from_millis(40));
                continue;
            }
            // Whatever comes of it, it's only tried once.
            s.done[i] = true;
            slot = Some((i, s.req.time(i)));
            Req { path: s.req.path.clone(), key: 0, step: 0.0, w: s.req.w as u32, h: s.req.h as u32, ask: 0 }
        } else {
            continue;
        };
        if job.key < 0 || job.w == 0 || job.h == 0 || job.w > 1024 || job.h > 1024 {
            continue;
        }

        // Engine up (lazily, so startup never pays for it) and on the right file.
        if eng.is_none() {
            match start_engine(&dll) {
                Some(mpv) => eng = Some(Engine { mpv, path: String::new(), ok: false, dur: 0.0, size: (0, 0) }),
                None => return,
            }
        }
        let e = eng.as_mut().unwrap();
        if e.path != job.path {
            if e.ok {
                // Close the previous file and take its end-of-file event here; otherwise the wait
                // below reads it as the new file failing, and the next episode had no previews.
                let _ = e.mpv.command(&["stop"]);
                wait_for(&e.mpv, Duration::from_secs(2), |ev| matches!(ev, Ev::EndFile(_)).then_some(true));
            }
            e.path = job.path.clone();
            let _ = e.mpv.command(&["loadfile", &job.path, "replace"]);
            e.ok = wait_for(&e.mpv, Duration::from_secs(8), |ev| match ev {
                Ev::FileLoaded => Some(true),
                Ev::EndFile(_) => Some(false),
                _ => None,
            });
            if e.ok {
                // the first frame after loading also raises a restart; consume it
                wait_for(&e.mpv, Duration::from_secs(3), |ev| matches!(ev, Ev::PlaybackRestart).then_some(true));
                e.dur = e.mpv.get_prop("duration").and_then(|d| d.parse().ok()).unwrap_or(0.0);
            }
            e.size = (0, 0);
        }
        let time = slot.map_or(job.time(), |s| s.1);
        if !e.ok || (e.dur > 0.0 && time > e.dur) {
            continue;
        }
        if e.size != (job.w, job.h) {
            e.mpv.set_prop("vf", &format!("lavfi=[scale={}:{}:flags=bilinear]", job.w, job.h));
            e.size = (job.w, job.h);
        }
        if let Some((i, _)) = slot {
            if let (Some(f), Some(s)) = (look(&e.mpv, time), &mut *strip) {
                if (f.w, f.h) == (job.w, job.h) {
                    s.put(i, &f.data);
                    strip_ready(&main, Some(s));
                }
            }
            // The video that plays comes first.
            std::thread::sleep(Duration::from_millis(8));
            continue;
        }
        if *kept != (job.path.clone(), job.w, job.h) {
            *kept = (job.path.clone(), job.w, job.h);
            graveyard.push_back(std::mem::take(cache));
            if graveyard.len() > 2 {
                graveyard.pop_front();
            }
        }

        if let Some(buf) = cache.get(&job.key) {
            notify(&main, &job, buf.as_ptr() as usize, job.w, job.h);
            continue;
        }
        if cache.len() >= MAX_CACHED {
            continue;
        }
        let Some(f) = look(&e.mpv, time) else { continue };
        let buf = f.data.into_boxed_slice();
        let addr = buf.as_ptr() as usize;
        cache.insert(job.key, buf);
        notify(&main, &job, addr, f.w, f.h);
    }
}

/// The nearest whole picture to a moment, at the size that was set.
fn look(m: &Mpv, at: f64) -> Option<crate::mpv::Frame> {
    let _ = m.command(&["seek", &format!("{at:.3}"), "absolute+keyframes"]);
    wait_for(m, Duration::from_secs(3), |ev| matches!(ev, Ev::PlaybackRestart).then_some(true)).then(|| m.screenshot_bgra())?
}

/// The UI shows it from here. It copies what it shows, so a picture that changes meanwhile does no harm.
fn strip_ready(main: &Mpv, strip: Option<&Strip>) {
    let Some(Strip { req, buf, .. }) = strip else { return };
    let _ = main.command(&["script-message-to", "player", "hz-strip-ready", &req.path, &req.n.to_string(), &req.w.to_string(), &req.h.to_string(), &(buf.as_ptr() as usize).to_string(), &req.ask.to_string()]);
}

fn notify(main: &Mpv, job: &Req, addr: usize, w: u32, h: u32) {
    let _ = main.command(&[
        "script-message-to",
        "player",
        "hz-thumb-ready",
        &job.path,
        &job.key.to_string(),
        &addr.to_string(),
        &w.to_string(),
        &h.to_string(),
        &job.ask.to_string(),
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(n: usize) -> StripReq {
        StripReq { path: "a".into(), n, gap: 2, w: 4, h: 3, dur: 60.0, ask: 0 }
    }

    /// A few seconds after a video is closed nothing of it is left in memory, and the UI knew before.
    #[test]
    fn the_pictures_of_a_closed_video_go() {
        let full = || {
            let mut p = Pictures { kept: ("a".into(), 4, 3), strip: Some(Strip::new(req(4), None)), ..Default::default() };
            p.cache.insert(1, vec![0; 48].into_boxed_slice());
            p.graveyard.push_back(HashMap::from([(1, vec![0; 48].into_boxed_slice())]));
            p.old_strips.push_back(Strip::new(req(4), None));
            p
        };
        let empty = |p: &Pictures| p.cache.is_empty() && p.graveyard.is_empty() && p.strip.is_none() && p.old_strips.is_empty() && p.kept.0.is_empty();
        let (t, second) = (Instant::now(), Duration::from_secs(1));
        let (mut all, mut rest) = (full(), Rest::default());
        assert!(!rest.step(t + REST * 9, &mut all) && !empty(&all), "one is playing");
        rest.closed(t);
        assert!(!rest.step(t + REST - second, &mut all) && !empty(&all));
        // The next video came in time.
        rest.asked();
        assert!(!rest.step(t + REST * 2, &mut all) && !empty(&all));
        rest.closed(t);
        assert!(rest.step(t + REST, &mut all) && empty(&all));
        assert!(rest.going.as_ref().is_some_and(|p| !empty(p)), "still there until the UI has forgotten them");
        // A video that comes now gets pictures of its own, and the old ones go all the same.
        all = full();
        rest.asked();
        rest.closed(t + REST + second);
        assert!(!rest.step(t + REST * 2, &mut all) && !empty(&all));
        assert!(rest.going.is_none());
        // It was closed while the old ones were going, so its own go too, five seconds after that.
        assert!(!rest.step(t + REST * 2, &mut all) && !empty(&all));
        assert!(rest.step(t + REST * 2 + second, &mut all) && empty(&all) && rest.going.is_some());
        // Closed meanwhile, but then the next one came: that one keeps its pictures.
        all = full();
        rest.closed(t + REST * 2 + second * 2);
        rest.asked();
        assert!(!rest.step(t + REST * 9, &mut all) && rest.going.is_none());
        assert!(!rest.step(t + REST * 99, &mut all) && !empty(&all));
    }

    #[test]
    fn only_a_strip_that_makes_sense_is_made() {
        let ask = |s: &str| StripReq::parse(&s.split(' ').map(String::from).collect::<Vec<_>>());
        assert_eq!(ask("hz-strip a 10 2 4 3 60"), Some(req(10)));
        for bad in ["hz-strip a 0 2 4 3 60", "hz-strip a 10 2 4 3 0", "hz-strip a 10 2 4 3 NaN", "hz-strip a 10 2 4 3 inf", "hz-strip a 400 2 1024 1024 60", "hz-strip a 120 2 1024 1024 60", "hz-strip a -1 2 4 3 60", "hz-strip a 10 2 4", "hz-strip a 10 99999999999 4 3 60"] {
            assert_eq!(ask(bad), None, "{bad}");
        }
    }

    /// The same strip asked for again is the same strip, whatever the question's number.
    #[test]
    fn a_question_has_its_number() {
        let ask = |s: &str| StripReq::parse(&s.split(' ').map(String::from).collect::<Vec<_>>()).unwrap();
        let (a, b) = (ask("hz-strip a 10 2 4 3 60 7"), ask("hz-strip a 10 2 4 3 60 8"));
        assert_eq!((a.ask, b.ask), (7, 8));
        assert!(a.same(&b) && !a.same(&ask("hz-strip a 11 2 4 3 60 7")));
    }

    #[test]
    fn a_sheet_becomes_a_strip() {
        // Two pictures, red and blue, for the two halves of the video.
        let mut sheet = image::RgbImage::new(32, 16);
        for (x, _, p) in sheet.enumerate_pixels_mut() {
            *p = image::Rgb(if x < 16 { [255, 0, 0] } else { [0, 0, 255] });
        }
        let mut jpg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 95).encode_image(&sheet).unwrap();
        let vtt = "WEBVTT\n\n00:00:00.000 --> 00:00:30.000\nsprite.jpg#xywh=0,0,16,16\n\n00:00:30.000 --> 00:01:00.000\nsprite.jpg#xywh=16,0,16,16\n\n";
        let s = Strip::new(req(4), Some(&(jpg.clone(), vtt.as_bytes().to_vec())));
        assert_eq!(s.buf.len(), (4 * 6 - 2) * 4 * 3);
        // The middle of each picture, as blue, green, red, opaque.
        let px = |i: usize| <[u8; 4]>::try_from(&s.buf[s.req.stride() + (i * 6 + 1) * 4..][..4]).unwrap();
        for (i, red) in [(0, true), (1, true), (2, false), (3, false)] {
            let [b, g, r, a] = px(i);
            assert!(a == 255 && g < 60 && (r > 180) == red && (b > 180) != red, "{i}: {b} {g} {r} {a}");
        }
        assert_eq!(&s.buf[4 * 4..6 * 4], [0; 8], "nothing between them");
        // A sheet that says it's bigger than it is, or that's no picture: an empty strip, no crash.
        for (j, v) in [(jpg.clone(), vtt.replace("16,0,16,16", "4294967295,0,16,16")), (jpg, String::new()), (b"no picture".to_vec(), vtt.into())] {
            let s = Strip::new(req(4), Some(&(j, v.into_bytes())));
            assert!(s.done.iter().all(|d| !d));
        }
    }

    #[test]
    fn the_nearest_ones_come_first() {
        let mut s = Strip::new(req(5), None);
        s.at = 3;
        let mut order = Vec::new();
        while let Some(i) = s.next() {
            s.done[i] = true;
            order.push(i);
        }
        assert_eq!(order, [3, 2, 4, 1, 0]);
    }
}
