//! The Win32 calls the player needs: loading libmpv, and the window the video is drawn in.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use windows_sys::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_FORCE_ICONIC_REPRESENTATION, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows_sys::Win32::Graphics::Gdi::{GetStockObject, BLACK_BRUSH};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryExW, LOAD_WITH_ALTERED_SEARCH_PATH};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Waits, for a while at most, until the process `pid` has ended.
pub fn wait_for(pid: u32) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
    unsafe {
        let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !h.is_null() {
            WaitForSingleObject(h, 10_000);
            CloseHandle(h);
        }
    }
}

pub fn load_library(path: &Path) -> Option<*mut c_void> {
    let w: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let h = unsafe { LoadLibraryExW(w.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
    (!h.is_null()).then_some(h)
}

pub fn get_proc(m: *mut c_void, name: &str) -> Option<*mut c_void> {
    let n: Vec<u8> = name.bytes().chain(Some(0)).collect();
    unsafe { GetProcAddress(m, n.as_ptr()) }.map(|f| f as *mut c_void)
}

/// A black, hidden child of the main window for mpv to draw in. Call on the main thread.
pub fn create_stage(parent: isize) -> isize {
    unsafe {
        let class = wide("HizouStage");
        let instance = GetModuleHandleW(std::ptr::null());
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(DefWindowProcW),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: GetStockObject(BLACK_BRUSH),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
        };
        RegisterClassW(&wc);
        let name = wide("");
        CreateWindowExW(0, class.as_ptr(), name.as_ptr(), WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS, 0, 0, 16, 16, parent as HWND, std::ptr::null_mut(), instance, std::ptr::null()) as isize
    }
}

/// Fills the main window with the stage, above the webview. Call on the main thread.
pub fn fit_stage(parent: isize, stage: isize, show: bool) {
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        GetClientRect(parent as HWND, &mut r);
        EnableWindow(stage as HWND, 1); // place_stage turns it off
        let flags = if show { SWP_SHOWWINDOW } else { SWP_NOACTIVATE };
        SetWindowPos(stage as HWND, HWND_TOP, 0, 0, r.right, r.bottom, flags);
    }
}

/// Puts the stage in a part of the main window, while the rest of it stays in use. Clicks on it do nothing.
/// Without a size it's hidden. Call on the main thread.
pub fn place_stage(parent: isize, stage: isize, [x, y, w, h]: [f64; 4]) {
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        GetClientRect(parent as HWND, &mut r);
        let (wide, high) = (f64::from(r.right), f64::from(r.bottom));
        let px = |part: f64, of: f64| (part.clamp(0.0, 1.0) * of).round() as i32;
        if px(w, wide) < 2 || px(h, high) < 2 {
            return hide_stage(stage);
        }
        EnableWindow(stage as HWND, 0);
        SetWindowPos(stage as HWND, HWND_TOP, px(x, wide), px(y, high), px(w, wide), px(h, high), SWP_SHOWWINDOW | SWP_NOACTIVATE);
    }
}

/// Windows keeps the last picture of a minimized window for the taskbar and Alt+Tab. With this on it
/// shows Hizou's icon there instead.
pub fn cover_preview(window: isize, on: bool) {
    let on = i32::from(on);
    unsafe { DwmSetWindowAttribute(window as HWND, DWMWA_FORCE_ICONIC_REPRESENTATION as u32, (&raw const on).cast(), 4) };
}

/// The title bar's colour, 0x00BBGGRR. Until the page says otherwise it's the storehouse's, as in tauri.conf.json.
static TITLE_BAR: AtomicU32 = AtomicU32::new(0x12100a);

/// Gives Windows' title bar this colour (red, green, blue), with light text if it's a dark one. Windows 10
/// only knows dark and light.
pub fn title_bar(window: isize, [r, g, b]: [u8; 3]) {
    TITLE_BAR.store(u32::from_le_bytes([r, g, b, 0]), Ordering::Relaxed);
    paint_title_bar(window as HWND);
}

fn paint_title_bar(window: HWND) {
    let color = TITLE_BAR.load(Ordering::Relaxed);
    let [r, g, b, _] = color.to_le_bytes().map(u32::from);
    let dark = i32::from(r * 299 + g * 587 + b * 114 < 128_000);
    unsafe {
        DwmSetWindowAttribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, (&raw const dark).cast(), 4);
        DwmSetWindowAttribute(window, DWMWA_CAPTION_COLOR as u32, (&raw const color).cast(), 4);
    }
}

