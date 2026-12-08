//! The built-in player: a small Dōga. libmpv draws into a child window that covers Hizou's, and
//! the controls (player/player.lua) are drawn by mpv itself, so they never lag behind the video.
//!
//! This side keeps the queue and does the counting: a play is recorded once enough of the video has
//! really been watched (20 seconds, or 30% of a short clip), together with the time spent and where
//! you stopped.

use crate::db::{self, Lib, SRC_HIZOU};
use crate::mpv::{Ev, Mpv};
use crate::{library, thumbs, win};
use rusqlite::params;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

#[derive(Default)]
struct Now {
    queue: Vec<i64>,
    at: usize,
    /// The file and item playing; 0 when the player is closed.
    file: i64,
    item: i64,
    pos: f64,
    dur: f64,
    /// Seconds watched since opening, and the part of them not saved yet.
    seen: f64,
    unsaved: f64,
    counted: bool,
    /// The window was made fullscreen by the player, so closing undoes it.
    made_fullscreen: bool,
}

pub struct Player {
    mpv: Arc<Mpv>,
    stage: isize,
    parent: isize,
    thumbs: Sender<thumbs::Req>,
    now: Mutex<Now>,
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

pub fn get(app: &AppHandle) -> Option<Arc<Player>> {
    app.state::<Slot>().0.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Creates the stage and the engine. Call on the main thread.
pub fn start(app: &AppHandle) -> Result<Arc<Player>, String> {
    if let Some(p) = get(app) {
        return Ok(p);
    }
    let window = app.get_webview_window("main").ok_or("no window")?;
    let parent = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    let dll = find(app, "libmpv-2.dll", "../vendor/mpv/libmpv-2.dll").ok_or("libmpv-2.dll is missing from Hizou's folder.")?;
    let script = find(app, "player/player.lua", "player/player.lua").ok_or("player.lua is missing from Hizou's folder.")?;
    let stage = win::create_stage(parent);
    let mpv = Mpv::load(&dll)?;
    configure(&mpv, stage, &script, &app.state::<Lib>().dir);
    mpv.initialize()?;
    let mpv = Arc::new(mpv);
    let thumbs = thumbs::spawn(mpv.clone(), dll);
    let player = Arc::new(Player { mpv, stage, parent, thumbs, now: Mutex::default() });
    *app.state::<Slot>().0.lock().unwrap_or_else(|e| e.into_inner()) = Some(player.clone());
    let (app, p) = (app.clone(), player.clone());
    std::thread::spawn(move || p.watch(&app));
    Ok(player)
}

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
}

impl Player {
    fn now(&self) -> std::sync::MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Fullscreen only because of the video.
    pub fn made_fullscreen(&self) -> bool {
        self.now().made_fullscreen
    }

    /// Picture and sound stop right now. `close` does the rest.
    pub fn hush(&self) {
        let _ = self.mpv.command(&["stop"]);
    }

    /// Is a video open?
    pub fn playing(&self) -> bool {
        self.now().file != 0
    }

    /// Plays `queue[at]`, from `from` seconds or else where it was left. Call on the main thread.
    pub fn open(&self, app: &AppHandle, queue: Vec<i64>, at: usize, from: Option<f64>) -> Result<(), String> {
        self.leave(app);
        {
            let mut n = self.now();
            n.queue = queue;
            n.at = at;
        }
        self.load(app, from)?;
        win::fit_stage(self.parent, self.stage, true);
        win::enable_interface(self.parent, self.stage, false);
        win::focus_stage(self.stage);
        Ok(())
    }

