//! Hizou on the PC: the window, the commands and starting up.

use crate::{ai, clip, db, dupes, edit, files, folderhost, gate, import, kept, language, leave, library, media, player, safe, scan, secure, shutdown, tagger, tags, trash, trouble, turn, update, vault, win, winstate, words};
use crate::db::Lib;
use crate::problem_list::Problem;
use crate::problems::{self, note, Detail};
use crate::words::{fill, said, tr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};

/// Runs a long job off the UI thread, one at a time, reporting progress as "job" events.
fn job<T>(app: &AppHandle, work: impl FnOnce(&Lib, import::Progress) -> Result<T, String>) -> Result<T, String> {
    let lib = app.state::<Lib>();
    if lib.busy.swap(true, Ordering::SeqCst) {
        return Err("Hizou is still busy with the last job. Try again when it's done.".into());
    }
    struct Done<'a>(&'a AppHandle);
    impl Drop for Done<'_> {
        fn drop(&mut self) {
            self.0.state::<Lib>().busy.store(false, Ordering::SeqCst);
            let _ = self.0.emit("job", serde_json::Value::Null);
        }
    }
    let _done = Done(app);
    let last = Mutex::new((String::new(), Instant::now()));
    work(&lib, &|what, done, total| {
        // A few updates a second are plenty.
        let mut l = last.lock().unwrap_or_else(|e| e.into_inner());
        if l.0 != what || l.1.elapsed() > Duration::from_millis(200) {
            *l = (what.to_string(), Instant::now());
            let _ = app.emit("job", serde_json::json!({ "what": what, "done": done, "total": total }));
            let made = std::mem::take(&mut *media::MADE.lock().unwrap_or_else(|e| e.into_inner()));
            if !made.is_empty() {
                let _ = app.emit("covers", made);
            }
        }
    })
}

#[tauri::command(async)]
fn import_stash(app: AppHandle, dir: String) -> Result<import::Report, String> {
    job(&app, |lib, p| {
        let done = import::run(lib, Path::new(&dir), p);
        // What it brought is ordinary files still, also if it didn't get to the end.
        secure::tidy(lib, &|w, a, b| p(w, a as usize, b as usize), &|| false)?;
        done
    })
    .inspect_err(|e| trouble::job(Problem::Stash, e))
}

/// Making covers steps aside and anything else finishes first, so folders can be added one after
/// another.
fn my_turn(app: &AppHandle) {
    media::YIELD.store(true, Ordering::Relaxed);
    while app.state::<Lib>().busy.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(50));
    }
    media::YIELD.store(false, Ordering::Relaxed);
}

#[tauri::command(async)]
fn find_duplicates(app: AppHandle) -> Result<usize, String> {
    my_turn(&app);
    job(&app, dupes::find).inspect_err(|e| trouble::job(Problem::Work, e))
}

#[tauri::command(async)]
fn scan(app: AppHandle) -> Result<scan::Summary, String> {
    my_turn(&app);
    let mut found = job(&app, scan::run).inspect_err(|e| trouble::job(Problem::Look, e));
    tagger::start(&app);
    if let Ok(s) = &mut found {
        s.remap = folderhost::missed(&app.state::<Lib>(), &s.offline);
    }
    found
}

#[tauri::command(async)]
fn make_media(app: AppHandle) -> Result<usize, String> {
    let made = job(&app, media::run);
    tagger::start(&app); // videos can be tagged once their length is known
    made
}

/// Loads the page again so newly added library folders can be shown.
#[tauri::command]
fn remap(window: WebviewWindow) {
    folderhost::start(&window);
}

// (Not on the window's thread, any of these: a drive that sleeps can take ten seconds to answer.)
#[tauri::command(async)]
fn play(app: AppHandle, queue: Vec<i64>, at: usize, from: Option<f64>, place: Option<player::Place>) -> Result<(), String> {
    let player = player::start(&app).inspect_err(|_| note(Problem::Player, Detail::None))?;
    player.open(&app, queue, at, from, place.unwrap_or(player::Place::Front))
}

/// The videos open in tabs.
#[tauri::command]
fn tabs_open(app: AppHandle) -> Vec<serde_json::Value> {
    player::get(&app).map(|p| p.tabs()).unwrap_or_default()
}

