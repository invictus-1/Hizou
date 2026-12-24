//! Hizou on the phone: starting up, and the commands only the phone has. Everything else is the
//! same code as on the PC.

mod bring;
mod finger;
pub mod own;
pub mod order;
pub mod shade;
pub mod stage;

use crate::db::{self, Lib};
use crate::library::{self, Res};
use crate::{clip, edit, eye, gate, language, player, safe, secure, tags, trash, trouble, vault};
use crate::problem_list::Problem;
use crate::problems::{self, note, Detail};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use tauri::plugin::PluginHandle;
use tauri::{AppHandle, Emitter, Manager, State, Wry};

/// PhonePlugin.kt, for what only Android can do.
static ANDROID: OnceLock<PluginHandle<Wry>> = OnceLock::new();
static APP: OnceLock<AppHandle> = OnceLock::new();

fn ask(what: &str, args: Value) -> Res<Value> {
    ANDROID.get().ok_or("Hizou is still starting.")?.run_mobile_plugin::<Value>(what, args).map_err(|e| e.to_string())
}

/// `ask`, without waiting for it.
fn tell(what: &'static str, args: Value) {
    std::thread::spawn(move || drop(ask(what, args)));
}

/// Locks, and closes what's open. Whatever is on screen goes first.
pub fn put_away(app: &AppHandle) {
    let lib = app.state::<Lib>();
    let player = player::get(app);
    if let Some(p) = &player {
        p.hush();
        p.forget();
    }
    lib.inside.store(false, Ordering::SeqCst);
    secure::vault_cancel();
    if lib.has_pin.load(Ordering::Relaxed) {
        lib.unlocked.store(false, Ordering::Relaxed);
    }
    let _ = app.emit("locked", lib.gate_shut());
    if let Some(p) = player {
        p.close_all(app);
    }
}

pub fn hide_now(app: &AppHandle) {
    put_away(app);
    tell("leave", json!({}));
}

/// Opens the encrypted library with the keys the password gave.
pub fn open_vault(app: &AppHandle, lib: &Lib, keys: Arc<vault::Keys>) -> Res<()> {
    let mut damaged = false;
    if let Err(e) = lib.enter(keys.clone(), false) {
        damaged = true;
        if e != db::GONE && !db::damaged(&e) {
            return Err(e);
        }
        if lib.opens_backup(&keys) != Some(true) {
            return Err("Hizou's encrypted library is damaged, and there's no good backup of it on this phone. Your encrypted files are still in their folder. Hizou on a PC can open it.".into());
        }
        // Only favourites, plays and the like can be missing from a backup. Better than no library.
        let day = db::newest_backup(&lib.dir, true).and_then(|p| Some(p.file_stem()?.to_string_lossy().replace("library-", ""))).unwrap_or_default();
        lib.enter_restored(keys)?;
        let _ = SAID.set(db::restored(&day));
    }
    trouble::unlocked(lib);
    if damaged {
        trouble::library(Problem::LibraryDamaged);
    }
    db::number_high(&lib.db())?;
    settle(lib);
    let (dir, keys) = (lib.dir.clone(), lib.keys());
    std::thread::spawn(move || Lib::daily_backup(&dir, keys).inspect_err(|_| trouble::library(Problem::Backup)));
    secure::wake(app);
    Ok(())
}

/// Where the covers are.
fn settle(lib: &Lib) {
    *lib.pictures.write().unwrap_or_else(|e| e.into_inner()) = bring::place(lib).map(|p| p.join("library").join("media"));
}

/* ---------- leaving and coming back ---------- */

/// When Hizou went out of sight. 0 while it's there.
static AWAY: AtomicI64 = AtomicI64::new(0);

/// Minutes until the gates shut by themselves after leaving. 0: at once. -1: never.
fn patience(lib: &Lib) -> i64 {
    lib.meta("phone_patience").and_then(|v| v.parse().ok()).unwrap_or(1)
}

fn shut_if_late(app: &AppHandle) {
    let (lib, since) = (app.state::<Lib>(), AWAY.load(Ordering::SeqCst));
    let gate = lib.has_gate.load(Ordering::SeqCst);
    // Without a password, private folders still go out of sight again.
    let open = if gate { !lib.gate_shut() } else { lib.has_pin.load(Ordering::Relaxed) && lib.unlocked.load(Ordering::Relaxed) };
    if since == 0 || !open {
        return;
    }
    // "Never" is a choice about the gates.
    let wait = match patience(&lib) {
        -1 if !gate => 1,
        n => n,
    };
    // A clock that went back counts as late.
    let gone = db::now() - since;
    if wait >= 0 && (gone >= wait * 60_000 || gone < 0) {
        put_away(app);
    }
}

