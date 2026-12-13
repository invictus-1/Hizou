//! Cutting videos without making them again (cut/cut.c does it, with FFmpeg).
//!
//! What's read and written goes through here, so an encrypted video is read from its sealed file and
//! what's made of it never touches the disk as it is: see `Scratch`.

use crate::vault;
use crate::vfs::Xts;
use serde::Serialize;
use std::ffi::{c_int, c_void};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

type Res<T> = Result<T, String>;

/// Longer than any video: up to its end.
pub const END: i64 = i64::MAX;

#[repr(C)]
#[derive(Clone, Copy)]
struct Io {
    who: *mut c_void,
    read: unsafe extern "C" fn(*mut c_void, *mut u8, c_int) -> c_int,
    write: unsafe extern "C" fn(*mut c_void, *const u8, c_int) -> c_int,
    seek: unsafe extern "C" fn(*mut c_void, i64) -> i64,
    size: i64,
}

#[repr(C)]
struct Src {
    _private: [u8; 0],
}

/// What a video is made of.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Info {
    /// Microseconds.
    pub dur: i64,
    /// MP4, MOV, MKV or TS.
    pub kind: i32,
    pub w: i32,
    pub h: i32,
    /// Quarters, clockwise.
    pub turn: i32,
    pub sounds: i32,
    pub subs: i32,
    /// How wide it's shown, if its pixels aren't square.
    pub wide: i32,
    /// Which one of the counted tracks (`Sum`) has the pictures.
    pub video: i32,
}

pub const MP4: i32 = 1;
pub const MOV: i32 = 2;
pub const MKV: i32 = 3;
pub const WEBM: i32 = 4;
pub const TS: i32 = 5;

/// A moment, in microseconds, where a piece can begin or end.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct RawPoint {
    at: i64,
    start: i32,
    end: i32,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Point {
    pub at: i64,
    /// A video can begin here.
    pub start: bool,
    /// And it can go on from here after another piece.
    pub more: bool,
    pub end: bool,
}

#[repr(C)]
struct RawPiece {
    src: *mut Src,
    from: i64,
    to: i64,
}

#[repr(C)]
struct How {
    kind: i32,
    turn: i32,
    mute: i32,
    who: *mut c_void,
    go: unsafe extern "C" fn(*mut c_void, i64) -> c_int,
}

/// How much of a track there is, and a number that's different if any of it is.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Track {
    pub packets: i64,
    pub bytes: i64,
    pub first: i64,
    pub last: i64,
    sum: u64,
}
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Sum {
    pub tracks: i32,
    /// Pictures that are in the file and never shown.
    pub hidden: i32,
    pub track: [Track; 32],
}

extern "C" {
    fn hz_open(io: Io, out: *mut *mut Src) -> c_int;
    fn hz_close(s: *mut Src);
    fn hz_info(s: *const Src, i: *mut Info);
    fn hz_apple(s: *mut Src);
    fn hz_points(s: *mut Src, from: i64, to: i64, out: *mut RawPoint, most: c_int) -> c_int;
    fn hz_match(a: *const Src, b: *const Src, mute: c_int) -> c_int;
    fn hz_sum(s: *mut Src, out: *mut Sum, who: *mut c_void, go: unsafe extern "C" fn(*mut c_void, i64) -> c_int) -> c_int;
    fn hz_cut(c: *const RawPiece, n: c_int, to: Io, how: *const How, sum: *mut Sum) -> c_int;
}

pub const KIND: &str = "Hizou can't cut this kind of video without making it again.";
pub const NO_MATCH: &str = "These videos don't match, so they can't be joined as they are. They need the same size, the same kind of picture and the same kind of sound, as clips from one camera have.";

fn why(code: c_int) -> String {
    match code {
        -1 => KIND,
        -3 => "This video can't be cut at that place. Choose another one.",
        -4 => NO_MATCH,
        -5 => vault::STOPPED,
        -6 => "The new video couldn't be written. Is the drive full?",
        -7 => "There isn't enough memory for this.",
        -8 => "This video has more than one picture track, and Hizou can't cut those yet.",
        -10 => "In this video, more sound, subtitles or another picture begins part of the way through. Hizou can't cut those yet.",
        -9 => "This kind of video can't say which way up it is, so it can't be turned.",
        _ => "This video is damaged or can't be read, so nothing was made.",
    }
    .into()
}

/* ---------- what C calls ---------- */

// A panic mustn't go through C.
fn safely<T>(bad: T, f: impl FnOnce() -> T) -> T {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(bad)
}

trait Both: Read + Write + Seek {}
impl<T: Read + Write + Seek> Both for T {}

unsafe extern "C" fn on_read(who: *mut c_void, to: *mut u8, n: c_int) -> c_int {
    safely(-1, || {
        let s = &mut *(who as *mut Box<dyn crate::mpv::Stream>);
        let to = std::slice::from_raw_parts_mut(to, n.max(0) as usize);
        loop {
            match s.read(to) {
                Ok(n) => return n as c_int,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return -1,
            }
        }
    })
}
unsafe extern "C" fn on_seek(who: *mut c_void, at: i64) -> i64 {
    safely(-1, || (*(who as *mut Box<dyn crate::mpv::Stream>)).seek(SeekFrom::Start(at.max(0) as u64)).map_or(-1, |n| n as i64))
}
unsafe extern "C" fn no_write(_: *mut c_void, _: *const u8, _: c_int) -> c_int {
    -1
}
unsafe extern "C" fn no_read(_: *mut c_void, _: *mut u8, _: c_int) -> c_int {
    -1
}
unsafe extern "C" fn out_write(who: *mut c_void, from: *const u8, n: c_int) -> c_int {
    safely(-1, || {
        let o = &mut *(who as *mut &mut dyn Both);
        o.write_all(std::slice::from_raw_parts(from, n.max(0) as usize)).map_or(-1, |_| n)
    })
}
unsafe extern "C" fn out_seek(who: *mut c_void, at: i64) -> i64 {
    safely(-1, || (*(who as *mut &mut dyn Both)).seek(SeekFrom::Start(at.max(0) as u64)).map_or(-1, |n| n as i64))
}
type Go<'a> = &'a mut dyn FnMut(i64) -> bool;
unsafe extern "C" fn on_go(who: *mut c_void, at: i64) -> c_int {
    safely(0, || (*(who as *mut Go))(at) as c_int)
}

