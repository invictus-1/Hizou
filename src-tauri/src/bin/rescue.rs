//! Hizou Rescue: gets files out of a vault without Hizou.
//!
//! It only needs the vault folder (or the backup of it) and the password or the recovery key. It
//! never changes anything in the vault, never goes online, and shares nothing with the app but
//! vault.rs, so whatever happens to Hizou or its library, this still works.
//!
//! Without arguments it asks. `hizou-rescue <vault folder> <where to put the files>` only asks for
//! the password. `hizou-rescue <vault folder> --practise` is how Hizou has it practise: every file is opened and
//! checked in memory, nothing is written, and it only answers with numbers.

#[allow(dead_code)]
#[path = "../vault.rs"]
mod vault;

use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};
use std::path::{Component, Path, PathBuf, Prefix};
use vault::{KeyFile, Keys, Sealed};

fn ask(what: &str) -> String {
    print!("{what}\n> ");
    let _ = io::stdout().flush();
    let mut s = String::new();
    if io::stdin().lock().read_line(&mut s).unwrap_or(0) == 0 {
        std::process::exit(1); // nobody there to answer
    }
    s.trim_end_matches(['\r', '\n']).to_string()
}

/// Asks without showing what's typed.
fn ask_secret(what: &str) -> String {
    use windows_sys::Win32::System::Console::{GetConsoleMode, GetStdHandle, SetConsoleMode, ENABLE_ECHO_INPUT, STD_INPUT_HANDLE};
    let (h, mut mode) = (unsafe { GetStdHandle(STD_INPUT_HANDLE) }, 0);
    let console = unsafe { GetConsoleMode(h, &mut mode) } != 0;
    if console {
        unsafe { SetConsoleMode(h, mode & !ENABLE_ECHO_INPUT) };
    }
    let s = ask(what);
    if console {
        unsafe { SetConsoleMode(h, mode) };
        println!();
    }
    s
}

/// A folder someone pasted or dragged in, maybe with quotes around it.
fn folder(s: &str) -> PathBuf {
    PathBuf::from(s.trim().trim_matches('"'))
}

/// One plain name that can't lead anywhere else, whatever the vault says.
fn name(n: &std::ffi::OsStr) -> String {
    let n: String = n.to_string_lossy().chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    if n.chars().all(|c| c == '.' || c == ' ') { "_".into() } else { n }
}

/// `E:\Art\a.png` goes to `<to>\E\Art\a.png`, so everything is easy to find and nothing collides.
fn target(to: &Path, was: &str) -> PathBuf {
    let mut out = to.to_path_buf();
    for c in Path::new(was).components() {
        match c {
            Component::Prefix(p) => match p.kind() {
                Prefix::Disk(d) | Prefix::VerbatimDisk(d) => out.push((d as char).to_string()),
                Prefix::UNC(a, b) | Prefix::VerbatimUNC(a, b) => {
                    out.push(name(a));
                    out.push(name(b));
                }
                _ => {}
            },
            Component::Normal(n) => out.push(name(n)),
            _ => {} // nothing leads out of the folder
        }
    }
    out
}

/// Where a file goes: where the vault's own list says it is now, or else where it says itself it was first.
/// What was moved into the vault one by one is in a folder called "Vault".
fn place(to: &Path, list: &BTreeMap<String, String>, file: &Path, was: &str) -> PathBuf {
    let own = file.file_name().and_then(|n| list.get(&n.to_string_lossy().to_lowercase())).cloned();
    let first = || was.trim_start_matches('/').strip_prefix("<Vault>").filter(|r| r.starts_with(['/', '\\'])).map(|r| if was.starts_with('/') { r.to_string() } else { r.replace('\\', "/") });
    match own.or_else(first) {
        Some(p) => vault::parts(&p).iter().fold(to.join("Vault"), |d, n| d.join(name(std::ffi::OsStr::new(n)))),
        None => target(to, was),
    }
}

/// The newest list in the vault folder, and in every folder of it that was dragged in with it.
fn places(from: &Path, files: &[PathBuf], keys: &Keys) -> BTreeMap<String, String> {
    // <vault>/files/ab/ab12.hzv
    let mut dirs: Vec<PathBuf> = files.iter().filter_map(|f| f.ancestors().nth(3).map(Path::to_path_buf)).chain([from.to_path_buf()]).collect();
    dirs.sort();
    dirs.dedup();
    let mut all: Vec<vault::Places> = dirs.iter().filter_map(|d| vault::Places::read(keys, d)).collect();
    all.sort_by_key(|p| p.turn);
    all.into_iter().flat_map(|p| p.files).collect()
}

