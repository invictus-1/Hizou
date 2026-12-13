//! The library database, encrypted. SQLite does its work through a set of functions for reading and
//! writing files; this puts one in between that encrypts every 16 bytes on the way to the disk and
//! decrypts them on the way back. SQLite knows nothing about it, so power cuts and crashes are
//! handled as they always were.
//!
//! The method is AES-256 in XTS mode, as in BitLocker and VeraCrypt: what's at a certain place in
//! the file only depends on the key and that place, so nothing has to be kept beside it.

use crate::vault::Keys;
use aes::cipher::{Array, BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};
use aes::Aes256;
use rusqlite::ffi::*;
use rusqlite::{Connection, OpenFlags};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;
use std::sync::Mutex;

const BLOCK: usize = 16;
const SECTOR: usize = 512;

pub struct Xts {
    data: Aes256,
    tweak: Aes256,
}

impl Xts {
    pub fn new(key: &[u8; 64]) -> Xts {
        let half = |k: &[u8]| Aes256::new_from_slice(k).expect("32 bytes");
        Xts { data: half(&key[..32]), tweak: half(&key[32..]) }
    }

    pub fn encrypt(&self, b: &mut [u8], at: u64) {
        self.run(b, at, true)
    }
    pub fn decrypt(&self, b: &mut [u8], at: u64) {
        self.run(b, at, false)
    }

    /// `b` is whole blocks, and starts `at` bytes into the file, at a block too.
    fn run(&self, b: &mut [u8], at: u64, encrypt: bool) {
        debug_assert!(b.len() % BLOCK == 0 && at % BLOCK as u64 == 0);
        let next = |t: u128| (t << 1) ^ if t >> 127 == 1 { 0x87 } else { 0 };
        let mut at = at;
        let mut rest = b;
        while !rest.is_empty() {
            let (sector, skip) = (at / SECTOR as u64, (at % SECTOR as u64) as usize);
            let n = (SECTOR - skip).min(rest.len());
            let (part, more) = rest.split_at_mut(n);
            let mut t = Array::from((sector as u128).to_le_bytes());
            self.tweak.encrypt_block(&mut t);
            let mut t = u128::from_le_bytes(t.into());
            for _ in 0..skip / BLOCK {
                t = next(t);
            }
            let mut blocks = [Array::from([0u8; BLOCK]); SECTOR / BLOCK];
            let mut tweaks = [0u128; SECTOR / BLOCK];
            for (i, p) in part.chunks_exact(BLOCK).enumerate() {
                tweaks[i] = t;
                blocks[i] = Array::from((u128::from_le_bytes(p.try_into().unwrap()) ^ t).to_le_bytes());
                t = next(t);
            }
            let k = n / BLOCK;
            if encrypt {
                self.data.encrypt_blocks(&mut blocks[..k])
            } else {
                self.data.decrypt_blocks(&mut blocks[..k])
            }
            for (i, p) in part.chunks_exact_mut(BLOCK).enumerate() {
                p.copy_from_slice(&(u128::from_le_bytes(blocks[i].into()) ^ tweaks[i]).to_le_bytes());
            }
            at += n as u64;
            rest = more;
        }
    }
}

/// What a set of functions is registered with: the real ones, and a key each for the database, its
/// log, and anything else SQLite writes down for a moment.
struct Behind {
    real: *mut sqlite3_vfs,
    keys: [Xts; 3],
}

/// SQLite gives us the memory for this, with room for the real file after it.
#[repr(C)]
struct Shim {
    base: sqlite3_file,
    key: *const Xts,
    real: *mut sqlite3_file,
}

macro_rules! shim {
    ($f:expr) => {
        &*($f as *mut Shim)
    };
}

/// Hands a call on to the real file.
macro_rules! real {
    ($none:expr, $f:expr, $m:ident $(, $a:expr)*) => {{
        let r = shim!($f).real;
        match (*(*r).pMethods).$m {
            Some(go) => go(r $(, $a)*),
            None => $none,
        }
    }};
}

unsafe extern "C" fn close(f: *mut sqlite3_file) -> c_int {
    real!(SQLITE_OK, f, xClose)
}

