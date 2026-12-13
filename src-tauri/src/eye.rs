//! Looks into videos with the player's own engine, for when ffmpeg isn't on the PC: how long one is,
//! its size, and single frames for covers, scrubbing and finding duplicates.
//!
//! Like the seek previews (thumbs.rs) it's a hidden engine without a window or sound. Each file gets
//! a fresh one, so nothing stays open afterwards and several can be looked at at the same time.

use crate::media::{genuine, stopping, VIDEOS};
use crate::mpv::{Ev, Mpv};
use image::{imageops::FilterType, DynamicImage, RgbImage};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Where libmpv-2.dll is.
pub static ENGINE: OnceLock<PathBuf> = OnceLock::new();

/// The longest anything may take. A damaged file can keep a decoder busy forever.
const LONGEST: Duration = Duration::from_secs(30);

/// Frames come out with their short side this long, or smaller if the video is.
const SIDE: u32 = 640;

pub struct Eye {
    m: Mpv,
    /// Whether to give up.
    quit: fn() -> bool,
    pub dur: f64,
}

#[derive(Debug, Default, PartialEq)]
pub struct Details {
    pub w: i64,
    pub h: i64,
    pub fps: Option<f64>,
    pub bitrate: Option<i64>,
    pub format: Option<String>,
    pub video: Option<String>,
    pub audio: Option<String>,
}

pub fn there() -> bool {
    ENGINE.get().is_some()
}

/// None if it isn't a video the engine can open.
pub fn open(path: &Path) -> Option<Eye> {
    look(path, "")
}

/// One that only Hizou has: the engine reads it from the vault (secure.rs, stream).
pub fn open_sealed(file: i64) -> Option<Eye> {
    look_at(&sealed(file), "", SIDE, stopping)
}

fn sealed(file: i64) -> String {
    format!("{}://{file}", crate::secure::PROTOCOL)
}

/// The picture at a moment, exactly and as big as it is. From the vault if there's no path.
pub fn still(file: i64, path: Option<&Path>, at: f64) -> Option<RgbImage> {
    let eye = match path {
        Some(p) if genuine(p) => look_at(&p.to_string_lossy(), "", u32::MAX, stopping)?,
        Some(_) => return None,
        None => look_at(&sealed(file), "", u32::MAX, stopping)?,
    };
    eye.m.command(&["seek", &format!("{at:.6}"), "absolute+exact"]).ok()?;
    if !eye.ready() {
        return None;
    }
    eye.shot().map(|i| i.to_rgb8())
}

/// What has to be known to make a video again (make.rs).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    /// As it's stored, before it's turned, with square pixels.
    pub w: u32,
    pub h: u32,
    /// The pixels aren't square, so it has to be stretched to that.
    pub stretch: bool,
    /// Quarters, clockwise.
    pub turn: i32,
    pub dur: f64,
    pub fps: f64,
    pub codec: String,
    /// More than 8 bits for a colour.
    pub ten: bool,
    /// Half of the lines at a time, as on old TVs.
    pub lines: bool,
    /// The engine's names for the colours: "bt.2020" and "hlg".
    pub primaries: String,
    pub gamma: String,
    /// Dolby Vision without ordinary colours underneath.
    pub only_dolby: bool,
    /// How many channels each sound track has.
    pub sounds: Vec<i64>,
    pub subs: usize,
}
impl Facts {
    pub fn hdr(&self) -> bool {
        matches!(self.gamma.as_str(), "pq" | "hlg")
    }
}

/// Without Dolby Vision's own colours: what's underneath is what's read, labelled and compared.
pub const BASE: &str = "format:dolbyvision=no";

/// `what`: a path, or an address in one of Hizou's own protocols.
pub fn facts(what: &str, quit: fn() -> bool) -> Option<Facts> {
    let e = look_at(what, BASE, u32::MAX, quit)?;
    let track = |k: &str| e.text(&format!("current-tracks/video/{k}"));
    let params = |k: &str| e.text(&format!("video-dec-params/{k}")).unwrap_or_default();
    let (w, h) = (e.number("video-dec-params/w")?, e.number("video-dec-params/h")?);
    let par = e.number("video-dec-params/par").filter(|p| *p > 0.0).unwrap_or(1.0);
    let stretch = (par - 1.0).abs() > 0.005;
    let count = e.number("track-list/count").unwrap_or(0.0) as i64;
    let kinds = |k: &str| (0..count).filter(|i| e.text(&format!("track-list/{i}/type")).as_deref() == Some(k)).collect::<Vec<_>>();
    let base = |k: &str| e.text(&format!("video-out-params/{k}")).unwrap_or_else(|| params(k));
    let gamma = base("gamma");
    let codec = track("codec").unwrap_or_default();
    let format = format!("{} {}", params("hw-pixelformat"), params("pixelformat"));
    let ten = ["p010", "p012", "p016", "p10", "p12", "p14", "p16"].iter().any(|d| format.contains(d));
    Some(Facts {
        w: if stretch { (w * par).round() } else { w } as u32,
        h: h as u32,
        stretch,
        turn: (e.number("current-tracks/video/demux-rotation").unwrap_or(0.0) / 90.0).round() as i32 & 3,
        dur: e.dur,
        fps: e.number("container-fps").filter(|f| *f > 0.0 && *f <= 1000.0).unwrap_or(30.0),
        ten: ten || matches!(gamma.as_str(), "pq" | "hlg"),
        lines: matches!(codec.as_str(), "mpeg2video" | "dvvideo" | "vc1") || e.text("video-frame-info/interlaced").as_deref() == Some("yes"),
        codec,
        primaries: base("primaries"),
        only_dolby: track("dolby-vision-profile").as_deref() == Some("5"),
        gamma,
        sounds: kinds("audio").into_iter().map(|i| e.number(&format!("track-list/{i}/demux-channel-count")).unwrap_or(2.0) as i64).collect(),
        subs: kinds("sub").len(),
    })
}

