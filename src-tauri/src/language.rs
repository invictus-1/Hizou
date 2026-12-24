//! The language Hizou speaks: what the page asks for when it starts, and what was chosen in the settings.

use crate::db::Lib;
use crate::{vault, words};
use serde_json::{json, Value};
use tauri::State;

/// The page's texts. The first thing it asks for, also with the gate shut. `system` is the phone's language.
#[tauri::command(async)]
pub fn words(lib: State<Lib>, system: Option<String>) -> Value {
    let l = words::start(&lib.dir, system.filter(|_| cfg!(mobile)).as_deref());
    json!({ "lang": l.tag(), "words": words::all(l), "chosen": words::chosen(&lib.dir).map(|l| l.tag()) })
}

/// Remembers another language. The page starts again and asks for its texts.
#[tauri::command(async)]
pub fn set_language(lib: State<Lib>, lang: String) -> Result<(), String> {
    let at = lib.dir.join(words::FILE);
    match words::Lang::from_tag(&lang) {
        Some(l) => vault::write_whole(&at, l.tag().as_bytes()).map_err(|e| format!("Couldn't write {}: {e}", at.display())),
        // The same as Windows.
        None => std::fs::remove_file(&at).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }).map_err(|e| format!("Couldn't delete {}: {e}", at.display())),
    }
}
