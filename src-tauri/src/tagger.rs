//! Tags new files in the background, once it's been switched on.
//!
//! The models (1 GB) come from Hizou's GitHub page the first time. After that everything happens on
//! this PC. The work is done by a second process (ai.rs), and it waits while a video is open in Hizou
//! or something else, such as a game, is fullscreen.

use crate::ai::{Answer, Job};
use crate::db::{err, Lib, VIDEO};
use crate::{media, player, tags};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

const FROM: &str = "https://github.com/invictus-1/Hizou/releases/download/models-1";
const MODELS: [(&str, u64, &str); 3] = [
    ("kind.onnx", 16_821_153, "c02d68cc7f56dbcbcd4f41a10df190385c1f963f22c4eefb8d162869800ed3b0"),
    ("real.onnx", 366_116_154, "f85b7130e6e549b5b0822537007b7482e8c4c8e754c8d9a5bee08e27050e1097"),
    ("art.onnx", 630_483_302, "e30d2fe5e8e2a635f0ca8d5829bb4ccbe471d3ac6ffb6fad5621519699566454"),
];
/// Files handed over at a time, enough to keep every reader in the other process busy.
pub const AHEAD: usize = 96;

static RUNNING: AtomicBool = AtomicBool::new(false);
static NOW: Mutex<Now> = Mutex::new(Now { phase: "", done: 0, total: 0, error: None });

#[derive(Serialize, Clone)]
struct Now {
    /// "" (nothing going on), "downloading", "tagging" or "waiting"
    phase: &'static str,
    done: u64,
    total: u64,
    error: Option<String>,
}

#[derive(Serialize)]
pub struct Status {
    on: bool,
    ready: bool,
    /// Files not tagged yet.
    left: i64,
    /// Tags still there from Stash.
    stash: i64,
    now: Now,
}

const LEFT: &str = "from items i join files f on f.item_id=i.id and f.main=1 join folders d on d.id=f.folder_id join roots r on r.id=d.root_id
  where f.missing=0 and f.original=1 and (r.videos or r.images) and (i.kind=1 or f.dur>0) and (not exists(select 1 from auto.found a where a.item_id=i.id) or exists(select 1 from auto.redo a where a.item_id=i.id))";

fn now() -> std::sync::MutexGuard<'static, Now> {
    NOW.lock().unwrap_or_else(|e| e.into_inner())
}

fn show(app: &AppHandle, phase: &'static str, done: u64, total: u64, error: Option<String>) {
    let mut n = now();
    *n = Now { phase, done, total, error };
    let _ = app.emit("tagger", &*n);
}

fn on(lib: &Lib) -> bool {
    !media::STOP.load(Ordering::Relaxed) && lib.meta("tagger").as_deref() == Some("on")
}

fn models(lib: &Lib) -> PathBuf {
    lib.dir.join("models")
}

fn ready(lib: &Lib) -> bool {
    // Each was checked against its hash when it was downloaded, so the size is enough from then on.
    MODELS.iter().all(|(name, size, _)| models(lib).join(name).metadata().is_ok_and(|m| m.len() == *size))
}

#[tauri::command(async)]
pub fn tagger_status(app: AppHandle) -> Status {
    let lib = app.state::<Lib>();
    let (left, stash) = {
        let db = lib.db();
        (db.query_row(&format!("select count(*) {LEFT}"), [], |r| r.get(0)).unwrap_or(0), tags::from_stash(&db))
    };
    let now = now().clone();
    Status { on: on(&lib), ready: ready(&lib), left, stash, now }
}

#[tauri::command(async)]
pub fn set_tagger(app: AppHandle, on: bool) -> Result<(), String> {
    app.state::<Lib>().set_meta("tagger", on.then_some("on"))?;
    start(&app);
    Ok(())
}

/// Starts tagging if it's switched on and isn't running yet.
pub fn start(app: &AppHandle) {
    if !on(&app.state::<Lib>()) || RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let mut tagged = 0;
        let result = download(&app).and_then(|_| run(&app, &mut tagged));
        RUNNING.store(false, Ordering::SeqCst);
        if result.is_err() {
            crate::problems::note(crate::problem_list::Problem::Tagger, crate::problems::Detail::None);
        }
        show(&app, "", 0, 0, result.err());
        if tagged > 0 {
            let _ = app.emit("tags", ());
        }
    });
}