/// When Windows was last asked to close the window, or 0. Taken as the message arrives: while Hizou is busy,
/// Windows hands it a later start before that message.
static ASKED_TO_CLOSE: AtomicU32 = AtomicU32::new(0);

/// When what is handled right now was asked for. What another program sends, and waits for, has no time of its own.
fn asked_at() -> u32 {
    unsafe {
        if InSendMessage() != 0 {
            now()
        } else {
            GetMessageTime() as u32
        }
    }
}

/// Windows' clock, the one messages have their time from.
pub fn now() -> u32 {
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount() }
}

/// When the close that is handled right now was asked for. Asked once each time. Hizou's own closing
/// doesn't go through Windows' message, so then it's now.
pub fn close_asked() -> u32 {
    match ASKED_TO_CLOSE.swap(0, Ordering::SeqCst) {
        0 => now(),
        at => at,
    }
}

/// Whether the start came with the close or after it, by ten minutes at most: the clock starts over every 49 days,
/// and a start from weeks ago would look like a later one.
pub fn came_after(start: u32, close: u32) -> bool {
    start.wrapping_sub(close) < 600_000
}

#[test]
fn a_start_before_the_close_stays_closed() {
    assert!(came_after(101, 100) && came_after(100, 100) && came_after(3, u32::MAX));
    assert!(!came_after(100, 101) && !came_after(u32::MAX, 3));
    // Open since a month ago.
    assert!(!came_after(0, 30 * 24 * 3_600_000));
}

/// Lets a copy of Hizou that was just started bring its window to the front.
pub fn may_come_forward(pid: u32) {
    unsafe { AllowSetForegroundWindow(pid) };
}

/// Takes in the starts that are already on their way to this copy.
pub fn take_waiting() {
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
    }
}

/// Writes the window's place when Windows shuts down. If Windows tells the window library first, that ends Hizou before
/// its window hears of it: then `on_run_event` in desktop.rs does it.
pub static AT_SHUTDOWN: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();

/// The window itself got the keyboard, as after a click back into it from another program. Tauri says so only when the
/// page gets it, and the page is off while a video plays.
pub static AT_KEYBOARD: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();

/// Whenever any Windows setting changes, Tauri makes the title bar as dark or light as Windows is, mostly
/// without saying so. This puts it right again. Call on the main thread.
/// Also notes when the window was asked to close, and keeps Alt from opening the window's hidden menu.
pub fn keep_title_bar(window: isize) {
    unsafe extern "system" fn after(h: HWND, msg: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
        // Windows is signing out or shutting down, and ends Hizou without its usual way out.
        if msg == WM_ENDSESSION && w != 0 {
            if let Some(save) = AT_SHUTDOWN.get() {
                save();
            }
            crate::problems::finish();
        }
        if msg == WM_CLOSE {
            ASKED_TO_CLOSE.store(asked_at(), Ordering::SeqCst);
        }
        // Alt or F10 alone would open a menu nobody sees: the page then waits for it, and the next key is lost.
        // Alt+Space, which has the space with it, still opens the one to move the window with.
        if msg == WM_SYSCOMMAND && w & 0xFFF0 == SC_KEYMENU as usize && l == 0 {
            return 0;
        }
        let done = DefSubclassProc(h, msg, w, l);
        if msg == WM_SETTINGCHANGE {
            paint_title_bar(h);
        }
        if msg == WM_SETFOCUS {
            if let Some(pass_on) = AT_KEYBOARD.get() {
                pass_on();
            }
        }
        done
    }
    unsafe { SetWindowSubclass(window as HWND, Some(after), 1, 0) };
}

/// Out of sight, so nothing may start to play. Only the phone knows that (phone/stage.rs).
pub fn away() -> bool {
    false
}

/// Another program can hide the window behind Tauri's back. Tauri still counts it as shown then, and its show() does
/// nothing.
pub fn unhide(window: isize) {
    unsafe {
        if IsWindowVisible(window as HWND) == 0 {
            ShowWindow(window as HWND, SW_SHOW);
        }
    }
}

pub fn hide_stage(stage: isize) {
    unsafe { ShowWindow(stage as HWND, SW_HIDE) };
}

