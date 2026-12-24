//! Hizou Setup: an animated per-user installer and uninstaller, based on Gazou's.
//!
//! Hizou's files sit compressed at the end of this exe (installer/pack.mjs). Installing unpacks them
//! to %LOCALAPPDATA%\Programs\Hizou, adds shortcuts and an entry in Settings → Apps. No
//! administrator rights are needed. A copy of this exe without the files, "Uninstall Hizou.exe",
//! removes it all again.
//!
//! The library (%APPDATA%\Hizou: plays, history, covers) is never touched by either.
//!
//! `--update` (how Hizou updates itself) waits for Hizou to close, installs and opens it again.
//! `--silent` installs (or, with `--uninstall`, removes) without showing anything.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod alt;
mod guard;
mod webview2;
#[path = "../../../src-tauri/src/words.rs"]
mod words;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindowBuilder};
use winreg::enums::*;
use winreg::RegKey;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const APP: &str = "Hizou";
const EXE: &str = "Hizou.exe";
const UNINSTALLER: &str = "Uninstall Hizou.exe";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Hizou";
/// The world the setup showed last. A new Hizou starts in it.
const WORLD: &str = "world.txt";
const MAGIC: &[u8; 8] = b"HIZOUPK1";

const DETACHED_PROCESS: u32 = 0x0000_0008;

/// Tests install here instead, without shortcuts or a Settings → Apps entry.
fn test_dir() -> Option<PathBuf> {
    std::env::var_os("HIZOU_TEST_INSTALL").map(PathBuf::from)
}
fn install_dir() -> PathBuf {
    if let Some(d) = test_dir() {
        return d;
    }
    dirs::data_local_dir().unwrap_or_default().join("Programs").join(APP)
}
fn library_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_default().join(APP)
}
fn start_menu_link() -> PathBuf {
    dirs::data_dir().unwrap_or_default().join(r"Microsoft\Windows\Start Menu\Programs").join("Hizou.lnk")
}
fn desktop_link() -> Option<PathBuf> {
    dirs::desktop_dir().map(|d| d.join("Hizou.lnk"))
}

/* ---------- the packed files ---------- */

#[derive(Deserialize)]
struct Packed {
    name: String,
    size: u64,
    sha256: String,
}

struct Payload {
    exe: File,
    /// Where this exe's own code ends and the packed files begin.
    start: u64,
    len: u64,
    files: Vec<Packed>,
}

impl Payload {
    fn open() -> std::io::Result<Payload> {
        let bad = || std::io::Error::new(ErrorKind::InvalidData, words::tr("This setup file is incomplete. Download it again."));
        let mut exe = File::open(std::env::current_exe()?)?;
        let end = exe.seek(SeekFrom::End(-20)).map_err(|_| bad())?;
        let mut tail = [0u8; 20];
        exe.read_exact(&mut tail)?;
        let start = u64::from_le_bytes(tail[..8].try_into().unwrap());
        let list = u32::from_le_bytes(tail[8..12].try_into().unwrap()) as u64;
        if list > 65536 || &tail[12..] != MAGIC || start.checked_add(list).map_or(true, |n| n > end) {
            return Err(bad());
        }
        exe.seek(SeekFrom::Start(end - list))?;
        let mut json = vec![0; list as usize];
        exe.read_exact(&mut json)?;
        let files: Vec<Packed> = serde_json::from_slice(&json).map_err(|_| bad())?;
        if !guard::manifest(&files) { return Err(bad()); }
        Ok(Payload { exe, start, len: end - list - start, files })
    }

