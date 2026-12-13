//! Where Hizou keeps its problem log (problems.rs), and what the page may ask about it.
//!
//! It holds only the day, never the time. Without encryption it's in a folder of its own, `Problems`.
//! With Maximum security on it's only inside the encrypted library: in `auto.vdb`, which no backup copies,
//! so what is deleted or too old is really gone. Until the password was given nothing is noted at all.
//!
//! Stricter than in the other apps: nothing about wrong passwords or PINs, nothing that tells that there
//! are private folders or a vault, no number of files and no size. Ask of every new entry what somebody
//! would learn who opens the file without knowing the password.

use crate::db::{self, Lib};
use crate::problem_list::Problem;
use crate::problems::{self, note, Detail, Place, Store};
use crate::vault::Keys;
use rusqlite::OptionalExtension;
use serde::Serialize;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::State;

/// The last run ended without closing, and the page hasn't said so yet.
static CRASHED: AtomicBool = AtomicBool::new(false);

fn folder(dir: &Path) -> PathBuf {
    dir.join("Problems")
}

/// The table in the encrypted library. It has a connection of its own for every time it's needed: the
/// problem may have come up while the library was in use, and nothing stays open when the files are moved.
struct Inside {
    dir: PathBuf,
    keys: Arc<Keys>,
}

impl Inside {
    fn open(&self) -> Result<rusqlite::Connection, String> {
        let file = self.dir.join("auto.vdb");
        // Opening would make a new one.
        if !file.is_file() {
            return Err(db::GONE.into());
        }
        let db = db::connect(&file, Some(&crate::vfs::register(&self.keys)?))?;
        let text = |e: rusqlite::Error| e.to_string();
        db.busy_timeout(Duration::from_millis(400)).map_err(text)?;
        db.execute_batch("pragma secure_delete=on; create table if not exists problems(name text primary key, text text not null) without rowid;").map_err(text)?;
        Ok(db)
    }
}

impl Store for Inside {
    fn read(&self, name: &str) -> io::Result<Option<String>> {
        let db = self.open().map_err(|_| io::ErrorKind::Other)?;
        db.query_row("select text from problems where name=?1", [name], |r| r.get(0)).optional().map_err(|_| io::ErrorKind::Other.into())
    }
    fn write(&self, name: &str, text: Option<&str>) -> bool {
        let Ok(db) = self.open() else { return false };
        match text {
            Some(t) => db.execute("insert or replace into problems values(?1,?2)", [name, t]),
            None => db.execute("delete from problems where name=?1", [name]),
        }
        .is_ok()
    }
}

/// Where it belongs right now. None while nobody has given the password.
fn place(lib: &Lib) -> Option<Place> {
    let place = if lib.sealed.load(Ordering::SeqCst) { Place::inside(Box::new(Inside { dir: lib.dir.clone(), keys: lib.keys()? })) } else { Place::from(folder(&lib.dir).as_path()) };
    Some(place.day_only())
}

/// The library whose log this is. There's one log per program, and only tests have several libraries.
static HOME: Mutex<Option<PathBuf>> = Mutex::new(None);

fn home(dir: &Path) {
    *HOME.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.to_path_buf());
}

/// Starts the log in a place. (One line for every place: the report names it, and it mustn't say which.)
fn begin(at: Place) {
    CRASHED.fetch_or(problems::start_in(at), Ordering::SeqCst);
}

/// Something about the library as a whole. Also one line for all, for the same reason.
pub fn library(problem: Problem) {
    note(problem, Detail::None);
}

/// First thing when Hizou starts, before the library is opened: that can fail too.
pub fn early(dir: &Path) {
    home(dir);
    if !db::is_sealed(dir) {
        begin(Place::from(folder(dir).as_path()).day_only());
    }
    // Writes what couldn't be written while the library was busy.
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_secs(20));
        problems::flush();
    });
}

/// Whether it's off is also kept in the library itself. The list is in `auto.vdb`, which may be damaged and
/// made anew, and while the library is converted it's only in memory: off has to stay off through all of it.
const SWITCH: &str = "problems";

/// The password was given, and the library is open.
pub fn unlocked(lib: &Lib) {
    home(&lib.dir);
    let Some(inside) = place(lib) else { return };
    let plain = folder(&lib.dir);
    if problems::is_in(&plain) {
        // Hizou was cut off between encrypting the library and this.
        begin(Place::from(plain.as_path()).day_only());
        problems::move_to(inside);
    } else {
        begin(inside);
    }
    as_chosen(lib);
}

/// Off stays off, also if its list is gone: Hizou was uninstalled and is back, or was cut off while the
/// library was being decrypted. Without encryption it's asked for as soon as the library is open.
pub fn as_chosen(lib: &Lib) {
    if !lib.waiting() && lib.meta(SWITCH).is_some() {
        problems::set_on(false);
    }
}

