//! The built-in player: a small Dōga. libmpv draws into a child window that covers Hizou's, and
//! the controls (player/player.lua) are drawn by mpv itself, so they never lag behind the video.
//!
//! This side keeps the tabs, each with its queue, and does the counting: a play is recorded once enough of the video has
//! really been watched (20 seconds, or 30% of a short clip), together with the time spent and where
//! you stopped.

use crate::db::{self, Lib, SRC_HIZOU};
use crate::mpv::{Ev, Mpv};
#[cfg(mobile)]
use crate::phone::stage as win;
#[cfg(desktop)]
use crate::win;
use crate::{library, thumbs, words};
use crate::words::key;
use rusqlite::params;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

/// One open video, in the player or waiting behind it.
struct Tab {
    id: u64,
    queue: Vec<i64>,
    at: usize,
    /// How far it had got when another tab took over, so that going back is the same viewing and
    /// not another play.
    left: Option<Left>,
    /// What was found out when it was opened, so that going back to it asks the library nothing.
    known: Option<Known>,
}

/// An open video whose file is there in the open (nothing is kept about one that's only in the vault).
#[derive(Clone)]
struct Known {
    file: i64,
    item: i64,
    dur: f64,
    path: PathBuf,
}

/// A tab that was closed, and where it stood.
struct Closed {
    place: usize,
    tab: Tab,
}

#[derive(Clone, Copy)]
struct Left {
    pos: f64,
    seen: f64,
    counted: bool,
}

/// More than this and the strip is no use any more.
const MOST_TABS: usize = 30;
/// So many closed ones can be opened again.
const MOST_CLOSED: usize = 20;

/// Where a video that's being opened goes.
#[derive(Clone, Copy, PartialEq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    /// In front, in a tab of its own.
    Front,
    /// In a tab of its own, for later.
    Behind,
}

#[derive(Default)]
struct Now {
    tabs: Vec<Tab>,
    /// The tab in front, or the one that was when the player closed.
    tab: usize,
    last_id: u64,
    closed: Vec<Closed>,
    /// The file and item playing; 0 when the player is closed.
    file: i64,
    item: i64,
    /// The engine has it. Until then it still has the video before, with its time and length.
    loaded: bool,
    /// It opens without playing: a tab that was only gone to, or a phone that was put away meanwhile.
    paused: bool,
    pos: f64,
    dur: f64,
    /// Seconds watched since opening, and the part of them not saved yet.
    seen: f64,
    unsaved: f64,
    /// What `save` wrote last: the item and where it was.
    kept: Option<(i64, f64)>,
    counted: bool,
    /// The window was made fullscreen by the player, so closing undoes it.
    made_fullscreen: bool,
    /// It's open to be cut (clip.rs): in a part of the window, with the page's controls. Nothing counts.
    cutting: bool,
    /// The sound was off before that.
    muted: bool,
    /// The last wish for another tab that was seen to (`Player::going`): the controls are ahead until then.
    went: usize,
}

impl Now {
    /// The tab goes away, and is kept for opening it again.
    fn take_out(&mut self, id: u64) {
        let ahead = self.tabs.get(self.tab).map(|t| t.id);
        let Some(place) = self.tabs.iter().position(|t| t.id == id) else { return };
        let tab = self.tabs.remove(place);
        self.closed.push(Closed { place, tab });
        if self.closed.len() > MOST_CLOSED {
            self.closed.remove(0);
        }
        self.tab = self.tabs.iter().position(|t| Some(t.id) == ahead).unwrap_or(self.tab.min(self.tabs.len().saturating_sub(1)));
    }

    /// Puts a tab at another place in the strip. The one in front stays in front. False if nothing changes.
    fn reorder(&mut self, id: u64, to: usize) -> bool {
        let to = to.min(self.tabs.len().saturating_sub(1));
        let Some(from) = self.tabs.iter().position(|t| t.id == id).filter(|from| *from != to) else { return false };
        let ahead = self.tabs.get(self.tab).map(|t| t.id);
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.tab = self.tabs.iter().position(|t| Some(t.id) == ahead).unwrap_or(0);
        true
    }

    /// The last one that was closed comes back where it was, unless its video is open by now. Its number, if there's one.
    fn bring_back(&mut self) -> Option<u64> {
        while self.tabs.len() < MOST_TABS {
            let Closed { place, tab } = self.closed.pop()?;
            let file = tab.queue.get(tab.at);
            if self.tabs.iter().any(|t| t.queue.get(t.at) == file) {
                continue;
            }
            let (id, place) = (tab.id, place.min(self.tabs.len()));
            if place <= self.tab && !self.tabs.is_empty() {
                self.tab += 1;
            }
            self.tabs.insert(place, tab);
            return Some(id);
        }
        None
    }

    /// What has to be written down: the item, where it was left, and the seconds watched since the last time. Nothing
    /// for a video that nobody watched, or that stands still since then.
    fn to_save(&mut self) -> Option<(i64, f64, f64)> {
        if self.item == 0 || (self.unsaved == 0.0 && self.seen == 0.0) {
            return None;
        }
        let finished = self.dur > 0.0 && self.pos > self.dur * 0.95;
        let now = (self.item, if finished || self.pos < 5.0 { 0.0 } else { self.pos });
        if self.unsaved == 0.0 && self.kept == Some(now) {
            return None;
        }
        self.kept = Some(now);
        Some((now.0, now.1, std::mem::take(&mut self.unsaved)))
    }

    /// A tab whose video can't be opened goes away. The one in front stays in front.
    fn drop_tab(&mut self, id: u64) {
        let ahead = self.tabs.get(self.tab).map(|t| t.id);
        self.tabs.retain(|t| t.id != id);
        self.tab = self.tabs.iter().position(|t| Some(t.id) == ahead).unwrap_or(self.tab.min(self.tabs.len().saturating_sub(1)));
    }

    /// The tab that takes over from this one: the one after it, or the one before.
    fn beside(&self, id: u64) -> Option<u64> {
        let i = self.tabs.iter().position(|t| t.id == id)?;
        self.tabs.get(i + 1).or(i.checked_sub(1).and_then(|i| self.tabs.get(i))).map(|t| t.id)
    }

    /// The video that was playing is put down: its item, or 0 if there was none. Its tab remembers how far it
    /// got, but only if the tab still has this video. On the phone a new tab has taken its place by now, with
    /// the next video, which would otherwise begin where this one was left.
    fn put_down(&mut self) -> i64 {
        let item = std::mem::take(&mut self.item);
        let finished = self.dur > 0.0 && self.pos > self.dur * 0.95;
        // Watched to the end: the next time is another viewing, from the start.
        let left = (!finished).then_some(Left { pos: self.pos, seen: self.seen, counted: self.counted });
        let file = self.file;
        if let Some(t) = self.tabs.get_mut(self.tab).filter(|t| item != 0 && t.queue.get(t.at) == Some(&file)) {
            t.left = left;
        }
        item
    }
}

/// Something that may wait: whoever goes to another tab doesn't.
type Chore = Box<dyn FnOnce(&Player, &AppHandle) + Send>;

pub struct Player {
    mpv: Arc<Mpv>,
    stage: isize,
    parent: isize,
    thumbs: Sender<thumbs::Ask>,
    now: Mutex<Now>,
    /// Goes on to the next video when one ends.
    autoplay: AtomicBool,
    /// Each video starts again when it ends.
    repeat: AtomicBool,
    /// How often a video was asked for, or closed. Finding one can take long, and only what was asked for last opens.
    asked: AtomicUsize,
    /// So many are being looked for.
    looking: AtomicUsize,
    /// Told to pause while one was looked for (phone).
    hushed: AtomicBool,
    /// Held while the engine goes from one video to another.
    opening: Mutex<()>,
    /// Going to an open tab leaves its video paused.
    waits: AtomicBool,
    /// The number of the wish for another tab that's being seen to.
    going: AtomicUsize,
    /// What's written down and told to the page, one after the other, on a thread of its own. A drive that's busy can
    /// take seconds for each.
    chores: Sender<Chore>,
}

/// The player, once started. Starting takes a moment, so it happens right after the app appears.
#[derive(Default)]
pub struct Slot(Mutex<Option<Arc<Player>>>);

fn find(app: &AppHandle, rel: &str, dev: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let mut places = vec![exe.parent()?.join(rel)];
    if let Ok(res) = app.path().resource_dir() {
        places.push(res.join(rel));
    }
    if cfg!(debug_assertions) || std::env::var_os("HIZOU_DATA").is_some() {
        places.push(exe.ancestors().nth(3)?.join(dev)); // src-tauri, from target/release/hizou.exe
    }
    places.into_iter().find(|p| p.is_file())
}

