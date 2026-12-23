//! Taking files elsewhere: dragging them into other apps, copying, moving and deleting them.
//!
//! These are the only places Hizou touches anyone's files. Windows itself does the work, so a
//! deleted file is in the Recycle Bin and a big move shows the usual progress window. A deleted
//! file keeps its history here, and gets it back if it's restored.

use crate::db::{self, err, Lib, IMAGE, VIDEO};
use crate::library::{file_path, on_disk, reach, Res, SEALED};
use rusqlite::params;
use serde::Serialize;
use std::collections::HashSet;
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{State, WebviewWindow};
use windows_sys::core::{GUID, PCWSTR};
use windows_sys::Win32::Foundation::{GlobalFree, HWND};
use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::System::Ole::{CF_DIB, CF_HDROP, DROPEFFECT_COPY};
use windows_sys::Win32::UI::Shell::*;

/// Windows is moving or deleting files for Hizou. Closing now would cut that off half-way.
pub static WORKING: AtomicBool = AtomicBool::new(false);
pub const WAIT: &str = "Windows is still moving or deleting files. Close Hizou when that's done.";

/// Not while folders are being looked through: a scan never sees a half-done move.
fn turn(lib: &Lib) -> Res<std::sync::MutexGuard<'_, ()>> {
    match lib.files.try_lock() {
        Ok(g) => Ok(g),
        Err(std::sync::TryLockError::Poisoned(e)) => Ok(e.into_inner()),
        Err(_) => Err("Hizou is looking through your folders. Try again in a moment.".into()),
    }
}

fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain([0]).collect()
}

fn there(lib: &Lib, files: &[i64]) -> Res<Vec<PathBuf>> {
    let all: Vec<PathBuf> = files.iter().map(|f| on_disk(lib, *f)).collect::<Res<Vec<_>>>()?.into_iter().filter(|p| p.is_file()).collect();
    if all.is_empty() { Err("These files aren't on disk any more.".into()) } else { Ok(all) }
}

/* ---------- out to other apps ---------- */

/// A COM object. For files it's the same one Explorer hands over when you drag them.
struct Data(*mut c_void);

impl Data {
    fn of(paths: &[PathBuf]) -> Res<Data> {
        const IDATAOBJECT: GUID = GUID::from_u128(0x0000010e_0000_0000_c000_000000000046);
        type Bind = unsafe extern "system" fn(*mut c_void, *mut c_void, *const GUID, *const GUID, *mut *mut c_void) -> i32;
        let ids: Vec<_> = paths.iter().map(|p| unsafe { ILCreateFromPathW(wide(p).as_ptr()) }).filter(|i| !i.is_null()).collect();
        let (mut array, mut out) = (null_mut(), null_mut());
        unsafe {
            if SHCreateShellItemArrayFromIDLists(ids.len() as u32, ids.as_ptr() as *const *const _, &mut array) >= 0 && !array.is_null() {
                let array = Data(array as _);
                // IShellItemArray::BindToHandler is its first method, after IUnknown's three.
                let bind = *(*(array.0 as *const *const Bind)).add(3);
                bind(array.0, null_mut(), &BHID_DataObject, &IDATAOBJECT, &mut out);
            }
        }
        ids.iter().for_each(|i| unsafe { ILFree(*i) });
        if out.is_null() { Err("Windows couldn't pick these files up.".into()) } else { Ok(Data(out)) }
    }
}

impl Drop for Data {
    fn drop(&mut self) {
        // IUnknown::Release is third in every COM object's table.
        unsafe {
            let table = *(self.0 as *const *const unsafe extern "system" fn(*mut c_void) -> u32);
            (*table.add(2))(self.0);
        }
    }
}

/// Carries files to wherever the mouse lets go. Only ever as a copy.
#[tauri::command]
pub fn drag_out(window: WebviewWindow, lib: State<Lib>, files: Vec<i64>) -> Res<()> {
    crate::library::may_see(&lib, &files)?;
    let data = Data::of(&there(&lib, &files)?)?;
    let mut done = 0;
    let hwnd = window.hwnd().map_err(|e| e.to_string())?.0 as HWND;
    unsafe { SHDoDragDrop(hwnd, data.0 as _, null_mut(), DROPEFFECT_COPY, &mut done) };
    Ok(())
}

