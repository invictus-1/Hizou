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

mod webview2;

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

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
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
        let bad = || std::io::Error::new(ErrorKind::InvalidData, "this setup file is incomplete, download it again");
        let mut exe = File::open(std::env::current_exe()?)?;
        let end = exe.seek(SeekFrom::End(-20)).map_err(|_| bad())?;
        let mut tail = [0u8; 20];
        exe.read_exact(&mut tail)?;
        let start = u64::from_le_bytes(tail[..8].try_into().unwrap());
        let list = u32::from_le_bytes(tail[8..12].try_into().unwrap()) as u64;
        if &tail[12..] != MAGIC || start.checked_add(list).map_or(true, |n| n > end) {
            return Err(bad());
        }
        exe.seek(SeekFrom::Start(end - list))?;
        let mut json = vec![0; list as usize];
        exe.read_exact(&mut json)?;
        let files = serde_json::from_slice(&json).map_err(|_| bad())?;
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
        let wrong = |e: String| std::io::Error::new(ErrorKind::InvalidData, format!("this setup file is damaged, download it again ({e})"));
        let source = std::io::BufReader::with_capacity(1 << 20, (&mut self.exe).take(self.len));
        let mut stream = ruzstd::decoding::StreamingDecoder::new(source).map_err(|e| wrong(e.to_string()))?;
        let mut buf = vec![0u8; 1 << 20];
        let mut done = 0u64;
        let mut ready = Vec::new();
        for f in &self.files {
            let to = dir.join(&f.name);
            fs::create_dir_all(to.parent().unwrap_or(dir))?;
            let tmp = to.with_extension("partial");
            let mut out = File::create(&tmp)?;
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
            ready.push((tmp, to));
        }
        for (tmp, to) in ready {
            fs::rename(tmp, to)?;
        }
        progress(1.0);
        Ok(())
    }
}

/// The uninstaller: this exe without the packed files.
fn write_uninstaller(dir: &Path, len: u64) -> std::io::Result<()> {
    let me = File::open(std::env::current_exe()?)?;
    let tmp = dir.join("Uninstall.partial");
    std::io::copy(&mut me.take(len), &mut File::create(&tmp)?)?;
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
    }
}

/// True when Hizou is running from `exe` (Windows will not let a running exe be opened for writing).
fn in_use(exe: &Path) -> bool {
    exe.exists()
        && matches!(OpenOptions::new().write(true).open(exe), Err(e) if e.raw_os_error() == Some(32) || e.kind() == ErrorKind::PermissionDenied)
}

fn err<E: std::fmt::Display>(what: &str) -> impl FnOnce(E) -> String + '_ {
    move |e| format!("{what}: {e}")
}