/// Kotlin says when Hizou goes out of sight, and waits for this before it shows it again.
#[no_mangle]
pub extern "system" fn Java_app_hizou_library_Native_away(_: jni::JNIEnv, _: jni::objects::JClass, away: jni::sys::jboolean) {
    let Some(app) = APP.get() else { return };
    if away == 0 {
        shut_if_late(app);
        AWAY.store(0, Ordering::SeqCst);
        return;
    }
    AWAY.store(db::now(), Ordering::SeqCst);
    // Android may end Hizou from here on without another word.
    std::thread::spawn(problems::flush);
    if let Some(p) = player::get(app) {
        let _ = p.control(app, "pause", "yes");
    }
    shut_if_late(app);
    let app = app.clone();
    std::thread::spawn(move || {
        // Android may stop this with the app. Then it's looked at when Hizou comes back.
        while AWAY.load(Ordering::SeqCst) != 0 {
            std::thread::sleep(std::time::Duration::from_secs(5));
            shut_if_late(&app);
        }
    });
}

/// A call, another app's sound, or headphones that were pulled out.
#[no_mangle]
pub extern "system" fn Java_app_hizou_library_Native_hush(_: jni::JNIEnv, _: jni::objects::JClass) {
    if let Some((app, p)) = APP.get().and_then(|a| Some((a, player::get(a)?))) {
        let _ = p.control(app, "pause", "yes");
    }
}

/* ---------- commands ---------- */

/// What happened to a damaged library when Hizou started (Lib::begin).
static SAID: OnceLock<String> = OnceLock::new();

/// What the first screen needs to know.
#[tauri::command(async)]
fn phone_start(lib: State<Lib>) -> Res<Value> {
    let files = ask("access", json!({}))?;
    let from = bring::place(&lib);
    // Encrypted files from before Hizou was uninstalled. Nobody has to look for them.
    let left = own::left_behind(&lib, &files["places"]);
    let mut places = files["places"].clone();
    for p in places.as_array_mut().into_iter().flatten() {
        p["free"] = json!(p["path"].as_str().and_then(|at| secure::free(Path::new(at))));
    }
    Ok(json!({ "access": files["on"], "places": places, "bin": files["bin"], "left": left.map(|p| p.to_string_lossy().into_owned()), "patience": patience(&lib), "new": library::is_empty(&lib) && from.is_none(),
        "from": from.as_ref().map(|p| p.to_string_lossy().into_owned()), "there": from.is_none_or(|p| p.join("files").is_dir()), "own": own::any(&lib)?, "shots": lib.meta(library::SHOTS).as_deref() == Some("1"), "said": SAID.get() }))
}

/// Android's own screen, where Hizou is allowed to read folders.
#[tauri::command(async)]
fn phone_allow() -> Res<()> {
    ask("allow", json!({})).map(|_| ())
}

/// The folders in a folder, and whether each is a vault.
#[tauri::command(async)]
fn phone_folders(path: String) -> Res<Value> {
    let at = Path::new(&path);
    let mut all: Vec<(String, PathBuf)> = std::fs::read_dir(at)
        .map_err(|_| "This folder can't be opened.")?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .filter(|f| !f.0.starts_with('.'))
        .collect();
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
    all.sort_by_cached_key(|f| f.0.to_lowercase());
    all.sort_by(|a, b| order::natural(&wide(&a.0), &wide(&b.0)));
    let up = at.parent().map(|p| p.to_string_lossy().into_owned());
    Ok(json!({ "path": path, "up": up, "vault": bring::is_vault(at), "folders": all.into_iter().map(|(name, p)| json!({ "name": name, "path": p.to_string_lossy(), "vault": bring::is_vault(&p) })).collect::<Vec<_>>() }))
}

/// Opens a vault from the PC with its password, or the phone's own one that an earlier Hizou left.
#[tauri::command(async)]
fn phone_bring(app: AppHandle, lib: State<Lib>, path: String, password: String) -> Res<()> {
    let _turn = own::Turn::take(&lib)?;
    let _quiet = secure::Quiet::take()?;
    if lib.busy.swap(true, Ordering::SeqCst) {
        return Err(own::BUSY.into());
    }
    if let Some(p) = player::get(&app) {
        p.close_all(&app);
    }
    let from = Path::new(&path);
    let done = if from.join(secure::ON_PHONE).is_file() { bring::reopen(&lib, from, &password) } else { bring::bring(&lib, from, &password) };
    lib.busy.store(false, Ordering::SeqCst);
    // Whatever came of it: the library may be another one now, also if something failed after that.
    if lib.sealed.load(Ordering::SeqCst) {
        trouble::moved(&lib);
    }
    done?;
    settle(&lib);
    lib.inside.store(true, Ordering::SeqCst);
    Ok(())
}

