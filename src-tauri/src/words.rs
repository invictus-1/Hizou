//! What Hizou says, in the language of whoever reads it. The English text is the key; a missing translation stays
//! English. src/lang has the rest, and tests/words.mjs finds every text and checks them all.
//!
//! Almost everything is said by the page (src/words.ts). This is for what Windows shows for Hizou, for the player's
//! controls, and for the setup, which uses this file too. Rust's own answers stay English until the page shows them.
//!
//! In a key, `{name}` is a place to fill, and what follows `||` is a hint for translators that nobody sees.

#![allow(dead_code)]

use std::collections::HashMap;
use std::fmt::Display;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering::SeqCst};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    De,
    Es,
    Ru,
    Zh,
    Ja,
    Ko,
}

/// What was chosen, in Hizou's data folder. It has to be there before the library is open.
pub const FILE: &str = "language.txt";
/// Neither chosen nor looked up yet.
const UNSET: u8 = u8::MAX;
static NOW: AtomicU8 = AtomicU8::new(UNSET);

impl Lang {
    pub const ALL: [Self; 7] = [Self::En, Self::De, Self::Es, Self::Ru, Self::Zh, Self::Ja, Self::Ko];

    pub fn tag(self) -> &'static str {
        ["en", "de", "es", "ru", "zh", "ja", "ko"][self as usize]
    }

    /// `de`, `de-AT` or `zh_Hans_CN`. None if Hizou doesn't speak it.
    pub fn from_tag(tag: &str) -> Option<Self> {
        let first = tag.trim().split(['-', '_', '.']).next().unwrap_or("");
        Self::ALL.into_iter().find(|l| l.tag().eq_ignore_ascii_case(first))
    }

    /// The lower ten bits of Windows' number are the language, the others where it's spoken.
    fn from_id(id: u16) -> Self {
        match id & 0x3ff {
            0x07 => Self::De,
            0x0a => Self::Es,
            0x19 => Self::Ru,
            0x04 => Self::Zh,
            0x11 => Self::Ja,
            0x12 => Self::Ko,
            _ => Self::En,
        }
    }

    /// The language Windows itself is shown in. Tests say which one that is, so they don't depend on the PC.
    fn of_the_system() -> Self {
        if let Some(l) = std::env::var("HIZOU_LANG").ok().filter(|_| std::env::var_os("HIZOU_DATA").is_some() || std::env::var_os("HIZOU_TEST_INSTALL").is_some()) {
            return Self::from_tag(&l).unwrap_or(Self::En);
        }
        #[cfg(all(windows, not(test)))]
        {
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn GetUserDefaultUILanguage() -> u16;
            }
            return Self::from_id(unsafe { GetUserDefaultUILanguage() });
        }
        #[allow(unreachable_code)]
        Self::En
    }

    fn file(self) -> &'static str {
        match self {
            // (Its two forms for counting.)
            Self::En => include_str!("../../src/lang/en.json"),
            Self::De => include_str!("../../src/lang/de.json"),
            Self::Es => include_str!("../../src/lang/es.json"),
            Self::Ru => include_str!("../../src/lang/ru.json"),
            Self::Zh => include_str!("../../src/lang/zh.json"),
            Self::Ja => include_str!("../../src/lang/ja.json"),
            Self::Ko => include_str!("../../src/lang/ko.json"),
        }
    }

    /// Which form a number takes: Russian has three, Chinese, Japanese and Korean one.
    fn form(self, n: i64) -> usize {
        match self {
            Self::Zh | Self::Ja | Self::Ko => 0,
            Self::Ru if n % 10 == 1 && n % 100 != 11 => 0,
            Self::Ru if (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100)) => 1,
            Self::Ru => 2,
            _ => (n != 1) as usize,
        }
    }

    /// The font Windows writes it in, for what the page doesn't draw.
    pub fn font(self) -> &'static str {
        match self {
            Self::Zh => "Microsoft YaHei UI",
            Self::Ja => "Yu Gothic UI Semibold",
            Self::Ko => "Malgun Gothic",
            _ => "Segoe UI Semibold",
        }
    }
}

type Table = HashMap<String, serde_json::Value>;

