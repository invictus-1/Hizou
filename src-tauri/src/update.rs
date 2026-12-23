//! Updates from Hizou's GitHub releases.
//!
//! Twice a day (when Hizou starts, and while it stays open) this asks GitHub for the newest release.
//! A newer one is downloaded quietly, and the app then offers it as a button; nothing installs until
//! that is clicked. The setup runs with `--update`: it waits for Hizou to close, installs over it and
//! opens it again.
//!
//! Every release is signed (`npm run release`) with a key kept off GitHub, and Hizou only runs a
//! setup whose signature matches the public key built in here.
//!
//! These requests and the one-time tagger download (tagger.rs), both from GitHub, are the only thing
//! Hizou uses the internet for.

use crate::db::{now, Lib};
use crate::problem_list::Problem;
use crate::problems::{note, Detail};
use serde::Serialize;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

const REPO: &str = "invictus-1/Hizou";
const UA: &str = concat!("Hizou/", env!("CARGO_PKG_VERSION"));
const KEY: &str = include_str!("../update-key.pub");
const EVERY: i64 = 12 * 3600 * 1000; // milliseconds, like now()
const LARGEST: u64 = 400 << 20;

/// One check or download at a time.
static WORKING: Mutex<()> = Mutex::new(());

#[derive(Serialize, Clone)]
pub struct Status {
    current: String,
    /// A newer version, downloaded and ready to install.
    ready: Option<String>,
    /// When GitHub last answered.
    checked: Option<i64>,
    auto: bool,
}

/// Tests can pretend to be an older Hizou, only with a test library.
fn current() -> String {
    std::env::var("HIZOU_TEST_VERSION").ok().filter(|_| std::env::var_os("HIZOU_DATA").is_some()).unwrap_or_else(|| env!("CARGO_PKG_VERSION").into())
}

/// "v1.2.3" as numbers. Only plain versions count, so a tag can also be used safely in a file name.
fn parse(v: &str) -> Option<[u32; 3]> {
    if v.len() > 34 || !v.strip_prefix('v').unwrap_or(v).bytes().all(|b| b.is_ascii_digit() || b == b'.') { return None; }
    let parts: Vec<u32> = v.strip_prefix('v').unwrap_or(v).split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    parts.try_into().ok()
}

fn newer(a: &str, b: &str) -> bool {
    matches!((parse(a), parse(b)), (Some(a), Some(b)) if a > b)
}

/// `name` is signed along with the file, so an older setup can't be passed off as a new one.
fn verify(data: &[u8], sig: &str, name: &str) -> Result<(), String> {
    use base64::Engine;
    let text = |s: &str| base64::engine::general_purpose::STANDARD.decode(s.trim()).ok().and_then(|b| String::from_utf8(b).ok());
    let ok = || {
        let key = minisign_verify::PublicKey::decode(&text(KEY)?).ok()?;
        let sig = minisign_verify::Signature::decode(&text(sig)?).ok()?;
        key.verify(data, &sig, false).ok()?;
        sig.trusted_comment().split('\t').any(|p| p.strip_prefix("file:") == Some(name)).then_some(())
    };
    ok().ok_or_else(|| "The update's signature doesn't match, so it won't be installed.".to_string())
}

fn slot(s: &str) -> bool {
    !s.is_empty() && s.len() <= 20 && s.bytes().all(|c| c.is_ascii_digit())
}

fn setup_file(lib: &Lib, version: &str) -> PathBuf {
    let mut dir = lib.dir.join("update");
    if let Some(id) = lib.meta("update_slot").filter(|s| slot(s)) {
        dir.push(id);
    }
    dir.join(format!("Hizou-Setup-{version}.exe"))
}

// Hold every component from the volume to the signed bytes. A new download
// gets its own folder. Old versions and unrelated contents are left alone.
pub(crate) fn hold(path: &Path, directory: bool) -> std::io::Result<fs::File> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    let mut options = fs::File::options();
    options.custom_flags(0x00200000 | 0x02000000);
    if directory { options.access_mode(0x80).share_mode(3); } else { options.read(true).share_mode(1); }
    let f = options.open(path)?;
    let m = f.metadata()?;
    if m.file_attributes() & 0x400 != 0 || m.is_dir() != directory {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    Ok(f)
}

