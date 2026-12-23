//! The encryption itself: keys, sealed files and sealed pictures. Nothing in here knows about the
//! library or the window, so the rescue tool (src/bin/rescue.rs) uses it as it is.
//!
//! One random master key opens everything. It's never written down as it is, only sealed twice: once
//! with the password and once with the recovery key. Every sealed file also carries the recovery
//! copy, its own name and where it came from. So one file and the recovery key are enough to get
//! that file back, even with the library, the settings and every other file gone.
//!
//! The format is described in docs/vault-format.md. Version 1 has to stay readable for good: the
//! test `an_old_vault_still_opens` opens one made on the day it was introduced.

use argon2::{Algorithm, Argon2, Params, Version};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::digest::{Context, SHA256};
use ring::hkdf::{KeyType, Salt, HKDF_SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

const MAGIC: &[u8; 8] = b"HIZOUVLT";
const PICTURE: &[u8; 8] = b"HIZOUPIC";
pub const FORMAT: u32 = 1;
/// A file is sealed in pieces this big, each with its own proof that nobody changed it.
pub const CHUNK: usize = 64 * 1024;
const TAG: usize = 16;
const SEALED: usize = CHUNK + TAG;
const BLOCK: usize = 4096;
/// Everything in front of the sealed details.
const FIXED: usize = 156;
/// The end of a sealed file's name.
pub const EXT: &str = "hzv";
/// A vault's password has to stand up to someone who has the files and all the time in the world.
pub const SHORTEST: usize = 10;
/// The file that holds the sealed master key.
pub const KEY_FILE: &str = "vault.key";

pub type Res<T> = Result<T, String>;

fn io_err(what: &str, p: &Path, e: io::Error) -> String {
    format!("{what} {}: {e}", p.display())
}

pub fn random<const N: usize>() -> Res<[u8; N]> {
    let mut b = [0u8; N];
    SystemRandom::new().fill(&mut b).map_err(|_| "Windows gave no random numbers.".to_string())?;
    Ok(b)
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.is_ascii() {
        return None;
    }
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()).collect()
}

/* ---------- keys ---------- */

struct Len(usize);
impl KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

/// What opens everything. Wiped from memory when it's let go of.
pub struct Keys {
    master: Zeroizing<[u8; 32]>,
    pub vault: [u8; 16],
    /// Goes into every sealed file.
    recovery: Wrap,
}

impl PartialEq for Keys {
    fn eq(&self, o: &Keys) -> bool {
        self.vault == o.vault && self.master[..] == o.master[..]
    }
}

/// Says nothing about them, so they can't end up in a message.
impl std::fmt::Debug for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Keys")
    }
}

impl Keys {
    /// A key for one purpose only.
    pub fn derive<const N: usize>(&self, what: &str, id: &[u8]) -> Zeroizing<[u8; N]> {
        let mut out = Zeroizing::new([0u8; N]);
        Salt::new(HKDF_SHA256, &self.vault)
            .extract(&self.master[..])
            .expand(&[b"hizou ", what.as_bytes(), b"\0", id], Len(N))
            .and_then(|k| k.fill(&mut out[..]))
            .expect("a short key");
        out
    }

    fn aead(&self, what: &str, id: &[u8]) -> LessSafeKey {
        aead(&self.derive::<32>(what, id))
    }
}

fn aead(key: &[u8; 32]) -> LessSafeKey {
    LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).expect("32 bytes"))
}

/// The master key, sealed with a password or a recovery key.
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Wrap {
    /// What Argon2id costs: memory in KB, rounds, lanes.
    cost: [u32; 3],
    salt: String,
    nonce: String,
    sealed: String,
}

/// A quarter of a gigabyte for every guess. Tests don't need to wait for that.
#[cfg(not(test))]
const COST: [u32; 3] = [256 * 1024, 3, 1];
#[cfg(test)]
const COST: [u32; 3] = [64, 1, 1];

const DAMAGED: &str = "This vault's key file is damaged.";

fn stretch(secret: &[u8], salt: &[u8], cost: [u32; 3]) -> Res<Zeroizing<[u8; 32]>> {
    // A file can claim any cost. More than this would only serve to stop the PC, or the phone.
    if cost[0] > if cfg!(mobile) { 512 * 1024 } else { 1024 * 1024 } || cost[1] > 16 || cost[2] > 4 {
        return Err(DAMAGED.into());
    }
    let p = Params::new(cost[0], cost[1], cost[2], Some(32)).map_err(|_| DAMAGED)?;
    let mut out = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, p).hash_password_into(secret, salt, &mut out[..]).map_err(|e| e.to_string())?;
    Ok(out)
}

impl Wrap {
    fn new(what: &str, vault: &[u8; 16], secret: &str, master: &[u8; 32]) -> Res<Wrap> {
        let (salt, nonce) = (random::<16>()?, random::<12>()?);
        let key = aead(&*stretch(secret.as_bytes(), &salt, COST)?);
        let mut b = master.to_vec();
        key.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from([what.as_bytes(), vault].concat()), &mut b).map_err(|_| "Couldn't seal the key.")?;
        Ok(Wrap { cost: COST, salt: hex(&salt), nonce: hex(&nonce), sealed: hex(&b) })
    }

    /// None if this isn't the right password.
    fn open(&self, what: &str, vault: &[u8; 16], secret: &str) -> Res<Option<Zeroizing<[u8; 32]>>> {
        let (salt, mut b) = (unhex(&self.salt).ok_or(DAMAGED)?, Zeroizing::new(unhex(&self.sealed).ok_or(DAMAGED)?));
        let nonce: [u8; 12] = unhex(&self.nonce).and_then(|n| n.try_into().ok()).ok_or(DAMAGED)?;
        if b.len() != 32 + TAG {
            return Err(DAMAGED.into());
        }
        let key = aead(&*stretch(secret.as_bytes(), &salt, self.cost)?);
        let Ok(m) = key.open_in_place(Nonce::assume_unique_for_key(nonce), Aad::from([what.as_bytes(), vault].concat()), &mut b) else { return Ok(None) };
        let mut out = Zeroizing::new([0u8; 32]);
        out.copy_from_slice(m);
        Ok(Some(out))
    }

    fn bytes(&self) -> Res<[u8; 88]> {
        let mut out = [0u8; 88];
        for (i, c) in self.cost.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&c.to_le_bytes());
        }
        for (at, n, s) in [(12, 16, &self.salt), (28, 12, &self.nonce), (40, 48, &self.sealed)] {
            out[at..at + n].copy_from_slice(&unhex(s).filter(|b| b.len() == n).ok_or(DAMAGED)?);
        }
        Ok(out)
    }

    fn from_bytes(b: &[u8]) -> Wrap {
        let int = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
        Wrap { cost: [int(0), int(4), int(8)], salt: hex(&b[12..28]), nonce: hex(&b[28..40]), sealed: hex(&b[40..88]) }
    }
}