/* ---------- videos ---------- */

/// An open video.
pub struct Video {
    src: *mut Src,
    // C reads through this until it's closed.
    from: *mut Box<dyn crate::mpv::Stream>,
    pub info: Info,
}

// Only ever used by one thread at a time (everything needs `&mut`).
unsafe impl Send for Video {}

impl Drop for Video {
    fn drop(&mut self) {
        unsafe {
            hz_close(self.src);
            drop(Box::from_raw(self.from));
        }
    }
}

impl Video {
    pub fn open(mut from: Box<dyn crate::mpv::Stream>, size: u64) -> Res<Video> {
        // A list of addresses isn't one, whatever it's called.
        let genuine = crate::media::genuine_in(&mut from);
        from.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        if !genuine {
            return Err(KIND.into());
        }
        let from = Box::into_raw(Box::new(from));
        let io = Io { who: from.cast(), read: on_read, write: no_write, seek: on_seek, size: size as i64 };
        let mut src = std::ptr::null_mut();
        let code = unsafe { hz_open(io, &mut src) };
        if code < 0 || src.is_null() {
            drop(unsafe { Box::from_raw(from) });
            return Err(why(code));
        }
        let mut info = Info::default();
        unsafe { hz_info(src, &mut info) };
        Ok(Video { src, from, info })
    }

    pub fn file(path: &Path) -> Res<Video> {
        let f = vault::open_held(path).map_err(|e| format!("Couldn't read {}: {e}", path.display()))?;
        let size = f.metadata().map_err(|e| e.to_string())?.len();
        Video::open(Box::new(io::BufReader::with_capacity(1 << 16, f)), size)
    }

    /// Where it can be cut between two moments, with at least one place before and after them.
    pub fn points(&mut self, from: i64, to: i64) -> Res<Vec<Point>> {
        const MOST: usize = 20_000;
        let mut out = vec![RawPoint::default(); MOST];
        let n = unsafe { hz_points(self.src, from.max(0), to, out.as_mut_ptr(), MOST as c_int) };
        if n < 0 {
            return Err(why(n));
        }
        Ok(out[..n as usize].iter().map(|p| Point { at: p.at, start: p.start != 0, more: p.start == 2, end: p.end != 0 }).collect())
    }

    pub fn fits(&self, other: &Video, mute: bool) -> bool {
        unsafe { hz_match(self.src, other.src, mute as c_int) != 0 }
    }

    /// For one that Hizou made itself: HEVC is marked the way Apple's players want it.
    pub fn for_apple(&mut self) {
        unsafe { hz_apple(self.src) }
    }

    /// Reads all of it and counts what's there.
    pub fn sum(&mut self, mut go: impl FnMut(i64) -> bool) -> Res<Sum> {
        let mut s = Sum::default();
        let mut go: Go = &mut go;
        let code = unsafe { hz_sum(self.src, &mut s, (&raw mut go).cast(), on_go) };
        if code < 0 { Err(why(code)) } else { Ok(s) }
    }
}

/// From a moment where a piece can begin to one where it can end, or to `END`. `video` says which.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub video: usize,
    pub from: i64,
    pub to: i64,
}

pub struct Wish {
    pub kind: i32,
    /// Quarters, clockwise, on top of how it is.
    pub turn: i32,
    pub mute: bool,
}

/// Writes these pieces, one after another, as a new video. It isn't proven yet: see `proven`.
pub fn cut<T: Read + Write + Seek>(videos: &mut [Video], pieces: &[Piece], wish: &Wish, out: &mut T, mut go: impl FnMut(i64) -> bool) -> Res<Sum> {
    let raw: Vec<RawPiece> = pieces.iter().map(|p| Some(RawPiece { src: videos.get(p.video)?.src, from: p.from, to: p.to })).collect::<Option<_>>().ok_or("Which video?")?;
    if pieces.iter().any(|p| p.from < 0 || p.to <= p.from) {
        return Err("There's nothing left to save.".into());
    }
    let mut sum = Sum::default();
    let mut go: Go = &mut go;
    let mut out: &mut dyn Both = out;
    let io = Io { who: (&raw mut out).cast(), read: no_read, write: out_write, seek: out_seek, size: 0 };
    let how = How { kind: wish.kind, turn: wish.turn, mute: wish.mute as i32, who: (&raw mut go).cast(), go: on_go };
    let code = unsafe { hz_cut(raw.as_ptr(), raw.len() as c_int, io, &how, &mut sum) };
    if code < 0 { Err(why(code)) } else { Ok(sum) }
}