#[tauri::command(async)]
fn tab_show(app: AppHandle, id: u64) -> Result<(), String> {
    player::start(&app)?.show_tab(&app, id)
}

/// Does going to an open tab leave its video paused?
#[tauri::command(async)]
fn tabs_wait(lib: State<Lib>) -> bool {
    lib.meta(player::TABS_PLAY).is_none()
}

#[tauri::command(async)]
fn set_tabs_wait(app: AppHandle, lib: State<Lib>, on: bool) -> Result<(), String> {
    lib.set_meta(player::TABS_PLAY, (!on).then_some("1"))?;
    if let Some(p) = player::get(&app) {
        p.settings(&lib);
    }
    Ok(())
}

/// Closes one tab, or all of them.
#[tauri::command(async)]
fn tab_close(app: AppHandle, id: Option<u64>) {
    if let Some(p) = player::get(&app) {
        match id {
            Some(id) => p.close_tab(&app, id),
            None => p.close_all(&app),
        }
    }
}

/// Moves a tab to another place.
#[tauri::command]
fn tab_move(app: AppHandle, id: u64, to: usize) {
    if let Some(p) = player::get(&app) {
        p.move_tab(&app, id, to);
    }
}

/// Closes the other tabs, or only those after this one.
#[tauri::command(async)]
fn tab_close_beside(app: AppHandle, id: u64, after: bool) {
    if let Some(p) = player::get(&app) {
        p.close_beside(&app, id, after);
    }
}

/// Opens the tab again that was closed last. False if there's none.
#[tauri::command(async)]
fn tab_reopen(app: AppHandle) -> bool {
    player::get(&app).is_some_and(|p| p.reopen(&app))
}

/// The keyboard belongs to the player while a video is open, but the page under it can end up with it, as when Windows
/// comes back to Hizou. The page gives it back here, along with the key that was pressed.
#[tauri::command]
fn player_keys(app: AppHandle, key: Option<String>) {
    if let Some(p) = player::get(&app) {
        p.keys(key.as_deref());
    }
}

/// Called once the library is on screen: gets the playback engine ready.
#[tauri::command]
fn warm_player(app: AppHandle) -> Result<(), String> {
    player::start(&app).map(|_| ())
}

/// The gate is shut.
#[tauri::command]
fn close_now(window: WebviewWindow) {
    if CLOSING.load(Ordering::Relaxed) {
        let _ = window.destroy();
    }
}
static CLOSING: AtomicBool = AtomicBool::new(false);

/// Hizou is on its way out. A start that reaches this copy now would go with it, so it's kept, and
/// a new copy opens for it once this one is gone.
static QUITTING: AtomicBool = AtomicBool::new(false);
/// What that start asked for.
static AGAIN: Mutex<Option<Vec<String>>> = Mutex::new(None);
/// The last start this copy took in, and when. Windows hands a busy Hizou a start before an earlier
/// close, so one that came after the close counts as one while closing. An older one got its window.
static TAKEN: Mutex<Option<(u32, Vec<String>)>> = Mutex::new(None);
/// An update is replacing Hizou, and its setup opens the new one.
pub static REPLACED: AtomicBool = AtomicBool::new(false);

fn quitting() -> bool {
    QUITTING.load(Ordering::SeqCst)
}

/// Hizou is closing. `asked`: when that was asked for.
fn quit(asked: u32) {
    QUITTING.store(true, Ordering::SeqCst);
    if let Some((at, args)) = TAKEN.lock().unwrap_or_else(|e| e.into_inner()).take() {
        if win::came_after(at, asked) {
            keep_start(args);
        }
    }
}

fn keep_start(args: Vec<String>) {
    if !REPLACED.load(Ordering::SeqCst) {
        *AGAIN.lock().unwrap_or_else(|e| e.into_inner()) = Some(args);
    }
}

