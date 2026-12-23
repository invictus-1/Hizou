//! Where videos are drawn on the phone: an Android Surface behind the page. The page has a hole in
//! it while a video is open, and the controls are part of the page.
//!
//! The names are win.rs's, so player.rs is the same on both.

use crate::mpv::Mpv;
use jni::objects::{GlobalRef, JClass, JObject};
use jni::sys::jint;
use jni::JNIEnv;
use std::ffi::{c_char, c_int, c_void};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::AppHandle;

/// Found by name: Kotlin has loaded it already (Native.kt).
pub const ENGINE: &str = "libmpv.so";

#[derive(Default)]
struct Stage {
    mpv: Option<Arc<Mpv>>,
    surface: Option<GlobalRef>,
    size: Option<(i32, i32)>,
}

static STAGE: Mutex<Stage> = Mutex::new(Stage { mpv: None, surface: None, size: None });

fn stage() -> MutexGuard<'static, Stage> {
    STAGE.lock().unwrap_or_else(|e| e.into_inner())
}

impl Stage {
    fn attach(&self) {
        let (Some(m), Some(s)) = (&self.mpv, &self.surface) else { return };
        m.opt_i64("wid", s.as_obj().as_raw() as i64);
        m.set_prop("force-window", "yes");
        m.set_prop("vo", "gpu-next");
        if let Some((w, h)) = self.size {
            m.set_prop("android-surface-size", &format!("{w}x{h}"));
        }
    }
}

/// Another app is in front, or the screen is off.
pub fn away() -> bool {
    super::AWAY.load(Ordering::SeqCst) != 0
}

/// The engine is there. The Surface may have been first.
pub fn begin(mpv: Arc<Mpv>) {
    let mut s = stage();
    s.mpv = Some(mpv);
    s.attach();
}

pub fn configure(m: &Mpv, data: &Path) {
    for (k, v) in [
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
        ("idle", "yes"),
        ("keep-open", "yes"),
        ("input-default-bindings", "no"),
        ("input-builtin-bindings", "no"),
        ("input-vo-keyboard", "no"),
        // It starts without a Surface. A video that's opened before there is one is kept.
        ("force-window", "no"),
        ("vo", "null"),
        ("gpu-context", "android"),
        ("opengl-es", "yes"),
        ("hwdec", "mediacodec,mediacodec-copy"),
        ("background-color", "#000000"),
        // The file as it was made.
        ("deband", "no"),
        ("target-colorspace-hint", "auto"),
        ("tone-mapping", "bt.2390"),
        ("hdr-compute-peak", "no"),
        ("gpu-shader-cache", "yes"),
        ("ao", "audiotrack,opensles"),
        ("audio-set-media-role", "yes"),
        ("audio-normalize-downmix", "no"),
        ("audio-channels", "auto-safe"),
        ("replaygain", "no"),
        ("cache", "yes"),
        // An app that takes less memory is kept longer in the background.
        ("demuxer-max-bytes", "64MiB"),
        ("demuxer-max-back-bytes", "32MiB"),
        ("demuxer-readahead-secs", "30"),
        ("osd-bar", "no"),
        ("osd-level", "0"),
        ("sub-font", "sans-serif"),
        ("sub-auto", "fuzzy"),
        // Hizou keeps the resume points. mpv must not leave its own trail.
        ("save-position-on-quit", "no"),
        ("resume-playback", "no"),
    ] {
        m.opt(k, v);
    }
    m.opt("gpu-shader-cache-dir", &data.join("shader-cache").to_string_lossy());
}

pub fn fit_stage(_: isize, _: isize, show: bool) {
    if show {
        super::tell("stage", serde_json::json!({ "on": true }));
    }
}

pub fn hide_stage(_: isize) {
    ON.store(false, Ordering::Relaxed);
    super::tell("playing", serde_json::json!({ "on": false }));
    super::tell("stage", serde_json::json!({ "on": false }));
}

pub fn enable_interface(_: isize, _: isize, _: bool) {}
pub fn focus_stage(_: isize) {}

static ON: AtomicBool = AtomicBool::new(false);

/// Playing or not: the screen stays on, and other apps' sound makes room.
pub fn playing(_: &AppHandle, on: bool) {
    if ON.swap(on, Ordering::Relaxed) != on {
        super::tell("playing", serde_json::json!({ "on": on }));
    }
}

/// FFmpeg's hardware decoders call into Java, so they need the machine and the app.
#[no_mangle]
pub unsafe extern "system" fn Java_app_hizou_library_Native_init(env: JNIEnv, class: JClass, ctx: JObject) {
    extern "C" {
        fn setlocale(cat: c_int, locale: *const c_char) -> *mut c_char;
    }
    super::own::remember(&env, &class);
    setlocale(1, c"C".as_ptr()); // mpv and libass want numbers with a point
    let Some(lib) = crate::win::load_library(Path::new("libavcodec.so")) else { return };
    let call = |name: &str, p: *mut c_void| {
        if let Some(f) = crate::win::get_proc(lib, name) {
            let f: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int = std::mem::transmute(f);
            f(p, std::ptr::null_mut());
        }
    };
    if let Ok(vm) = env.get_java_vm() {
        call("av_jni_set_java_vm", vm.get_java_vm_pointer().cast());
    }
    if let Ok(ctx) = env.new_global_ref(ctx) {
        call("av_jni_set_android_app_ctx", ctx.as_obj().as_raw().cast());
        std::mem::forget(ctx); // for as long as the app runs
    }
}

#[no_mangle]
pub extern "system" fn Java_app_hizou_library_Native_attach(env: JNIEnv, _: JClass, surface: JObject) {
    let mut s = stage();
    let was = s.surface.take();
    s.surface = env.new_global_ref(surface).ok();
    s.attach();
    drop(was);
}

#[no_mangle]
pub extern "system" fn Java_app_hizou_library_Native_resize(_: JNIEnv, _: JClass, w: jint, h: jint) {
    let mut s = stage();
    s.size = Some((w, h));
    if let Some(m) = s.mpv.as_ref().filter(|_| s.surface.is_some()) {
        m.set_prop("android-surface-size", &format!("{w}x{h}"));
    }
}

/// The Surface is going away: nothing may draw on it once this returns.
#[no_mangle]
pub extern "system" fn Java_app_hizou_library_Native_detach(_: JNIEnv, _: JClass) {
    let mut s = stage();
    if let Some(m) = &s.mpv {
        m.set_prop("vo", "null");
        m.set_prop("force-window", "no");
        m.opt_i64("wid", 0);
    }
    s.surface = None;
}