    fn total(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    /// Unpacks everything under temporary names and checks it, and only then swaps it in, so a
    /// damaged download never replaces a working Hizou.
    fn unpack(mut self, dir: &Path, progress: impl Fn(f32)) -> std::io::Result<()> {
        self.exe.seek(SeekFrom::Start(self.start))?;
        let total = self.total() as f32;
        let wrong = |e: String| std::io::Error::new(ErrorKind::InvalidData, words::fill("This setup file is damaged. Download it again. ({e})", &[("e", &e)]));
        let source = std::io::BufReader::with_capacity(1 << 20, (&mut self.exe).take(self.len));
        let mut stream = ruzstd::decoding::StreamingDecoder::new(source).map_err(|e| wrong(e.to_string()))?;
        let mut buf = vec![0u8; 1 << 20];
        let mut done = 0u64;
        let mut ready = Vec::new();
        for f in &self.files {
            let to = dir.join(&f.name);
            let (mut out, tmp) = guard::stage(&to)?;
            let mut hash = Sha256::new();
            let mut left = f.size;
            while left > 0 {
                let want = buf.len().min(left as usize);
                let n = stream.read(&mut buf[..want])?;
                if n == 0 {
                    return Err(wrong("ends early".into()));
                }
                hash.update(&buf[..n]);
                out.write_all(&buf[..n])?;
                left -= n as u64;
                done += n as u64;
                progress(done as f32 / total * 0.99);
            }
            out.sync_all()?;
            if hash.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>() != f.sha256 {
                return Err(wrong(f.name.clone()));
            }
            ready.push((tmp, to, out));
        }
        for (tmp, to, out) in ready {
            drop(out);
            fs::rename(tmp, to)?;
        }
        progress(1.0);
        Ok(())
    }
}

/// The uninstaller: this exe without the packed files.
fn write_uninstaller(dir: &Path, len: u64) -> std::io::Result<()> {
    let me = File::open(std::env::current_exe()?)?;
    let (mut out, tmp) = guard::stage(&dir.join(UNINSTALLER))?;
    if std::io::copy(&mut me.take(len), &mut out)? != len { return Err(ErrorKind::UnexpectedEof.into()); }
    out.sync_all()?;
    drop(out);
    fs::rename(tmp, dir.join(UNINSTALLER))
}

/* ---------- commands ---------- */

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Install,
    Update,
    Uninstall,
}

struct AppState {
    mode: Mode,
    /// Set after a successful uninstall: the folder to remove once this exe has exited.
    cleanup: Mutex<Option<PathBuf>>,
}

#[derive(Serialize)]
struct Info {
    mode: &'static str,
    version: &'static str,
    dir: String,
    library: String,
    has_library: bool,
    /// Version already installed, if any (an upgrade or reinstall).
    installed: Option<String>,
    size_mb: f32,
    /// The world shown last time (ui/worlds.js).
    world: String,
    lang: &'static str,
    words: serde_json::Value,
}

#[derive(Serialize, Clone)]
struct Progress {
    step: u8,
    /// 0..1 within the step.
    pct: f32,
}

#[tauri::command]
fn info(state: State<AppState>) -> Info {
    Info {
        mode: match state.mode {
            Mode::Install => "install",
            Mode::Update => "update",
            Mode::Uninstall => "uninstall",
        },
        version: VERSION,
        dir: install_dir().display().to_string(),
        library: library_dir().display().to_string(),
        has_library: library_dir().join("library.db").is_file(),
        installed: RegKey::predef(HKEY_CURRENT_USER).open_subkey(UNINSTALL_KEY).and_then(|k| k.get_value("DisplayVersion")).ok(),
        size_mb: Payload::open().map(|p| p.total() as f32 / 1_048_576.0).unwrap_or(0.0),
        world: fs::read_to_string(install_dir().join(WORLD)).unwrap_or_default(),
        lang: words::now().tag(),
        words: words::all(words::now()),
    }
}

/// True when Hizou is running from `exe` (Windows will not let a running exe be opened for writing).
fn in_use(exe: &Path) -> bool {
    exe.exists()
        && matches!(OpenOptions::new().write(true).open(exe), Err(e) if e.raw_os_error() == Some(32) || e.kind() == ErrorKind::PermissionDenied)
}

