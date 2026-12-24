//! Windows signs out, restarts or shuts down while a picture or a cut on the page isn't saved. Hizou asks Windows to
//! wait, and its own window asks about it, as when it's closed (leave.rs). Windows then shows Hizou's reason, and whoever
//! sits there can still go on without saving. With nothing unsaved it's never held up.

use crate::leave;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP, WM_QUERYENDSESSION};

#[link(name = "user32")]
extern "system" {
    fn ShutdownBlockReasonCreate(window: HWND, why: *const u16) -> i32;
    fn ShutdownBlockReasonDestroy(window: HWND) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn SetProcessShutdownParameters(level: u32, flags: u32) -> i32;
}

/// Hizou's own message to its window: nothing is unsaved any more.
const SAVED: u32 = WM_APP + 0x487;
/// Its window.
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// Windows was given a reason, and still has it.
static HELD: AtomicBool = AtomicBool::new(false);
/// Has the page ask.
static ASK: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Call on the window's thread. `ask` comes on a thread of its own.
pub fn listen(window: isize, ask: impl Fn() + Send + Sync + 'static) {
    unsafe extern "system" fn heard(h: HWND, msg: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
        if msg == WM_QUERYENDSESSION && leave::unsaved_now() {
            // (Windows takes a copy.)
            let why: Vec<u16> = crate::words::tr("Something you edited isn't saved yet").encode_utf16().chain(Some(0)).collect();
            unsafe { ShutdownBlockReasonCreate(h, why.as_ptr()) };
            HELD.store(true, Ordering::SeqCst);
            std::thread::spawn(|| ASK.get().map(|ask| ask()));
            return 0;
        }
        if msg == SAVED {
            unsafe { ShutdownBlockReasonDestroy(h) };
            return 0;
        }
        unsafe { DefSubclassProc(h, msg, w, l) }
    }
    WINDOW.store(window, Ordering::SeqCst);
    let _ = ASK.set(Box::new(ask));
    unsafe {
        SetWindowSubclass(window as HWND, Some(heard), 2, 0);
        // Before the programs of the usual level (0x280), its own page among them: that would be gone by then, and the edit
        // with it.
        SetProcessShutdownParameters(0x300, 0);
    }
}

/// Nothing is unsaved any more: Windows may go on. Any thread.
pub fn saved() {
    if HELD.swap(false, Ordering::SeqCst) {
        // Only the window's own thread can take the reason back.
        unsafe { PostMessageW(WINDOW.load(Ordering::SeqCst) as HWND, SAVED, 0, 0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, SendMessageW, WM_ENDSESSION};

    #[link(name = "user32")]
    extern "system" {
        fn ShutdownBlockReasonQuery(window: HWND, into: *mut u16, room: *mut u32) -> i32;
    }

    fn reason(h: HWND) -> bool {
        let (mut room, mut into) = (200, [0u16; 200]);
        unsafe { ShutdownBlockReasonQuery(h, into.as_mut_ptr(), &mut room) != 0 }
    }

    #[test]
    fn only_something_unsaved_holds_windows_up() {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let (tell, told) = std::sync::mpsc::channel();
        unsafe {
            let h = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 9, 9, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
            assert!(!h.is_null());
            listen(h as isize, move || drop(tell.send(())));
            assert_eq!(SendMessageW(h, WM_QUERYENDSESSION, 0, 0), 1, "nothing is unsaved");
            assert!(told.try_recv().is_err() && !reason(h));

            leave::unsaved(true);
            assert_eq!(SendMessageW(h, WM_QUERYENDSESSION, 0, 0), 0, "it would be lost");
            assert!(told.recv_timeout(std::time::Duration::from_secs(20)).is_ok(), "nobody asks");
            assert!(reason(h));
            // Called off: it's still unsaved, and the next time holds it up again.
            SendMessageW(h, WM_ENDSESSION, 0, 0);
            assert!(leave::unsaved_now() && SendMessageW(h, WM_QUERYENDSESSION, 0, 0) == 0);

            leave::unsaved(false);
            SendMessageW(h, SAVED, 0, 0); // (posted, and nobody fetches messages here)
            assert!(!reason(h) && !HELD.load(Ordering::SeqCst));
            assert_eq!(SendMessageW(h, WM_QUERYENDSESSION, 0, 0), 1);
            DestroyWindow(h);
        }
    }
}