/// Where a file has the name of a folder that's needed, the folder is called "name (2)", every time the same.
fn around(to: &Path, out: &Path) -> PathBuf {
    let (Ok(rest), Some(last)) = (out.strip_prefix(to), out.file_name()) else { return out.to_path_buf() };
    let dirs = rest.parent().into_iter().flat_map(Path::components).fold(to.to_path_buf(), |d, c| {
        let first = d.join(c);
        let name = c.as_os_str().to_string_lossy().into_owned();
        if first.is_file() { (2..).map(|n| d.join(format!("{name} ({n})"))).find(|p| !p.is_file()).unwrap_or(first) } else { first }
    });
    dirs.join(last)
}

/// Nothing is ever overwritten.
fn free(p: PathBuf) -> PathBuf {
    let (stem, ext) = (p.file_stem().unwrap_or_default().to_string_lossy().into_owned(), p.extension().map_or(String::new(), |e| format!(".{}", e.to_string_lossy())));
    (2..).map(|n| p.with_file_name(format!("{stem} ({n}){ext}"))).find(|p| !p.exists()).unwrap_or(p)
}

fn unlock(from: &Path, files: &[PathBuf], secret: &str) -> Result<Option<Keys>, String> {
    let key = [from.join(vault::KEY_FILE), from.join("library").join(vault::KEY_FILE)];
    if let Ok(Some((_, k))) = KeyFile::unlock_any(&key, secret) {
        return Ok(Some(k));
    }
    // Without a key file, every encrypted file can still be opened with the recovery key.
    if vault::plain(secret).len() == 24 {
        for f in files.iter().take(20) {
            if let Ok(Some(k)) = vault::keys_from_file(f, secret) {
                return Ok(Some(k));
            }
        }
    }
    Ok(None)
}

/// For Hizou (secure.rs, `practise`), which reads this line by line. The first line that comes in is the password or
/// the recovery key. No name of a file is ever said.
fn practise(from: &Path, secret: &str, out: &mut dyn Write) -> io::Result<()> {
    let mut files = Vec::new();
    vault::find_sealed(from, &mut files);
    writeln!(out, "files {}", files.len())?;
    let keys = match unlock(from, &files, secret) {
        Ok(None) if secret != secret.trim() => unlock(from, &files, secret.trim()),
        k => k,
    };
    let Ok(Some(keys)) = keys else { return writeln!(out, "wrong") };
    writeln!(out, "open")?;
    let list = places(from, &files, &keys);
    for f in &files {
        // As it would be saved, only that what comes out isn't kept. (`check` also wants its first name.)
        let whole = Sealed::open_any(&keys, f).and_then(|s| {
            place(Path::new("X:\\"), &list, f, &s.meta.path);
            vault::check(&keys, f, &mut |_| true)
        });
        match whole {
            Ok(m) => writeln!(out, "good {}", m.size)?,
            Err(_) => writeln!(out, "bad")?,
        }
        out.flush()?;
    }
    writeln!(out, "end")
}

fn run() -> Result<bool, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [from, how] = &args[..] {
        if how == "--practise" {
            let mut secret = String::new();
            io::stdin().lock().read_line(&mut secret).map_err(|e| e.to_string())?;
            return practise(Path::new(from), secret.trim_end_matches(['\r', '\n']), &mut io::stdout()).map(|_| true).map_err(|e| e.to_string());
        }
    }
    println!("Hizou Rescue\n\nThis gets your files out of a Hizou vault, without Hizou. Nothing in the vault is changed.\n");
    let from = match args.first() {
        Some(a) => folder(a),
        None => folder(&ask("Which folder is the vault in, or the backup of it? You can drag it into this window.")),
    };
    let mut files = Vec::new();
    vault::find_sealed(&from, &mut files);
    if files.is_empty() {
        return Err(format!("There are no encrypted files in {}.", from.display()));
    }
    println!("Found {} encrypted files.\n", files.len());
    let to = match args.get(1) {
        Some(a) => folder(a),
        None => folder(&ask("Where should the files go? Choose a folder on a drive with enough room.")),
    };
    if !to.is_absolute() {
        return Err("Give the whole path of the folder, such as D:\\Rescued.".into());
    }
    std::fs::create_dir_all(&to).map_err(|e| format!("Couldn't create {}: {e}", to.display()))?;
    let keys = loop {
        let secret = ask_secret("Your password or your recovery key (what you type isn't shown):");
        println!("One moment...");
        // A password may begin or end with a space. More often one slipped in by accident.
        let exact = secret.trim_end_matches(['\r', '\n']);
        let found = match unlock(&from, &files, exact)? {
            None if exact != exact.trim() => unlock(&from, &files, exact.trim())?,
            k => k,
        };
        match found {
            Some(k) => break k,
            None => println!("That doesn't open this vault. Try again.\n"),
        }
    };
    let list = places(&from, &files, &keys);
    let (mut done, mut there, mut bad) = (0, 0, Vec::new());
    for (n, f) in files.iter().enumerate() {
        let one = || -> Result<bool, String> {
            let s = Sealed::open_any(&keys, f)?;
            let meta = s.meta.clone();
            let mut out = around(&to, &place(&to, &list, f, &meta.path));
            println!("{}/{}  {}", n + 1, files.len(), out.display());
            if out.is_dir() {
                out = free(out); // a folder has its name
            } else if out.exists() {
                let mut old = std::fs::File::open(&out).map_err(|e| e.to_string())?;
                if vault::sha256(&mut old, &mut |_| true)? == meta.sha256 {
                    return Ok(false); // from an earlier time
                }
                out = free(out);
            }
            vault::unseal(s, f, &out, &mut |_| true).map(|_| true)
        };
        match one() {
            Ok(true) => done += 1,
            Ok(false) => there += 1,
            Err(e) => {
                println!("    {e}");
                bad.push(format!("{}: {e}", f.display()));
            }
        }
    }
    println!("\n{done} files are back{}.", if there > 0 { format!(", and {there} were there already") } else { String::new() });
    if !bad.is_empty() {
        println!("{} couldn't be opened:", bad.len());
        bad.iter().for_each(|b| println!("  {b}"));
    }
    Ok(bad.is_empty())
}

