//! Minimal libmpv binding, loaded at runtime (libmpv-2.dll on Windows, libmpv.so on Android).
//! Only the handful of client API calls the host needs.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;

use crate::win;

pub const EVENT_SHUTDOWN: c_int = 1;
pub const EVENT_END_FILE: c_int = 7;
pub const EVENT_FILE_LOADED: c_int = 8;
pub const EVENT_CLIENT_MESSAGE: c_int = 16;
pub const EVENT_PLAYBACK_RESTART: c_int = 21;

const FMT_STRING: c_int = 1;
const FMT_INT64: c_int = 4;
const FMT_NODE_MAP: c_int = 8;
const FMT_BYTE_ARRAY: c_int = 9;

#[repr(C)]
#[derive(Clone, Copy)]
union NodeU {
    s: *mut c_char,
    flag: c_int,
    i: i64,
    d: f64,
    list: *mut NodeList,
    ba: *mut ByteArray,
}

#[repr(C)]
struct Node {
    u: NodeU,
    format: c_int,
}

#[repr(C)]
struct NodeList {
    num: c_int,
    values: *mut Node,
    keys: *mut *mut c_char,
}

#[repr(C)]
struct ByteArray {
    data: *mut c_void,
    size: usize,
}

/// A decoded frame as tightly packed BGRA rows.
pub struct Frame {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

#[repr(C)]
pub struct Event {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
struct ClientMessage {
    num_args: c_int,
    args: *const *const c_char,
}

type Handle = *mut c_void;

/* ---------- videos that aren't files (mpv's stream_cb.h) ---------- */

pub trait Stream: std::io::Read + std::io::Seek + Send {}
impl<T: std::io::Read + std::io::Seek + Send> Stream for T {}
/// Gives a stream and its length for an address.
pub type Opener = fn(&str) -> Option<(Box<dyn Stream>, u64)>;

#[repr(C)]
struct StreamInfo {
    cookie: *mut c_void,
    read: Option<unsafe extern "C" fn(*mut c_void, *mut c_char, u64) -> i64>,
    seek: Option<unsafe extern "C" fn(*mut c_void, i64) -> i64>,
    size: Option<unsafe extern "C" fn(*mut c_void) -> i64>,
    close: Option<unsafe extern "C" fn(*mut c_void)>,
    cancel: Option<unsafe extern "C" fn(*mut c_void)>,
}
type StreamOpen = unsafe extern "C" fn(*mut c_void, *mut c_char, *mut StreamInfo) -> c_int;
type Open = (Box<dyn Stream>, u64);

// mpv uses one stream from one thread at a time. A panic mustn't go through it.
fn safely<T>(bad: T, f: impl FnOnce() -> T) -> T {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(bad)
}

unsafe extern "C" fn stream_open(opener: *mut c_void, uri: *mut c_char, info: *mut StreamInfo) -> c_int {
    const LOADING_FAILED: c_int = -13;
    safely(LOADING_FAILED, || {
        let open: Opener = std::mem::transmute(opener);
        let uri = CStr::from_ptr(uri).to_string_lossy();
        let Some(s) = open(&uri) else { return LOADING_FAILED };
        let s: Box<Open> = Box::new(s);
        *info = StreamInfo { cookie: Box::into_raw(s) as *mut c_void, read: Some(stream_read), seek: Some(stream_seek), size: Some(stream_size), close: Some(stream_close), cancel: None };
        0
    })
}

unsafe extern "C" fn stream_read(s: *mut c_void, buf: *mut c_char, n: u64) -> i64 {
    safely(-1, || {
        let to = std::slice::from_raw_parts_mut(buf as *mut u8, n as usize);
        (*(s as *mut Open)).0.read(to).map_or(-1, |n| n as i64)
    })
}

unsafe extern "C" fn stream_seek(s: *mut c_void, at: i64) -> i64 {
    const GENERIC: i64 = -20;
    safely(GENERIC, || (*(s as *mut Open)).0.seek(std::io::SeekFrom::Start(at.max(0) as u64)).map_or(GENERIC, |n| n as i64))
}

unsafe extern "C" fn stream_size(s: *mut c_void) -> i64 {
    (*(s as *mut Open)).1 as i64
}

unsafe extern "C" fn stream_close(s: *mut c_void) {
    safely((), || drop(Box::from_raw(s as *mut Open)));
}

struct Api {
    create: unsafe extern "C" fn() -> Handle,
    initialize: unsafe extern "C" fn(Handle) -> c_int,
    set_option_string: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    set_option: unsafe extern "C" fn(Handle, *const c_char, c_int, *mut c_void) -> c_int,
    set_property_string: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    get_property_string: unsafe extern "C" fn(Handle, *const c_char) -> *mut c_char,
    command: unsafe extern "C" fn(Handle, *mut *const c_char) -> c_int,
    command_string: unsafe extern "C" fn(Handle, *const c_char) -> c_int,
    command_ret: unsafe extern "C" fn(Handle, *mut *const c_char, *mut Node) -> c_int,
    free_node_contents: unsafe extern "C" fn(*mut Node),
    wait_event: unsafe extern "C" fn(Handle, f64) -> *mut Event,
    terminate_destroy: unsafe extern "C" fn(Handle),
    free: unsafe extern "C" fn(*mut c_void),
    stream_cb_add_ro: unsafe extern "C" fn(Handle, *const c_char, *mut c_void, StreamOpen) -> c_int,
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
}

pub struct Mpv {
    api: Api,
    h: Handle,
}

// The libmpv client API is thread-safe; only wait_event must stay on one thread per handle.
unsafe impl Send for Mpv {}
unsafe impl Sync for Mpv {}

pub enum Ev {
    Shutdown,
    FileLoaded,
    /// True if it was played to its end, or to where it was meant to end.
    EndFile(bool),
    PlaybackRestart,
    ClientMessage(Vec<String>),
    Other,
}

impl Mpv {
    /// Load libmpv-2.dll from `dll` and create (but not yet initialize) a player.
    pub fn load(dll: &Path) -> Result<Mpv, String> {
        let lib = win::load_library(dll).ok_or_else(|| format!("could not load {}", dll.display()))?;
        macro_rules! sym {
            ($name:literal) => {{
                let p = win::get_proc(lib, $name).ok_or_else(|| format!("libmpv is missing {}", $name))?;
                unsafe { std::mem::transmute(p) }
            }};
        }
        let api = Api {
            create: sym!("mpv_create"),
            initialize: sym!("mpv_initialize"),
            set_option_string: sym!("mpv_set_option_string"),
            set_option: sym!("mpv_set_option"),
            set_property_string: sym!("mpv_set_property_string"),
            get_property_string: sym!("mpv_get_property_string"),
            command: sym!("mpv_command"),
            command_string: sym!("mpv_command_string"),
            command_ret: sym!("mpv_command_ret"),
            free_node_contents: sym!("mpv_free_node_contents"),
            wait_event: sym!("mpv_wait_event"),
            terminate_destroy: sym!("mpv_terminate_destroy"),
            free: sym!("mpv_free"),
            stream_cb_add_ro: sym!("mpv_stream_cb_add_ro"),
            error_string: sym!("mpv_error_string"),
        };
        let h = unsafe { (api.create)() };
        if h.is_null() {
            return Err("mpv_create failed".into());
        }
        Ok(Mpv { api, h })
    }

