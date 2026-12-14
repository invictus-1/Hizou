//! The phone's own photos and videos: choosing folders, looking through them and making covers.
//!
//! Folders are read where they are. Encrypting them and removing originals is secure.rs, the same as on
//! the PC. Deleting and putting back is trash.rs; in here is only what Android does for it.

use crate::db::{self, err, Lib, PHONE};
use crate::library::{self, Res};
use crate::{media, scan, secure, trash};
use jni::objects::{GlobalRef, JByteArray, JClass, JValue};
use jni::{JNIEnv, JavaVM};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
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
    hold(app);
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
                // What has waited 30 days goes, where Android doesn't see to that.
                if matches!(has_bin(), Ok(false)) && may_read().is_ok() {
                    let _ = trash::forget_hidden(&app.state::<Lib>());
                }
                match may_read().and_then(|_| job(&app, scan::run)) {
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

/// How many files of each folder are in no place at all: the encrypted copy was the only one, and it
/// isn't in its folder any more.
fn lost(lib: &Lib) -> Res<std::collections::HashMap<i64, i64>> {
    let here = super::bring::here(lib)?;
    let only = library::list(&lib.db(), &format!("select f.id,d.root_id from files f join folders d on d.id=f.folder_id where d.root_id>{PHONE} and f.blob is not null and f.original=0 and f.missing=0"), [], |r| Ok(json!([r.get::<_, i64>(0)?, r.get::<_, i64>(1)?])))?;
    let mut n = std::collections::HashMap::new();
    let ids = only.iter().filter_map(|f| Some((f[0].as_i64()?, f[1].as_i64()?)));
    ids.filter(|f| !here.contains(&f.0)).for_each(|f| *n.entry(f.1).or_insert(0) += 1);
    Ok(n)
}

/// The phone's folders in the library, and the usual ones that aren't in it yet.
#[tauri::command(async)]
pub fn phone_own(lib: State<Lib>) -> Res<Value> {
    let lost = lost(&lib)?;
    let mine = {
        let db = lib.db();
        let open = library::open(&lib);
        library::list(
            &db,
            &format!("select r.id,r.path,r.guard,count(f.id),coalesce(sum(f.size),0),coalesce(sum(f.blob is not null),0),coalesce(sum(f.blob is not null and f.original),0)
                from roots r left join folders d on d.root_id=r.id left join files f on f.folder_id=d.id and f.missing=0
                where r.id>{PHONE} and (r.videos or r.images) and not {} and (?1 or r.private=0) group by r.id order by r.path", db::safe_root("r")),
            [open],
            |r| {
                let path: String = r.get(1)?;
                Ok(json!({ "id": r.get::<_, i64>(0)?, "lost": lost.get(&r.get(0)?).copied().unwrap_or(0), "there": Path::new(&path).is_dir(), "path": path, "guard": r.get::<_, i64>(2)?, "files": r.get::<_, i64>(3)?, "bytes": r.get::<_, i64>(4)?,
                    "sealed": r.get::<_, i64>(5)?, "originals": r.get::<_, i64>(6)? }))
            },
        )?
    };
    let taken: Vec<String> = mine.iter().filter_map(|m| m["path"].as_str().map(String::from)).collect();
    let usual: Vec<String> = storages()
        .into_iter()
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

/* ---------- what encryption needs of Android (secure.rs) ---------- */

pub const NOT_ALLOWED: &str = "Android doesn't let Hizou read your files any more. Allow it again in Hizou's settings.";

/// May Hizou read the phone's files? Without that, all of them look as if they were gone.
pub fn may_read() -> Res<()> {
    if super::ask("access", json!({}))?["on"] == true { Ok(()) } else { Err(NOT_ALLOWED.into()) }
}

/// Is the storage a file is on there, and may Hizou read it?
pub fn reachable(path: &Path) -> bool {
    storage(&path.to_string_lossy()).is_some_and(|(s, _)| std::fs::read_dir(s).is_ok_and(|mut d| d.next().is_some())) && may_read().is_ok()
}

/// Into Android's bin, where they stay for 30 days. Gives the ones that are in there. What it doesn't
/// take stays where it is.
/// Each with the size and time it had when it was compared: one that changed since stays.
pub fn to_bin(paths: &[PathBuf], was: &[(u64, i64)]) -> Vec<PathBuf> {
    let (sizes, times): (Vec<u64>, Vec<i64>) = was.iter().copied().unzip();
    let kept = super::ask("bin", json!({ "paths": paths, "sizes": sizes, "times": times })).unwrap_or_default();
    kept["kept"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(PathBuf::from)).collect()
}

/// Android 9 and 10 have no bin.
fn has_bin() -> Res<bool> {
    Ok(super::ask("access", json!({}))?["bin"] == true)
}

/// Out of the bin again, each into the folder it's from. Gives the ones that are out.
pub fn from_bin(lib: &Lib, all: &[(PathBuf, PathBuf)]) -> Vec<PathBuf> {
    let mut out = some_from_bin(all);
    // Android can be busy with a file it only just got. A moment later it works.
    for wait in [400, 1200] {
        let left: Vec<_> = all.iter().filter(|a| !out.contains(&a.0) && a.0.is_file()).cloned().collect();
        if left.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(wait));
        out.extend(some_from_bin(&left));
    }
    let mut new = Vec::new();
    for (p, home) in all.iter().filter(|a| !out.contains(&a.0)).filter(|a| a.0.is_file()).collect::<Vec<_>>() {
        if let Ok(to) = trash::copy_out(lib, p, home) {
            new.extend([to, p.clone()]);
            out.push(p.clone());
        }
    }
    if !new.is_empty() {
        known(&new);
    }
    out
}

fn some_from_bin(all: &[(PathBuf, PathBuf)]) -> Vec<PathBuf> {
    let paths: Vec<&PathBuf> = all.iter().map(|a| &a.0).collect();
    let asked = if has_bin().unwrap_or(false) { super::ask("unbin", json!({ "paths": paths })).unwrap_or_default() } else { Value::Null };
    let list = |k: &str| -> Vec<PathBuf> { asked[k].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(PathBuf::from)).collect() };
    let (mut out, at) = (list("out"), list("at"));
    // Android didn't do it, or never had them. The file is right there under its hidden name.
    let mut new = Vec::new();
    // Android did it, but it has to be in its own folder. Not every phone's bin is the same.
    for (from, now) in out.clone().iter().zip(&at) {
        let Some((_, home)) = all.iter().find(|a| &a.0 == from) else { continue };
        if now.parent() != Some(home.as_path()) {
            match trash::unhide(now, home) {
                Some(to) => new.extend([to, now.clone()]),
                None => out.retain(|p| p != from),
            }
        }
    }
    for (p, home) in all {
        if out.contains(p) || !p.is_file() {
            continue;
        }
        if let Some(to) = trash::unhide(p, home) {
            new.extend([to, p.clone()]);
            out.push(p.clone());
        }
    }
    if !new.is_empty() {
        known(&new);
    }
    out
}

/// Into the phone's bin, or Hizou's own way of it where Android has none. Gives the ones that are in there.
pub fn put_in_bin(lib: &Lib, paths: &[PathBuf], was: &[(u64, i64)]) -> Vec<PathBuf> {
    match has_bin() {
        Ok(true) => to_bin(paths, was),
        Ok(false) => {
            let kept: Vec<PathBuf> = paths.iter().zip(was).filter(|(p, w)| trash::hide(lib, p, **w).is_some()).map(|p| p.0.clone()).collect();
            known(&kept); // its gallery doesn't show them any more
            kept
        }
        Err(_) => Vec::new(),
    }
}

/// Deletes photos and videos of this phone's folders: into the bin, for 30 days.
#[tauri::command(async)]
pub fn phone_delete(app: AppHandle, lib: State<Lib>, files: Vec<i64>) -> Res<trash::Done> {
    crate::library::may_see(&lib, &files)?;
    let _quiet = secure::Quiet::take()?;
    hold(&app); // Android lets it finish with the screen off
    let _turn = Turn::take(&lib)?;
    may_read()?;
    let bin = has_bin()?;
    let put = |paths: &[PathBuf], was: &[(u64, i64)]| {
        if bin {
            known(paths);
        }
        put_in_bin(&lib, paths, was)
    };
    let gone = |p: &Path| !p.exists() && reachable(p);
    trash::delete(&lib, &files, &put, &gone, &|done, all| {
        if all > 25 {
            let _ = app.emit("job", json!({ "what": "Deleting", "done": done, "total": all }));
        }
    })
    .inspect(|_| drop(app.emit("job", Value::Null)))
}

/// Waits until Android has looked at these.
pub fn known(paths: &[PathBuf]) {
    let _ = super::ask("seen", json!({ "paths": paths }));
}

static WRITTEN: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Tells Android about files that were written into its folders, a few at a time (`last`: all that's
/// left). Until then its gallery doesn't show them.
pub fn written(path: Option<&Path>, last: bool) {
    let mut all = WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
    all.extend(path.map(Path::to_path_buf));
    if !all.is_empty() && (last || all.len() >= 50) {
        super::tell("seen", json!({ "paths": std::mem::take(&mut *all) }));
    }
}

static HELD: AtomicBool = AtomicBool::new(false);

/// Android stops apps that aren't on the screen. While there's work, it's told so, and what's being
/// done goes on with the screen off. Only if it takes more than a moment.
pub fn hold(app: &AppHandle) {
    if HELD.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let busy = || secure::running() || app.state::<Lib>().busy.load(Ordering::SeqCst);
        let (mut told, mut tries) = (false, 0);
        std::thread::sleep(Duration::from_millis(900));
        loop {
            // Between two jobs there's a short gap.
            let quiet = (0..10).all(|_| {
                std::thread::sleep(Duration::from_millis(100));
                !busy()
            });
            if quiet {
                break;
            }
            if !told && tries < 5 {
                tries += 1;
                told = super::ask("hold", json!({ "on": true })).is_ok();
            }
        }
        if told {
            let _ = super::ask("hold", json!({ "on": false }));
        }
        HELD.store(false, Ordering::SeqCst);
        // Something began in the last moment.
        if busy() {
            hold(&app);
        }
    });
}