/// vault.key: the master key, sealed both ways. Useless without the password or the recovery key.
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct KeyFile {
    format: u32,
    vault: String,
    password: Wrap,
    recovery: Wrap,
    /// Goes up when the password changes, so the newest of several copies is known.
    #[serde(default)]
    turn: u64,
    /// Made with the master key over everything above, so a file someone changed is told apart.
    #[serde(default)]
    proof: String,
}

pub const NEWER: &str = "This vault was made by a newer Hizou. Update Hizou to open it.";
const PASSWORD: &str = "hizou password";
const RECOVERY: &str = "hizou recovery";

/// The recovery key without the dashes, and with the letters people mix up put right.
pub fn plain(key: &str) -> String {
    key.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| match c.to_ascii_uppercase() { 'O' => '0', 'I' | 'L' => '1', c => c }).collect()
}

/// 120 random bits in letters and digits that can't be mistaken for each other: XXXX-XXXX-…
pub fn new_recovery_key() -> Res<String> {
    let bytes: [u8; 24] = random()?;
    let letters: Vec<char> = bytes.iter().map(|b| b"0123456789ABCDEFGHJKMNPQRSTVWXYZ"[(b & 31) as usize] as char).collect();
    Ok(letters.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-"))
}

impl KeyFile {
    pub fn create(password: &str, recovery: &str) -> Res<(KeyFile, Keys)> {
        let (vault, master) = (random::<16>()?, Zeroizing::new(random::<32>()?));
        let mut file = KeyFile {
            format: FORMAT,
            vault: hex(&vault),
            password: Wrap::new(PASSWORD, &vault, password, &master)?,
            recovery: Wrap::new(RECOVERY, &vault, &plain(recovery), &master)?,
            turn: 1,
            proof: String::new(),
        };
        let keys = Keys { master, vault, recovery: file.recovery.clone() };
        file.proof = hex(ring::hmac::sign(&Self::signer(&keys), &file.signed()?).as_ref());
        Ok((file, keys))
    }

    fn signer(keys: &Keys) -> ring::hmac::Key {
        ring::hmac::Key::new(ring::hmac::HMAC_SHA256, &keys.derive::<32>("key file", &[])[..])
    }

    fn signed(&self) -> Res<Vec<u8>> {
        Ok([&self.format.to_le_bytes()[..], &unhex(&self.vault).ok_or(DAMAGED)?, &self.turn.to_le_bytes(), &self.password.bytes()?, &self.recovery.bytes()?].concat())
    }

    /// Did Hizou write all of this, recovery part included?
    pub fn proven(&self, keys: &Keys) -> bool {
        let (Ok(b), Some(p)) = (self.signed(), unhex(&self.proof)) else { return false };
        ring::hmac::verify(&Self::signer(keys), &b, &p).is_ok()
    }

    /// With the password or the recovery key. None if it's neither.
    pub fn unlock(&self, secret: &str) -> Res<Option<Keys>> {
        let vault: [u8; 16] = unhex(&self.vault).and_then(|v| v.try_into().ok()).ok_or(DAMAGED)?;
        let mut m = self.password.open(PASSWORD, &vault, secret)?;
        let key = plain(secret);
        if m.is_none() && key.len() == 24 {
            m = self.recovery.open(RECOVERY, &vault, &key)?;
        }
        Ok(m.map(|master| Keys { master, vault, recovery: self.recovery.clone() }))
    }

    pub fn with_password(&self, keys: &Keys, password: &str) -> Res<KeyFile> {
        let mut file = KeyFile { password: Wrap::new(PASSWORD, &keys.vault, password, &keys.master)?, turn: self.turn + 1, ..self.clone() };
        file.proof = hex(ring::hmac::sign(&Self::signer(keys), &file.signed()?).as_ref());
        Ok(file)
    }

    /// Is this the password, and not the recovery key?
    #[cfg(any(mobile, test))]
    pub fn is_password(&self, secret: &str) -> bool {
        let vault = unhex(&self.vault).and_then(|v| v.try_into().ok());
        vault.is_some_and(|v| self.password.open(PASSWORD, &v, secret).is_ok_and(|m| m.is_some()))
    }

    /// One that was damaged or changed, put right with what every encrypted file carries: the part for
    /// the recovery key. `secret` opened it.
    #[cfg(any(mobile, test))]
    pub fn rebuilt(&self, from: &Path, secret: &str) -> Res<(KeyFile, Keys)> {
        let keys = self.unlock(secret)?.ok_or(DAMAGED)?;
        let mut sealed = Vec::new();
        find_sealed(from, &mut sealed);
        let recovery = sealed.iter().find_map(|p| {
            Sealed::open(&keys, p).ok()?; // proves the whole front of the file
            let f = front(&mut File::open(p).ok()?).ok()?;
            Some(Wrap::from_bytes(&f.bytes[52..140]))
        });
        let recovery = recovery.ok_or(DAMAGED)?;
        let mut file = KeyFile { format: FORMAT, vault: hex(&keys.vault), recovery: recovery.clone(), turn: self.turn.min(1 << 40) + 1, ..self.clone() };
        if !file.is_password(secret) {
            file.password = Wrap::new(PASSWORD, &keys.vault, secret, &keys.master)?;
        }
        let keys = Keys { recovery, ..keys };
        file.proof = hex(ring::hmac::sign(&Self::signer(&keys), &file.signed()?).as_ref());
        Ok((file, keys))
    }

    /// This one was damaged or changed, and `good` is another copy that wasn't. `secret` opens this one.
    pub fn mended(&self, good: &KeyFile, keys: &Keys, secret: &str) -> Res<KeyFile> {
        let mut file = KeyFile { turn: self.turn.max(good.turn) + 1, ..good.clone() };
        if file.unlock(secret)?.is_none() {
            // The good copy is from before the password was changed.
            file.password = self.password.clone();
        }
        file.proof = hex(ring::hmac::sign(&Self::signer(keys), &file.signed()?).as_ref());
        Ok(file)
    }

    pub fn read(path: &Path) -> Res<KeyFile> {
        // (A real one is under a kilobyte.)
        let mut b = Vec::new();
        File::open(path).and_then(|f| f.take(64 * 1024).read_to_end(&mut b)).map_err(|e| io_err("Couldn't read", path, e))?;
        let k: KeyFile = serde_json::from_slice(&b).map_err(|_| format!("{} is damaged.", path.display()))?;
        if k.format > FORMAT {
            return Err(NEWER.into());
        }
        Ok(k)
    }

    /// The newest of the copies that can still be read. One damaged copy isn't the end of it.
    pub fn newest(paths: &[PathBuf]) -> Res<KeyFile> {
        let read: Vec<Res<KeyFile>> = paths.iter().map(|p| KeyFile::read(p)).collect();
        let first = read.iter().find_map(|r| r.as_ref().err().cloned());
        read.into_iter().flatten().max_by_key(|k| k.turn).ok_or_else(|| first.unwrap_or_else(|| "The vault's key file is missing.".into()))
    }

    /// The copy that `secret` opens, newest first, and the keys. One that's damaged or that someone
    /// changed only counts if there's nothing better. None if it opens none of them.
    pub fn unlock_any(paths: &[PathBuf], secret: &str) -> Res<Option<(KeyFile, Keys)>> {
        Ok(KeyFile::unlock_all(paths, secret)?.into_iter().next())
    }

    /// Every copy that `secret` opens, the best one first. They can be of different vaults.
    pub fn unlock_all(paths: &[PathBuf], secret: &str) -> Res<Vec<(KeyFile, Keys)>> {
        KeyFile::newest(paths)?; // says what's wrong if none can be read
        let mut all: Vec<KeyFile> = paths.iter().filter_map(|p| KeyFile::read(p).ok()).collect();
        all.sort_by_key(|k| std::cmp::Reverse(k.turn));
        all.dedup();
        let (mut good, mut second, mut bad, mut refused) = (Vec::new(), Vec::new(), None, false);
        for f in all {
            match f.unlock(secret) {
                Ok(Some(k)) if f.proven(&k) => good.push((f, k)),
                Ok(Some(k)) => second.push((f, k)),
                Ok(None) => refused = true,
                Err(e) => bad = bad.or(Some(e)),
            }
        }
        good.append(&mut second);
        match bad {
            Some(e) if good.is_empty() && !refused => Err(e),
            _ => Ok(good),
        }
    }

    pub fn turn(&self) -> u64 {
        self.turn
    }

    pub fn same_vault(&self, other: &KeyFile) -> bool {
        self.vault == other.vault
    }

    pub fn write(&self, path: &Path) -> Res<()> {
        write_whole(path, &serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?)?;
        // Read back: this is the one file that can't be made again.
        if KeyFile::read(path)? != *self {
            return Err(format!("{} wasn't saved properly.", path.display()));
        }
        Ok(())
    }
}

/// The most memory one picture may take. A tiny file can claim to be a picture of any size.
pub const LARGEST: u64 = if cfg!(mobile) { 1 << 28 } else { 1 << 30 };

fn partial(path: &Path) -> PathBuf {
    path.with_file_name(format!("{}.partial", path.file_name().unwrap_or_default().to_string_lossy()))
}

/// Gives a file its real name, and waits until that's on the disk too.
pub fn rename_flushed(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::rename(from, to)?;
    OpenOptions::new().write(true).open(to)?.sync_all()
}

#[cfg(not(windows))]
pub fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput));
    let (a, b) = (c(from)?, c(to)?);
    const NOREPLACE: libc::c_uint = 1;
    if unsafe { libc::syscall(libc::SYS_renameat2, libc::AT_FDCWD, a.as_ptr(), libc::AT_FDCWD, b.as_ptr(), NOREPLACE) } == 0 {
        return OpenOptions::new().write(true).open(to)?.sync_all();
    }
    let e = io::Error::last_os_error();
    // Not every storage can do that in one go. Then it's looked at first.
    if !matches!(e.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP)) {
        return Err(e);
    }
    if to.exists() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    rename_flushed(from, to)
}

