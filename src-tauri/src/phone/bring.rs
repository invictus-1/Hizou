//! Bringing a vault from the PC to the phone: the folder Hizou's backup makes there, copied over.
//!
//! The encrypted files stay where they were put, and so do the covers, which are encrypted too.
//! Only the library itself is copied into Hizou's own place, still encrypted, because it changes:
//! favourites, plays, where you stopped. Nothing in the folder is ever written to or deleted.
//!
//! What the phone has of its own (its folders, and encrypted copies of what's in them) goes along into
//! the library that arrives. The PC's part is replaced.

use crate::db::{self, err, Lib, FROM_PC, PHONE};
use crate::library::Res;
use crate::vault::{KeyFile, Keys, KEY_FILE};
use crate::{edit, gate, secure, vault, vfs};
use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, MutexGuard};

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

/// Copies the library in `from` to `tmp`, or makes one from the files if there's none there.
fn copy_library(from: &Path, tmp: &Path, file: &KeyFile, keys: &Arc<Keys>) -> Res<()> {
    let vfs = vfs::register(keys)?;
    std::fs::create_dir_all(tmp.join("backups")).map_err(|e| e.to_string())?;
    if !from.join("library").join("library.vdb").is_file() {
        file.write(&tmp.join(KEY_FILE))?;
        let new = Lib::open(tmp)?;
        new.enter(keys.clone(), true)?;
        point_at(&mut new.db(), from)?;
        return secure::adopt_from(&new, true).map(|_| ());
    }
    for n in ["library.vdb", "auto.vdb"] {
        let f = from.join("library").join(n);
        if f.is_file() {
            std::fs::copy(&f, tmp.join(n)).map_err(|e| format!("Couldn't copy the library: {e}"))?;
        }
    }
    let broken = |_| "The library in this folder can't be read. Copy the folder from your PC again.".to_string();
    {
        let db = db::connect(&tmp.join("library.vdb"), Some(&vfs)).map_err(broken)?;
        let ok: String = db.query_row("pragma quick_check(1)", [], |r| r.get(0)).map_err(|e| broken(err(e)))?;
        if ok != "ok" {
            return Err(broken(ok));
        }
    }
    // Also brings one from an older Hizou up to date.
    point_at(&mut db::open_db(tmp, Some(&vfs))?, from)
}

/// On the PC there can be several vault folders. The backup puts them together, so here it's one.
fn point_at(db: &mut Connection, from: &Path) -> Res<()> {
    // What's taken out of it doesn't stay in its free pages either.
    db.execute_batch("pragma secure_delete=on; pragma auto.secure_delete=on;").map_err(err)?;
    let tx = db.transaction().map_err(err)?;
    tx.execute("delete from vaults", []).map_err(err)?;
    tx.execute("insert into vaults(id,path) values(?1,?2)", params![FROM_PC, from.to_string_lossy()]).map_err(err)?;
    for t in ["files", "vault_trash"] {
        tx.execute(&format!("update or ignore {t} set blob='{FROM_PC}/'||substr(blob,instr(blob,'/')+1) where blob is not null"), []).map_err(err)?;
    }
    // These are about the PC.
    tx.execute("delete from moving", []).map_err(err)?;
    tx.execute("drop table if exists auto.problems", []).map_err(err)?;
    tx.execute("delete from meta where key in ('problems','vault_dir','vault_run','vault_backup','vault_backup_at','vault_newer','vault_checked','stash_dir','tagger','clock','clock_high','clock_reset','places_turn','places_unsure','places_unread','places_unseen','places_went','bin_stays','numbers_again')", []).map_err(err)?;
    tx.execute("insert or replace into meta values('phone_from',?1)", [from.to_string_lossy()]).map_err(err)?;
    tx.commit().map_err(err)
}

/* ---------- what's the phone's own ---------- */