    fn load(&self, app: &AppHandle, from: Option<f64>) -> Result<(), String> {
        let lib = app.state::<Lib>();
        let file = {
            let n = self.now();
            *n.queue.get(n.at).ok_or("Nothing to play.")?
        };
        let (item, path) = library::file_path(&lib, file)?;
        if !path.is_file() {
            return Err(format!("This file isn't there any more: {}", path.display()));
        }
        if !crate::media::genuine(&path) {
            return Err(format!("Hizou can't play this. It can't be opened, or isn't really a video: {}", path.display()));
        }
        let (resume, dur): (f64, f64) = lib
            .db()
            .query_row("select i.resume, coalesce(f.dur,0) from files f join items i on i.id=f.item_id where f.id=?1", [file], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(db::err)?;
        let resumed = from.is_none() && resume > 5.0 && (dur <= 0.0 || resume < dur * 0.95);
        let start = from.unwrap_or(if resumed { resume } else { 0.0 });
        {
            let mut n = self.now();
            *n = Now { queue: std::mem::take(&mut n.queue), at: n.at, made_fullscreen: n.made_fullscreen, file, item, pos: start, dur, ..Default::default() };
        }
        self.mpv.set_prop("start", &if start > 0.0 { format!("{start:.3}") } else { "none".into() });
        self.mpv.set_prop("speed", "1");
        self.mpv.set_prop("pause", "no");
        self.mpv.command(&["loadfile", &path.to_string_lossy(), "replace"])?;
        self.tell(app, resumed);
        Ok(())
    }

    /// Sends the controls what they show about this video.
    fn tell(&self, app: &AppHandle, resumed: bool) {
        let lib = app.state::<Lib>();
        let (file, at, total) = {
            let n = self.now();
            (n.file, n.at, n.queue.len())
        };
        let info = {
            let db = lib.db();
            let marks = db
                .prepare("select m.at,m.title from markers m join files f on f.item_id=m.item_id where f.id=?1 order by m.at")
                .and_then(|mut s| s.query_map([file], |r| Ok(serde_json::json!({ "t": r.get::<_, f64>(0)?, "name": r.get::<_, String>(1)? })))?.collect::<Result<Vec<_>, _>>())
                .unwrap_or_default();
            db.query_row(
                "select coalesce(i.title,f.name),(select count(*) from plays p where p.item_id=i.id),(select count(*) from os o where o.item_id=i.id)
                 from files f join items i on i.id=f.item_id where f.id=?1",
                [file],
                |r| {
                    Ok(serde_json::json!({ "title": r.get::<_, String>(0)?, "plays": r.get::<_, i64>(1)?, "o": r.get::<_, i64>(2)?,
                        "index": at + 1, "total": total, "marks": marks, "resumed": resumed, "doga": doga().is_some() }))
                },
            )
        };
        if let Ok(v) = info {
            let _ = self.mpv.command(&["script-message-to", "player", "hz-info", &v.to_string()]);
        }
    }

    /// Writes down where this video was left and how long it was watched.
    fn save(&self, app: &AppHandle) {
        let (item, resume, unsaved) = {
            let mut n = self.now();
            if n.item == 0 || (n.unsaved == 0.0 && n.seen == 0.0) {
                return;
            }
            let finished = n.dur > 0.0 && n.pos > n.dur * 0.95;
            (n.item, if finished || n.pos < 5.0 { 0.0 } else { n.pos }, std::mem::take(&mut n.unsaved))
        };
        let _ = app.state::<Lib>().db().execute("update items set resume=?2, watched=watched+?3 where id=?1", params![item, resume, unsaved]);
    }

    /// The end of one video, whether by closing or by going to the next.
    pub fn leave(&self, app: &AppHandle) {
        self.save(app);
        let item = std::mem::take(&mut self.now().item);
        if item != 0 {
            library::changed(app, item);
        }
    }

    pub fn close(self: &Arc<Self>, app: &AppHandle) {
        self.leave(app);
        let full = {
            let mut n = self.now();
            n.file = 0;
            std::mem::take(&mut n.made_fullscreen)
        };
        let _ = self.mpv.command(&["stop"]);
        let _ = self.thumbs.send(thumbs::Req::none());
        let (p, a) = (self.clone(), app.clone());
        let _ = app.run_on_main_thread(move || {
            win::enable_interface(p.parent, p.stage, true);
            win::hide_stage(p.stage);
            if let Some(w) = a.get_webview_window("main") {
                if full {
                    let _ = w.set_fullscreen(false);
                }
                let _ = w.set_focus();
                // That does nothing for the keyboard when the window is in front already.
                win::focus_window(p.parent);
                let _ = AsRef::<tauri::Webview>::as_ref(&w).set_focus();
            }
            let _ = a.emit("player-closed", ());
        });
    }

    /// Follows the main window's size.
    pub fn fit(&self, fullscreen: bool) {
        let _ = self.mpv.command(&["script-message-to", "player", "hz-full", if fullscreen { "yes" } else { "no" }]);
        if self.now().file != 0 {
            win::fit_stage(self.parent, self.stage, false);
        }
    }

    pub fn refocus(&self) {
        if self.now().file != 0 {
            win::focus_stage(self.stage);
        }
    }

    fn step(self: &Arc<Self>, app: &AppHandle, by: isize) {
        self.leave(app);
        let (from, file) = {
            let n = self.now();
            (n.at, n.file)
        };
        // Past files that are gone, but not for ever: a drive may be off.
        for _ in 0..50 {
            {
                let mut n = self.now();
                match n.at.checked_add_signed(by).filter(|i| *i < n.queue.len()) {
                    Some(i) => n.at = i,
                    None => break,
                }
            }
            if self.load(app, None).is_ok() {
                return;
            }
        }
        // Nothing more that way: carry on with the same video.
        let item = app.state::<Lib>().db().query_row("select item_id from files where id=?1", [file], |r| r.get(0)).unwrap_or(0);
        let mut n = self.now();
        n.at = from;
        n.item = item;
    }

    fn tick(&self, app: &AppHandle, elapsed: f64, last_save: &mut Instant) {
        let num = |p: &str| self.mpv.get_prop(p).and_then(|v| v.parse::<f64>().ok());
        if self.now().item == 0 {
            return;
        }
        let moving = self.mpv.get_prop("core-idle").as_deref() == Some("no");
        let (pos, dur) = (num("time-pos"), num("duration"));
        let count = {
            let mut n = self.now();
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
            let _ = app.state::<Lib>().db().execute("insert into plays(item_id,at,src) values(?1,?2,?3)", [item, db::now(), SRC_HIZOU]);
            library::changed(app, item);
            self.tell(app, false);
        }
        if last_save.elapsed() > Duration::from_secs(5) {
            *last_save = Instant::now();
            self.save(app);
        }
    }

    /// The engine's event loop, on its own thread.
    fn watch(self: Arc<Self>, app: &AppHandle) {
        let (mut last, mut last_save) = (Instant::now(), Instant::now());
        loop {
            let ev = self.mpv.wait(0.25);
            let elapsed = last.elapsed().as_secs_f64();
            if elapsed >= 0.25 {
                last = Instant::now();
                // A long gap means the PC was asleep, not that someone was watching.
                self.tick(app, elapsed.min(1.0), &mut last_save);
            }
            match ev {
                Ev::Shutdown => return,
                Ev::ClientMessage(args) => self.message(app, &args),
                // The very first video can open before mpv's own window exists.
                Ev::FileLoaded => {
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
                    let _ = self.thumbs.send(r);
                }
            }
            Some("hz-close") => self.close(app),
            Some("hz-next") => self.step(app, 1),
            Some("hz-prev") => self.step(app, -1),
            Some(m @ ("hz-o" | "hz-o-undo")) if item != 0 => {
                let _ = library::bump_o(&app.state::<Lib>(), item, m == "hz-o");
                library::changed(app, item);
                self.tell(app, false);
            }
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
                if let Err(e) = library::file_path(&app.state::<Lib>(), file).and_then(|(_, p)| open_in_doga(&p)) {
                    let _ = app.emit("notice", e);
                }
            }
            _ => {}
        }
    }
}

fn doga() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join(r"Programs\Doga\doga.exe")).filter(|p| p.is_file())
}

pub fn open_in_doga(path: &Path) -> Result<(), String> {
    let exe = doga().ok_or("Dōga isn't installed.")?;
    std::process::Command::new(exe).arg(path).spawn().map(|_| ()).map_err(|e| format!("Couldn't open Dōga: {e}"))
}