/// What to say when Hizou's data folder can't be held: one of its folders is a link, or can't be opened.
pub(crate) const LINKED: &str = "Hizou's data folder, or a folder above it, is a link or can't be opened, so nothing was downloaded. Check where Hizou's data folder leads.";

pub(crate) fn folders(dir: &Path) -> std::io::Result<Vec<fs::File>> {
    if !dir.is_absolute() || dir.components().any(|p| matches!(p, std::path::Component::ParentDir)) {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    dir.ancestors().collect::<Vec<_>>().into_iter().rev().map(|p| hold(p, true)).collect()
}

fn bounded(f: &fs::File, limit: u64) -> std::io::Result<Vec<u8>> {
    let len = f.metadata()?.len();
    if len == 0 || len > limit { return Err(std::io::ErrorKind::InvalidData.into()); }
    let mut data = Vec::new();
    f.take(len + 1).read_to_end(&mut data)?;
    if data.len() as u64 != len { return Err(std::io::ErrorKind::UnexpectedEof.into()); }
    Ok(data)
}

fn save_new(dir: &Path, v: &str, data: &[u8], sig: &str) -> std::io::Result<String> {
    use std::io::Write;
    let mut guards = folders(dir)?;
    let root = dir.join("update");
    match fs::create_dir(&root) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e),
        _ => (),
    }
    guards.push(hold(&root, true)?);
    let id = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos().to_string();
    let to = root.join(&id);
    fs::create_dir(&to)?;
    guards.push(hold(&to, true)?);
    let setup = to.join(format!("Hizou-Setup-{v}.exe"));
    for (p, bytes) in [(sig_file(&setup), sig.as_bytes()), (setup, data)] {
        let mut file = fs::File::create_new(p)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    Ok(id)
}
fn sig_file(setup: &Path) -> PathBuf {
    setup.with_extension("exe.sig")
}

/// The downloaded update, if there is one newer than this Hizou.
fn ready(lib: &Lib) -> Option<String> {
    lib.meta("update_ready").filter(|v| newer(v, &current()) && setup_file(lib, v).is_file())
}

fn status(lib: &Lib) -> Status {
    Status { current: current(), ready: ready(lib), checked: lib.meta("update_checked").and_then(|t| t.parse().ok()), auto: lib.meta("update_auto").as_deref() != Some("off") }
}

fn builder() -> ureq::AgentBuilder {
    ureq::AgentBuilder::new().https_only(true).timeout_connect(Duration::from_secs(10)).timeout_read(Duration::from_secs(30)).user_agent(UA)
}

pub fn agent() -> ureq::Agent {
    builder().build()
}

/// The version in ".../releases/tag/v1.2.3". None when there are no releases (".../releases").
fn version_in(url: &str) -> Option<String> {
    let v = url.split_once("/releases/tag/v")?.1;
    parse(v).map(|_| v.to_string())
}

fn get(url: &str) -> Result<Vec<u8>, String> {
    let resp = agent().get(url).call().inspect_err(|_| note(Problem::UpdateDownload, Detail::None)).map_err(|_| "Couldn't download the update. Hizou will try again later.".to_string())?;
    let mut out = Vec::new();
    resp.into_reader().take(LARGEST + 1).read_to_end(&mut out).inspect_err(|_| note(Problem::UpdateDownload, Detail::None)).map_err(|_| "The update download was cut off. Hizou will try again later.".to_string())?;
    if out.len() as u64 > LARGEST { return Err("That download exceeds the update size limit.".into()); }
    Ok(out)
}