fn engine(app: &AppHandle) -> Option<PathBuf> {
    find(app, "libmpv-2.dll", "../vendor/mpv/libmpv-2.dll")
}

/// Covers can be made with it too.
pub fn find_engine(app: &AppHandle) {
    if let Some(dll) = engine(app) {
        let _ = crate::eye::ENGINE.set(dll);
    }
}

pub fn get(app: &AppHandle) -> Option<Arc<Player>> {
    app.state::<Slot>().0.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Creates the engine. On the phone the stage is a Surface that comes and goes (phone/stage.rs).
#[cfg(mobile)]
pub fn start(app: &AppHandle) -> Result<Arc<Player>, String> {
    let slot = app.state::<Slot>();
    // Two taps at once mustn't start two.
    let mut slot = slot.0.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(p) = &*slot {
        return Ok(p.clone());
    }
    let dll = PathBuf::from(win::ENGINE);
    let mpv = Mpv::load(&dll)?;
    win::configure(&mpv, &app.state::<Lib>().dir);
    mpv.initialize()?;
    mpv.serve(crate::secure::PROTOCOL, crate::secure::stream);
    let mpv = Arc::new(mpv);
    win::begin(mpv.clone());
    let thumbs = thumbs::spawn(mpv.clone(), dll);
    let (chores, todo) = channel();
    let player = Arc::new(Player::new(mpv, 0, 0, thumbs, chores, &app.state::<Lib>()));
    *slot = Some(player.clone());
    player.clone().work(app, todo);
    let (app, p) = (app.clone(), player.clone());
    std::thread::spawn(move || p.watch(&app));
    Ok(player)
}

/// The player. Its stage belongs to the main thread, so it's created there. Any thread.
#[cfg(desktop)]
pub fn start(app: &AppHandle) -> Result<Arc<Player>, String> {
    if let Some(p) = get(app) {
        return Ok(p);
    }
    let (done, wait) = std::sync::mpsc::channel();
    let a = app.clone();
    app.run_on_main_thread(move || drop(done.send(create(&a)))).map_err(|e| e.to_string())?;
    wait.recv().map_err(|e| e.to_string())?
}

/// Creates the stage and the engine. Call on the main thread.
#[cfg(desktop)]
fn create(app: &AppHandle) -> Result<Arc<Player>, String> {
    if let Some(p) = get(app) {
        return Ok(p);
    }
    let window = app.get_webview_window("main").ok_or("no window")?;
    let parent = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    let dll = engine(app).ok_or("libmpv-2.dll is missing from Hizou's folder.")?;
    let script = find(app, "player/player.lua", "player/player.lua").ok_or("player.lua is missing from Hizou's folder.")?;
    let stage = win::create_stage(parent);
    let mpv = Mpv::load(&dll)?;
    configure(&mpv, stage, &script, &app.state::<Lib>().dir);
    mpv.initialize()?;
    keys_without_script(&mpv);
    mpv.serve(crate::secure::PROTOCOL, crate::secure::stream);
    let mpv = Arc::new(mpv);
    let thumbs = thumbs::spawn(mpv.clone(), dll);
    let (chores, todo) = channel();
    let player = Arc::new(Player::new(mpv, stage, parent, thumbs, chores, &app.state::<Lib>()));
    player.clone().work(app, todo);
    *app.state::<Slot>().0.lock().unwrap_or_else(|e| e.into_inner()) = Some(player.clone());
    let (app, p) = (app.clone(), player.clone());
    std::thread::spawn(move || p.watch(&app));
    Ok(player)
}

/// player.lua takes every key. Should it ever fail, closing and hiding still work: these are what's left then.
#[cfg(desktop)]
fn keys_without_script(m: &Mpv) {
    for (key, what) in [("ESC", "hz-close"), ("F9", "hz-hide")] {
        if let Err(e) = m.command(&["keybind", key, &format!("script-message-to main {what}")]) {
            eprintln!("[hizou] {key}: {e}");
        }
    }
}

#[cfg(desktop)]
fn configure(m: &Mpv, stage: isize, script: &Path, data: &Path) {
    let path = |p: &Path| p.to_string_lossy().trim_start_matches(r"\\?\").replace('\\', "/");
    m.opt("wid", &stage.to_string());
    for (k, v) in [
        // Only what's set here: no mpv.conf or scripts from elsewhere on the PC.
        ("config", "no"),
        ("load-scripts", "no"),
        ("osc", "no"),
        ("ytdl", "no"),
        // A video that says it needs other files too doesn't get them.
        ("access-references", "no"),
        ("cover-art-auto", "no"),
        ("terminal", "no"),
        ("load-stats-overlay", "no"),
        ("load-console", "no"),
        ("load-auto-profiles", "no"),
        ("load-select", "no"),
        ("load-positioning", "no"),
        ("load-commands", "no"),
        ("load-context-menu", "no"),
        // The engine stays warm between videos, so opening one is immediate.
        ("force-window", "yes"),
        ("idle", "yes"),
        ("keep-open", "yes"),
        ("cursor-autohide", "1500"),
        ("window-dragging", "no"),
        ("drag-and-drop", "no"),
        ("background-color", "#000000"),
        // Picture and sound as Dōga plays them: the file as it was made.
        ("vo", "gpu-next"),
        ("gpu-api", "d3d11"),
        ("hwdec", "auto-safe"),
        ("scale", "ewa_lanczossharp"),
        ("cscale", "ewa_lanczossharp"),
        ("dscale", "mitchell"),
        ("deband", "no"),
        ("icc-profile-auto", "no"),
        ("tone-mapping", "bt.2390"),
        ("hdr-compute-peak", "no"),
        ("volume-max", "150"),
        ("audio-normalize-downmix", "no"),
        ("audio-channels", "auto-safe"),
        ("replaygain", "no"),
        ("cache", "yes"),
        ("demuxer-max-bytes", "256MiB"),
        ("demuxer-max-back-bytes", "256MiB"),
        ("demuxer-readahead-secs", "30"),
        ("sub-auto", "fuzzy"),
        ("osd-bar", "no"),
        ("osd-level", "0"),
        ("gpu-shader-cache", "yes"),
        // Hizou keeps the resume points. mpv must not leave its own trail.
        ("save-position-on-quit", "no"),
        ("resume-playback", "no"),
        // The Windows media overlay would show the file's name on the lock screen.
        ("media-controls", "no"),
        ("input-media-keys", "yes"),
        ("input-default-bindings", "no"),
        ("input-builtin-bindings", "no"),
        ("input-vo-keyboard", "yes"),
        // With a Japanese IME on, shortcut keys would start typing kana instead.
        ("input-ime", "no"),
    ] {
        m.opt(k, v);
    }
    m.opt("gpu-shader-cache-dir", &path(&data.join("shader-cache")));
    m.opt("scripts", &path(script));
    // The tests press keys and move the mouse here, only with a test library (as in lib.rs).
    if let Some(port) = std::env::var("HIZOU_E2E_PORT").ok().filter(|p| std::env::var_os("HIZOU_DATA").is_some() && p.parse::<u16>().is_ok()) {
        m.opt("input-ipc-server", &format!(r"\\.\pipe\hizou-test-{port}"));
    }
}

/// Kept if going to an open tab plays its video at once. Otherwise that waits.
pub const TABS_PLAY: &str = "tabs_play";

/// What the engine is told before each video. It forgets a sound track that was chosen by itself, but not that the sound
/// was switched off that way: the next video would be silent, and with one track only there is no button for it.
fn before(m: &Mpv, start: f64, paused: bool, repeat: bool) {
    m.set_prop("start", &if start > 0.0 { format!("{start:.3}") } else { "none".into() });
    for (k, v) in [("speed", "1"), ("aid", "auto"), ("loop-file", if repeat { "inf" } else { "no" }), ("pause", if paused { "yes" } else { "no" })] {
        m.set_prop(k, v);
    }
}

/// Does it go on where it was left? A clip that repeats is watched from its start.
fn resumes(resume: f64, dur: f64, repeat: bool) -> bool {
    resume > 5.0 && (dur <= 0.0 || resume < dur * 0.95) && !(repeat && dur > 0.0 && dur < 60.0)
}

/// What the player's controls say (player/player.lua): it gets them with what is playing.
const PLAYER: [&str; 25] = [
    key("Audio: {what}"),
    key("Autoplay"),
    key("Autoplay off"),
    key("Autoplay on: the next tab plays when this one ends"),
    key("Autoplay on: the next video plays when this one ends"),
    key("Close"),
    key("Close the others"),
    key("Close those to the right"),
    key("Counted"),
    key("Ctrl||key"),
    key("Library"),
    key("Little pictures under the video: off"),
    key("Little pictures under the video: on"),
    key("Move to the start"),
    key("Open the last closed again"),
    key("Picked up where you left off. Home starts over."),
    key("Repeat off"),
    key("Repeat on: this video starts again when it ends"),
    key("Repeat on: this video starts again when it ends, also with Autoplay"),
    key("Shift||key"),
    key("Speed {what}×"),
    key("Subtitles: {what}"),
    key("Took one off"),
    key("Volume {what}%"),
    key("off||subtitles or sound"),
];

impl Player {
    fn new(mpv: Arc<Mpv>, stage: isize, parent: isize, thumbs: Sender<thumbs::Ask>, chores: Sender<Chore>, lib: &Lib) -> Player {
        let p = Player { mpv, stage, parent, thumbs, now: Mutex::default(), autoplay: AtomicBool::new(false), repeat: AtomicBool::new(false), asked: AtomicUsize::new(0), looking: AtomicUsize::new(0), hushed: AtomicBool::new(false), opening: Mutex::default(), waits: AtomicBool::new(true), going: AtomicUsize::new(0), chores };
        p.settings(lib);
        p
    }

    fn work(self: Arc<Self>, app: &AppHandle, todo: Receiver<Chore>) {
        let app = app.clone();
        std::thread::spawn(move || todo.iter().for_each(|c| c(&self, &app)));
    }

    fn later(&self, chore: impl FnOnce(&Player, &AppHandle) + Send + 'static) {
        let _ = self.chores.send(Box::new(chore));
    }

    /// Until everything that could wait is done. Not from a chore.
    fn settle(&self) {
        let (done, wait) = channel();
        self.later(move |_, _| {
            let _ = done.send(());
        });
        let _ = wait.recv();
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn opening(&self) -> MutexGuard<'_, ()> {
        self.opening.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Finds a video, which takes a while on a drive that sleeps. Nothing has changed until then. None if another one
    /// was asked for meanwhile, or the player was closed.
    fn find(&self, app: &AppHandle, file: i64, known: Option<&Known>) -> Result<Option<(String, MutexGuard<'_, ()>)>, String> {
        let turn = self.asked.fetch_add(1, Ordering::SeqCst) + 1;
        self.hushed.store(false, Ordering::SeqCst);
        self.looking.fetch_add(1, Ordering::SeqCst);
        // (Is it still there, and still a video? If not, the library may know where it went.)
        let same = known.filter(|k| k.path.is_file() && crate::media::genuine(&k.path)).map(|k| k.path.to_string_lossy().into_owned());
        let found = same.map_or_else(|| source(&app.state::<Lib>(), file), Ok);
        let one = self.opening();
        self.looking.fetch_sub(1, Ordering::SeqCst);
        if self.asked.load(Ordering::SeqCst) != turn {
            return Ok(None);
        }
        Ok(Some((found?, one)))
    }

    /// Does going to an open tab leave its video paused?
    fn tabs_wait(&self) -> bool {
        self.waits.load(Ordering::Relaxed)
    }

    /// Fullscreen only because of the video.
    pub fn made_fullscreen(&self) -> bool {
        self.now().made_fullscreen
    }

    /// Picture and sound stop right now. `close` does the rest.
    pub fn hush(&self) {
        let _ = self.mpv.command(&["stop"]);
    }

    /// The library is open now, and says how it was.
    pub fn settings(&self, lib: &Lib) {
        self.autoplay.store(lib.meta("autoplay").is_some(), Ordering::Relaxed);
        self.repeat.store(lib.meta("repeat").is_some(), Ordering::Relaxed);
        self.waits.store(lib.meta(TABS_PLAY).is_none(), Ordering::Relaxed);
    }

    /// Is a video open?
    pub fn playing(&self) -> bool {
        self.now().file != 0
    }

    /// Opens `queue[at]` in a tab, or goes to the tab it has already. In front, it plays from `from`
    /// seconds or else from where it was left. Not on the main thread: finding it can take a while.
    pub fn open(self: &Arc<Self>, app: &AppHandle, queue: Vec<i64>, at: usize, from: Option<f64>, place: Place) -> Result<(), String> {
        let file = *queue.get(at).ok_or("Nothing to play.")?;
        let id = {
            let mut n = self.now();
            if let Some(t) = n.tabs.iter_mut().find(|t| t.queue.get(t.at) == Some(&file)) {
                (t.queue, t.at) = (queue, at);
                t.id
            } else {
                if n.tabs.len() >= MOST_TABS {
                    return Err(format!("{MOST_TABS} videos are open in tabs already. Close some first."));
                }
                n.last_id += 1;
                let id = n.last_id;
                // After the ones already there, so they play in the order they were clicked.
                n.tabs.push(Tab { id, queue, at, left: None, known: None });
                id
            }
        };
        if place == Place::Behind {
            self.tabs_changed(app);
            return Ok(());
        }
        self.show(app, id, from, false)
    }

    /// Goes to an open tab from the library.
    #[cfg(desktop)]
    pub fn show_tab(self: &Arc<Self>, app: &AppHandle, id: u64) -> Result<(), String> {
        self.show(app, id, None, self.tabs_wait())
    }

    /// Opens the player on this tab. Not on the main thread.
    fn show(self: &Arc<Self>, app: &AppHandle, id: u64, from: Option<f64>, paused: bool) -> Result<(), String> {
        self.switch(app, id, from, paused)?;
        #[cfg(mobile)]
        self.come_forward(app);
        #[cfg(desktop)]
        {
            let (p, a) = (self.clone(), app.clone());
            let _ = app.run_on_main_thread(move || {
                // It can be closed again by now (F9).
                if p.playing() && p.cutting().is_none() {
                    p.fit(a.get_webview_window("main").is_some_and(|w| w.is_fullscreen().unwrap_or(false)));
                    p.come_forward(&a);
                }
            });
        }
        Ok(())
    }

    fn come_forward(&self, app: &AppHandle) {
        win::fit_stage(self.parent, self.stage, true);
        win::enable_interface(self.parent, self.stage, false);
        win::focus_stage(self.stage);
        #[cfg(desktop)]
        win::hurry(true);
        let _ = app.emit("player-open", true);
    }

    /// Puts another tab in front. One that can't be played goes away.
    fn switch(&self, app: &AppHandle, id: u64, from: Option<f64>, paused: bool) -> Result<(), String> {
        let file = |n: &Now| n.tabs.iter().find(|t| t.id == id).and_then(|t| t.queue.get(t.at)).copied();
        let wanted = file(&self.now()).ok_or("That tab is closed.")?;
        let known = self.now().tabs.iter().find(|t| t.id == id).and_then(|t| t.known.clone()).filter(|k| k.file == wanted);
        let bad = |e: String| {
            self.now().drop_tab(id);
            self.tabs_changed(app);
            e
        };
        let Some((found, _one)) = self.find(app, wanted, known.as_ref()).map_err(bad)? else { return Ok(()) };
        if file(&self.now()) != Some(wanted) {
            return Ok(());
        }
        self.put_away();
        let (was, left) = {
            let mut n = self.now();
            let to = n.tabs.iter().position(|t| t.id == id).ok_or("That tab is closed.")?;
            let was = n.tabs.get(n.tab).map(|t| t.id);
            n.tab = to;
            n.went = self.going.load(Ordering::SeqCst);
            (was, n.tabs[to].left)
        };
        // Asked for a certain moment: that's a new viewing.
        let left = left.filter(|_| from.is_none());
        if let Err(e) = self.load(app, &found, from.or(left.map(|l| l.pos)), paused, known) {
            {
                let mut n = self.now();
                n.tab = n.tabs.iter().position(|t| Some(t.id) == was).unwrap_or(n.tab);
            }
            return Err(bad(e));
        }
        if let Some(l) = left {
            let mut n = self.now();
            (n.seen, n.counted) = (l.seen, l.counted);
        }
        Ok(())
    }

    /// Closes a tab. The one after it comes to the front, or the one before. Any thread.
    pub fn close_tab(self: &Arc<Self>, app: &AppHandle, id: u64) {
        let front = {
            let n = self.now();
            let Some(i) = n.tabs.iter().position(|t| t.id == id) else { return };
            n.file != 0 && i == n.tab
        };
        if front {
            self.mpv.set_prop("pause", "yes");
            // Each one that can't be played goes away, so this comes to an end.
            let (mut shown, mut sorry) = (false, None);
            loop {
                let Some(next) = self.now().beside(id) else { break };
                match self.switch(app, next, None, self.tabs_wait()) {
                    Ok(()) => {
                        shown = true;
                        break;
                    }
                    Err(e) => drop(sorry.get_or_insert(e)),
                }
            }
            if !shown {
                self.close(app);
            }
            if let Some(e) = sorry {
                if shown { self.say_gone() } else { drop(app.emit("notice", e)) }
            }
        }
        self.now().take_out(id);
        self.tabs_changed(app);
    }

    /// Closes the tabs beside this one: all of them, or only those after it.
    pub fn close_beside(self: &Arc<Self>, app: &AppHandle, id: u64, only_after: bool) {
        let (gone, front_goes) = {
            let n = self.now();
            let Some(i) = n.tabs.iter().position(|t| t.id == id) else { return };
            let goes = |x: usize| if only_after { x > i } else { x != i };
            (n.tabs.iter().enumerate().filter(|(x, _)| goes(*x)).map(|(_, t)| t.id).collect::<Vec<_>>(), n.file != 0 && goes(n.tab))
        };
        if front_goes {
            self.go(app, id);
        }
        {
            let mut n = self.now();
            // From the end, so that opening them again puts each where it was.
            for id in gone.iter().rev() {
                n.take_out(*id);
            }
        }
        self.tabs_changed(app);
    }

    /// Moves a tab to another place in the strip.
    pub fn move_tab(&self, app: &AppHandle, id: u64, to: usize) {
        if self.now().reorder(id, to) {
            self.tabs_changed(app);
        }
    }

    /// Opens the tab that was closed last again: in front if a video is open, and behind the library otherwise.
    pub fn reopen(&self, app: &AppHandle) -> bool {
        let Some(id) = self.now().bring_back() else { return false };
        self.tabs_changed(app);
        if self.playing() && self.cutting().is_none() {
            self.go(app, id);
        }
        true
    }

    /// The tab in front moves by one place.
    fn shift(&self, app: &AppHandle, by: isize) {
        let (id, to) = {
            let n = self.now();
            let Some(t) = n.tabs.get(n.tab) else { return };
            let Some(to) = n.tab.checked_add_signed(by) else { return };
            (t.id, to)
        };
        self.move_tab(app, id, to);
    }

    /// Closes every tab, and the player. What they were is forgotten first.
    pub fn close_all(self: &Arc<Self>, app: &AppHandle) {
        let open = self.forget();
        if open {
            self.close(app);
        }
        let _ = app.emit("player-tabs", Vec::<i64>::new());
    }

    /// Lets go of every tab at once. True if a video was open.
    pub fn forget(&self) -> bool {
        let mut n = self.now();
        n.tabs.clear();
        n.closed.clear();
        n.tab = 0;
        n.file != 0
    }

    /// The open tabs for the page: id, file, and whether it's the one last in front.
    pub fn tabs(&self) -> Vec<serde_json::Value> {
        let n = self.now();
        n.tabs.iter().enumerate().filter_map(|(i, t)| Some(serde_json::json!({ "id": t.id, "file": t.queue.get(t.at)?, "on": i == n.tab }))).collect()
    }

    fn tabs_changed(&self, app: &AppHandle) {
        let _ = app.emit("player-tabs", self.tabs());
        if self.playing() {
            self.tell(false);
        }
    }

    /// To another tab while the player is open.
    fn go(&self, app: &AppHandle, id: u64) {
        self.go_on(app, id, self.tabs_wait());
    }

    /// The controls asked for this tab, and show it in front already. Whatever comes of it, they hear of it.
    fn wish(&self, app: &AppHandle, id: u64, number: usize) {
        self.going.store(number, Ordering::SeqCst);
        if self.playing() && self.cutting().is_none() {
            self.go(app, id);
        }
        if std::mem::replace(&mut self.now().went, number) != number && self.playing() {
            self.tell(false);
        }
    }

    fn go_on(&self, app: &AppHandle, id: u64, paused: bool) {
        let on = {
            let n = self.now();
            n.tabs.get(n.tab).map(|t| t.id)
        };
        if on == Some(id) {
            return;
        }
        if self.switch(app, id, None, paused).is_err() {
            // That one is gone, and the one that was playing carries on. Mostly nothing has happened to it yet.
            if let Some(on) = on.filter(|_| self.now().item == 0) {
                let _ = self.switch(app, on, None, false);
            }
            self.say_gone();
        }
    }

    /// The page is behind the video, so the player says it.
    fn say_gone(&self) {
        let _ = self.mpv.command(&["script-message-to", "player", "hz-say", &words::tr("That video can't be opened, so its tab was closed")]);
    }

    /// A video has ended by itself: on to the next tab, and after the last one, along its list.
    fn ended(self: &Arc<Self>, app: &AppHandle) {
        // (Somebody has asked for another one, and it's on its way.)
        if !self.autoplay.load(Ordering::Relaxed) || self.looking.load(Ordering::SeqCst) != 0 {
            return;
        }
        let next = {
            let n = self.now();
            n.tabs.get(n.tab + 1).map(|t| t.id)
        };
        match next {
            Some(id) => self.go_on(app, id, false),
            None => self.step(app, 1),
        }
    }

    /// `found`: what the engine opens (`source`).
    fn load(&self, app: &AppHandle, found: &str, from: Option<f64>, paused: bool, known: Option<Known>) -> Result<(), String> {
        let lib = app.state::<Lib>();
        let file = {
            let n = self.now();
            n.tabs.get(n.tab).and_then(|t| t.queue.get(t.at)).copied().ok_or("Nothing to play.")?
        };
        let (item, resume, dur, known) = match known.filter(|k| k.file == file && from.is_some()) {
            Some(k) => (k.item, 0.0, k.dur, Some(k)),
            None => {
                // Where it was left may still have to be written down.
                self.settle();
                let (item, path) = library::file_path(&lib, file)?;
                let (resume, dur): (f64, f64) = lib
                    .db()
                    .query_row("select i.resume, coalesce(f.dur,0) from files f join items i on i.id=f.item_id where f.id=?1", [file], |r| Ok((r.get(0)?, r.get(1)?)))
                    .map_err(db::err)?;
                let plain = path.to_string_lossy() == found;
                (item, resume, dur, plain.then_some(Known { file, item, dur, path }))
            }
        };
        let repeat = self.repeat.load(Ordering::Relaxed);
        let resumed = from.is_none() && resumes(resume, dur, repeat);
        let start = from.unwrap_or(if resumed { resume } else { 0.0 });
        let paused = {
            let mut n = self.now();
            let tab = n.tab;
            if let Some(t) = n.tabs.get_mut(tab) {
                t.known = known;
            }
            // (The phone was put away while this was looked for.)
            let paused = paused || win::away() || self.hushed.load(Ordering::SeqCst);
            *n = Now { tabs: std::mem::take(&mut n.tabs), tab: n.tab, last_id: n.last_id, closed: std::mem::take(&mut n.closed), made_fullscreen: n.made_fullscreen, went: n.went, file, item, pos: start, dur, paused, ..Default::default() };
            paused
        };
        before(&self.mpv, start, paused, repeat);
        self.mpv.command(&["loadfile", found, "replace"])?;
        self.tell(resumed);
        let _ = app.emit("player-tabs", self.tabs());
        Ok(())
    }

    /// Opens a video to be cut: paused, in the part of the window the page gives it (`place`). The tabs stay,
    /// and nothing is counted or remembered. Not on the main thread.
    pub fn cut(&self, app: &AppHandle, file: i64) -> Result<(), String> {
        let Some((from, _one)) = self.find(app, file, None)? else { return Ok(()) };
        self.put_away();
        {
            let mut n = self.now();
            let muted = if n.cutting { n.muted } else { self.mpv.get_prop("mute").as_deref() == Some("yes") };
            *n = Now { tabs: std::mem::take(&mut n.tabs), tab: n.tab, last_id: n.last_id, closed: std::mem::take(&mut n.closed), made_fullscreen: n.made_fullscreen, went: n.went, file, cutting: true, muted, ..Default::default() };
        }
        let _ = self.mpv.command(&["script-message-to", "player", "hz-cutting", "yes"]);
        // (Never repeated: the page has to hear where it ends.)
        before(&self.mpv, 0.0, true, false);
        for (k, v) in [("video-rotate", "0"), ("panscan", "0"), ("video-crop", ""), ("volume-gain", "0")] {
            self.mpv.set_prop(k, v);
        }
        self.mpv.command(&["loadfile", &from, "replace"]).inspect_err(|_| self.now().file = 0)?;
        #[cfg(mobile)]
        win::fit_stage(self.parent, self.stage, true);
        Ok(())
    }

    /// The video that's open to be cut.
    pub fn cutting(&self) -> Option<i64> {
        let n = self.now();
        (n.cutting && n.file != 0).then_some(n.file)
    }

    /// Where the video is while it's cut, in parts of the window. Without a size it's out of sight. Call on
    /// the main thread.
    pub fn place(&self, [x, y, w, h]: [f64; 4]) {
        if self.cutting().is_none() {
            return;
        }
        #[cfg(desktop)]
        win::place_stage(self.parent, self.stage, [x, y, w, h]);
        // The whole screen is the stage there, and the page is in front of it.
        #[cfg(mobile)]
        for (side, part) in [("left", x), ("top", y), ("right", 1.0 - x - w), ("bottom", 1.0 - y - h)] {
            self.mpv.set_prop(&format!("video-margin-ratio-{side}"), &format!("{:.4}", part.clamp(0.0, 0.9)));
        }
    }

    /// What the page asks for while a video is cut. Nothing but this gets to the engine.
    pub fn cut_do(self: &Arc<Self>, app: &AppHandle, what: &str, value: f64) -> Result<(), String> {
        if what == "close" {
            self.asked.fetch_add(1, Ordering::SeqCst); // one that's still being looked for
        }
        if self.cutting().is_none() || !value.is_finite() {
            return Ok(());
        }
        match what {
            "pause" => self.mpv.set_prop("pause", if value == 0.0 { "no" } else { "yes" }),
            "seek" => self.mpv.command(&["seek", &format!("{value:.6}"), "absolute+exact"])?,
            "scrub" => self.mpv.command(&["seek", &format!("{value:.6}"), "absolute+keyframes"])?,
            "turn" => self.mpv.set_prop("video-rotate", &((value as i64).rem_euclid(4) * 90).to_string()),
            "mute" => self.mpv.set_prop("mute", if value == 0.0 { "no" } else { "yes" }),
            "speed" => self.mpv.set_prop("speed", &value.clamp(0.25, 4.0).to_string()),
            // How loud it'll be, beside how loud the player is.
            "loud" => self.mpv.set_prop("volume-gain", &format!("{:.2}", (20.0 * value.clamp(0.001, 2.0).log10()).max(-60.0))),
            "close" => self.close(app),
            _ => return Err(format!("Not something the player does: {what}")),
        }
        Ok(())
    }

    /// Shows only a part of the video: left, top, width and height in parts of the picture as it's seen
    /// after `turn` quarters. The engine wants it in pixels of the picture as it's stored.
    pub fn cut_crop(&self, crop: Option<[f64; 4]>, turn: i32) {
        if self.cutting().is_none() {
            return;
        }
        let num = |p: &str| self.mpv.get_prop(p).and_then(|v| v.parse::<f64>().ok());
        let (Some(w), Some(h)) = (num("video-dec-params/w"), num("video-dec-params/h")) else { return };
        let stored = (num("video-dec-params/rotate").unwrap_or(0.0) / 90.0).round() as i32;
        let want = crop.filter(|c| c.iter().all(|v| (0.0..=1.0).contains(v))).map(|c| {
            let [x, y, cw, ch] = unturned(c, stored + turn);
            let (px, py) = ((x * w).round(), (y * h).round());
            format!("{}x{}+{px}+{py}", (cw * w).round().min(w - px).max(2.0), (ch * h).round().min(h - py).max(2.0))
        });
        self.mpv.set_prop("video-crop", &want.unwrap_or_default());
    }

    /// Tells the page where the video is while it's cut.
    fn report_cut(&self, app: &AppHandle) {
        let num = |p: &str| self.mpv.get_prop(p).and_then(|v| v.parse::<f64>().ok());
        let yes = |p: &str| self.mpv.get_prop(p).as_deref() == Some("yes");
        let (paused, end) = (yes("pause"), yes("eof-reached"));
        #[cfg(mobile)]
        win::playing(app, !paused && !end);
        let _ = app.emit("cut-time", serde_json::json!({ "pos": num("time-pos"), "paused": paused, "end": end, "busy": yes("seeking"), "fps": num("container-fps") }));
    }

    /// Sends the controls what they show about this video, soon.
    fn tell(&self, resumed: bool) {
        self.later(move |p, app| p.say(app, resumed));
    }

    fn say(&self, app: &AppHandle, resumed: bool) {
        let lib = app.state::<Lib>();
        let (file, at, total, tab, tabs, closed, went) = {
            let n = self.now();
            let (at, total) = n.tabs.get(n.tab).map_or((0, 1), |t| (t.at, t.queue.len()));
            (n.file, at, total, n.tab, n.tabs.iter().filter_map(|t| Some((t.id, *t.queue.get(t.at)?))).collect::<Vec<_>>(), n.closed.len(), n.went)
        };
        let sealed = library::reach(&lib, file).is_ok_and(|r| r.1.is_some());
        let strip = lib.meta("strip").as_deref() != Some("0");
        let info = {
            let db = lib.db();
            let marks = db
                .prepare("select m.at,m.title from markers m join files f on f.item_id=m.item_id where f.id=?1 order by m.at")
                .and_then(|mut s| s.query_map([file], |r| Ok(serde_json::json!({ "t": r.get::<_, f64>(0)?, "name": r.get::<_, String>(1)? })))?.collect::<Result<Vec<_>, _>>())
                .unwrap_or_default();
            // (The phone's page has its own.)
            let texts: std::collections::HashMap<_, _> = if cfg!(mobile) { Default::default() } else { PLAYER.iter().map(|t| (*t, words::tr(t))).collect() };
            let tabs: Vec<_> = tabs
                .into_iter()
                .map(|(id, file)| {
                    let name = db.query_row("select i.title,f.name from files f join items i on i.id=f.item_id where f.id=?1", [file], |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?)));
                    let name = name.map(|(title, name)| title.filter(|t| !t.is_empty()).unwrap_or_else(|| Path::new(&name).file_stem().unwrap_or_default().to_string_lossy().into_owned())).unwrap_or_default();
                    serde_json::json!({ "id": id, "name": name })
                })
                .collect();
            db.query_row(
                "select coalesce(i.title,f.name),(select count(*) from plays p where p.item_id=i.id),(select count(*) from os o where o.item_id=i.id)
                 from files f join items i on i.id=f.item_id where f.id=?1",
                [file],
                |r| {
                    Ok(serde_json::json!({ "title": r.get::<_, String>(0)?, "plays": r.get::<_, i64>(1)?, "o": r.get::<_, i64>(2)?,
                        "index": at + 1, "total": total, "marks": marks, "resumed": resumed, "doga": doga().is_some() && !sealed,
                        "tabs": tabs, "tab": tab + 1, "went": went, "closed": closed, "strip": strip, "autoplay": self.autoplay.load(Ordering::Relaxed), "repeat": self.repeat.load(Ordering::Relaxed),
                        "played": words::count("{n} plays", r.get(1)?), "font": words::now().font(), "words": texts }))
                },
            )
        };
        if let Ok(v) = info {
            // On the phone the page draws the controls.
            #[cfg(mobile)]
            let _ = app.emit("player", v);
            #[cfg(desktop)]
            let _ = self.mpv.command(&["script-message-to", "player", "hz-info", &v.to_string()]);
        }
    }

    /// Writes down where this video was left and how long it was watched, soon.
    fn save(&self) {
        let Some((item, resume, unsaved)) = self.now().to_save() else { return };
        self.later(move |_, app| {
            let _ = app.state::<Lib>().lightly("update items set resume=?2, watched=watched+?3 where id=?1", params![item, resume, unsaved]);
        });
    }

    /// The end of one video, by going to the next.
    fn put_away(&self) {
        self.save();
        let item = self.now().put_down();
        if item != 0 {
            self.later(move |_, app| library::changed(app, item));
        }
    }

    /// The same when nothing comes after it. It's written down when this is over.
    pub fn leave(&self) {
        self.put_away();
        self.settle();
    }

    /// Back to the library. The tabs stay.
    pub fn close(self: &Arc<Self>, app: &AppHandle) {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let one = self.opening();
        self.leave();
        let (full, cut, muted) = {
            let mut n = self.now();
            n.file = 0;
            (std::mem::take(&mut n.made_fullscreen), std::mem::take(&mut n.cutting), n.muted)
        };
        let _ = self.mpv.command(&["stop"]);
        drop(one);
        let _ = app.emit("player-open", false);
        if cut {
            let _ = self.mpv.command(&["script-message-to", "player", "hz-cutting", "no"]);
            for (k, v) in [("video-rotate", "0"), ("video-crop", ""), ("volume-gain", "0"), ("speed", "1")] {
                self.mpv.set_prop(k, v);
            }
            self.mpv.set_prop("mute", if muted { "yes" } else { "no" });
            #[cfg(mobile)]
            for side in ["left", "top", "right", "bottom"] {
                self.mpv.set_prop(&format!("video-margin-ratio-{side}"), "0");
            }
        }
        let _ = self.thumbs.send(thumbs::Ask::Stop);
        let (p, a) = (self.clone(), app.clone());
        let _ = app.run_on_main_thread(move || {
            win::enable_interface(p.parent, p.stage, true);
            win::hide_stage(p.stage);
            #[cfg(desktop)]
            win::hurry(false);
            #[cfg(mobile)]
            let _ = (full, a.emit("player", ()));
            #[cfg(desktop)]
            if let Some(w) = a.get_webview_window("main") {
                if full {
                    crate::leave_full(&w);
                }
                // F9: it's gone, and stays gone.
                if w.is_minimized().unwrap_or(false) {
                    return;
                }
                let _ = w.set_focus();
                // That does nothing for the keyboard when the window is in front already.
                win::focus_window(p.parent);
                let _ = AsRef::<tauri::Webview>::as_ref(&w).set_focus();
            }
        });
    }

    /// Follows the main window's size.
    pub fn fit(&self, fullscreen: bool) {
        let _ = self.mpv.command(&["script-message-to", "player", "hz-full", if fullscreen { "yes" } else { "no" }]);
        if self.playing() && self.cutting().is_none() {
            win::fit_stage(self.parent, self.stage, false);
        }
    }

    /// Takes the keyboard back from the page, and the key that went there.
    pub fn keys(&self, key: Option<&str>) {
        if !self.playing() || self.cutting().is_some() {
            return;
        }
        if let Some(key) = key.filter(|k| k.len() <= 24 && !k.contains(char::is_whitespace)) {
            let _ = self.mpv.command(&["keypress", key]);
        }
        self.refocus();
    }

    pub fn refocus(&self) {
        if self.playing() && self.cutting().is_none() {
            win::focus_stage(self.stage);
        }
    }

    fn step(self: &Arc<Self>, app: &AppHandle, by: isize) {
        self.put_away();
        let (id, from, file) = {
            let n = self.now();
            let Some(t) = n.tabs.get(n.tab) else { return };
            (t.id, t.at, n.file)
        };
        let mut at = from;
        // Past files that are gone, but not for ever: a drive may be off.
        for _ in 0..50 {
            let next = {
                let n = self.now();
                let Some(t) = n.tabs.iter().find(|t| t.id == id) else { return };
                match at.checked_add_signed(by).and_then(|i| Some((i, *t.queue.get(i)?))) {
                    Some(next) => next,
                    None => break,
                }
            };
            at = next.0;
            let (found, _one) = match self.find(app, next.1, None) {
                Ok(Some(f)) => f,
                Ok(None) => return,
                Err(_) => continue,
            };
            {
                let mut n = self.now();
                let Some(t) = n.tabs.iter().position(|t| t.id == id) else { return };
                (n.tab, n.tabs[t].at) = (t, at);
            }
            if self.load(app, &found, None, false, None).is_ok() {
                return;
            }
        }
        // Nothing more that way: carry on with the same video.
        let item = app.state::<Lib>().db().query_row("select item_id from files where id=?1", [file], |r| r.get(0)).unwrap_or(0);
        let mut n = self.now();
        if let Some(t) = n.tabs.iter_mut().find(|t| t.id == id) {
            t.at = from;
        }
        n.item = item;
    }

    fn tick(&self, elapsed: f64, last_save: &mut Instant) {
        let num = |p: &str| self.mpv.get_prop(p).and_then(|v| v.parse::<f64>().ok());
        if self.now().item == 0 {
            return;
        }
        let moving = self.mpv.get_prop("core-idle").as_deref() == Some("no");
        let (pos, dur) = (num("time-pos"), num("duration"));
        let count = {
            let mut n = self.now();
            // Asked here, after the engine was: the next video may have been opened meanwhile.
            if !n.loaded {
                return;
            }
            if let Some(p) = pos {
                n.pos = p;
            }
            if let Some(d) = dur {
                n.dur = d;
            }
            if moving {
                n.seen += elapsed;
                n.unsaved += elapsed;
            }
            let enough = if n.dur > 0.0 { (n.dur * 0.3).min(20.0) } else { 20.0 };
            let now_counts = !n.counted && n.seen >= enough;
            n.counted |= now_counts;
            now_counts.then_some(n.item)
        };
        if let Some(item) = count {
            let at = db::now();
            self.later(move |p, app| {
                let _ = app.state::<Lib>().db().execute("insert into plays(item_id,at,src) values(?1,?2,?3)", [item, at, SRC_HIZOU]);
                library::changed(app, item);
                p.say(app, false);
            });
        }
        if last_save.elapsed() > Duration::from_secs(5) {
            *last_save = Instant::now();
            self.save();
        }
    }

    /// Tells the page where the video is, a few times a second.
    #[cfg(mobile)]
    fn report(self: &Arc<Self>, app: &AppHandle, at_end: &mut bool) {
        if !self.playing() {
            *at_end = false;
            return;
        }
        let yes = |p: &str| self.mpv.get_prop(p).as_deref() == Some("yes");
        let num = |p: &str| self.mpv.get_prop(p).and_then(|v| v.parse::<f64>().ok());
        let (paused, end) = (yes("pause"), yes("eof-reached"));
        win::playing(app, !paused && !end);
        let (pos, dur) = { let n = self.now(); (n.pos, n.dur) };
        let _ = app.emit("player-time", serde_json::json!({ "pos": pos, "dur": dur, "paused": paused, "end": end, "busy": yes("paused-for-cache") || yes("seeking"),
            "w": num("dwidth"), "h": num("dheight"), "speed": num("speed") }));
        if end && !std::mem::replace(at_end, end) {
            self.ended(app);
        }
        *at_end = end;
    }

    /// The sound and subtitle tracks, as mpv lists them.
    #[cfg(mobile)]
    pub fn tracks(&self) -> Option<String> {
        self.mpv.get_prop("track-list")
    }

    /// What the page's controls ask for. Nothing but this gets to the engine.
    #[cfg(mobile)]
    pub fn control(self: &Arc<Self>, app: &AppHandle, what: &str, value: &str) -> Result<(), String> {
        let number = || value.parse::<f64>().ok().filter(|n| n.is_finite()).ok_or("not a number".to_string());
        match what {
            "pause" => {
                if value == "no" && self.mpv.get_prop("eof-reached").as_deref() == Some("yes") {
                    self.mpv.command(&["seek", "0", "absolute"])?;
                }
                // (Said while the next one is still on its way, it's for that one.)
                self.now().paused = value != "no";
                self.hushed.store(value != "no", Ordering::SeqCst);
                self.mpv.set_prop("pause", if value == "no" { "no" } else { "yes" })
            }
            "seek" => self.mpv.command(&["seek", &number()?.to_string(), "absolute+exact"])?,
            "scrub" => self.mpv.command(&["seek", &number()?.to_string(), "absolute+keyframes"])?,
            "speed" => self.mpv.set_prop("speed", &number()?.clamp(0.25, 4.0).to_string()),
            "aid" | "sid" if value == "no" || value.parse::<u32>().is_ok() => self.mpv.set_prop(what, value),
            "fill" => self.mpv.set_prop("panscan", if value == "yes" { "1" } else { "0" }),
            "close" | "next" | "prev" | "o" | "o-undo" | "autoplay" | "repeat" => self.message(app, &[format!("hz-{what}")]),
            _ => return Err(format!("Not something the player does: {what}")),
        }
        Ok(())
    }

    /// The engine's event loop, on its own thread.
    fn watch(self: Arc<Self>, app: &AppHandle) {
        let (mut last, mut last_save, mut told) = (Instant::now(), Instant::now(), Instant::now());
        #[cfg(mobile)]
        let mut at_end = false;
        let mut held = None;
        loop {
            let cutting = self.cutting().is_some();
            let ev = held.take().unwrap_or_else(|| self.mpv.wait(if cutting { 0.04 } else { 0.25 }));
            if cutting && told.elapsed() >= Duration::from_millis(40) {
                told = Instant::now();
                self.report_cut(app);
            }
            let elapsed = last.elapsed().as_secs_f64();
            if elapsed >= 0.25 {
                last = Instant::now();
                // A long gap means the PC was asleep, not that someone was watching.
                self.tick(elapsed.min(1.0), &mut last_save);
                #[cfg(mobile)]
                if !cutting {
                    self.report(app, &mut at_end);
                }
            }
            match ev {
                Ev::Shutdown => return,
                Ev::ClientMessage(mut args) => {
                    // Several tabs along, one right after the other: only the last one is opened.
                    let tab = |args: &[String]| args.len() == 3 && args[0] == "hz-tab";
                    while tab(&args) {
                        match self.mpv.wait(0.0) {
                            Ev::ClientMessage(next) if tab(&next) => args = next,
                            other => {
                                held = Some(other);
                                break;
                            }
                        }
                    }
                    self.message(app, &args)
                }
                // The very first video can open before mpv's own window exists.
                Ev::FileLoaded => {
                    let paused = {
                        let mut n = self.now();
                        n.loaded = true;
                        n.paused
                    };
                    // At the end of a video mpv pauses, and can do so again just as the next one is asked for. (One that
                    // waits was told so before it was opened. Said again here, it would stop one that was just started.)
                    if !paused && self.playing() && self.cutting().is_none() {
                        self.mpv.set_prop("pause", "no");
                    }
                    // mpv finds the subtitles next to a file by itself, but not next to where one was.
                    let file = self.now().file;
                    self.later(move |p, app| {
                        let Ok((path, Some(_))) = library::reach(&app.state::<Lib>(), file) else { return };
                        for s in subtitles(&path) {
                            if p.now().file == file {
                                let _ = p.mpv.command(&["sub-add", &s.to_string_lossy(), "auto"]);
                            }
                        }
                    });
                    let p = self.clone();
                    let _ = app.run_on_main_thread(move || p.refocus());
                }
                _ => {}
            }
        }
    }

    fn message(self: &Arc<Self>, app: &AppHandle, args: &[String]) {
        let (item, file) = {
            let n = self.now();
            (n.item, n.file)
        };
        match args.first().map(String::as_str) {
            Some("hz-thumb") => {
                if let Some(r) = thumbs::Req::parse(args) {
                    let _ = self.thumbs.send(thumbs::Ask::One(r));
                }
            }
            // The strip of little pictures under the video. Its first ones are from the sheet Hizou has already.
            Some("hz-strip") if item != 0 => {
                if let Some(r) = thumbs::StripReq::parse(args) {
                    self.later(move |p, app| {
                        let lib = app.state::<Lib>();
                        // (Closed or gone on meanwhile: nothing may open that file again.)
                        if p.now().item == item {
                            let sheet = lib.picture(&format!("sprite/{item}.jpg")).zip(lib.picture(&format!("sprite/{item}.vtt")));
                            let _ = p.thumbs.send(thumbs::Ask::Strip(r, sheet));
                        }
                    });
                }
            }
            Some("hz-strip-look") => {
                if let Some(at) = args.get(1).and_then(|a| a.parse().ok()) {
                    self.later(move |p, _| drop(p.thumbs.send(thumbs::Ask::Look(at))));
                }
            }
            Some("hz-strip-on") => {
                let _ = app.state::<Lib>().set_meta("strip", (args.get(1).map(String::as_str) == Some("no")).then_some("0"));
            }
            Some("hz-close") => self.close(app),
            Some("hz-next") => self.step(app, 1),
            Some("hz-prev") => self.step(app, -1),
            Some(m @ ("hz-tab" | "hz-tab-close")) => {
                let on = {
                    let n = self.now();
                    n.tabs.get(n.tab).map(|t| t.id)
                };
                // Without a number: the one in front.
                if let Some(id) = args.get(1).and_then(|a| a.parse().ok()).or(on) {
                    if m == "hz-tab" { self.wish(app, id, args.get(2).and_then(|a| a.parse().ok()).unwrap_or(0)) } else { self.close_tab(app, id) }
                }
            }
            Some("hz-tab-left") => self.shift(app, -1),
            Some("hz-tab-right") => self.shift(app, 1),
            Some("hz-tab-reopen") => {
                self.reopen(app);
            }
            Some("hz-tab-move") => {
                if let (Some(id), Some(to)) = (args.get(1).and_then(|a| a.parse().ok()), args.get(2).and_then(|a| a.parse().ok())) {
                    self.move_tab(app, id, to);
                }
            }
            Some(m @ ("hz-tab-others" | "hz-tab-after")) => {
                if let Some(id) = args.get(1).and_then(|a| a.parse().ok()) {
                    self.close_beside(app, id, m == "hz-tab-after");
                }
            }
            Some("hz-autoplay") => {
                let on = !self.autoplay.fetch_xor(true, Ordering::Relaxed);
                let _ = app.state::<Lib>().set_meta("autoplay", on.then_some("1"));
                self.tell(false);
                // This one is at its end already.
                if item != 0 && self.mpv.get_prop("eof-reached").as_deref() == Some("yes") {
                    self.ended(app);
                }
            }
            Some("hz-repeat") => {
                let on = !self.repeat.fetch_xor(true, Ordering::Relaxed);
                let _ = app.state::<Lib>().set_meta("repeat", on.then_some("1"));
                if self.cutting().is_none() {
                    self.mpv.set_prop("loop-file", if on { "inf" } else { "no" });
                    // This one is at its end already.
                    if on && item != 0 && self.mpv.get_prop("eof-reached").as_deref() == Some("yes") {
                        let _ = self.mpv.command(&["seek", "0", "absolute"]);
                        self.mpv.set_prop("pause", "no");
                    }
                }
                self.tell(false);
            }
            // Only if it's still the video in front that ended.
            Some("hz-ended") if item != 0 && args.get(1) == self.mpv.get_prop("path").as_ref() => self.ended(app),
            Some(m @ ("hz-o" | "hz-o-undo")) if item != 0 => {
                let _ = library::bump_o(&app.state::<Lib>(), item, m == "hz-o");
                library::changed(app, item);
                self.tell(false);
            }
            #[cfg(desktop)]
            Some("hz-fullscreen") => {
                if let Some(w) = app.get_webview_window("main") {
                    let on = !w.is_fullscreen().unwrap_or(false);
                    self.now().made_fullscreen = on;
                    let _ = w.set_fullscreen(on);
                }
            }
            Some("hz-hide") => crate::hide_now(app),
            Some("hz-doga") if file != 0 => {
                self.close(app);
                if let Err(e) = library::on_disk(&app.state::<Lib>(), file).and_then(|p| open_in_doga(&p)) {
                    let _ = app.emit("notice", e);
                }
            }
            _ => {}
        }
    }
}

/// What the engine opens for a file, once it's clear that it really is a video.
fn source(lib: &Lib, file: i64) -> Result<String, String> {
    let (path, sealed) = library::reach(lib, file)?;
    read(lib, file, &path, sealed.is_some()).inspect_err(|_| crate::trouble::play())
}

fn read(lib: &Lib, file: i64, path: &Path, sealed: bool) -> Result<String, String> {
    let good = if sealed {
        crate::media::genuine_in(crate::secure::open(lib, file)?)
    } else if path.is_file() {
        crate::media::genuine(path)
    } else {
        return Err(format!("This file isn't there any more: {}", path.display()));
    };
    if !good {
        return Err(format!("Hizou can't play this. It can't be opened, or isn't really a video: {}", path.display()));
    }
    Ok(if sealed { format!("{}://{file}", crate::secure::PROTOCOL) } else { path.to_string_lossy().into_owned() })
}

/// Subtitle files whose name starts like the video's.
fn subtitles(video: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(stem)) = (video.parent(), video.file_stem().map(|s| s.to_string_lossy().to_lowercase())) else { return Vec::new() };
    let fits = |p: &PathBuf| p.extension().is_some_and(|e| ["srt", "ass", "ssa", "vtt", "sup"].contains(&&*e.to_string_lossy().to_lowercase())) && p.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with(&stem));
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(fits).take(20).collect()
}