/// The same, but never in another file's place, also not one that got there a moment ago.
#[cfg(windows)]
pub fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let wide = |p: &Path| -> Vec<u16> { std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()).as_os_str().encode_wide().chain([0]).collect() };
    let long = |p: &Path| {
        let w = wide(p);
        // Past 260 letters Windows wants to be told that it's meant.
        let start: Vec<u16> = w.iter().take(2).copied().collect();
        let slash = u16::from(b'\\');
        if w.len() < 248 || start == [slash, slash] { w } else { r"\\?\".encode_utf16().chain(w).collect() }
    };
    const WRITE_THROUGH: u32 = 8;
    if unsafe { windows_sys::Win32::Storage::FileSystem::MoveFileExW(long(from).as_ptr(), long(to).as_ptr(), WRITE_THROUGH) } == 0 {
        return Err(io::Error::last_os_error());
    }
    OpenOptions::new().write(true).open(to)?.sync_all()
}

/// Under a temporary name first and all the way onto the disk, so there's always a whole one.
pub fn write_whole(path: &Path, bytes: &[u8]) -> Res<()> {
    let tmp = partial(path);
    // If somebody left a link there, this would write into the file it leads to.
    let _ = std::fs::remove_file(&tmp);
    let go = || {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        rename_flushed(&tmp, path)
    };
    go().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        io_err("Couldn't save", path, e)
    })
}

/* ---------- pictures ---------- */

/// A small file sealed in one piece: covers, previews. Its name is part of the seal, so two can't
/// be swapped.
pub fn seal_picture(keys: &Keys, name: &str, plain: &[u8]) -> Res<Vec<u8>> {
    let nonce: [u8; 12] = random()?;
    let mut b = plain.to_vec();
    keys.aead("picture", name.as_bytes()).seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(PICTURE), &mut b).map_err(|_| "Couldn't seal a picture.")?;
    Ok([&PICTURE[..], &nonce, &b].concat())
}

pub fn open_picture(keys: &Keys, name: &str, sealed: &[u8]) -> Option<Vec<u8>> {
    let rest = sealed.strip_prefix(PICTURE)?;
    let nonce: [u8; 12] = rest.get(..12)?.try_into().ok()?;
    let mut b = rest[12..].to_vec();
    let n = keys.aead("picture", name.as_bytes()).open_in_place(Nonce::assume_unique_for_key(nonce), Aad::from(PICTURE), &mut b).ok()?.len();
    b.truncate(n);
    Some(b)
}

/* ---------- where things are ---------- */

/// The folder in the library that only exists in the vault. No disk can have one with this name, so nothing
/// that belongs in it is ever written as an ordinary file by mistake.
pub const SAFE: &str = if cfg!(windows) { "<Vault>" } else { "/<Vault>" };
/// The list of where things in it are, beside the key file, and the one before.
pub const PLACES: [&str; 2] = ["places.hzi", "places.old.hzi"];

/// Where the files are that were moved into the vault one by one. A sealed file never changes, so it only
/// knows where it was first. Without this list nothing is lost but the newer names and folders.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
pub struct Places {
    /// Goes up each time it's written. The newest one counts.
    pub turn: u64,
    /// Every folder in it, such as "Trips/Japan", also the empty ones.
    pub folders: Vec<String>,
    /// The ones that only show with the PIN.
    #[serde(default)]
    pub hidden: Vec<String>,
    /// A sealed file's name, and where it is: "Trips/Japan/sea.jpg".
    pub files: std::collections::BTreeMap<String, String>,
    /// Which of them were in the bin.
    #[serde(default)]
    pub bin: std::collections::BTreeSet<String>,
}