/// Asks GitHub for the newest release and downloads it if it's newer.
fn check(app: &AppHandle) -> Result<(), String> {
    let _one = WORKING.lock().unwrap_or_else(|e| e.into_inner());
    let lib = app.state::<Lib>();
    // The web address of the newest release leads on to its tag. GitHub's API would say the same, but
    // only answers 60 times an hour for everything on one internet connection.
    let latest = match builder().redirects(0).build().head(&format!("https://github.com/{REPO}/releases/latest")).call() {
        Ok(r) if (300..400).contains(&r.status()) => version_in(r.header("Location").unwrap_or("")),
        Ok(r) => {
            note(Problem::UpdateCheck, Detail::Http(r.status()));
            return Err("GitHub sent something unexpected. Try again later.".into());
        }
        Err(ureq::Error::Status(403 | 429, _)) => return Err("GitHub is limiting update checks right now. Try again in a while.".into()),
        Err(ureq::Error::Status(code, _)) => {
            note(Problem::UpdateCheck, Detail::Http(code));
            return Err(format!("GitHub answered with an error ({code}). Try again later."));
        }
        // (Being offline is nothing to note.)
        Err(_) => return Err("Couldn't reach GitHub. Check your internet connection.".into()),
    };
    if let Some(v) = latest.filter(|v| newer(v, &current()) && ready(&lib).as_deref() != Some(v)) {
        // Not even a download if it couldn't be saved safely.
        drop(folders(&lib.dir).map_err(|e| { note(Problem::UpdateSave, &e); LINKED.to_string() })?);
        let url = format!("https://github.com/{REPO}/releases/download/v{v}/Hizou-Setup-{v}.exe");
        let sig = String::from_utf8(get(&format!("{url}.sig"))?).map_err(|e| e.to_string())?;
        let data = get(&url)?;
        verify(&data, &sig, &format!("Hizou-Setup-{v}.exe")).inspect_err(|_| note(Problem::UpdateUnsafe, Detail::None))?;
        let save = |e: std::io::Error| {
            note(Problem::UpdateSave, &e);
            format!("Couldn't save the update: {e}")
        };
        let id = save_new(&lib.dir, &v, &data, &sig).map_err(save)?;
        lib.set_meta("update_slot", Some(&id))?;
        lib.set_meta("update_ready", Some(&v))?;
    }
    lib.set_meta("update_checked", Some(&now().to_string()))
}

/// Checks whenever twelve hours have passed since GitHub last answered. Offline, it tries again
/// every half hour.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let lib = app.state::<Lib>();
        // An encrypted library only says what it wants once it's open.
        while lib.waiting() {
            std::thread::sleep(Duration::from_secs(1));
        }
        if ready(&lib).is_none() {
            let _ = fs::remove_dir_all(lib.dir.join("update")); // installed by now
        }
        std::thread::sleep(Duration::from_secs(10)); // never in the way of starting up
        let mut failed = 0;
        loop {
            let s = status(&lib);
            // A clock that was set back doesn't stop the checks.
            let due = s.checked.map_or(true, |t| !(0..EVERY).contains(&(now() - t)));
            if s.auto && due && now() - failed >= 1_800_000 {
                failed = if check(&app).is_err() { now() } else { 0 };
                let _ = app.emit("update", status(&lib));
            }
            std::thread::sleep(Duration::from_secs(60));
        }
    });
}

#[tauri::command(async)]
pub fn update_status(app: AppHandle) -> Status {
    status(&app.state::<Lib>())
}

#[tauri::command(async)]
pub fn check_update(app: AppHandle) -> Result<Status, String> {
    check(&app)?;
    let s = status(&app.state::<Lib>());
    let _ = app.emit("update", &s);
    Ok(s)
}

#[tauri::command(async)]
pub fn set_auto_update(app: AppHandle, on: bool) -> Result<Status, String> {
    let lib = app.state::<Lib>();
    lib.set_meta("update_auto", if on { None } else { Some("off") })?;
    Ok(status(&lib))
}