unsafe extern "C" fn read(f: *mut sqlite3_file, to: *mut c_void, n: c_int, at: i64) -> c_int {
    if n <= 0 || at < 0 {
        return SQLITE_IOERR_READ;
    }
    let n = n as usize;
    let out = std::slice::from_raw_parts_mut(to as *mut u8, n);
    let from = at & !(BLOCK as i64 - 1);
    let skip = (at - from) as usize;
    let len = (skip + n).next_multiple_of(BLOCK);
    // Whole blocks are opened where they land. That's nearly always.
    if skip == 0 && len == n {
        return match read_blocks(f, out, from) {
            Ok(have) if have < n => SQLITE_IOERR_SHORT_READ,
            Ok(_) => SQLITE_OK,
            Err(rc) => rc,
        };
    }
    let mut own = vec![0u8; len];
    match read_blocks(f, &mut own, from) {
        Ok(have) => {
            out.copy_from_slice(&own[skip..skip + n]);
            if have < skip + n { SQLITE_IOERR_SHORT_READ } else { SQLITE_OK }
        }
        Err(rc) => rc,
    }
}

/// Reads and opens whole blocks. What's past the end of the file is zeros. Returns how much there was.
unsafe fn read_blocks(f: *mut sqlite3_file, buf: &mut [u8], from: i64) -> Result<usize, c_int> {
    let rc = real!(SQLITE_IOERR_READ, f, xRead, buf.as_mut_ptr() as *mut c_void, buf.len() as c_int, from);
    let mut have = buf.len();
    if rc == SQLITE_IOERR_SHORT_READ {
        let mut size = 0;
        let rc = real!(SQLITE_IOERR_FSTAT, f, xFileSize, &mut size);
        if rc != SQLITE_OK {
            return Err(rc);
        }
        have = (size - from).clamp(0, buf.len() as i64) as usize / BLOCK * BLOCK;
    } else if rc != SQLITE_OK {
        return Err(rc);
    }
    (*shim!(f).key).run(&mut buf[..have], from as u64, false);
    buf[have..].fill(0);
    Ok(have)
}

unsafe extern "C" fn write(f: *mut sqlite3_file, what: *const c_void, n: c_int, at: i64) -> c_int {
    if n <= 0 || at < 0 {
        return SQLITE_IOERR_WRITE;
    }
    let what = std::slice::from_raw_parts(what as *const u8, n as usize);
    let from = at & !(BLOCK as i64 - 1);
    let skip = (at - from) as usize;
    let len = (skip + what.len()).next_multiple_of(BLOCK);
    let mut buf = vec![0u8; len];
    // The blocks at the ends may hold something else already.
    for edge in [(skip > 0).then_some(0), (skip + what.len() < len).then_some(len - BLOCK)].into_iter().flatten() {
        if let Err(rc) = read_blocks(f, &mut buf[edge..edge + BLOCK], from + edge as i64) {
            return rc;
        }
    }
    buf[skip..skip + what.len()].copy_from_slice(what);
    (*shim!(f).key).run(&mut buf, from as u64, true);
    real!(SQLITE_IOERR_WRITE, f, xWrite, buf.as_ptr() as *const c_void, len as c_int, from)
}

