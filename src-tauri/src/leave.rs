//! Closing Hizou without losing anything: the question about an edit that isn't saved, and "Close and lock", which
//! waits for a safe end first. F9 has nothing to do with either: it hides at once.

use crate::db::Lib;
use crate::{files, media, safe, secure, shutdown, tagger};
use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

/* ---------- an edit that isn't saved ---------- */

/// A picture or a cut on the page isn't saved.
static UNSAVED: AtomicBool = AtomicBool::new(false);
/// The page has the question on screen.
static ASKED: AtomicBool = AtomicBool::new(false);
pub const SAVE_FIRST: &str = "Save or leave what you're editing first.";

pub fn unsaved_now() -> bool {
    UNSAVED.load(Ordering::SeqCst)
}

/// It's gone, or doesn't matter any more (F9).
pub fn forget_unsaved() {
    UNSAVED.store(false, Ordering::SeqCst);
    shutdown::saved();
}

#[tauri::command]
pub fn unsaved(on: bool) {
    UNSAVED.store(on, Ordering::SeqCst);
    if !on {
        shutdown::saved();
    }
}

#[tauri::command]
pub fn leave_asked() {
    ASKED.store(true, Ordering::SeqCst);
}

/// The answer was to leave it.
#[tauri::command]
pub fn leave_now(window: WebviewWindow) {
    forget_unsaved();
    let _ = window.close();
}

/// The window was asked to close, or Windows shuts down (shutdown.rs): has the page ask. If it doesn't within `patience`,
/// Hizou closes as ever.
pub fn ask(win: &WebviewWindow, patience: Duration) {
    ASKED.store(false, Ordering::SeqCst);
    if win.is_minimized().unwrap_or(false) {
        let _ = win.unminimize();
    }
    let _ = win.set_focus();
    let _ = win.emit("leave", ());
    let win = win.clone();
    std::thread::spawn(move || {
        std::thread::sleep(patience);
        if !ASKED.load(Ordering::SeqCst) {
            forget_unsaved();
            let _ = win.close();
        }
    });
}

/* ---------- "Close and lock" ---------- */

/// One at a time.
static WAITING: AtomicBool = AtomicBool::new(false);
static ANSWER: AtomicU8 = AtomicU8::new(NONE);
const NONE: u8 = 0;
const BACK: u8 = 1;
const NOW: u8 = 2;

/// What's still going on, and whether Hizou may close in the middle of it. (Nothing is lost then either: the next
/// start clears up. But it has to be done again.)
type Left = Option<(String, bool)>;

#[derive(PartialEq, Debug)]
enum End {
    Done,
    Back,
    Now,
}

/// Until nothing is left, or the person at the PC decides otherwise.
fn settle(mut left: impl FnMut() -> Left, mut say: impl FnMut(&str, bool), answer: impl Fn() -> u8, pause: Duration) -> End {
    let mut said = None;
    loop {
        let now = left();
        match (answer(), &now) {
            (BACK, _) => return End::Back,
            (_, None) => return End::Done,
            (NOW, Some((_, true))) => return End::Now,
            _ => {}
        }
        if said != now {
            now.iter().for_each(|(what, may)| say(what, *may));
            said = now;
        }
        std::thread::sleep(pause);
    }
}

fn left(lib: &Lib) -> Left {
    if files::WORKING.load(Ordering::SeqCst) {
        return Some(("Windows is still moving or deleting files.".into(), false));
    }
    if let Some(what) = secure::winding_down() {
        return Some((what, true));
    }
    lib.busy.load(Ordering::SeqCst).then(|| ("Hizou is finishing what it's doing in your library.".into(), true))
}

/// Everything that runs gets a safe end, then Hizou locks and closes. The page shows what it waits for ("leaving"),
/// and can go back.
#[tauri::command]
pub fn close_lock(app: AppHandle) -> Result<(), String> {
    if unsaved_now() {
        return Err(SAVE_FIRST.into());
    }
    if WAITING.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    std::thread::spawn(move || wait_and_close(app));
    Ok(())
}

fn wait_and_close(app: AppHandle) {
    ANSWER.store(NONE, Ordering::SeqCst);
    // Covers step aside, and none begin meanwhile.
    media::YIELD.store(true, Ordering::SeqCst);
    let lib = app.state::<Lib>();
    let answer = || ANSWER.load(Ordering::SeqCst);
    let say = |what: &str, may: bool| drop(app.emit("leaving", json!({ "what": what, "may": may })));
    let mut end = settle(|| left(&lib), say, answer, Duration::from_millis(200));
    if end == End::Done && !safe::listed(&lib) {
        let list = "Hizou couldn't save the list that says where your encrypted files belong. Nothing is lost: your library knows it too, and Hizou writes the list the next time it opens.";
        end = settle(|| Some((list.into(), true)), say, answer, Duration::from_millis(200));
    }
    if end == End::Back {
        media::YIELD.store(false, Ordering::SeqCst);
        tagger::start(&app);
        secure::go_on(&app);
    } else {
        crate::put_away(&app);
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.close();
        }
    }
    let _ = app.emit("leaving", serde_json::Value::Null);
    WAITING.store(false, Ordering::SeqCst);
}

/// `now`: close although something isn't done. Otherwise back to the library.
#[tauri::command]
pub fn close_lock_answer(now: bool) {
    ANSWER.store(if now { NOW } else { BACK }, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    /// `steps`: what's still going on at each look. `then`: the answer from which look on.
    fn try_it(steps: &[Option<(&str, bool)>], then: Option<(usize, u8)>) -> (End, Vec<String>, usize) {
        let (n, told) = (Cell::new(0), RefCell::new(Vec::new()));
        let end = settle(
            || {
                n.set(n.get() + 1);
                assert!(n.get() < 50, "it waits for ever");
                steps[(n.get() - 1).min(steps.len() - 1)].map(|(w, m)| (w.to_string(), m))
            },
            |w, _| told.borrow_mut().push(w.to_string()),
            || then.filter(|t| n.get() >= t.0).map_or(NONE, |t| t.1),
            Duration::ZERO,
        );
        (end, told.into_inner(), n.get())
    }

    #[test]
    fn it_closes_once_nothing_is_left_and_says_what_it_waits_for() {
        assert_eq!(try_it(&[None], None), (End::Done, vec![], 1));
        let (a, b) = (Some(("a video", true)), Some(("Windows", false)));
        assert_eq!(try_it(&[a, a, b, None], None), (End::Done, vec!["a video".into(), "Windows".into()], 4));
    }

    #[test]
    fn the_person_can_go_back_or_not_wait() {
        let (a, b) = (Some(("a video", true)), Some(("Windows", false)));
        assert_eq!(try_it(&[a], Some((3, BACK))).0, End::Back);
        assert_eq!(try_it(&[b], Some((3, BACK))).0, End::Back);
        assert_eq!(try_it(&[a], Some((3, NOW))), (End::Now, vec!["a video".into()], 3));
        // Never while Windows moves files: then it goes on waiting until that's done.
        assert_eq!(try_it(&[b, b, b, b, None], Some((2, NOW))), (End::Done, vec!["Windows".into()], 5));
    }
}