impl Places {
    /// The newest one in this vault folder that can be read.
    pub fn read(keys: &Keys, dir: &Path) -> Option<Places> {
        PLACES.iter().filter_map(|n| std::fs::read(dir.join(n)).ok()).filter_map(|b| serde_json::from_slice::<Places>(&open_picture(keys, "places", &b)?).ok()).max_by_key(|p| p.turn)
    }

    /// The same, but not being able to read what's there (the drive went away just now) isn't the same as there
    /// being nothing.
    pub fn look(keys: &Keys, dir: &Path) -> Res<Option<Places>> {
        for n in PLACES {
            match std::fs::read(dir.join(n)) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(format!("Couldn't read {}: {e}", dir.join(n).display())),
                _ => {}
            }
        }
        Ok(Places::read(keys, dir))
    }

    /// The same, but only the one that was written last. An error too if that one is damaged, or if only the one
    /// before it is there: what changed in between, nobody knows then.
    pub fn sure(keys: &Keys, dir: &Path) -> Res<Option<Places>> {
        let [now, old] = PLACES.map(|n| dir.join(n));
        match std::fs::read(&now) {
            Ok(b) => open_picture(keys, "places", &b).and_then(|b| serde_json::from_slice(&b).ok()).map(Some).ok_or_else(|| format!("{} is damaged.", now.display())),
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(format!("Couldn't read {}: {e}", now.display())),
            Err(_) if old.symlink_metadata().is_ok() => Err(format!("{} is missing.", now.display())),
            Err(_) => Ok(None),
        }
    }

    /// Do they say the same, whenever they were written?
    pub fn same(&self, other: &Places) -> bool {
        (&self.folders, &self.hidden, &self.files, &self.bin) == (&other.folders, &other.hidden, &other.files, &other.bin)
    }

    /// Written whole, with the one before kept, and read back.
    pub fn write(&self, keys: &Keys, dir: &Path) -> Res<()> {
        let [now, old] = PLACES.map(|n| dir.join(n));
        if let Ok(b) = std::fs::read(&now) {
            if open_picture(keys, "places", &b).is_some() {
                write_whole(&old, &b)?;
            }
        }
        write_whole(&now, &seal_picture(keys, "places", &serde_json::to_vec(self).map_err(|e| e.to_string())?)?)?;
        if Places::read(keys, dir).as_ref() == Some(self) { Ok(()) } else { Err(format!("{} wasn't written properly.", now.display())) }
    }
}

/// A path in the list, taken apart. Whatever it says, it can't lead anywhere else.
pub fn parts(path: &str) -> Vec<String> {
    path.split('/').filter(|p| !p.is_empty()).map(|p| if p.chars().all(|c| c == '.' || c == ' ') { "_".into() } else { p.chars().map(|c| if c == '\\' || c.is_control() { '_' } else { c }).collect() }).collect()
}

/* ---------- files ---------- */

/// What a sealed file says about itself, once it's open.
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Meta {
    /// Where it was, and the library folder it was in.
    pub path: String,
    #[serde(default)]
    pub root: String,
    pub size: u64,
    /// Milliseconds since 1970.
    pub mtime: i64,
    pub btime: Option<i64>,
    pub sha256: String,
}

fn nonce_of(chunk: u64) -> Nonce {
    let mut n = [0u8; 12];
    n[4..].copy_from_slice(&chunk.to_le_bytes());
    Nonce::assume_unique_for_key(n)
}

fn header(keys: &Keys, id: &[u8; 16], meta: &Meta, len: usize) -> Res<Vec<u8>> {
    let mut m = serde_json::to_vec(meta).map_err(|e| e.to_string())?;
    let mut h = Vec::with_capacity(len);
    h.extend(MAGIC);
    h.extend(FORMAT.to_le_bytes());
    h.extend((CHUNK as u32).to_le_bytes());
    h.extend(id);
    h.extend(keys.vault);
    h.extend((len as u32).to_le_bytes());
    h.extend(keys.recovery.bytes()?);
    let nonce: [u8; 12] = random()?;
    h.extend(nonce);
    h.extend(((m.len() + TAG) as u32).to_le_bytes());
    debug_assert_eq!(h.len(), FIXED);
    keys.aead("details", id).seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(&h), &mut m).map_err(|_| "Couldn't seal a file's details.")?;
    h.extend(m);
    if h.len() > len {
        return Err("This file's name is too long.".into());
    }
    h.resize(len, 0);
    Ok(h)
}

fn ms(t: io::Result<std::time::SystemTime>) -> Option<i64> {
    t.ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_millis() as i64)
}

/// Nobody can write to it, move it or delete it while it's open here.
pub fn open_held(path: &Path) -> io::Result<File> {
    let mut o = OpenOptions::new();
    o.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        o.share_mode(1); // others may read
    }
    o.open(path)
}

/// Opens a file that's about to be replaced or deleted: as long as it's open, nobody else can write to it,
/// but it can still go. Fails while another program has it open for writing.
pub fn open_still(path: &Path) -> io::Result<File> {
    let mut o = OpenOptions::new();
    o.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        o.share_mode(1 | 4); // others may read or delete it
    }
    o.open(path)
}

/// Reads into `buf` until it's full or the file ends.
pub(crate) fn fill(f: &mut (impl Read + ?Sized), buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// What a job that was told to stop says.
pub const STOPPED: &str = "stopped";

/// Seals `from` into a new file in `dir` and returns its name and details. `go` hears how many bytes
/// are done and says whether to carry on. What's written isn't proven yet: see `check`.
pub fn seal_file(keys: &Keys, from: &Path, root: &str, dir: &Path, go: &mut dyn FnMut(u64) -> bool) -> Res<(String, Meta)> {
    seal_as(keys, from, from, root, dir, go)
}

/// The same for a file that belongs somewhere else than where it is now: at `home`.
pub fn seal_as(keys: &Keys, from: &Path, home: &Path, root: &str, dir: &Path, go: &mut dyn FnMut(u64) -> bool) -> Res<(String, Meta)> {
    seal_told(keys, from, home, root, dir, go, &mut |_| Ok(()))
}

/// The same. `told` hears the name just before there's a file that has it.
pub fn seal_told(keys: &Keys, from: &Path, home: &Path, root: &str, dir: &Path, go: &mut dyn FnMut(u64) -> bool, told: &mut dyn FnMut(&str) -> Res<()>) -> Res<(String, Meta)> {
    let id: [u8; 16] = random()?;
    let name = format!("{}.{EXT}", hex(&id));
    let to = place(dir, &name);
    let tmp = to.with_extension("partial");
    let sealed = (|| {
        let read = |e| io_err("Couldn't read", from, e);
        let mut src = open_held(from).map_err(read)?;
        let info = src.metadata().map_err(read)?;
        let meta = Meta { path: home.to_string_lossy().into_owned(), root: root.into(), size: info.len(), mtime: ms(info.modified()).unwrap_or(0), btime: ms(info.created()), sha256: "0".repeat(64) };
        let meta = seal_into(keys, &id, &mut src, meta, from, &tmp, go)?;
        told(&name)?;
        Ok(meta)
    })();
    match sealed.and_then(|m| rename_flushed(&tmp, &to).map(|_| m).map_err(|e| io_err("Couldn't write to", dir, e))) {
        Ok(m) => Ok((name, m)),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            let _ = std::fs::remove_file(&to);
            Err(e)
        }
    }
}