unsafe extern "C" fn truncate(f: *mut sqlite3_file, size: i64) -> c_int {
    real!(SQLITE_IOERR_TRUNCATE, f, xTruncate, (size + BLOCK as i64 - 1) & !(BLOCK as i64 - 1))
}
unsafe extern "C" fn sync(f: *mut sqlite3_file, flags: c_int) -> c_int {
    real!(SQLITE_IOERR_FSYNC, f, xSync, flags)
}
unsafe extern "C" fn file_size(f: *mut sqlite3_file, out: *mut i64) -> c_int {
    real!(SQLITE_IOERR_FSTAT, f, xFileSize, out)
}
unsafe extern "C" fn lock(f: *mut sqlite3_file, how: c_int) -> c_int {
    real!(SQLITE_IOERR_LOCK, f, xLock, how)
}
unsafe extern "C" fn unlock(f: *mut sqlite3_file, how: c_int) -> c_int {
    real!(SQLITE_IOERR_UNLOCK, f, xUnlock, how)
}
unsafe extern "C" fn check_lock(f: *mut sqlite3_file, out: *mut c_int) -> c_int {
    real!(SQLITE_IOERR_CHECKRESERVEDLOCK, f, xCheckReservedLock, out)
}
unsafe extern "C" fn control(f: *mut sqlite3_file, op: c_int, arg: *mut c_void) -> c_int {
    real!(SQLITE_NOTFOUND, f, xFileControl, op, arg)
}
unsafe extern "C" fn sector(f: *mut sqlite3_file) -> c_int {
    real!(4096, f, xSectorSize)
}
unsafe extern "C" fn device(f: *mut sqlite3_file) -> c_int {
    real!(0, f, xDeviceCharacteristics)
}
unsafe extern "C" fn shm_map(f: *mut sqlite3_file, page: c_int, size: c_int, extend: c_int, out: *mut *mut c_void) -> c_int {
    real!(SQLITE_IOERR_SHMMAP, f, xShmMap, page, size, extend, out)
}
unsafe extern "C" fn shm_lock(f: *mut sqlite3_file, at: c_int, n: c_int, flags: c_int) -> c_int {
    real!(SQLITE_IOERR_SHMLOCK, f, xShmLock, at, n, flags)
}
unsafe extern "C" fn shm_barrier(f: *mut sqlite3_file) {
    real!((), f, xShmBarrier)
}
unsafe extern "C" fn shm_unmap(f: *mut sqlite3_file, delete: c_int) -> c_int {
    real!(SQLITE_OK, f, xShmUnmap, delete)
}

/// Version 2 has no xFetch, so SQLite never reads the file around us.
static METHODS: sqlite3_io_methods = sqlite3_io_methods {
    iVersion: 2,
    xClose: Some(close),
    xRead: Some(read),
    xWrite: Some(write),
    xTruncate: Some(truncate),
    xSync: Some(sync),
    xFileSize: Some(file_size),
    xLock: Some(lock),
    xUnlock: Some(unlock),
    xCheckReservedLock: Some(check_lock),
    xFileControl: Some(control),
    xSectorSize: Some(sector),
    xDeviceCharacteristics: Some(device),
    xShmMap: Some(shm_map),
    xShmLock: Some(shm_lock),
    xShmBarrier: Some(shm_barrier),
    xShmUnmap: Some(shm_unmap),
    xFetch: None,
    xUnfetch: None,
};

unsafe extern "C" fn open(v: *mut sqlite3_vfs, name: *const c_char, f: *mut sqlite3_file, flags: c_int, out: *mut c_int) -> c_int {
    let behind = &*((*v).pAppData as *const Behind);
    let real = (f as *mut u8).add(std::mem::size_of::<Shim>()) as *mut sqlite3_file;
    (*real).pMethods = std::ptr::null();
    let key = &behind.keys[if flags & SQLITE_OPEN_MAIN_DB != 0 { 0 } else if flags & SQLITE_OPEN_WAL != 0 { 1 } else { 2 }];
    (f as *mut Shim).write(Shim { base: sqlite3_file { pMethods: std::ptr::null() }, key, real });
    let Some(go) = (*behind.real).xOpen else { return SQLITE_CANTOPEN };
    let rc = go(behind.real, name, real, flags, out);
    if !(*real).pMethods.is_null() {
        (*f).pMethods = &METHODS;
    }
    rc
}

/// What isn't about the inside of a file goes to the real functions as it is.
macro_rules! pass {
    ($name:ident, $m:ident, ($($a:ident: $t:ty),*), $none:expr) => {
        unsafe extern "C" fn $name(v: *mut sqlite3_vfs $(, $a: $t)*) -> c_int {
            let real = (*((*v).pAppData as *const Behind)).real;
            match (*real).$m {
                Some(go) => go(real $(, $a)*),
                None => $none,
            }
        }
    };
}
pass!(v_delete, xDelete, (name: *const c_char, dir: c_int), SQLITE_IOERR);
pass!(v_access, xAccess, (name: *const c_char, flags: c_int, out: *mut c_int), SQLITE_IOERR);
pass!(v_full, xFullPathname, (name: *const c_char, n: c_int, out: *mut c_char), SQLITE_IOERR);
pass!(v_random, xRandomness, (n: c_int, out: *mut c_char), 0);
pass!(v_sleep, xSleep, (us: c_int), 0);
pass!(v_time, xCurrentTime, (out: *mut f64), SQLITE_ERROR);
pass!(v_error, xGetLastError, (n: c_int, out: *mut c_char), 0);
pass!(v_time64, xCurrentTimeInt64, (out: *mut i64), SQLITE_ERROR);