/// Switches the interface (everything in the main window but the stage) on or off. It's off while a
/// video covers it: otherwise it takes the keyboard back whenever the window is activated.
pub fn enable_interface(parent: isize, stage: isize, on: bool) {
    unsafe {
        let mut h = GetWindow(parent as HWND, GW_CHILD);
        while !h.is_null() {
            if h != stage as HWND {
                EnableWindow(h, on as i32);
            }
            h = GetWindow(h, GW_HWNDNEXT);
        }
    }
}

/// Gives the keyboard to mpv's own window inside the stage.
pub fn focus_stage(stage: isize) {
    unsafe {
        let inner = GetWindow(stage as HWND, GW_CHILD);
        if !inner.is_null() {
            EnableWindow(inner, 1); // mpv turns its window off when it's inside another one
        }
        let to = if inner.is_null() { stage as HWND } else { inner };
        if GetFocus() != to {
            SetFocus(to);
        }
    }
}

pub fn in_front(h: isize) -> bool {
    unsafe { GetForegroundWindow() == h as HWND }
}

/// Takes the keyboard away from whatever is inside the window.
pub fn focus_window(h: isize) {
    unsafe { SetFocus(h as HWND) };
}

/// A plain Windows message, for when Hizou's own window can't open. As a question, true means yes.
pub fn message(text: &str, ask: bool) -> bool {
    let kind = if ask { MB_YESNO | MB_ICONWARNING } else { MB_OK | MB_ICONERROR };
    unsafe { MessageBoxW(std::ptr::null_mut(), wide(text).as_ptr(), wide("Hizou").as_ptr(), kind | MB_SETFOREGROUND) == IDYES }
}

/// Whether someone chose "Run as administrator". Not where Windows gives every program those rights.
fn raised() -> bool {
    use std::ffi::c_void;
    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
        fn GetTokenInformation(token: *mut c_void, what: i32, into: *mut c_void, room: u32, size: *mut u32) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn CloseHandle(h: *mut c_void) -> i32;
    }
    const TOKEN_QUERY: u32 = 8;
    const TOKEN_ELEVATION_TYPE: i32 = 18;
    const FULL: i32 = 2;
    let (mut token, mut kind, mut size) = (std::ptr::null_mut(), 0i32, 0);
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return true;
        }
        let asked = GetTokenInformation(token, TOKEN_ELEVATION_TYPE, (&raw mut kind).cast(), 4, &mut size);
        CloseHandle(token);
        asked == 0 || kind == FULL
    }
}

/// Hizou's files belong to this user, and any program of theirs can change them: nothing here may run with an
/// administrator's rights, and a second Hizou could open the same library. Says so and gives back whether to stop.
pub fn refuses() -> bool {
    if !raised() {
        return false;
    }
    let text = &crate::words::tr("Close this window and open Hizou normally, without Run as administrator. This also applies to setup and removal.");
    unsafe { MessageBoxW(std::ptr::null_mut(), wide(text).as_ptr(), wide("Hizou").as_ptr(), MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND) };
    true
}

/// Lets everything else on the PC go first.
pub fn background_thread() {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST};
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST) };
}

/// While a video is open, Hizou comes a little before what else keeps the PC busy.
pub fn hurry(on: bool) {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetPriorityClass, SetPriorityClass, ABOVE_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS};
    let (from, to) = if on { (NORMAL_PRIORITY_CLASS, ABOVE_NORMAL_PRIORITY_CLASS) } else { (ABOVE_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS) };
    unsafe {
        // (Somebody may have given it another one.)
        if GetPriorityClass(GetCurrentProcess()) == from {
            SetPriorityClass(GetCurrentProcess(), to);
        }
    }
}

/// The order File Explorer sorts names in ("2" before "10"). Both must end in a zero.
pub fn explorer_order(a: &[u16], b: &[u16]) -> std::cmp::Ordering {
    unsafe { windows_sys::Win32::UI::Shell::StrCmpLogicalW(a.as_ptr(), b.as_ptr()) }.cmp(&0)
}

/// A program that Windows ends as soon as this is dropped, or as soon as Hizou itself ends.
pub struct Tied(HANDLE);
// (A handle is a number.)
unsafe impl Send for Tied {}

impl Tied {
    pub fn to_us(child: &std::process::Child) -> Option<Tied> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::*;
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let tied = Tied(job);
            let mut how: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            how.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let set = SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const how).cast(), std::mem::size_of_val(&how) as u32);
            (set != 0 && AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE) != 0).then_some(tied)
        }
    }
}

impl Drop for Tied {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}
