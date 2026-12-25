//! What somebody was editing when Hizou ended without them: a shutdown of Windows, a crash. The steps (turned, cropped,
//! the values, where a cut begins) are written down while they're made, and the next start offers them again.
//!
//! They're in the library itself and nowhere else, so with Maximum security they're encrypted as everything in it is, and
//! gone from sight while it's locked. Only the file's number is written with them, never its name, and never the picture.
//! They go as soon as the edit is saved or left.

use crate::db::{self, now, Lib, DAY};
use crate::edit::{may_touch, pic, Pic};
use crate::library;
use crate::secure;
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::Mutex;
#[cfg(desktop)]
use tauri::State;

type Res<T> = Result<T, String>;

// (What goes wrong here is never shown: the edit itself is still on the screen, and Hizou has Windows wait for it.)

/// How their notes in the library begin.
const NOTE: &str = "unsaved:";
/// Of text. Hours of drawing are less.
const MOST: usize = 8 << 20;
/// Nobody goes on with an edit after this.
const DAYS: i64 = 30;
/// Notes of what's being made right now: nobody is asked about those.
static MAKING: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Which kind of edit: "picture", "cut" (one video) or "join" (several).
#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub struct Kept {
    pub kind: String,
    pub files: Vec<i64>,
    /// The page's own words for them.
    pub steps: serde_json::Value,
}
#[derive(Serialize, Deserialize)]
struct Note {
    at: i64,
    /// Each file's size and date: another picture under that number doesn't get these steps.
    was: Vec<(i64, i64)>,
    #[serde(flatten)]
    kept: Kept,
}

fn note(kind: &str, files: &[i64]) -> Res<String> {
    match (kind, files) {
        ("picture" | "cut", [one]) => Ok(format!("{NOTE}{kind}:{one}")),
        ("join", [_, _, ..]) => Ok(format!("{NOTE}join")),
        _ => Err("kept: which".into()),
    }
}

fn sign(lib: &Lib, file: i64) -> Res<(i64, i64)> {
    lib.db().query_row("select size,mtime from files where id=?1", [file], |r| Ok((r.get(0)?, r.get(1)?))).map_err(db::err)
}

/// May anything about this one be written into the library as it is now?
fn allowed(lib: &Lib, p: &Pic) -> Res<()> {
    may_touch(lib, p)?;
    // One from the vault, and a library everybody can read.
    let vault = p.blob.is_some() || p.guard > 0;
    if vault && lib.keys().is_none() { Err("kept: vault".into()) } else { Ok(()) }
}

/// Writes the steps down, in the place of the earlier ones for the same file.
pub fn keep(lib: &Lib, kept: Kept) -> Res<()> {
    let name = note(&kept.kind, &kept.files)?;
    if lib.waiting() || lib.gate_shut() {
        return Err("The gates are shut.".into());
    }
    let mut was = Vec::new();
    for id in &kept.files {
        allowed(lib, &pic(lib, *id)?)?;
        was.push(sign(lib, *id)?);
    }
    let text = serde_json::to_string(&Note { at: now(), was, kept }).map_err(|e| e.to_string())?;
    if text.len() > MOST {
        return Err("kept: size".into());
    }
    lib.set_meta(&name, Some(&text))
}

/// It was saved, or left on purpose.
pub fn forget(lib: &Lib, kind: &str, files: &[i64]) -> Res<()> {
    lib.set_meta(&note(kind, files)?, None)
}

enum Look {
    Offer,
    /// Not now: it's private and locked, or its drive isn't connected.
    Wait,
    Gone,
}