/// Reads a finished video back and compares it, packet for packet, with what was meant to be in it.
pub fn proven(made: &mut Video, want: &Sum, go: impl FnMut(i64) -> bool) -> Res<()> {
    let is = made.sum(go)?;
    let n = want.tracks.clamp(0, 32) as usize;
    // Half a second is far more than rounding times does. A wrong one is a fault in here.
    let long = |t: &Track| t.last - t.first;
    let same = |a: &Track, b: &Track| a.packets == b.packets && a.bytes == b.bytes && a.sum == b.sum && (long(a) - long(b)).abs() < 500_000;
    // The sound has to come with the same pictures, too.
    let apart = |s: &Sum, i: usize| s.track[i].first - s.track[0].first;
    let together = (0..n).all(|i| want.track[i].packets == 0 || want.track[0].packets == 0 || (apart(want, i) - apart(&is, i)).abs() < 50_000);
    if !together || is.tracks != want.tracks || is.hidden != 0 || want.track[..n].iter().all(|t| t.packets == 0) || !want.track[..n].iter().zip(&is.track[..n]).all(|(a, b)| same(a, b)) {
        return Err("The new video didn't come out right, so nothing was saved.".into());
    }
    Ok(())
}

/* ---------- what's being made of an encrypted video ---------- */

/// A file that's read and written anywhere, and encrypted with a key that's never written down. Whatever
/// happens to Hizou, nobody can read what it leaves behind.
pub struct Scratch {
    f: File,
    path: PathBuf,
    key: Xts,
    len: u64,
    at: u64,
}

const BLOCK: u64 = 16;

impl Scratch {
    pub fn new(path: &Path) -> Res<Scratch> {
        let f = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(path).map_err(|e| format!("Couldn't write {}: {e}", path.display()))?;
        Ok(Scratch { f, path: path.to_path_buf(), key: Xts::new(&vault::random()?), len: 0, at: 0 })
    }
    pub fn len(&self) -> u64 {
        self.len
    }
    /// Whole blocks from the disk, opened. What was never written is zeros.
    fn blocks(&mut self, from: u64, b: &mut [u8]) -> io::Result<()> {
        let there = self.len.next_multiple_of(BLOCK).saturating_sub(from).min(b.len() as u64) as usize;
        self.f.seek(SeekFrom::Start(from))?;
        self.f.read_exact(&mut b[..there])?;
        self.key.decrypt(&mut b[..there], from);
        b[there..].fill(0);
        Ok(())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = self.f.set_len(0);
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Read for Scratch {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = (buf.len() as u64).min(self.len.saturating_sub(self.at)).min(1 << 20);
        if n == 0 {
            return Ok(0);
        }
        let from = self.at / BLOCK * BLOCK;
        let mut b = zeroize::Zeroizing::new(vec![0u8; ((self.at + n).next_multiple_of(BLOCK) - from) as usize]);
        self.blocks(from, &mut b)?;
        let skip = (self.at - from) as usize;
        buf[..n as usize].copy_from_slice(&b[skip..skip + n as usize]);
        self.at += n;
        Ok(n as usize)
    }
}

impl Write for Scratch {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        // Past the end: what's in between has to be there too.
        if self.at > self.len {
            let (to, zeros) = (self.at, [0u8; 4096]);
            self.at = self.len;
            while self.at < to {
                let n = (to - self.at).min(4096) as usize;
                self.write_all(&zeros[..n])?;
            }
        }
        let n = buf.len().min(1 << 20);
        let from = self.at / BLOCK * BLOCK;
        let till = (self.at + n as u64).next_multiple_of(BLOCK);
        let mut b = zeroize::Zeroizing::new(vec![0u8; (till - from) as usize]);
        let last = b.len() - BLOCK as usize;
        // Only the first and the last block can hold something that stays.
        self.blocks(from, &mut b[..BLOCK as usize])?;
        if last > 0 {
            self.blocks(till - BLOCK, &mut b[last..])?;
        }
        let skip = (self.at - from) as usize;
        b[skip..skip + n].copy_from_slice(&buf[..n]);
        self.key.encrypt(&mut b, from);
        self.f.seek(SeekFrom::Start(from))?;
        self.f.write_all(&b)?;
        self.at += n as u64;
        self.len = self.len.max(self.at);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.f.flush()
    }
}

impl Seek for Scratch {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::Current(n) => self.at as i128 + n as i128,
            SeekFrom::End(n) => self.len as i128 + n as i128,
        };
        self.at = u64::try_from(at).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "before the start"))?;
        Ok(self.at)
    }
}

/// A scratch file that's lent out to be read, and comes back.
#[derive(Clone)]
pub struct Lent(Arc<Mutex<Scratch>>);
impl Lent {
    pub fn new(s: Scratch) -> Lent {
        Lent(Arc::new(Mutex::new(s)))
    }
    fn it(&self) -> MutexGuard<'_, Scratch> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn len(&self) -> u64 {
        self.it().len()
    }
    /// Somebody who never comes back still has it: it takes no room any more.
    pub fn give_up(&self) {
        let s = self.it();
        let _ = s.f.set_len(0);
        let _ = std::fs::remove_file(&s.path);
    }
    /// For several who read at different places.
    pub fn read_at(&self, at: u64, b: &mut [u8]) -> io::Result<usize> {
        let mut s = self.it();
        s.seek(SeekFrom::Start(at))?;
        s.read(b)
    }
}
impl Read for Lent {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.it().read(b)
    }
}
impl Write for Lent {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.it().write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.it().flush()
    }
}
impl Seek for Lent {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.it().seek(to)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::process::Command;