fn doga() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join(r"Programs\Doga\doga.exe")).filter(|p| p.is_file())
}

pub fn open_in_doga(path: &Path) -> Result<(), String> {
    let exe = doga().ok_or("Dōga isn't installed.")?;
    std::process::Command::new(exe).arg(path).spawn().map(|_| ()).map_err(|e| format!("Couldn't open Dōga: {e}"))
}

/// A part of a picture that was turned clockwise by so many quarters, in the picture before that.
fn unturned([x, y, w, h]: [f64; 4], turn: i32) -> [f64; 4] {
    match turn.rem_euclid(4) {
        1 => [y, 1.0 - x - w, h, w],
        2 => [1.0 - x - w, 1.0 - y - h, w, h],
        3 => [1.0 - y - h, x, h, w],
        _ => [x, y, w, h],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now(playing: i64, tabs: &[&[i64]]) -> Now {
        let tabs = tabs.iter().enumerate().map(|(i, q)| Tab { id: i as u64, queue: q.to_vec(), at: 0, left: None, known: None }).collect();
        Now { tabs, file: playing, item: playing + 100, pos: 42.0, dur: 100.0, seen: 30.0, counted: true, ..Default::default() }
    }

    #[test]
    fn a_tab_remembers_where_its_own_video_was_left() {
        let mut n = now(1, &[&[1, 2]]);
        assert_eq!(n.put_down(), 101);
        let l = n.tabs[0].left.expect("it's the same video");
        assert_eq!((l.pos, l.seen, l.counted), (42.0, 30.0, true));
        // Put down already: nothing more to remember, and nothing is lost.
        n.pos = 7.0;
        assert_eq!(n.put_down(), 0);
        assert_eq!(n.tabs[0].left.unwrap().pos, 42.0);
    }

    /// The phone has one tab, and swiping puts a new one in its place before the old video is put down.
    #[test]
    fn the_next_video_does_not_begin_where_the_last_one_was() {
        let mut n = now(1, &[&[2, 3]]);
        assert_eq!(n.put_down(), 101);
        assert!(n.tabs[0].left.is_none());
    }

    fn order(n: &Now) -> (Vec<u64>, Option<u64>) {
        (n.tabs.iter().map(|t| t.id).collect(), n.tabs.get(n.tab).map(|t| t.id))
    }

    #[test]
    fn moving_a_tab_leaves_the_same_one_in_front() {
        let mut n = now(1, &[&[1], &[2], &[3], &[4]]);
        n.tab = 1;
        assert!(n.reorder(1, 3));
        assert_eq!(order(&n), (vec![0, 2, 3, 1], Some(1)));
        assert!(n.reorder(0, 2));
        assert_eq!(order(&n), (vec![2, 3, 0, 1], Some(1)));
        // Too far is the end, and where it is already is no move.
        assert!(n.reorder(2, 99) && !n.reorder(2, 3) && !n.reorder(77, 0));
        assert_eq!(order(&n), (vec![3, 0, 1, 2], Some(1)));
    }

    #[test]
    fn a_closed_tab_comes_back_where_it_was() {
        let mut n = now(1, &[&[1], &[2], &[3]]);
        n.tab = 2;
        n.take_out(1);
        assert_eq!(order(&n), (vec![0, 2], Some(2)));
        n.take_out(0);
        assert_eq!(order(&n), (vec![2], Some(2)));
        assert_eq!(n.bring_back(), Some(0));
        assert_eq!(n.bring_back(), Some(1));
        assert_eq!(order(&n), (vec![0, 1, 2], Some(2)));
        assert_eq!(n.bring_back(), None);
    }

    #[test]
    fn a_video_that_is_open_again_does_not_come_back_twice() {
        let mut n = now(1, &[&[1], &[2]]);
        n.take_out(1);
        n.tabs.push(Tab { id: 9, queue: vec![2], at: 0, left: None, known: None });
        assert_eq!(n.bring_back(), None);
        assert_eq!(order(&n).0, vec![0, 9]);
    }

    #[test]
    fn only_so_many_closed_ones_are_kept() {
        let files: Vec<Vec<i64>> = (1..=30).map(|f| vec![f]).collect();
        let mut n = now(1, &files.iter().map(Vec::as_slice).collect::<Vec<_>>());
        for id in 0..30 {
            n.take_out(id);
        }
        assert_eq!((n.closed.len(), n.tabs.len(), n.tab), (MOST_CLOSED, 0, 0));
        assert_eq!(n.bring_back(), Some(29));
        assert_eq!(order(&n), (vec![29], Some(29)));
    }

    #[test]
    fn a_paused_video_is_written_down_once() {
        let mut n = now(1, &[&[1]]);
        n.unsaved = 3.0;
        assert_eq!(n.to_save(), Some((101, 42.0, 3.0)));
        assert_eq!(n.to_save(), None, "nothing has changed since");
        // Moved along while it stands still.
        n.pos = 60.0;
        assert_eq!(n.to_save(), Some((101, 60.0, 0.0)));
        assert_eq!(n.to_save(), None);
        n.unsaved = 0.25;
        assert_eq!(n.to_save(), Some((101, 60.0, 0.25)));
        // Nobody watched this one.
        let mut n = Now { seen: 0.0, ..now(1, &[&[1]]) };
        assert_eq!(n.to_save(), None);
    }

    #[test]
    fn closing_a_tab_tries_every_other_one() {
        let mut n = now(1, &[&[1], &[2], &[3], &[4]]);
        n.tab = 1;
        // Each that can't be opened goes, and the one that's closing stays in front until then.
        for next in [2, 3, 0] {
            assert_eq!(n.beside(1), Some(next));
            n.drop_tab(next);
            assert_eq!(order(&n).1, Some(1));
        }
        assert_eq!(n.beside(1), None);
    }

    #[test]
    fn a_short_clip_that_repeats_starts_at_its_beginning() {
        assert!(resumes(12.0, 30.0, false) && !resumes(12.0, 30.0, true));
        assert!(resumes(600.0, 5400.0, true), "a film goes on where it was");
        assert!(!resumes(3.0, 30.0, false) && !resumes(29.0, 30.0, false));
    }

    /// The real engine, without a window or sound.
    fn engine() -> Mpv {
        let m = Mpv::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../vendor/mpv/libmpv-2.dll")).unwrap();
        for (k, v) in [("config", "no"), ("vo", "null"), ("ao", "null"), ("idle", "yes"), ("keep-open", "yes")] {
            m.opt(k, v);
        }
        m.initialize().unwrap();
        m
    }

    fn opened(m: &Mpv, path: &Path) {
        m.command(&["loadfile", &path.to_string_lossy(), "replace"]).unwrap();
        let end = Instant::now() + Duration::from_secs(20);
        while !matches!(m.wait(0.1), Ev::FileLoaded) {
            assert!(Instant::now() < end, "it never opened");
        }
    }

    fn videos(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("hizou-player-{name}-{}", std::process::id()));
        let small: &[&str] = &["-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac"];
        let two = crate::cut::tests::make(&dir, "two.mp4", &[&["-map", "0:v", "-map", "1:a", "-map", "1:a"], small].concat());
        let one = crate::cut::tests::make(&dir, "one.mp4", &[small, &["-t", "3"]].concat());
        (dir, two, one)
    }

    #[test]
    fn sound_that_was_off_in_one_video_is_there_in_the_next() {
        let (dir, two, one) = videos("sound");
        let m = engine();
        before(&m, 0.0, false, false);
        opened(&m, &two);
        // As with B: the second track, and then none.
        let sound = |m: &Mpv| m.get_prop("current-tracks/audio/id");
        m.command(&["cycle", "aid"]).unwrap();
        assert_eq!(sound(&m).as_deref(), Some("2"));
        m.command(&["cycle", "aid"]).unwrap();
        assert_eq!(sound(&m), None);
        before(&m, 0.0, false, false);
        opened(&m, &one);
        assert_eq!(sound(&m).as_deref(), Some("1"), "the next one isn't silent");
        drop(m);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_repeating_video_starts_over_and_never_ends() {
        let (dir, _, one) = videos("repeat");
        let m = engine();
        let at = |m: &Mpv| m.get_prop("time-pos").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
        // It begins two seconds in, and the next round is the whole of it.
        before(&m, 2.0, false, true);
        opened(&m, &one);
        let (end, mut last, mut rounds, mut first) = (Instant::now() + Duration::from_secs(20), 0.0, 0, f64::MAX);
        while rounds < 2 && Instant::now() < end {
            m.wait(0.02);
            let now = at(&m);
            if now + 0.5 < last {
                rounds += 1;
                first = first.min(now);
            }
            last = now;
            assert_ne!(m.get_prop("eof-reached").as_deref(), Some("yes"));
        }
        assert!(rounds == 2 && first < 0.5, "{rounds} rounds, from {first}");
        // The next one is only put in front, without playing.
        before(&m, 0.0, true, false);
        opened(&m, &one);
        std::thread::sleep(Duration::from_millis(400));
        assert!(at(&m) < 0.05 && m.get_prop("loop-file").as_deref() == Some("no"), "{}", at(&m));
        drop(m);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn watched_to_the_end_begins_anew() {
        let mut n = now(1, &[&[1]]);
        n.pos = 99.0;
        n.put_down();
        assert!(n.tabs[0].left.is_none());
    }
}
