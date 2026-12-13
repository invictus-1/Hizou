//! Videos made again, with the player's own engine and whatever encoder this PC has. What comes out is
//! looked at with ffmpeg, which had nothing to do with making it.

use super::*;
use crate::clip::{save, Wish};
use crate::secure::Go;
use std::process::Command;
use std::sync::atomic::AtomicI32;

const QUIET: Go = Go { say: &|_, _| {}, stop: &|| false };
const X264: &[&str] = &["-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-g", "50", "-bf", "3"];

fn ffmpeg(args: &[&str]) -> String {
    let o = Command::new("ffmpeg").args(["-v", "info", "-hide_banner", "-nostats", "-y"]).args(args).output().expect("these tests need ffmpeg");
    let said = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(o.status.success(), "{args:?}: {said}");
    said + &String::from_utf8_lossy(&o.stdout)
}

/// 12 seconds that flash white and beep at each full second, with a red corner at the top left.
fn clock(dir: &Path, name: &str, size: &str, sound: bool, more: &[&str]) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let at = dir.join(name);
    let pic = format!("color=black:s={size}:r=25:d=12,drawbox=t=fill:c=white:enable='lt(mod(t\\,1)\\,0.1)',drawbox=w=iw/4:h=ih/4:t=fill:c=red");
    let mut a = vec!["-f", "lavfi", "-i", &pic];
    if sound {
        a.extend(["-f", "lavfi", "-i", "aevalsrc='if(lt(mod(t,1),0.1),sin(2*PI*1000*t),0)':s=44100:d=12", "-c:a", "aac"]);
    }
    let to = at.to_string_lossy().into_owned();
    a.extend(more);
    a.push(&to);
    ffmpeg(&a);
    at
}

#[derive(Debug)]
struct Seen {
    pictures: usize,
    flashes: Vec<f64>,
    beeps: Vec<f64>,
}

/// When it flashes and when it beeps.
fn seen(at: &Path) -> Seen {
    let p = at.to_string_lossy().into_owned();
    let said = ffmpeg(&["-i", &p, "-map", "0:v:0", "-vf", "signalstats,metadata=print:key=lavfi.signalstats.YAVG", "-f", "null", "-"]);
    let (mut t, mut all) = (0.0, Vec::new());
    for l in said.lines() {
        if let Some((_, x)) = l.split_once("pts_time:") {
            t = x.split_whitespace().next().unwrap().parse::<f64>().unwrap();
        }
        if let Some((_, x)) = l.split_once("YAVG=") {
            all.push((t, x.trim().parse::<f64>().unwrap() > 110.0));
        }
    }
    let flashes = all.iter().enumerate().filter(|(i, x)| x.1 && (*i == 0 || !all[i - 1].1)).map(|(_, x)| x.0).collect();
    let said = ffmpeg(&["-i", &p, "-vn", "-af", "silencedetect=n=-30dB:d=0.04", "-f", "null", "-"]);
    let beeps = said.lines().filter_map(|l| l.split_once("silence_end: ")?.1.split_whitespace().next()?.parse().ok()).collect();
    Seen { pictures: all.len(), flashes, beeps }
}

fn probe(at: &Path, what: &str) -> String {
    let o = Command::new("ffprobe").args(["-v", "error", "-select_streams", "v:0", "-show_entries", &format!("stream={what}"), "-of", "csv=p=0"]).arg(at).output().unwrap();
    String::from_utf8_lossy(&o.stdout).trim().trim_end_matches(',').to_string()
}

/// The colour in the middle of a piece of a picture: 0 to 3 from the left and from the top.
fn colour(at: &Path, when: f64, x: u32, y: u32) -> [u8; 3] {
    let o = Command::new("ffmpeg")
        .args(["-v", "error", "-ss", &when.to_string(), "-i"])
        .arg(at)
        .args(["-frames:v", "1", "-vf", &format!("crop=iw/8:ih/8:iw*{x}/4+iw/16:ih*{y}/4+ih/16,scale=1:1:flags=area,format=rgb24"), "-f", "rawvideo", "-"])
        .output()
        .unwrap();
    [o.stdout[0], o.stdout[1], o.stdout[2]]
}
fn red(c: [u8; 3]) -> bool {
    c[0] > 150 && c[1] < 80 && c[2] < 80
}
fn black(c: [u8; 3]) -> bool {
    c.iter().all(|v| *v < 40)
}