/// Copies rows as they are. `other` has new numbers for some of one column, and `skip` is a column
/// that gets numbers of its own.
fn copy(from: &Connection, to: &Connection, table: &str, which: &str, skip: &str, other: (&str, &HashMap<i64, i64>)) -> Res<()> {
    let mut st = from.prepare(&format!("select * from {table} where {which}")).map_err(err)?;
    let names: Vec<String> = st.column_names().map(|n| n.to_string()).collect();
    let kept: Vec<usize> = (0..names.len()).filter(|i| names[*i] != skip).collect();
    let list = |f: &dyn Fn(usize) -> String| (0..kept.len()).map(f).collect::<Vec<_>>().join(",");
    let mut put = to.prepare(&format!("insert into {table}({}) values({})", list(&|i| names[kept[i]].clone()), list(&|i| format!("?{}", i + 1)))).map_err(err)?;
    let mut rows = st.query([]).map_err(err)?;
    while let Some(r) = rows.next().map_err(err)? {
        let mut all: Vec<Value> = kept.iter().map(|i| r.get(*i)).collect::<Result<_, _>>().map_err(err)?;
        for (v, i) in all.iter_mut().zip(&kept) {
            if let (true, Value::Integer(n)) = (names[*i] == other.0, &*v) {
                *v = Value::Integer(*other.1.get(n).unwrap_or(n));
            }
        }
        put.execute(params_from_iter(all)).map_err(err)?;
    }
    Ok(())
}

/// Does the phone have encrypted files of its own?
fn has_own(db: &Connection) -> Res<bool> {
    let sql = "select exists(select 1 from files where blob is not null and blob not like ?1||'/%') or exists(select 1 from vault_trash where blob not like ?1||'/%')";
    db.query_row(sql, [FROM_PC], |r| r.get(0)).map_err(err)
}

/// Does the bin have earlier versions of pictures that only open with the keys the phone has now?
fn has_older(lib: &Lib) -> bool {
    let Some(keys) = lib.keys() else { return false };
    edit::kept(lib).iter().filter(|(name, at, _)| name.split('.').next().and_then(|i| i.parse().ok()).is_some_and(|id| edit::is_of(lib, id, *at))).any(|(name, ..)| {
        let rel = format!("{}/{name}", edit::OLDER);
        match std::fs::read(lib.media(&format!("{rel}.{}", db::PICTURE))) {
            Ok(b) => vault::open_picture(&keys, &rel, &b).is_some(),
            Err(e) => e.kind() != std::io::ErrorKind::NotFound,
        }
    })
}