fn err<E: std::fmt::Display>(what: &str) -> impl FnOnce(E) -> String + '_ {
    move |e| words::fill("{what}: {e}", &[("what", &words::tr(what)), ("e", &e)])
}

#[tauri::command]
async fn install(app: AppHandle, state: State<'_, AppState>, desktop: bool, world: String) -> Result<(), String> {
    let update = state.mode == Mode::Update;
    tauri::async_runtime::spawn_blocking(move || {
        do_install(&app, if update { has_desktop_link() } else { desktop }, update)?;
        let dir = install_dir();
        let _held = guard::chain(&dir, false).map_err(err("Check the installation folder"))?;
        let at = dir.join(WORLD);
        if let Ok((mut out, tmp)) = guard::stage(&at) {
            if out.write_all(world.as_bytes()).is_ok() {
                drop(out);
                let _ = fs::rename(tmp, at);
            }
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

fn has_desktop_link() -> bool {
    desktop_link().is_some_and(|p| p.exists())
}

/// `wait` gives a Hizou that is closing up to 15 seconds.
fn do_install(app: &AppHandle, desktop: bool, wait: bool) -> Result<(), String> {
    let emit = |step: u8, pct: f32| {
        let _ = app.emit("progress", Progress { step, pct });
    };
    let dir = install_dir();
    let exe = dir.join(EXE);
    let payload = Payload::open().map_err(err("Couldn't read the setup file"))?;
    let _held = guard::check(&dir, true)?;
    let mut tries = if wait { 60 } else { 0 };
    while in_use(&exe) {
        if tries == 0 {
            return Err("in_use".into());
        }
        tries -= 1;
        std::thread::sleep(Duration::from_millis(250));
    }
    emit(0, 1.0);

    // 1: Hizou, the video engine and the uninstaller
    let (start, total) = (payload.start, payload.total());
    payload.unpack(&dir, |p| emit(1, p)).map_err(err("Couldn't install Hizou"))?;
    write_uninstaller(&dir, start).map_err(err("Couldn't add the uninstaller"))?;

    if test_dir().is_some() {
        emit(2, 1.0);
        emit(3, 1.0);
        return Ok(());
    }

    // 2: shortcuts
    make_link(&exe, &start_menu_link())?;
    if let Some(d) = desktop_link() {
        if desktop {
            make_link(&exe, &d)?;
        } else {
            let _ = fs::remove_file(d); // an earlier install may have added one
        }
    }
    emit(2, 1.0);

    // 3: Settings → Apps → Installed apps
    register(&dir, &exe, (total + start) / 1024).map_err(err("Couldn't add Hizou to Installed apps"))?;
    refresh_icons();
    emit(3, 1.0);
    Ok(())
}

/// Windows keeps a copy of every icon. This has it look again, so an update can bring a new one.
fn refresh_icons() {
    #[link(name = "shell32")]
    extern "system" {
        fn SHChangeNotify(event: i32, flags: u32, a: *const std::ffi::c_void, b: *const std::ffi::c_void);
    }
    const SHCNE_ASSOCCHANGED: i32 = 0x0800_0000;
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, 0, std::ptr::null(), std::ptr::null()) }
}

fn make_link(exe: &Path, at: &Path) -> Result<(), String> {
    let _parents = guard::chain(at.parent().ok_or_else(|| words::tr("There is no folder for the shortcut."))?, true).map_err(err("Check the shortcut folder"))?;
    let (reserved, tmp) = guard::stage(at).map_err(err("Could not reserve a shortcut"))?;
    let mut link = mslnk::ShellLink::new(exe).map_err(|e| err("Couldn't create a shortcut")(format!("{e:?}")))?;
    link.set_working_dir(exe.parent().map(|p| p.display().to_string()));
    link.set_name(Some(words::tr("Your video and image library")));
    link.create_lnk(&tmp).map_err(|e| err("Couldn't create a shortcut")(format!("{e:?}")))?;
    drop(reserved);
    fs::rename(tmp, at).map_err(err("Could not save the shortcut"))
}

fn register(dir: &Path, exe: &Path, size_kb: u64) -> std::io::Result<()> {
    let (u, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(UNINSTALL_KEY)?;
    let remove = format!("\"{}\" --uninstall", dir.join(UNINSTALLER).display());
    u.set_value("DisplayName", &APP)?;
    u.set_value("DisplayVersion", &VERSION)?;
    u.set_value("Publisher", &APP)?;
    u.set_value("DisplayIcon", &exe.display().to_string())?;
    u.set_value("InstallLocation", &dir.display().to_string())?;
    u.set_value("UninstallString", &remove)?;
    u.set_value("QuietUninstallString", &format!("{remove} --silent"))?;
    u.set_value("EstimatedSize", &(size_kb as u32))?;
    u.set_value("NoModify", &1u32)?;
    u.set_value("NoRepair", &1u32)
}

/// Both modes refuse linked parents, including the data directory.
fn forget_problems(data: &Path) {
    let dir = data.join("Problems");
    let Ok(held) = guard::chain(&dir, false) else { return };
    // Another program may be reading one of them, so this is tried for a moment.
    for wait in [0, 250, 250, 500] {
        std::thread::sleep(Duration::from_millis(wait));
        for f in ["problems.txt", "problems.tmp", "open.txt"] {
            let _ = fs::remove_file(dir.join(f));
        }
        if !["problems.txt", "problems.tmp", "open.txt"].iter().any(|f| dir.join(f).exists()) {
            break;
        }
    }
    drop(held);
    let _ = fs::remove_dir(&dir);
}

#[tauri::command]
async fn uninstall(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || do_uninstall(&app)).await.map_err(|e| e.to_string())?
}

fn do_uninstall(app: &AppHandle) -> Result<(), String> {
    let emit = |step: u8| {
        let _ = app.emit("progress", Progress { step, pct: 1.0 });
    };
    let dir = install_dir();
    let exe = dir.join(EXE);
    let held = guard::check(&dir, false)?;
    if in_use(&exe) {
        return Err("in_use".into());
    }
    emit(0);
    if test_dir().is_none() {
        let _ = fs::remove_file(start_menu_link());
        if let Some(d) = desktop_link() {
            let _ = fs::remove_file(d);
        }
    }
    emit(1);
    fs::remove_file(&exe).or_else(|e| if e.kind() == ErrorKind::NotFound { Ok(()) } else { Err(e) }).map_err(err("Couldn't remove Hizou"))?;
    // Only the files named in the package. Never remove a whole tree.
    for &f in guard::FILES.iter().skip(1).chain([&WORLD]) {
        if !f.contains('/') || guard::unchanged(&dir, f) {
            let _ = fs::remove_file(dir.join(f));
        }
    }
    emit(2);
    if test_dir().is_none() {
        let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(UNINSTALL_KEY);
        forget_problems(&library_dir());
    }
    drop(held);
    let _root = guard::chain(&dir, false).map_err(err("Check the installation folder"))?;
    for child in ["player", "licenses"] {
        let _ = fs::remove_dir(dir.join(child));
    }
    if test_dir().is_none() {
        if let Ok(_held) = guard::chain(&library_dir(), false) {
            let _ = fs::remove_dir(library_dir().join("Problems"));
        }
    }
    // This exe may be running from the install folder: it steps aside at the very end.
    if let Some(state) = app.try_state::<AppState>() {
        *state.cleanup.lock().unwrap() = Some(dir);
    }
    emit(3);
    Ok(())
}

#[tauri::command]
fn launch() -> Result<(), String> {
    let _held = guard::check(&install_dir(), false)?;
    Command::new(install_dir().join(EXE))
        .current_dir(install_dir())
        .creation_flags(DETACHED_PROCESS)
        .spawn()
        .map(|_| ())
        .map_err(err("Couldn't start Hizou"))
}

/// By closing the window. Ended with the window still there, its browser holds on to its folder in Temp.
#[tauri::command]
fn quit(app: AppHandle, state: State<AppState>) {
    step_aside(&state);
    if app.webview_windows().values().filter(|w| w.destroy().is_ok()).count() == 0 {
        app.exit(0);
    }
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

/// Whether to stop, and whether to say why: Hizou's folder and shortcuts are this user's, and any program of theirs
/// can change them. A setup that nobody watches (Seikatsu's) only ends with 1.
fn refusal(raised: bool, silent: bool) -> Option<bool> {
    raised.then_some(!silent)
}

/// The folder for temporary files, and the usual one if that is another: a running exe can only be moved on its own
/// drive.
fn temp_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![std::env::temp_dir()];
    if let Some(usual) = dirs::data_local_dir().map(|l| l.join("Temp")) {
        if dirs[0] != usual {
            dirs.push(usual);
        }
    }
    dirs
}

const BROWSER: &str = "hizou-setup-webview";

/// A new folder in `temp` for the browser of the setup's own window.
fn browser_folder(temp: &Path) -> PathBuf {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    temp.join(format!("{BROWSER}-{}-{stamp}", std::process::id()))
}

/// Takes away what earlier setups and uninstallers left in `temp`, and nothing else.
fn sweep(temp: &Path) {
    let number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit() || b == b'-' || b == b'.');
    for old in fs::read_dir(temp).into_iter().flatten().flatten() {
        let name = old.file_name().to_string_lossy().into_owned();
        // One that isn't an hour old can belong to a setup that is open right now.
        let done = || old.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|age| age > Duration::from_secs(3600)));
        if name == BROWSER || (name.strip_prefix(BROWSER).and_then(|n| n.strip_prefix('-')).is_some_and(number) && done()) {
            let _ = forget_folder(&old.path());
        } else if name.strip_prefix("hizou-uninstalled.").and_then(|n| n.strip_suffix(".partial")).is_some_and(number) && old.file_type().is_ok_and(|t| t.is_file()) {
            let _ = fs::remove_file(old.path()); // one that still runs stays
        }
    }
}