fn table(l: Lang) -> &'static Table {
    static ALL: [OnceLock<Table>; 7] = [const { OnceLock::new() }; 7];
    ALL[l as usize].get_or_init(|| serde_json::from_str(l.file()).unwrap_or_default())
}

/// The language Hizou speaks.
pub fn now() -> Lang {
    let n = NOW.load(SeqCst);
    Lang::ALL.get(n as usize).copied().unwrap_or_else(Lang::of_the_system)
}

/// What was chosen in this data folder. None is the same as Windows, and so is a damaged or unknown one.
pub fn chosen(dir: &Path) -> Option<Lang> {
    std::fs::read_to_string(dir.join(FILE)).ok().filter(|s| s.trim().len() == 2).and_then(|s| Lang::from_tag(&s))
}

/// Settles the language. `system` is the phone's, which only the page knows; Windows is asked here.
pub fn start(dir: &Path, system: Option<&str>) -> Lang {
    let l = chosen(dir).unwrap_or_else(|| system.map_or_else(Lang::of_the_system, |s| Lang::from_tag(s).unwrap_or(Lang::En)));
    NOW.store(l as u8, SeqCst);
    l
}

/// Everything the page needs to say it.
pub fn all(l: Lang) -> serde_json::Value {
    // (The page has the English ones itself.)
    if l == Lang::En { serde_json::json!({}) } else { serde_json::json!(table(l)) }
}

