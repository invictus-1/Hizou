//! Setup and removal share one policy at either privilege level.
use super::{desktop_link, library_dir, start_menu_link, test_dir, Packed, EXE, UNINSTALLER, WORLD};
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};

pub const FILES: &[&str] = &[
    EXE, "Hizou Rescue.exe", "libmpv-2.dll", "player/player.lua", "onnxruntime.dll", "DirectML.dll",
    "msvcp140.dll", "msvcp140_1.dll", "vcruntime140.dll", "vcruntime140_1.dll",
    "licenses/Hizou.txt", "licenses/Hizou additional terms.txt", "licenses/Third party.txt",
    "licenses/libraries.txt", "licenses/IBM Plex.txt", "licenses/onnxruntime.txt",
    "licenses/onnxruntime-third-party.txt", "licenses/DirectML.txt",
];

const CONTENTS: &[(&str, u64, &str)] = include!(concat!(env!("OUT_DIR"), "/inventory.rs"));

pub fn unchanged(dir: &Path, name: &str) -> bool {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let Some(&(_, len, digest)) = CONTENTS.iter().find(|t| t.0 == name) else { return false };
    let Ok(f) = File::options().read(true).share_mode(1).custom_flags(0x0020_0000).open(dir.join(name)) else { return false };
    if !f.metadata().is_ok_and(|m| ordinary(m.file_attributes(), false) && m.len() == len) { return false; }
    let mut data = Vec::new();
    f.take(len + 1).read_to_end(&mut data).is_ok() && data.len() as u64 == len && format!("{:x}", Sha256::digest(data)) == digest
}

pub fn manifest(files: &[Packed]) -> bool {
    files.len() == FILES.len() && FILES.iter().all(|&name| files.iter().filter(|f| {
        f.name == name && f.size > 0 && f.size < 1 << 31
            && f.sha256.len() == 64 && f.sha256.bytes().all(|b| b.is_ascii_hexdigit())
    }).count() == 1)
}

fn invalid() -> io::Error {
    io::Error::new(ErrorKind::InvalidInput, crate::words::tr("Check the installation and data folders for links or unexpected files."))
}

fn ordinary(attributes: u32, folder: bool) -> bool {
    attributes & 0x400 == 0 && (attributes & 0x10 != 0) == folder
}

pub fn plain(p: &Path) -> io::Result<()> {
    match fs::symlink_metadata(p) {
        Ok(m) if ordinary(m.file_attributes(), false) => Ok(()),
        Ok(_) => Err(invalid()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Open parents first. Deny rename and deletion until the caller has finished.
pub fn chain(dir: &Path, create: bool) -> io::Result<Vec<File>> {
    if !dir.is_absolute() || dir.components().any(|p| matches!(p, Component::ParentDir)) {
        return Err(invalid());
    }
    let mut held = Vec::new();
    for p in dir.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let open = || File::options().access_mode(0x80).share_mode(3).custom_flags(0x0220_0000).open(p);
        let f = match open() {
            Err(e) if e.kind() == ErrorKind::NotFound => {
                if !create { break; }
                fs::create_dir(p)?;
                open()?
            }
            r => r?,
        };
        if !ordinary(f.metadata()?.file_attributes(), true) { return Err(invalid()); }
        held.push(f);
    }
    Ok(held)
}

pub fn check(dir: &Path, install: bool) -> Result<Vec<File>, String> {
    inspect(dir, install).map_err(|e| crate::words::fill("Hizou stopped before changing anything. Check the folders and shortcuts. {e}", &[("e", &e)]))
}

fn inspect(dir: &Path, install: bool) -> io::Result<Vec<File>> {
    let mut held = chain(dir, false)?;
    for child in ["licenses", "player"] {
        held.extend(chain(&dir.join(child), false)?);
    }
    for name in FILES.iter().copied().chain([UNINSTALLER, WORLD]) {
        plain(&dir.join(name))?;
    }
    if test_dir().is_none() {
        let problems = library_dir().join("Problems");
        held.extend(chain(&problems, false)?);
        for name in ["open.txt", "problems.txt", "problems.tmp"] { plain(&problems.join(name))?; }
        for shortcut in [Some(start_menu_link()), desktop_link()].into_iter().flatten() {
            held.extend(chain(shortcut.parent().ok_or_else(invalid)?, false)?);
            plain(&shortcut)?;
        }
    }
    if install {
        for child in ["licenses", "player"] {
            held.extend(chain(&dir.join(child), true)?);
        }
    }
    Ok(held)
}

/// Reserve a fresh staging name in the destination directory. This avoids
/// truncating a hard link, a prior partial file or a file from a parallel run.
pub fn stage(to: &Path) -> io::Result<(File, PathBuf)> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = to.with_extension(format!("{}.{n}.partial", std::process::id()));
    let f = File::options().write(true).create_new(true).share_mode(3).open(&tmp)?;
    Ok((f, tmp))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_complete_release_inventory() {
        let mut rows: Vec<_> = FILES.iter().map(|&name| Packed { name: name.into(), size: 1, sha256: "a".repeat(64) }).collect();
        assert!(manifest(&rows));
        assert_eq!(CONTENTS.len(), FILES.iter().filter(|s| s.contains('/')).count());
        assert!(CONTENTS.iter().all(|(n, len, _)| FILES.contains(n) && *len > 0));
        for bad in ["../Hizou.exe", "licenses/../Hizou.exe", "player\\player.lua", "Hizou.exe:other", "DirectML.dll", "C:/Hizou.exe", "Hizou.exe."] {
            rows[0].name = bad.into();
            assert!(!manifest(&rows));
        }
        rows.pop();
        assert!(!manifest(&rows));
    }
    #[test]
    fn both_modes_reject_reparse_points() {
        for folder in [true, false] {
            let attr = if folder { 0x10 } else { 0x80 };
            assert!(ordinary(attr, folder));
            assert!(!ordinary(attr | 0x400, folder));
            assert!(!ordinary(attr, !folder));
        }
        assert!(chain(Path::new("relative"), false).is_err());
        let dir = std::env::temp_dir();
        assert!(chain(&dir.join(".."), false).is_err());
        assert!(chain(&dir, false).is_ok());
    }
}