#[tauri::command]
async fn install(app: AppHandle, state: State<'_, AppState>, desktop: bool, world: String) -> Result<(), String> {
    let update = state.mode == Mode::Update;
    tauri::async_runtime::spawn_blocking(move || {
        do_install(&app, if update { has_desktop_link() } else { desktop }, update)?;
        let _ = fs::write(install_dir().join(WORLD), world);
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
    let mut tries = if wait { 60 } else { 0 };
    while in_use(&exe) {
        if tries == 0 {
            return Err("in_use".into());
        }
        tries -= 1;
        std::thread::sleep(Duration::from_millis(250));
    }
    fs::create_dir_all(&dir).map_err(err("Couldn't create the install folder"))?;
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
    if let Some(p) = at.parent() {
        let _ = fs::create_dir_all(p);
    }
    let mut link = mslnk::ShellLink::new(exe).map_err(|e| format!("Couldn't create a shortcut: {e:?}"))?;
    link.set_working_dir(exe.parent().map(|p| p.display().to_string()));
    link.set_name(Some("Your video and image library".into()));
    link.create_lnk(at).map_err(|e| format!("Couldn't create a shortcut: {e:?}"))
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
    if in_use(&exe) {
        return Err("in_use".into());
    }
    emit(0);
    let _ = fs::remove_file(start_menu_link());
    if let Some(d) = desktop_link() {
        let _ = fs::remove_file(d);
    }
    emit(1);
    fs::remove_file(&exe).or_else(|e| if e.kind() == ErrorKind::NotFound { Ok(()) } else { Err(e) }).map_err(err("Couldn't remove Hizou"))?;
    for f in [WORLD, "libmpv-2.dll", "onnxruntime.dll", "DirectML.dll", "msvcp140.dll", "msvcp140_1.dll", "vcruntime140.dll", "vcruntime140_1.dll"] {
        let _ = fs::remove_file(dir.join(f));
    }
    for d in ["player", "licenses"] {
        let _ = fs::remove_dir_all(dir.join(d));
    }
    emit(2);
    let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(UNINSTALL_KEY);
    // This exe may be running from the install folder: remove the folder after we exit.
    if let Some(state) = app.try_state::<AppState>() {
        *state.cleanup.lock().unwrap() = Some(dir);
    }
    emit(3);
    Ok(())
}

#[tauri::command]
fn launch() -> Result<(), String> {
    Command::new(install_dir().join(EXE))
        .current_dir(install_dir())
        .creation_flags(DETACHED_PROCESS)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Couldn't start Hizou: {e}"))
}

#[tauri::command]
fn quit(app: AppHandle, state: State<AppState>) {
    remove_folder_later(&state);
    app.exit(0);
}

fn remove_folder_later(state: &AppState) {
    if let Some(dir) = state.cleanup.lock().unwrap().take() {
        // Once this process has exited, remove the uninstaller and then the install folder, if
        // nothing else is in it. Retries for about a minute in case the exe is still locked, and
        // stops if Hizou.exe reappears (a reinstall started). The path goes in through an
        // environment variable, so nothing in it can be read as part of the command.
        let script = format!("/c for /l %i in (1,1,60) do @(%SystemRoot%\\System32\\ping.exe -n 2 127.0.0.1 >nul & (if exist \"%HIZOU_DIR%\\{EXE}\" exit) & del /f /q \"%HIZOU_DIR%\\{UNINSTALLER}\" 2>nul & rmdir \"%HIZOU_DIR%\" 2>nul & (if not exist \"%HIZOU_DIR%\\{UNINSTALLER}\" exit))");
        let system = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from).join("System32");
        let _ = Command::new(system.join("cmd.exe"))
            .env("HIZOU_DIR", &dir)
            .raw_arg(script)
            .current_dir(std::env::temp_dir())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
}

#[link(name = "kernel32")]
extern "system" {
    fn SetDefaultDllDirectories(flags: u32) -> i32;
}

fn main() {
    // A setup runs from Downloads, where anything can lie next to it. Windows parts only come from Windows.
    const SYSTEM32: u32 = 0x800;
    unsafe { SetDefaultDllDirectories(SYSTEM32) };
    let me = std::env::current_exe().ok();
    let named_uninstaller = me.as_ref().and_then(|p| p.file_name()).is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(UNINSTALLER));
    let has = |flag: &str| std::env::args().any(|a| a == flag);
    let mode = if named_uninstaller || has("--uninstall") { Mode::Uninstall } else if has("--update") { Mode::Update } else { Mode::Install };
    let silent = has("--silent") || has("/S");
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
                        remove_folder_later(&state);
                    }
                    std::process::exit(if result.is_ok() { 0 } else { 1 });
                });
                return Ok(());
            }
            let config = app.config().app.windows.first().cloned().expect("window config");
            WebviewWindowBuilder::from_config(app.handle(), &config)?
                .title(match mode {
                    Mode::Install => "Hizou Setup",
                    Mode::Update => "Updating Hizou",
                    Mode::Uninstall => "Uninstall Hizou",
                })
                // Keep the setup's WebView data out of the install folder.
                .data_directory(std::env::temp_dir().join("hizou-setup-webview"))
                .build()?;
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
        .run(|app, event| {
            // Closed with Alt+F4 or from the taskbar: the clean-up still has to run.
            if let tauri::RunEvent::Exit = event {
                remove_folder_later(&app.state::<AppState>());
            }
        });
}