    /// A made-up video, made with the PC's own ffmpeg: a moving test picture and a tone.
    pub fn make(dir: &Path, name: &str, args: &[&str]) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let to = dir.join(name);
        let mut c = Command::new("ffmpeg");
        c.args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=320x180:r=30:d=10", "-f", "lavfi", "-i", "sine=f=440:r=48000:d=10"]).args(args).arg(&to);
        let o = c.output().expect("these tests need ffmpeg");
        assert!(o.status.success(), "{name}: {}", String::from_utf8_lossy(&o.stderr));
        to
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hizou-cut-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Every picture a player shows: when, and a number for what's in it.
    fn pictures(path: &Path) -> Vec<(f64, String)> {
        let o = Command::new("ffmpeg").args(["-v", "error", "-copyts", "-noautorotate", "-i"]).arg(path).args(["-map", "0:v:0", "-fps_mode", "passthrough", "-enc_time_base", "1:1000000", "-f", "framemd5", "-"]).output().unwrap();
        // A video that begins between two groups of pictures says to forget some that were never there.
        let said = String::from_utf8_lossy(&o.stderr);
        assert!(o.status.success() && said.lines().all(|l| l.trim().is_empty() || l.contains("mmco: unref short failure")), "{}: {said}", path.display());
        String::from_utf8(o.stdout).unwrap().lines().filter(|l| !l.starts_with('#')).map(|l| l.split(',').map(str::trim).collect::<Vec<_>>()).map(|l| (l[2].parse::<f64>().unwrap() / 1e6, l[5].to_string())).collect()
    }

    /// When each sound packet plays, and how big it is.
    fn sounds(path: &Path) -> Vec<(f64, String)> {
        let o = Command::new("ffprobe").args(["-v", "error", "-select_streams", "a:0", "-show_entries", "packet=pts_time,size", "-of", "csv=p=0"]).arg(path).output().unwrap();
        String::from_utf8(o.stdout).unwrap().lines().filter_map(|l| { let mut l = l.split(','); Some((l.next()?.parse().ok()?, l.next()?.to_string())) }).collect()
    }

    fn start_of(path: &Path) -> f64 {
        let o = Command::new("ffprobe").args(["-v", "error", "-show_entries", "format=start_time", "-of", "csv=p=0"]).arg(path).output().unwrap();
        String::from_utf8(o.stdout).unwrap().trim().parse().unwrap_or(0.0)
    }

    fn write(videos: &mut [Video], pieces: &[Piece], wish: &Wish, to: &Path) -> Res<()> {
        let mut f = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(to).unwrap();
        let sum = cut(videos, pieces, wish, &mut f, |_| true)?;
        drop(f);
        proven(&mut Video::file(to)?, &sum, |_| true)
    }