fn main() {
    let good = run().unwrap_or_else(|e| {
        println!("\n{e}");
        false
    });
    if std::env::args().len() < 3 {
        ask("\nPress Enter to close.");
    }
    std::process::exit(i32::from(!good));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made on the day the format was introduced. Every version of Hizou has to open it: if this
    /// fails, people's files are lost to them. Never change the sample to make it pass.
    #[test]
    fn an_old_vault_still_opens() {
        let old = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/vault-1");
        let mut files = Vec::new();
        vault::find_sealed(&old, &mut files);
        assert_eq!(files.len(), 2);
        let key = [old.join(vault::KEY_FILE)];
        let k = KeyFile::newest(&key).unwrap();
        assert!(k.unlock("not the password").unwrap().is_none());
        assert!(k.proven(&k.unlock("the sample's password").unwrap().unwrap()));
        let keys = [k.unlock("the sample's password").unwrap().unwrap(), k.unlock("abcd efgh jkmn pqrs tvwx yz01").unwrap().unwrap(), vault::keys_from_file(&files[0], "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01").unwrap().unwrap()];
        for k in &keys {
            let mut all: Vec<(String, Vec<u8>)> = files.iter().map(|f| Sealed::open(k, f).unwrap()).map(|mut s| (s.meta.path.clone(), s.all().unwrap())).collect();
            all.sort();
            assert_eq!(all[0], (r"C:\Users\Public\sample\long.mp4".into(), (0..150_000u32).map(|i| (i % 251) as u8).collect()));
            assert_eq!(all[1], (r"C:\Users\Public\sample\絵.png".into(), b"a small picture".to_vec()));
            assert_eq!(vault::open_picture(k, "cover/1.jpg", &std::fs::read(old.join("cover-1.hzp")).unwrap()).unwrap(), b"a cover");
            files.iter().for_each(|f| drop(vault::check(k, f, &mut |_| true).unwrap()));
        }
    }

    /// The practice says how many can be opened, writes nothing, and names nothing.
    #[test]
    fn a_practice_reads_everything_and_writes_nothing() {
        let (old, to) = (Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/vault-1"), std::env::temp_dir().join(format!("hizou-practice-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&to);
        let mut files = Vec::new();
        vault::find_sealed(&old, &mut files);
        std::fs::create_dir_all(&to).unwrap();
        for f in files.iter().chain([&old.join(vault::KEY_FILE)]) {
            let copy = to.join(f.strip_prefix(&old).unwrap());
            std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
            std::fs::copy(f, copy).unwrap();
        }
        fn all(d: &Path) -> Vec<(PathBuf, Vec<u8>)> {
            let mut v: Vec<_> = std::fs::read_dir(d).unwrap().flatten().flat_map(|e| if e.path().is_dir() { all(&e.path()) } else { vec![(e.path(), std::fs::read(e.path()).unwrap())] }).collect();
            v.sort();
            v
        }
        let say = |secret: &str| {
            let mut out = Vec::new();
            practise(&to, secret, &mut out).unwrap();
            let mut l: Vec<String> = String::from_utf8(out).unwrap().lines().map(String::from).collect();
            l.sort(); // (the folder's order is Windows' own)
            l
        };
        let before = all(&to);
        let good = ["end", "files 2", "good 15", "good 150000", "open"];
        assert_eq!(say("the sample's password"), good);
        assert_eq!(say(" the sample's password "), good);
        assert_eq!(say("ABCD-EFGH-JKMN-PQRS-TVWX-YZ01"), good);
        assert_eq!(say("not the password"), ["files 2", "wrong"]);
        assert!(all(&to) == before, "nothing is written and nothing changed");
        // The key file is gone: only the recovery key opens it.
        std::fs::remove_file(to.join(vault::KEY_FILE)).unwrap();
        assert_eq!(say("the sample's password"), ["files 2", "wrong"]);
        assert_eq!(say("ABCD-EFGH-JKMN-PQRS-TVWX-YZ01"), good);
        // One byte is another one.
        let small = before.iter().filter(|f| f.0.extension().is_some_and(|x| x == vault::EXT)).min_by_key(|f| f.1.len()).unwrap();
        let mut b = small.1.clone();
        *b.last_mut().unwrap() ^= 1;
        std::fs::write(&small.0, b).unwrap();
        assert_eq!(say("ABCD-EFGH-JKMN-PQRS-TVWX-YZ01"), ["bad", "end", "files 2", "good 150000", "open"]);
        std::fs::remove_dir_all(to).unwrap();
    }

    #[test]
    fn what_was_moved_into_the_vault_is_in_its_folders() {
        let list = BTreeMap::from([("ab.hzv".to_string(), "Trips/Japan/sea.jpg".to_string()), ("cd.hzv".into(), "../../evil/C:/x?.png".into())]);
        let p = |file: &str, was: &str| place(Path::new(r"D:\Out"), &list, Path::new(file), was);
        assert_eq!(p(r"V:\files\ab\AB.hzv", r"<Vault>\sea.jpg"), Path::new(r"D:\Out\Vault\Trips\Japan\sea.jpg"));
        assert_eq!(p(r"V:\files\ab\AB.hzv", r"C:\Pics\sea.jpg"), Path::new(r"D:\Out\Vault\Trips\Japan\sea.jpg"));
        assert_eq!(p("cd.hzv", "x"), Path::new(r"D:\Out\Vault\_\_\evil\C_\x_.png"));
        // Not in the list, from a PC and from a phone
        assert_eq!(p("ef.hzv", r"<Vault>\Old\sea.jpg"), Path::new(r"D:\Out\Vault\Old\sea.jpg"));
        assert_eq!(p("ef.hzv", r"/<Vault>/Old/a\b.jpg"), Path::new(r"D:\Out\Vault\Old\a_b.jpg"));
        assert_eq!(p("ef.hzv", r"E:\Art\a.png"), Path::new(r"D:\Out\E\Art\a.png"));
    }

    #[test]
    fn a_folder_named_like_a_file_is_no_obstacle() {
        let to = std::env::temp_dir().join(format!("hizou-rescue-same-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&to);
        std::fs::create_dir_all(to.join("Vault/a.png")).unwrap();
        std::fs::write(to.join("Vault/sea.png"), b"a file").unwrap();
        assert_eq!(around(&to, &to.join("Vault/sea.png/x.png")), to.join("Vault").join("sea.png (2)").join("x.png"));
        assert_eq!(around(&to, &to.join("Vault/sea.png")), to.join("Vault/sea.png"));
        assert_eq!(free(to.join("Vault/a.png")), to.join("Vault/a (2).png"));
        std::fs::remove_dir_all(to).unwrap();
    }
    #[test]
    fn files_go_where_they_belong() {
        let t = |p: &str| target(Path::new(r"D:\Out"), p);
        assert_eq!(t(r"E:\Art\a.png"), Path::new(r"D:\Out\E\Art\a.png"));
        assert_eq!(t(r"\\nas\pics\a.png"), Path::new(r"D:\Out\nas\pics\a.png"));
        assert_eq!(t(r"C:\..\..\Windows\a.png"), Path::new(r"D:\Out\C\Windows\a.png"));
        // Made up by someone else, to write where it shouldn't
        assert_eq!(t(r"\\..\..\Users\Public\evil.bat"), Path::new(r"D:\Out\_\_\Users\Public\evil.bat"));
        assert_eq!(t(r"X:\C:\evil.dll"), Path::new(r"D:\Out\X\C_\evil.dll"));
        assert_eq!(t(r"X:\a.png:hidden"), Path::new(r"D:\Out\X\a.png_hidden"));
    }
}