/// Makes SQLite able to open this vault's databases, and returns the name to open them with.
pub fn register(keys: &Keys) -> Result<String, String> {
    static DONE: Mutex<()> = Mutex::new(());
    let _one = DONE.lock().unwrap_or_else(|e| e.into_inner());
    let name = format!("hizou-{}", crate::vault::hex(&keys.vault));
    let c = CString::new(name.clone()).map_err(|e| e.to_string())?;
    unsafe {
        if sqlite3_initialize() != SQLITE_OK {
            return Err("SQLite didn't start.".into());
        }
        if !sqlite3_vfs_find(c.as_ptr()).is_null() {
            return Ok(name);
        }
        let real = sqlite3_vfs_find(std::ptr::null());
        if real.is_null() {
            return Err("SQLite can't open files here.".into());
        }
        let keys = ["database", "database log", "database scratch"].map(|w| Xts::new(&keys.derive::<64>(w, &[])));
        // SQLite keeps pointing at these until the program ends.
        let mut v: sqlite3_vfs = std::mem::zeroed();
        v.iVersion = 2;
        v.szOsFile = std::mem::size_of::<Shim>() as c_int + (*real).szOsFile;
        v.mxPathname = (*real).mxPathname;
        v.zName = c.into_raw();
        v.pAppData = Box::into_raw(Box::new(Behind { real, keys })) as *mut c_void;
        v.xOpen = Some(open);
        v.xDelete = Some(v_delete);
        v.xAccess = Some(v_access);
        v.xFullPathname = Some(v_full);
        v.xRandomness = Some(v_random);
        v.xSleep = Some(v_sleep);
        v.xCurrentTime = Some(v_time);
        v.xGetLastError = Some(v_error);
        v.xCurrentTimeInt64 = Some(v_time64);
        let rc = sqlite3_vfs_register(Box::into_raw(Box::new(v)), 0);
        if rc != SQLITE_OK {
            return Err(CStr::from_ptr(sqlite3_errstr(rc)).to_string_lossy().into_owned());
        }
    }
    Ok(name)
}