/// When the last picture begins, or where the sound ends, up to a moment. Neither has to be as long as the video says.
pub fn last(what: &str, sound: bool, until: Option<f64>, quit: fn() -> bool) -> Option<f64> {
    let m = crate::thumbs::start_engine(ENGINE.get()?)?;
    m.set_prop("demuxer", "lavf");
    m.set_prop("demuxer-lavf-o", &format!("protocol_whitelist=file,format_whitelist=%{}%{VIDEOS}", VIDEOS.len()));
    if sound {
        m.set_prop("vid", "no");
        m.set_prop("aid", "1");
        // As fast as it can be read.
        m.set_prop("ao-null-untimed", "yes");
    }
    if let Some(t) = until {
        m.set_prop("end", &format!("{t:.6}"));
    }
    m.command(&["loadfile", what, "replace"]).ok()?;
    let loaded = wait(&m, quit, |ev| match ev {
        Ev::FileLoaded => Some(true),
        Ev::EndFile(_) | Ev::Shutdown => Some(false),
        _ => None,
    });
    let e = Eye { m, quit, dur: 0.0 };
    if !loaded || !e.ready() {
        return None;
    }
    // From a little before the end it's played to it.
    let dur = until.unwrap_or(e.number("duration")?);
    for back in [5.0, 60.0, 600.0, f64::MAX] {
        let from = (dur - back).max(0.0);
        e.m.command(&["seek", &format!("{from:.3}"), "absolute+exact"]).ok()?;
        if !e.ready() {
            return None;
        }
        e.m.set_prop("speed", if sound { "1" } else { "100" });
        e.m.set_prop("pause", "no");
        let start = Instant::now();
        while e.text("eof-reached").as_deref() != Some("yes") {
            if quit() || start.elapsed() > 20 * LONGEST {
                return None;
            }
            e.m.wait(0.05);
        }
        e.m.set_prop("pause", "yes");
        let at = e.number("time-pos").or_else(|| e.number("playback-time"))?;
        // Nothing there after this moment: it ended before it.
        if at > from + 0.2 || from == 0.0 {
            return Some(at);
        }
    }
    None
}

/// The moment of the first picture from here on.
pub fn shown(what: &str, at: f64, quit: fn() -> bool) -> Option<f64> {
    let e = look_at(what, "", u32::MAX, quit)?;
    e.m.command(&["seek", &format!("{at:.6}"), "absolute+exact"]).ok()?;
    if e.ready() { e.number("time-pos") } else { None }
}

/// A tiny picture at each of these moments, after a filter, and when it's really shown. None where there isn't one.
pub fn small(what: &str, filter: &str, at: &[f64], quit: fn() -> bool) -> Option<Vec<Option<(f64, Vec<u8>)>>> {
    const N: u32 = 48;
    let m = crate::thumbs::start_engine(ENGINE.get()?)?;
    m.set_prop("demuxer", "lavf");
    m.set_prop("demuxer-lavf-o", &format!("protocol_whitelist=file,format_whitelist=%{}%{VIDEOS}", VIDEOS.len()));
    m.set_prop("vd-lavc-skiploopfilter", "default");
    m.set_prop("video-rotate", "no");
    m.set_prop("vf", &if filter.is_empty() { BASE.to_string() } else { format!("{BASE},{filter},{BASE}") });
    m.command(&["loadfile", what, "replace"]).ok()?;
    let loaded = wait(&m, quit, |ev| match ev {
        Ev::FileLoaded => Some(true),
        Ev::EndFile(_) | Ev::Shutdown => Some(false),
        _ => None,
    });
    let e = Eye { m, quit, dur: 0.0 };
    if !loaded || !e.ready() {
        return None;
    }
    let one = |t: &f64| {
        e.m.command(&["seek", &format!("{t:.6}"), "absolute+exact"]).ok()?;
        if !e.ready() {
            return None;
        }
        Some((e.number("time-pos").unwrap_or(*t), e.shot()?.resize_exact(N, N, FilterType::Triangle).to_rgb8().into_raw()))
    };
    Some(at.iter().map(one).collect())
}