/// Deletes a folder of the setup's own with everything in it. One that is a link loses only the link.
fn forget_folder(dir: &Path) -> std::io::Result<()> {
    match fs::symlink_metadata(dir) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
        Ok(m) if m.is_symlink() => fs::remove_dir(dir),
        Ok(_) => fs::remove_dir_all(dir),
    }
}

fn step_aside(state: &AppState) {
    if let Some(dir) = state.cleanup.lock().unwrap().take() {
        // A running exe can't be deleted, but it can be moved. Then the install folder goes, if nothing
        // else is in it.
        let Ok(held) = guard::chain(&dir, false) else { return };
        let me = dir.join(UNINSTALLER);
        if guard::plain(&me).is_err() { return; }
        temp_dirs().iter().any(|temp| move_away(&me, temp));
        drop(held);
        let Some(parent) = dir.parent() else { return };
        let Ok(_parent) = guard::chain(parent, false) else { return };
        let _ = fs::remove_dir(&dir);
    }
}

/// Into `temp`, if that's on the same drive. If not, nothing of it stays there.
fn move_away(me: &Path, temp: &Path) -> bool {
    let Ok(_temp) = guard::chain(temp, false) else { return false };
    let Ok((reserved, to)) = guard::stage(&temp.join("hizou-uninstalled.tmp")) else { return false };
    drop(reserved);
    let moved = fs::rename(me, &to).is_ok();
    if !moved {
        let _ = fs::remove_file(to);
    }
    moved
}

