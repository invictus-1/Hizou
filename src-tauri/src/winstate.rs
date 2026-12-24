//! Remembers Hizou's window between runs: its size and place, and whether it was maximized or
//! fullscreen. A window quit while minimized opens normally again. The first time, Hizou opens
//! maximized. Settings can also make it always open maximized or always fullscreen. If the page
//! never asks for the window, Hizou shows it anyway after a while.
//!
//! The state lives in `window.json` in Hizou's config folder. It is tracked as the window moves
//! and written when Hizou closes, each time its window is left, and when Windows shuts down.

use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, Runtime, WebviewWindow, Window};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum StartMode {
    /// As it was left: same size and place, maximized or fullscreen.
    Last,
    Maximized,
    Fullscreen,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
struct WindowState {
    mode: StartMode,
    /// The normal (not maximized) window: outer position and inner size, in physical pixels.
    bounds: Option<(i32, i32, u32, u32)>,
    maximized: bool,
    fullscreen: bool,
    minimized: bool,
    screen: Option<String>,
}

impl Default for WindowState {
    fn default() -> Self {
        // An image viewer wants the room: maximized until the user says otherwise.
        Self { mode: StartMode::Last, bounds: None, maximized: true, fullscreen: false, minimized: false, screen: None }
    }
}

struct Saved(Mutex<WindowState>);

fn file<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
    // A test has a window of its own, and leaves the real one's place alone.
    if let Some(dir) = std::env::var_os("HIZOU_DATA") {
        return Some(PathBuf::from(dir).join("window.json"));
    }
    app.path().app_config_dir().ok().map(|d| d.join("window.json"))
}