struct Set {
    base: PathBuf,
    lib: Lib,
    pics: PathBuf,
}
fn set(name: &str) -> Set {
    let _ = eye::ENGINE.set(Path::new(env!("CARGO_MANIFEST_DIR")).join("../vendor/mpv/libmpv-2.dll"));
    let base = std::env::temp_dir().join(format!("hizou-make-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let pics = base.join("pics");
    std::fs::create_dir_all(&pics).unwrap();
    let lib = Lib::open(&base.join("data")).unwrap();
    lib.db().execute("insert into roots(path) values(?1)", [pics.to_string_lossy()]).unwrap();
    Set { base, lib, pics }
}
impl Set {
    fn scan(&self) {
        crate::scan::run(&self.lib, &|_, _, _| {}).unwrap();
    }
    fn id(&self, name: &str) -> i64 {
        self.lib.db().query_row("select id from files where name=?1", [name], |r| r.get(0)).unwrap()
    }
    fn names(&self) -> Vec<String> {
        let mut n: Vec<String> = std::fs::read_dir(&self.pics).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        n.sort();
        n
    }
    /// Saves it as a new one, and gives where that is.
    fn made(&self, parts: Vec<Part>, turn: i32, mute: bool, make: Change) -> PathBuf {
        let id = save(&self.lib, &Wish { parts, turn, mute, replace: false, make: Some(make) }, &QUIET).unwrap();
        let name: String = self.lib.db().query_row("select name from files where id=?1", [id], |r| r.get(0)).unwrap();
        self.pics.join(name)
    }
    fn done(self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}
fn part(file: i64, from: f64, to: f64) -> Part {
    Part { file, from: (from * 1e6) as i64, to: (to > 0.0).then_some((to * 1e6) as i64) }
}
fn near(a: &[f64], b: &[f64], by: f64) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() <= by)
}

#[test]
fn cut_at_the_exact_picture() {
    let s = set("exact");
    clock(&s.pics, "day.mp4", "640x360", true, X264);
    s.scan();
    let day = s.id("day.mp4");
    s.lib.db().execute_batch(&format!("insert into markers(item_id,title,at,until) select item_id,'one',3,4 from files where id={day};")).unwrap();
    let was = std::fs::read(s.pics.join("day.mp4")).unwrap();
    // None of these is where a piece could be copied from.
    let at = s.made(vec![part(day, 1.52, 9.04)], 0, false, Change::default());
    let x = seen(&at);
    assert!((187..=189).contains(&x.pictures) && near(&x.flashes, &[0.48, 1.48, 2.48, 3.48, 4.48, 5.48, 6.48, 7.48], 0.03) && near(&x.beeps, &x.flashes, 0.04), "{x:?}");
    let m: (f64, f64) = s.lib.db().query_row("select m.at,m.until from markers m join files f on f.item_id=m.item_id where f.name='day clip.mp4'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert!(near(&[m.0, m.1], &[1.48, 2.48], 0.01), "{m:?}");
    // Something in the middle cut out: picture and sound stay together after it, too.
    let at = s.made(vec![part(day, 0.0, 2.52), part(day, 6.72, 0.0)], 0, false, Change::default());
    let x = seen(&at);
    assert!(near(&x.flashes, &[0.0, 1.0, 2.0, 2.8, 3.8, 4.8, 5.8, 6.8], 0.07) && x.flashes[1..].iter().all(|f| x.beeps.iter().any(|b| (f - b).abs() < 0.04)), "{x:?}");
    // The old one is what it was, and nothing is left lying around.
    assert!(std::fs::read(s.pics.join("day.mp4")).unwrap() == was && s.names().len() == 3, "{:?}", s.names());
    s.done();
}

#[test]
fn speed_volume_and_silence() {
    let s = set("speed");
    clock(&s.pics, "day.mp4", "640x360", true, X264);
    s.scan();
    let day = s.id("day.mp4");
    s.lib.db().execute_batch(&format!("insert into markers(item_id,title,at,until) select item_id,'one',3,4 from files where id={day};")).unwrap();
    let x = seen(&s.made(vec![part(day, 0.0, 0.0)], 0, false, Change { speed: 2.0, ..Change::default() }));
    assert!(x.flashes.len() == 12 && near(&x.flashes[1..4], &[0.5, 1.0, 1.5], 0.04) && x.beeps.iter().filter(|b| **b > 0.2).zip(&x.flashes[1..]).all(|(a, b)| (a - b).abs() < 0.06), "{x:?}");
    let m: f64 = s.lib.db().query_row("select m.at from markers m join files f on f.item_id=m.item_id where f.name='day clip.mp4'", [], |r| r.get(0)).unwrap();
    assert!((m - 1.5).abs() < 0.01, "{m}");
    let x = seen(&s.made(vec![part(day, 2.0, 4.0)], 0, false, Change { speed: 0.25, ..Change::default() }));
    assert!(near(&x.flashes, &[0.0, 4.0], 0.17), "{x:?}");
    // Four times as fast doesn't mean a hundred pictures a second.
    let at = s.made(vec![part(day, 0.0, 0.0)], 0, false, Change { speed: 4.0, ..Change::default() });
    assert!((85..=95).contains(&seen(&at).pictures), "{:?}", seen(&at));

    let loud = |at: &Path| -> f64 { ffmpeg(&["-i", &at.to_string_lossy(), "-vn", "-af", "volumedetect", "-f", "null", "-"]).split("max_volume: ").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap() };
    let quiet = loud(&s.made(vec![part(day, 0.0, 4.0)], 0, false, Change { volume: 0.25, ..Change::default() }));
    let same = loud(&s.made(vec![part(day, 0.0, 4.0)], 0, false, Change::default()));
    assert!((same - quiet - 12.0).abs() < 1.5, "{same} {quiet}");
    for (mute, volume) in [(true, 1.0), (false, 0.0)] {
        let at = s.made(vec![part(day, 0.0, 2.0)], 0, mute, Change { volume, ..Change::default() });
        let f = eye::facts(&at.to_string_lossy(), || false).unwrap();
        assert!(f.sounds.is_empty(), "{f:?}");
    }
    s.done();
}

#[test]
fn cropped_turned_and_smaller() {
    let s = set("shape");
    clock(&s.pics, "day.mp4", "1920x1080", true, X264);
    // As phones store them: on its side, with a note to turn it.
    ffmpeg(&["-display_rotation:v:0", "-90", "-i", &s.pics.join("day.mp4").to_string_lossy(), "-c", "copy", &s.pics.join("phone.mp4").to_string_lossy()]);
    s.scan();
    let (day, phone) = (s.id("day.mp4"), s.id("phone.mp4"));
    let short = vec![part(day, 0.0, 2.0)];
    let at = s.made(short.clone(), 0, false, Change { short: Some(720), ..Change::default() });
    assert_eq!(probe(&at, "width,height,codec_name"), "h264,1280,720");
    assert!(red(colour(&at, 0.5, 0, 0)) && black(colour(&at, 0.5, 2, 2)));
    // The right half, and from that the top: no red in it.
    let at = s.made(short.clone(), 0, false, Change { crop: Some([0.5, 0.0, 0.5, 0.5]), ..Change::default() });
    assert_eq!(probe(&at, "width,height"), "960,540");
    assert!((0..4).all(|x| (0..4).all(|y| black(colour(&at, 0.5, x, y)))));
    // Only the red corner.
    let at = s.made(short.clone(), 0, false, Change { crop: Some([0.0, 0.0, 0.25, 0.25]), ..Change::default() });
    assert_eq!(probe(&at, "width,height"), "480,270");
    assert!((0..4).all(|x| (0..4).all(|y| red(colour(&at, 0.5, x, y)))));
    // Turned clockwise, the corner is at the top right. Then that's what's cropped.
    let at = s.made(short.clone(), 1, false, Change::default());
    assert!(probe(&at, "width,height") == "1080,1920" && red(colour(&at, 0.5, 3, 0)) && black(colour(&at, 0.5, 0, 0)));
    let at = s.made(short.clone(), 1, false, Change { crop: Some([0.75, 0.0, 0.25, 0.25]), ..Change::default() });
    assert!(probe(&at, "width,height") == "270,480" && red(colour(&at, 0.5, 0, 0)) && red(colour(&at, 0.5, 3, 3)));
    let at = s.made(short, 2, false, Change::default());
    assert!(probe(&at, "width,height") == "1920,1080" && red(colour(&at, 0.5, 3, 3)));
    // One that's stored on its side comes out as it's seen.
    assert!(red(colour(&s.pics.join("phone.mp4"), 0.5, 3, 0)));
    let at = s.made(vec![part(phone, 0.0, 2.0)], 0, false, Change { short: Some(720), ..Change::default() });
    assert_eq!(probe(&at, "width,height"), "720,1280");
    assert!(red(colour(&at, 0.5, 3, 0)) && black(colour(&at, 0.5, 0, 0)) && probe(&at, "side_data_list") == "");
    let at = s.made(vec![part(phone, 0.0, 2.0)], 3, false, Change::default());
    assert!(probe(&at, "width,height") == "1920,1080" && red(colour(&at, 0.5, 0, 0)));
    // Nonsense is refused.
    for c in [Change { speed: 0.0, ..Change::default() }, Change { speed: f64::NAN, ..Change::default() }, Change { crop: Some([0.9, 0.0, 0.5, 1.0]), ..Change::default() }, Change { crop: Some([0.0; 4]), ..Change::default() }, Change { volume: -1.0, ..Change::default() }] {
        assert!(save(&s.lib, &Wish { parts: vec![part(day, 0.0, 2.0)], turn: 0, mute: false, replace: false, make: Some(c) }, &QUIET).is_err());
    }
    s.done();
}

#[test]
fn clips_that_dont_fit_are_joined() {
    let s = set("join");
    clock(&s.pics, "wide.mp4", "640x360", true, X264);
    clock(&s.pics, "tall.mov", "360x640", false, &["-c:v", "libx265", "-x265-params", "log-level=error", "-tag:v", "hvc1", "-r", "30"]);
    clock(&s.pics, "old.avi", "320x240", true, &["-c:v", "mpeg4", "-c:a", "libmp3lame"]);
    s.scan();
    let (wide, tall, old) = (s.id("wide.mp4"), s.id("tall.mov"), s.id("old.avi"));
    assert!(crate::clip::fits(&s.lib, &[wide, tall, old], false).is_err());
    let at = s.made(vec![part(wide, 0.0, 3.0), part(tall, 0.0, 3.0), part(old, 0.0, 3.0)], 0, false, Change::default());
    assert_eq!((probe(&at, "width,height"), at.file_name().unwrap().to_string_lossy().into_owned()), ("640,360".into(), "wide joined.mp4".into()));
    let x = seen(&at);
    assert!(x.flashes.len() >= 6 && near(&x.flashes[..3], &[0.0, 1.0, 2.0], 0.05), "{x:?}");
    // The second has none: silence, and after it the third one's, with its pictures.
    assert!(x.beeps.iter().all(|b| !(3.15..5.9).contains(b)) && x.beeps.iter().any(|b| (b - 7.0).abs() < 0.12) && x.beeps.iter().any(|b| (b - 8.0).abs() < 0.12), "{x:?}");
    // With bars beside the tall one.
    assert!(black(colour(&at, 4.5, 0, 0)) && colour(&at, 7.5, 0, 0)[0] > 90, "{:?} {:?}", colour(&at, 4.5, 0, 0), colour(&at, 7.5, 0, 0));
    s.done();
}

#[test]
fn old_kinds_can_be_cut_by_making_them_again() {
    let s = set("old");
    clock(&s.pics, "a.avi", "320x240", true, &["-c:v", "mpeg4", "-c:a", "libmp3lame"]);
    clock(&s.pics, "b.wmv", "320x240", true, &["-c:v", "wmv2", "-c:a", "wmav2"]);
    clock(&s.pics, "c.webm", "320x240", true, &["-c:v", "libvpx-vp9", "-deadline", "realtime", "-c:a", "libopus"]);
    // Pixels that are wider than high, as on a DVD.
    clock(&s.pics, "d.mpg", "720x576", true, &["-vf", "setsar=64/45", "-c:v", "mpeg2video", "-c:a", "mp2"]);
    s.scan();
    for (name, new, size) in [("a.avi", "a clip.mp4", "320,240"), ("b.wmv", "b clip.mp4", "320,240"), ("c.webm", "c clip.mp4", "320,240"), ("d.mpg", "d clip.mp4", "1024,576")] {
        let at = s.made(vec![part(s.id(name), 2.5, 6.5)], 0, false, Change::default());
        let x = seen(&at);
        assert!(at.ends_with(new) && probe(&at, "width,height") == size, "{name} {}", probe(&at, "width,height"));
        assert!(x.flashes.len() == 4 && near(&x.flashes, &[0.5, 1.5, 2.5, 3.5], 0.08), "{name} {x:?}");
        assert!(x.beeps.len() >= 4 && near(&x.beeps[..4], &x.flashes, 0.08), "{name} {x:?}");
    }
    s.done();
}

#[test]
fn hdr_stays_or_is_asked_about() {
    let s = set("hdr");
    let hlg = |name: &str, trc: &str| {
        let p = format!("testsrc2=s=640x360:r=25:d=4,format=yuv420p10le,setparams=color_primaries=bt2020:color_trc={trc}:colorspace=bt2020nc");
        ffmpeg(&["-f", "lavfi", "-i", &p, "-c:v", "libx265", "-x265-params", &format!("log-level=error:colorprim=bt2020:transfer={trc}:colormatrix=bt2020nc"), "-tag:v", "hvc1", &s.pics.join(name).to_string_lossy()]);
    };
    hlg("hlg.mp4", "arib-std-b67");
    hlg("pq.mp4", "smpte2084");
    clock(&s.pics, "day.mp4", "640x360", true, X264);
    s.scan();
    let what = "codec_name,profile,pix_fmt,color_space,color_transfer,color_primaries";
    for (name, trc) in [("hlg", "arib-std-b67"), ("pq", "smpte2084")] {
        let id = s.id(&format!("{name}.mp4"));
        let at = s.made(vec![part(id, 0.5, 2.5)], 0, false, Change { short: Some(240), ..Change::default() });
        assert_eq!(probe(&at, what), format!("hevc,Main 10,yuv420p10le,bt2020nc,{trc},bt2020"));
        let at = s.made(vec![part(id, 0.5, 2.5)], 0, false, Change { plain: true, ..Change::default() });
        assert_eq!(probe(&at, "pix_fmt,color_space,color_transfer,color_primaries"), "yuv420p,bt709,bt709,bt709");
    }
    // Half of a video can't be HDR.
    let both = vec![part(s.id("hlg.mp4"), 0.0, 2.0), part(s.id("day.mp4"), 0.0, 2.0)];
    let no = save(&s.lib, &Wish { parts: both.clone(), turn: 0, mute: false, replace: false, make: Some(Change::default()) }, &QUIET);
    assert_eq!(no.unwrap_err(), COLOURS);
    let at = s.made(both, 0, false, Change { plain: true, ..Change::default() });
    assert_eq!(probe(&at, "color_transfer"), "bt709");
    s.done();
}

/// Stopped, or Hizou ended, at any moment while it's being made: the old one is whole and nothing is left.
#[test]
fn stopped_or_killed_in_the_middle() {
    let s = set("stop");
    clock(&s.pics, "day.mp4", "640x360", true, X264);
    s.scan();
    let (day, was) = (s.id("day.mp4"), std::fs::read(s.pics.join("day.mp4")).unwrap());
    let wish = |replace| Wish { parts: vec![part(day, 1.5, 0.0)], turn: 0, mute: false, replace, make: Some(Change { speed: 0.5, ..Change::default() }) };
    for kill in [false, true] {
        for replace in [false, true] {
            for after in [1, 2, 3, 5] {
                let left = AtomicI32::new(after);
                let hit = AtomicBool::new(false);
                let say = |what: &str, _: [u64; 4]| {
                    if what == "Making the video" && left.fetch_sub(1, Ordering::SeqCst) == 1 {
                        hit.store(true, Ordering::SeqCst);
                        crate::safe::tests::power(kill);
                    }
                };
                let stop = || hit.load(Ordering::SeqCst);
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| save(&s.lib, &wish(replace), &Go { say: &say, stop: &stop })));
                if !hit.load(Ordering::SeqCst) {
                    // It was done before that.
                    assert!(!replace, "too quick to be stopped");
                    std::fs::remove_file(s.pics.join("day clip.mp4")).unwrap();
                    continue;
                }
                assert!(if kill { r.is_err() } else { r.unwrap().is_err_and(|e| e == vault::STOPPED) });
                crate::edit::tidy_up(&s.lib);
                assert!(std::fs::read(s.pics.join("day.mp4")).unwrap() == was && s.names() == ["day.mp4"], "{:?}", s.names());
            }
        }
    }
    // And in the place of the old one, when nothing stops it.
    assert_eq!(save(&s.lib, &wish(true), &QUIET).unwrap(), day);
    assert!(std::fs::read(s.pics.join("day.mp4")).unwrap() != was && (seen(&s.pics.join("day.mp4")).flashes.len() as i64 - 10).abs() <= 1);
    s.done();
}