/// The phone's folders go along into the library that just arrived, with everything known about what's
/// in them. `same`: both are encrypted with the same keys, so encrypted copies can go along too.
fn carry(from: &Connection, db: &mut Connection, same: bool) -> Res<()> {
    db::number_high(db)?;
    let to = db.transaction().map_err(err)?;
    to.execute_batch("pragma defer_foreign_keys=on;").map_err(err)?;
    let none = HashMap::new();
    let plain = ("", &none);
    if same {
        copy(from, &to, "vaults", &format!("id<>{FROM_PC}"), "", plain)?;
        copy(from, &to, "vault_trash", &format!("blob not like '{FROM_PC}/%'"), "", plain)?;
        copy(from, &to, "moving", &format!("blob not like '{FROM_PC}/%'"), "", plain)?;
        // What it knows of the vault's folders (safe.rs).
        // (A library that was just made from the PC's files has some of that too.)
        let about = "key in ('places_turn','places_unsure','places_unread','places_unseen','places_went','bin_stays')";
        to.execute(&format!("delete from meta where {about}"), []).map_err(err)?;
        copy(from, &to, "meta", about, "", plain)?;
    }
    // What Hizou hid on phones without a bin: nobody else would ever delete it.
    if from.query_row("select exists(select 1 from sqlite_master where name='hidden')", [], |r| r.get(0)).map_err(err)? {
        to.execute_batch(crate::trash::HID).map_err(err)?;
        copy(from, &to, "hidden", "1", "", plain)?;
    }
    copy(from, &to, "roots", &format!("id>{PHONE}"), "", plain)?;
    copy(from, &to, "folders", &format!("root_id>{PHONE}"), "", plain)?;
    let mine = format!("folder_id in (select id from folders where root_id>{PHONE})");
    copy(from, &to, "items", &format!("id>{PHONE} and id in (select item_id from files where {mine})"), "", plain)?;
    // A video that's on the PC too shares that one's entry, which has a new library around it now.
    let (mut moved, mut alone) = (HashMap::new(), Vec::new());
    let shared: Vec<(i64, i64, Option<String>, i64)> = {
        let mut st = from.prepare(&format!("select f.item_id,i.kind,f.oshash,f.size from files f join items i on i.id=f.item_id where f.item_id<{PHONE} and {mine} group by f.item_id")).map_err(err)?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    for (item, kind, hash, size) in shared {
        let there: Option<i64> = to.query_row("select item_id from files where oshash=?1 and size=?2 limit 1", params![hash, size], |r| r.get(0)).optional().map_err(err)?;
        let new = match there {
            Some(i) => i,
            None => {
                let what: (Option<String>, i64, i64) = from.query_row("select title,added,favorite from items where id=?1", [item], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?;
                to.execute("insert into items(kind,title,added,favorite) values(?1,?2,?3,?4)", params![kind, what.0, what.1, what.2]).map_err(err)?;
                alone.push(item.to_string());
                to.last_insert_rowid()
            }
        };
        moved.insert(item, new);
    }
    copy(from, &to, "files", &mine, "", ("item_id", &moved))?;
    copy(from, &to, "came", &format!("file_id in (select id from files where {mine})"), "", plain)?;
    // One main file for each, as always.
    to.execute_batch(
        &format!("update files set main=0 where id>{PHONE} and main=1 and exists(select 1 from files g where g.item_id=files.item_id and g.main=1 and g.id<>files.id and g.id<files.id);
         update files set main=1 where id in (select min(id) from files where item_id>={PHONE} group by item_id having max(main)=0);"),
    )
    .map_err(err)?;
    let theirs = format!("((item_id>{PHONE} and item_id in (select item_id from files where {mine})) or item_id in ({}))", alone.join(","));
    for t in ["plays", "os", "markers"] {
        copy(from, &to, t, &theirs, "id", ("item_id", &moved))?;
    }
    copy(from, &to, "urls", &theirs, "", ("item_id", &moved))?;
    // Tags go by their names: their numbers are the PC's.
    for (t, extra) in [("item_tags", "src"), ("not_tags", "0")] {
        let mut st = from.prepare(&format!("select x.item_id,{extra},t.name,t.kind,t.blocked,t.favorite from {t} x join tags t on t.id=x.tag_id where {theirs}")).map_err(err)?;
        let mut rows = st.query([]).map_err(err)?;
        while let Some(r) = rows.next().map_err(err)? {
            let (item, src, name): (i64, i64, String) = (r.get(0).map_err(err)?, r.get(1).map_err(err)?, r.get(2).map_err(err)?);
            let (kind, blocked, favorite): (i64, i64, i64) = (r.get(3).map_err(err)?, r.get(4).map_err(err)?, r.get(5).map_err(err)?);
            to.execute("insert or ignore into tags(name,kind,blocked,favorite) values(?1,?2,?3,?4)", params![name, kind, blocked, favorite]).map_err(err)?;
            let tag: i64 = to.query_row("select coalesce(alias_of,id) from tags where name=?1", [&name], |r| r.get(0)).map_err(err)?;
            let item = moved.get(&item).unwrap_or(&item);
            if t == "item_tags" {
                to.execute("insert or ignore into item_tags(item_id,tag_id,src) values(?1,?2,?3)", [*item, tag, src]).map_err(err)?;
            } else {
                to.execute("insert or ignore into not_tags(item_id,tag_id) values(?1,?2)", [*item, tag]).map_err(err)?;
            }
        }
    }
    // (What the phone knows about its clock goes with its bin. Without it, files there could go too early.)
    let mut keep = vec!["phone_patience", "clock", "clock_high", "clock_reset", crate::library::SHOTS, crate::edit::AGAIN];
    if same {
        keep.extend(["vault_dir", "vault_run", "vault_checked", "vault_newer", "vault_backup", "vault_backup_at"]);
    } else {
        // Nothing of the phone's is encrypted yet with these keys, and covers of before can't be read.
        to.execute(&format!("update roots set guard=0 where id>{PHONE} and not {}", db::safe_root("roots")), []).map_err(err)?;
        to.execute(&format!("update items set media=0 where id>{PHONE}"), []).map_err(err)?;
    }
    // Without one here, private folders would be there for everyone to see.
    if to.query_row("select not exists(select 1 from meta where key='pin')", [], |r| r.get(0)).map_err(err)? {
        keep.push("pin");
    }
    for k in keep {
        let v: Option<String> = from.query_row("select value from meta where key=?1", [k], |r| r.get(0)).optional().map_err(err)?;
        if let Some(v) = v {
            to.execute("insert or replace into meta values(?1,?2)", params![k, v]).map_err(err)?;
        }
    }
    // There may only be a PIN now, while a list of the phone's still has to be read.
    crate::safe::cover(&to)?;
    to.commit().map_err(err)
}

/// Opens the vault in `from` with the password or the recovery key, and makes it the library here.
/// One that was brought before is replaced. The phone's own folders stay.
pub fn bring(lib: &Lib, from: &Path, secret: &str) -> Res<()> {
    let ways = unlock(from, secret)?;
    // The phone's own vault folder isn't one from the PC.
    if secure::vault_dirs(&lib.db()).iter().any(|d| d.0 != FROM_PC && (db::within(&d.1.to_string_lossy(), &from.to_string_lossy()) || db::within(&from.to_string_lossy(), &d.1.to_string_lossy()))) {
        return Err("That's where this phone keeps its own encrypted files. They're in Hizou already.".into());
    }
    let tmp = lib.dir.join("arriving");
    let clear = || match std::fs::remove_dir_all(&tmp) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Couldn't clear {}: {e}", tmp.display())),
        _ => Ok(()),
    };
    // Two key files can open with the same password. The library says which is the right one.
    let mut made = Err("That's not it.".to_string());
    for (file, keys) in ways {
        clear()?;
        std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
        let keys = Arc::new(keys);
        made = copy_library(from, &tmp, &file, &keys).map(|_| (file, keys));
        if made.is_ok() {
            break;
        }
    }
    let done = made.and_then(|(file, keys)| {
        let same = lib.keys().is_some_and(|k| *k == *keys);
        // (Nobody can edit anything while this runs.)
        if !same && has_older(lib) {
            return Err("This is a different vault, and the bin has earlier versions of pictures you edited that only open with the one the phone has now. Bring them back or delete them first, then open this one. Nothing was changed.".into());
        }
        // Held until the new one has taken over, so nothing that's written meanwhile gets lost.
        let now = lib.db();
        if !same && has_own(&now)? {
            return Err("This is a different vault, and the phone has encrypted files of its own that only open with the one it has now. Put those back first, then open this one. Nothing was changed.".into());
        }
        {
            let mut new = db::open_db(&tmp, Some(&vfs::register(&keys)?))?;
            carry(&now, &mut new, same)?;
            new.execute_batch("pragma wal_checkpoint(truncate); pragma auto.wal_checkpoint(truncate);").map_err(err)?;
        }
        take(lib, now, &tmp, &file, keys)?;
        // The password may be another one than before.
        secure::write_keys(lib, &file)
    });
    let _ = clear();
    done?;
    // The next start isn't one after a backup.
    if lib.meta("vault_run").is_none() {
        secure::first_run(lib);
    }
    // There may be another PIN now.
    crate::safe::keep(lib);
    // Whatever was readable until now: covers, backups.
    let _ = secure::tidy(lib, &|_, _, _| {}, &|| false);
    Ok(())
}

/// Opens the phone's own encrypted folder again, after Hizou was uninstalled or its data cleared. The
/// library is made again from the files. Nothing in the folder is changed, except that a lost key file
/// comes back.
pub fn reopen(lib: &Lib, from: &Path, secret: &str) -> Res<()> {
    let ways = unlock(from, secret)?;
    let Some((file, keys)) = (match lib.keys() {
        // The PC's library is here already, with the same keys.
        Some(now) => ways.into_iter().find(|w| *now == w.1),
        None => ways.into_iter().next(),
    }) else {
        return Err("These files were encrypted with other keys than the library that's open now, so the two can't be open together. Nothing was changed. To open them, put everything back and turn off encryption here first.".into());
    };
    if lib.keys().is_none() {
        // Nothing new is built on a key file that somebody changed.
        let (file, keys) = if file.proven(&keys) { (file, keys) } else { file.rebuilt(&from.join("files"), secret).map_err(|_| "The file vault.key in this folder was damaged or changed, and there's no encrypted file to put it right with. Nothing was changed.")? };
        secure::encrypt_library(lib, &file, Arc::new(keys))?;
        gate::remember(lib, Some(secret), (!file.is_password(secret)).then_some(secret))?;
    }
    secure::use_dir(lib, from)?;
    secure::adopt(lib)?;
    // Which way a folder was kept isn't written in the files. Where any original is still there, nobody
    // is offered to remove them unless they choose that again.
    lib.db()
        .execute_batch(&format!(
            "update roots set guard=1 where id>{PHONE} and guard=2 and exists(select 1 from files f join folders d on d.id=f.folder_id where d.root_id=roots.id and f.blob is not null and f.original=1);"
        ))
        .map_err(err)?;
    let _ = secure::tidy(lib, &|_, _, _| {}, &|| false);
    Ok(())
}

const PARTS: [&str; 7] = ["library.vdb", "library.vdb-wal", "library.vdb-shm", "auto.vdb", "auto.vdb-wal", "auto.vdb-shm", KEY_FILE];

/// Cut off while another library took over: the one before is put back. Before anything opens it.
pub fn mend(dir: &Path) {
    let old = dir.join("before");
    if !old.join("library.vdb").is_file() {
        return;
    }
    // The key file moves last. If it's there, what's outside belongs to the new one.
    let all = old.join(KEY_FILE).is_file();
    for n in PARTS.iter().rev() {
        if old.join(n).is_file() {
            let _ = std::fs::rename(old.join(n), dir.join(n));
        } else if all {
            let _ = std::fs::remove_file(dir.join(n));
        }
    }
    if all {
        let _ = std::fs::copy(dir.join(KEY_FILE), dir.join("backups").join(KEY_FILE));
    }
}

/// The library in `tmp` becomes the one in use.
fn take(lib: &Lib, mut now: MutexGuard<'_, Connection>, tmp: &Path, file: &KeyFile, keys: Arc<Keys>) -> Res<()> {
    let was = lib.keys();
    let old = lib.dir.join("before");
    let gone = |p: &Path| match std::fs::remove_dir_all(p) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Couldn't clear {}: {e}", p.display())),
        _ => Ok(()),
    };
    gone(&old)?;
    std::fs::create_dir_all(&old).map_err(|e| e.to_string())?;
    let names = PARTS;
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
    // From here on it's the new one, also after being cut off.
    let done = lib.dir.join("replaced");
    gone(&done)?;
    std::fs::rename(&old, &done).map_err(|e| e.to_string())?;
    lib.swap(now, new, Some(keys))?;
    *lib.key_file.lock().unwrap_or_else(|e| e.into_inner()) = Some(file.clone());
    gone(&done)?;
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

/// The files that are really on the phone. Someone may have copied only some of the PC's.
pub fn here(lib: &Lib) -> Res<HashSet<i64>> {
    let dirs = secure::vault_dirs(&lib.db());
    let mut names = HashSet::new();
    for (id, at) in dirs {
        for d in std::fs::read_dir(at.join("files")).into_iter().flatten().flatten() {
            names.extend(std::fs::read_dir(d.path()).into_iter().flatten().flatten().map(|f| format!("{id}/{}", f.file_name().to_string_lossy()).to_lowercase()));
        }
    }
    let db = lib.db();
    let mut st = db.prepare(&format!("select f.id,coalesce(f.blob,''),d.root_id>{PHONE} and f.original=1 and f.missing=0 from files f join folders d on d.id=f.folder_id where f.blob is not null or d.root_id>{PHONE}")).map_err(err)?;
    let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?))).map_err(err)?;
    Ok(rows.flatten().filter(|(_, b, there)| *there || names.contains(&b.to_lowercase())).map(|r| r.0).collect())
}
