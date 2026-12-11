//! The phone's own photos and videos: choosing folders, looking through them and making covers.
//!
//! Folders are read where they are. Nothing in here moves, changes or deletes a file.

use crate::db::{self, err, Lib, PHONE};
use crate::library::{self, Res};
use crate::{media, scan, secure};
use jni::objects::{GlobalRef, JByteArray, JClass, JValue};
use jni::{JNIEnv, JavaVM};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

/* ---------- pictures only Android can read ---------- */

static KOTLIN: OnceLock<(JavaVM, GlobalRef)> = OnceLock::new();

/// Native.kt's own class. Other threads couldn't find it by its name.
pub fn remember(env: &JNIEnv, class: &JClass) {
    if let (Ok(vm), Ok(c)) = (env.get_java_vm(), env.new_global_ref(class)) {
        let _ = KOTLIN.set((vm, c));
    }
}

/// Any picture Android can open (HEIC above all) as a JPEG the right way up, no longer than `longest`,
/// and how big it really is. It stays in memory all the way.
pub fn picture(bytes: &[u8], longest: u32) -> Option<(Vec<u8>, u32, u32)> {
    let (vm, class) = KOTLIN.get()?;
    let mut env = vm.attach_current_thread().ok()?;
    let made = env.with_local_frame(8, |env| -> jni::errors::Result<Vec<u8>> {
        let b = env.byte_array_from_slice(bytes)?;
        let class: &JClass = class.as_obj().into();
        let out = env.call_static_method(class, "picture", "([BI)[B", &[JValue::Object(&b), JValue::Int(longest as i32)])?.l()?;
        if out.is_null() { Ok(Vec::new()) } else { env.convert_byte_array(JByteArray::from(out)) }
    });
    if made.is_err() {
        let _ = env.exception_clear();
    }
    let mut made = made.ok().filter(|m| m.len() > 8)?;
    let jpg = made.split_off(8);
    let int = |i: usize| u32::from_be_bytes([made[i], made[i + 1], made[i + 2], made[i + 3]]);
    Some((jpg, int(0), int(4)))
}

/* ---------- looking through the folders ---------- */

/// One long job at a time, with the page hearing how it goes.
fn job<T>(app: &AppHandle, work: impl FnOnce(&Lib, crate::import::Progress) -> Res<T>) -> Res<T> {
    let lib = app.state::<Lib>();
    if lib.busy.swap(true, Ordering::SeqCst) {
        return Err(BUSY.into());
    }
    struct Done<'a>(&'a AppHandle);
    impl Drop for Done<'_> {
        fn drop(&mut self) {
            self.0.state::<Lib>().busy.store(false, Ordering::SeqCst);
            let _ = self.0.emit("job", Value::Null);
        }
    }
    let _done = Done(app);
    let last = Mutex::new((String::new(), Instant::now()));
    work(&lib, &|what, done, total| {
        let mut l = last.lock().unwrap_or_else(|e| e.into_inner());
        if l.0 == what && l.1.elapsed() < Duration::from_millis(400) {
            return;
        }
        *l = (what.to_string(), Instant::now());
        // Behind shut gates nobody is told anything.
        let made = std::mem::take(&mut *media::MADE.lock().unwrap_or_else(|e| e.into_inner()));
        if !lib.gate_shut() {
            let _ = app.emit("job", json!({ "what": what, "done": done, "total": total }));
            if !made.is_empty() {
                let _ = app.emit("covers", made);
            }
        }
    })
}

pub const BUSY: &str = "Hizou is still busy with the last job. Try again when it's done.";

/// Holds back what makes covers, and waits until nothing else is at work in the library.
pub struct Turn;
impl Turn {
    pub fn take(lib: &Lib) -> Res<Turn> {
        media::YIELD.store(true, Ordering::SeqCst);
        let turn = Turn;
        let since = Instant::now();
        while lib.busy.load(Ordering::SeqCst) {
            if since.elapsed() > Duration::from_secs(40) {
                return Err(BUSY.into());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(turn)
    }
}
impl Drop for Turn {
    fn drop(&mut self) {
        media::YIELD.store(false, Ordering::SeqCst);
    }
}

static LOOKING: AtomicBool = AtomicBool::new(false);
static AGAIN: AtomicBool = AtomicBool::new(false);

/// Looks for what's new in the phone's folders, then makes covers, in the background. "looked" says
/// that there's something to show.
pub fn look(app: &AppHandle) {
    AGAIN.store(true, Ordering::SeqCst);
    if LOOKING.swap(true, Ordering::SeqCst) {
        return; // it goes around once more
    }
    let app = app.clone();
    std::thread::spawn(move || {
        loop {
            while AGAIN.swap(false, Ordering::SeqCst) {
                let tell = |v: Value| {
                    if !app.state::<Lib>().gate_shut() {
                        let _ = app.emit("looked", v);
                    }
                };
                match job(&app, scan::run) {
                    Ok(s) => tell(json!({ "new": s.added, "changed": s != scan::Summary::default() })),
                    Err(e) => tell(json!({ "error": e })),
                }
                if matches!(job(&app, media::run), Ok(n) if n > 0) {
                    tell(json!({ "new": 0, "changed": true }));
                }
                // Somebody else had a turn in between. What's left is done after that.
                while media::YIELD.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(100));
                    AGAIN.store(true, Ordering::SeqCst);
                }
            }
            LOOKING.store(false, Ordering::SeqCst);
            // Asked for in the moment between the last round and this.
            if !AGAIN.load(Ordering::SeqCst) || LOOKING.swap(true, Ordering::SeqCst) {
                return;
            }
        }
    });
}