/* ---------- what the review found ---------- */

/// Recorded TV can change its size part of the way through. The picture has to go on to the end, whole.
#[test]
fn a_video_that_changes_its_size() {
    let s = set("sizes");
    let ts = &["-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-g", "25", "-c:a", "aac", "-f", "mpegts"];
    let mut both = Vec::new();
    for (name, size, from) in [("a.ts", "640x360", "0"), ("b.ts", "480x480", "12.08")] {
        both.extend(std::fs::read(clock(&s.base, name, size, true, &[&ts[..], &["-output_ts_offset", from]].concat())).unwrap());
    }
    // One goes on from where the other ends.
    std::fs::write(s.pics.join("tv.ts"), both).unwrap();
    s.scan();
    let at = s.made(vec![part(s.id("tv.ts"), 0.0, 0.0)], 0, false, Change::default());
    let x = seen(&at);
    assert_eq!(probe(&at, "width,height"), "640,360");
    assert!(x.pictures > 560 && x.flashes.len() >= 23 && x.beeps.len() >= 22, "{x:?}");
    // The square one has bars beside it.
    assert!(red(colour(&at, 4.5, 0, 0)) && black(colour(&at, 18.5, 0, 0)), "{:?} {:?}", colour(&at, 4.5, 0, 0), colour(&at, 18.5, 0, 0));
    s.done();
}