fn put(text: &str, places: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    // In one go, so a name with braces in it isn't filled in again.
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let place = rest.find('}').and_then(|end| places.iter().find(|(n, _)| *n == &rest[1..end]).map(|p| (end, p.1)));
        match place {
            Some((end, value)) => {
                out.push_str(&value.to_string());
                rest = &rest[end + 1..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn text(l: Lang, key: &str) -> String {
    table(l).get(key).and_then(|v| v.as_str()).unwrap_or_else(|| key.split("||").next().unwrap_or(key)).to_string()
}

/// A text in the chosen language.
pub fn tr(key: &str) -> String {
    text(now(), key)
}

/// The same with its places filled.
pub fn fill(key: &str, places: &[(&str, &dyn Display)]) -> String {
    put(&text(now(), key), places)
}

/// The same for `n` things. The key is the English for many.
pub fn count(key: &str, n: i64) -> String {
    count_in(now(), key, n)
}

fn count_in(l: Lang, key: &str, n: i64) -> String {
    // Where the number isn't shown, only one or several matters (shows in src/words.ts).
    let form = if key.contains("{n}") || key.ends_with("||under a big number") || n == 1 { l.form(n) } else { usize::MAX };
    let form = table(l).get(key).and_then(|v| v.as_array()).and_then(|a| a.get(form).or(a.last())).and_then(|v| v.as_str());
    put(form.unwrap_or_else(|| key.split("||").next().unwrap_or(key)), &[("n", &n)])
}

/// Says one of Hizou's own English answers in the chosen language: finds the text it was made from. Several
/// sentences may stand one after the other.
pub fn said(answer: &str) -> String {
    let l = now();
    if l == Lang::En {
        return answer.into();
    }
    if let Some(t) = table(l).get(answer).and_then(|v| v.as_str()) {
        return t.into();
    }
    let mut best: Option<(usize, &str, Vec<(String, String)>)> = None;
    for (key, _) in table(l).iter().filter(|(k, v)| k.contains('{') && !k.contains("||") && v.is_string()) {
        let own = key.len();
        if best.as_ref().is_none_or(|b| b.0 < own) {
            if let Some(found) = matched(key, answer) {
                best = Some((own, key, found));
            }
        }
    }
    let Some((_, key, found)) = best else { return answer.into() };
    let found: Vec<_> = found.into_iter().map(|(n, v)| (n, if v.ends_with('.') { said(&v) } else { v })).collect();
    put(&text(l, key), &found.iter().map(|(n, v)| (n.as_str(), v as &dyn Display)).collect::<Vec<_>>())
}

/// What stands in the places, if `answer` was made from `key`.
fn matched(key: &str, answer: &str) -> Option<Vec<(String, String)>> {
    let mut parts = key.split('{');
    let mut rest = answer.strip_prefix(parts.next()?)?;
    let mut found = Vec::new();
    let mut parts = parts.peekable();
    while let Some(p) = parts.next() {
        let (name, after) = p.split_once('}')?;
        let end = if parts.peek().is_none() { rest.strip_suffix(after)?.len() } else { rest.find(after)? };
        found.push((name.to_string(), rest[..end].to_string()));
        rest = &rest[end + after.len()..];
    }
    // Five letters of its own at least, or "{1}: {e}" would be everything.
    (rest.is_empty() && key.len() > 12).then_some(found)
}

/// Marks a text that is translated later, where it's shown.
pub const fn key(text: &str) -> &str {
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_are_found_by_what_windows_and_android_call_them() {
        for (tag, l) in [("de-AT", Some(Lang::De)), ("zh-TW", Some(Lang::Zh)), ("zh_Hans_CN", Some(Lang::Zh)), ("es-419", Some(Lang::Es)), ("JA", Some(Lang::Ja)), ("ko-KR", Some(Lang::Ko)), ("ru", Some(Lang::Ru)), ("en-GB", Some(Lang::En)), ("pt-BR", None), ("", None), ("den", None)] {
            assert_eq!(Lang::from_tag(tag), l, "{tag}");
        }
        for (id, l) in [(0x0407, Lang::De), (0x0c07, Lang::De), (0x080a, Lang::Es), (0x0419, Lang::Ru), (0x0404, Lang::Zh), (0x0804, Lang::Zh), (0x0411, Lang::Ja), (0x0412, Lang::Ko), (0x0416, Lang::En), (0x0409, Lang::En)] {
            assert_eq!(Lang::from_id(id), l, "{id:x}");
        }
    }

    #[test]
    fn a_choice_is_kept_and_a_damaged_one_is_none() {
        let dir = std::env::temp_dir().join(format!("hizou-words-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(chosen(&dir), None);
        for (text, l) in [("ja", Some(Lang::Ja)), ("de\n", Some(Lang::De)), ("xx", None), ("", None), ("germany", None), ("\u{0}\u{0}", None)] {
            std::fs::write(dir.join(FILE), text).unwrap();
            assert_eq!(chosen(&dir), l, "{text:?}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn every_language_has_the_same_texts() {
        let of = |l| {
            let mut k: Vec<_> = table(l).keys().cloned().collect();
            k.sort();
            k
        };
        let german = of(Lang::De);
        assert!(german.len() > 1000);
        for l in Lang::ALL.into_iter().skip(2) {
            assert_eq!(of(l), german, "{}", l.tag());
        }
    }

    #[test]
    fn numbers_take_the_form_the_language_has_for_them() {
        for (n, f) in [(1, 0), (21, 0), (11, 2), (2, 1), (24, 1), (12, 2), (5, 2), (0, 2), (111, 2)] {
            assert_eq!(Lang::Ru.form(n), f, "{n}");
        }
        assert_eq!((Lang::De.form(1), Lang::De.form(0), Lang::Ja.form(7)), (0, 1, 0));
    }

    #[test]
    fn russian_calls_21_things_they_where_no_number_is_shown() {
        let hidden = "They may disappear there too.";
        let forms: Vec<_> = table(Lang::Ru)[hidden].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        assert_ne!(forms[0], forms[2]);
        for (n, f) in [(1, 0), (2, 2), (5, 2), (21, 2)] {
            assert_eq!(count_in(Lang::Ru, hidden, n), forms[f], "{n}");
        }
        let shown = [1, 2, 5, 21].map(|n| count_in(Lang::Ru, "{n} files", n));
        assert_eq!(shown, ["1 файл", "2 файла", "5 файлов", "21 файл"]);
    }

    #[test]
    fn places_are_filled_once_and_found_again() {
        assert_eq!(put("{a} and {b}, {c}", &[("a", &"{b}"), ("b", &2)]), "{b} and 2, {c}");
        assert_eq!(matched("Couldn't read {1}: {e}", "Couldn't read D:\\a: b.mp4: gone"), Some(vec![("1".into(), "D:\\a".into()), ("e".into(), "b.mp4: gone".into())]));
        assert_eq!(matched("Couldn't read {1}: {e}", "Couldn't write D:\\a: gone"), None);
        assert_eq!(matched("{1}: {e}", "a: b"), None);
    }
}
