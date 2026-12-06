//! Serves pictures straight from WebView2's own file loader, which is much faster than handing each
//! file through Rust (the approach comes from Gazou).
//!
//! Only two kinds of folder are mapped: Hizou's media folder (media.hizou.example) and the library
//! folders you added (lib-3.hizou.example). A mapping only applies to pages loaded after it is
//! made, so the window starts on blank.html, and the page reloads after a library folder is added.
//! Any page in this webview could read those folders, so `allowed_navigation` keeps it on Hizou.

use crate::db::Lib;
use tauri::{Manager, WebviewWindow};

fn roots(lib: &Lib) -> Vec<(String, String)> {
    let mut out = vec![("media.hizou.example".to_string(), lib.dir.join("media").to_string_lossy().into_owned())];
    let db = lib.db();
    if let Ok(mut st) = db.prepare("select id,path from roots") {
        if let Ok(rows) = st.query_map([], |r| Ok((format!("lib-{}.hizou.example", r.get::<_, i64>(0)?), r.get::<_, String>(1)?))) {
            out.extend(rows.flatten().filter(|(_, p)| std::path::Path::new(p).is_dir()));
        }
    }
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
