//! What win.rs is on the PC, as far as a phone needs it. The same names, so that the shared code
//! doesn't have to know where it runs.

use std::cmp::Ordering;
use std::ffi::{c_char, c_int, c_void, CString};
use std::path::Path;

#[link(name = "dl")]
extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

pub fn load_library(path: &Path) -> Option<*mut c_void> {
    const RTLD_NOW: c_int = 2;
    let c = CString::new(path.to_string_lossy().as_bytes()).ok()?;
    let h = unsafe { dlopen(c.as_ptr(), RTLD_NOW) };
    (!h.is_null()).then_some(h)
}

pub fn get_proc(m: *mut c_void, name: &str) -> Option<*mut c_void> {
    let c = CString::new(name).ok()?;
    let p = unsafe { dlsym(m, c.as_ptr()) };
    (!p.is_null()).then_some(p)
}

/// Lets everything else go first.
pub fn background_thread() {
    extern "C" {
        fn setpriority(which: c_int, who: u32, prio: c_int) -> c_int;
    }
    unsafe { setpriority(0, 0, 10) };
}

/// The order File Explorer sorts names in, as near as it matters. Both end in a zero.
pub fn explorer_order(a: &[u16], b: &[u16]) -> Ordering {
    crate::phone::order::natural(a, b)
}