/* ---------- the models ---------- */

fn download(app: &AppHandle) -> Result<(), String> {
    let lib = app.state::<Lib>();
    if ready(&lib) {
        return Ok(());
    }
    let dir = models(&lib);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let total = MODELS.iter().map(|m| m.1).sum();
    let mut before = 0;
    for (name, size, sha) in MODELS {
        let to = dir.join(name);
        if !to.metadata().is_ok_and(|m| m.len() == size) {
            let part = dir.join(format!("{name}.partial"));
            fetch(&lib, &format!("{FROM}/{name}"), &part, size, &|done| show(app, "downloading", before + done, total, None))?;
            if !on(&lib) {
                return Ok(());
            }
            let mut hash = Sha256::new();
            std::io::copy(&mut fs::File::open(&part).map_err(|e| e.to_string())?, &mut hash).map_err(|e| e.to_string())?;
            if hash.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>() != sha {
                let _ = fs::remove_file(&part);
                return Err("The tagger didn't download properly. Try again.".into());
            }
            fs::rename(part, to).map_err(|e| e.to_string())?;
        }
        before += size;
    }
    Ok(())
}

/// Carries on where an interrupted download stopped. Returns early if the tagger is switched off.
fn fetch(lib: &Lib, url: &str, to: &Path, size: u64, progress: &dyn Fn(u64)) -> Result<(), String> {
    let cut = || "The tagger download was cut off. Try again and it carries on from there.".to_string();
    let mut have = to.metadata().map_or(0, |m| m.len());
    progress(have);
    if have >= size {
        return Ok(());
    }
    let resp = crate::update::agent().get(url).set("Range", &format!("bytes={have}-")).call().map_err(|_| "Couldn't download the tagger. Check your internet connection.".to_string())?;
    if resp.status() != 206 {
        have = 0;
    }
    let mut open = fs::OpenOptions::new();
    let open = if have > 0 { open.append(true) } else { open.write(true).create(true).truncate(true) };
    let mut file = open.open(to).map_err(|e| format!("Couldn't save the tagger: {e}"))?;
    let mut from = resp.into_reader().take(size - have);
    let mut buf = vec![0; 1 << 18];
    let mut last = Instant::now();
    while have < size {
        let n = from.read(&mut buf).map_err(|_| cut())?;
        if n == 0 {
            return Err(cut());
        }
        file.write_all(&buf[..n]).map_err(|e| format!("Couldn't save the tagger: {e}"))?;
        have += n as u64;
        if last.elapsed() > Duration::from_millis(250) {
            last = Instant::now();
            progress(have);
            if !on(lib) {
                return Ok(());
            }
        }
    }
    Ok(())
}

/* ---------- the work ---------- */

struct Worker {
    child: Child,
    input: ChildStdin,
    answers: Receiver<String>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Worker {
    fn start(lib: &Lib) -> Result<Worker, String> {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        const BELOW_NORMAL: u32 = 0x4000;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let here = exe.parent().ok_or("Hizou's folder is missing.")?;
        // While developing, the runtime is in vendor/ort.
        let dev = exe.ancestors().nth(4).map(|d| d.join("vendor").join("ort"));
        let dev = dev.filter(|d| std::env::var_os("HIZOU_DATA").is_some() && !here.join("onnxruntime.dll").is_file() && d.is_dir());
        let mut child = Command::new(&exe)
            .arg("--tagger")
            .arg(models(lib))
            .arg(dev.as_deref().unwrap_or(here))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(NO_WINDOW | BELOW_NORMAL)
            .spawn()
            .map_err(|e| format!("Couldn't start the tagger: {e}"))?;
        let (input, output) = (child.stdin.take().ok_or("no input")?, child.stdout.take().ok_or("no output")?);
        let (send, answers) = channel();
        std::thread::spawn(move || BufReader::new(output).lines().map_while(Result::ok).try_for_each(|l| send.send(l)));
        Ok(Worker { child, input, answers })
    }
}

/// A game or film has the screen, or a video is open in Hizou.
fn busy_elsewhere(app: &AppHandle) -> bool {
    use windows_sys::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN};
    let mut s = 0;
    let full = unsafe { SHQueryUserNotificationState(&mut s) } == 0 && [QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN, QUNS_PRESENTATION_MODE].contains(&s);
    full || player::get(app).is_some_and(|p| p.playing())
}