/// The picture ends long before the sound, or the other way round: that's how the old one is, so it's no mistake.
#[test]
fn one_track_shorter_than_the_other() {
    let s = set("shorter");
    for (name, v, a) in [("sound.mp4", "4", "12"), ("picture.mp4", "12", "4")] {
        ffmpeg(&["-f", "lavfi", "-t", v, "-i", "testsrc2=s=320x240:r=25", "-f", "lavfi", "-t", a, "-i", "sine=f=440", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", &s.pics.join(name).to_string_lossy()]);
    }
    s.scan();
    for name in ["sound.mp4", "picture.mp4"] {
        let src = s.pics.join(name).to_string_lossy().into_owned();
        let (v, a) = (eye::last(&src, false, None, || false).unwrap(), eye::last(&src, true, None, || false).unwrap());
        let want = if name == "sound.mp4" { (4.0, 12.0) } else { (12.0, 4.0) };
        assert!((v - want.0).abs() < 0.3 && (a - want.1).abs() < 0.3, "{name} {v} {a}");
        let at = s.made(vec![part(s.id(name), 0.0, 0.0)], 0, false, Change { speed: 2.0, ..Change::default() });
        assert!((eye::facts(&at.to_string_lossy(), || false).unwrap().dur - 6.0).abs() < 0.3);
    }
    s.done();
}

/// What a faulty encoder could make: each of these has to be noticed.
#[test]
fn what_didnt_come_out_right_is_refused() {
    let s = set("wrong");
    let src = clock(&s.pics, "day.mp4", "640x360", true, &[X264, &["-vf", "format=yuv420p"]].concat());
    ffmpeg(&["-f", "lavfi", "-i", "testsrc2=s=640x360:r=25:d=12", "-i", &src.to_string_lossy(), "-map", "0:v", "-map", "1:a", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "copy", &s.pics.join("test.mp4").to_string_lossy()]);
    s.scan();
    let test = s.pics.join("test.mp4").to_string_lossy().into_owned();
    let plan = plan(&s.lib, &[part(s.id("test.mp4"), 0.0, 0.0)], 0, false, Change::default()).unwrap();
    let verdict = |args: &[&str]| {
        let at = s.base.join("made.mov");
        ffmpeg(&[&["-i", &test], args, &["-movflags", "+frag_keyframe+empty_moov", &at.to_string_lossy()]].concat());
        let mut l = Lent::new(Scratch::new(&s.base.join(format!("x{}", vault::hex(&vault::random::<4>().unwrap())))).unwrap());
        l.write_all(&std::fs::read(&at).unwrap()).unwrap();
        plan.right(&plan.pieces[0], &l)
    };
    let x264 = ["-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p"];
    let with = |more: &[&str]| verdict(&[&x264[..], more].concat());
    with(&["-crf", "30"]).unwrap();
    for (what, args) in [
        ("the picture stops", vec!["-vf", "trim=0:9"]),
        ("the sound stops", vec!["-af", "atrim=0:9"]),
        ("no sound", vec!["-an"]),
        ("the last two seconds are missing", vec!["-t", "10"]),
        ("colours swapped", vec!["-vf", "shuffleplanes=0:2:1"]),
        ("no colours", vec!["-vf", "hue=s=0"]),
        ("the colours lie elsewhere", vec!["-vf", "chromashift=cbh=120:cbv=60:crh=120:crv=60:edge=wrap"]),
        ("black", vec!["-vf", "drawbox=t=fill:c=black"]),
        ("green", vec!["-vf", "drawbox=t=fill:c=green"]),
        ("wrong in the middle", vec!["-vf", "hue=s=0:enable='between(t,5,7)'"]),
        ("wrong at the beginning", vec!["-vf", "hue=s=0:enable='lt(t,0.5)'"]),
        ("frozen", vec!["-vf", "loop=loop=-1:size=1:start=100,trim=0:12"]),
    ] {
        assert_eq!(with(&args).err().as_deref(), Some(BROKEN), "{what}");
    }
    // A dark film isn't the same as nothing at all.
    let (dark, none) = (vec![20u8; 300], vec![0u8; 300]);
    assert!(alike(&dark, &dark) && !alike(&dark, &none));
    drop(plan);
    s.done();
}

/// A recorded screen only has pictures where something moves. Cut while nothing does, that's no mistake.
#[test]
fn a_screen_that_stands_still() {
    let s = set("still");
    ffmpeg(&["-f", "lavfi", "-i", "testsrc2=s=640x360:r=25:d=20", "-f", "lavfi", "-t", "20", "-i", "sine=f=440", "-vf", "select='lt(t,6)+gt(t,14)'", "-fps_mode", "vfr", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", &s.pics.join("screen.mp4").to_string_lossy()]);
    s.scan();
    let id = s.id("screen.mp4");
    for (from, to) in [(0.0, 10.0), (2.0, 13.0), (8.0, 18.0)] {
        let at = s.made(vec![part(id, from, to)], 0, false, Change::default());
        assert!((eye::facts(&at.to_string_lossy(), || false).unwrap().dur - (to - from)).abs() < 0.3);
    }
    s.done();
}

#[test]
fn crumbs_are_left_out() {
    let s = set("crumbs");
    clock(&s.pics, "day.mp4", "640x360", true, X264);
    s.scan();
    let day = s.id("day.mp4");
    s.lib.db().execute_batch(&format!("insert into markers(item_id,title,at) select item_id,'one',5 from files where id={day};")).unwrap();
    let x = s.made(vec![part(day, 0.0, 0.02), part(day, 2.0, 0.0)], 0, false, Change::default());
    assert!(near(&seen(&x).flashes[..2], &[0.0, 1.0], 0.05));
    let m: f64 = s.lib.db().query_row("select m.at from markers m join files f on f.item_id=m.item_id where f.name='day clip.mp4'", [], |r| r.get(0)).unwrap();
    assert!((m - 3.0).abs() < 0.05, "{m}");
    assert!(save(&s.lib, &Wish { parts: vec![part(day, 0.0, 0.02)], turn: 0, mute: false, replace: false, make: Some(Change::default()) }, &QUIET).is_err());
    s.made(vec![part(day, 1.0, 1.15)], 0, false, Change::default());
    s.done();
}

#[test]
fn fine_colours_lines_and_the_first_sound() {
    let s = set("kinds");
    ffmpeg(&["-f", "lavfi", "-i", "testsrc2=s=640x360:r=25:d=3,format=yuv420p10le", "-c:v", "libx265", "-x265-params", "log-level=error", "-pix_fmt", "yuv420p10le", &s.pics.join("ten.mp4").to_string_lossy()]);
    ffmpeg(&["-f", "lavfi", "-i", "testsrc2=s=720x576:r=50:d=3,tinterlace=interleave_top,setsar=64/45", "-c:v", "mpeg2video", "-flags", "+ildct+ilme", "-q:v", "3", &s.pics.join("lines.mpg").to_string_lossy()]);
    // Two sounds: none at all in the first, and the second marked as the usual one.
    ffmpeg(&["-f", "lavfi", "-i", "testsrc2=s=320x240:r=25:d=4", "-f", "lavfi", "-t", "4", "-i", "anullsrc=cl=mono:r=48000", "-f", "lavfi", "-t", "4", "-i", "sine=f=440", "-map", "0", "-map", "1", "-map", "2", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-disposition:a:0", "0", "-disposition:a:1", "default", &s.pics.join("two.mkv").to_string_lossy()]);
    ffmpeg(&["-f", "lavfi", "-i", "testsrc2=s=720x576:r=25:d=3,setsar=64/45", "-c:v", "libx264", "-pix_fmt", "yuv420p", &s.pics.join("wide.mkv").to_string_lossy()]);
    s.scan();
    let all = |name: &str| vec![part(s.id(name), 0.0, 0.0)];
    let ten = s.made(all("ten.mp4"), 0, false, Change::default());
    // Apple's players want it called that.
    assert_eq!(probe(&ten, "codec_name,pix_fmt,codec_tag_string"), "hevc,hvc1,yuv420p10le");
    let plain = s.made(all("ten.mp4"), 0, false, Change { plain: true, ..Change::default() });
    assert_eq!(probe(&plain, "pix_fmt"), "yuv420p");
    let f = look(&s.lib, s.id("lines.mpg")).unwrap();
    assert!(f.lines && f.w == 1024, "{f:?}");
    assert!(!look(&s.lib, s.id("ten.mp4")).unwrap().lines);
    let comb = |p: &Path| -> f64 {
        let said = ffmpeg(&["-i", &p.to_string_lossy(), "-vf", "idet", "-f", "null", "-"]);
        let l = said.lines().rfind(|l| l.contains("Multi frame")).unwrap().to_string();
        let n = |k: &str| l.split(k).nth(1).unwrap().split_whitespace().next().unwrap().parse::<f64>().unwrap();
        (n("TFF:") + n("BFF:")) / (n("TFF:") + n("BFF:") + n("Progressive:")).max(1.0)
    };
    assert!(comb(&s.pics.join("lines.mpg")) > 0.8);
    let at = s.made(all("lines.mpg"), 0, false, Change::default());
    assert!(comb(&at) < 0.1, "{}", comb(&at));
    let at = s.made(all("two.mkv"), 0, false, Change::default());
    let said = ffmpeg(&["-i", &at.to_string_lossy(), "-vn", "-af", "volumedetect", "-f", "null", "-"]);
    assert!(said.split("max_volume: ").nth(1).unwrap().split(' ').next().unwrap().parse::<f64>().unwrap() < -60.0);
    let info = crate::cut::Video::file(&s.pics.join("wide.mkv")).unwrap().info;
    assert_eq!((info.w, info.wide, info.h), (720, 1024, 576));
    s.done();
}