/// Replaces what's on the clipboard. It stays there after Hizou closes.
fn to_clipboard(window: &WebviewWindow, what: &[(u32, &[u8])]) -> Res<()> {
    let hwnd = window.hwnd().map_err(|e| e.to_string())?.0 as HWND;
    unsafe {
        // Clipboard watchers hold it for a moment now and then.
        if !(0..10).any(|n| { std::thread::sleep(std::time::Duration::from_millis(n * 10)); OpenClipboard(hwnd) != 0 }) {
            return Err("Another app is using the clipboard. Try again.".into());
        }
        EmptyClipboard();
        for (kind, bytes) in what {
            let mem = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
            let to = GlobalLock(mem) as *mut u8;
            if !to.is_null() {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
                GlobalUnlock(mem);
                if SetClipboardData(*kind, mem).is_null() {
                    GlobalFree(mem);
                }
            }
        }
        CloseClipboard();
    }
    Ok(())
}

/// What Windows reads as: don't put this in the clipboard history, and don't send it to other PCs.
const UNKEPT: [&str; 3] = ["ExcludeClipboardContentFromMonitorProcessing", "CanIncludeInClipboardHistory", "CanUploadToCloudClipboard"];
const NO: [u8; 4] = 0u32.to_le_bytes();

/// Nobody who encrypts or hides their pictures expects a copy to stay in Windows. Not knowing counts as yes.
fn secret(lib: &Lib, file: i64) -> bool {
    lib.keys().is_some() || lib.db().query_row("select r.private from files f join folders d on d.id=f.folder_id join roots r on r.id=d.root_id where f.id=?1", [file], |r| r.get(0)).unwrap_or(true)
}

/// For a recovery key.
#[tauri::command]
pub fn copy_secret(window: WebviewWindow, text: String) -> Res<()> {
    const CF_UNICODETEXT: u32 = 13;
    let text: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    let mut what: Vec<(u32, &[u8])> = vec![(CF_UNICODETEXT, &text)];
    what.extend(UNKEPT.map(|n| (format(n), &NO[..])));
    to_clipboard(&window, &what)
}

fn format(name: &str) -> u32 {
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    unsafe { RegisterClipboardFormatW(name.as_ptr()) }
}

/// Copies files, to paste into a chat, a website or a folder.
#[tauri::command(async)]
pub fn copy_files(window: WebviewWindow, lib: State<Lib>, files: Vec<i64>) -> Res<usize> {
    crate::library::may_see(&lib, &files)?;
    let paths = there(&lib, &files)?;
    // DROPFILES: where the names start, a point nobody uses, and that the names are UTF-16.
    let mut drop: Vec<u8> = [20u32, 0, 0, 0, 1].iter().flat_map(|n| n.to_le_bytes()).collect();
    drop.extend(list(&paths).iter().flat_map(|c| c.to_le_bytes()));
    to_clipboard(&window, &[(CF_HDROP as u32, &drop), (format("Preferred DropEffect"), &DROPEFFECT_COPY.to_le_bytes())])?;
    Ok(paths.len())
}

/// Copies what's in a picture, for paint programs that don't take files.
#[tauri::command(async)]
pub fn copy_picture(window: WebviewWindow, lib: State<Lib>, file: i64) -> Res<()> {
    crate::library::may_see(&lib, &[file])?;
    let img = match reach(&lib, file)? {
        (_, Some(_)) => crate::secure::open(&lib, file)?.all().ok().and_then(|b| crate::media::load_bytes(&b).ok()),
        _ => {
            let path = there(&lib, &[file])?.remove(0);
            crate::media::load(&path).ok().or_else(|| crate::media::frame(&crate::media::tool("ffmpeg")?, &path, 0.0, 16384))
        }
    };
    let img = img.ok_or("Hizou can't read this picture.")?.to_rgba8();
    let (w, h) = img.dimensions();
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| e.to_string())?;
    // A device independent bitmap: header, then rows from the bottom up, on white where it's see-through.
    let mut dib: Vec<u8> = Vec::with_capacity(40 + w as usize * h as usize * 4);
    dib.extend(40u32.to_le_bytes());
    dib.extend((w as i32).to_le_bytes());
    dib.extend((h as i32).to_le_bytes());
    dib.extend([1, 0, 32, 0]);
    dib.extend([0; 24]);
    for row in img.rows().rev() {
        for p in row {
            let on = |c: u8| ((c as u32 * p[3] as u32 + 255 * (255 - p[3] as u32)) / 255) as u8;
            dib.extend([on(p[2]), on(p[1]), on(p[0]), 255]);
        }
    }
    let mut what: Vec<(u32, &[u8])> = vec![(format("PNG"), &png), (CF_DIB as u32, &dib)];
    if secret(&lib, file) {
        what.extend(UNKEPT.map(|n| (format(n), &NO[..])));
    }
    to_clipboard(&window, &what)
}