#[tauri::command(async)]
fn phone_patience(lib: State<Lib>, minutes: i64) -> Res<()> {
    lib.set_meta("phone_patience", Some(&minutes.clamp(-1, 60).to_string()))
}

/// The library as on the PC, but only with what's really on the phone.
#[tauri::command(async)]
fn library(lib: State<Lib>) -> Res<tauri::ipc::Response> {
    loop {
        let all = library::open(&lib);
        let mut v = library::everything(&lib, all)?;
        let here = bring::here(&lib)?;
        let rows = match v["rows"].take() {
            Value::Array(rows) => rows,
            _ => Vec::new(),
        };
        v["served"] = true.into(); // pictures come from secure.rs, encrypted or not
        v["away"] = rows.iter().filter(|r| !r[0].as_i64().is_some_and(|f| here.contains(&f))).count().into();
        v["rows"] = library::in_order(there(rows, |f| here.contains(&f))).into();
        if library::open(&lib) == all {
            return Ok(tauri::ipc::Response::new(v.to_string()));
        }
    }
}

/// The rows whose file is here. If an item's first file isn't, another copy of it stands in.
fn there(rows: Vec<Value>, here: impl Fn(i64) -> bool) -> Vec<Value> {
    let mut rows: Vec<Value> = rows.into_iter().filter(|r| r[0].as_i64().is_some_and(&here)).collect();
    let mut led: std::collections::HashSet<i64> = rows.iter().filter(|r| r[3] == 1).filter_map(|r| r[1].as_i64()).collect();
    for r in &mut rows {
        if r[1].as_i64().is_some_and(|i| led.insert(i)) {
            r[3] = 1.into();
        }
        r[11] = 0.into(); // "missing" was about the PC
    }
    rows
}

#[tauri::command(async)]
fn lock(app: AppHandle, lib: State<Lib>) {
    if lib.has_pin.load(Ordering::Relaxed) {
        lib.unlocked.store(false, Ordering::Relaxed);
    }
    if let Some(p) = player::get(&app) {
        p.close_all(&app);
    }
}

#[tauri::command(async)]
fn play(app: AppHandle, queue: Vec<i64>, at: usize, from: Option<f64>) -> Res<()> {
    let p = player::start(&app).inspect_err(|_| note(Problem::Player, Detail::None))?;
    // One video at a time for now.
    p.forget();
    p.open(&app, queue, at, from, player::Place::Front)
}

#[tauri::command(async)]
fn player_do(app: AppHandle, what: String, value: Option<String>) -> Res<()> {
    player::get(&app).ok_or("Nothing is playing.")?.control(&app, &what, &value.unwrap_or_default())
}

#[tauri::command(async)]
fn player_tracks(app: AppHandle) -> Option<String> {
    player::get(&app)?.tracks()
}

/// Upright, sideways, or as the phone is held.
#[tauri::command(async)]
fn phone_turn(way: String) -> Res<()> {
    ask("turn", json!({ "way": way })).map(|_| ())
}

/// Light or dark signs in the status bar, to go with the theme.
#[tauri::command(async)]
fn phone_bars(light: bool, hidden: bool) -> Res<()> {
    ask("bars", json!({ "light": light, "hidden": hidden })).map(|_| ())
}

/// Where a finger that begins at the side of the screen means the page, and not "go back". `at` is the top and
/// the height of each place, one after the other. Android takes at most 200 points of each side.
#[tauri::command(async)]
fn phone_edges(at: Vec<i64>) -> Res<()> {
    ask("edges", json!({ "at": at })).map(|_| ())
}

#[tauri::command(async)]
fn phone_leave() -> Res<()> {
    ask("leave", json!({})).map(|_| ())
}

/// Answers nothing but the gate while that's shut.
fn gated(handler: impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static) -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    const ALSO: [&str; 5] = ["phone_shade", "phone_bars", "phone_edges", "phone_leave", "phone_turn"];
    move |invoke| {
        let what = invoke.message.command();
        if !ALSO.contains(&what) && gate::refuses(&invoke.message.webview_ref().state::<Lib>(), what) {
            invoke.resolver.reject("The gates are shut.");
            return true;
        }
        handler(invoke)
    }
}

