//! The part of the tagger that runs the models, in a process of its own (`Hizou.exe --tagger`).
//! A crash in a graphics driver then can't take Hizou down with it, and the graphics memory is
//! free again as soon as the work is done.
//!
//! It reads one job per line and answers each with one line. A small model first decides whether a
//! picture is drawn or real: drawn ones go to WD EVA02 (a booru tagger), real ones to JoyTag, which
//! was also trained on photos. Both run on the graphics card through DirectML, so any make works.

use crate::media;
use image::{imageops, imageops::FilterType, DynamicImage, Rgb, RgbImage};
use ort::{environment::Environment, ep, session::Session, value::Tensor};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex};

const SIZE: u32 = 448;
const KIND_SIZE: u32 = 384;
/// Pictures go through the models this many at a time. One fixed size, because DirectML prepares
/// itself again for every new one.
const BATCH: usize = 8;
/// Pictures collected before sorting them into drawn and real, so batches are mostly full.
const GATHER: usize = 48;
/// Moments looked at in a video.
const MOMENTS: usize = 16;

/// How sure a model has to be: what each one's maker suggests, and more before naming a character.
const ART: f32 = 0.35;
const REAL: f32 = 0.5;
const SURE: f32 = 0.75;

pub const GENERAL: i64 = 0;
pub const CHARACTER: i64 = 1;

/// Never added by the tagger.
const SKIP: &[&str] = &["loli", "shota", "onee-shota", "onee-loli", "onii-shota", "oppai_loli", "lolidom", "kono_lolicon_domome"];