/// Where the phone keeps its encrypted files. A name of its own, so it's never the one from a PC.
const OWN_VAULT: &str = "Hizou Phone Vault";

/// More than one only if the password of an earlier one is lost.
fn own_vaults(storage: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    (1..10).map(|n| storage.join(if n == 1 { OWN_VAULT.to_string() } else { format!("{OWN_VAULT} {n}") }))
}

/// One that an earlier Hizou on this phone left behind.
pub fn left_behind(lib: &Lib, places: &Value) -> Option<PathBuf> {
    let here = secure::vault_dirs(&lib.db());
    // As Android tells them: apps can't always list where the cards are.
    let all: Vec<PathBuf> = places.as_array().into_iter().flatten().filter_map(|p| p["path"].as_str().map(PathBuf::from)).collect();
    all.iter().flat_map(|s| own_vaults(s).collect::<Vec<_>>()).find(|d| super::bring::is_vault(d) && !here.iter().any(|v| v.1 == *d))
}

fn storages() -> Vec<PathBuf> {
    std::fs::read_dir("/storage").into_iter().flatten().flatten().map(|e| e.path()).filter(|p| !p.ends_with("emulated") && !p.ends_with("self")).chain(["/storage/emulated/0".into()]).collect()
}

/// The folder for encrypted files, on one of the storages.
#[tauri::command(async)]
pub fn phone_vault(lib: State<Lib>, place: String) -> Res<()> {
    let _quiet = secure::Quiet::take()?;
    may_read()?;
    if !storage(&place).is_some_and(|s| s.1.is_empty()) {
        return Err("Choose this phone or its SD card.".into());
    }
    // Never into one that other keys belong to.
    let free = own_vaults(Path::new(&place)).find(|d| std::fs::symlink_metadata(d).is_err() || secure::ours(&lib, d));
    secure::use_dir(&lib, &free.ok_or("There are too many folders called Hizou Phone Vault already.")?)
}

/// Sets, changes or takes off the password of the gates.
#[tauri::command(async)]
pub fn phone_password(lib: State<Lib>, old: String, new: String) -> Res<Option<String>> {
    if super::bring::place(&lib).is_some() {
        return Err("This library came from your PC, and so does its password. Change it there, then open a newer copy here.".into());
    }
    let key = crate::gate::set(&lib, &old, &new)?;
    super::finger::forget(&lib);
    Ok(key)
}

/// Takes one of the phone's folders out of the library. The files stay where they are.
#[tauri::command(async)]
pub fn phone_remove(lib: State<Lib>, id: i64) -> Res<()> {
    if id <= PHONE {
        return Err("That folder belongs to the library from your PC.".into());
    }
    let _quiet = secure::Quiet::take()?;
    let _turn = Turn::take(&lib)?;
    library::remove_root(lib.clone(), id)
}

/// Are there folders of the phone's in the library?
pub fn any(lib: &Lib) -> Res<bool> {
    lib.db().query_row(&format!("select exists(select 1 from roots where id>{PHONE} and (videos or images))"), [], |r| r.get(0)).map_err(err)
}