/// Opens the new copy for a start that came in while Hizou was closing.
fn again(app: &AppHandle) {
    QUITTING.store(true, Ordering::SeqCst);
    // Not while a new copy is just looking whether Hizou runs: it would find nobody and end (turn.rs).
    let turn = single().then(|| turn::Turn::take(&app.config().identifier));
    win::take_waiting();
    // Lets go of "Hizou is running", or the new copy would hand its start to this one again.
    tauri_plugin_single_instance::destroy(app);
    drop(turn);
    let Some(args) = AGAIN.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    if let Ok(exe) = std::env::current_exe() {
        if let Ok(new) = std::process::Command::new(exe).arg("--after").arg(std::process::id().to_string()).args(args).spawn() {
            win::may_come_forward(new.id());
        }
    }
}

/// Test copies have their own library, and only keep to one copy when a test asks.
fn single() -> bool {
    std::env::var_os("HIZOU_DATA").is_none() || std::env::var_os("HIZOU_TEST_SINGLE").is_some()
}

/// The title bar goes with the theme: the page sends the colour behind everything (red, green, blue).
#[tauri::command]
fn title_bar(window: WebviewWindow, color: [u8; 3]) {
    win::title_bar(window.hwnd().map_or(0, |h| h.0 as isize), color);
}

/// Hizou was asked to open its settings (`--settings`). Each time is answered once.
#[tauri::command]
fn wants_settings() -> bool {
    SETTINGS.swap(false, Ordering::Relaxed)
}
static SETTINGS: AtomicBool = AtomicBool::new(false);

/// The world the installer showed last (installer/src-tauri/src/main.rs).
fn installed_world() -> Option<String> {
    let w = std::fs::read_to_string(std::env::current_exe().ok()?.parent()?.join("world.txt")).ok()?;
    (!w.is_empty() && w.len() < 20 && w.bytes().all(|b| b.is_ascii_lowercase())).then_some(w)
}

/// A picture fills the screen (Panels.tsx). As with a video, the next start doesn't open like that.
static PICTURE: AtomicBool = AtomicBool::new(false);
/// The window is out of sight and still fullscreen. That ends once it's back.
static LATER: AtomicBool = AtomicBool::new(false);

/// Ends fullscreen. Windows would bring a minimized window back for that, so with F9 it waits until someone else does.
pub fn leave_full(w: &WebviewWindow) {
    if w.is_minimized().unwrap_or(false) {
        LATER.store(true, Ordering::SeqCst);
    } else {
        let _ = w.set_fullscreen(false);
    }
}

#[tauri::command(async)]
fn picture_full(window: WebviewWindow, on: bool) {
    // (Closing, Hizou stays as it is behind the gate.)
    if CLOSING.load(Ordering::SeqCst) {
        return;
    }
    PICTURE.store(on, Ordering::SeqCst);
    if on {
        LATER.store(false, Ordering::SeqCst);
        let _ = window.set_fullscreen(true);
    } else if window.is_fullscreen().unwrap_or(false) {
        leave_full(&window);
    }
}

/// F9: whatever is on screen goes away at once, and private folders lock. Nothing after it may bring the window back.
pub fn hide_now(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        win::cover_preview(w.hwnd().map_or(0, |h| h.0 as isize), true);
        let _ = w.minimize();
    }
    put_away(app);
}

/// Locks, and closes what's open. Whatever is on screen goes first.
pub fn put_away(app: &AppHandle) {
    leave::forget_unsaved(); // the page puts it away too
    if let Some(w) = app.get_webview_window("main").filter(|_| PICTURE.swap(false, Ordering::SeqCst)) {
        leave_full(&w);
    }
    // Nothing here waits for the database until it's all out of sight.
    let player = player::get(app);
    if let Some(p) = &player {
        p.hush();
        p.forget();
    }
    app.state::<Lib>().inside.store(false, Ordering::SeqCst);
    lock_library(app);
    // True if the gates are shut.
    let _ = app.emit("locked", app.state::<Lib>().gate_shut());
    if let Some(p) = player {
        p.close_all(app);
    }
}

/// Hands the keyboard on to a playing video. A moment later, and looked at again: what Windows and the page still do
/// about it comes first.
fn pass_the_keyboard_on(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        for wait in [10, 100, 400] {
            std::thread::sleep(std::time::Duration::from_millis(wait));
            let a = app.clone();
            let _ = app.run_on_main_thread(move || {
                let front = a.get_webview_window("main").and_then(|w| w.hwnd().ok()).is_some_and(|h| win::in_front(h.0 as isize));
                if let Some(p) = player::get(&a).filter(|_| front) {
                    p.refocus();
                }
            });
        }
    });
}