/* ---------- deleting and moving ---------- */

fn list(paths: &[PathBuf]) -> Vec<u16> {
    paths.iter().flat_map(|p| wide(p)).chain([0]).collect()
}

/// Windows can't do this with longer paths, and one of them would stop all the others.
fn fits(p: &Path) -> bool {
    wide(p).len() <= 260
}

fn shell(owner: isize, what: u32, from: &[PathBuf], to: Option<&[PathBuf]>, flags: u32) {
    if from.is_empty() {
        return;
    }
    let (from, to) = (list(from), to.map(list));
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.hwnd = owner as HWND;
    op.wFunc = what;
    op.pFrom = from.as_ptr();
    op.pTo = to.as_ref().map_or(null() as PCWSTR, |t| t.as_ptr());
    op.fFlags = flags as u16;
    // What happened is read from the disk afterwards: that's right even after a cancel half-way.
    WORKING.store(true, Ordering::SeqCst);
    unsafe { SHFileOperationW(&mut op) };
    WORKING.store(false, Ordering::SeqCst);
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Done {
    pub done: usize,
    pub failed: usize,
}

/// Into the Recycle Bin. Windows still asks if there's none and it would be for good.
pub fn to_bin(owner: isize, paths: &[PathBuf]) {
    shell(owner, FO_DELETE, &paths.iter().filter(|p| fits(p)).cloned().collect::<Vec<_>>(), None, FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING);
}

const LOOK_AGAIN: &str = "The original isn't where it was. Its drive may not be connected, or it was moved. Scan again first.";

/// Does the library say there's an ordinary file besides the encrypted copy?
fn has_original(lib: &Lib, file: i64) -> Res<bool> {
    lib.db().query_row("select original from files where id=?1", [file], |r| r.get(0)).map_err(err)
}

/// An encrypted copy goes to the vault's own bin (secure.rs), which keeps it for a month.
pub fn delete(lib: &Lib, owner: isize, files: &[i64]) -> Res<Done> {
    let _turn = turn(lib)?;
    lib.expires_before(); // keeps an eye on the clock
    let (mut paths, mut vault): (Vec<(i64, PathBuf)>, Vec<i64>) = Default::default();
    let mut unsure = 0;
    for f in files {
        match reach(lib, *f) {
            // The original should be there and isn't: its drive is out, or it was moved. It would come back.
            Ok((_, Some(_))) if has_original(lib, *f)? && !crate::library::emptied(lib, *f) => unsure += 1,
            Ok((_, Some(_))) => vault.push(*f),
            Ok((p, None)) if p.is_file() => paths.push((*f, p)),
            _ => {}
        }
    }
    if paths.is_empty() && vault.is_empty() {
        return Err(if unsure > 0 { LOOK_AGAIN } else { "These files aren't on disk any more." }.into());
    }
    to_bin(owner, &paths.iter().map(|p| p.1.clone()).collect::<Vec<_>>());
    let all = paths.len() + vault.len() + unsure;
    let gone: Vec<i64> = paths.iter().filter(|p| !p.1.exists()).map(|p| p.0).chain(vault).collect();
    let mut db = lib.db();
    let tx = db.transaction().map_err(err)?;
    for id in &gone {
        crate::secure::retire(&tx, *id, false)?;
        tx.execute("update files set missing=1 where id=?1", [id]).map_err(err)?;
    }
    crate::scan::use_copies(&tx, &[])?;
    tx.commit().map_err(err)?;
    drop(db);
    crate::safe::keep(lib);
    Ok(Done { done: gone.len(), failed: all - gone.len() })
}

/// "art.png", or "art (2).png" if that name is taken on disk, in the library or by this move.
fn free_name(lib: &Lib, dir: &str, name: &str, taken: &HashSet<String>) -> Res<String> {
    let (stem, ext) = name.rsplit_once('.').map_or((name, String::new()), |(s, e)| (s, format!(".{e}")));
    let db = lib.db();
    for n in 1..10_000 {
        let try_ = if n == 1 { name.to_string() } else { format!("{stem} ({n}){ext}") };
        let path = Path::new(dir).join(&try_);
        let known: bool = db.query_row("select exists(select 1 from files f join folders d on d.id=f.folder_id where d.path=?1 collate nocase and f.name=?2 collate nocase)", [dir, &try_], |r| r.get(0)).map_err(err)?;
        if !known && !path.exists() && !taken.contains(&try_.to_lowercase()) {
            return Ok(try_);
        }
    }
    Err("There are too many files with that name.".into())
}

fn move_to(lib: &Lib, owner: isize, files: &[i64], to: &str) -> Res<Done> {
    let to = if to.len() > 3 { to.trim_end_matches('\\') } else { to };
    if !Path::new(to).is_absolute() || !Path::new(to).is_dir() {
        return Err("That folder can't be opened.".into());
    }
    lib.expires_before(); // keeps an eye on the clock
    let _turn = turn(lib)?;
    let root = {
        let db = lib.db();
        let mut st = db.prepare("select id,path,videos,images from roots where videos or images").map_err(err)?;
        let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?, r.get::<_, bool>(3)?))).map_err(err)?;
        let found = rows.flatten().find(|r| db::within(to, &r.1));
        found
    };
    let mut todo: Vec<(i64, PathBuf, PathBuf)> = Vec::new();
    let mut taken = HashSet::new();
    for f in files {
        if reach(lib, *f).is_ok_and(|r| r.1.is_some()) {
            return Err(SEALED.into());
        }
        let Ok((_, from)) = file_path(lib, *f) else { continue };
        let (Some(dir), Some(name)) = (from.parent(), from.file_name()) else { continue };
        if !from.is_file() || dir.to_string_lossy().trim_end_matches('\\').eq_ignore_ascii_case(to.trim_end_matches('\\')) {
            continue;
        }
        let name = free_name(lib, to, &name.to_string_lossy(), &taken)?;
        taken.insert(name.to_lowercase());
        todo.push((*f, from, Path::new(to).join(name)));
    }
    if todo.is_empty() {
        return Err("They're in that folder already.".into());
    }
    let (from, target): (Vec<_>, Vec<_>) = todo.iter().filter(|t| fits(&t.1) && fits(&t.2)).map(|t| (t.1.clone(), t.2.clone())).unzip();
    shell(owner, FO_MOVE, &from, Some(&target), FOF_MULTIDESTFILES | FOF_ALLOWUNDO);
    let mut done = 0;
    let mut db = lib.db();
    let tx = db.transaction().map_err(err)?;
    for (id, from, target) in &todo {
        if from.exists() || !target.is_file() {
            continue;
        }
        done += 1;
        let kind: i64 = tx.query_row("select i.kind from files f join items i on i.id=f.item_id where f.id=?1", [id], |r| r.get(0)).map_err(err)?;
        match &root {
            Some((root, path, videos, images)) if (kind == VIDEO && *videos) || (kind == IMAGE && *images) => {
                let folder = db::ensure_folder(&tx, *root, path, to).map_err(err)?;
                tx.execute("update files set folder_id=?2,name=?3 where id=?1", params![id, folder, target.file_name().unwrap_or_default().to_string_lossy()]).map_err(err)?;
            }
            // Out of the library. Its history stays, for when it comes back.
            _ => {
                crate::secure::retire(&tx, *id, false)?;
                tx.execute("update files set missing=1 where id=?1", [id]).map_err(err)?;
            }
        }
    }
    crate::scan::use_copies(&tx, &[])?;
    tx.commit().map_err(err)?;
    Ok(Done { done, failed: todo.len() - done })
}