/// What the file says; the usual if there is none, or a damaged one. None if it's there and can't be read, as while a
/// scanner or a backup holds it.
fn read(path: &Path) -> Option<WindowState> {
    for _ in 0..10 {
        match std::fs::read(path) {
            Ok(b) => return Some(serde_json::from_slice(&b).unwrap_or_default()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(WindowState::default()),
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    None
}

/// Writes the remembered state.
pub fn save<R: Runtime>(app: &AppHandle<R>) {
    let (Some(path), Some(saved)) = (file(app), app.try_state::<Saved>()) else { return };
    let Ok(state) = saved.0.lock().map(|s| s.clone()) else { return };
    let _ = keep(&path, &state);
}

/// Only if it is another state than the file has. Beside it first, and all of it on the disk before it takes the old
/// one's place: Windows may end Hizou in the middle, or the power may go.
fn keep(path: &Path, state: &WindowState) -> std::io::Result<()> {
    let json = serde_json::to_vec_pretty(state)?;
    if std::fs::read(path).is_ok_and(|was| was == json) {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let new = path.with_extension("json.new");
    let write = || {
        let mut f = std::fs::File::create(&new)?;
        f.write_all(&json)?;
        f.sync_all()
    };
    write().and_then(|()| std::fs::rename(&new, path)).inspect_err(|_| {
        let _ = std::fs::remove_file(&new);
    })
}

#[test]
fn a_file_that_can_not_be_read_is_not_no_file() {
    let dir = std::env::temp_dir().join(format!("hizou-window-held-{}", std::process::id()));
    let path = dir.join("window.json");
    assert!(read(&path).is_some_and(|s| s.bounds.is_none() && s.maximized), "a first start");
    let state = WindowState { mode: StartMode::Fullscreen, bounds: Some((10, 20, 900, 600)), ..Default::default() };
    keep(&path, &state).unwrap();
    let held = std::fs::File::open(&path).unwrap();
    held.lock().unwrap();
    assert!(read(&path).is_none());
    // Let go of a moment later, it's read all the same.
    std::thread::scope(|s| {
        s.spawn(move || {
            std::thread::sleep(Duration::from_millis(120));
            drop(held);
        });
        assert!(read(&path).is_some_and(|s| s.mode == state.mode && s.bounds == state.bounds));
    });
    // Zeros, as a power cut can leave them: nothing in there to save, so it's replaced.
    std::fs::write(&path, [0; 200]).unwrap();
    assert!(read(&path).is_some_and(|s| s.bounds.is_none()));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Windows may tell the window library about a shutdown before Hizou's own window, and the library then ends the
/// process itself. Runs the real library in a second process, without a window.
#[cfg(windows)]
#[test]
fn a_shutdown_told_to_the_window_library_first_keeps_the_windows_place() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId, SendMessageW, WM_ENDSESSION};
    let state = WindowState { bounds: Some((10, 20, 900, 600)), maximized: false, ..Default::default() };
    if std::env::var_os("HIZOU_TEST_SHUTDOWN").is_some() {
        let mut context = tauri::generate_context!();
        context.config_mut().app.windows.clear();
        context.config_mut().identifier.push_str(".test");
        let app = tauri::Builder::default().any_thread().manage(Saved(Mutex::new(state))).build(context).unwrap();
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(500));
            let class: Vec<u16> = "Tao Thread Event Target\0".encode_utf16().collect();
            let mut found = std::ptr::null_mut();
            loop {
                found = unsafe { FindWindowExW(std::ptr::null_mut(), found, class.as_ptr(), std::ptr::null()) };
                if found.is_null() {
                    std::process::exit(3); // it was never found, or didn't end
                }
                let mut pid = 0;
                unsafe { GetWindowThreadProcessId(found, &mut pid) };
                if pid == std::process::id() {
                    unsafe { SendMessageW(found, WM_ENDSESSION, 1, 0) };
                }
            }
        });
        app.run(crate::desktop::on_run_event);
        return;
    }
    let dir = std::env::temp_dir().join(format!("hizou-shutdown-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["winstate::a_shutdown_told_to_the_window_library_first_keeps_the_windows_place", "--exact"])
        .env("HIZOU_TEST_SHUTDOWN", "1")
        .env("HIZOU_DATA", &dir)
        .spawn()
        .unwrap();
    let until = std::time::Instant::now() + Duration::from_secs(60);
    let ended = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        if std::time::Instant::now() > until {
            let _ = child.kill();
            panic!("it didn't end");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(ended.code(), Some(0));
    assert!(dir.join("window.json").is_file(), "nothing was written");
    assert_eq!(read(&dir.join("window.json")).unwrap().bounds, state.bounds);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_window_is_written_only_when_it_changed_and_leaves_nothing_behind() {
    let dir = std::env::temp_dir().join(format!("hizou-window-{}", std::process::id()));
    let path = dir.join("window.json");
    let mut state = WindowState { bounds: Some((10, 20, 900, 600)), ..Default::default() };
    keep(&path, &state).unwrap();
    let back = || serde_json::from_slice::<WindowState>(&std::fs::read(&path).unwrap()).unwrap().bounds;
    assert_eq!(back(), state.bounds);
    // Write-protected: the same state isn't written again, another one fails and leaves no file of its own.
    let protect = |on: bool| {
        let mut m = std::fs::metadata(&path).unwrap().permissions();
        m.set_readonly(on);
        std::fs::set_permissions(&path, m).unwrap();
    };
    protect(true);
    keep(&path, &state).unwrap();
    state.bounds = Some((30, 20, 900, 600));
    assert!(keep(&path, &state).is_err());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    protect(false);
    keep(&path, &state).unwrap();
    assert_eq!(back(), state.bounds);
    std::fs::remove_dir_all(&dir).unwrap();
}

type Bounds = (i32, i32, u32, u32);

fn area(m: &tauri::Monitor) -> Bounds {
    let work = m.work_area();
    (work.position.x, work.position.y, work.size.width, work.size.height)
}

fn fits((x, y, w, h): Bounds, (a, b, width, height): Bounds) -> bool {
    w > 0 && h > 0 && x >= a && y >= b && i64::from(x) + i64::from(w) <= i64::from(a) + i64::from(width)
        && i64::from(y) + i64::from(h) <= i64::from(b) + i64::from(height)
}

fn fit(old: Bounds, work: Bounds, scale: f64, frame: (u32, u32), keep: bool) -> Bounds {
    let (x, y, w, h) = old;
    let (a, b, width, height) = work;
    let size = |v: u32, min: f64, limit: u32, border| v.max((min * scale).ceil() as u32).min(limit.saturating_sub(border).max(1));
    let (w, h) = (size(w, 760., width, frame.0), size(h, 480., height, frame.1));
    let outer = (w.saturating_add(frame.0), h.saturating_add(frame.1));
    if keep && fits((x, y, outer.0, outer.1), work) { return (x, y, w, h); }
    (a.saturating_add((width.saturating_sub(outer.0) / 2) as i32),
     b.saturating_add((height.saturating_sub(outer.1) / 2) as i32), w, h)
}

#[test]
fn old_windows_and_missing_screens() {
    let old: WindowState = serde_json::from_str(r#"{"maximized":false}"#).unwrap();
    assert!(!old.minimized && old.screen.is_none());
    let main = (0, 40, 1920, 1040);
    assert_eq!(fit((-1900, 40, 900, 600), main, 2., (16, 40), false), (192, 60, 1520, 960));
    assert_eq!(fit((40, 60, 800, 600), main, 1., (16, 40), true), (40, 60, 800, 600));
    assert!(!fits((i32::MAX, 100, u32::MAX, 600), main));
    assert_eq!(fit((0, -200, u32::MAX, 1), main, 1., (16, 40), false), (0, 300, 1904, 480));
}

/// Loads the remembered state and puts the hidden window back where it was.
/// Call once at startup, before the window is shown.
pub fn restore<R: Runtime>(win: &WebviewWindow<R>) {
    // It's there, but can't be read: Hizou opens maximized, and without `Saved` nothing is written over it this time.
    let Some(state) = file(win.app_handle()).map_or(Some(WindowState::default()), |f| read(&f)) else { return };
    if let Some(old) = state.bounds {
        let frame = win.outer_size().ok().zip(win.inner_size().ok()).map_or((0, 0), |(o, i)|
            (o.width.saturating_sub(i.width), o.height.saturating_sub(i.height)));
        let outer = (old.0, old.1, old.2.saturating_add(frame.0), old.3.saturating_add(frame.1));
        let screen = win.available_monitors().unwrap_or_default().into_iter().find(|m|
            state.screen.as_ref().is_none_or(|s| m.name() == Some(s)) && fits(outer, area(m)));
        let keep = screen.is_some();
        if let Some(m) = screen.or_else(|| win.primary_monitor().ok().flatten()) {
            let b = fit(old, area(&m), m.scale_factor(), frame, keep);
            let _ = win.set_position(PhysicalPosition::new(b.0, b.1));
            let _ = win.set_size(PhysicalSize::new(b.2, b.3));
        }
    }
    win.app_handle().manage(Saved(Mutex::new(state)));
}

/// Asks Windows itself: during the resize that maximizes a window, Tauri can still report it as
/// not maximized, and the maximized size would be saved as the normal one.
#[cfg(windows)]
fn is_zoomed<R: Runtime>(win: &Window<R>) -> bool {
    match win.hwnd() {
        Ok(h) => unsafe { windows_sys::Win32::UI::WindowsAndMessaging::IsZoomed(h.0 as _) != 0 },
        Err(_) => win.is_maximized().unwrap_or(false),
    }
}
#[cfg(not(windows))]
fn is_zoomed<R: Runtime>(win: &Window<R>) -> bool {
    win.is_maximized().unwrap_or(false)
}

/// Follows the window as the user moves, resizes, maximizes or goes fullscreen.
/// Fullscreen for a video only lasts as long as the video.
pub fn track<R: Runtime>(win: &Window<R>, for_video: bool) {
    let Some(saved) = win.try_state::<Saved>() else { return };
    if !win.is_visible().unwrap_or(false) { return; }
    let Ok(mut s) = saved.0.lock() else { return };
    s.minimized = win.is_minimized().unwrap_or(false);
    if s.minimized { return; }
    let full = win.is_fullscreen().unwrap_or(false);
    s.fullscreen = full && !for_video;
    if full {
        // Keep what the window was before fullscreen, so leaving it goes back there.
        return;
    }
    s.maximized = is_zoomed(win);
    if !s.maximized {
        if let (Ok(p), Ok(z)) = (win.outer_position(), win.inner_size()) {
            if z.width > 0 && z.height > 0 {
                s.bounds = Some((p.x, p.y, z.width, z.height));
                s.screen = win.current_monitor().ok().flatten().and_then(|m| m.name().cloned());
            }
        }
    }
}

/// Set once the window has been shown.
static SHOWN: AtomicBool = AtomicBool::new(false);

/// Shows the main window the way it should open. The page asks for this once it's drawn. Returns
/// true if it opened fullscreen.
#[tauri::command]
pub fn show_main<R: Runtime>(window: WebviewWindow<R>) -> bool {
    // A test can play a page that never asks, to see the window come up anyway.
    if std::env::var_os("HIZOU_DATA").is_some() && std::env::var_os("HIZOU_TEST_NO_SHOW").is_some() {
        return false;
    }
    show(&window)
}

/// If the page never shows the window (it failed or got stuck), Hizou shows it itself after a
/// while, rather than run on where nobody can see it. The showing is done on the main thread, as
/// every window call is.
pub fn show_anyway<R: Runtime>(win: &WebviewWindow<R>, closing: fn() -> bool) {
    let win = win.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(10));
        let app = win.app_handle().clone();
        let _ = app.run_on_main_thread(move || {
            if !SHOWN.load(Ordering::SeqCst) && !closing() {
                show(&win);
            }
        });
    });
}

fn show<R: Runtime>(window: &WebviewWindow<R>) -> bool {
    SHOWN.store(true, Ordering::SeqCst);
    let (mode, maximized, fullscreen) = window
        .try_state::<Saved>()
        .and_then(|s| s.0.lock().ok().map(|s| (s.mode, s.maximized, s.fullscreen)))
        .unwrap_or((StartMode::Maximized, true, false));
    let (max, full) = match mode {
        StartMode::Last => (maximized, fullscreen),
        StartMode::Maximized => (true, false),
        // Leaving fullscreen then goes to the remembered window, as F11 would.
        StartMode::Fullscreen => (maximized, true),
    };
    if max {
        let _ = window.maximize();
    }
    if full {
        let _ = window.set_fullscreen(true);
    }
    let _ = window.show();
    // Chris's rule for every app: a start by hand opens the window normally, never minimized, even
    // if Hizou was quit while minimized (it comes back maximized if it was maximized before). Only a
    // start with Windows would bring it back minimized, and Hizou doesn't start with Windows.
    let _ = window.set_focus();
    full
}
