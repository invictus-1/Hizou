//! The password on the main gates. While they're shut, the page gets nothing out of Hizou: every
//! command but the few in `OPEN` is refused in one place (lib.rs), so a new one can't be forgotten.
//!
//! By itself this keeps people out of Hizou and doesn't encrypt the files, and the app says so. With
//! encryption on (secure.rs) it's the vault's password: without it, there's nothing to show.

use crate::db::{now, Lib};
use crate::vault::{self, new_recovery_key, plain, KeyFile, Keys};
use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::SaltString;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::{AppHandle, State};

/// What the page may ask for in front of shut gates. None of these say anything about the library.
const OPEN: [&str; 10] = ["words", "gate_shut", "gate_enter", "finger", "finger_enter", "show_main", "warm_player", "title_bar", "hide", "close_now"];

/// Neither the password nor the recovery key.
pub const WRONG: &str = "That's not it.";

pub fn refuses(lib: &Lib, command: &str) -> bool {
    lib.gate_shut() && !OPEN.contains(&command) && !command.starts_with("plugin:")
}

/// Each wrong try after the fifth makes the wait twice as long.
fn wait_for(tries: u32) -> i64 {
    if tries < 5 { 0 } else { (5000 << (tries - 5).min(6)).min(300_000) }
}

fn hash(secret: &str) -> Result<String, String> {
    Argon2::default().hash_password(secret.as_bytes(), &SaltString::generate(&mut OsRng)).map(|h| h.to_string()).map_err(|e| e.to_string())
}

/// Where the vault's key file is kept: here, beside the backups, and in every vault folder.
pub fn key_files(lib: &Lib) -> Vec<std::path::PathBuf> {
    vec![lib.dir.join(vault::KEY_FILE), lib.dir.join("backups").join(vault::KEY_FILE)]
}

/// The vault's key file: the one it was opened with, or else the newest on the disk.
pub fn key_file(lib: &Lib) -> Result<KeyFile, String> {
    let held = lib.key_file.lock().unwrap_or_else(|e| e.into_inner()).clone();
    held.map_or_else(|| KeyFile::newest(&key_files(lib)), Ok)
}

pub fn fits(lib: &Lib, key: &str, secret: &str) -> bool {
    lib.meta(key).is_some_and(|h| PasswordHash::new(&h).is_ok_and(|h| Argon2::default().verify_password(secret.as_bytes(), &h).is_ok()))
}

/// `wrong`: how many wrong tries in a row, and when the last one was.
fn waited(wrong: &(u32, i64)) -> Result<(), String> {
    let left = wrong.1 + wait_for(wrong.0) - now();
    // A clock that was set back mustn't shut anyone out for longer than the wait.
    if wrong.0 >= 5 && left > 0 && left <= 300_000 {
        return Err(format!("Too many tries. Wait {} seconds.", (left + 999) / 1000));
    }
    Ok(())
}

/// Is this the PIN of the private folders? Guessing gets slower as with the password, with one count for every
/// place that asks. `sorry` is what a wrong one gets.
pub fn check_pin(lib: &Lib, pin: &str, sorry: &str) -> Result<(), String> {
    // Held throughout, as in `check`.
    let mut wrong = lib.wrong_pin.lock().unwrap_or_else(|e| e.into_inner());
    if lib.meta("pin").is_none() && !lib.has_pin.load(Ordering::Relaxed) {
        return Ok(());
    }
    waited(&wrong)?;
    if fits(lib, "pin", pin) {
        *wrong = (0, 0);
        return Ok(());
    }
    *wrong = (wrong.0 + 1, now());
    Err(sorry.into())
}

/// On the phone nobody can get at the library and guess outside Hizou, so the count for the password stays when
/// Hizou is closed. On a PC they can, and it wouldn't help.
const COUNTED: bool = cfg!(any(mobile, test));
const TRIES: &str = "tries.txt";

/// Wrong passwords from the last time Hizou was open.
pub fn tries(dir: &std::path::Path) -> (u32, i64) {
    let read = || std::fs::read_to_string(dir.join(TRIES)).ok()?.split_once(' ').and_then(|(n, at)| Some((n.parse().ok()?, at.parse().ok()?)));
    if COUNTED { read().unwrap_or_default() } else { (0, 0) }
}

fn count(lib: &Lib, wrong: &mut (u32, i64), now: (u32, i64)) {
    if COUNTED && *wrong != now {
        let at = lib.dir.join(TRIES);
        let _ = if now.0 == 0 { std::fs::remove_file(at).map_err(|e| e.to_string()) } else { vault::write_whole(&at, format!("{} {}", now.0, now.1).as_bytes()) };
    }
    *wrong = now;
}