    fn err(&self, code: c_int) -> String {
        unsafe { CStr::from_ptr((self.api.error_string)(code)) }.to_string_lossy().into_owned()
    }

    /// Set an option before initialize. Unknown options are logged, not fatal,
    /// so a newer/older libmpv never stops the player from starting.
    pub fn opt(&self, name: &str, value: &str) {
        let (n, v) = (cstr(name), cstr(value));
        let rc = unsafe { (self.api.set_option_string)(self.h, n.as_ptr(), v.as_ptr()) };
        if rc < 0 {
            eprintln!("[hizou] option {name}={value}: {}", self.err(rc));
        }
    }

    /// An integer option (Android: `wid`, the global reference to the Surface to draw on).
    #[allow(dead_code)]
    pub fn opt_i64(&self, name: &str, value: i64) {
        let n = cstr(name);
        let mut v = value;
        let rc = unsafe { (self.api.set_option)(self.h, n.as_ptr(), FMT_INT64, &mut v as *mut i64 as *mut c_void) };
        if rc < 0 {
            eprintln!("[hizou] option {name}={value}: {}", self.err(rc));
        }
    }

    pub fn initialize(&self) -> Result<(), String> {
        let rc = unsafe { (self.api.initialize)(self.h) };
        if rc < 0 {
            return Err(self.err(rc));
        }
        self.stay_offline();
        Ok(())
    }

    /// A "video" can really be a list of web addresses, and opening it would contact them. FFmpeg
    /// may only read files, and the formats that fetch other files (web streams) are left out.
    fn stay_offline(&self) {
        const FILES: &str = "file,fd,data,crypto";
        // mpv's own downloader goes past FFmpeg's limits.
        self.set_prop("curl-enabled", "no");
        self.set_prop("stream-lavf-o", &format!("protocol_whitelist=%{}%{FILES}", FILES.len()));
        let mut o = format!("protocol_whitelist=%{}%{FILES}", FILES.len());
        let all = self.get_prop("demuxer-lavf-list").unwrap_or_default();
        let ok: Vec<&str> = all.split(',').filter(|f| !matches!(*f, "" | "hls" | "applehttp" | "dash" | "concat" | "imf" | "sdp" | "rtsp" | "rtp" | "sap" | "avisynth" | "vapoursynth")).collect();
        if !ok.is_empty() {
            let ok = ok.join(",");
            o += &format!(",format_whitelist=%{}%{ok}", ok.len());
        }
        self.set_prop("demuxer-lavf-o", &o);
    }

    /// From now on `<protocol>://<what>` is read from what `open` gives for it.
    pub fn serve(&self, protocol: &str, open: Opener) {
        let p = cstr(protocol);
        let rc = unsafe { (self.api.stream_cb_add_ro)(self.h, p.as_ptr(), open as *mut c_void, stream_open) };
        if rc < 0 {
            eprintln!("[hizou] {protocol}: {}", self.err(rc));
        }
    }

