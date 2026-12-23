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
    // Cheap availability check for the page. Check all digests before use.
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

fn verified(path: &Path, size: u64, expected: &str) -> Result<fs::File, String> {
    let fail = || "The tagger file is missing, linked or changed. Check the models folder before trying again.".to_string();
    let mut file = crate::update::hold(path, false).map_err(|_| fail())?;
    if file.metadata().map_err(|_| fail())?.len() != size { return Err(fail()); }
    let mut hash = Sha256::new();
    if std::io::copy(&mut file, &mut hash).map_err(|_| fail())? != size || format!("{:x}", hash.finalize()) != expected {
        return Err(fail());
    }
    Ok(file)
}

/// A model that isn't the right one, though its size is, can't be repaired: it goes, and is fetched again. False if
/// it can't be taken away. (Never a link, and never another size: that would be somebody's own file.)
fn give_up(path: &Path, size: u64) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && !m.is_symlink() && m.len() == size) && fs::remove_file(path).is_ok()
}

/// All models of the right size are there: is each the right one? A damaged one is taken away.
fn sound(dir: &Path, models: &[(&str, u64, &str)]) -> Result<bool, String> {
    let mut good = true;
    for (name, size, sha) in models {
        let path = dir.join(name);
        // Only a file that could be read to its end and is another one. A linked or locked one isn't damaged.
        if let Ok(mut f) = crate::update::hold(&path, false) {
            let mut hash = Sha256::new();
            if std::io::copy(&mut f, &mut hash).is_ok_and(|n| n == *size) && format!("{:x}", hash.finalize()) != *sha {
                drop(f);
                if !give_up(&path, *size) {
                    return Err(format!("The tagger file {name} is damaged and couldn't be replaced. Close other programs that use Hizou's models folder, then switch tagging on again."));
                }
                good = false;
            }
        }
    }
    Ok(good)
}

/// The attempts of a model that is complete. Each can be as big as the model.
fn clear_parts(dir: &Path, name: &str) {
    let stem = format!("{name}.partial");
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let leaf = e.file_name();
        let Some(tail) = leaf.to_str().and_then(|s| s.strip_prefix(&stem)) else { continue };
        let ours = tail.is_empty() || tail.strip_prefix('-').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if ours && e.file_type().is_ok_and(|t| t.is_file()) {
            let _ = fs::remove_file(e.path());
        }
    }
}

#[test]
fn a_damaged_model_and_old_attempts_go_and_nothing_else() {
    let dir = std::env::temp_dir().join(format!("models-{}-{}", std::process::id(), crate::db::now()));
    fs::create_dir(&dir).unwrap();
    let hash = |b: &[u8]| format!("{:x}", Sha256::digest(b));
    let (a, b) = (hash(b"abcdef"), hash(b"ghijkl"));
    let models = [("a.onnx", 6, a.as_str()), ("b.onnx", 6, b.as_str())];
    let put = |n: &str, d: &str| fs::write(dir.join(n), d).unwrap();
    let has = |n: &str| dir.join(n).exists();
    (put("a.onnx", "abcdef"), put("b.onnx", "ghijkl"));
    assert_eq!(sound(&dir, &models), Ok(true));
    put("b.onnx", "ghijkX");
    assert_eq!(sound(&dir, &models), Ok(false));
    assert!(has("a.onnx") && !has("b.onnx"), "only the damaged one goes");
    put("b.onnx", "somebody's own");
    assert_eq!(sound(&dir, &models), Ok(true));
    assert!(has("b.onnx"), "another size is another file");
    for n in ["a.onnx.partial", "a.onnx.partial-1", "a.onnx.partial-12", "a.onnx.partial-x", "a.onnx.partial-", "b.onnx.partial"] {
        put(n, "abc");
    }
    clear_parts(&dir, "a.onnx");
    assert!(has("a.onnx") && !has("a.onnx.partial") && !has("a.onnx.partial-1") && !has("a.onnx.partial-12"));
    assert!(has("a.onnx.partial-x") && has("a.onnx.partial-") && has("b.onnx.partial"));
    fs::remove_dir_all(&dir).unwrap();
}

