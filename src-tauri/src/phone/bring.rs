//! Bringing a vault from the PC to the phone: the folder Hizou's backup makes there, copied over.
//!
//! The encrypted files stay where they were put, and so do the covers, which are encrypted too.
//! Only the library itself is copied into Hizou's own place, still encrypted, because it changes:
//! favourites, plays, where you stopped. Nothing in the folder is ever written to or deleted.

use crate::db::{self, err, Lib};
use crate::library::Res;
use crate::vault::{KeyFile, Keys, KEY_FILE};
use crate::{gate, secure, vfs};
use rusqlite::params;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Is this a folder Hizou can open? What it's called tells nothing, so it looks for the key.
pub fn is_vault(dir: &Path) -> bool {
    dir.join(KEY_FILE).is_file() || dir.join("library").join(KEY_FILE).is_file()
}

fn unlock(from: &Path, secret: &str) -> Res<Vec<(KeyFile, Keys)>> {
    let at: Vec<PathBuf> = [from.join(KEY_FILE), from.join("library").join(KEY_FILE)].into_iter().filter(|p| p.is_file()).collect();
    if at.is_empty() {
        return Err("There's no vault.key in this folder. Choose the folder that Hizou's backup made on the PC.".into());
    }
    let all = KeyFile::unlock_all(&at, secret)?;
    if all.is_empty() { Err("That's not it.".into()) } else { Ok(all) }
}

/// Copies the library in `from` to `tmp` and points it at `from`. False if there's none there.
fn copy_library(from: &Path, tmp: &Path, vfs: &str) -> Res<bool> {
    let was = from.join("library").join("library.vdb");
    if !was.is_file() {
        return Ok(false);
    }
    for n in ["library.vdb", "auto.vdb"] {
        let f = from.join("library").join(n);
        if f.is_file() {
            std::fs::copy(&f, tmp.join(n)).map_err(|e| format!("Couldn't copy the library: {e}"))?;
        }
    }
    std::fs::create_dir_all(tmp.join("backups")).map_err(|e| e.to_string())?;
    let broken = |_| "The library in this folder can't be read. Copy the folder from your PC again.".to_string();
    {
        let db = db::connect(&tmp.join("library.vdb"), Some(vfs)).map_err(broken)?;
        let ok: String = db.query_row("pragma quick_check(1)", [], |r| r.get(0)).map_err(|e| broken(err(e)))?;
        if ok != "ok" {
            return Err(broken(ok));
        }
    }
    // Also brings one from an older Hizou up to date.
    let mut db = db::open_db(tmp, Some(vfs))?;
    point_at(&mut db, from)?;
    db.execute_batch("pragma wal_checkpoint(truncate); pragma auto.wal_checkpoint(truncate);").map_err(err)?;
    Ok(true)
}

/// On the PC there can be several vault folders. The backup puts them together, so here it's one.
fn point_at(db: &mut rusqlite::Connection, from: &Path) -> Res<()> {
    let tx = db.transaction().map_err(err)?;
    tx.execute("delete from vaults", []).map_err(err)?;
    tx.execute("insert into vaults(id,path) values(1,?1)", [from.to_string_lossy()]).map_err(err)?;
    for t in ["files", "vault_trash"] {
        tx.execute(&format!("update or ignore {t} set blob='1/'||substr(blob,instr(blob,'/')+1) where blob is not null"), []).map_err(err)?;
    }
    // These are about the PC.
    tx.execute("delete from meta where key in ('vault_backup','vault_backup_at','vault_newer','vault_checked','stash_dir','tagger')", []).map_err(err)?;
    for (k, v) in [("vault_dir", "1"), ("phone_from", &from.to_string_lossy())] {
        tx.execute("insert or replace into meta values(?1,?2)", params![k, v]).map_err(err)?;
    }
    tx.commit().map_err(err)
}