/// The library has just been encrypted, or isn't any more, or is another one: the log goes where it
/// belongs now.
pub fn moved(lib: &Lib) {
    let Some(to) = place(lib) else { return problems::stop() };
    problems::move_to(to);
    if !lib.sealed.load(Ordering::SeqCst) {
        // Its empty table would still say that there was a vault once.
        let _ = lib.db().execute_batch("drop table if exists auto.problems;");
    }
    // (The library may be another one now.)
    if problems::is_switched_off() {
        let _ = lib.set_meta(SWITCH, Some("off"));
    }
}

/// While it exists, the log is only in memory: the encrypted library is being decrypted or copied, and the
/// list isn't to be in the copy. Afterwards it goes to where it belongs then.
pub struct Held<'a>(Option<&'a Lib>);
impl Held<'_> {
    /// None if it couldn't be taken out of the library.
    pub fn new(lib: &Lib) -> Option<Held<'_>> {
        if HOME.lock().unwrap_or_else(|e| e.into_inner()).as_ref() != Some(&lib.dir) {
            return Some(Held(None));
        }
        (0..5).any(|n| problems::hold() || { std::thread::sleep(Duration::from_millis(100 * n)); false }).then_some(Held(Some(lib)))
    }
}
impl Drop for Held<'_> {
    fn drop(&mut self) {
        if let Some(lib) = self.0 {
            moved(lib);
        }
    }
}

/// For what may go wrong a thousand times in a row: at most once in ten minutes, so the number of times
/// says nothing about how much somebody has.
#[track_caller]
pub fn note_rarely(problem: Problem, last: &AtomicI64) {
    let (now, before) = (db::now(), last.load(Ordering::SeqCst));
    if (0..600_000).contains(&(now - before)) || last.compare_exchange(before, now, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        return;
    }
    note(problem, Detail::None);
}

/// Answers that only say what has to be done first. Nothing has failed then.
pub fn refused(error: &str) -> bool {
    error == crate::vault::STOPPED || ["still busy", "Stopped. ", "Put every folder back first", "Unlock your private folders first", "can't cut this kind", "don't match", "can't cut those yet", "still in its folder", "can't be reached right now", "marked as read-only", "isn't enough room", "in the meantime", "Choose a folder", "The vault is shut"].iter().any(|w| error.contains(w))
}

/// A longer job ended with an error. The same entry for every kind of them, also for those that only exist
/// with Maximum security on.
pub fn job(problem: Problem, error: &str) {
    if !refused(error) {
        note(problem, Detail::None);
    }
}

/// A video couldn't be opened.
pub fn play() {
    static LAST: AtomicI64 = AtomicI64::new(0);
    note_rarely(Problem::Play, &LAST);
}

/* ---------- the page ---------- */

/// A problem as the page shows it. The texts are the ones in problem_list.rs.
#[derive(Serialize)]
pub struct Entry {
    when: String,
    version: String,
    place: &'static str,
    what: &'static str,
    fix: &'static str,
    code: u16,
    detail: String,
    spot: String,
    times: u32,
}

#[derive(Serialize)]
pub struct All {
    on: bool,
    /// An old copy of the list is still readable in its folder, though the library is encrypted now.
    left: bool,
    list: Vec<Entry>,
    /// Exactly what "Copy report" copies.
    report: String,
}

#[tauri::command(async)]
pub fn problem_log() -> All {
    // The list first: it reads the file again if that failed before, and so decides what is on.
    let list = problems::list().into_iter().map(|p| Entry { when: p.when, version: p.version, place: p.place, what: p.what, fix: p.fix, code: p.code, detail: p.detail, spot: p.spot, times: p.times }).collect();
    All { on: problems::is_on(), left: problems::leftover(), list, report: problems::report() }
}

#[tauri::command(async)]
pub fn problem_clear() -> bool {
    problems::clear()
}

#[tauri::command(async)]
pub fn problem_record(lib: State<Lib>, on: bool) -> bool {
    record(&lib, on)
}

pub fn record(lib: &Lib, on: bool) -> bool {
    let before = lib.meta(SWITCH);
    if lib.set_meta(SWITCH, if on { None } else { Some("off") }).is_err() {
        return false;
    }
    let done = problems::set_on(on);
    if !done {
        let _ = lib.set_meta(SWITCH, before.as_deref());
    }
    done
}

/// Something failed in the page itself. It can only say where: a line and a column.
#[tauri::command(async)]
pub fn problem_page(whole: bool, line: u32, column: u32) {
    note(if whole { Problem::Screen } else { Problem::Page }, Detail::Page(line, column));
}