// The previous attempt is input only, even when the server ignores a Range
// request. Number new attempts separately and stop on name collisions.
fn resume(dir: &Path, name: &str, size: u64) -> std::io::Result<(PathBuf, Option<fs::File>, u64)> {
    let stem = format!("{name}.partial");
    let mut last = None;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let leaf = entry.file_name();
        let Some(tail) = leaf.to_str().and_then(|s| s.strip_prefix(&stem)) else { continue };
        let n = if tail.is_empty() { 0 } else {
            let Some(i) = tail.strip_prefix('-').and_then(|t| t.parse::<u64>().ok()) else { continue };
            if tail != format!("-{i}") { continue; }
            i
        };
        if last.as_ref().is_none_or(|&(number, _)| n > number) { last = Some((n, entry.path())); }
    }
    let Some((n, path)) = last else { return Ok((dir.join(stem), None, 0)) };
    let next = n.checked_add(1).ok_or(std::io::ErrorKind::InvalidData)?;
    let prior = crate::update::hold(&path, false)?;
    let len = prior.metadata()?.len();
    // A full attempt still here may have failed its digest. Start over once.
    let have = if len < size { len } else { 0 };
    Ok((dir.join(format!("{stem}-{next}")), Some(prior), have))
}

fn begin_part(to: &Path, prior: Option<fs::File>, have: u64) -> std::io::Result<fs::File> {
    let mut file = fs::File::create_new(to)?;
    if have > 0 {
        let old = prior.ok_or(std::io::ErrorKind::InvalidData)?;
        if std::io::copy(&mut old.take(have), &mut file)? != have { return Err(std::io::ErrorKind::UnexpectedEof.into()); }
    }
    Ok(file)
}