#[link(name = "kernel32")]
extern "system" {
    fn SetDefaultDllDirectories(flags: u32) -> i32;
}

fn main() {
    // A setup runs from Downloads, where anything can lie next to it. Windows parts only come from Windows.
    const SYSTEM32: u32 = 0x800;
    unsafe { SetDefaultDllDirectories(SYSTEM32) };
    // As chosen in Hizou, if it was here before, or else as Windows.
    words::start(&library_dir(), None);
    let me = std::env::current_exe().ok();
    let named_uninstaller = me.as_ref().and_then(|p| p.file_name()).is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(UNINSTALLER));
    let has = |flag: &str| std::env::args().any(|a| a == flag);
    let mode = if named_uninstaller || has("--uninstall") { Mode::Uninstall } else if has("--update") { Mode::Update } else { Mode::Install };
    let silent = has("--silent") || has("/S");
    if let Some(say) = refusal(raised(), silent) {
        if say {
            webview2::normal_start();
        }
        std::process::exit(1);
    }
    for temp in temp_dirs() {
        sweep(&temp);
    }
    let browser = browser_folder(&std::env::temp_dir());
    let own = browser.clone();
    // Removing the app silently needs no window, so it doesn't need WebView2 either.
    if !(silent && matches!(mode, Mode::Uninstall)) && !webview2::ensure("Hizou Setup", silent) && !silent {
        std::process::exit(1);
    }

    tauri::Builder::default()
        .manage(AppState { mode, cleanup: Mutex::new(None) })
        .invoke_handler(tauri::generate_handler![info, install, uninstall, launch, quit])
        .setup(move |app| {
            let handle = app.handle().clone();
            if silent {
                std::thread::spawn(move || {
                    let result = match mode {
                        Mode::Uninstall => do_uninstall(&handle),
                        _ => do_install(&handle, has_desktop_link(), mode == Mode::Update),
                    };
                    if let Some(state) = handle.try_state::<AppState>() {
                        step_aside(&state);
                    }
                    std::process::exit(if result.is_ok() { 0 } else { 1 });
                });
                return Ok(());
            }
            let config = app.config().app.windows.first().cloned().expect("window config");
            let window = WebviewWindowBuilder::from_config(app.handle(), &config)?
                .title(words::tr(match mode {
                    Mode::Install => "Hizou Setup",
                    Mode::Update => "Updating Hizou",
                    Mode::Uninstall => "Uninstall Hizou",
                }))
                // Keep the setup's WebView data out of the install folder.
                .data_directory(browser)
                .build()?;
            alt::opens_no_menu(&window);
            // Safety net: show the window even if the page never asks to be shown.
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(1500));
                if let Some(w) = handle.get_webview_window("main") {
                    let _ = w.show();
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while running Hizou Setup")
        .run(move |app, event| {
            // Closed with Alt+F4 or from the taskbar: the clean-up still has to run.
            if let tauri::RunEvent::Exit = event {
                step_aside(&app.state::<AppState>());
                // The browser needs a moment to let go. What stays is taken away by the next setup.
                for _ in 0..20 {
                    if forget_folder(&own).is_ok() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_as_administrator_is_refused_and_a_quiet_setup_says_nothing() {
        assert_eq!((refusal(false, false), refusal(false, true)), (None, None));
        assert_eq!((refusal(true, false), refusal(true, true)), (Some(true), Some(false)));
        // It comes before anything else the setup does.
        let source = include_str!("main.rs");
        let main = &source[source.find("\nfn main() {").unwrap()..];
        assert!(main.find("refusal(raised()").unwrap() < main.find("webview2::ensure").unwrap());
        assert!(main.find("refusal(raised()").unwrap() < main.find("sweep(").unwrap());
    }

    #[test]
    fn only_the_setups_own_leftovers_are_swept() {
        let temp = std::env::temp_dir().join(format!("hizou-sweep-{}", std::process::id()));
        let other = temp.join("theirs");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("keep.txt"), "x").unwrap();
        let old = temp.join(BROWSER);
        fs::create_dir_all(old.join("Default")).unwrap();
        fs::write(old.join("Default/x"), "x").unwrap();
        let (open_now, mine) = (temp.join(format!("{BROWSER}-12-34")), temp.join(format!("{BROWSER}-mine")));
        fs::create_dir_all(&open_now).unwrap();
        fs::create_dir_all(&mine).unwrap();
        let files = ["hizou-uninstalled.120.0.partial", "hizou-uninstalled.mine.partial", "other.partial"].map(|f| temp.join(f));
        for f in &files {
            fs::write(f, "x").unwrap();
        }
        sweep(&temp);
        assert!(!old.exists() && open_now.exists() && mine.exists());
        assert_eq!(files.clone().map(|f| f.exists()), [false, true, true]);
        assert!(browser_folder(&temp) != open_now && !browser_folder(&temp).exists());
        // A link in its place: only the link goes.
        assert!(Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&old).arg(&other).output().unwrap().status.success());
        sweep(&temp);
        assert!(fs::symlink_metadata(&old).is_err() && other.join("keep.txt").exists());
        fs::remove_dir_all(&temp).unwrap();
    }

    #[test]
    fn the_uninstaller_goes_to_a_folder_that_takes_it_or_stays() {
        let root = std::env::temp_dir().join(format!("hizou-away-{}", std::process::id()));
        let (me, temp) = (root.join(UNINSTALLER), root.join("Temp"));
        fs::create_dir_all(&temp).unwrap();
        fs::write(&me, "x").unwrap();
        assert!(!move_away(&me, &root.join("gone")) && me.exists());
        // One that can't be moved leaves nothing in Temp.

        assert!(!move_away(&root.join("missing.exe"), &temp) && fs::read_dir(&temp).unwrap().count() == 0);
        assert!(move_away(&me, &temp) && !me.exists() && fs::read_dir(&temp).unwrap().count() == 1);
        sweep(&temp);
        assert_eq!(fs::read_dir(&temp).unwrap().count(), 0);
        assert!(temp_dirs().contains(&std::env::temp_dir()));
        fs::remove_dir_all(&root).unwrap();
    }

    /// A link in place of Hizou's data folder, or of the list's own, leads somewhere else.
    #[test]
    fn removing_the_problems_never_empties_another_folder() {
        let root = std::env::temp_dir().join(format!("hizou-links-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (data, other) = (root.join("data"), root.join("other"));
        let link = |at: &Path, to: &Path| assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(at).arg(to).output().unwrap().status.success());
        let fill = |dir: &Path| {
            fs::create_dir_all(dir.join("Problems")).unwrap();
            for f in ["problems.txt", "open.txt"] {
                fs::write(dir.join("Problems").join(f), "x").unwrap();
            }
        };
        // As it is on every PC: the list goes, the library stays.
        fill(&data);
        fs::write(data.join("library.db"), "x").unwrap();
        forget_problems(&data);
        assert!(!data.join("Problems").exists() && data.join("library.db").exists());
        assert!(guard::chain(&data, false).is_ok());
        fs::remove_dir_all(&data).unwrap();
        // The data folder is a link: an administrator's rights aren't used behind it.
        fill(&other);
        fs::write(other.join("Problems/theirs.txt"), "x").unwrap();
        link(&data, &other);
        forget_problems(&data);
        assert!(other.join("Problems/problems.txt").exists());
        assert!(guard::chain(&data, false).is_err());
        // No privilege exception.
        forget_problems(&data);
        assert!(other.join("Problems/problems.txt").exists() && other.join("Problems/theirs.txt").exists());
        // Nothing else of what the link leads to is gone.
        fs::remove_dir_all(&data).unwrap();
        assert!(fs::symlink_metadata(&data).is_err() && other.join("Problems/theirs.txt").exists());
        // The list's own folder is a link.
        fill(&other);
        fs::create_dir_all(&data).unwrap();
        link(&data.join("Problems"), &other.join("Problems"));
        forget_problems(&data);
        assert!(other.join("Problems/problems.txt").exists());
        fs::remove_dir_all(&data).unwrap();
        assert!(other.join("Problems/theirs.txt").exists());
        fs::remove_dir_all(&root).unwrap();
    }
}