    pub fn set_prop(&self, name: &str, value: &str) {
        let (n, v) = (cstr(name), cstr(value));
        let rc = unsafe { (self.api.set_property_string)(self.h, n.as_ptr(), v.as_ptr()) };
        if rc < 0 {
            eprintln!("[hizou] set {name}: {}", self.err(rc));
        }
    }

    pub fn get_prop(&self, name: &str) -> Option<String> {
        let n = cstr(name);
        let p = unsafe { (self.api.get_property_string)(self.h, n.as_ptr()) };
        if p.is_null() {
            return None;
        }
        let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
        unsafe { (self.api.free)(p as *mut c_void) };
        Some(s)
    }

    pub fn command(&self, args: &[&str]) -> Result<(), String> {
        let owned: Vec<CString> = args.iter().map(|a| cstr(a)).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        let rc = unsafe { (self.api.command)(self.h, ptrs.as_mut_ptr()) };
        if rc < 0 { Err(self.err(rc)) } else { Ok(()) }
    }

    /// Run a command written like an input.conf line.
    #[allow(dead_code)]
    pub fn command_str(&self, line: &str) -> Result<(), String> {
        let c = cstr(line);
        let rc = unsafe { (self.api.command_string)(self.h, c.as_ptr()) };
        if rc < 0 { Err(self.err(rc)) } else { Ok(()) }
    }

    /// `screenshot-raw video bgra`: the current (filtered) video frame, no subtitles or OSD.
    pub fn screenshot_bgra(&self) -> Option<Frame> {
        self.screenshot_raw("bgra", 4)
    }

    fn screenshot_raw(&self, format: &str, bytes_per_px: usize) -> Option<Frame> {
        let owned: Vec<CString> = ["screenshot-raw", "video", format].iter().map(|a| cstr(a)).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        let mut node = Node { u: NodeU { i: 0 }, format: 0 };
        if unsafe { (self.api.command_ret)(self.h, ptrs.as_mut_ptr(), &mut node) } < 0 {
            return None;
        }
        let frame = unsafe { read_frame(&node, format, bytes_per_px) };
        unsafe { (self.api.free_node_contents)(&mut node) };
        frame
    }

    pub fn wait(&self, timeout: f64) -> Ev {
        let e = unsafe { &*(self.api.wait_event)(self.h, timeout) };
        match e.event_id {
            EVENT_SHUTDOWN => Ev::Shutdown,
            EVENT_FILE_LOADED => Ev::FileLoaded,
            EVENT_END_FILE => Ev::EndFile(!e.data.is_null() && unsafe { *(e.data as *const c_int) } == 0),
            EVENT_PLAYBACK_RESTART => Ev::PlaybackRestart,
            EVENT_CLIENT_MESSAGE if !e.data.is_null() => {
                let m = unsafe { &*(e.data as *const ClientMessage) };
                let args = (0..m.num_args as usize)
                    .map(|i| unsafe { CStr::from_ptr(*m.args.add(i)) }.to_string_lossy().into_owned())
                    .collect();
                Ev::ClientMessage(args)
            }
            _ => Ev::Other,
        }
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        unsafe { (self.api.terminate_destroy)(self.h) };
    }
}

/// Pull w/h/stride/format/data out of a screenshot-raw result map, as tightly packed rows.
unsafe fn read_frame(node: &Node, format: &str, bpp: usize) -> Option<Frame> {
    if node.format != FMT_NODE_MAP || node.u.list.is_null() {
        return None;
    }
    let list = &*node.u.list;
    let (mut w, mut h, mut stride, mut data, mut fmt_ok) = (0i64, 0i64, 0i64, None, true);
    for i in 0..list.num as usize {
        let key = CStr::from_ptr(*list.keys.add(i)).to_bytes();
        let v = &*list.values.add(i);
        match (key, v.format) {
            (b"w", FMT_INT64) => w = v.u.i,
            (b"h", FMT_INT64) => h = v.u.i,
            (b"stride", FMT_INT64) => stride = v.u.i,
            (b"format", FMT_STRING) => fmt_ok = CStr::from_ptr(v.u.s).to_bytes() == format.as_bytes(),
            (b"data", FMT_BYTE_ARRAY) if !v.u.ba.is_null() => {
                let ba = &*v.u.ba;
                data = Some(std::slice::from_raw_parts(ba.data as *const u8, ba.size));
            }
            _ => {}
        }
    }
    let data = data?;
    let bpp = bpp as i64;
    if !fmt_ok || w <= 0 || h <= 0 || stride < w * bpp || (data.len() as i64) < stride * (h - 1) + w * bpp {
        return None;
    }
    let (w, h, stride, bpp) = (w as usize, h as usize, stride as usize, bpp as usize);
    let mut out = Vec::with_capacity(w * h * bpp);
    for row in 0..h {
        out.extend_from_slice(&data[row * stride..row * stride + w * bpp]);
    }
    Some(Frame { w: w as u32, h: h as u32, data: out })
}

fn cstr(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap()
}
