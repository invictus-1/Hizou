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
    look_at(&sealed(file), "", SIDE)
}

fn sealed(file: i64) -> String {
    format!("{}://{file}", crate::secure::PROTOCOL)
}

/// The picture at a moment, exactly and as big as it is. From the vault if there's no path.
pub fn still(file: i64, path: Option<&Path>, at: f64) -> Option<RgbImage> {
    let eye = match path {
        Some(p) if genuine(p) => look_at(&p.to_string_lossy(), "", u32::MAX)?,
        Some(_) => return None,
        None => look_at(&sealed(file), "", u32::MAX)?,
    };
    eye.m.command(&["seek", &format!("{at:.6}"), "absolute+exact"]).ok()?;
    if !eye.ready() {
        return None;
    }
    eye.shot().map(|i| i.to_rgb8())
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
    look_at(&path.to_string_lossy(), also, SIDE)
}

/// `side`: how long the short side of its frames is at most.
fn look_at(what: &str, also: &str, side: u32) -> Option<Eye> {
    let m = crate::thumbs::start_engine(ENGINE.get()?)?;
    // Only files that hold the video themselves, the same as with ffmpeg.
    m.set_prop("demuxer", "lavf");
    m.set_prop("demuxer-lavf-o", &format!("protocol_whitelist=file,format_whitelist=%{}%{VIDEOS}", VIDEOS.len()));
    m.set_prop("vd-lavc-skiploopfilter", "default");
    // Before the file: changing it later would look like a frame has arrived.
    if side == SIDE {
        m.set_prop("vf", &format!("lavfi=[scale='if(gt(iw,ih),-2,min({SIDE},iw))':'if(gt(iw,ih),min({SIDE},ih),-2)']{also}"));
    }
    m.command(&["loadfile", what, "replace"]).ok()?;
    let loaded = wait(&m, |ev| match ev {
        Ev::FileLoaded => Some(true),
        Ev::EndFile | Ev::Shutdown => Some(false),
        _ => None,
    });
    let eye = Eye { m, dur: 0.0 };
    // Without a picture there's no first frame to wait for.
    if !loaded || eye.number("current-tracks/video/id").is_none() || !eye.ready() {
        return None;
    }
    Some(Eye { dur: eye.number("duration").unwrap_or(0.0), ..eye })
}

fn wait(m: &Mpv, mut want: impl FnMut(&Ev) -> Option<bool>) -> bool {
    let start = Instant::now();
    while start.elapsed() < LONGEST && !stopping() {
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
        wait(&self.m, |ev| match ev {
            Ev::PlaybackRestart => Some(true),
            Ev::EndFile | Ev::Shutdown => Some(false),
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