pub fn connect(file: &Path, vfs: &str) -> rusqlite::Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags_and_vfs(file, flags, vfs)?;
    // With the wrong keys the log looks like nonsense, and closing would delete it (db::open_db).
    db.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
    // Big sorts stay in memory instead of a file.
    db.execute_batch("pragma temp_store=memory;")?;
    if db.query_row("select count(*) from sqlite_master", [], |r| r.get::<_, i64>(0)).is_ok() {
        db.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, false)?;
    }
    Ok(db)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::{hex, unhex, KeyFile};

    fn sample() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/vault-1")
    }

    /// Made tests/vault-1, once. The test below and the one in src/bin/rescue.rs open it.
    #[test]
    #[ignore]
    fn make_the_sample() {
        let (to, from) = (sample(), Path::new(r"C:\Users\Public\sample"));
        assert!(!to.exists(), "the sample is never made again");
        std::fs::create_dir_all(from).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(from.join("long.mp4"), (0..150_000u32).map(|i| (i % 251) as u8).collect::<Vec<_>>()).unwrap();
        std::fs::write(from.join("絵.png"), b"a small picture").unwrap();
        let (file, keys) = KeyFile::create("the sample's password", "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01").unwrap();
        file.write(&to.join(crate::vault::KEY_FILE)).unwrap();
        for f in ["long.mp4", "絵.png"] {
            crate::vault::seal_file(&keys, &from.join(f), r"C:\Users\Public\sample", &to, &mut |_| true).unwrap();
        }
        crate::vault::write_whole(&to.join("cover-1.hzp"), &crate::vault::seal_picture(&keys, "cover/1.jpg", b"a cover").unwrap()).unwrap();
        let db = connect(&to.join("library.vdb"), &register(&keys).unwrap()).unwrap();
        db.execute_batch("create table t(id integer primary key, s text); insert into t(s) values('絵.png'),('long.mp4');").unwrap();
        std::fs::remove_dir_all(from).unwrap();
    }

    /// Every version of Hizou has to open it. Never change the sample to make this pass.
    #[test]
    fn an_old_library_still_opens() {
        let keys = KeyFile::read(&sample().join(crate::vault::KEY_FILE)).unwrap().unlock("the sample's password").unwrap().unwrap();
        let at = std::env::temp_dir().join(format!("hizou-old-{}.vdb", std::process::id()));
        std::fs::copy(sample().join("library.vdb"), &at).unwrap();
        let db = connect(&at, &register(&keys).unwrap()).unwrap();
        assert_eq!(db.query_row("select group_concat(s) from (select s from t order by id)", [], |r| r.get::<_, String>(0)).unwrap(), "絵.png,long.mp4");
        drop(db);
        let _ = std::fs::remove_file(at);
    }

    /// From IEEE 1619-2007: XTS-AES-256, vector 10 (512 bytes of 00 01 02 … in sector 0xff).
    #[test]
    fn it_matches_the_standard() {
        let key: [u8; 64] = unhex("27182818284590452353602874713526624977572470936999595749669676273141592653589793238462643383279502884197169399375105820974944592").unwrap().try_into().unwrap();
        let x = Xts::new(&key);
        let plain: Vec<u8> = (0..512).map(|i| i as u8).collect();
        let mut b = plain.clone();
        x.run(&mut b, 0xff * 512, true);
        assert_eq!(hex(&b[..32]), "1c3b3a102f770386e4836c99e370cf9bea00803f5e482357a4ae12d414a3e63b");
        // in parts is the same as in one go
        let mut c = plain.clone();
        x.run(&mut c[..48], 0xff * 512, true);
        x.run(&mut c[48..], 0xff * 512 + 48, true);
        assert_eq!(b, c);
        x.run(&mut b, 0xff * 512, false);
        assert_eq!(b, plain);
    }

    #[test]
    fn a_database_works_as_always_and_says_nothing() {
        let d = std::env::temp_dir().join(format!("hizou-vfs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let (_, keys) = KeyFile::create("a good password", "AAAA").unwrap();
        let vfs = register(&keys).unwrap();
        assert_eq!(register(&keys).unwrap(), vfs);
        let at = d.join("x.vdb");
        let db = connect(&at, &vfs).unwrap();
        db.execute_batch("pragma journal_mode=wal; pragma synchronous=full; create table t(id integer primary key, s text); create index i on t(s);").unwrap();
        for n in 0..3000 {
            db.execute("insert into t(s) values(?1)", [format!("SECRETNAME {n}")]).unwrap();
        }
        // another connection sees it, also while the first is open
        let two = connect(&at, &vfs).unwrap();
        let count = |db: &Connection| db.query_row("select count(*) from t where s like 'SECRETNAME%'", [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(count(&two), 3000);
        // a crash: the log is still there and the database isn't up to date
        let crashed = d.join("crashed.vdb");
        std::fs::copy(&at, &crashed).unwrap();
        std::fs::copy(d.join("x.vdb-wal"), d.join("crashed.vdb-wal")).unwrap();
        assert_eq!(count(&connect(&crashed, &vfs).unwrap()), 3000);
        // a backup, and attaching one
        let copy = d.join("copy.vdb").to_string_lossy().into_owned();
        db.execute("vacuum into ?1", [&copy]).unwrap();
        db.execute("attach ?1 as other", [&copy]).unwrap();
        assert_eq!(db.query_row("select count(*) from other.t", [], |r| r.get::<_, i64>(0)).unwrap(), 3000);
        db.execute_batch("detach other;").unwrap();
        drop(two);
        // The older kind of journal, which writes in odd places.
        db.execute_batch("pragma journal_mode=delete; begin; update t set s=s||'x'; rollback; begin; delete from t where id>1000; commit; vacuum; pragma journal_mode=wal;").unwrap();
        drop(db);
        let db = connect(&at, &vfs).unwrap();
        assert_eq!(count(&db), 1000);
        assert_eq!(db.query_row("pragma integrity_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok");
        drop(db);
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let b = std::fs::read(e.path()).unwrap();
            assert!(!b.windows(10).any(|w| w == b"SECRETNAME" || w == b"SQLite for"), "{}", e.path().display());
        }
        // without the key it's noise
        assert!(Connection::open(&at).unwrap().query_row("select 1 from t", [], |_| Ok(())).is_err());
        let _ = std::fs::remove_dir_all(d);
    }
}