fn publish_part(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let (from, to) = (wide(from), wide(to));
    // SAFETY: the two paths are live and NUL terminated. MoveFileW never replaces a file.
    if unsafe { windows_sys::Win32::Storage::FileSystem::MoveFileW(from.as_ptr(), to.as_ptr()) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[test]
fn previous_prefix_and_existing_target_survive() {
    let dir = std::env::temp_dir().join(format!("prefix-{}-{}", std::process::id(), crate::db::now()));
    fs::create_dir(&dir).unwrap();
    let (first, old, have) = resume(&dir, "sample", 6).unwrap();
    begin_part(&first, old, have).unwrap().write_all(b"abc").unwrap();
    let (next, old, have) = resume(&dir, "sample", 6).unwrap();
    assert_eq!(have, 3);
    begin_part(&next, old, have).unwrap().write_all(b"def").unwrap();
    assert_eq!(fs::read(&first).unwrap(), b"abc");
    assert_eq!(fs::read(&next).unwrap(), b"abcdef");
    assert!(begin_part(&next, None, 0).is_err());
    assert_eq!(resume(&dir, "sample", 6).unwrap().2, 0);
    let hash = |b: &[u8]| format!("{:x}", Sha256::digest(b));
    assert!(verified(&next, 6, &hash(b"abcdeg")).is_err());
    let _input = verified(&next, 6, &hash(b"abcdef")).unwrap();
    assert!(fs::File::options().append(true).open(&next).is_err());
}

fn download(app: &AppHandle) -> Result<(), String> {
    let lib = app.state::<Lib>();
    let dir = models(&lib);
    if ready(&lib) {
        MODELS.iter().for_each(|m| clear_parts(&dir, m.0));
        return Ok(());
    }
    let mut guards = crate::update::folders(&lib.dir).map_err(|_| crate::update::LINKED.to_string())?;
    if !dir.exists() { fs::create_dir(&dir).map_err(|e| e.to_string())?; }
    guards.push(crate::update::hold(&dir, true).map_err(|e| e.to_string())?);
    let total = MODELS.iter().map(|m| m.1).sum();
    let mut before = 0;
    for (name, size, sha) in MODELS {
        let to = dir.join(name);
        if !to.metadata().is_ok_and(|m| m.len() == size) {
            if fs::symlink_metadata(&to).is_ok() {
                return Err("A different file is using a tagger name. Hizou kept it.".into());
            }
            let (part, prior, have) = resume(&dir, name, size).map_err(|e| e.to_string())?;
            fetch(&lib, &format!("{FROM}/{name}"), &part, prior, have, size, &|done| show(app, "downloading", before + done, total, None))?;
            if !on(&lib) { return Ok(()); }
            verified(&part, size, sha)?;
            publish_part(&part, &to).map_err(|e| e.to_string())?;
        }
        clear_parts(&dir, name);
        before += size;
    }
    Ok(())
}

/// Carries on where an interrupted download stopped. Returns early if the tagger is switched off.
fn fetch(lib: &Lib, url: &str, to: &Path, prior: Option<fs::File>, mut have: u64, size: u64, progress: &dyn Fn(u64)) -> Result<(), String> {
    let cut = || "The tagger download was cut off. Try again and it carries on from there.".to_string();
    progress(have);
    if have >= size {
        return Ok(());
    }
    let resp = crate::update::agent().get(url).set("Range", &format!("bytes={have}-")).call().map_err(|_| "Couldn't download the tagger. Check your internet connection.".to_string())?;
    if resp.status() != 206 {
        have = 0;
    }
    let mut file = begin_part(to, prior, have).map_err(|e| format!("Couldn't save the tagger: {e}"))?;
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
    _models: Vec<fs::File>,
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
        let dir = models(lib);
        let mut held = crate::update::folders(&dir).map_err(|_| "Hizou's data folder, or a folder above it, is a link or can't be opened, so the tagger didn't start. Check where Hizou's data folder leads.".to_string())?;
        for (name, size, sha) in MODELS {
            held.push(verified(&dir.join(name), size, sha)?);
        }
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
        Ok(Worker { child, input, answers, _models: held })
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
    let mut st = db.prepare(&format!("select i.id,d.path,f.name,i.kind,f.dur,r.path {LEFT} and (i.kind=1 or ?1) order by i.kind desc, f.added desc, f.id desc")).map_err(err)?;
    let rows: Vec<(Job, String)> = st
        .query_map([videos], |r| {
            let dir: String = r.get(1)?;
            let kind: i64 = r.get(3)?;
            Ok((Job { item: r.get(0)?, path: Path::new(&dir).join(r.get::<_, String>(2)?), dur: if kind == VIDEO { r.get(4)? } else { None } }, r.get(5)?))
        })
        .and_then(|r| r.collect())
        .map_err(err)?;
    drop(st);
    drop(db);
    // Not those on a drive that isn't connected: the models would be loaded for nothing. One look for each folder.
    let mut here: HashMap<String, bool> = HashMap::new();
    Ok(rows.into_iter().filter_map(|(job, root)| here.entry(root).or_insert_with_key(|r| Path::new(r).is_dir() || job.path.is_file()).then_some(job)).collect())
}

#[test]
fn files_on_a_drive_that_is_away_are_left_for_later() {
    let dir = std::env::temp_dir().join(format!("tag-away-{}-{}", std::process::id(), crate::db::now()));
    let (near, far) = (dir.join("near"), dir.join("far"));
    fs::create_dir_all(&near).unwrap();
    let lib = Lib::open(&dir.join("data")).unwrap();
    for (n, root) in [(1, &near), (2, &far)] {
        let p = root.to_string_lossy();
        let db = lib.db();
        db.execute("insert into roots(id,path) values(?1,?2)", rusqlite::params![n, p]).unwrap();
        db.execute("insert into folders(id,root_id,path,name) values(?1,?1,?2,'')", rusqlite::params![n, p]).unwrap();
        db.execute("insert into items(id,kind,added) values(?1,1,0)", [n]).unwrap();
        db.execute("insert into files(id,item_id,folder_id,name,size,mtime,main,added) values(?1,?1,?1,'a.jpg',1,0,1,0)", [n]).unwrap();
    }
    let items = || jobs(&lib).unwrap().iter().map(|j| j.item).collect::<Vec<_>>();
    assert_eq!(items(), [1]);
    fs::create_dir_all(&far).unwrap();
    assert_eq!(items(), [2, 1], "back again, it's looked at");
    drop(lib);
    fs::remove_dir_all(&dir).unwrap();
}

/// Goes through everything that isn't tagged yet, and counts up `tagged`.
fn run(app: &AppHandle, tagged: &mut u64) -> Result<(), String> {
    let lib = app.state::<Lib>();
    let mut crashes = 0;
    let mut mended = false;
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
        let mut worker = match Worker::start(&lib) {
            Ok(w) => w,
            Err(e) => {
                let dir = models(&lib);
                // A damaged model is fetched again, once.
                if mended || crate::update::folders(&dir).is_err() || sound(&dir, &MODELS)? {
                    return Err(e);
                }
                mended = true;
                download(app)?;
                continue 'again;
            }
        };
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
