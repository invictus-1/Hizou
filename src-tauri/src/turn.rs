//! Starting and closing take turns, so no start is lost in the instant the old copy lets go.
//!
//! The single-instance plugin has a sign ("it runs") and a hidden window that takes in later starts. Its second copy
//! first sees the sign, then looks for the window: if the old copy takes both away in between, the second one finds
//! nobody to hand over to and ends, and nothing opens. So a new copy has its turn from before the plugin until it has
//! handed over or is the running one itself, and an old copy lets go only in a turn of its own. A start then comes
//! either wholly before that (the old copy takes it in and opens again for it) or wholly after (it opens by itself).
//!
//! The same file for every app with that plugin: nothing in it belongs to this one.

use std::ffi::c_void;
use std::time::{Duration, Instant};

#[link(name = "kernel32")]
extern "system" {
    fn CreateMutexW(security: *const c_void, owned: i32, name: *const u16) -> *mut c_void;
    fn ReleaseMutex(sign: *mut c_void) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn MsgWaitForMultipleObjects(count: u32, handles: *const *mut c_void, all: i32, milliseconds: u32, wake: u32) -> u32;
    fn PeekMessageW(msg: *mut c_void, window: *mut c_void, first: u32, last: u32, remove: u32) -> i32;
}

/// It ends when this is dropped, on the thread that took it, or with the program.
pub struct Turn {
    sign: isize,
    mine: bool,
}

impl Turn {
    /// Waits for the others and meanwhile takes in what they hand over: they wait for that while it's their turn.
    /// The plugin gives up after eleven seconds, so nobody has it longer; after twelve this goes on without.
    pub fn take(identifier: &str) -> Turn {
        Turn::within(identifier, Duration::from_secs(12))
    }

    fn within(identifier: &str, most: Duration) -> Turn {
        const ONLY_SENT_MESSAGES: u32 = 0x40;
        const MINE: u32 = 0;
        const LEFT_BY_ONE_THAT_ENDED: u32 = 0x80;
        const A_MESSAGE: u32 = 1;
        let name: Vec<u16> = format!("{identifier}-turn").encode_utf16().chain([0]).collect();
        let sign = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        let end = Instant::now() + most;
        let mut mine = false;
        while !sign.is_null() {
            let left = end.saturating_duration_since(Instant::now()).as_millis() as u32;
            match unsafe { MsgWaitForMultipleObjects(1, &sign, 0, left, ONLY_SENT_MESSAGES) } {
                MINE | LEFT_BY_ONE_THAT_ENDED => {
                    mine = true;
                    break;
                }
                A_MESSAGE if left > 0 => take_in(),
                _ => break,
            }
        }
        Turn { sign: sign as isize, mine }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let sign = self.sign as *mut c_void;
        if !sign.is_null() {
            unsafe {
                if self.mine {
                    ReleaseMutex(sign);
                }
                CloseHandle(sign);
            }
        }
    }
}

/// Lets the windows of this thread answer what other programs have sent them. Everything else stays where it is.
pub fn take_in() {
    // MSG is 48 bytes; nothing in it is read. 0: the message stays.
    let mut msg = [0u64; 6];
    unsafe { PeekMessageW(msg.as_mut_ptr().cast(), std::ptr::null_mut(), 0, 0, 0) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Barrier;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetLastError() -> u32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: *mut c_void, menu: *mut c_void, program: *mut c_void, data: *mut c_void) -> *mut c_void;
        fn DestroyWindow(window: *mut c_void) -> i32;
        fn FindWindowW(class: *const u16, name: *const u16) -> *mut c_void;
        fn SendMessageTimeoutW(window: *mut c_void, msg: u32, w: usize, l: isize, how: u32, milliseconds: u32, answer: *mut usize) -> isize;
        #[cfg_attr(target_pointer_width = "32", link_name = "SetWindowLongW")]
        fn SetWindowLongPtrW(window: *mut c_void, what: i32, new: isize) -> isize;
        fn DefWindowProcW(window: *mut c_void, msg: u32, w: usize, l: isize) -> isize;
    }

    const A_START: u32 = 0x8001;
    static TAKEN_IN: AtomicU32 = AtomicU32::new(0);

    unsafe extern "system" fn answer(window: *mut c_void, msg: u32, w: usize, l: isize) -> isize {
        if msg == A_START {
            TAKEN_IN.fetch_add(1, Ordering::SeqCst);
            return 1;
        }
        DefWindowProcW(window, msg, w, l)
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    /// What the plugin does in a new copy. Whether it opened by itself; otherwise it handed over, or was lost.
    fn start(id: &str) -> bool {
        unsafe {
            let sign = CreateMutexW(std::ptr::null(), 1, wide(&format!("{id}-sim")).as_ptr());
            let first = GetLastError() != 183;
            if !first {
                // A full PC lets it wait here.
                std::thread::sleep(Duration::from_millis(3));
                let window = FindWindowW(wide("STATIC").as_ptr(), wide(&format!("{id}-siw")).as_ptr());
                if !window.is_null() {
                    SendMessageTimeoutW(window, A_START, 0, 0, 0, 10_000, std::ptr::null_mut());
                }
            } else {
                ReleaseMutex(sign);
            }
            CloseHandle(sign);
            first
        }
    }

    #[test]
    fn a_start_in_the_instant_of_closing_is_never_lost() {
        let id = format!("kanade-turn-{}", std::process::id());
        let mut before = 0;
        for round in 0..120u64 {
            TAKEN_IN.store(0, Ordering::SeqCst);
            let (ready, gone) = (Barrier::new(2), Barrier::new(2));
            let opened = std::thread::scope(|s| {
                s.spawn(|| unsafe {
                    // The old copy: its sign and its window, until it lets go.
                    let sign = CreateMutexW(std::ptr::null(), 1, wide(&format!("{id}-sim")).as_ptr());
                    let window = CreateWindowExW(0, wide("STATIC").as_ptr(), wide(&format!("{id}-siw")).as_ptr(), 0, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
                    SetWindowLongPtrW(window, -4, answer as *const () as isize);
                    ready.wait();
                    std::thread::sleep(Duration::from_micros(round * 50));
                    let turn = Turn::take(&id);
                    take_in();
                    ReleaseMutex(sign);
                    CloseHandle(sign);
                    DestroyWindow(window);
                    drop(turn);
                    gone.wait();
                });
                ready.wait();
                let turn = Turn::take(&id);
                let opened = start(&id);
                drop(turn);
                gone.wait();
                opened
            });
            let taken_in = TAKEN_IN.load(Ordering::SeqCst) == 1;
            assert!(opened != taken_in, "round {round}: opened by itself {opened}, taken in {taken_in}");
            before += taken_in as u32;
        }
        assert!(before > 0, "no start came before the old copy let go: nothing was tested");
    }

    #[test]
    fn a_turn_that_never_ends_holds_nobody_up_for_good() {
        let id = format!("kanade-turn-held-{}", std::process::id());
        let held = Turn::take(&id);
        assert!(held.mine);
        let other = std::thread::scope(|s| s.spawn(|| Turn::within(&id, Duration::from_millis(100)).mine).join().unwrap());
        assert!(!other);
        drop(held);
        assert!(std::thread::scope(|s| s.spawn(|| Turn::within(&id, Duration::from_millis(100)).mine).join().unwrap()));
        // One that ended without giving it back.
        std::thread::scope(|s| s.spawn(|| std::mem::forget(Turn::take(&id))).join().unwrap());
        assert!(Turn::within(&id, Duration::from_millis(100)).mine);
    }
}
