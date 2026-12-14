//! Screenshots and screen recordings. Android keeps Hizou out of them from the first moment on (MainActivity.kt).
//! Only if somebody allows them does that stop, and then only while nothing hidden and no password is on the screen:
//! the page says when that's so, and it's looked at here again.

use super::*;
use crate::library::SHOTS;

/// One after the other, so that a late "now it may be seen" never comes after the PIN.
static TURN: Mutex<()> = Mutex::new(());

fn hide(lib: &Lib, on: bool) -> Res<()> {
    ask("shade", json!({ "on": on, "chosen": !lib.waiting() && lib.meta(SHOTS).is_some() })).map(|_| ())
}

/// Before anything hidden can show. Nothing else changes it while this is held.
pub fn before(lib: &Lib) -> Res<MutexGuard<'static, ()>> {
    let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    if lib.meta(SHOTS).as_deref() == Some("1") {
        hide(lib, true)?;
    }
    Ok(turn)
}

/// `clear`: the page shows nothing hidden, and nowhere to type a password.
#[tauri::command(async)]
pub fn phone_shade(lib: State<Lib>, clear: bool) -> Res<()> {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    hide(&lib, !(clear && library::may_be_seen(&lib)))
}

/// Allows them, or not any more. (None: as if nobody had chosen.)
#[tauri::command(async)]
pub fn phone_shots(lib: State<Lib>, on: Option<bool>) -> Res<()> {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    if on != Some(true) {
        hide(&lib, true)?;
    }
    lib.set_meta(SHOTS, on.map(|on| if on { "1" } else { "0" }))?;
    hide(&lib, true)
}