fn jobs(lib: &Lib) -> Result<Vec<Job>, String> {
    // Without ffmpeg there's no way to look inside a video; they wait until it's installed.
    let videos = media::tool("ffmpeg").is_some();
    let db = lib.db();
    let mut st = db.prepare(&format!("select i.id,d.path,f.name,i.kind,f.dur {LEFT} and (i.kind=1 or ?1) order by i.kind desc, f.added desc, f.id desc")).map_err(err)?;
    let rows = st
        .query_map([videos], |r| {
            let dir: String = r.get(1)?;
            let kind: i64 = r.get(3)?;
            Ok(Job { item: r.get(0)?, path: Path::new(&dir).join(r.get::<_, String>(2)?), dur: if kind == VIDEO { r.get(4)? } else { None } })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// Goes through everything that isn't tagged yet, and counts up `tagged`.
fn run(app: &AppHandle, tagged: &mut u64) -> Result<(), String> {
    let lib = app.state::<Lib>();
    let mut crashes = 0;
    let mut tries: HashMap<i64, u32> = HashMap::new();
    // Couldn't be reached this time (a drive that isn't connected).
    let mut skip: HashSet<i64> = HashSet::new();
    'again: while on(&lib) {
        let todo: Vec<Job> = jobs(&lib)?.into_iter().filter(|j| !skip.contains(&j.item)).collect();
        if todo.is_empty() {
            return Ok(());
        }
        let total = todo.len() as u64;
        show(app, "tagging", 0, total, None);
        let mut next = todo.into_iter();
        let mut out: HashMap<i64, Job> = HashMap::new();
        let mut got: Vec<(Answer, Option<f64>)> = Vec::new();
        let (mut done, mut saved, mut told) = (0, Instant::now(), Instant::now());
        let mut worker = Worker::start(&lib)?;
        let mut ready = false;
        let mut wait = false;
        loop {
            while ready && !wait && out.len() < AHEAD {
                let Some(job) = next.next() else { break };
                let line = serde_json::to_string(&job).map_err(|e| e.to_string())?;
                out.insert(job.item, job);
                if writeln!(worker.input, "{line}").is_err() {
                    break; // it has crashed, which is noticed below
                }
            }
            let mut gone = false;
            match worker.answers.recv_timeout(Duration::from_millis(500)) {
                Ok(line) if !ready => ready = line.contains("ready"),
                Ok(line) => {
                    if let Some((a, job)) = serde_json::from_str::<Answer>(&line).ok().and_then(|a| out.remove(&a.item).map(|j| (a, j))) {
                        done += 1;
                        if a.error.is_some() && !job.path.is_file() {
                            skip.insert(a.item);
                        } else {
                            *tagged += 1;
                            got.push((a, job.dur));
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => gone = true,
            }
            let finished = ready && out.is_empty() && next.len() == 0;
            let tick = told.elapsed() > Duration::from_millis(500);
            let go = !tick || on(&lib);
            if !got.is_empty() && (got.len() >= 200 || saved.elapsed() > Duration::from_secs(3) || finished || gone || !go) {
                tags::save(&lib, &got)?;
                got.clear();
                saved = Instant::now();
            }
            if finished {
                continue 'again; // for anything added in the meantime
            }
            if !go {
                return Ok(());
            }
            if tick {
                told = Instant::now();
                wait = busy_elsewhere(app);
                show(app, if wait { "waiting" } else { "tagging" }, done, total, None);
            }
            if gone {
                crashes += 1;
                if !ready || crashes > 5 {
                    return Err("The tagger stopped working. Updating your graphics driver may help.".into());
                }
                // Whatever it was busy with gets one more chance, then counts as done.
                let bad: Vec<_> = out
                    .keys()
                    .filter(|i| {
                        let t = tries.entry(**i).or_default();
                        *t += 1;
                        *t > 1
                    })
                    .map(|i| (Answer { item: *i, real: false, tags: vec![], error: Some("crashed".into()) }, None))
                    .collect();
                tags::save(&lib, &bad)?;
                continue 'again;
            }
        }
    }
    Ok(())
}