/// A picture that only exists in memory, such as an edited one: `meta` says where it belongs.
pub fn seal_bytes(keys: &Keys, plain: &[u8], mut meta: Meta, dir: &Path) -> Res<(String, Meta)> {
    meta.size = plain.len() as u64;
    seal_read(keys, &mut io::Cursor::new(plain), meta, dir, &mut |_| true)
}

/// The same for what's read from anywhere: `meta.size` says how long it is.
pub fn seal_read(keys: &Keys, plain: &mut dyn Read, mut meta: Meta, dir: &Path, go: &mut dyn FnMut(u64) -> bool) -> Res<(String, Meta)> {
    let id: [u8; 16] = random()?;
    let name = format!("{}.{EXT}", hex(&id));
    let to = place(dir, &name);
    let tmp = to.with_extension("partial");
    // Room for the checksum, which is filled in at the end (as seal_file does).
    meta.sha256 = "0".repeat(64);
    let at = PathBuf::from(&meta.path);
    let sealed = seal_into(keys, &id, plain, meta, &at, &tmp, go);
    match sealed.and_then(|m| rename_flushed(&tmp, &to).map(|_| m).map_err(|e| io_err("Couldn't write to", dir, e))) {
        Ok(m) => Ok((name, m)),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            let _ = std::fs::remove_file(&to);
            Err(e)
        }
    }
}

fn seal_into(keys: &Keys, id: &[u8; 16], src: &mut dyn Read, mut meta: Meta, from: &Path, tmp: &Path, go: &mut dyn FnMut(u64) -> bool) -> Res<Meta> {
    let read = |e| io_err("Couldn't read", from, e);
    let write = |e| io_err("Couldn't write", tmp, e);
    let len = (FIXED + serde_json::to_vec(&meta).map_err(|e| e.to_string())?.len() + TAG).div_ceil(BLOCK) * BLOCK;
    if let Some(d) = tmp.parent() {
        std::fs::create_dir_all(d).map_err(write)?;
    }
    let mut out = OpenOptions::new().write(true).create_new(true).open(tmp).map_err(write)?;
    // The room is taken first, so a full disk shows now and not half-way.
    out.set_len(len as u64 + sealed_len(meta.size)).map_err(write)?;
    out.seek(SeekFrom::Start(len as u64)).map_err(write)?;
    let key = keys.aead("file", id);
    let mut sha = Context::new(&SHA256);
    const MANY: usize = 32;
    let mut buf = Zeroizing::new(vec![0u8; CHUNK * MANY]);
    let mut cooked = Vec::with_capacity(SEALED * MANY);
    let (mut chunk, mut done) = (0u64, 0u64);
    loop {
        let n = fill(src, &mut buf).map_err(read)?;
        if n == 0 {
            break;
        }
        sha.update(&buf[..n]);
        cooked.clear();
        for part in buf[..n].chunks_mut(CHUNK) {
            let tag = key.seal_in_place_separate_tag(nonce_of(chunk), Aad::empty(), part).map_err(|_| "Couldn't encrypt this file.")?;
            cooked.extend_from_slice(part);
            cooked.extend_from_slice(tag.as_ref());
            chunk += 1;
        }
        out.write_all(&cooked).map_err(write)?;
        done += n as u64;
        if !go(done) {
            return Err(STOPPED.into());
        }
    }
    if done != meta.size {
        return Err(format!("{} changed while it was being read.", from.display()));
    }
    meta.sha256 = hex(sha.finish().as_ref());
    // The front goes in last: a file without it was never finished.
    out.seek(SeekFrom::Start(0)).map_err(write)?;
    out.write_all(&header(keys, id, &meta, len)?).map_err(write)?;
    out.sync_all().map_err(write)?;
    Ok(meta)
}

/// An encrypted file that's as long as it says, with nothing in it.
#[cfg(test)]
pub fn seal_nothing(keys: &Keys, meta: &Meta, dir: &Path) -> Res<String> {
    let id: [u8; 16] = random()?;
    let name = format!("{}.{EXT}", hex(&id));
    let to = place(dir, &name);
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    let mut f = File::create(&to).unwrap();
    f.write_all(&header(keys, &id, meta, BLOCK)?).unwrap();
    f.set_len(BLOCK as u64 + sealed_len(meta.size)).unwrap();
    Ok(name)
}

fn sealed_len(size: u64) -> u64 {
    size + size.div_ceil(CHUNK as u64) * TAG as u64
}

/// Where a sealed file is: 256 folders, so none gets too full.
pub fn place(dir: &Path, name: &str) -> PathBuf {
    dir.join("files").join(name.get(..2).unwrap_or("00")).join(name)
}

/// The front of a sealed file: what can be read without any key.
struct Front {
    bytes: Vec<u8>,
    id: [u8; 16],
    vault: [u8; 16],
}

fn front(f: &mut File) -> Res<Front> {
    let bad = || "This isn't one of Hizou's encrypted files, or it's damaged.".to_string();
    let mut b = vec![0u8; BLOCK];
    f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    if fill(f, &mut b).map_err(|e| e.to_string())? < BLOCK || &b[..8] != MAGIC {
        return Err(bad());
    }
    let int = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
    if int(8) > FORMAT {
        return Err("This file was encrypted by a newer Hizou. Update Hizou to open it.".into());
    }
    let (chunk, len) = (int(12) as usize, int(48) as usize);
    if int(8) != FORMAT || chunk != CHUNK || len < BLOCK || len > 1 << 20 || len % BLOCK != 0 {
        return Err(bad());
    }
    let (id, vault) = (b[16..32].try_into().unwrap(), b[32..48].try_into().unwrap());
    b.resize(len, 0);
    if fill(f, &mut b[BLOCK..]).map_err(|e| e.to_string())? < len - BLOCK {
        return Err(bad());
    }
    Ok(Front { bytes: b, id, vault })
}

/// Do two sealed files start the same? That part is different in each one ever made, so this tells
/// quickly whether one is a copy of the other.
pub fn same_front(a: &Path, b: &Path) -> bool {
    let read = |p: &Path| File::open(p).ok().and_then(|mut f| front(&mut f).ok()).map(|f| f.bytes);
    read(a).is_some_and(|x| read(b) == Some(x))
}