/// Is this the password, or the recovery key? Guessing gets slower and slower.
/// Gives what opens the vault, if there is one.
pub fn check(lib: &Lib, secret: &str) -> Result<Option<Arc<Keys>>, String> {
    // Held throughout, so many guesses at once don't get around the wait.
    let mut wrong = lib.wrong.lock().unwrap_or_else(|e| e.into_inner());
    waited(&wrong)?;
    // With a vault there's nothing to compare with: what opens it is right.
    if lib.sealed.load(Ordering::SeqCst) {
        let mut held = lib.key_file.lock().unwrap_or_else(|e| e.into_inner());
        let found = match &*held {
            Some(f) => f.unlock(secret)?.map(|k| (f.clone(), k)),
            None => {
                let mut all = KeyFile::unlock_all(&key_files(lib), secret)
                    .map_err(|e| format!("{e} There are copies of vault.key in your vault folder and in your backup of it. Copy one to {} and start Hizou again.", lib.dir.display()))?;
                // Somebody may have put another vault's key file here, with the same password.
                let at = if all.len() > 1 { all.iter().position(|(_, k)| lib.opens(k)).unwrap_or(0) } else { 0 };
                if all.is_empty() { None } else { Some(all.swap_remove(at)) }
            }
        };
        // Opening another vault says nothing about this one.
        if let Some((f, k)) = found.filter(|(_, k)| lib.keys().is_none_or(|now| *now == *k)) {
            *held = Some(f);
            count(lib, &mut wrong, (0, 0));
            return Ok(Some(Arc::new(k)));
        }
    } else if fits(lib, "gate", secret) || fits(lib, "gate-key", &plain(secret)) {
        count(lib, &mut wrong, (0, 0));
        return Ok(None);
    }
    let more = (wrong.0 + 1, now());
    count(lib, &mut wrong, more);
    Err(WRONG.into())
}

#[tauri::command]
pub fn gate_shut(lib: State<Lib>) -> bool {
    lib.gate_shut()
}

#[tauri::command(async)]
pub fn gate_enter(app: AppHandle, lib: State<Lib>, password: String) -> Result<(), String> {
    let keys = check(&lib, &password)?;
    if let Some(k) = keys.filter(|_| lib.waiting()) {
        if let Err(e) = crate::open_vault(&app, &lib, k) {
            // A key file that doesn't open the library isn't the one to go by.
            *lib.key_file.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return Err(e);
        }
    }
    let _ = crate::secure::mend_keys(&lib, &password);
    lib.inside.store(true, Ordering::SeqCst);
    Ok(())
}

/// Shuts the gates again, with everything behind them put away.
#[tauri::command(async)]
pub fn gate_close(app: AppHandle) {
    crate::put_away(&app);
}

/// Sets, changes or (with an empty `new`) takes off the password. The first time, gives the recovery
/// key, which is written down nowhere else.
#[tauri::command(async)]
pub fn gate_set(lib: State<Lib>, old: String, new: String) -> Result<Option<String>, String> {
    set(&lib, &old, &new)
}

/// What the password and the recovery key are known by. With a vault it's the key file that decides;
/// this is for after it's turned off.
pub fn remember(lib: &Lib, password: Option<&str>, key: Option<&str>) -> Result<(), String> {
    if let Some(k) = key {
        lib.set_meta("gate-key", Some(&hash(&plain(k))?))?;
    }
    password.map_or(Ok(()), |p| lib.set_meta("gate", Some(&hash(p)?)))
}

/// The first password, together with the encryption it's for. Without a key, takes it back.
#[cfg(mobile)]
pub fn first(lib: &Lib, password: &str, key: Option<&str>) -> Result<(), String> {
    match key {
        Some(k) => remember(lib, Some(password), Some(k))?,
        None => ["gate", "gate-key"].iter().try_for_each(|m| lib.set_meta(m, None))?,
    }
    lib.inside.store(true, Ordering::SeqCst);
    lib.has_gate.store(key.is_some(), Ordering::SeqCst);
    Ok(())
}