/// What `leave_full` put off.
fn back_in_sight(win: &tauri::Window) {
    if LATER.load(Ordering::SeqCst) && !win.is_minimized().unwrap_or(false) && LATER.swap(false, Ordering::SeqCst) {
        // Not from inside the message that says so.
        let win = win.clone();
        std::thread::spawn(move || win.set_fullscreen(false));
    }
}

#[tauri::command(async)]
fn hide(app: AppHandle) {
    hide_now(&app);
}

/// A tab goes on through the list it came from, which can have private videos in it. So they all close.
#[tauri::command(async)]
fn lock(app: AppHandle) {
    lock_library(&app);
    if let Some(p) = player::get(&app) {
        p.close_all(&app);
    }
}

fn lock_library(app: &AppHandle) {
    let lib = app.state::<Lib>();
    if lib.has_pin.load(Ordering::Relaxed) {
        lib.unlocked.store(false, Ordering::Relaxed);
    }
}

#[tauri::command(async)]
fn is_empty(lib: State<Lib>) -> bool {
    library::is_empty(&lib)
}

/// Answers nothing but the gate while that's shut.
fn gated(handler: impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static) -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    move |invoke| {
        if gate::refuses(&invoke.message.webview_ref().state::<Lib>(), invoke.message.command()) {
            invoke.resolver.reject("The gates are shut.");
            return true;
        }
        handler(invoke)
    }
}

