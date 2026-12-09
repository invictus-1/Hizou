//! Hizou (秘蔵): a fast, private library for your videos and images.

mod ai;
mod db;
mod dupes;
mod files;
mod folderhost;
mod import;
mod library;
mod media;
mod mpv;
mod player;
mod scan;
mod tagger;
mod tags;
mod thumbs;
mod update;
mod win;
mod winstate;

use db::Lib;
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
    job(&app, |lib, p| import::run(lib, Path::new(&dir), p))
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
    job(&app, dupes::find)
}

#[tauri::command(async)]
fn scan(app: AppHandle) -> Result<scan::Summary, String> {
    my_turn(&app);
    let mut found = job(&app, scan::run);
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

#[tauri::command]
fn play(app: AppHandle, queue: Vec<i64>, at: usize, from: Option<f64>) -> Result<(), String> {
    player::start(&app)?.open(&app, queue, at, from)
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

/// F9: whatever is on screen goes away at once, and private folders lock.
pub fn hide_now(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        win::cover_preview(w.hwnd().map_or(0, |h| h.0 as isize), true);
        let _ = w.minimize();
    }
    // Nothing here waits for the database until it's all out of sight.
    let player = player::get(app);
    if let Some(p) = &player {
        p.hush();
    }
    lock(app.state());
    let _ = app.emit("locked", ());
    if let Some(p) = player {
        p.close(app);
    }
}

#[tauri::command(async)]
fn hide(app: AppHandle) {
    hide_now(&app);
}

#[tauri::command(async)]
fn lock(lib: State<Lib>) {
    if lib.has_pin.load(Ordering::Relaxed) {
        lib.unlocked.store(false, Ordering::Relaxed);
    }
}

#[tauri::command(async)]
fn is_empty(lib: State<Lib>) -> bool {
    library::is_empty(&lib)
}

fn data_dir() -> PathBuf {
    // Tests point this somewhere else, so they never touch the real library.
    std::env::var_os("HIZOU_DATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("Hizou")))
        .expect("no APPDATA folder")
}

/// The library. If it can't be opened, Hizou says why and closes. A damaged one can be put back from
/// the newest backup.
fn open_library(dir: &Path) -> Lib {
    let sorry = |e: String| -> ! {
        win::message(&format!("Hizou can't open its library, so it has to close.\n\n{e}\n\nThe library is in {}", dir.display()), false);
        std::process::exit(1)
    };
    match Lib::open(dir) {
        Ok(lib) => lib,
        Err(e) if db::damaged(&e) => {
            let Some(day) = db::newest_backup(dir).and_then(|p| Some(p.file_stem()?.to_string_lossy().replace("library-", ""))) else { sorry(e) };
            if !win::message(&format!("Hizou's library is damaged and can't be opened.\n\nPut back the backup from {day}? Plays, tags and other changes since then will be missing. Your videos and images aren't touched, and the damaged library is kept."), true) {
                std::process::exit(1)
            }
            Lib::restore(dir).unwrap_or_else(|e| sorry(e))
        }
        Err(e) => sorry(e),
    }
}

pub fn run() {
    // The tagger's own process (ai.rs).
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() == 3 && args[0] == "--tagger" {
        if let Err(e) = ai::worker(Path::new(&args[1]), Path::new(&args[2])) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    SETTINGS.store(args.iter().any(|a| a == "--settings"), Ordering::Relaxed);
    let mut builder = tauri::Builder::default();
    // Opening Hizou again brings up the one already running. Test copies have their own library.
    if std::env::var_os("HIZOU_DATA").is_none() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _| {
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
                let _ = w.set_focus();
            }
        }));
    }
    builder
        .plugin(tauri_plugin_dialog::init())
        .manage(player::Slot::default())
        .plugin(tauri::plugin::Builder::<tauri::Wry, ()>::new("navigation-guard").on_navigation(|_, url| folderhost::allowed_navigation(url)).build())
        .setup(|app| {
            let new = !data_dir().join("library.db").exists();
            app.manage(open_library(&data_dir()));
            std::thread::spawn(|| Lib::daily_backup(&data_dir()));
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
            let win = builder.build()?;
            // The simpler drawing: the taskbar has no room for the shelves.
            let _ = win.set_icon(tauri::include_image!("icons/window.png"));
            win::keep_title_bar(win.hwnd().map_or(0, |h| h.0 as isize));
            winstate::restore(&win);
            folderhost::start(&win);
            update::start(app.handle());
            Ok(())
        })
        .on_window_event(|win, event| match event {
            tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => {
                let player = player::get(win.app_handle());
                winstate::track(win, player.as_ref().is_some_and(|p| p.made_fullscreen()));
                if let Some(p) = player {
                    p.fit(win.is_fullscreen().unwrap_or(false));
                }
            }
            tauri::WindowEvent::Focused(true) => {
                win::cover_preview(win.hwnd().map_or(0, |h| h.0 as isize), false);
                if let Some(p) = player::get(win.app_handle()) {
                    p.refocus();
                }
            }
            tauri::WindowEvent::CloseRequested { api, .. } if files::WORKING.load(Ordering::SeqCst) => {
                api.prevent_close();
                let _ = win.emit("notice", files::WAIT);
            }
            tauri::WindowEvent::CloseRequested { api, .. } => {
                media::STOP.store(true, Ordering::Relaxed);
                let playing = player::get(win.app_handle()).is_some_and(|p| p.playing());
                if let Some(p) = player::get(win.app_handle()) {
                    p.leave(win.app_handle());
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
            tauri::WindowEvent::Destroyed => winstate::save(win.app_handle()),
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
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
            warm_player,
            close_now,
            title_bar,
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
        ])
        .run(tauri::generate_context!())
        .expect("error while running Hizou");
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