/// The only page the webview may show: Hizou itself.
fn allowed(url: &tauri::Url) -> bool {
    url.scheme() == "tauri" || (matches!(url.scheme(), "http" | "https") && url.host_str() == Some("tauri.localhost"))
}

#[tauri::mobile_entry_point]
pub fn run() {
    tauri::Builder::default()
        .manage(player::Slot::default())
        .register_asynchronous_uri_scheme_protocol("vault", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || responder.respond(secure::answer(&app.state::<Lib>(), &request)));
        })
        .plugin(tauri::plugin::Builder::<Wry, ()>::new("navigation-guard").on_navigation(|_, url| allowed(url)).build())
        .plugin(
            tauri::plugin::Builder::<Wry, ()>::new("phone")
                .setup(|_, api| {
                    let _ = ANDROID.set(api.register_android_plugin("app.hizou.library", "PhonePlugin")?);
                    Ok(())
                })
                .build(),
        )
        .setup(|app| {
            let dir = app.path().app_data_dir()?.join("library");
            bring::mend(&dir);
            trouble::early(&dir);
            let (lib, said) = Lib::begin(&dir).inspect_err(|_| trouble::library(Problem::LibraryOpen))?;
            if let Some(said) = said {
                trouble::library(Problem::LibraryDamaged);
                let _ = SAID.set(said);
            }
            trouble::as_chosen(&lib);
            if !lib.waiting() {
                db::number_high(&lib.db())?;
                edit::tidy_up(&lib);
                std::thread::spawn(move || Lib::daily_backup(&dir, None).inspect_err(|_| trouble::library(Problem::Backup)));
            }
            app.manage(lib);
            secure::serve_from(app.handle());
            let _ = eye::ENGINE.set(stage::ENGINE.into());
            let _ = APP.set(app.handle().clone());
            let config = app.config().app.windows.iter().find(|w| w.label == "main").cloned().ok_or("no window")?;
            tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?.build()?;
            Ok(())
        })
        .invoke_handler(gated(tauri::generate_handler![
            gate::gate_shut,
            gate::gate_enter,
            gate::gate_close,
            phone_start,
            phone_allow,
            phone_folders,
            phone_bring,
            own::phone_look,
            own::phone_own,
            own::phone_add,
            own::phone_remove,
            own::phone_vault,
            own::phone_password,
            finger::finger,
            finger::finger_set,
            finger::finger_off,
            finger::finger_enter,
            secure::vault_status,
            secure::vault_begin,
            secure::vault_cancel,
            secure::vault_confirm,
            secure::vault_guard,
            secure::vault_encrypt,
            edit::edit_source,
            edit::edit_save,
            edit::edit_save_text,
            edit::edit_older,
            edit::edit_older_picture,
            edit::edit_bring_back,
            trouble::problem_log,
            trouble::problem_clear,
            trouble::problem_record,
            trouble::problem_page,
            trouble::problem_crashed,
            clip::cut_look,
            clip::cut_points,
            clip::cut_fits,
            clip::cut_open,
            clip::cut_place,
            clip::cut_do,
            clip::cut_frame,
            clip::cut_save,
            clip::cut_still,
            clip::cut_cancel,
            clip::cut_crop,
            secure::vault_remove_originals,
            secure::vault_put_back,
            secure::vault_check,
            secure::vault_export,
            secure::vault_deleted,
            own::phone_delete,
            trash::bin_list,
            trash::bin_picture,
            trash::bin_restore,
            trash::bin_delete,
            secure::vault_off,
            safe::safe_in,
            safe::safe_out,
            safe::safe_go_on,
            safe::safe_make,
            safe::safe_change,
            safe::safe_remove,
            safe::safe_hide,
            safe::safe_rename,
            secure::vault_stop,
            phone_patience,
            shade::phone_shade,
            shade::phone_shots,
            phone_turn,
            phone_bars,
            phone_edges,
            phone_leave,
            library,
            lock,
            play,
            player_do,
            player_tracks,
            library::unlock,
            library::set_pin,
            library::set_root,
            library::details,
            library::count_o,
            library::set_favorite,
            library::set_title,
            language::words,
            language::set_language,
            library::stats,
            tags::tags,
            tags::tag_items,
        ]))
        .run(tauri::generate_context!())
        .expect("error while running Hizou");
}