/// The keys, from any one sealed file and the recovery key. Works with everything else gone.
pub fn keys_from_file(path: &Path, recovery: &str) -> Res<Option<Keys>> {
    let f = front(&mut File::open(path).map_err(|e| io_err("Couldn't read", path, e))?)?;
    let wrap = Wrap::from_bytes(&f.bytes[52..140]);
    Ok(wrap.open(RECOVERY, &f.vault, &plain(recovery))?.map(|master| Keys { master, vault: f.vault, recovery: wrap }))
}

/// A sealed file that's open for reading, from anywhere in it. Nothing decrypted touches the disk.
pub struct Sealed {
    f: File,
    id: [u8; 16],
    key: LessSafeKey,
    pub meta: Meta,
    start: u64,
    at: u64,
    /// The piece read last, opened.
    chunk: u64,
    piece: Zeroizing<Vec<u8>>,
}

impl Sealed {
    /// Only under its own name: otherwise somebody put one file in another's place.
    pub fn open(keys: &Keys, path: &Path) -> Res<Sealed> {
        let s = Sealed::open_any(keys, path)?;
        if path.file_stem().is_none_or(|n| !n.to_string_lossy().eq_ignore_ascii_case(&hex(&s.id))) {
            return Err(format!("{} holds another file than it should.", path.display()));
        }
        Ok(s)
    }

    /// Whatever it's called now.
    pub fn open_any(keys: &Keys, path: &Path) -> Res<Sealed> {
        let mut f = File::open(path).map_err(|e| io_err("Couldn't open", path, e))?;
        let h = front(&mut f)?;
        if h.vault != keys.vault {
            return Err("This file belongs to another vault.".into());
        }
        let damaged = || format!("{} is damaged.", path.display());
        let n = u32::from_le_bytes(h.bytes[FIXED - 4..FIXED].try_into().unwrap()) as usize;
        let mut m = h.bytes.get(FIXED..FIXED.saturating_add(n)).ok_or_else(damaged)?.to_vec();
        let nonce: [u8; 12] = h.bytes[FIXED - 16..FIXED - 4].try_into().unwrap();
        let m = keys.aead("details", &h.id).open_in_place(Nonce::assume_unique_for_key(nonce), Aad::from(&h.bytes[..FIXED]), &mut m).map_err(|_| damaged())?;
        let meta: Meta = serde_json::from_slice(m).map_err(|_| damaged())?;
        let start = h.bytes.len() as u64;
        if f.metadata().map_err(|e| e.to_string())?.len() != start + sealed_len(meta.size) {
            return Err(format!("{} isn't complete.", path.display()));
        }
        Ok(Sealed { f, id: h.id, key: keys.aead("file", &h.id), meta, start, at: 0, chunk: u64::MAX, piece: Zeroizing::new(Vec::new()) })
    }

    fn load(&mut self, chunk: u64) -> io::Result<()> {
        if self.chunk == chunk {
            return Ok(());
        }
        let size = (self.meta.size - chunk * CHUNK as u64).min(CHUNK as u64) as usize;
        self.chunk = u64::MAX;
        self.piece.resize(size + TAG, 0);
        self.f.seek(SeekFrom::Start(self.start + chunk * SEALED as u64))?;
        self.f.read_exact(&mut self.piece)?;
        self.key.open_in_place(nonce_of(chunk), Aad::empty(), &mut self.piece).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "this encrypted file is damaged"))?;
        self.piece.truncate(size);
        self.chunk = chunk;
        Ok(())
    }

    /// All of it, for pictures. Anything can call itself one, so what would fill the memory isn't read.
    pub fn all(&mut self) -> io::Result<Vec<u8>> {
        if self.meta.size > LARGEST {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "this file is too big for a picture"));
        }
        let mut out = Vec::with_capacity(self.meta.size as usize);
        self.at = 0;
        self.read_to_end(&mut out)?;
        Ok(out)
    }
}

impl Read for Sealed {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.at >= self.meta.size || buf.is_empty() {
            return Ok(0);
        }
        self.load(self.at / CHUNK as u64)?;
        let from = (self.at % CHUNK as u64) as usize;
        let n = buf.len().min(self.piece.len() - from);
        buf[..n].copy_from_slice(&self.piece[from..from + n]);
        self.at += n as u64;
        Ok(n)
    }
}

impl Seek for Sealed {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::Current(n) => self.at as i128 + n as i128,
            SeekFrom::End(n) => self.meta.size as i128 + n as i128,
        };
        self.at = u64::try_from(at).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "before the start"))?;
        Ok(self.at)
    }
}

/* ---------- proof ---------- */

/// Memory that starts where the disk wants it to.
struct Aligned {
    b: Vec<u8>,
    from: usize,
    len: usize,
}

impl Aligned {
    fn new(len: usize) -> Aligned {
        let b = vec![0u8; len + BLOCK];
        let from = b.as_ptr().align_offset(BLOCK);
        Aligned { b, from, len }
    }
    fn all(&mut self) -> &mut [u8] {
        &mut self.b[self.from..self.from + self.len]
    }
}

/// Straight from the disk, past whatever Windows still remembers of the file: what comes back is
/// what's really on it.
fn open_unbuffered(path: &Path) -> io::Result<File> {
    let mut o = OpenOptions::new();
    o.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        o.custom_flags(0x2000_0000 | 0x0800_0000); // FILE_FLAG_NO_BUFFERING, FILE_FLAG_SEQUENTIAL_SCAN
    }
    let f = o.open(path)?;
    // Android is asked to forget what it remembers of the file. It's on the storage already (sync_all).
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        unsafe { libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED) };
    }
    Ok(f)
}

/// Reading past Windows' memory only works in whole blocks, and the last one is short.
fn fill_blocks(f: &mut File, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        let k = f.read(&mut buf[n..])?;
        n += k;
        if k == 0 || k % BLOCK != 0 {
            break;
        }
    }
    Ok(n)
}