#[derive(Serialize, Deserialize, Debug)]
pub struct Job {
    pub item: i64,
    pub path: PathBuf,
    /// Seconds; none for images.
    pub dur: Option<f64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Tag {
    pub name: String,
    pub kind: i64,
    pub score: f32,
    /// Where in a video it shows best.
    pub at: Option<f64>,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Answer {
    pub item: i64,
    pub real: bool,
    pub tags: Vec<Tag>,
    pub error: Option<String>,
}

/// One picture, ready for the models.
struct Shot {
    at: Option<f64>,
    square: RgbImage,
    small: RgbImage,
}

/// Transparent parts count as white, like on the pages these models learned from.
fn flat(img: DynamicImage) -> RgbImage {
    if !img.color().has_alpha() {
        return img.to_rgb8();
    }
    let img = img.to_rgba8();
    RgbImage::from_fn(img.width(), img.height(), |x, y| {
        let [r, g, b, a] = img.get_pixel(x, y).0.map(|v| v as u32);
        Rgb([r, g, b].map(|v| ((v * a + 255 * (255 - a)) / 255) as u8))
    })
}

fn shot(img: DynamicImage, at: Option<f64>) -> Shot {
    // A quick step down first: the careful resize is slow on big art.
    let most = img.width().max(img.height());
    let img = if most > SIZE * 4 { img.thumbnail(SIZE * 2, SIZE * 2) } else { img };
    let img = flat(img);
    let (w, h) = img.dimensions();
    let k = SIZE as f32 / w.max(h) as f32;
    let (nw, nh) = (((w as f32 * k).round() as u32).clamp(1, SIZE), ((h as f32 * k).round() as u32).clamp(1, SIZE));
    let mut square = RgbImage::from_pixel(SIZE, SIZE, Rgb([255; 3]));
    imageops::replace(&mut square, &imageops::resize(&img, nw, nh, FilterType::CatmullRom), ((SIZE - nw) / 2) as i64, ((SIZE - nh) / 2) as i64);
    Shot { at, square, small: imageops::resize(&img, KIND_SIZE, KIND_SIZE, FilterType::Triangle) }
}

fn look(job: &Job, ffmpeg: Option<&Path>) -> Result<Vec<Shot>, String> {
    let Some(dur) = job.dur else {
        let img = media::load(&job.path).or_else(|e| ffmpeg.and_then(|f| media::frame(f, &job.path, 0.0, 1600)).ok_or(e))?;
        return Ok(vec![shot(img, None)]);
    };
    let ffmpeg = ffmpeg.ok_or("ffmpeg isn't installed")?;
    let n = if dur < 4.0 { 1 } else { MOMENTS };
    let shots: Vec<Shot> = (0..n)
        .filter_map(|i| {
            let at = dur * (i as f64 + 0.5) / n as f64;
            media::frame(ffmpeg, &job.path, at, 896).map(|f| shot(f, Some(at)))
        })
        .collect();
    if shots.is_empty() {
        return Err("no picture could be read".into());
    }
    Ok(shots)
}

struct Model {
    session: Session,
    labels: Vec<(i64, &'static str)>,
}

impl Model {
    fn open(env: &Environment, file: &Path, labels: &'static str) -> Result<Model, String> {
        let text = |e: ort::Error| e.to_string();
        let build = |gpu: bool| -> Result<Session, String> {
            let mut b = Session::builder(env).map_err(text)?;
            if gpu {
                // Both are what DirectML asks for.
                b = b.with_memory_pattern(false).map_err(|e| e.to_string())?.with_parallel_execution(false).map_err(|e| e.to_string())?;
                b = b.with_execution_providers([ep::DirectML::default().build().error_on_failure()]).map_err(|e| e.to_string())?;
            }
            b.commit_from_file(file).map_err(text)
        };
        let session = build(true).or_else(|_| build(false))?;
        let labels = labels.lines().map(|l| (match &l[..1] { "c" => CHARACTER, "r" => -1, _ => GENERAL }, &l[1..])).collect();
        Ok(Model { session, labels })
    }

    /// Scores for each picture. `fill` writes one picture into its part of the input.
    fn run(&mut self, shots: &[&Shot], shape: [usize; 4], fill: impl Fn(&Shot, &mut [f32])) -> Result<Vec<Vec<f32>>, String> {
        let each: usize = shape[1..].iter().product();
        let mut out = Vec::new();
        for part in shots.chunks(shape[0]) {
            let mut data = vec![0f32; each * shape[0]];
            for (s, to) in part.iter().zip(data.chunks_mut(each)) {
                fill(s, to);
            }
            let input = Tensor::from_array((shape, data)).map_err(|e| e.to_string())?;
            let got = self.session.run(ort::inputs![input]).map_err(|e| e.to_string())?;
            let (_, scores) = got[0].try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
            let n = scores.len() / shape[0];
            out.extend(scores.chunks(n).take(part.len()).map(<[f32]>::to_vec));
        }
        Ok(out)
    }
}

/// Colours one after another (all red, all green, all blue), as `(v - mean) / std`.
fn planes(img: &RgbImage, to: &mut [f32], mean: [f32; 3], std: [f32; 3]) {
    let n = to.len() / 3;
    for (i, p) in img.pixels().enumerate() {
        for c in 0..3 {
            to[c * n + i] = (p[c] as f32 / 255.0 - mean[c]) / std[c];
        }
    }
}

/// What one set of scores says, for a picture or a whole video.
fn pick(shots: &[(Option<f64>, Vec<f32>)], labels: &[(i64, &'static str)], bar: impl Fn(i64) -> f32) -> Vec<Tag> {
    // In a video a tag has to show up more than once, so one odd frame doesn't name it.
    let need = if shots.len() >= 6 { 2 } else { 1 };
    let mut tags = Vec::new();
    for (i, (kind, name)) in labels.iter().enumerate() {
        if *kind < 0 || SKIP.contains(name) {
            continue;
        }
        let bar = bar(*kind);
        let mut seen: Vec<(f32, Option<f64>)> = shots.iter().filter(|s| s.1[i] >= bar).map(|s| (s.1[i], s.0)).collect();
        if seen.len() < need {
            continue;
        }
        seen.sort_by(|a, b| b.0.total_cmp(&a.0));
        // For videos, something that's there the whole time ranks above a passing moment.
        let score = if shots.len() == 1 { seen[0].0 } else { seen.iter().map(|s| s.0).sum::<f32>() / shots.len() as f32 };
        tags.push(Tag { name: tidy(name), kind: *kind, score, at: seen[0].1 });
    }
    tags.sort_by(|a, b| b.score.total_cmp(&a.score));
    tags
}

/// `blue_hair` reads better as "blue hair". Faces like `>_<` stay as they are.
fn tidy(name: &str) -> String {
    if name.chars().filter(|c| c.is_alphabetic()).count() < 3 {
        name.into()
    } else {
        name.replace('_', " ")
    }
}

struct Models {
    kind: Model,
    art: Model,
    real: Model,
}

impl Models {
    fn open(env: &Environment, dir: &Path) -> Result<Models, String> {
        Ok(Models {
            kind: Model::open(env, &dir.join("kind.onnx"), "")?,
            art: Model::open(env, &dir.join("art.onnx"), include_str!("../tags/art.txt"))?,
            real: Model::open(env, &dir.join("real.onnx"), include_str!("../tags/real.txt"))?,
        })
    }

    fn tag(&mut self, jobs: Vec<(i64, Vec<Shot>)>) -> Result<Vec<Answer>, String> {
        let all: Vec<&Shot> = jobs.iter().flat_map(|j| &j.1).collect();
        let kinds = self.kind.run(&all, [BATCH, 3, KIND_SIZE as usize, KIND_SIZE as usize], |s, to| planes(&s.small, to, [0.5; 3], [0.5; 3]))?;
        let mut kinds = kinds.iter();
        // A video is one or the other as a whole.
        let real: Vec<bool> = jobs.iter().map(|j| kinds.by_ref().take(j.1.len()).map(|k| k[1] - k[0]).sum::<f32>() > 0.0).collect();
        let of = |want: bool| -> Vec<&Shot> { jobs.iter().zip(&real).filter(|(_, r)| **r == want).flat_map(|(j, _)| &j.1).collect() };
        let side = SIZE as usize;
        let mut art = self
            .art
            .run(&of(false), [BATCH, side, side, 3], |s, to| {
                for (p, to) in s.square.pixels().zip(to.chunks_mut(3)) {
                    to.copy_from_slice(&[p[2] as f32, p[1] as f32, p[0] as f32]); // blue first, 0 to 255
                }
            })?
            .into_iter();
        let mut photo = self
            .real
            .run(&of(true), [BATCH, 3, side, side], |s, to| planes(&s.square, to, [0.481_454_66, 0.457_827_5, 0.408_210_73], [0.268_629_54, 0.261_302_6, 0.275_777_1]))?
            .into_iter()
            .map(|v| v.into_iter().map(|x| 1.0 / (1.0 + (-x).exp())).collect::<Vec<f32>>());
        Ok(jobs
            .iter()
            .zip(&real)
            .map(|((item, shots), real)| {
                let scores: Vec<_> = shots.iter().filter_map(|s| Some((s.at, if *real { photo.next()? } else { art.next()? }))).collect();
                let tags = if *real { pick(&scores, &self.real.labels, |_| REAL) } else { pick(&scores, &self.art.labels, |k| if k == CHARACTER { SURE } else { ART }) };
                Answer { item: *item, real: *real, tags, error: None }
            })
            .collect())
    }
}

/// Windows ships an old onnxruntime.dll and DirectML.dll of its own, so both are loaded by full path.
fn load_runtime(dir: &Path) -> Result<Environment, String> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = dir.join("DirectML.dll").as_os_str().encode_wide().chain([0]).collect();
    unsafe { windows_sys::Win32::System::LibraryLoader::LoadLibraryW(wide.as_ptr()) };
    ort::init_from(dir.join("onnxruntime.dll")).map_err(|e| e.to_string())?.with_telemetry(false).build().map_err(|e| e.to_string())
}

/// `Hizou.exe --tagger <models folder> <runtime folder>`. Ends when its input does.
pub fn worker(models: &Path, runtime: &Path) -> Result<(), String> {
    let (jobs, waiting) = sync_channel::<Job>(crate::tagger::AHEAD);
    // First, so closing Hizou is noticed while the models load too.
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Some(job) = line.ok().and_then(|l| serde_json::from_str(&l).ok()) else { break };
            if jobs.send(job).is_err() {
                break;
            }
        }
        // Hizou closed or is done: stop right away, so an update isn't kept waiting.
        std::process::exit(0);
    });
    let env = load_runtime(runtime)?;
    let mut models = Models::open(&env, models)?;
    say(&serde_json::json!({ "ready": true }));
    let ffmpeg = media::tool("ffmpeg");
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get() / 2).clamp(2, 10);
    let (seen, looks) = sync_channel(GATHER);
    let waiting = Arc::new(Mutex::new(waiting));
    for _ in 0..threads {
        let (waiting, seen, ffmpeg) = (waiting.clone(), seen.clone(), ffmpeg.clone());
        std::thread::spawn(move || loop {
            let Ok(job) = waiting.lock().unwrap_or_else(|e| e.into_inner()).recv() else { return };
            // A broken file can make a decoder panic; that only costs this file.
            let shots = std::panic::catch_unwind(|| look(&job, ffmpeg.as_deref())).unwrap_or_else(|_| Err("the file is damaged".into()));
            if seen.send((job.item, shots)).is_err() {
                return;
            }
        });
    }
    drop(seen);
    while let Ok(first) = looks.recv() {
        let mut batch = Vec::new();
        let mut next = Some(first);
        let mut n = 0;
        while let Some((item, shots)) = next {
            match shots {
                Ok(s) => {
                    n += s.len();
                    batch.push((item, s));
                }
                Err(e) => say(&Answer { item, real: false, tags: vec![], error: Some(e) }),
            }
            next = if n < GATHER { looks.try_recv().ok().or_else(|| looks.recv_timeout(std::time::Duration::from_millis(30)).ok()) } else { None };
        }
        if !batch.is_empty() {
            for a in models.tag(batch)? {
                say(&a);
            }
        }
    }
    Ok(())
}

fn say(v: &impl Serialize) {
    let mut out = std::io::stdout().lock();
    let _ = serde_json::to_writer(&mut out, v);
    let _ = out.write_all(b"\n");
    let _ = out.flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn videos_need_a_tag_more_than_once() {
        let labels = [(GENERAL, "blue_sky"), (GENERAL, "one_frame"), (CHARACTER, "someone_(show)"), (GENERAL, "loli"), (-1, "general"), (GENERAL, ">_<")];
        let shots: Vec<_> = (0..8).map(|i| (Some(i as f64), vec![if i == 3 { 0.99 } else { 0.9 }, if i == 5 { 0.9 } else { 0.0 }, 0.5, 0.9, 0.9, 0.9])).collect();
        let tags = pick(&shots, &labels, |k| if k == CHARACTER { 0.75 } else { 0.35 });
        assert_eq!(tags[0].name, "blue sky");
        assert_eq!(tags[0].at, Some(3.0));
        assert!(tags[1].name == ">_<" && tags.len() == 2, "{tags:?}");
    }
}