/// Starts the downloaded setup and closes Hizou so it can be replaced.
#[tauri::command(async)]
pub fn install_update(app: AppHandle) -> Result<(), String> {
    let _one = WORKING.lock().unwrap_or_else(|e| e.into_inner());
    let lib = app.state::<Lib>();
    let gone = || "The update file is missing. Check for updates again.".to_string();
    if crate::files::WORKING.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(crate::files::WAIT.into());
    }
    if crate::leave::unsaved_now() {
        return Err(crate::leave::SAVE_FIRST.into());
    }
    let v = ready(&lib).ok_or_else(gone)?;
    let setup = setup_file(&lib, &v);
    let checked = || {
        let parents = folders(setup.parent().ok_or_else(gone)?).map_err(|_| gone())?;
        let file = hold(&setup, false).map_err(|_| gone())?;
        let signature = hold(&sig_file(&setup), false).map_err(|_| gone())?;
        let text = String::from_utf8(bounded(&signature, 16384).map_err(|_| gone())?).map_err(|_| gone())?;
        verify(&bounded(&file, LARGEST).map_err(|_| gone())?, &text, &format!("Hizou-Setup-{v}.exe"))?;
        Ok::<_, String>((parents, file))
    };
    let _held = checked().inspect_err(|_| { let _ = lib.set_meta("update_ready", None); })?;
    std::process::Command::new(&setup).arg("--update").spawn().inspect_err(|e| note(Problem::UpdateStart, e)).map_err(|e| format!("Couldn't start the update: {e}"))?;
    // Closing the window the normal way saves everything first. A start during it isn't reopened
    // here: the setup opens the new Hizou.
    crate::desktop::REPLACED.store(true, std::sync::atomic::Ordering::SeqCst);
    app.get_webview_window("main").ok_or("no window")?.close().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_download_survives_a_second_writer() {
        let dir = std::env::temp_dir().join(format!("hold-{}-{}", std::process::id(), now()));
        fs::create_dir(&dir).unwrap();
        let id = save_new(&dir, "2.0.0", b"fixture", "offline").unwrap();
        assert!(slot(&id) && !slot("../9") && !slot("A") && !slot(""));
        let download = dir.join("update").join(id);
        let p = download.join("Hizou-Setup-2.0.0.exe");
        let _parents = folders(&download).unwrap();
        let f = hold(&p, false).unwrap();
        assert!(fs::File::options().write(true).open(&p).is_err());
        assert_eq!(bounded(&f, 7).unwrap(), b"fixture");
        assert!(bounded(&f, 6).is_err());
        assert!(verify(b"fixture", "offline", "Hizou-Setup-2.0.0.exe").is_err());
        assert!(folders(&download.join("..")).is_err());
    }

    #[test]
    fn nothing_is_saved_through_a_linked_folder() {
        let base = std::env::temp_dir().join(format!("linked-{}-{}", std::process::id(), now()));
        let (real, link) = (base.join("real"), base.join("link"));
        fs::create_dir_all(real.join("data")).unwrap();
        assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(&real).output().unwrap().status.success());
        let data = link.join("data");
        assert!(folders(&data).is_err(), "a link on the way is refused");
        assert!(save_new(&data, "2.0.0", b"fixture", "offline").is_err());
        assert!(!real.join("data").join("update").exists(), "nothing was saved behind the link");
        assert!(folders(&real.join("data")).is_ok());
        let _ = fs::remove_dir(&link);
    }

    #[test]
    fn versions_compare() {
        assert!(newer("0.10.0", "0.9.9") && newer("v1.0.0", "0.99.0"));
        assert!(!newer("0.2.0", "0.2.0") && !newer("0.1.9", "0.2.0"));
        assert!(!newer("9.9", "0.1.0") && !newer("../9.0.0", "0.1.0") && !newer("9.0.0-beta", "0.1.0"));
    }

    #[test]
    fn version_from_the_address() {
        assert_eq!(version_in("https://github.com/invictus-1/Hizou/releases/tag/v0.7.0").as_deref(), Some("0.7.0"));
        assert_eq!(version_in("https://github.com/invictus-1/Hizou/releases"), None);
        assert_eq!(version_in("https://github.com/invictus-1/Hizou/releases/tag/models-1"), None);
        assert_eq!(version_in("https://github.com/invictus-1/Hizou/releases/tag/v../1"), None);
    }

    #[test]
    fn only_the_release_key_is_trusted() {
        let (data, sig) = (include_bytes!("../tests-data/signed.txt"), include_str!("../tests-data/signed.txt.sig"));
        assert!(verify(data, sig, "signed.txt").is_ok());
        assert!(verify(data, sig, "signed.tx").is_err());
        assert!(verify(b"something else", sig, "signed.txt").is_err());
        assert!(verify(data, "", "signed.txt").is_err());
    }
}