fn look(lib: &Lib, n: &Note) -> Res<Look> {
    if n.at < now() - DAYS * DAY || n.was.len() != n.kept.files.len() {
        return Ok(Look::Gone);
    }
    for (id, was) in n.kept.files.iter().zip(&n.was) {
        let missing: Option<bool> = lib.db().query_row("select missing from files where id=?1", [id], |r| r.get(0)).optional().map_err(db::err)?;
        match missing {
            None => return Ok(Look::Gone),
            Some(true) => return Ok(Look::Wait),
            Some(false) => {}
        }
        if sign(lib, *id)? != *was {
            return Ok(Look::Gone);
        }
        let p = pic(lib, *id)?;
        if allowed(lib, &p).is_err() {
            return Ok(Look::Wait);
        }
        match library::reach(lib, *id)? {
            (_, Some(sealed)) if sealed.is_file() => {}
            // It may have been changed while Hizou was closed, and nobody has looked yet.
            (path, None) => match path.metadata() {
                Ok(m) if m.len() as i64 == was.0 => {}
                Ok(_) => return Ok(Look::Gone),
                Err(_) => return Ok(Look::Wait),
            },
            _ => return Ok(Look::Wait),
        }
    }
    Ok(Look::Offer)
}

/// The newest one that can be gone on with now.
pub fn offer(lib: &Lib) -> Res<Option<Kept>> {
    if lib.waiting() || lib.gate_shut() {
        return Ok(None);
    }
    let all: Vec<(String, String)> = {
        let db = lib.db();
        let mut q = db.prepare("select key,value from meta where key>=?1 and key<?2").map_err(db::err)?;
        let rows = q.query_map([NOTE, "unsaved;"], |r| Ok((r.get(0)?, r.get(1)?))).map_err(db::err)?;
        rows.collect::<Result<_, _>>().map_err(db::err)?
    };
    let mut best: Option<Note> = None;
    for (name, text) in all {
        if MAKING.lock().unwrap_or_else(|e| e.into_inner()).contains(&name) {
            continue;
        }
        let read = serde_json::from_str::<Note>(&text).ok();
        match read.as_ref().map_or(Ok(Look::Gone), |n| look(lib, n))? {
            Look::Offer => best = best.into_iter().chain(read).max_by_key(|n| n.at),
            Look::Wait => {}
            Look::Gone => lib.set_meta(&name, None)?,
        }
    }
    Ok(best.map(|n| n.kept))
}

/// The steps of a cut stay until the new video is there. `made`: whether it is, or None if it was stopped.
pub fn while_made<T>(lib: &Lib, files: &[i64], work: impl FnOnce() -> T, made: impl Fn(&T) -> Option<bool>) -> T {
    let mut one = files.to_vec();
    one.dedup();
    let name = note(if one.len() == 1 { "cut" } else { "join" }, &one).unwrap_or_default();
    let making = |on: bool| {
        let mut all = MAKING.lock().unwrap_or_else(|e| e.into_inner());
        if on { all.insert(name.clone()) } else { all.remove(&name) }
    };
    making(true);
    let out = work();
    // Stopped by a person, that is. Hizou closing in the middle of it isn't anyone's wish to lose it.
    if made(&out).unwrap_or(!secure::closing()) {
        let _ = lib.set_meta(&name, None);
    }
    making(false);
    out
}