fn data_dir() -> PathBuf {
    // Tests point this somewhere else, so they never touch the real library.
    std::env::var_os("HIZOU_DATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("Hizou")))
        .expect("no APPDATA folder")
}

/// Opens the encrypted library with the keys the password gave, and does what otherwise happens when
/// Hizou starts. A damaged or missing one can be put back.
pub fn open_vault(app: &AppHandle, lib: &Lib, keys: std::sync::Arc<vault::Keys>) -> Result<(), String> {
    let mut damaged = false;
    if let Err(e) = lib.enter(keys.clone(), false) {
        damaged = true;
        if e != db::GONE && !db::damaged(&e) {
            return Err(e);
        }
        if lib.opens_backup(&keys) == Some(false) {
            return Err(format!("That opens the key file vault.key, but not this library or its backup. The key file belongs to another vault. Copy the right one from your vault folder to {} and start Hizou again.", lib.dir.display()));
        }
        let backup = db::newest_backup(&lib.dir, true);
        let ask = match backup.as_ref().and_then(|p| p.file_stem()) {
            Some(n) => fill("Hizou's encrypted library is damaged or missing.\n\nPut back the backup from {day}? Plays, tags and other changes since then will be missing. Your encrypted files aren't touched, and Hizou finds the ones that came after by itself.", &[("day", &n.to_string_lossy().replace("library-", ""))]),
            None => tr("Hizou's encrypted library is missing, and there is no backup of it.\n\nStart with an empty one? Your encrypted files aren't touched. Choose your vault folder under Maximum security in the settings, and Hizou fills the library in again from the files."),
        };
        if !win::message(&ask, true) {
            return Err(e);
        }
        if backup.is_some() { lib.enter_restored(keys)? } else { lib.enter(keys, true)? }
    }
    trouble::unlocked(lib);
    if damaged {
        trouble::library(Problem::LibraryDamaged);
    }
    if let Some(p) = player::get(app) {
        p.settings(lib);
    }
    let (dir, keys) = (lib.dir.clone(), lib.keys());
    std::thread::spawn(move || Lib::daily_backup(&dir, keys).inspect_err(|_| trouble::library(Problem::Backup)));
    secure::wake(app);
    Ok(())
}

/// The library. If it can't be opened, Hizou says why and closes. A damaged one can be put back from
/// the newest backup.
fn open_library(dir: &Path) -> Lib {
    let sorry = |e: String| -> ! {
        trouble::library(Problem::LibraryOpen);
        problems::finish();
        win::message(&fill("Hizou can't open its library, so it has to close.\n\n{e}\n\nThe library is in {path}", &[("e", &said(&e)), ("path", &dir.display())]), false);
        std::process::exit(1)
    };
    match Lib::open(dir) {
        Ok(lib) => lib,
        Err(e) if db::damaged(&e) => {
            trouble::library(Problem::LibraryDamaged);
            let Some(day) = db::newest_backup(dir, false).and_then(|p| Some(p.file_stem()?.to_string_lossy().replace("library-", ""))) else { sorry(e) };
            if !win::message(&fill("Hizou's library is damaged or missing.\n\nPut back the backup from {day}? Plays, tags and other changes since then will be missing. Your videos and images aren't touched, and a damaged library is kept.", &[("day", &day)]), true) {
                problems::finish();
                std::process::exit(1)
            }
            Lib::restore(dir).unwrap_or_else(|e| sorry(e))
        }
        Err(e) => sorry(e),
    }
}

pub fn run() {
    // The tagger's own process (ai.rs).
    let mut args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() == 3 && args[0] == "--tagger" {
        if let Err(e) = ai::worker(Path::new(&args[1]), Path::new(&args[2])) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    words::start(&data_dir(), None);
    if win::refuses() {
        std::process::exit(1);
    }
    // Started for someone who opened Hizou while it was closing (again): the old copy finishes first.
    if args.len() >= 2 && args[0] == "--after" {
        if let Some(pid) = args[1].to_str().and_then(|p| p.parse().ok()) {
            win::wait_for(pid);
        }
        args.drain(..2);
    }
    SETTINGS.store(args.iter().any(|a| a == "--settings"), Ordering::Relaxed);
    let mut builder = tauri::Builder::default();
    // Opening Hizou again brings up the one already running. Test copies do that
    // (single) under a name of their own, so they never reach the real Hizou.
    let mut context = tauri::generate_context!();
    if std::env::var_os("HIZOU_DATA").is_some() {
        context.config_mut().identifier.push_str(".test");
    }
    // Until this copy has handed over or is the running one (turn.rs).
    let turn = single().then(|| turn::Turn::take(&context.config().identifier));
    if turn.is_some() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if quitting() {
                keep_start(args.into_iter().skip(1).collect());
                return;
            }
            *TAKEN.lock().unwrap_or_else(|e| e.into_inner()) = Some((win::now(), args.iter().skip(1).cloned().collect()));
            if args.iter().skip(1).any(|a| a == "--settings") {
                SETTINGS.store(true, Ordering::Relaxed);
                // A video would be in front of them.
                if let Some(p) = player::get(app).filter(|p| p.playing()) {
                    p.close(app);
                }
                let _ = app.emit("settings", ());
            }
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                if let Ok(h) = w.hwnd() {
                    win::unhide(h.0 as isize);
                }
                let _ = w.set_focus();
            }
        }));
    }
    builder
        .plugin(tauri_plugin_dialog::init())
        .manage(player::Slot::default())
        // With a vault the page gets its pictures here: they're only ever decrypted in memory.
        .register_asynchronous_uri_scheme_protocol("vault", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || responder.respond(secure::answer(&app.state::<Lib>(), &request)));
        })
        .plugin(tauri::plugin::Builder::<tauri::Wry, ()>::new("navigation-guard").on_navigation(|_, url| folderhost::allowed_navigation(url)).build())
        .setup(move |app| {
            drop(turn);
            // First, so whatever fails from here on is noted.
            trouble::early(&data_dir());
            let new = !data_dir().join("library.db").exists();
            app.manage(open_library(&data_dir()));
            trouble::as_chosen(&app.state::<Lib>());
            secure::serve_from(app.handle());
            player::find_engine(app.handle());
            if !app.state::<Lib>().waiting() {
                edit::tidy_up(&app.state::<Lib>());
                std::thread::spawn(|| Lib::daily_backup(&data_dir(), None).inspect_err(|_| trouble::library(Problem::Backup)));
            }
            let config = app.config().app.windows.iter().find(|w| w.label == "main").cloned().expect("main window config");
            let mut builder = tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?;
            // The tests drive Hizou through WebView2's DevTools port, only with a test library.
            let port = std::env::var("HIZOU_E2E_PORT").ok().filter(|p| std::env::var_os("HIZOU_DATA").is_some() && p.parse::<u16>().is_ok());
            if let Some(port) = port {
                builder = builder.additional_browser_args(&format!("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --remote-debugging-port={port}"));
            }
            if std::env::var_os("HIZOU_DATA").is_some() {
                builder = builder.data_directory(data_dir().join("webview"));
            }
            // A new install starts in the world its installer showed.
            if let Some(w) = installed_world().filter(|_| new) {
                builder = builder.initialization_script(format!("window.hizouWorld = '{w}'"));
            }
            // What's typed into Hizou is nobody's to keep.
            let win = builder.general_autofill_enabled(false).build()?;
            // The simpler drawing: the taskbar has no room for the shelves.
            let _ = win.set_icon(tauri::include_image!("icons/window.png"));
            win::keep_title_bar(win.hwnd().map_or(0, |h| h.0 as isize));
            winstate::restore(&win);
            let own = app.handle().clone();
            let _ = win::AT_SHUTDOWN.set(Box::new(move || winstate::save(&own)));
            // (More patience than for a close: everything on the PC ends at once then.)
            let own = win.clone();
            shutdown::listen(win.hwnd().map_or(0, |h| h.0 as isize), move || leave::ask(&own, Duration::from_secs(10)));
            let own = app.handle().clone();
            let _ = win::AT_KEYBOARD.set(Box::new(move || pass_the_keyboard_on(&own)));
            winstate::show_anyway(&win, quitting);
            folderhost::start(&win);
            update::start(app.handle());
            Ok(())
        })
        .on_window_event(|win, event| match event {
            tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => {
                let player = player::get(win.app_handle());
                winstate::track(win, player.as_ref().is_some_and(|p| p.made_fullscreen()) || PICTURE.load(Ordering::SeqCst) || LATER.load(Ordering::SeqCst));
                back_in_sight(win);
                if let Some(p) = player {
                    p.fit(win.is_fullscreen().unwrap_or(false));
                }
            }
            tauri::WindowEvent::Focused(true) if !win.is_minimized().unwrap_or(false) => {
                win::cover_preview(win.hwnd().map_or(0, |h| h.0 as isize), false);
                back_in_sight(win);
                if let Some(p) = player::get(win.app_handle()) {
                    p.refocus();
                }
            }
            tauri::WindowEvent::CloseRequested { api, .. } if files::WORKING.load(Ordering::SeqCst) => {
                win::close_asked();
                api.prevent_close();
                let _ = win.emit("notice", files::WAIT);
            }
            tauri::WindowEvent::CloseRequested { api, .. } if leave::unsaved_now() => {
                win::close_asked();
                api.prevent_close();
                if let Some(w) = win.get_webview_window("main") {
                    leave::ask(&w, Duration::from_secs(1));
                }
            }
            tauri::WindowEvent::CloseRequested { api, .. } => {
                quit(win::close_asked());
                media::STOP.store(true, Ordering::Relaxed);
                let playing = player::get(win.app_handle()).is_some_and(|p| p.playing());
                if let Some(p) = player::get(win.app_handle()) {
                    p.leave();
                }
                // The gate falls shut first, unless a video covers it. The page says when it has
                // (close_now), and a page that doesn't answer is closed anyway.
                let covered = playing || win.is_minimized().unwrap_or(true) || !win.is_visible().unwrap_or(false);
                if !covered && !CLOSING.swap(true, Ordering::Relaxed) && win.emit("closing", ()).is_ok() {
                    api.prevent_close();
                    let win = win.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(450));
                        let _ = win.destroy();
                    });
                }
            }
            tauri::WindowEvent::Destroyed | tauri::WindowEvent::Focused(false) => winstate::save(win.app_handle()),
            _ => {}
        })
        .invoke_handler(gated(tauri::generate_handler![
            gate::gate_shut,
            gate::gate_enter,
            gate::gate_close,
            gate::gate_set,
            secure::vault_status,
            secure::vault_begin,
            secure::vault_confirm,
            secure::vault_folder,
            secure::vault_guard,
            secure::vault_encrypt,
            edit::edit_source,
            edit::edit_save,
            edit::edit_older,
            edit::edit_older_picture,
            edit::edit_bring_back,
            trouble::problem_log,
            trouble::problem_clear,
            trouble::problem_record,
            trouble::problem_page,
            trouble::problem_crashed,
            clip::cut_look,
            clip::cut_points,
            clip::cut_fits,
            clip::cut_open,
            clip::cut_place,
            clip::cut_do,
            clip::cut_frame,
            clip::cut_save,
            clip::cut_still,
            clip::cut_cancel,
            clip::cut_crop,
            secure::vault_remove_originals,
            secure::vault_put_back,
            secure::vault_check,
            secure::vault_backup,
            secure::vault_practise,
            secure::vault_export,
            secure::vault_deleted,
            trash::bin_list,
            trash::bin_picture,
            trash::bin_restore,
            trash::bin_delete,
            secure::vault_off,
            safe::safe_in,
            safe::safe_out,
            safe::safe_go_on,
            safe::safe_make,
            safe::safe_change,
            safe::safe_remove,
            safe::safe_hide,
            safe::safe_rename,
            secure::vault_stop,
            winstate::show_main,
            import_stash,
            scan,
            make_media,
            find_duplicates,
            dupes::duplicates,
            dupes::not_duplicates,
            dupes::keep_one,
            library::save_smart,
            library::delete_smart,
            remap,
            play,
            tabs_open,
            tab_show,
            tabs_wait,
            set_tabs_wait,
            tab_close,
            tab_move,
            tab_close_beside,
            tab_reopen,
            player_keys,
            warm_player,
            close_now,
            leave::unsaved,
            kept::keep_edit,
            kept::forget_edit,
            kept::kept_edit,
            leave::leave_asked,
            leave::leave_now,
            leave::close_lock,
            leave::close_lock_answer,
            title_bar,
            picture_full,
            wants_settings,
            hide,
            lock,
            is_empty,
            update::update_status,
            update::check_update,
            update::set_auto_update,
            update::install_update,
            library::library,
            library::details,
            library::count_o,
            library::set_favorite,
            library::set_title,
            language::words,
            language::set_language,
            tags::tags,
            tags::tag_items,
            tags::rename_tag,
            tags::block_tag,
            tags::pin_tag,
            tags::clear_stash_tags,
            tags::tag_again,
            files::drag_out,
            files::copy_files,
            files::copy_picture,
            files::copy_secret,
            files::delete_files,
            files::move_files,
            tagger::tagger_status,
            tagger::set_tagger,
            library::stats,
            library::add_root,
            library::remove_root,
            library::set_root,
            library::set_pin,
            library::unlock,
            library::show_in_folder,
            library::open_doga,
            library::guess_stash
        ]))
        .build(context)
        .expect("error while running Hizou")
        .run(on_run_event);
}

