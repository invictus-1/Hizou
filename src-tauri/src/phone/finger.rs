//! Opening Hizou with a fingerprint (Finger.kt). The password lies here encrypted with a key from the
//! phone's own key store, which only works right after a finger the phone knows. It comes back to
//! this side only, never to the page, and then it's checked like a typed one.

use crate::db::Lib;
use crate::gate;
use crate::library::Res;
use serde_json::{json, Value};
use std::path::PathBuf;
use tauri::{AppHandle, Manager, State};

/// It has to be readable before the library is.
fn file(lib: &Lib) -> PathBuf {
    lib.dir.join("finger.txt")
}

/// After another password, or none.
pub fn forget(lib: &Lib) {
    let _ = std::fs::remove_file(file(lib));
    super::tell("fingerDrop", json!({}));
}

/// What Kotlin gave, or why there's nothing. Empty: whoever it was didn't want to.
fn answer(v: Value) -> Res<String> {
    match (v["secret"].as_str(), v["why"].as_str().unwrap_or("broken")) {
        (Some(s), _) => Ok(s.into()),
        (_, "broken") => Err("Your phone's fingerprint reader didn't work just now. Your password always does.".into()),
        (_, why) => Err(why.into()),
    }
}

/// Is it on, and can this phone do it? Asked in front of shut gates too.
#[tauri::command(async)]
pub fn finger(lib: State<Lib>) -> Value {
    let can = super::ask("fingerCan", json!({})).ok().and_then(|v| v["can"].as_str().map(String::from)).unwrap_or_else(|| "none".into());
    json!({ "on": can.is_empty() && file(&lib).is_file(), "can": can })
}

#[tauri::command(async)]
pub fn finger_set(lib: State<Lib>, password: String) -> Res<()> {
    gate::check(&lib, &password)?;
    let _ = std::fs::remove_file(file(&lib));
    let kept = answer(super::ask("fingerKeep", json!({ "text": password }))?)?;
    let part = file(&lib).with_extension("part");
    std::fs::write(&part, kept).and_then(|_| std::fs::rename(&part, file(&lib))).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn finger_off(lib: State<Lib>) {
    forget(&lib);
}

#[tauri::command(async)]
pub fn finger_enter(app: AppHandle) -> Res<()> {
    let lib = app.state::<Lib>();
    let kept = std::fs::read_to_string(file(&lib)).map_err(|e| e.to_string())?;
    let secret = match answer(super::ask("fingerOpen", json!({ "text": kept }))?) {
        Err(why) if why == "gone" => {
            forget(&lib);
            return Err("The fingerprints on this phone have changed. Type your password, then turn the fingerprint on again in the settings.".into());
        }
        other => other?,
    };
    gate::gate_enter(app.clone(), app.state(), secret).map_err(|e| {
        if e == gate::WRONG {
            forget(&lib);
            return "Hizou has another password by now. Type that one, then turn the fingerprint on again in the settings.".into();
        }
        e
    })
}