/// Reads a whole sealed file back from the disk and opens every piece. Right only if each one is
/// unchanged and together they're exactly the file that went in.
pub fn check(keys: &Keys, path: &Path, go: &mut dyn FnMut(u64) -> bool) -> Res<Meta> {
    let s = Sealed::open(keys, path)?;
    let damaged = || format!("{} is damaged.", path.display());
    let mut f = open_unbuffered(path).map_err(|e| io_err("Couldn't read", path, e))?;
    let mut disk = Aligned::new(4 * 1024 * 1024);
    let mut sha = Context::new(&SHA256);
    let mut piece = Zeroizing::new(Vec::with_capacity(SEALED));
    let (mut chunk, mut done, mut skip) = (0u64, 0u64, s.start as usize);
    let mut open = |piece: &mut Vec<u8>, done: &mut u64| -> Res<()> {
        let n = s.key.open_in_place(nonce_of(chunk), Aad::empty(), piece).map_err(|_| damaged())?.len();
        sha.update(&piece[..n]);
        (chunk, *done) = (chunk + 1, *done + n as u64);
        piece.clear();
        Ok(())
    };
    loop {
        let n = fill_blocks(&mut f, disk.all()).map_err(|e| io_err("Couldn't read", path, e))?;
        let cut = skip.min(n);
        skip -= cut;
        let mut rest = &disk.all()[cut..n];
        while !rest.is_empty() {
            let take = (SEALED - piece.len()).min(rest.len());
            piece.extend_from_slice(&rest[..take]);
            rest = &rest[take..];
            if piece.len() == SEALED {
                open(&mut piece, &mut done)?;
            }
        }
        if !go(done) {
            return Err(STOPPED.into());
        }
        if n < disk.len {
            break;
        }
    }
    if !piece.is_empty() {
        open(&mut piece, &mut done)?;
    }
    if done != s.meta.size || hex(sha.finish().as_ref()) != s.meta.sha256 {
        return Err(damaged());
    }
    Ok(s.meta)
}

/// The SHA-256 of an ordinary file, from where it is now to its end.
pub fn sha256(f: &mut File, go: &mut dyn FnMut(u64) -> bool) -> Res<String> {
    let mut sha = Context::new(&SHA256);
    let mut buf = vec![0u8; 1 << 20];
    let mut done = 0;
    loop {
        let n = fill(f, &mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(hex(sha.finish().as_ref()));
        }
        sha.update(&buf[..n]);
        done += n as u64;
        if !go(done) {
            return Err(STOPPED.into());
        }
    }
}

/// The same, read from the disk itself and not from what Windows remembers of it.
pub(crate) fn sha256_on_disk(path: &Path) -> Res<String> {
    let mut f = open_unbuffered(path).map_err(|e| io_err("Couldn't read", path, e))?;
    let mut disk = Aligned::new(4 * 1024 * 1024);
    let mut sha = Context::new(&SHA256);
    loop {
        let n = fill_blocks(&mut f, disk.all()).map_err(|e| io_err("Couldn't read", path, e))?;
        sha.update(&disk.all()[..n]);
        if n < disk.len {
            return Ok(hex(sha.finish().as_ref()));
        }
    }
}

/// What an ordinary file is called until it's whole. The real name with something added could be too
/// long for Windows.
pub const UNFINISHED: &str = ".hizou-";

pub fn unfinished(beside: &Path) -> Res<PathBuf> {
    Ok(beside.with_file_name(format!("{UNFINISHED}{}.partial", hex(&random::<8>()?))))
}

/// Writes the ordinary file back to `to`, which mustn't exist yet, and reads it again to be sure.
pub fn unseal_file(keys: &Keys, from: &Path, to: &Path, go: &mut dyn FnMut(u64) -> bool) -> Res<Meta> {
    unseal(Sealed::open(keys, from)?, from, to, go)
}

pub fn unseal(mut s: Sealed, from: &Path, to: &Path, go: &mut dyn FnMut(u64) -> bool) -> Res<Meta> {
    let tmp = unfinished(to)?;
    let made = unseal_into(&mut s, from, &tmp, go).and_then(|_| {
        // Renaming would replace a file that's there.
        if to.exists() {
            return Err(format!("{} is there already.", to.display()));
        }
        move_new(&tmp, to).map_err(|e| io_err("Couldn't write", to, e))
    });
    if made.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    made.map(|_| s.meta.clone())
}

fn unseal_into(s: &mut Sealed, from: &Path, tmp: &Path, go: &mut dyn FnMut(u64) -> bool) -> Res<()> {
    let write = |e| io_err("Couldn't write", tmp, e);
    if let Some(d) = tmp.parent() {
        std::fs::create_dir_all(d).map_err(write)?;
    }
    let mut out = OpenOptions::new().write(true).create_new(true).open(tmp).map_err(write)?;
    out.set_len(s.meta.size).map_err(write)?;
    let mut buf = Zeroizing::new(vec![0u8; 1 << 20]);
    let mut done = 0;
    loop {
        let n = fill(s, &mut buf).map_err(|e| io_err("Couldn't read", from, e))?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).map_err(write)?;
        done += n as u64;
        if !go(done) {
            return Err(STOPPED.into());
        }
    }
    let when = std::time::UNIX_EPOCH + std::time::Duration::from_millis(s.meta.mtime.max(0) as u64);
    let _ = out.set_modified(when);
    out.sync_all().map_err(write)?;
    drop(out);
    if sha256_on_disk(tmp)? != s.meta.sha256 {
        return Err(format!("{} wasn't written properly.", tmp.display()));
    }
    Ok(())
}