pub(crate) fn on_run_event(app: &AppHandle, event: tauri::RunEvent) {
    if let tauri::RunEvent::Exit = event {
        // Windows shuts down and told the window library before Hizou's window (win.rs): the process ends right after this.
        winstate::save(app);
        problems::finish();
        again(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Imports a real Stash folder into a throwaway library and checks every total.
    /// HIZOU_TEST_STASH=<folder> cargo test -- --ignored --nocapture real_stash
    #[test]
    #[ignore]
    fn real_stash() {
        let Some(dir) = std::env::var_os("HIZOU_TEST_STASH") else { return };
        let data = PathBuf::from(std::env::var_os("HIZOU_TEST_DATA").expect("HIZOU_TEST_DATA"));
        let lib = Lib::open(&data).unwrap();
        let quiet = |_: &str, _: usize, _: usize| {};
        for round in 1..=2 {
            let t = Instant::now();
            let r = import::run(&lib, Path::new(&dir), &quiet).unwrap();
            println!("import {round}: {:.1}s, skipped {:?}", t.elapsed().as_secs_f32(), r.skipped);
            for l in &r.lines {
                println!("  {:<24}{:>7}{:>7} {}", l.label, l.stash, l.hizou, if l.stash == l.hizou { "" } else { "<-" });
            }
        }
        let t = Instant::now();
        let s = scan::run(&lib, &quiet).unwrap();
        println!("scan: {:.1}s, added {} moved {} missing {} offline {}", t.elapsed().as_secs_f32(), s.added, s.moved, s.missing, s.offline.len());
    }
}