    const X264: &[&str] = &["-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-g", "30", "-bf", "3"];
    fn with(a: &[&'static str], b: &[&'static str]) -> Vec<&'static str> {
        [a, b].concat()
    }

    /// Recorded TV can have a track that only turns up far into the file. FFmpeg then adds it while it reads,
    /// and lists made when the file was opened are too short for it. Such a video isn't cut, unless
    /// what came later is sound that's to go anyway.
    #[test]
    fn tracks_that_come_later_are_refused() {
        let d = dir("later");
        // More at first than FFmpeg looks at to find the tracks.
        let first = make(&d, "a.ts", &with(X264, &["-c:a", "aac", "-b:v", "8M", "-minrate", "8M", "-maxrate", "8M", "-bufsize", "8M", "-x264-params", "nal-hrd=cbr:force-cfr=1:open-gop=0"]));
        // And an end without them: FFmpeg looks there too.
        let last = make(&d, "c.ts", &with(X264, &["-c:a", "aac", "-x264-params", "open-gop=0", "-output_ts_offset", "20"]));
        for n in [1, 3, 40] {
            let mut args = with(X264, &["-x264-params", "open-gop=0", "-output_ts_offset", "10", "-map", "0:v"]);
            for _ in 0..=n {
                args.extend(["-map", "1:a"]);
            }
            args.extend(["-c:a", "aac", "-b:a", "32k"]);
            let more = make(&d, "b.ts", &args);
            let both = d.join("both.ts");
            std::fs::write(&both, [std::fs::read(&first).unwrap(), std::fs::read(&more).unwrap(), std::fs::read(&last).unwrap()].concat()).unwrap();
            let mut v = Video::file(&both).unwrap();
            assert_eq!(v.info.sounds, 1);
            let wish = |mute| Wish { kind: TS, turn: 0, mute };
            let whole = [Piece { video: 0, from: v.points(0, 0).unwrap()[0].at, to: END }];
            // Once as it was opened, and once after all of it was read, when the tracks are there already.
            for _ in 0..2 {
                let said = cut(std::slice::from_mut(&mut v), &whole, &wish(false), &mut io::Cursor::new(Vec::new()), |_| true).map(|_| ()).unwrap_err();
                assert_eq!(said, why(-10), "{n}");
                assert!(!v.points(0, END).unwrap().is_empty());
            }
            assert_eq!(v.info.sounds, 1);
            assert!(Video::file(&both).unwrap().sum(|_| true).is_err(), "it can't be proven whole either");
            write(std::slice::from_mut(&mut v), &whole, &wish(true), &d.join("silent.ts")).unwrap();
        }
        let _ = std::fs::remove_dir_all(d);
    }

    /// Every kind Hizou says it can cut.
    fn kinds() -> Vec<(&'static str, Vec<&'static str>, i32)> {
        vec![
            ("closed.mp4", with(X264, &["-x264-params", "open-gop=0", "-c:a", "aac"]), MP4),
            ("open.mp4", with(X264, &["-x264-params", "open-gop=1:b-pyramid=normal", "-c:a", "aac"]), MP4),
            ("hevc.mp4", vec!["-c:v", "libx265", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-tag:v", "hvc1", "-x265-params", "keyint=30:min-keyint=30:open-gop=1:bframes=3:log-level=none", "-c:a", "aac"], MP4),
            ("phone.mov", with(X264, &["-c:a", "pcm_s16le"]), MOV),
            ("all.mkv", with(X264, &["-c:a", "libopus"]), MKV),
            ("old.mkv", vec!["-c:v", "mpeg4", "-g", "30", "-bf", "2", "-c:a", "libmp3lame"], MKV),
            ("vp9.webm", vec!["-c:v", "libvpx-vp9", "-deadline", "realtime", "-cpu-used", "8", "-g", "30", "-c:a", "libopus"], MKV),
            ("vp8.webm", vec!["-c:v", "libvpx", "-deadline", "realtime", "-cpu-used", "8", "-g", "30", "-c:a", "libvorbis"], MKV),
            ("av1.mp4", vec!["-c:v", "libsvtav1", "-preset", "12", "-g", "30", "-c:a", "aac"], MP4),
            ("tv.ts", with(X264, &["-c:a", "aac"]), TS),
            ("camera.ts", vec!["-c:v", "mpeg2video", "-g", "15", "-bf", "2", "-c:a", "ac3"], TS),
            ("hevc.ts", vec!["-c:v", "libx265", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-x265-params", "keyint=30:min-keyint=30:open-gop=1:bframes=3:log-level=none", "-c:a", "aac"], TS),
        ]
    }

    /// The pictures of `new` are exactly those of `old` between the two moments, at the same distances,
    /// and its sound plays with the same pictures as before.
    fn same_part(old: &Path, new: &Path, from: i64, to: i64) {
        let (from, to) = (from as f64 / 1e6, to as f64 / 1e6);
        let zero = start_of(old);
        let was: Vec<_> = pictures(old).into_iter().map(|(t, p)| (t - zero, p)).filter(|(t, _)| *t > from - 0.002 && *t < to - 0.002).collect();
        let is = pictures(new);
        let n = new.display();
        assert_eq!(was.len(), is.len(), "{n}: as many pictures");
        for (i, (a, b)) in was.iter().zip(&is).enumerate() {
            assert_eq!(a.1, b.1, "{n}: picture {i}");
            assert!(((a.0 - was[0].0) - (b.0 - is[0].0)).abs() < 0.003, "{n}: picture {i} comes at {} and not {}", b.0 - is[0].0, a.0 - was[0].0);
        }
        // Packets of one size are common, so it's the moment that has to fit.
        let (old_s, new_s) = (sounds(old), sounds(new));
        assert!(!new_s.is_empty(), "{n}: it has sound");
        for (t, size) in &new_s {
            let at = t - is[0].0 + was[0].0 + zero;
            assert!(old_s.iter().any(|(o, s)| (o - at).abs() < 0.004 && s == size), "{n}: the sound at {t} doesn't belong there");
        }
        let long = was.last().unwrap().0 - was[0].0;
        assert!(new_s.last().unwrap().0 - new_s[0].0 > long - 0.1, "{n}: all of its sound");
    }

    #[test]
    fn every_kind_is_trimmed_to_exactly_what_was_chosen() {
        let d = dir("kinds");
        for (name, args, kind) in kinds() {
            let from = make(&d, name, &args);
            let mut v = Video::file(&from).unwrap();
            assert_eq!((v.info.kind, v.info.w, v.info.h, v.info.sounds), (kind, 320, 180, 1), "{name}");
            assert!((v.info.dur - 10_000_000).abs() < 200_000, "{name}: {}", v.info.dur);
            let all = v.points(0, END).unwrap();
            assert!(all.windows(2).all(|w| w[0].at <= w[1].at), "{name}: in order");
            assert!(all.iter().filter(|p| p.start).count() >= 10 && all[0].at < 100_000, "{name}: {all:?}");
            let some = v.points(3_900_000, 4_100_000).unwrap();
            assert!(some.iter().any(|p| p.start && p.at <= 3_900_000) && some.iter().any(|p| p.at >= 4_100_000), "{name}: {some:?}");
            assert!(some[1..].iter().all(|p| all.contains(p)), "{name}: part of it says the same as all of it. {some:?} {all:?}");
            let start = all.iter().find(|p| p.start && p.at > 2_500_000).unwrap().at;
            let end = all.iter().find(|p| p.end && p.at > 6_200_000).unwrap().at;
            let new = d.join(format!("new-{name}"));
            let wish = Wish { kind, turn: 0, mute: false };
            write(std::slice::from_mut(&mut v), &[Piece { video: 0, from: start, to: end }], &wish, &new).unwrap_or_else(|e| panic!("{name}: {e}"));
            same_part(&from, &new, start, end);
            // To the end, and the same video is used again.
            let new = d.join(format!("end-{name}"));
            write(std::slice::from_mut(&mut v), &[Piece { video: 0, from: start, to: END }], &wish, &new).unwrap_or_else(|e| panic!("{name}: {e}"));
            same_part(&from, &new, start, END);
            // From the beginning.
            let first = all.iter().find(|p| p.start).unwrap().at;
            let new = d.join(format!("first-{name}"));
            write(std::slice::from_mut(&mut v), &[Piece { video: 0, from: first, to: end }], &wish, &new).unwrap_or_else(|e| panic!("{name}: {e}"));
            same_part(&from, &new, first, end);
        }
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_middle_is_cut_out_and_videos_are_joined() {
        let d = dir("join");
        for (name, args, kind) in kinds().into_iter().filter(|k| ["closed.mp4", "open.mp4", "hevc.mp4", "hevc.ts", "phone.mov", "all.mkv", "vp9.webm", "av1.mp4", "camera.ts", "tv.ts"].contains(&k.0)) {
            let from = make(&d, name, &args);
            let mut v = vec![Video::file(&from).unwrap()];
            let all = v[0].points(0, END).unwrap();
            let first = all.iter().find(|p| p.start).unwrap().at;
            let end = all.iter().find(|p| p.end && p.at > 2_500_000).unwrap().at;
            let again = all.iter().find(|p| p.start && p.at > 6_500_000).unwrap();
            let wish = Wish { kind, turn: 0, mute: false };
            let new = d.join(format!("middle-{name}"));
            if !again.more {
                // H.264 pictures that need the ones before them only begin a video well.
                assert_eq!(name, "open.mp4");
                let r = write(&mut v, &[Piece { video: 0, from: first, to: end }, Piece { video: 0, from: again.at, to: END }], &wish, &new);
                assert!(r.unwrap_err().contains("at that place"));
                continue;
            }
            let again = again.at;
            write(&mut v, &[Piece { video: 0, from: first, to: end }, Piece { video: 0, from: again, to: END }], &wish, &new).unwrap_or_else(|e| panic!("{name}: {e}"));
            let zero = start_of(&from);
            let near = |t: f64, at: i64| t - zero > at as f64 / 1e6 - 0.002;
            let was: Vec<_> = pictures(&from).into_iter().filter(|(t, _)| !near(*t, end) || near(*t, again)).collect();
            let is = pictures(&new);
            assert_eq!(was.len(), is.len(), "{name}");
            assert!(was.iter().zip(&is).all(|(a, b)| a.1 == b.1), "{name}: the same pictures");
            assert!(is.windows(2).all(|w| (0.001..0.12).contains(&(w[1].0 - w[0].0))), "{name}: no stop in the middle");
            // Its own two parts, joined as if they were two videos, and then a video that doesn't fit.
            let mut two = vec![Video::file(&new).unwrap(), Video::file(&from).unwrap()];
            assert!(two[0].fits(&two[1], false), "{name}");
            let a = two[0].points(0, 1_000_000).unwrap()[0].at;
            let joined = d.join(format!("joined-{name}"));
            write(&mut two, &[Piece { video: 0, from: a, to: END }, Piece { video: 1, from: first, to: END }], &wish, &joined).unwrap_or_else(|e| panic!("{name}: {e}"));
            let want: Vec<_> = is.iter().map(|p| p.1.clone()).chain(pictures(&from).into_iter().map(|p| p.1)).collect();
            let got = pictures(&joined);
            assert_eq!(want, got.iter().map(|p| p.1.clone()).collect::<Vec<_>>(), "{name}: one after the other");
            assert!(got.windows(2).all(|w| (0.001..0.15).contains(&(w[1].0 - w[0].0))), "{name}: no stop in between");
            let heard = sounds(&joined);
            assert!(heard.windows(2).all(|w| (0.0005..0.12).contains(&(w[1].0 - w[0].0))), "{name}: nor in the sound");
            assert!((heard.last().unwrap().0 - got.last().unwrap().0).abs() < 0.3, "{name}: they end together");
        }
        let small = make(&d, "small.mp4", &with(X264, &["-vf", "scale=160:90", "-c:a", "aac"]));
        let mono = make(&d, "low.mp4", &with(X264, &["-x264-params", "open-gop=1:b-pyramid=normal", "-c:a", "aac", "-ar", "44100"]));
        let big = d.join("open.mp4");
        for (a, b, mute, fit) in [(&big, &small, false, false), (&big, &mono, false, false), (&big, &mono, true, true), (&big, &big, false, true)] {
            let mut v = vec![Video::file(a).unwrap(), Video::file(b).unwrap()];
            assert_eq!(v[0].fits(&v[1], mute), fit, "{}", b.display());
            let pieces = [Piece { video: 0, from: 0, to: END }, Piece { video: 1, from: 0, to: END }];
            let r = write(&mut v, &pieces, &Wish { kind: MP4, turn: 0, mute }, &d.join("x.mp4"));
            assert_eq!(r.is_ok(), fit, "{r:?}");
            if !fit {
                assert_eq!(r.unwrap_err(), NO_MATCH);
            }
        }
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn turning_and_muting_leave_every_picture_as_it_was() {
        let d = dir("turn");
        for (name, args, kind) in kinds().into_iter().filter(|k| ["open.mp4", "phone.mov", "all.mkv", "tv.ts"].contains(&k.0)) {
            let from = make(&d, name, &args);
            let all = [Piece { video: 0, from: 0, to: END }];
            let was = pictures(&from);
            let mut at = from.clone();
            for turn in [1, 1, 3, 2] {
                let mut v = vec![Video::file(&at).unwrap()];
                let before = v[0].info.turn;
                let new = d.join(format!("{}-{turn}-{name}", before));
                let all = [Piece { from: v[0].points(0, 100_000).unwrap()[0].at, ..all[0] }];
                let r = write(&mut v, &all, &Wish { kind, turn, mute: true }, &new);
                if kind == TS {
                    assert!(r.unwrap_err().contains("can't be turned"));
                    break;
                }
                r.unwrap_or_else(|e| panic!("{name}: {e}"));
                let is = Video::file(&new).unwrap().info;
                assert_eq!((is.turn, is.sounds, is.w, is.h), ((before + turn) % 4, 0, 320, 180), "{name}");
                assert!(pictures(&new).iter().zip(&was).all(|(a, b)| a.1 == b.1), "{name}");
                // ffmpeg agrees about which way up it is: its first picture, turned, is this one.
                if is.turn == 1 {
                    let look = |p: &Path, vf: &str| Command::new("ffmpeg").args(["-v", "error", "-i"]).arg(p).args(["-an", "-vf", vf, "-frames:v", "1", "-f", "md5", "-"]).output().unwrap().stdout;
                    assert_eq!(look(&new, "null"), look(&from, "transpose=1"), "{name}: clockwise");
                }
                at = new;
            }
        }
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn what_cant_be_cut_is_left_alone() {
        let d = dir("no");
        let go = |p: &Path, piece: Piece, kind: i32| -> Res<()> {
            let mut v = vec![Video::file(p)?];
            write(&mut v, &[piece], &Wish { kind, turn: 0, mute: false }, &d.join("out.mp4"))
        };
        let all = Piece { video: 0, from: 0, to: END };
        let open = make(&d, "open.mp4", &with(X264, &["-x264-params", "open-gop=1:b-pyramid=normal", "-c:a", "aac"]));
        assert!(go(&open, all, MP4).is_ok());
        // Between two places where it can be cut.
        assert!(go(&open, Piece { from: 1_500_000, ..all }, MP4).is_err());
        let mut v = Video::file(&open).unwrap();
        let ends: Vec<i64> = v.points(0, END).unwrap().iter().filter(|p| p.end).map(|p| p.at).collect();
        // A moment at which the pictures stored so far aren't the ones shown so far.
        let bad = (0..300).map(|i| i * 1_000_000 / 30).find(|t| *t > 3_000_000 && ends.iter().all(|e| (e - t).abs() > 10_000)).unwrap();
        assert!(go(&open, Piece { to: bad, ..all }, MP4).unwrap_err().contains("at that place"));
        assert!(go(&open, Piece { to: 0, ..all }, MP4).is_err() && go(&open, Piece { from: -5, ..all }, MP4).is_err());
        assert!(go(&open, Piece { video: 1, ..all }, MP4).is_err());
        // Other kinds, and files that aren't videos at all.
        let avi = make(&d, "old.avi", &["-c:v", "mpeg4", "-c:a", "libmp3lame"]);
        assert_eq!(go(&avi, all, MP4).unwrap_err(), KIND);
        std::fs::write(d.join("list.mp4"), "#EXTM3U\nhttp://127.0.0.1:9/x.ts\n").unwrap();
        assert_eq!(go(&d.join("list.mp4"), all, MP4).unwrap_err(), KIND);
        std::fs::write(d.join("none.mp4"), b"").unwrap();
        assert!(go(&d.join("none.mp4"), all, MP4).is_err());
        let two = make(&d, "two.mkv", &with(X264, &["-map", "0:v", "-map", "0:v", "-map", "1:a", "-c:a", "aac"]));
        assert!(go(&two, all, MKV).unwrap_err().contains("more than one picture track"));
        let only = make(&d, "sound.mp4", &["-map", "1:a", "-c:a", "aac"]);
        assert_eq!(go(&only, all, MP4).unwrap_err(), KIND);
        // Cut short, and with holes in it: an error or a video, but never a crash.
        let whole = std::fs::read(&open).unwrap();
        for i in 1..40usize {
            let mut b = whole.clone();
            if i % 2 == 0 {
                b.truncate(whole.len() * i / 40);
            } else {
                for k in 0..200 {
                    let at = (k * 7919 + i * 104_729) % b.len();
                    b[at] ^= 0x5a;
                }
            }
            std::fs::write(d.join("bad.mp4"), b).unwrap();
            let _ = go(&d.join("bad.mp4"), all, MP4);
            if let Ok(mut v) = Video::file(&d.join("bad.mp4")) {
                let _ = v.points(0, END);
                let _ = v.points(5_000_000, 6_000_000);
            }
        }
        // Stopped, and a full drive.
        let mut v = vec![Video::file(&open).unwrap()];
        let wish = Wish { kind: MP4, turn: 0, mute: false };
        let mut out = io::Cursor::new(Vec::new());
        assert_eq!(cut(&mut v, &[all], &wish, &mut out, |t| t < 2_000_000).unwrap_err(), vault::STOPPED);
        struct Full(io::Cursor<Vec<u8>>);
        impl Write for Full {
            fn write(&mut self, b: &[u8]) -> io::Result<usize> {
                if self.0.position() > 100_000 { Err(io::Error::other("full")) } else { self.0.write(b) }
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        impl Read for Full {
            fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
                self.0.read(b)
            }
        }
        impl Seek for Full {
            fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
                self.0.seek(to)
            }
        }
        assert!(cut(&mut v, &[all], &wish, &mut Full(io::Cursor::new(Vec::new())), |_| true).unwrap_err().contains("couldn't be written"));
        // A finished video with one byte different isn't the one that was meant.
        let mut out = io::Cursor::new(Vec::new());
        let sum = cut(&mut v, &[all], &wish, &mut out, |_| true).unwrap();
        let mut b = out.into_inner();
        let open_it = |b: &Vec<u8>| Video::open(Box::new(io::Cursor::new(b.clone())), b.len() as u64).unwrap();
        proven(&mut open_it(&b), &sum, |_| true).unwrap();
        let at = b.windows(4).position(|w| w == b"mdat").unwrap() + 5000;
        b[at] ^= 1;
        assert!(proven(&mut open_it(&b), &sum, |_| true).is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    /// Other apps "trim" by only telling the player what to skip. That comes along here, or it's refused,
    /// but what they hid isn't in what Hizou makes.
    #[test]
    fn nothing_that_was_cut_away_is_left_in_the_file() {
        let d = dir("gone");
        let from = make(&d, "all.mkv", &with(X264, &["-c:a", "aac"]));
        let run = |args: &[&str], to: &str| {
            let o = Command::new("ffmpeg").args(["-v", "error", "-y"]).args(args).arg(d.join(to)).output().unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            d.join(to)
        };
        std::fs::write(d.join("about.txt"), ";FFMETADATA1\ntitle=A day\nsecret=Nobody knows\n[CHAPTER]\nTIMEBASE=1/1\nSTART=0\nEND=2\ntitle=Hidden place\n[CHAPTER]\nTIMEBASE=1/1\nSTART=2\nEND=10\ntitle=Rest\n").unwrap();
        std::fs::write(d.join("say.srt"), "1\n00:00:00,500 --> 00:00:01,500\nearly words\n\n2\n00:00:03,500 --> 00:00:04,500\nkept words\n\n3\n00:00:08,000 --> 00:00:09,000\nlate words\n").unwrap();
        let p = |n: &str| d.join(n).to_string_lossy().into_owned();
        let cover = run(&["-f", "lavfi", "-i", "color=red:s=64x64", "-frames:v", "1"], "cover.png");
        let full = run(&["-i", &from.to_string_lossy(), "-i", &p("about.txt"), "-i", &p("say.srt"), "-map", "0", "-map", "2", "-map_metadata", "1", "-map_chapters", "1", "-c", "copy", "-attach", &cover.to_string_lossy(), "-metadata:s:t", "mimetype=image/png"], "full.mkv");
        let mut v = vec![Video::file(&full).unwrap()];
        assert_eq!((v[0].info.sounds, v[0].info.subs), (1, 1));
        let new = d.join("part.mkv");
        write(&mut v, &[Piece { video: 0, from: 3_000_000, to: 6_000_000 }], &Wish { kind: MKV, turn: 0, mute: false }, &new).unwrap();
        let has = |p: &Path, what: &[u8]| std::fs::read(p).unwrap().windows(what.len()).any(|w| w == what);
        for (what, stays) in [("A day", true), ("kept words", true), ("Nobody knows", false), ("Hidden place", false), ("early words", false), ("late words", false), ("\u{89}PNG", false)] {
            let bytes: &[u8] = if what.ends_with("PNG") { b"\x89PNG" } else { what.as_bytes() };
            assert!(has(&full, bytes), "{what}");
            assert_eq!(has(&new, bytes), stays, "{what}");
        }
        // A trim by another app: from 3.4 s, so everything from 3.0 s is in the file and not shown.
        let from = make(&d, "open.mp4", &with(X264, &["-x264-params", "open-gop=0", "-c:a", "aac"]));
        let hid = run(&["-ss", "3.4", "-i", &from.to_string_lossy(), "-t", "5", "-c", "copy"], "hidden.mp4");
        let mut v = vec![Video::file(&hid).unwrap()];
        let all = v[0].points(0, END).unwrap();
        let start = all.iter().find(|p| p.start).unwrap().at;
        assert!(start >= 0, "{all:?}");
        let r = write(&mut v, &[Piece { video: 0, from: start, to: END }], &Wish { kind: MP4, turn: 0, mute: false }, &d.join("shown.mp4"));
        if r.is_ok() {
            assert_eq!(Video::file(&d.join("shown.mp4")).unwrap().sum(|_| true).unwrap().hidden, 0);
            same_part(&hid, &d.join("shown.mp4"), start, END);
        }
        println!("hidden: {start} {r:?}");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_scratch_file_is_read_and_written_anywhere_and_nobody_can_read_it() {
        let d = dir("scratch");
        let p = d.join("x.partial");
        let mut s = Scratch::new(&p).unwrap();
        assert!(Scratch::new(&p).is_err(), "never over another file");
        let (mut like, mut seed) = (io::Cursor::new(Vec::new()), 12345u64);
        let mut next = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        for _ in 0..600 {
            let at = next(200_000);
            let most = if next(5) == 0 { 70_000 } else { 40 };
            let n = next(most) as usize;
            if next(3) > 0 {
                let b: Vec<u8> = (0..n).map(|i| (i as u64 + at) as u8 | 1).collect();
                s.seek(SeekFrom::Start(at)).unwrap();
                like.seek(SeekFrom::Start(at)).unwrap();
                s.write_all(&b).unwrap();
                like.write_all(&b).unwrap();
                // (A cursor doesn't grow for nothing, and neither does this.)
                assert_eq!(s.len(), like.get_ref().len() as u64);
            } else {
                let (mut a, mut b) = (vec![0; n], vec![0; n]);
                s.seek(SeekFrom::Start(at)).unwrap();
                like.seek(SeekFrom::Start(at)).unwrap();
                let (x, y) = (vault::fill(&mut s, &mut a).unwrap(), vault::fill(&mut like, &mut b).unwrap());
                assert_eq!((x, a), (y, b));
            }
        }
        let mut all = Vec::new();
        s.seek(SeekFrom::Start(0)).unwrap();
        s.read_to_end(&mut all).unwrap();
        assert!(&all == like.get_ref());
        s.seek(SeekFrom::Start(0)).unwrap();
        s.write_all(&b"plain words that must never be on the disk".repeat(20)).unwrap();
        let disk = std::fs::read(&p).unwrap();
        assert!(!disk.windows(8).any(|w| w == b"plain wo" || w == [0; 8]));
        drop(s);
        assert!(!p.exists(), "gone when it's done with");
        let _ = std::fs::remove_dir_all(d);
    }
}