/// Every sealed file in a folder and below.
pub fn find_sealed(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() => find_sealed(&p, out),
            Ok(t) if t.is_file() && p.extension().is_some_and(|x| x == EXT) => out.push(p),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hizou-vault-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn go(_: u64) -> bool {
        true
    }
    fn noise(n: usize) -> Vec<u8> {
        let mut x = 7u64;
        (0..n)
            .map(|_| {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (x >> 33) as u8
            })
            .collect()
    }

    #[test]
    fn files_of_every_size_come_back() {
        let d = temp("sizes");
        let (_, keys) = KeyFile::create("a good password", "AAAA").unwrap();
        for n in [0, 1, 15, CHUNK - 1, CHUNK, CHUNK + 1, 3 * CHUNK, 4 * 1024 * 1024 - 4096, 5_000_001] {
            let (from, data) = (d.join("ひみつ #1.mp4"), noise(n));
            std::fs::write(&from, &data).unwrap();
            let (name, meta) = seal_file(&keys, &from, "", &d, &mut go).unwrap();
            let at = place(&d, &name);
            assert_eq!(meta.size as usize, n);
            assert_eq!(check(&keys, &at, &mut go).unwrap(), meta, "{n}");
            let mut s = Sealed::open(&keys, &at).unwrap();
            assert!(s.all().unwrap() == data);
            // from anywhere in it
            for (at, len) in [(0, 10), (CHUNK as u64 - 3, 9), (n as u64 / 2, 70_000), (n as u64, 5), (n as u64 + 9, 5)] {
                s.seek(SeekFrom::Start(at)).unwrap();
                let mut b = vec![0; len];
                let got = fill(&mut s, &mut b).unwrap();
                let want = data.get(at as usize..).unwrap_or_default();
                assert!(b[..got] == want[..want.len().min(len)]);
            }
            let back = d.join("back.mp4");
            unseal_file(&keys, &at, &back, &mut go).unwrap();
            assert!(std::fs::read(&back).unwrap() == data);
            assert!(unseal_file(&keys, &at, &back, &mut go).is_err(), "never over another file");
            assert!(std::fs::read(&back).unwrap() == data);
            std::fs::remove_file(back).unwrap();
            // Neither the name nor the content can be seen from outside.
            let raw = std::fs::read(&at).unwrap();
            let name = "ひみつ".as_bytes();
            assert!(!raw.windows(name.len()).any(|w| w == name));
            assert!(n < 64 || !raw.windows(32).any(|w| w == &data[..32]));
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn any_change_is_noticed() {
        let d = temp("change");
        let (_, keys) = KeyFile::create("a good password", "AAAA").unwrap();
        std::fs::write(d.join("a"), noise(200_000)).unwrap();
        let (name, _) = seal_file(&keys, &d.join("a"), "", &d, &mut go).unwrap();
        let at = place(&d, &name);
        let good = std::fs::read(&at).unwrap();
        let used = FIXED + u32::from_le_bytes(good[FIXED - 4..FIXED].try_into().unwrap()) as usize;
        for i in (0..used).step_by(7).chain((4096..good.len()).step_by(9973)).chain([good.len() - 1]) {
            let mut b = good.clone();
            b[i] ^= 1;
            std::fs::write(&at, &b).unwrap();
            assert!(check(&keys, &at, &mut go).is_err(), "byte {i}");
        }
        // cut short, made longer, two pieces swapped
        std::fs::write(&at, &good[..good.len() - 1]).unwrap();
        assert!(check(&keys, &at, &mut go).is_err());
        std::fs::write(&at, [&good[..], &[0]].concat()).unwrap();
        assert!(check(&keys, &at, &mut go).is_err());
        let mut b = good.clone();
        let (x, y) = (b[4096..4096 + SEALED].to_vec(), b[4096 + SEALED..4096 + 2 * SEALED].to_vec());
        b[4096..4096 + SEALED].copy_from_slice(&y);
        b[4096 + SEALED..4096 + 2 * SEALED].copy_from_slice(&x);
        std::fs::write(&at, &b).unwrap();
        assert!(check(&keys, &at, &mut go).is_err());
        std::fs::write(&at, &good).unwrap();
        assert!(check(&keys, &at, &mut go).is_ok());
        // another vault's keys
        let (_, other) = KeyFile::create("a good password", "AAAA").unwrap();
        assert!(Sealed::open(&other, &at).is_err());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn stopping_leaves_nothing_behind() {
        let d = temp("stop");
        let (_, keys) = KeyFile::create("a good password", "AAAA").unwrap();
        std::fs::write(d.join("a"), noise(6_000_000)).unwrap();
        assert_eq!(seal_file(&keys, &d.join("a"), "", &d, &mut |_| false).unwrap_err(), STOPPED);
        assert!(std::fs::read_dir(d.join("files")).unwrap().flatten().all(|e| std::fs::read_dir(e.path()).unwrap().count() == 0));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_password_and_the_recovery_key_both_open_it() {
        let d = temp("keys");
        let rec = new_recovery_key().unwrap();
        assert_eq!(rec.len(), 29);
        let (file, keys) = KeyFile::create("a good password", &rec).unwrap();
        let same = |k: Option<Keys>| k.is_some_and(|k| k.master == keys.master);
        assert!(same(file.unlock("a good password").unwrap()));
        assert!(same(file.unlock(&rec).unwrap()));
        assert!(same(file.unlock(&rec.to_lowercase().replace('-', " ").replace('0', "o").replace('1', "l")).unwrap()));
        for wrong in ["", "A good password", "a good password ", &rec[..28], "0000-0000-0000-0000-0000-0000"] {
            assert!(file.unlock(wrong).unwrap().is_none(), "{wrong}");
        }
        // A new password: the old one stops working, the recovery key doesn't.
        let newer = file.with_password(&keys, "another password").unwrap();
        assert!(newer.unlock("a good password").unwrap().is_none());
        assert!(same(newer.unlock("another password").unwrap()) && same(newer.unlock(&rec).unwrap()));
        // Several copies: the newest readable one counts.
        let at: Vec<PathBuf> = ["1", "2", "3", "4"].map(|n| d.join(n)).to_vec();
        file.write(&at[0]).unwrap();
        newer.write(&at[1]).unwrap();
        std::fs::write(&at[2], b"{ broken").unwrap();
        assert_eq!(KeyFile::newest(&at).unwrap(), newer);
        assert!(KeyFile::newest(&at[2..]).is_err());
        // One sealed file and the recovery key are enough.
        std::fs::write(d.join("a"), b"hello").unwrap();
        let (name, _) = seal_file(&keys, &d.join("a"), "", &d, &mut go).unwrap();
        let k = keys_from_file(&place(&d, &name), &rec).unwrap().unwrap();
        assert_eq!(Sealed::open(&k, &place(&d, &name)).unwrap().all().unwrap(), b"hello");
        assert!(keys_from_file(&place(&d, &name), "wrong").unwrap().is_none());
        std::fs::remove_dir_all(d).unwrap();
    }

    // A recovery drill without creating a key file or changing a real password.
    #[test]
    fn password_rotation_keeps_the_recovery_route_and_rejects_wrong_keys() {
        let code = new_recovery_key().unwrap();
        let (old, keys) = KeyFile::create("First example", &code).unwrap();
        let next = old.with_password(&keys, "Second example").unwrap();
        let data = seal_picture(&keys, "places", b"Sample").unwrap();
        assert_ne!(data, seal_picture(&keys, "places", b"Sample").unwrap());
        assert!(next.unlock("First example").unwrap().is_none());
        assert!(old.unlock("Second example").unwrap().is_none());
        for secret in ["Second example", &code] {
            let reopened = next.unlock(secret).unwrap().unwrap();
            assert_eq!(open_picture(&reopened, "places", &data).unwrap(), b"Sample");
        }
        let (_, other) = KeyFile::create("Second example", &new_recovery_key().unwrap()).unwrap();
        assert!(open_picture(&other, "places", &data).is_none());
        assert!(open_picture(&keys, "beside", &data).is_none());
        for cut in [0, 1, 11, data.len() - 1] {
            assert!(open_picture(&keys, "places", &data[..cut]).is_none());
        }
        assert!(stretch(b"x", &[0; 16], [u32::MAX, 1, 1]).is_err());
    }

    #[test]
    fn pictures_come_back_under_their_own_name_only() {
        let (_, keys) = KeyFile::create("a good password", "AAAA").unwrap();
        let mut b = seal_picture(&keys, "cover/1.jpg", b"a cover").unwrap();
        assert_eq!(open_picture(&keys, "cover/1.jpg", &b).unwrap(), b"a cover");
        assert!(open_picture(&keys, "cover/2.jpg", &b).is_none());
        b[25] ^= 1;
        assert!(open_picture(&keys, "cover/1.jpg", &b).is_none());
        assert!(open_picture(&keys, "cover/1.jpg", b"short").is_none());
    }
}