#[tauri::command(async)]
pub fn phone_look(app: AppHandle) {
    look(&app);
}

/* ---------- the folders ---------- */

/// The folder of a storage itself: "/storage/emulated/0", "/storage/1234-ABCD".
fn storage(path: &str) -> Option<(&str, &str)> {
    let rest = path.strip_prefix("/storage/")?;
    let deep = if rest.starts_with("emulated/") { 2 } else { 1 };
    let at = rest.match_indices('/').nth(deep - 1).map_or(rest.len(), |m| m.0) + "/storage/".len();
    Some((&path[..at], path[at..].trim_matches('/')))
}

/// Why a folder can't be one of the library's, if it can't.
fn unfit(lib: &Lib, path: &str) -> Option<String> {
    let inner = match storage(path) {
        Some((_, inner)) => inner,
        None => return Some("Choose a folder on this phone or its SD card.".into()),
    };
    if inner.is_empty() {
        return Some("That's the whole storage. Choose the folders in it that hold your photos and videos.".into());
    }
    if inner.split('/').next().is_some_and(|f| f.eq_ignore_ascii_case("Android")) {
        return Some("Other apps keep their own files in there. Choose another folder.".into());
    }
    let near = |d: &Path| db::within(path, &d.to_string_lossy()) || db::within(&d.to_string_lossy(), path);
    if secure::vault_dirs(&lib.db()).iter().any(|d| near(&d.1)) {
        return Some("Encrypted files are kept in there, so it can't be a folder of photos too. Choose another one.".into());
    }
    None
}

/// The phone's folders in the library, and the usual ones that aren't in it yet.
#[tauri::command(async)]
pub fn phone_own(lib: State<Lib>) -> Res<Value> {
    let mine = {
        let db = lib.db();
        let open = library::open(&lib);
        library::list(
            &db,
            &format!("select r.id,r.path,r.guard,count(f.id),coalesce(sum(f.size),0),coalesce(sum(f.blob is not null),0),coalesce(sum(f.blob is not null and f.original),0)
                from roots r left join folders d on d.root_id=r.id left join files f on f.folder_id=d.id and f.missing=0
                where r.id>{PHONE} and (r.videos or r.images) and (?1 or r.private=0) group by r.id order by r.path"),
            [open],
            |r| {
                let path: String = r.get(1)?;
                Ok(json!({ "id": r.get::<_, i64>(0)?, "there": Path::new(&path).is_dir(), "path": path, "guard": r.get::<_, i64>(2)?, "files": r.get::<_, i64>(3)?, "bytes": r.get::<_, i64>(4)?,
                    "sealed": r.get::<_, i64>(5)?, "originals": r.get::<_, i64>(6)? }))
            },
        )?
    };
    let taken: Vec<String> = mine.iter().filter_map(|m| m["path"].as_str().map(String::from)).collect();
    let usual: Vec<String> = std::fs::read_dir("/storage")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| !p.ends_with("emulated") && !p.ends_with("self"))
        .chain(["/storage/emulated/0".into()])
        .flat_map(|s| ["DCIM", "Pictures", "Movies", "Download"].map(|n| s.join(n)))
        .filter(|p| p.is_dir())
        .map(|p| p.to_string_lossy().into_owned())
        .filter(|p| !taken.iter().any(|t| db::within(p, t)) && unfit(&lib, p).is_none())
        .collect();
    Ok(json!({ "folders": mine, "usual": usual }))
}

/// Adds folders to the library and starts looking through them.
#[tauri::command(async)]
pub fn phone_add(app: AppHandle, lib: State<Lib>, paths: Vec<String>) -> Res<()> {
    let mut real = Vec::new();
    for p in &paths {
        // Where it really is, so that no "..", link or other name leads around the checks.
        let at = std::fs::canonicalize(p).map_err(|_| format!("{p} can't be opened."))?.to_string_lossy().into_owned();
        if let Some(why) = unfit(&lib, &at) {
            return Err(why);
        }
        std::fs::read_dir(&at).map_err(|_| format!("{p} can't be opened."))?;
        real.push(at);
    }
    let done = {
        let _turn = Turn::take(&lib)?;
        real.into_iter().try_for_each(|p| library::add_root(lib.clone(), p).map(|_| ()))
    };
    look(&app);
    done
}

/// Takes one of the phone's folders out of the library. The files stay where they are.
#[tauri::command(async)]
pub fn phone_remove(lib: State<Lib>, id: i64) -> Res<()> {
    if id <= PHONE {
        return Err("That folder belongs to the library from your PC.".into());
    }
    let _turn = Turn::take(&lib)?;
    library::remove_root(lib.clone(), id)
}

/// Are there folders of the phone's in the library?
pub fn any(lib: &Lib) -> Res<bool> {
    lib.db().query_row(&format!("select exists(select 1 from roots where id>{PHONE} and (videos or images))"), [], |r| r.get(0)).map_err(err)
}