#[cfg(desktop)]
#[tauri::command(async)]
pub fn keep_edit(lib: State<Lib>, kept: Kept) -> Res<()> {
    keep(&lib, kept)
}
#[cfg(desktop)]
#[tauri::command(async)]
pub fn forget_edit(lib: State<Lib>, kind: String, files: Vec<i64>) -> Res<()> {
    forget(&lib, &kind, &files)
}
#[cfg(desktop)]
#[tauri::command(async)]
pub fn kept_edit(lib: State<Lib>) -> Res<Option<Kept>> {
    offer(&lib)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secure::ONLY;
    use crate::vault::{KeyFile, Keys};
    use serde_json::json;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::Ordering;
    use std::sync::Arc;

    struct Set {
        base: PathBuf,
        lib: Lib,
    }
    impl Set {
        fn id(&self, name: &str) -> i64 {
            self.lib.db().query_row("select id from files where name=?1", [name], |r| r.get(0)).unwrap()
        }
        fn pics(&self) -> PathBuf {
            self.base.join("pics")
        }
        fn scan(&self) {
            crate::scan::run(&self.lib, &|_, _, _| {}).unwrap();
        }
        fn notes(&self) -> i64 {
            self.lib.db().query_row("select count(*) from meta where key like 'unsaved:%'", [], |r| r.get(0)).unwrap()
        }
        fn on(&self) -> Arc<Keys> {
            let (file, keys) = KeyFile::create("a good password", "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01").unwrap();
            let keys = Arc::new(keys);
            secure::encrypt_library(&self.lib, &file, keys.clone()).unwrap();
            secure::tidy(&self.lib, &|_, _, _| {}, &|| false).unwrap();
            secure::use_dir(&self.lib, &self.base.join("vault")).unwrap();
            self.lib.db().execute("update roots set guard=?1", [ONLY]).unwrap();
            self.lib.inside.store(true, Ordering::SeqCst);
            keys
        }
    }
    fn set(name: &str) -> Set {
        let base = std::env::temp_dir().join(format!("hizou-kept-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("pics")).unwrap();
        for (n, len) in [("lagoon.png", 3000), ("harbour.png", 4000), ("clip.mp4", 5000)] {
            std::fs::write(base.join("pics").join(n), vec![7u8; len]).unwrap();
        }
        let lib = Lib::open(&base.join("data")).unwrap();
        lib.db().execute("insert into roots(path) values(?1)", [base.join("pics").to_string_lossy()]).unwrap();
        let s = Set { base, lib };
        s.scan();
        s
    }
    fn steps(kind: &str, files: &[i64], text: &str) -> Kept {
        Kept { kind: kind.into(), files: files.to_vec(), steps: json!({ "turns": 1, "marks": [{ "text": text }] }) }
    }
    /// Every file under `at` that has `word` in it, readable or in Windows' own two-byte letters.
    fn says(at: &Path, word: &str) -> Vec<PathBuf> {
        let wide: Vec<u8> = word.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut out = Vec::new();
        for e in std::fs::read_dir(at).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(says(&p, word));
            } else if std::fs::read(&p).is_ok_and(|b| b.windows(word.len()).any(|w| w == word.as_bytes()) || b.windows(wide.len()).any(|w| w == wide)) {
                out.push(p);
            }
        }
        out
    }

    #[test]
    fn the_next_start_offers_them_again() {
        let s = set("again");
        let (a, b) = (s.id("lagoon.png"), s.id("clip.mp4"));
        assert_eq!(offer(&s.lib).unwrap(), None);
        keep(&s.lib, steps("picture", &[a], "first")).unwrap();
        keep(&s.lib, steps("picture", &[a], "second")).unwrap();
        // Hizou is gone without another word, and starts again.
        let again = Lib::open(&s.base.join("data")).unwrap();
        assert_eq!(offer(&again).unwrap(), Some(steps("picture", &[a], "second")));
        assert_eq!(offer(&again).unwrap(), Some(steps("picture", &[a], "second")), "asking doesn't use it up");
        forget(&again, "picture", &[a]).unwrap();
        assert_eq!(offer(&again).unwrap(), None);
        // Only what makes sense.
        assert!(keep(&s.lib, steps("join", &[b], "")).is_err() && keep(&s.lib, steps("cut", &[a, b], "")).is_err() && keep(&s.lib, steps("gate", &[a], "")).is_err());
        assert_eq!(s.notes(), 0);
    }

    #[test]
    fn another_picture_never_gets_them() {
        let s = set("other");
        let a = s.id("lagoon.png");
        // Changed while Hizou was closed, seen or not seen yet.
        for look_again in [false, true] {
            std::fs::write(s.pics().join("lagoon.png"), vec![7u8; 3000]).unwrap();
            s.scan();
            keep(&s.lib, steps("picture", &[a], "x")).unwrap();
            std::fs::write(s.pics().join("lagoon.png"), vec![8u8; 3100]).unwrap();
            if look_again {
                s.scan();
            }
            assert_eq!((offer(&s.lib).unwrap(), s.notes()), (None, 0));
        }
        // Not in the library any more.
        keep(&s.lib, steps("picture", &[s.id("harbour.png")], "x")).unwrap();
        s.lib.db().execute("delete from files where name='harbour.png'", []).unwrap();
        assert_eq!((offer(&s.lib).unwrap(), s.notes()), (None, 0));
    }

    #[test]
    fn a_file_that_isnt_there_now_is_asked_about_later() {
        let s = set("later");
        let a = s.id("lagoon.png");
        keep(&s.lib, steps("picture", &[a], "x")).unwrap();
        let (at, away) = (s.pics().join("lagoon.png"), s.base.join("away.png"));
        std::fs::rename(&at, &away).unwrap();
        assert_eq!((offer(&s.lib).unwrap(), s.notes()), (None, 1));
        std::fs::rename(&away, &at).unwrap();
        assert!(offer(&s.lib).unwrap().is_some());
    }

    #[test]
    fn nothing_private_is_named_while_its_locked() {
        let s = set("private");
        let a = s.id("lagoon.png");
        s.lib.db().execute("update roots set private=1", []).unwrap();
        keep(&s.lib, steps("picture", &[a], "x")).unwrap();
        s.lib.unlocked.store(false, Ordering::SeqCst);
        assert_eq!((offer(&s.lib).unwrap(), s.notes()), (None, 1));
        assert!(keep(&s.lib, steps("picture", &[a], "y")).is_err());
        s.lib.unlocked.store(true, Ordering::SeqCst);
        assert_eq!(offer(&s.lib).unwrap(), Some(steps("picture", &[a], "x")));
    }

    #[test]
    fn of_the_vault_nothing_can_be_read_outside_it() {
        let s = set("vault");
        let a = s.id("lagoon.png");
        let keys = s.on();
        keep(&s.lib, steps("picture", &[a], "Zanzibar-note")).unwrap();
        assert!(offer(&s.lib).unwrap().is_some());
        for word in ["Zanzibar-note", NOTE, "\"turns\""] {
            assert_eq!(says(&s.base, word), Vec::<PathBuf>::new(), "{word}");
        }
        // The gates are shut (F9), and then Hizou starts again without the password.
        s.lib.inside.store(false, Ordering::SeqCst);
        assert!(offer(&s.lib).unwrap().is_none() && keep(&s.lib, steps("picture", &[a], "Zanzibar-late")).is_err());
        let again = Lib::open(&s.base.join("data")).unwrap();
        again.inside.store(true, Ordering::SeqCst); // (not even then)
        assert!(offer(&again).unwrap().is_none() && keep(&again, steps("picture", &[a], "Zanzibar-late")).is_err());
        assert_eq!(says(&s.base, "Zanzibar"), Vec::<PathBuf>::new());
        // With it, they're there.
        again.enter(keys, false).unwrap();
        assert_eq!(offer(&again).unwrap(), Some(steps("picture", &[a], "Zanzibar-note")));
    }

    #[test]
    fn a_file_of_the_vault_never_goes_into_an_open_library() {
        let s = set("open");
        let a = s.id("lagoon.png");
        for sql in ["update roots set guard=1", "update roots set guard=0; update files set blob='x/y'"] {
            s.lib.db().execute_batch(sql).unwrap();
            assert!(keep(&s.lib, steps("picture", &[a], "Zanzibar-note")).is_err(), "{sql}");
        }
        assert_eq!((s.notes(), says(&s.base, "Zanzibar-note").len()), (0, 0));
    }

    #[test]
    fn a_cut_is_kept_until_the_new_video_is_there() {
        let s = set("made");
        let (a, b) = (s.id("clip.mp4"), s.id("lagoon.png"));
        for (files, kind, made, stays) in [(vec![a, a], "cut", Some(true), false), (vec![a], "cut", Some(false), true), (vec![a, b], "join", None, false)] {
            let mut own = files.clone();
            own.dedup();
            keep(&s.lib, steps(kind, &own, "x")).unwrap();
            while_made(&s.lib, &files, || assert!(offer(&s.lib).unwrap().is_none() && s.notes() == 1, "asked about while it's made"), |_| made);
            assert_eq!(offer(&s.lib).unwrap().is_some(), stays, "{kind} {made:?}");
            forget(&s.lib, kind, &own).unwrap();
        }
    }
}
