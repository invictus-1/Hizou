//! Remembers Hizou's window between runs: its size and place, and whether it was maximized or
//! fullscreen. The first time, Hizou opens maximized. Settings can also make it always open
//! maximized or always fullscreen.
//!
//! The state lives in `window.json` in Hizou's config folder. It is tracked as the window moves
//! and written when Hizou closes.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;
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
}

impl Default for WindowState {
    fn default() -> Self {
        // An image viewer wants the room: maximized until the user says otherwise.
        Self { mode: StartMode::Last, bounds: None, maximized: true, fullscreen: false }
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

fn load<R: Runtime>(app: &AppHandle<R>) -> WindowState {
    file(app)
        .and_then(|f| std::fs::read(f).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Writes the remembered state. Called when Hizou closes.
pub fn save<R: Runtime>(app: &AppHandle<R>) {
    let (Some(path), Some(saved)) = (file(app), app.try_state::<Saved>()) else { return };
    let Ok(state) = saved.0.lock().map(|s| s.clone()) else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_vec_pretty(&state) {
        let _ = std::fs::write(path, json);
    }
}

/// Is the middle of the saved window on a monitor that is still connected, and is the window
/// smaller than that monitor? (A window as big as the screen is a maximized one saved by mistake.)
fn on_screen<R: Runtime>(win: &WebviewWindow<R>, (x, y, w, h): (i32, i32, u32, u32)) -> bool {
    let (cx, cy) = (x + w as i32 / 2, y + h as i32 / 2);
    win.available_monitors().unwrap_or_default().iter().any(|m| {
        let (p, s) = (m.position(), m.size());
        cx >= p.x && cx < p.x + s.width as i32 && cy >= p.y && cy < p.y + s.height as i32 && w < s.width && h < s.height
    })
}

/// Loads the remembered state and puts the hidden window back where it was.
/// Call once at startup, before the window is shown.
pub fn restore<R: Runtime>(win: &WebviewWindow<R>) {
    let state = load(win.app_handle());
    if let Some(b) = state.bounds.filter(|b| b.2 >= 200 && b.3 >= 150 && on_screen(win, *b)) {
        // The place first: moving to a screen with another scale would change the size again.
        let _ = win.set_position(PhysicalPosition::new(b.0, b.1));
        let _ = win.set_size(PhysicalSize::new(b.2, b.3));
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
    // Ignore the hidden window at startup and a minimized one.
    if !win.is_visible().unwrap_or(false) || win.is_minimized().unwrap_or(false) {
        return;
    }
    let Ok(mut s) = saved.0.lock() else { return };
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
            }
        }
    }
}

/// Shows the main window the way it should open. Returns true if it opened fullscreen.
#[tauri::command]
pub fn show_main<R: Runtime>(window: WebviewWindow<R>) -> bool {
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
    let _ = window.set_focus();
    full
}