/// For comparing videos. When one doesn't say how its colors are meant, the engine goes by its size,
/// and then a smaller copy looks different from its original. This way they're all read the same.
pub fn open_to_compare(path: &Path) -> Option<Eye> {
    look(path, ",format=colormatrix=bt.601")
}

fn look(path: &Path, also: &str) -> Option<Eye> {
    if !genuine(path) {
        return None;
    }
    look_at(&path.to_string_lossy(), also, SIDE, stopping)
}

/// `side`: how long the short side of its frames is at most.
fn look_at(what: &str, also: &str, side: u32, quit: fn() -> bool) -> Option<Eye> {
    let m = crate::thumbs::start_engine(ENGINE.get()?)?;
    // Only files that hold the video themselves, the same as with ffmpeg.
    m.set_prop("demuxer", "lavf");
    m.set_prop("demuxer-lavf-o", &format!("protocol_whitelist=file,format_whitelist=%{}%{VIDEOS}", VIDEOS.len()));
    m.set_prop("vd-lavc-skiploopfilter", "default");
    // Before the file: changing it later would look like a frame has arrived.
    if side == SIDE {
        m.set_prop("vf", &format!("lavfi=[scale='if(gt(iw,ih),-2,min({SIDE},iw))':'if(gt(iw,ih),min({SIDE},ih),-2)']{also}"));
    } else if !also.is_empty() {
        m.set_prop("vf", also);
    }
    m.command(&["loadfile", what, "replace"]).ok()?;
    let loaded = wait(&m, quit, |ev| match ev {
        Ev::FileLoaded => Some(true),
        Ev::EndFile(_) | Ev::Shutdown => Some(false),
        _ => None,
    });
    let eye = Eye { m, quit, dur: 0.0 };
    // Without a picture there's no first frame to wait for.
    if !loaded || eye.number("current-tracks/video/id").is_none() || !eye.ready() {
        return None;
    }
    Some(Eye { dur: eye.number("duration").unwrap_or(0.0), ..eye })
}

fn wait(m: &Mpv, quit: fn() -> bool, mut want: impl FnMut(&Ev) -> Option<bool>) -> bool {
    let start = Instant::now();
    while start.elapsed() < LONGEST && !quit() {
        if let Some(ok) = want(&m.wait(0.1)) {
            return ok;
        }
    }
    false
}

impl Eye {
    fn text(&self, name: &str) -> Option<String> {
        self.m.get_prop(name).filter(|t| !t.is_empty())
    }
    fn number(&self, name: &str) -> Option<f64> {
        self.text(name)?.parse().ok().filter(|n: &f64| n.is_finite())
    }
    /// A frame is there to be looked at.
    fn ready(&self) -> bool {
        wait(&self.m, self.quit, |ev| match ev {
            Ev::PlaybackRestart => Some(true),
            Ev::EndFile(_) | Ev::Shutdown => Some(false),
            _ => None,
        })
    }
    /// Phone videos are often stored on their side.
    fn turned(&self) -> bool {
        (self.number("current-tracks/video/demux-rotation").unwrap_or(0.0) / 90.0).round() as i64 % 2 != 0
    }

    pub fn details(&self) -> Option<Details> {
        let (mut w, mut h) = (self.number("current-tracks/video/demux-w")? as i64, self.number("current-tracks/video/demux-h")? as i64);
        if self.turned() {
            std::mem::swap(&mut w, &mut h);
        }
        let tracks = self.number("track-list/count").unwrap_or(0.0) as i64;
        let sound = (0..tracks).find(|i| self.text(&format!("track-list/{i}/type")).as_deref() == Some("audio"));
        Some(Details {
            w,
            h,
            fps: self.number("container-fps"),
            bitrate: self.number("file-size").filter(|_| self.dur > 0.0).map(|b| (b * 8.0 / self.dur) as i64),
            format: self.text("file-format").and_then(|f| Some(f.split(',').next()?.to_string())),
            video: self.text("current-tracks/video/codec"),
            audio: sound.and_then(|i| self.text(&format!("track-list/{i}/codec"))),
        })
    }

    /// The picture at a moment, no wider than `wide`, which is `SIDE` at most.
    pub fn frame(&self, at: f64, wide: u32) -> Option<DynamicImage> {
        // To the frame in short videos. Long ones have so many places to start from that the nearest will do.
        let how = if self.dur > 600.0 { "absolute+keyframes" } else { "absolute+exact" };
        self.m.command(&["seek", &format!("{at:.3}"), how]).ok()?;
        if !self.ready() {
            return None;
        }
        let img = self.shot()?;
        let (w, h) = (img.width(), img.height());
        Some(if w > wide { img.resize(wide, wide.saturating_mul(h / w + 2), FilterType::Triangle) } else { img })
    }

    fn shot(&self) -> Option<DynamicImage> {
        let f = self.m.screenshot_bgra()?;
        let rgb = f.data.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
        Some(DynamicImage::ImageRgb8(RgbImage::from_raw(f.w, f.h, rgb)?))
    }
}
