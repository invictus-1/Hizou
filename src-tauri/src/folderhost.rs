//! Serves pictures straight from WebView2's own file loader, which is much faster than handing each
//! file through Rust (the approach comes from Gazou).
//!
//! Only two kinds of folder are mapped: Hizou's media folder (media.hizou.example) and the library
//! folders you added (lib-3.hizou.example). A mapping only applies to pages loaded after it is
//! made, so the window starts on blank.html, and the page reloads after a library folder is added.
//! Any page in this webview could read those folders, so `allowed_navigation` keeps it on Hizou.

use crate::db::Lib;
use std::collections::HashSet;
use std::path::Path;
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};
use tauri::{Manager, WebviewWindow};

/// Library folders that were mapped, or that the page was told about.
static MAPPED: Mutex<Option<HashSet<i64>>> = Mutex::new(None);

fn library(lib: &Lib) -> Vec<(i64, String)> {
    let db = lib.db();
    let all = db.prepare(&format!("select id,path from roots where (videos or images) and not {}", crate::db::safe_root("roots"))).and_then(|mut st| st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect());
    all.unwrap_or_default()
}

/// The folders that are there. A network drive that's off can take half a minute to say so, and Hizou
/// doesn't wait for that.
fn there(all: Vec<(i64, String)>) -> Vec<(i64, String)> {
    let (send, answers) = mpsc::channel();
    for (id, path) in all {
        let send = send.clone();
        std::thread::spawn(move || send.send(Path::new(&path).is_dir().then_some((id, path))));
    }
    drop(send);
    let until = Instant::now() + Duration::from_millis(1500);
    std::iter::from_fn(|| answers.recv_timeout(until.saturating_duration_since(Instant::now())).ok()).flatten().collect()
}

/// Is there a library folder here now that wasn't when the page loaded? Says so once for each.
pub fn missed(lib: &Lib, offline: &[String]) -> bool {
    // With a vault every picture comes from secure.rs instead.
    if lib.sealed.load(std::sync::atomic::Ordering::SeqCst) {
        return false;
    }
    let mut mapped = MAPPED.lock().unwrap_or_else(|e| e.into_inner());
    let mapped = mapped.get_or_insert_default();
    library(lib).into_iter().filter(|(id, p)| !offline.contains(p) && mapped.insert(*id)).count() > 0
}

fn roots(lib: &Lib) -> Vec<(String, String)> {
    let mut out = vec![("media.hizou.example".to_string(), lib.dir.join("media").to_string_lossy().into_owned())];
    let here = there(library(lib));
    *MAPPED.lock().unwrap_or_else(|e| e.into_inner()) = Some(here.iter().map(|r| r.0).collect());
    out.extend(here.into_iter().map(|(id, p)| (format!("lib-{id}.hizou.example"), p)));
    out
}

/// Maps the folders, then loads (or reloads) the app.
pub fn start(win: &WebviewWindow) {
    let url = if tauri::is_dev() { "http://localhost:1430/" } else { "http://tauri.localhost/" };
    let folders = roots(&win.state::<Lib>());
    let _ = win.with_webview(move |w| unsafe {
        use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2_3, COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW};
        use windows_core::{Interface, HSTRING};
        let Ok(core) = w.controller().CoreWebView2() else { return };
        if let Ok(c3) = core.cast::<ICoreWebView2_3>() {
            for (host, path) in folders {
                let _ = c3.SetVirtualHostNameToFolderMapping(&HSTRING::from(host), &HSTRING::from(path), COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW);
            }
        }
        let _ = core.Navigate(&HSTRING::from(url));
    });
}

/// Whatever WebView2 still has of the pictures it showed, from before they were encrypted.
pub fn forget_pictures(win: &WebviewWindow) {
    let _ = win.with_webview(|w| unsafe {
        use webview2_com::ClearBrowsingDataCompletedHandler;
        use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2Profile2, ICoreWebView2_13, COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE, COREWEBVIEW2_BROWSING_DATA_KINDS_GENERAL_AUTOFILL};
        use windows_core::Interface;
        let profile = w.controller().CoreWebView2().and_then(|c| c.cast::<ICoreWebView2_13>()).and_then(|c| c.Profile()).and_then(|p| p.cast::<ICoreWebView2Profile2>());
        if let Ok(p) = profile {
            let _ = p.ClearBrowsingData(COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE | COREWEBVIEW2_BROWSING_DATA_KINDS_GENERAL_AUTOFILL, &ClearBrowsingDataCompletedHandler::create(Box::new(|_| Ok(()))));
        }
    });
}

/// The only pages the webview may show: Hizou itself.
pub fn allowed_navigation(url: &tauri::Url) -> bool {
    match url.scheme() {
        "about" => url.path() == "blank",
        "http" | "https" => {
            let host = url.host_str().unwrap_or("");
            host == "tauri.localhost" || (tauri::is_dev() && host == "localhost")
        }
        "tauri" => true,
        _ => false,
    }
}