/// Did Hizou end without closing the last time? Says so once.
#[tauri::command(async)]
pub fn problem_crashed() -> bool {
    CRASHED.swap(false, Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secure;
    use crate::vault::KeyFile;

    fn rows_of(lib: &Lib) -> String {
        lib.db().query_row("select text from auto.problems where name='problems'", [], |r| r.get::<_, String>(0)).unwrap()
    }

    /// The whole way: noted in the folder, encrypted, opened again, decrypted. One test, as there's one log
    /// per program. (problems_test.rs has one that uses it too, so they take turns.)
    #[test]
    fn it_follows_the_library() {
        let _one = crate::problems::ONE.lock().unwrap_or_else(|e| e.into_inner());
        let base = std::env::temp_dir().join(format!("hizou-trouble-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let lib = Lib::open(&base).unwrap();
        let plain = folder(&base);
        unlocked(&lib);
        assert!(!problems::start_in(place(&lib).unwrap()));
        note(Problem::Page, Detail::Page(1, 4711));
        let text = std::fs::read_to_string(plain.join("problems.txt")).unwrap();
        assert!(text.contains("page 1:4711") && text.contains(" 00:00 | "), "{text}");
        // Encrypted: it goes along, also while somebody holds the library.
        let (file, keys) = KeyFile::create("moon rabbit 12", "AAAA-BBBB-CCCC-DDDD-EEEE-FFFF").unwrap();
        secure::encrypt_library(&lib, &file, Arc::new(keys)).unwrap();
        moved(&lib);
        assert!(!plain.exists(), "nothing of it stays readable");
        {
            let _held = lib.db();
            note(Problem::Page, Detail::Page(1, 4712));
        }
        assert_eq!(problems::list().len(), 2);
        let rows = || lib.db().query_row("select text from auto.problems where name='problems'", [], |r| r.get::<_, String>(0)).unwrap();
        assert!(rows().contains("4711") && rows().contains("4712"));
        assert!(!plain.exists());
        for f in std::fs::read_dir(&base).unwrap().flatten().filter(|f| f.path().is_file()) {
            let b = std::fs::read(f.path()).unwrap_or_default();
            let there = |w: &[u8]| b.windows(w.len()).any(|x| x == w);
            assert!(!there(b"Problem log of") && !there(b"page 1:47"), "{:?}", f.path());
        }
        // Opened again: nothing before the password, everything after it.
        problems::stop();
        let keys = lib.keys().unwrap();
        drop(lib);
        early(&base);
        let lib = Lib::open(&base).unwrap();
        assert!(lib.waiting());
        note(Problem::Page, Detail::Page(1, 4713));
        assert!(problems::list().is_empty() && !plain.exists());
        lib.enter(keys, false).unwrap();
        unlocked(&lib);
        assert_eq!(problems::list().len(), 2);
        // Cut off between encrypting and moving it along: made good now.
        problems::stop();
        problems::start_in(Place::from(plain.as_path()).day_only());
        note(Problem::Page, Detail::Page(1, 4714));
        problems::stop();
        unlocked(&lib);
        assert!(problems::list().len() == 3 && !plain.exists());
        // Off stays off on the way out of the vault, and the decrypted library has no copy.
        {
            let _log = Held::new(&lib).unwrap();
            // Noted meanwhile: it doesn't get in the way, and it isn't lost.
            note(Problem::Page, Detail::Page(1, 4714));
            assert!(!problems::clear(), "not emptied, so it isn't said");
            secure::decrypt_library(&lib, &|_, _, _| {}).unwrap();
            assert!(!plain.exists());
        }
        assert_eq!(problems::list().len(), 4);
        for f in std::fs::read_dir(&base).unwrap().flatten().filter(|f| f.path().is_file()) {
            let b = std::fs::read(f.path()).unwrap_or_default();
            assert!(!b.windows(9).any(|x| x == b"page 1:47"), "{:?}", f.path());
        }
        assert!(std::fs::read_to_string(plain.join("problems.txt")).unwrap().contains("4712"));
        assert!(lib.db().query_row("select 1 from auto.sqlite_master where name='problems'", [], |_| Ok(())).is_err());
        assert!(problems::clear() && problems::list().is_empty());
        // Off, then encrypted: still off, also when the list inside is gone with a damaged auto.vdb.
        assert!(record(&lib, false));
        let (file, keys) = KeyFile::create("moon rabbit 12", "AAAA-BBBB-CCCC-DDDD-EEEE-FFFF").unwrap();
        secure::encrypt_library(&lib, &file, Arc::new(keys)).unwrap();
        moved(&lib);
        assert!(problems::is_switched_off() && !plain.exists());
        problems::stop();
        lib.db().execute_batch("delete from auto.problems").unwrap();
        unlocked(&lib);
        note(Problem::Page, Detail::None);
        assert!(!problems::is_on() && problems::list().is_empty());
        // And on again for good.
        assert!(record(&lib, true));
        problems::stop();
        unlocked(&lib);
        note(Problem::Page, Detail::None);
        assert!(problems::is_on() && problems::list().len() == 1);
        // A backup of the vault has no list in it, and the library still has its own.
        {
            let _log = Held::new(&lib).unwrap();
            assert_eq!(lib.db().query_row("select count(*) from auto.problems", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        }
        assert!(rows_of(&lib).contains("code 3"));
        problems::stop();
        drop(lib);
        std::fs::remove_dir_all(&base).unwrap();
    }
}