#[tauri::command(async)]
pub fn delete_files(window: WebviewWindow, lib: State<Lib>, files: Vec<i64>) -> Res<Done> {
    crate::library::may_see(&lib, &files)?;
    crate::safe::at_rest(&lib, &files)?;
    delete(&lib, window.hwnd().map_err(|e| e.to_string())?.0 as isize, &files)
}

#[tauri::command(async)]
pub fn move_files(window: WebviewWindow, lib: State<Lib>, files: Vec<i64>, to: String) -> Res<Done> {
    crate::library::may_see(&lib, &files)?;
    crate::safe::at_rest(&lib, &files)?;
    move_to(&lib, window.hwnd().map_err(|e| e.to_string())?.0 as isize, &files, &to)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only which copies get the marks. The clipboard itself is whoever's at the PC.
    #[test]
    fn copies_of_hidden_pictures_are_secret() {
        let base = std::env::temp_dir().join(format!("hizou-secret-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let lib = Lib::open(&base.join("data")).unwrap();
        for (d, private) in [("open", 0), ("hidden", 1)] {
            std::fs::create_dir_all(base.join(d)).unwrap();
            std::fs::write(base.join(d).join(format!("{d}.png")), d).unwrap();
            lib.db().execute("insert into roots(path,private) values(?1,?2)", rusqlite::params![base.join(d).to_string_lossy(), private]).unwrap();
        }
        crate::scan::run(&lib, &|_, _, _| {}).unwrap();
        let id = |n: &str| lib.db().query_row("select id from files where name=?1", [n], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!((secret(&lib, id("open.png")), secret(&lib, id("hidden.png")), secret(&lib, 999)), (false, true, true));
        let (file, keys) = crate::vault::KeyFile::create("a good password", "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01").unwrap();
        crate::secure::encrypt_library(&lib, &file, std::sync::Arc::new(keys)).unwrap();
        assert!(secret(&lib, id("open.png")));
        drop(lib);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn moving_keeps_history_and_never_overwrites() {
        let base = std::env::temp_dir().join(format!("hizou-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let pics = base.join("pics");
        let out = base.join("out");
        for d in [pics.join("a"), pics.join("b"), out.clone()] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(pics.join(r"a\one.png"), b"first").unwrap();
        std::fs::write(pics.join(r"b\one.png"), b"second").unwrap();
        let lib = Lib::open(&base.join("data")).unwrap();
        lib.db().execute("insert into roots(path) values(?1)", [pics.to_string_lossy()]).unwrap();
        let scan = || crate::scan::run(&lib, &|_, _, _| {}).unwrap();
        scan();
        let id: i64 = lib.db().query_row("select f.id from files f join folders d on d.id=f.folder_id where d.name='a'", [], |r| r.get(0)).unwrap();
        // the name is taken in b, so it gets a new one
        assert_eq!(move_to(&lib, 0, &[id], &pics.join("b").to_string_lossy()).unwrap(), Done { done: 1, failed: 0 });
        assert_eq!(std::fs::read(pics.join(r"b\one.png")).unwrap(), b"second");
        assert_eq!(std::fs::read(pics.join(r"b\one (2).png")).unwrap(), b"first");
        assert_eq!(file_path(&lib, id).unwrap().1, pics.join(r"b\one (2).png"));
        assert_eq!(scan(), crate::scan::Summary::default());
        assert!(move_to(&lib, 0, &[id], &pics.join("b").to_string_lossy()).is_err());
        // out of the library and back by hand
        lib.set_meta("clock", Some(&(db::now() + 100 * db::DAY).to_string())).unwrap();
        move_to(&lib, 0, &[id], &out.to_string_lossy()).unwrap();
        assert!(lib.meta("clock_reset").is_some(), "it looks at the clock first");
        assert!(out.join("one (2).png").is_file());
        assert!(lib.db().query_row("select missing from files where id=?1", [id], |r| r.get::<_, bool>(0)).unwrap());
        std::fs::rename(out.join("one (2).png"), pics.join(r"a\one (2).png")).unwrap();
        assert_eq!(scan().moved, 1);
        // a name too long for Windows to delete doesn't keep the others from going
        let deep = pics.join("d".repeat(120)).join("e".repeat(120));
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("long.png"), b"long one").unwrap();
        std::fs::write(pics.join("short.png"), b"short one").unwrap();
        scan();
        let by = |n: &str| lib.db().query_row("select id from files where name=?1", [n], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(delete(&lib, 0, &[by("long.png"), by("short.png")]).unwrap(), Done { done: 1, failed: 1 });
        assert!(deep.join("long.png").exists() && !pics.join("short.png").exists());
        // into the Recycle Bin
        assert_eq!(delete(&lib, 0, &[id]).unwrap(), Done { done: 1, failed: 0 });
        assert!(!pics.join(r"a\one (2).png").exists());
        assert_eq!(scan(), crate::scan::Summary::default());
        drop(lib);
        let _ = std::fs::remove_dir_all(base);
    }
}