pub fn set(lib: &Lib, old: &str, new: &str) -> Result<Option<String>, String> {
    let had = lib.has_gate.load(Ordering::SeqCst);
    let keys = if had { check(lib, old)? } else { None };
    if new.is_empty() && lib.sealed.load(Ordering::SeqCst) {
        return Err("Your encrypted files need this password. Turn off encryption first, then you can remove it.".into());
    }
    if let Some(keys) = keys {
        if new.chars().count() < vault::SHORTEST {
            return Err(format!("Use at least {} characters. This password also protects your encrypted files.", vault::SHORTEST));
        }
        let _ = crate::secure::mend_keys(lib, old);
        let file = crate::secure::sure_keys(lib)?.with_password(&keys, new)?;
        crate::secure::write_keys(lib, &file)?;
        remember(lib, Some(new), None)?;
        return Ok(None);
    }
    if new.is_empty() {
        lib.set_meta("gate", None)?;
        lib.set_meta("gate-key", None)?;
        lib.has_gate.store(false, Ordering::SeqCst);
        return Ok(None);
    }
    if new.chars().count() < 6 {
        return Err("Use at least 6 characters.".into());
    }
    let key = if had { None } else { Some(new_recovery_key()?) };
    remember(lib, Some(new), key.as_deref())?;
    lib.inside.store(true, Ordering::SeqCst);
    lib.has_gate.store(true, Ordering::SeqCst);
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_keeps_people_out() {
        let dir = std::env::temp_dir().join(format!("hizou-gate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let lib = Lib::open(&dir).unwrap();
        assert!(!lib.gate_shut() && !refuses(&lib, "library"));
        assert!(set(&lib, "", "short").is_err());
        let key = set(&lib, "", "open sesame").unwrap().unwrap();
        assert_eq!(key.len(), 29);
        assert!(!lib.gate_shut(), "whoever set it is inside");
        drop(lib);

        let lib = Lib::open(&dir).unwrap();
        assert!(lib.gate_shut(), "shut when Hizou starts");
        for c in ["library", "play", "unlock", "gate_set", "details", "gate_close"] {
            assert!(refuses(&lib, c), "{c}");
        }
        assert!(!refuses(&lib, "gate_enter"));
        assert!(check(&lib, "Open sesame").is_err());
        assert!(check(&lib, "").is_err());
        assert!(check(&lib, "open sesame").is_ok());
        assert!(check(&lib, &key).is_ok());
        assert!(check(&lib, &key.to_lowercase().replace('-', " ").replace('0', "o").replace('1', "l")).is_ok());
        // Changing the password keeps the recovery key, and the key stands in for the old password.
        assert_eq!(set(&lib, &key, "another one").unwrap(), None);
        assert!(check(&lib, "open sesame").is_err());
        assert!(check(&lib, "another one").is_ok() && check(&lib, &key).is_ok());
        assert!(set(&lib, "wrong", "").is_err());
        set(&lib, "another one", "").unwrap();
        assert!(!lib.gate_shut() && lib.meta("gate").is_none() && lib.meta("gate-key").is_none());

        // Guessing
        set(&lib, "", "open sesame").unwrap();
        for _ in 0..5 {
            assert_eq!(check(&lib, "guess").unwrap_err(), "That's not it.");
        }
        assert!(check(&lib, "open sesame").unwrap_err().starts_with("Too many tries"), "even the right one waits");
        assert_eq!((wait_for(4), wait_for(5), wait_for(6), wait_for(40)), (0, 5000, 10000, 300_000));
        drop(lib);

        // Closing Hizou doesn't take the wait away (on the phone).
        let lib = Lib::open(&dir).unwrap();
        lib.wrong.lock().unwrap().1 -= 6000; // that's over
        assert_eq!(check(&lib, "guess").unwrap_err(), "That's not it.");
        drop(lib);
        let lib = Lib::open(&dir).unwrap();
        assert!(check(&lib, "open sesame").unwrap_err().starts_with("Too many tries. Wait 10"));
        lib.wrong.lock().unwrap().1 -= 11_000;
        assert!(check(&lib, "open sesame").is_ok());
        drop(lib);
        assert_eq!((tries(&dir), dir.join(TRIES).exists()), ((0, 0), false), "the right one clears it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pin_cant_be_guessed_quickly() {
        use crate::library::{change_pin, open_private};
        let dir = std::env::temp_dir().join(format!("hizou-pin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let lib = Lib::open(&dir).unwrap();
        change_pin(&lib, "whatever", "2468").unwrap(); // there was none
        lib.unlocked.store(false, Ordering::Relaxed);
        // One count for both places that ask.
        for n in 0..5 {
            let e = if n % 2 == 0 { open_private(&lib, "1111") } else { change_pin(&lib, "1111", "") };
            assert_eq!(e.unwrap_err(), if n % 2 == 0 { "Wrong PIN." } else { "That isn't the current PIN." });
        }
        for e in [open_private(&lib, "2468"), change_pin(&lib, "2468", "")] {
            assert!(e.unwrap_err().starts_with("Too many tries. Wait"), "even the right one waits");
        }
        assert!(lib.has_pin.load(Ordering::Relaxed) && !lib.unlocked.load(Ordering::Relaxed));
        assert!(waited(&lib.wrong.lock().unwrap()).is_ok(), "the password has a count of its own");
        lib.wrong_pin.lock().unwrap().1 -= 6000;
        open_private(&lib, "2468").unwrap();
        assert!(lib.unlocked.load(Ordering::Relaxed) && *lib.wrong_pin.lock().unwrap() == (0, 0));
        change_pin(&lib, "2468", "").unwrap();
        assert!(!lib.has_pin.load(Ordering::Relaxed));
        drop(lib);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