/// Opens the vault in `from` with the password or the recovery key, and makes it the library here.
/// One that was brought before is replaced.
pub fn bring(lib: &Lib, from: &Path, secret: &str) -> Res<()> {
    let ways = unlock(from, secret)?;
    let tmp = lib.dir.join("arriving");
    let clear = || match std::fs::remove_dir_all(&tmp) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Couldn't clear {}: {e}", tmp.display())),
        _ => Ok(()),
    };
    clear()?;
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    // Two key files can open with the same password. The library says which is the right one.
    let mut made = Err("That's not it.".to_string());
    for (file, keys) in ways {
        made = copy_library(from, &tmp, &vfs::register(&keys)?).map(|had| (file, Arc::new(keys), had));
        if made.is_ok() {
            break;
        }
    }
    let done = made.and_then(|(file, keys, had)| {
        take(lib, &tmp, &file, keys, had)?;
        if !had {
            point_at(&mut lib.db(), from)?;
            secure::adopt(lib)?;
        }
        Ok(())
    });
    let _ = clear();
    done
}

/// The library in `tmp` becomes the one in use.
fn take(lib: &Lib, tmp: &Path, file: &KeyFile, keys: Arc<Keys>, had: bool) -> Res<()> {
    // Held until the new one has taken over.
    let mut now = lib.db();
    let was = lib.keys();
    let old = lib.dir.join("before");
    let gone = |p: &Path| match std::fs::remove_dir_all(p) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Couldn't clear {}: {e}", p.display())),
        _ => Ok(()),
    };
    gone(&old)?;
    std::fs::create_dir_all(&old).map_err(|e| e.to_string())?;
    let names = ["library.vdb", "library.vdb-wal", "library.vdb-shm", "auto.vdb", "auto.vdb-wal", "auto.vdb-shm", KEY_FILE];
    let mv = |a: &Path, b: &Path| -> Res<()> {
        for n in names.iter().filter(|n| a.join(n).exists()) {
            std::fs::rename(a.join(n), b.join(n)).map_err(|e| format!("Couldn't move {n}: {e}"))?;
        }
        Ok(())
    };
    // Its files can only be moved once it's closed.
    *now = db::blank()?;
    let made = (|| {
        mv(&lib.dir, &old)?;
        mv(tmp, &lib.dir)?;
        for at in gate::key_files(lib) {
            file.write(&at)?;
        }
        let vfs = vfs::register(&keys)?;
        if !had {
            db::connect(&lib.dir.join("library.vdb"), Some(&vfs)).and_then(|d| d.execute_batch("pragma journal_mode=wal;").map_err(err))?;
        }
        db::open_db(&lib.dir, Some(&vfs))
    })();
    let new = match made {
        Ok(new) => new,
        Err(e) => {
            // As it was.
            for n in names {
                let _ = std::fs::remove_file(lib.dir.join(n));
            }
            mv(&old, &lib.dir)?;
            if was.is_some() {
                if let Ok(f) = KeyFile::read(&lib.dir.join(KEY_FILE)) {
                    let _ = gate::key_files(lib).iter().try_for_each(|p| f.write(p));
                }
            } else {
                let _ = std::fs::remove_file(lib.dir.join("backups").join(KEY_FILE));
            }
            let vfs = was.map(|k| vfs::register(&k)).transpose()?;
            *now = db::open_db(&lib.dir, vfs.as_deref())?;
            return Err(e);
        }
    };
    lib.swap(now, new, Some(keys))?;
    *lib.key_file.lock().unwrap_or_else(|e| e.into_inner()) = Some(file.clone());
    gone(&old)?;
    // The empty one a new install starts with.
    for end in ["-wal", "-shm", ""] {
        for n in ["library", "auto"] {
            let _ = std::fs::remove_file(lib.dir.join(format!("{n}.db{end}")));
        }
    }
    Ok(())
}

/// Where the vault is, and where its covers are.
pub fn place(lib: &Lib) -> Option<PathBuf> {
    lib.meta("phone_from").map(PathBuf::from)
}

/// The files that are really on the phone. Someone may have copied only some of them.
pub fn here(lib: &Lib) -> Res<HashSet<i64>> {
    let Some(at) = place(lib) else { return Ok(HashSet::new()) };
    let mut names = HashSet::new();
    for d in std::fs::read_dir(at.join("files")).into_iter().flatten().flatten() {
        names.extend(std::fs::read_dir(d.path()).into_iter().flatten().flatten().map(|f| f.file_name().to_string_lossy().to_lowercase()));
    }
    let db = lib.db();
    let mut st = db.prepare("select id,blob from files where blob is not null").map_err(err)?;
    let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))).map_err(err)?;
    Ok(rows.flatten().filter(|(_, b)| b.split_once('/').is_some_and(|b| names.contains(&b.1.to_lowercase()))).map(|r| r.0).collect())
}
