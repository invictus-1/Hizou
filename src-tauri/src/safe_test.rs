use super::*;
use crate::vault::KeyFile;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

/// Only one at a time: `MOVING` is there once for the whole program.
/// The power goes, without a word: other tests count the crashes that are noted.
pub fn power(goes: bool) {
    if goes {
        std::panic::resume_unwind(Box::new(()));
    }
}
pub static TURN: Mutex<()> = Mutex::new(());
const QUIET: Go = Go { say: &|_, _| {}, stop: &|| false };
const PASSWORD: &str = "a good password";

struct Set {
    base: PathBuf,
    lib: Lib,
    pics: PathBuf,
    _turn: std::sync::MutexGuard<'static, ()>,
}

fn set(name: &str) -> Set {
    let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let base = std::env::temp_dir().join(format!("hizou-safe-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let pics = base.join("pics");
    std::fs::create_dir_all(pics.join("deep")).unwrap();
    std::fs::write(pics.join("sea.png"), b"the sea").unwrap();
    std::fs::write(pics.join("day.mp4"), vec![7u8; 300_000]).unwrap();
    std::fs::write(pics.join("deep/hill.png"), b"a hill, and more of it").unwrap();
    std::fs::write(pics.join("deep/sea.png"), b"another sea").unwrap();
    let lib = Lib::open(&base.join("data")).unwrap();
    lib.db().execute("insert into roots(path) values(?1)", [pics.to_string_lossy()]).unwrap();
    look_again(&lib);
    lib.db().execute_batch(&format!("update items set media={TRIED}|1;")).unwrap();
    let (file, keys) = KeyFile::create(PASSWORD, "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01").unwrap();
    secure::encrypt_library(&lib, &file, Arc::new(keys)).unwrap();
    secure::use_dir(&lib, &base.join("vault")).unwrap();
    Set { base, lib, pics, _turn: turn }
}
fn look_again(lib: &Lib) -> scan::Summary {
    scan::run(lib, &|_, _, _| {}).unwrap()
}
fn n(lib: &Lib, sql: &str) -> i64 {
    lib.db().query_row(sql, [], |r| r.get(0)).unwrap()
}
fn id(lib: &Lib, end: &str) -> i64 {
    let all = entries(lib);
    all.iter().find(|e| e.1.replace('\\', "/").ends_with(end)).unwrap_or_else(|| panic!("no {end} in {all:?}")).0
}
/// Everything the library has: its number, and its path.
fn entries(lib: &Lib) -> Vec<(i64, String)> {
    let db = lib.db();
    let mut st = db.prepare("select f.id,d.path,f.name from files f join folders d on d.id=f.folder_id where f.missing=0 order by d.path,f.name").unwrap();
    let rows = st.query_map([], |r| Ok((r.get(0)?, at(&r.get::<_, String>(1)?, &r.get::<_, String>(2)?)))).unwrap();
    rows.collect::<Result<_, _>>().unwrap()
}
/// What's in the vault's folders, as the library sees it.
fn inside(lib: &Lib) -> Vec<String> {
    entries(lib).into_iter().filter(|e| mine(&e.1)).map(|e| short(&e.1)).collect()
}
fn read(lib: &Lib, file: i64) -> Vec<u8> {
    let (path, sealed) = library::reach(lib, file).unwrap();
    match sealed {
        Some(p) => vault::Sealed::open(&lib.keys().unwrap(), &p).unwrap().all().unwrap(),
        None => std::fs::read(path).unwrap(),
    }
}
fn blobs(dir: &Path) -> usize {
    let mut all = Vec::new();
    vault::find_sealed(dir, &mut all);
    all.len()
}
fn partials(dir: &Path) -> usize {
    std::fs::read_dir(dir).unwrap().flatten().map(|e| if e.path().is_dir() { partials(&e.path()) } else { usize::from(e.file_name().to_string_lossy().ends_with(".partial")) }).sum()
}
/// A bin: a folder beside the pictures.
fn bin(base: &Path) -> impl Fn(&[PathBuf], &[(u64, i64)]) -> Vec<PathBuf> {
    let to = base.join("bin");
    std::fs::create_dir_all(&to).unwrap();
    move |paths, _| {
        for p in paths {
            let n = std::fs::read_dir(&to).unwrap().count();
            std::fs::rename(p, to.join(format!("{n} {}", p.file_name().unwrap().to_string_lossy()))).unwrap();
        }
        paths.to_vec()
    }
}
fn fine(s: &Sum, n: usize) {
    assert_eq!((s.done, s.failed, s.stopped, s.full), (n, 0, false, false), "{:?}", s.why);
}
fn done(s: Set) {
    let Set { base, lib, .. } = s;
    drop(lib);
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn a_file_goes_in_and_comes_out_again() {
    let s = set("there-and-back");
    let (sea, day) = (id(&s.lib, "pics/sea.png"), id(&s.lib, "day.mp4"));
    s.lib.db().execute("insert into plays(item_id,at) select item_id,5 from files where id=?1", [day]).unwrap();
    s.lib.db().execute("update items set favorite=1 where id=(select item_id from files where id=?1)", [sea]).unwrap();
    let trips = make(&s.lib, None, "Trips").unwrap();
    let japan = make(&s.lib, Some(trips), "Japan").unwrap();
    let put = bin(&s.base);
    fine(&put_in(&s.lib, &[sea, day], Some(japan), &Originals::Bin(&put), &QUIET).unwrap(), 2);
    assert_eq!(inside(&s.lib), ["Trips/Japan/day.mp4", "Trips/Japan/sea.png"]);
    assert!(!s.pics.join("sea.png").exists() && !s.pics.join("day.mp4").exists());
    assert_eq!(std::fs::read_dir(s.base.join("bin")).unwrap().count(), 2);
    assert_eq!(read(&s.lib, sea), b"the sea");
    assert_eq!(read(&s.lib, day), vec![7u8; 300_000]);
    // The same entries, with what's known about them.
    assert_eq!(n(&s.lib, &format!("select count(*) from plays where item_id=(select item_id from files where id={day})")), 1);
    assert_eq!(n(&s.lib, &format!("select favorite from items where id=(select item_id from files where id={sea})")), 1);
    assert_eq!((n(&s.lib, "select count(*) from moving"), blobs(&s.base.join("vault")), partials(&s.base)), (0, 2, 0));
    // Looking through the folders changes nothing about them.
    let sum = look_again(&s.lib);
    assert_eq!((sum.added, sum.missing, sum.offline.len()), (0, 0, 0));
    assert_eq!(inside(&s.lib).len(), 2);

    // Out again: one to where it was, one somewhere else.
    fine(&put_out(&s.lib, &[sea], None, &QUIET).unwrap(), 1);
    fine(&put_out(&s.lib, &[day], Some(&s.pics.join("new").to_string_lossy()), &QUIET).unwrap(), 1);
    assert_eq!(std::fs::read(s.pics.join("sea.png")).unwrap(), b"the sea");
    assert_eq!(std::fs::read(s.pics.join("new/day.mp4")).unwrap(), vec![7u8; 300_000]);
    assert!(inside(&s.lib).is_empty());
    assert_eq!((blobs(&s.base.join("vault")), n(&s.lib, "select count(*) from vault_trash"), n(&s.lib, "select count(*) from came"), partials(&s.base)), (0, 0, 0, 0));
    assert_eq!(n(&s.lib, &format!("select count(*) from plays where item_id=(select item_id from files where id={day})")), 1);
    let sum = look_again(&s.lib);
    assert_eq!((sum.added, sum.missing), (0, 0));
    // Not to a folder that isn't in the library, and not out of it by a trick.
    fine(&put_in(&s.lib, &[sea], None, &Originals::Delete, &QUIET).unwrap(), 1);
    for to in [s.base.join("elsewhere"), s.pics.join(".."), s.pics.join("../elsewhere")] {
        let d = put_out(&s.lib, &[sea], Some(&to.to_string_lossy()), &QUIET).unwrap();
        assert_eq!((d.done, d.failed), (0, 1));
    }
    assert!(!s.base.join("elsewhere").exists());
    assert_eq!(read(&s.lib, sea), b"the sea");
    done(s);
}

#[test]
fn a_copy_leaves_the_original_alone() {
    let s = set("copy");
    let sea = id(&s.lib, "pics/sea.png");
    let was = stamp(&s.pics.join("sea.png"));
    s.lib.db().execute_batch(&format!("insert into tags(id,name) values(9,'blue'); insert into item_tags(item_id,tag_id) select item_id,9 from files where id={sea};")).unwrap();
    fine(&put_in(&s.lib, &[sea], None, &Originals::Stay, &QUIET).unwrap(), 1);
    assert_eq!((stamp(&s.pics.join("sea.png")), inside(&s.lib)), (was, vec!["sea.png".to_string()]));
    let copy = entries(&s.lib).into_iter().find(|e| mine(&e.1)).unwrap().0;
    assert_ne!(copy, sea);
    assert_eq!(read(&s.lib, copy), b"the sea");
    assert_eq!(n(&s.lib, "select count(distinct item_id) from item_tags where tag_id=9"), 2, "an entry of its own, with the same tag");
    // Once more: another name, nothing replaced.
    fine(&put_in(&s.lib, &[sea], None, &Originals::Stay, &QUIET).unwrap(), 1);
    assert_eq!(inside(&s.lib), ["sea (2).png", "sea.png"]);
    let sum = look_again(&s.lib);
    assert_eq!((sum.added, sum.missing, sum.changed), (0, 0, 0));
    done(s);
}

#[test]
fn what_changed_meanwhile_stays() {
    let s = set("changed");
    let (sea, hill) = (id(&s.lib, "pics/sea.png"), id(&s.lib, "hill.png"));
    // Since Hizou last looked
    std::fs::write(s.pics.join("sea.png"), b"a newer sea").unwrap();
    let d = put_in(&s.lib, &[sea], None, &Originals::Delete, &QUIET).unwrap();
    assert_eq!((d.done, d.failed), (0, 1));
    // Encrypted and compared, and then saved again while the next one was being worked on.
    let (hill_at, day) = (s.pics.join("deep/hill.png"), id(&s.lib, "day.mp4"));
    let say = |_: &str, n: [u64; 4]| {
        if n[0] == 1 {
            std::fs::write(&hill_at, b"a hill somebody changed").unwrap();
        }
    };
    let d = put_in(&s.lib, &[hill, day], None, &Originals::Delete, &Go { say: &say, stop: &|| false }).unwrap();
    assert_eq!((d.done, d.failed), (1, 1), "{:?}", d.why);
    assert_eq!(std::fs::read(&hill_at).unwrap(), b"a hill somebody changed");
    assert_eq!(std::fs::read(s.pics.join("sea.png")).unwrap(), b"a newer sea");
    assert_eq!((inside(&s.lib).len(), blobs(&s.base.join("vault")), n(&s.lib, "select count(*) from moving"), partials(&s.base)), (1, 1, 0, 0));
    done(s);
}

#[test]
fn a_bin_that_refuses_changes_nothing() {
    let s = set("refused");
    let sea = id(&s.lib, "pics/sea.png");
    let d = put_in(&s.lib, &[sea], None, &Originals::Bin(&|_, _| Vec::new()), &QUIET).unwrap();
    assert_eq!((d.done, d.failed), (0, 1));
    assert_eq!((inside(&s.lib).len(), blobs(&s.base.join("vault")), n(&s.lib, "select count(*) from moving")), (0, 0, 0));
    assert_eq!(read(&s.lib, sea), b"the sea");
    // It went, but the bin doesn't have it: the vault does.
    let d = put_in(&s.lib, &[sea], None, &Originals::Bin(&|p, _| { p.iter().for_each(|p| std::fs::remove_file(p).unwrap()); Vec::new() }), &QUIET).unwrap();
    assert_eq!((d.done, d.failed), (0, 1));
    assert_eq!((inside(&s.lib), read(&s.lib, sea)), (vec!["sea.png".to_string()], b"the sea".to_vec()));
    done(s);
}

/// Every place where the power can go, for every way of moving: each file is still there afterwards, whole,
/// once in the library, and nothing is left lying around.
#[test]
fn cut_off_anywhere_no_file_is_lost() {
    for how in ["stay", "delete", "bin", "bin, half of them"] {
        for guard in [0, secure::COPY, secure::ONLY] {
            let mut step = 1;
            loop {
                let s = set(&format!("cut-{}-{guard}-{step}", how.len()));
                s.lib.db().execute("update roots set guard=?1 where path=?2", params![guard, s.pics.to_string_lossy()]).unwrap();
                if guard > 0 {
                    secure::encrypt(&s.lib, &QUIET).unwrap();
                }
                let ids: Vec<i64> = entries(&s.lib).iter().map(|e| e.0).collect();
                let want: Vec<Vec<u8>> = ids.iter().map(|i| read(&s.lib, *i)).collect();
                let left = std::sync::atomic::AtomicI32::new(step);
                let tick = || power(left.fetch_sub(1, Ordering::SeqCst) == 1);
                let put = |paths: &[PathBuf], _: &[(u64, i64)]| {
                    for (i, p) in paths.iter().enumerate() {
                        tick();
                        if how != "bin, half of them" || i % 2 == 0 {
                            std::fs::remove_file(p).unwrap();
                        }
                    }
                    tick();
                    paths.to_vec()
                };
                let originals = match how {
                    "stay" => Originals::Stay,
                    "delete" => Originals::Delete,
                    _ => Originals::Bin(&put),
                };
                let cut = catch_unwind(AssertUnwindSafe(|| put_in(&s.lib, &ids, None, &originals, &Go { say: &|_, _| tick(), stop: &|| false }))).is_err();
                let Set { base, lib, pics, _turn } = s;
                // Hizou starts again.
                let keys = lib.keys().unwrap();
                drop(lib);
                let lib = Lib::open(&base.join("data")).unwrap();
                lib.enter(keys, false).unwrap();
                look_again(&lib);
                let what = format!("{how}, {guard}, step {step}");
                let all = entries(&lib);
                let have: Vec<Vec<u8>> = all.iter().map(|e| read(&lib, e.0)).collect();
                for w in &want {
                    let n = have.iter().filter(|h| *h == w).count();
                    assert!(n == 1 || (how == "stay" && n == 2), "{what}: {n} of one in {all:?}");
                }
                assert_eq!(n(&lib, "select count(*) from moving"), 0, "{what}");
                // Every encrypted file is one the library knows.
                let known = n(&lib, "select count(*) from files where blob is not null");
                assert_eq!(blobs(&base.join("vault")) as i64, known + n(&lib, "select count(*) from vault_trash"), "{what}");
                secure::encrypt(&lib, &QUIET).unwrap(); // (clears half-written ones)
                assert_eq!(partials(&base), 0, "{what}");
                let again = Set { base, lib, pics, _turn };
                // And going on finishes it.
                if cut && how != "stay" {
                    let ids: Vec<i64> = entries(&again.lib).iter().map(|e| e.0).collect();
                    fine(&put_in(&again.lib, &ids, None, &Originals::Delete, &QUIET).unwrap(), 4);
                    assert_eq!(inside(&again.lib).len(), 4, "{what}");
                }
                done(again);
                if !cut {
                    break;
                }
                step += 1;
            }
            // (Copies that only Hizou has already move without any of this.)
            assert!(step > 3, "{how}, {guard}: it was really cut off");
        }
    }
}

#[test]
fn cut_off_on_the_way_out_no_file_is_lost() {
    let mut step = 1;
    loop {
        let s = set(&format!("out-{step}"));
        let ids: Vec<i64> = entries(&s.lib).iter().map(|e| e.0).collect();
        let want: Vec<Vec<u8>> = ids.iter().map(|i| read(&s.lib, *i)).collect();
        fine(&put_in(&s.lib, &ids, None, &Originals::Delete, &QUIET).unwrap(), 4);
        let left = std::sync::atomic::AtomicI32::new(step);
        let say = |_: &str, _: [u64; 4]| power(left.fetch_sub(1, Ordering::SeqCst) == 1);
        let cut = catch_unwind(AssertUnwindSafe(|| put_out(&s.lib, &ids, None, &Go { say: &say, stop: &|| false }))).is_err();
        secure::sweep_all(&s.lib);
        look_again(&s.lib);
        let have: Vec<Vec<u8>> = entries(&s.lib).iter().map(|e| read(&s.lib, e.0)).collect();
        assert!(want.iter().all(|w| have.iter().filter(|h| *h == w).count() == 1), "step {step}");
        assert_eq!(partials(&s.pics), 0, "step {step}");
        done(s);
        if !cut {
            break;
        }
        step += 1;
    }
    assert!(step > 4);
}

thread_local!(pub static OUT_ONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

/// The ordinary file has its name, and the library hasn't heard of it yet.
#[test]
fn cut_off_right_after_coming_out_it_is_there_once() {
    for changed in [false, true] {
        let s = set(&format!("leaving-{changed}"));
        let (sea, all) = (id(&s.lib, "pics/sea.png"), entries(&s.lib).len());
        fine(&put_in(&s.lib, &[sea], None, &Originals::Delete, &QUIET).unwrap(), 1);
        OUT_ONLY.set(true);
        assert!(catch_unwind(AssertUnwindSafe(|| put_out(&s.lib, &[sea], None, &QUIET))).is_err());
        assert!(s.pics.join("sea.png").exists() && inside(&s.lib).len() == 1);
        if changed {
            std::fs::write(s.pics.join("sea.png"), b"somebody else's").unwrap();
        }
        secure::sweep_all(&s.lib);
        look_again(&s.lib);
        secure::empty_trash(&s.lib, false).unwrap();
        // Changed meanwhile, they're two files. Otherwise it's the one, with its entry.
        assert_eq!((entries(&s.lib).len(), inside(&s.lib).len(), blobs(&s.base.join("vault"))), if changed { (all + 1, 1, 1) } else { (all, 0, 0) });
        assert_eq!(read(&s.lib, sea), b"the sea");
        assert_eq!((s.lib.meta(LEAVING), std::fs::read(s.pics.join("sea.png")).unwrap()), (None, if changed { b"somebody else's".to_vec() } else { b"the sea".to_vec() }));
        done(s);
    }
}

#[test]
fn folders_are_made_renamed_and_moved() {
    let s = set("folders");
    let (sea, hill) = (id(&s.lib, "pics/sea.png"), id(&s.lib, "hill.png"));
    let trips = make(&s.lib, None, " Trips ").unwrap();
    let japan = make(&s.lib, Some(trips), "Japan").unwrap();
    for bad in ["", "  ", "..", "a/b", r"a\b", "a:b", "<x>", "con", "COM1", ".hidden", "trips", "a\nb"] {
        assert!(make(&s.lib, None, bad).is_err(), "{bad:?}");
    }
    put_in(&s.lib, &[sea, hill], Some(japan), &Originals::Delete, &QUIET).unwrap();
    change(&s.lib, trips, Some("Journeys"), None).unwrap();
    assert_eq!(inside(&s.lib), ["Journeys/Japan/hill.png", "Journeys/Japan/sea.png"]);
    change(&s.lib, trips, Some("journeys"), None).unwrap();
    assert_eq!(inside(&s.lib)[0], "journeys/Japan/hill.png");
    assert!(change(&s.lib, trips, None, Some(japan)).is_err(), "not into itself");
    let old = make(&s.lib, None, "Old").unwrap();
    change(&s.lib, japan, None, Some(old)).unwrap();
    assert_eq!(inside(&s.lib), ["Old/Japan/hill.png", "Old/Japan/sea.png"]);
    assert_eq!(n(&s.lib, &format!("select parent_id from folders where id={japan}")), old);
    // A file by itself
    put_in(&s.lib, &[sea], None, &Originals::Stay, &QUIET).unwrap();
    assert_eq!(inside(&s.lib), ["sea.png", "Old/Japan/hill.png"]);
    rename(&s.lib, sea, "The sea").unwrap();
    assert_eq!(inside(&s.lib)[0], "The sea.png");
    rename(&s.lib, sea, "wave.png").unwrap();
    put_in(&s.lib, &[hill], None, &Originals::Stay, &QUIET).unwrap();
    assert!(rename(&s.lib, hill, "WAVE").is_err(), "taken");
    assert_eq!((read(&s.lib, sea), read(&s.lib, hill)), (b"the sea".to_vec(), b"a hill, and more of it".to_vec()));
    // Only an empty folder goes, and never the top one.
    assert!(remove(&s.lib, old).is_err());
    remove(&s.lib, japan).unwrap();
    remove(&s.lib, old).unwrap();
    assert!(remove(&s.lib, folder(&s.lib, None).unwrap().id).is_err());
    let pics = n(&s.lib, "select id from folders where name='pics'");
    assert!(remove(&s.lib, pics).is_err() && change(&s.lib, pics, Some("x"), None).is_err() && hide(&s.lib, pics, true).is_err() && put_in(&s.lib, &[sea], Some(pics), &Originals::Stay, &QUIET).is_err(), "ordinary folders aren't the vault's");
    done(s);
}

#[test]
fn a_hidden_folder_needs_the_pin() {
    let s = set("hidden");
    let (sea, hill) = (id(&s.lib, "pics/sea.png"), id(&s.lib, "hill.png"));
    let trips = make(&s.lib, None, "Trips").unwrap();
    let secret = make(&s.lib, Some(trips), "Secret").unwrap();
    let deep = make(&s.lib, Some(secret), "Deep").unwrap();
    put_in(&s.lib, &[sea], Some(deep), &Originals::Delete, &QUIET).unwrap();
    put_in(&s.lib, &[hill], Some(trips), &Originals::Delete, &QUIET).unwrap();
    assert!(hide(&s.lib, secret, true).is_err(), "there's no PIN yet");
    s.lib.set_meta("pin", Some("x")).unwrap();
    s.lib.has_pin.store(true, Ordering::Relaxed);
    hide(&s.lib, secret, true).unwrap();
    let shown = |open: bool| {
        s.lib.unlocked.store(open, Ordering::Relaxed);
        library::everything(&s.lib, open).unwrap().to_string()
    };
    assert!(shown(true).contains("Secret") && shown(true).contains("sea.png"));
    let shut = shown(false);
    assert!(!shut.contains("Secret") && !shut.contains("Deep") && !shut.contains("pics\\\\sea.png") && shut.contains("hill.png") && shut.contains("Trips"));
    // Nothing can be done to it, and nothing with it.
    assert!(make(&s.lib, Some(secret), "x").is_err() && change(&s.lib, secret, Some("x"), None).is_err() && remove(&s.lib, deep).is_err() && hide(&s.lib, secret, false).is_err() && rename(&s.lib, sea, "x").is_err());
    assert_eq!(put_out(&s.lib, &[sea], None, &QUIET).unwrap().done + put_in(&s.lib, &[sea], None, &Originals::Stay, &QUIET).unwrap().done, 0);
    // The folder it's in is renamed meanwhile: it goes along, and stays hidden.
    change(&s.lib, trips, Some("Journeys"), None).unwrap();
    assert!(!shown(false).contains("Secret"));
    shown(true);
    assert_eq!(inside(&s.lib), ["Journeys/hill.png", "Journeys/Secret/Deep/sea.png"]);
    // Out of the hidden folder, a folder isn't hidden any more. Into it, it is.
    change(&s.lib, deep, None, Some(trips)).unwrap();
    assert!(shown(false).contains("Deep"));
    shown(true);
    change(&s.lib, deep, None, Some(secret)).unwrap();
    assert!(!shown(false).contains("Deep"));
    shown(true);
    hide(&s.lib, deep, true).unwrap();
    assert_eq!(n(&s.lib, "select count(*) from roots where private=1"), 1, "hidden once is enough");
    assert!(hide(&s.lib, deep, false).is_err(), "the folder it's in is hidden");
    hide(&s.lib, secret, false).unwrap();
    assert!(shown(false).contains("Deep"));
    assert_eq!(n(&s.lib, "select count(*) from roots"), 2);
    done(s);
}

/// Hizou was uninstalled, or its data is gone: only the vault folder and the password are left.
#[test]
fn a_reinstall_brings_names_and_folders_back() {
    let s = set("reinstall");
    let (sea, hill, day) = (id(&s.lib, "pics/sea.png"), id(&s.lib, "hill.png"), id(&s.lib, "day.mp4"));
    let trips = make(&s.lib, None, "Trips").unwrap();
    let secret = make(&s.lib, Some(trips), "Secret").unwrap();
    make(&s.lib, None, "Empty").unwrap();
    put_in(&s.lib, &[sea, hill, day], None, &Originals::Delete, &QUIET).unwrap();
    put_in(&s.lib, &[sea, hill], Some(secret), &Originals::Stay, &QUIET).unwrap();
    rename(&s.lib, sea, "wave").unwrap();
    s.lib.set_meta("pin", Some("x")).unwrap();
    s.lib.has_pin.store(true, Ordering::Relaxed);
    hide(&s.lib, secret, true).unwrap();
    change(&s.lib, trips, Some("Journeys"), None).unwrap();
    let want = inside(&s.lib);
    assert_eq!(want, ["day.mp4", "Journeys/Secret/hill.png", "Journeys/Secret/wave.png"]);
    let vault_at = s.base.join("vault");
    let backup = s.base.join("backup");
    secure::back_up(&s.lib, &backup, &QUIET).unwrap();
    for (i, from) in [vault_at.clone(), backup].into_iter().enumerate() {
        let new = Lib::open(&s.base.join(format!("new{i}"))).unwrap();
        let file = KeyFile::read(&from.join(vault::KEY_FILE)).unwrap();
        let keys = file.unlock(PASSWORD).unwrap().unwrap();
        secure::encrypt_library(&new, &file, Arc::new(keys)).unwrap();
        secure::use_dir(&new, &from).unwrap();
        secure::adopt(&new).unwrap();
        assert_eq!(inside(&new), want);
        assert_eq!(n(&new, "select count(*) from folders where name='Empty'"), 1);
        assert_eq!(n(&new, "select count(*) from roots r join folders d on d.root_id=r.id where r.private=1 and d.name='Secret'"), 1, "hidden again once there's a PIN");
        assert_eq!(read(&new, id(&new, "wave.png")), b"the sea");
        keep(&new);
        assert_eq!(look_again(&new).added, 0);
    }
    // Without the list: everything is there, where it was first.
    let third = Lib::open(&s.base.join("third")).unwrap();
    for f in ["places.hzi", "places.old.hzi"] {
        std::fs::write(vault_at.join(f), b"somebody's rubbish").unwrap();
    }
    let file = KeyFile::read(&vault_at.join(vault::KEY_FILE)).unwrap();
    secure::encrypt_library(&third, &file, Arc::new(file.unlock(PASSWORD).unwrap().unwrap())).unwrap();
    secure::use_dir(&third, &vault_at).unwrap();
    secure::adopt(&third).unwrap();
    assert_eq!(inside(&third), ["day.mp4", "hill.png", "sea.png"]);
    drop(third);
    done(s);
}

/// The library is from an older backup: what came into the vault since is taken in where the list says.
#[test]
fn an_older_library_finds_the_newer_files() {
    let s = set("older");
    let (sea, hill) = (id(&s.lib, "pics/sea.png"), id(&s.lib, "hill.png"));
    let trips = make(&s.lib, None, "Trips").unwrap();
    put_in(&s.lib, &[sea], Some(trips), &Originals::Delete, &QUIET).unwrap();
    let keys = s.lib.keys().unwrap();
    let Set { base, lib, pics, _turn } = s;
    drop(lib);
    let old = std::fs::read(base.join("data/library.vdb")).unwrap();
    let lib = Lib::open(&base.join("data")).unwrap();
    lib.enter(keys.clone(), false).unwrap();
    let newer = make(&lib, Some(trips), "Newer").unwrap();
    put_in(&lib, &[hill], None, &Originals::Delete, &QUIET).unwrap();
    put_in(&lib, &[hill], Some(newer), &Originals::Stay, &QUIET).unwrap();
    drop(lib);
    for e in ["library.vdb-wal", "library.vdb-shm"] {
        let _ = std::fs::remove_file(base.join("data").join(e));
    }
    std::fs::write(base.join("data/library.vdb"), old).unwrap();
    let lib = Lib::open(&base.join("data")).unwrap();
    lib.enter(keys, false).unwrap();
    keep(&lib); // what it says about the one the library doesn't know stays in it
    look_again(&lib);
    assert_eq!(inside(&lib), ["Trips/sea.png", "Trips/Newer/hill.png"]);
    done(Set { base, lib, pics, _turn });
}

#[test]
fn the_bin_and_the_list_go_together() {
    let s = set("bin");
    let sea = id(&s.lib, "pics/sea.png");
    let trips = make(&s.lib, None, "Trips").unwrap();
    put_in(&s.lib, &[sea], None, &Originals::Delete, &QUIET).unwrap();
    put_in(&s.lib, &[sea], Some(trips), &Originals::Stay, &QUIET).unwrap();
    let none = |_: &[PathBuf], _: &[(u64, i64)]| Vec::new();
    let d = crate::trash::delete(&s.lib, &[sea], &none, &|_| true, &|_, _| {}).unwrap();
    assert_eq!((d.done, inside(&s.lib).len()), (1, 0));
    look_again(&s.lib);
    assert_eq!(inside(&s.lib).len(), 0, "it isn't taken in again");
    // Its folder goes, and it still comes back.
    remove(&s.lib, trips).unwrap();
    secure::undelete(&s.lib, None).unwrap();
    assert_eq!((inside(&s.lib), read(&s.lib, sea)), (vec!["sea.png".to_string()], b"the sea".to_vec()));
    done(s);
}

#[test]
fn the_vaults_folder_is_on_no_disk() {
    let here = Path::new(SAFE);
    assert!(std::fs::create_dir(here).is_err() && std::fs::write(here, b"x").is_err() && std::fs::write(here.join("x.png"), b"x").is_err());
    assert!(!here.exists() && here.metadata().is_err());
    assert!(db::in_safe("<Vault>") && db::in_safe("/<Vault>/a") && db::in_safe(r"<Vault>\a") && !db::in_safe(r"C:\<Vault>") && !db::in_safe("<Vault>x"));
    let s = set("no-disk");
    root(&s.lib.db()).unwrap();
    make(&s.lib, None, "A").unwrap();
    for (path, safe) in [(SAFE.to_string(), 1), (at(SAFE, "A"), 1), ("/<Vault>/A".into(), 1), ("<Vault>x".into(), 0), (s.pics.to_string_lossy().into_owned(), 0)] {
        assert_eq!(s.lib.db().query_row(&format!("select {} from (select ?1 as path) r", db::safe_root("r")), [&path], |r| r.get::<_, i64>(0)).unwrap(), safe, "{path}");
    }
    let id = root(&s.lib.db()).unwrap();
    assert!(secure::put_back(&s.lib, id, &QUIET).is_err(), "it has no folder to go back to");
    // Hizou keeps looking through the real folders, and says nothing about this one.
    assert!(look_again(&s.lib).offline.is_empty());
    done(s);
}

/// Looking at it, editing it, cutting it, deleting it and bringing it back, all in a folder that's on no disk.
#[test]
fn everything_else_works_in_there_too() {
    let s = set("inside");
    let mut png = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(40, 30, image::Rgb([9, 99, 199]))).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    std::fs::write(s.pics.join("real.png"), &png).unwrap();
    look_again(&s.lib);
    let real = id(&s.lib, "real.png");
    let trips = make(&s.lib, None, "Trips").unwrap();
    put_in(&s.lib, &[real], Some(trips), &Originals::Delete, &QUIET).unwrap();
    assert_eq!(crate::edit::source(&s.lib, real).unwrap(), png);
    // Edited: the new one is encrypted too, and the older one waits in the bin.
    let mut small = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(20, 30, image::Rgb([9, 99, 199]))).write_to(&mut std::io::Cursor::new(&mut small), image::ImageFormat::Png).unwrap();
    crate::edit::save(&s.lib, real, small.clone(), "png").unwrap();
    assert_eq!((inside(&s.lib), read(&s.lib, real)), (vec!["Trips/real.png".to_string()], small.clone()));
    // Moved on, and then the older version comes back: to where the newer one is now.
    let old = make(&s.lib, None, "Old").unwrap();
    put_in(&s.lib, &[real], Some(old), &Originals::Stay, &QUIET).unwrap();
    secure::undelete(&s.lib, None).unwrap();
    let all = inside(&s.lib);
    assert!(all.iter().all(|p| p.starts_with("Old/")) && all.len() == 2, "{all:?}");
    assert_eq!(entries(&s.lib).iter().filter(|e| mine(&e.1)).filter(|e| read(&s.lib, e.0) == png).count(), 1);
    look_again(&s.lib);
    assert_eq!(inside(&s.lib), all);
    done(s);
}

#[test]
fn written_down_but_never_made() {
    let s = set("never-made");
    let sea = id(&s.lib, "pics/sea.png");
    let name = format!("{}.hzv", "ab".repeat(16));
    let vault_id = secure::vault_dir(&s.lib).unwrap().0;
    root(&s.lib.db()).unwrap();
    s.lib.db().execute("insert into moving select ?1,f.id,1,f.name,?2,f.size,f.mtime,1 from files f where f.id=?3", params![format!("{vault_id}/{name}"), s.pics.join("sea.png").to_string_lossy(), sea]).unwrap();
    look_again(&s.lib);
    assert_eq!((n(&s.lib, "select count(*) from moving"), read(&s.lib, sea), entries(&s.lib).len()), (0, b"the sea".to_vec(), 4));
    done(s);
}

/// The PC's library has folders like these too. On the phone they're side by side, and only its own can be
/// changed. (Here both are Windows, so the PC's are given the other kind of path.)
#[test]
fn the_pcs_folders_and_the_phones_side_by_side() {
    let s = set("phone");
    let trips = make(&s.lib, None, "Trips").unwrap();
    let sea = id(&s.lib, "pics/sea.png");
    put_in(&s.lib, &[sea], Some(trips), &Originals::Delete, &QUIET).unwrap();
    secure::encrypt(&s.lib, &QUIET).unwrap();
    s.lib.db().execute_batch(r"update roots set path='/<Vault>' where path='<Vault>'; update folders set path=replace('/'||path,'\','/') where path like '<Vault>%';").unwrap();
    let copy = s.base.join("copy");
    secure::back_up(&s.lib, &copy, &QUIET).unwrap();

    let phone = Lib::open(&s.base.join("phone")).unwrap();
    db::number_high(&phone.db()).unwrap();
    let dcim = s.base.join("DCIM");
    std::fs::create_dir_all(&dcim).unwrap();
    std::fs::write(dcim.join("mine.png"), b"a photo").unwrap();
    std::fs::write(dcim.join("other.png"), b"another photo").unwrap();
    phone.db().execute("insert into roots(path) values(?1)", [dcim.to_string_lossy()]).unwrap();
    look_again(&phone);
    crate::bring::bring(&phone, &copy, PASSWORD).unwrap();
    secure::use_dir(&phone, &s.base.join("own")).unwrap();
    assert!(inside(&phone).is_empty());
    let theirs = n(&phone, "select id from folders where path='/<Vault>/Trips'");
    assert!(make(&phone, Some(theirs), "x").is_err() && change(&phone, theirs, Some("x"), None).is_err() && remove(&phone, theirs).is_err());
    let (mine_, other, pcs) = (id(&phone, "mine.png"), id(&phone, "other.png"), id(&phone, "/<Vault>/Trips/sea.png"));
    phone.set_meta("pin", Some("x")).unwrap();
    phone.has_pin.store(true, Ordering::Relaxed);
    phone.unlocked.store(true, Ordering::Relaxed);
    let secret = make(&phone, None, "Secret").unwrap();
    assert!(secret > db::PHONE);
    hide(&phone, secret, true).unwrap();
    fine(&put_in(&phone, &[mine_], Some(secret), &Originals::Delete, &QUIET).unwrap(), 1);
    let d = put_in(&phone, &[pcs], Some(secret), &Originals::Stay, &QUIET).unwrap();
    assert_eq!((d.done, d.failed), (0, 1), "what's from the PC is only read");
    assert_eq!(put_out(&phone, &[pcs], Some(&dcim.to_string_lossy()), &QUIET).unwrap().done, 0);
    // A newer copy from the PC: the phone's stay as they are.
    let check = |p: &Lib| {
        assert_eq!(inside(p), ["Secret/mine.png"]);
        assert_eq!(read(p, id(p, "Secret/mine.png")), b"a photo");
        assert_eq!(read(p, id(p, "/<Vault>/Trips/sea.png")), b"the sea");
        assert_eq!(n(p, "select count(*) from roots r join folders d on d.root_id=r.id where r.private=1 and r.guard=2 and d.name='Secret'"), 1);
        assert_eq!(n(p, "select count(*) from pragma_foreign_key_check"), 0);
    };
    check(&phone);
    crate::bring::bring(&phone, &copy, PASSWORD).unwrap();
    check(&phone);
    look_again(&phone);
    check(&phone);
    assert_eq!(put_out(&phone, &[mine_], None, &QUIET).unwrap(), Sum::default(), "a new library starts locked");
    phone.unlocked.store(true, Ordering::Relaxed);
    fine(&put_out(&phone, &[mine_], None, &QUIET).unwrap(), 1);
    assert_eq!(std::fs::read(dcim.join("mine.png")).unwrap(), b"a photo");
    assert!(other > db::PHONE);
    drop(phone);
    done(s);
}

#[test]
fn encryption_goes_off_and_on_around_them() {
    let s = set("off");
    let sea = id(&s.lib, "pics/sea.png");
    let trips = make(&s.lib, None, "Trips").unwrap();
    put_in(&s.lib, &[sea], Some(trips), &Originals::Delete, &QUIET).unwrap();
    assert!(secure::decrypt_library(&s.lib, &|_, _, _| {}).unwrap_err().contains("vault's own folders"));
    put_out(&s.lib, &[sea], None, &QUIET).unwrap();
    secure::decrypt_library(&s.lib, &|_, _, _| {}).unwrap();
    assert!(!s.base.join("vault").exists(), "nothing is left of it");
    assert!(!library::everything(&s.lib, true).unwrap().to_string().contains("Trips"));
    assert!(make(&s.lib, None, "x").is_err() && put_in(&s.lib, &[sea], None, &Originals::Delete, &QUIET).is_err());
    look_again(&s.lib);
    let (file, keys) = KeyFile::create(PASSWORD, "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01").unwrap();
    secure::encrypt_library(&s.lib, &file, Arc::new(keys)).unwrap();
    secure::use_dir(&s.lib, &s.base.join("vault")).unwrap();
    fine(&put_in(&s.lib, &[sea], Some(folder(&s.lib, None).unwrap().id), &Originals::Delete, &QUIET).unwrap(), 1);
    assert!(library::everything(&s.lib, true).unwrap().to_string().contains("Trips"), "they're there again");
    assert_eq!(read(&s.lib, sea), b"the sea");
    done(s);
}

/// What can't be there any more when its turn comes: deleted by somebody else, or its drive failed.
#[test]
fn an_original_that_goes_away_by_itself_is_kept_in_the_vault() {
    let s = set("vanished");
    let (hill, day) = (id(&s.lib, "pics/deep/hill.png"), id(&s.lib, "day.mp4"));
    let hill_at = s.pics.join("deep/hill.png");
    // Encrypted and compared already, while the next one is being worked on.
    let say = |_: &str, n: [u64; 4]| {
        if n[0] == 1 {
            let _ = std::fs::remove_file(&hill_at);
        }
    };
    for (n, originals) in [(1, Originals::Bin(&|_, _| Vec::new())), (2, Originals::Delete)] {
        std::fs::write(&hill_at, b"a hill, and more of it").unwrap();
        look_again(&s.lib);
        let hill = if n == 1 { hill } else { id(&s.lib, "pics/deep/hill.png") };
        put_in(&s.lib, &[hill, day], None, &originals, &Go { say: &say, stop: &|| false }).unwrap();
        assert!(!hill_at.exists() && inside(&s.lib).iter().any(|f| f.contains("hill")), "{n}: {:?}", inside(&s.lib));
        assert_eq!((read(&s.lib, hill), n_moving(&s.lib)), (b"a hill, and more of it".to_vec(), 0), "{n}");
    }
    // Gone while it's being compared, right after it was encrypted.
    let sea = id(&s.lib, "pics/sea.png");
    let sea_at = s.pics.join("sea.png");
    let saw = AtomicBool::new(false);
    let say = |_: &str, n: [u64; 4]| {
        // (From a third on it's compared.)
        if n[2] * 3 >= n[3] && !saw.swap(true, Ordering::SeqCst) {
            let _ = std::fs::remove_file(&sea_at);
        }
    };
    let _ = put_in(&s.lib, &[sea], None, &Originals::Delete, &Go { say: &say, stop: &|| false }).unwrap();
    if !sea_at.exists() {
        assert_eq!((read(&s.lib, sea), n_moving(&s.lib)), (b"the sea".to_vec(), 0));
    }
    done(s);
}
fn n_moving(lib: &Lib) -> i64 {
    n(lib, "select count(*) from moving")
}

/// The library is put back from a backup of before: what was hidden since stays hidden, and what went there too.
#[test]
fn what_was_hidden_since_a_backup_stays_hidden() {
    let s = set("hidden-since");
    s.lib.set_meta("pin", Some("x")).unwrap();
    s.lib.has_pin.store(true, Ordering::Relaxed);
    s.lib.unlocked.store(true, Ordering::Relaxed);
    let (sea, hill) = (id(&s.lib, "pics/sea.png"), id(&s.lib, "pics/deep/hill.png"));
    let trips = make(&s.lib, None, "Trips").unwrap();
    put_in(&s.lib, &[sea], None, &Originals::Delete, &QUIET).unwrap();
    let keys = s.lib.keys().unwrap();
    let Set { base, lib, pics, _turn } = s;
    drop(lib);
    let data = base.join("data");
    let old = std::fs::read(data.join("library.vdb")).unwrap();
    let lib = Lib::open(&data).unwrap();
    lib.enter(keys.clone(), false).unwrap();
    lib.unlocked.store(true, Ordering::Relaxed);
    let secret = make(&lib, None, "Secret").unwrap();
    hide(&lib, secret, true).unwrap();
    hide(&lib, trips, true).unwrap();
    put_in(&lib, &[sea, hill], Some(secret), &Originals::Delete, &QUIET).unwrap(); // the sea only changes its place
    drop(lib);
    for e in ["library.vdb-wal", "library.vdb-shm"] {
        let _ = std::fs::remove_file(data.join(e));
    }
    std::fs::write(data.join("library.vdb"), old).unwrap();
    let lib = Lib::open(&data).unwrap();
    lib.enter(keys, false).unwrap();
    let shown = |lib: &Lib| n(lib, "select count(*) from folders d join roots r on r.id=d.root_id where r.private=0 and (d.path like '%Secret%' or d.path like '%Trips%')")
        + n(lib, "select count(*) from files f join folders d on d.id=f.folder_id join roots r on r.id=d.root_id where r.private=0 and f.blob is not null");
    restored(&lib).unwrap();
    assert_eq!(shown(&lib), 0);
    for _ in 0..2 {
        keep(&lib);
        look_again(&lib);
        secure::adopt(&lib).unwrap();
        assert_eq!((shown(&lib), n(&lib, "select count(*) from roots where private=1")), (0, 2));
    }
    let mut all = inside(&lib);
    all.sort();
    assert_eq!(all, ["Secret/hill.png", "Secret/sea.png"]);
    // Shown on purpose later, it stays that way.
    lib.unlocked.store(true, Ordering::Relaxed);
    let trips = lib.db().query_row("select id from folders where path=?1", [long(SAFE, "Trips")], |r| r.get(0)).unwrap();
    hide(&lib, trips, false).unwrap();
    keep(&lib);
    assert_eq!(n(&lib, "select count(*) from roots where private=1"), 1);
    done(Set { base, lib, pics, _turn });
}

/// A vault from the PC, without its library: its hidden folders are hidden on the phone as well.
#[test]
fn hidden_folders_of_the_pc_stay_hidden() {
    let s = set("from-pc");
    let list = Places { folders: vec!["Trips".into(), "Secret".into()], hidden: vec!["Secret".into()], files: [("ab.hzv".to_string(), "Secret/x.png".to_string())].into(), turn: 4, ..Default::default() };
    fill_in(&s.lib, &list, true).unwrap();
    fill_in(&s.lib, &list, true).unwrap();
    let m = vault::Meta { path: "C:\\old\\x.png".into(), root: "C:\\old".into(), size: 3, mtime: 5, btime: None, sha256: String::new() };
    let m = home(Some(&list), "ab.hzv", &m, true);
    assert!(secure::take_in(&mut s.lib.db(), "9/ab.hzv", &m).unwrap());
    assert_eq!(n(&s.lib, "select r.private from files f join folders d on d.id=f.folder_id join roots r on r.id=d.root_id where f.name='x.png'"), 1);
    done(s);
}

#[test]
fn a_copy_of_a_hidden_video_is_a_file_of_its_own() {
    let s = set("twin");
    let day = id(&s.lib, "day.mp4");
    let bytes = std::fs::read(s.pics.join("day.mp4")).unwrap();
    put_in(&s.lib, &[day], None, &Originals::Delete, &QUIET).unwrap();
    look_again(&s.lib);
    std::fs::write(s.pics.join("again.mp4"), bytes).unwrap();
    look_again(&s.lib);
    assert_eq!(n(&s.lib, "select count(distinct item_id) from files where name in ('day.mp4','again.mp4') and missing=0"), 2);
    done(s);
}

#[test]
fn a_folder_and_a_file_never_have_the_same_name() {
    let s = set("same-name");
    let sea = id(&s.lib, "pics/sea.png");
    let up = make(&s.lib, None, "SEA.png").unwrap();
    put_in(&s.lib, &[sea], None, &Originals::Delete, &QUIET).unwrap();
    assert_eq!(inside(&s.lib), ["sea (2).png"]);
    assert_eq!(make(&s.lib, None, "Sea (2).png").unwrap_err(), TAKEN);
    assert_eq!(change(&s.lib, up, Some("sea (2).PNG"), None).unwrap_err(), TAKEN);
    assert_eq!(rename(&s.lib, sea, "sea").unwrap_err(), TAKEN);
    done(s);
}

#[test]
fn nothing_private_is_told_or_changed_while_its_locked() {
    let s = set("asked");
    let sea = id(&s.lib, "pics/sea.png");
    assert!(library::may_see(&s.lib, &[sea]).is_ok());
    s.lib.db().execute("update roots set private=1", []).unwrap();
    s.lib.unlocked.store(false, Ordering::Relaxed);
    assert!(library::may_see(&s.lib, &[sea]).is_err());
    s.lib.unlocked.store(true, Ordering::Relaxed);
    assert!(library::may_see(&s.lib, &[sea]).is_ok());
    done(s);
}

/// Everything that can be behind in an older library, at once, with the vault's drive there and away.
#[test]
fn an_older_library_shows_nothing_that_was_hidden_since() {
    for away in [false, true] {
        let s = set(&format!("behind-{away}"));
        s.lib.set_meta("pin", Some("x")).unwrap();
        s.lib.has_pin.store(true, Ordering::Relaxed);
        s.lib.unlocked.store(true, Ordering::Relaxed);
        // One is encrypted in its own folder already, and the other one was deleted.
        let (sea, hill, day) = (id(&s.lib, "pics/sea.png"), id(&s.lib, "pics/deep/hill.png"), id(&s.lib, "day.mp4"));
        let plain = make(&s.lib, None, "Plain").unwrap();
        put_in(&s.lib, &[sea, hill, day], Some(plain), &Originals::Delete, &QUIET).unwrap();
        s.lib
            .db()
            .execute_batch(&format!(
                "update files set folder_id=(select id from folders where path not like '%<Vault>%' order by id limit 1) where id in ({sea},{hill});
                 delete from came where file_id in ({sea},{hill});"
            ))
            .unwrap();
        secure::retire(&s.lib.db(), hill, false).unwrap();
        let blob: String = s.lib.db().query_row("select blob from vault_trash", [], |r| r.get(0)).unwrap();
        keep(&s.lib);
        let keys = s.lib.keys().unwrap();
        let Set { base, lib, pics, _turn } = s;
        let (data, vault) = (base.join("data"), base.join("vault"));
        drop(lib);
        let old = std::fs::read(data.join("library.vdb")).unwrap();

        let lib = Lib::open(&data).unwrap();
        lib.enter(keys.clone(), false).unwrap();
        lib.unlocked.store(true, Ordering::Relaxed);
        lib.db().execute("delete from vault_trash", []).unwrap();
        lib.db().execute("update files set blob=?2,missing=0,original=0 where id=?1", params![hill, blob]).unwrap();
        let secret = make(&lib, None, "Secret").unwrap();
        hide(&lib, secret, true).unwrap();
        put_in(&lib, &[sea, hill, day], Some(secret), &Originals::Delete, &QUIET).unwrap();
        change(&lib, plain, Some("Ordinary"), None).unwrap();
        let mut want = inside(&lib);
        want.sort();
        assert_eq!(want, ["Secret/day.mp4", "Secret/hill.png", "Secret/sea.png"]);
        drop(lib);

        for e in ["library.vdb-wal", "library.vdb-shm"] {
            let _ = std::fs::remove_file(data.join(e));
        }
        std::fs::write(data.join("library.vdb"), old).unwrap();
        if away {
            std::fs::rename(&vault, base.join("elsewhere")).unwrap();
        }
        let lib = Lib::open(&data).unwrap();
        lib.enter(keys, false).unwrap();
        behind(&lib.db()).unwrap();
        restored(&lib).unwrap();
        let seen = |lib: &Lib| n(lib, "select count(*) from files f join folders d on d.id=f.folder_id join roots r on r.id=d.root_id where r.private=0 and d.path like '%<Vault>%'");
        assert_eq!((seen(&lib), n(&lib, "select count(*) from roots where private=1 and path like '%<Vault>%'")), (0, 1));
        if away {
            restored(&lib).unwrap();
            keep(&lib);
            assert_eq!(seen(&lib), 0, "still away");
            std::fs::rename(base.join("elsewhere"), &vault).unwrap();
        }
        for _ in 0..2 {
            keep(&lib);
            look_again(&lib);
            secure::adopt(&lib).unwrap();
            let mut is = inside(&lib);
            is.sort();
            assert_eq!((is, seen(&lib), n(&lib, "select count(*) from vault_trash")), (want.clone(), 0, 0), "away {away}");
            assert_eq!(n(&lib, "select count(*) from files f join folders d on d.id=f.folder_id where f.blob is not null and d.path not like '%<Vault>%'"), 0);
            assert_eq!((n(&lib, "select count(*) from folders where name='Plain'"), n(&lib, "select count(*) from folders where name='Ordinary'"), n(&lib, "select private from roots where path like '%<Vault>'")), (0, 1, 0));
        }
        done(Set { base, lib, pics, _turn });
    }
}

/// The list of an old backup, or of a vault folder that was away for long, changes nothing in a newer library.
#[test]
fn an_older_list_changes_nothing() {
    let s = set("old-list");
    s.lib.set_meta("pin", Some("x")).unwrap();
    s.lib.has_pin.store(true, Ordering::Relaxed);
    s.lib.unlocked.store(true, Ordering::Relaxed);
    let sea = id(&s.lib, "pics/sea.png");
    put_in(&s.lib, &[sea], None, &Originals::Delete, &QUIET).unwrap();
    let backup = s.base.join("backup");
    secure::back_up(&s.lib, &backup, &QUIET).unwrap();
    let secret = make(&s.lib, None, "Secret").unwrap();
    hide(&s.lib, secret, true).unwrap();
    put_in(&s.lib, &[sea], Some(secret), &Originals::Delete, &QUIET).unwrap();
    // A second address, with the older list.
    s.lib.db().execute("insert into vaults(path) values(?1)", [backup.to_string_lossy()]).unwrap();
    for _ in 0..3 {
        secure::adopt(&s.lib).unwrap();
        keep(&s.lib);
        assert_eq!((inside(&s.lib), n(&s.lib, "select count(*) from roots where private=1")), (vec!["Secret/sea.png".to_string()], 1));
    }
    // What's changed on purpose stays changed, with two lists as well.
    hide(&s.lib, secret, false).unwrap();
    change(&s.lib, secret, Some("Open"), None).unwrap();
    keep(&s.lib);
    secure::adopt(&s.lib).unwrap();
    assert_eq!((inside(&s.lib), n(&s.lib, "select count(*) from roots where private=1")), (vec!["Open/sea.png".to_string()], 0));
    done(s);
}

/// Somebody has the original open while it would go: both stay, and it's settled once it can be read.
#[cfg(windows)]
#[test]
fn an_original_that_cant_be_read_is_waited_for() {
    let s = set("held");
    let sea = id(&s.lib, "pics/sea.png");
    let at = s.pics.join("sea.png");
    put_in(&s.lib, &[sea], None, &Originals::Stay, &QUIET).unwrap();
    let (blob, size, time): (String, i64, i64) = s.lib.db().query_row("select blob,size,mtime from files where blob is not null", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
    // As it is when Hizou was cut off between the two.
    s.lib.db().execute("delete from files where blob is not null", []).unwrap();
    s.lib.db().execute("insert into moving values(?1,?2,(select id from folders where path=?3),'sea.png',?4,?5,?6,1)", params![blob, sea, SAFE, at.to_string_lossy(), size, time]).unwrap();
    let held = std::fs::File::options().write(true).open(&at).unwrap();
    recover(&s.lib).unwrap();
    secure::adopt(&s.lib).unwrap();
    assert_eq!((n_moving(&s.lib), blobs(&s.base.join("vault")), n(&s.lib, "select count(*) from files where blob is not null")), (1, 1, 0));
    drop(held);
    recover(&s.lib).unwrap();
    assert_eq!((n_moving(&s.lib), blobs(&s.base.join("vault")), at.exists()), (0, 0, true));
    done(s);
}

/* ---------- an older library, put back ---------- */

/// A library as it is now, to be put back later.
struct Then(Vec<u8>);
impl Set {
    fn with_pin(name: &str) -> Set {
        let s = set(name);
        s.lib.set_meta("pin", Some("x")).unwrap();
        s.lib.has_pin.store(true, Ordering::Relaxed);
        s.lib.unlocked.store(true, Ordering::Relaxed);
        s
    }
    fn vault(&self) -> PathBuf {
        self.base.join("vault")
    }
    fn then(&self) -> Then {
        keep(&self.lib);
        let to = self.base.join("then.vdb");
        let _ = std::fs::remove_file(&to);
        db::copy_db(&self.lib.db(), &to).unwrap();
        Then(std::fs::read(to).unwrap())
    }
    /// Puts it back the way Hizou does, as its newest backup.
    fn back(self, then: &Then) -> Set {
        let Set { base, lib, pics, _turn } = self;
        let (data, keys) = (base.join("data"), lib.keys().unwrap());
        drop(lib);
        for e in ["library.vdb", "library.vdb-wal", "library.vdb-shm"] {
            let _ = std::fs::remove_file(data.join(e));
        }
        let _ = std::fs::remove_dir_all(data.join("backups"));
        std::fs::create_dir_all(data.join("backups")).unwrap();
        std::fs::write(data.join("backups/library-2026-01-01.vdb"), &then.0).unwrap();
        let lib = Lib::open(&data).unwrap();
        lib.enter_restored(keys).unwrap();
        assert!(!data.join("library-back.vdb").exists());
        Set { base, lib, pics, _turn }
    }
    /// Everything Hizou does by itself after a start.
    fn days_go_by(&self) {
        look_again(&self.lib);
        secure::empty_trash(&self.lib, false).unwrap();
        recover(&self.lib).unwrap();
        keep(&self.lib);
        secure::adopt(&self.lib).unwrap();
        keep(&self.lib);
        self.lib.db().execute("update vault_trash set at=at-?1 where at>0", [40 * 24 * 3600 * 1000i64]).unwrap();
        secure::empty_trash(&self.lib, false).unwrap();
    }
    /// What shows without the PIN, in the vault and by name anywhere.
    fn shows(&self, name: &str) -> i64 {
        n(&self.lib, &format!("select count(*) from files f join folders d on d.id=f.folder_id join roots r on r.id=d.root_id where r.private=0 and f.name like '%{name}%'"))
            + n(&self.lib, &format!("select count(*) from folders d join roots r on r.id=d.root_id where r.private=0 and d.name like '%{name}%'"))
    }
    fn has(&self) -> Vec<String> {
        let mut v = inside(&self.lib);
        v.sort();
        v
    }
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).flat_map(|p| if p.is_dir() { walk(&p) } else { vec![p] }).collect()
}

/// It had an encrypted copy beside it, went into a hidden folder, and another picture has its name now.
#[test]
fn another_picture_with_the_same_name_doesnt_take_its_place() {
    for away in [false, true] {
        let s = Set::with_pin(&format!("same-name-{away}"));
        let (sea, hill) = (id(&s.lib, "pics/sea.png"), id(&s.lib, "pics/deep/hill.png"));
        s.lib.db().execute("update roots set guard=1", []).unwrap();
        secure::encrypt(&s.lib, &QUIET).unwrap();
        assert!(n(&s.lib, "select count(*) from files where blob is not null and original=1") >= 2);
        let then = s.then();
        let secret = make(&s.lib, None, "Secret").unwrap();
        hide(&s.lib, secret, true).unwrap();
        put_in(&s.lib, &[sea, hill], Some(secret), &Originals::Delete, &QUIET).unwrap();
        std::fs::write(s.pics.join("sea.png"), b"quite another sea, with the same name").unwrap();
        assert_eq!(s.has(), ["Secret/hill.png", "Secret/sea.png"]);
        if away {
            std::fs::rename(s.vault(), s.base.join("elsewhere")).unwrap();
        }
        let s = s.back(&then);
        if away {
            look_again(&s.lib);
            std::fs::rename(s.base.join("elsewhere"), s.vault()).unwrap();
        }
        for _ in 0..3 {
            s.days_go_by();
        }
        assert_eq!(s.has(), ["Secret/hill.png", "Secret/sea.png"], "away {away}");
        let at = n(&s.lib, "select f.id from files f join folders d on d.id=f.folder_id where f.name='sea.png' and d.path like '%<Vault>%'");
        assert_eq!(std::fs::read(s.pics.join("sea.png")).unwrap(), b"quite another sea, with the same name");
        let out = s.base.join("out");
        std::fs::create_dir_all(&out).unwrap();
        s.lib.unlocked.store(true, Ordering::Relaxed);
        secure::export(&s.lib, &[at], &out, &QUIET).unwrap();
        assert_eq!(walk(&out).iter().map(|f| std::fs::read(f).unwrap()).collect::<Vec<_>>(), [b"the sea"], "away {away}");
        assert_eq!(n(&s.lib, "select count(*) from files f join folders d on d.id=f.folder_id where f.missing=0 and f.name='sea.png' and d.path like '%pics'"), 1);
        done(s);
    }
}

/// Another vault folder is there, with an older list or a new one. That says nothing about the one that's away.
#[test]
fn a_list_from_elsewhere_doesnt_show_what_is_hidden() {
    for new_one in [false, true] {
        let s = Set::with_pin(&format!("elsewhere-{new_one}"));
        let trips = make(&s.lib, None, "Trips").unwrap();
        put_in(&s.lib, &[id(&s.lib, "pics/sea.png")], Some(trips), &Originals::Delete, &QUIET).unwrap();
        let (v1, v2, off) = (s.vault(), s.base.join("vault2"), s.base.join("off"));
        if !new_one {
            secure::use_dir(&s.lib, &v2).unwrap();
            secure::use_dir(&s.lib, &v1).unwrap();
        }
        let then = s.then();
        if !new_one {
            std::fs::rename(&v2, &off).unwrap();
        }
        hide(&s.lib, trips, true).unwrap();
        put_in(&s.lib, &[id(&s.lib, "pics/deep/hill.png")], Some(trips), &Originals::Delete, &QUIET).unwrap();
        keep(&s.lib);
        if !new_one {
            std::fs::rename(&off, &v2).unwrap();
        }
        std::fs::rename(&v1, &off).unwrap();
        let s = s.back(&then);
        assert_eq!((s.shows("Trips"), s.shows("sea")), (0, 1), "the other sea.png only");
        if new_one {
            secure::use_dir(&s.lib, &v2).unwrap();
        }
        for _ in 0..2 {
            s.days_go_by();
            assert_eq!(s.shows("Trips"), 0, "new {new_one}, still away");
        }
        std::fs::rename(&off, &v1).unwrap();
        for _ in 0..2 {
            s.days_go_by();
            assert_eq!((s.has(), s.shows("Trips"), s.shows("hill")), (vec!["Trips/hill.png".to_string(), "Trips/sea.png".into()], 0, 0), "new {new_one}");
        }
        assert_eq!((n(&s.lib, "select private from roots where path like '%<Vault>'"), s.lib.meta(UNSURE)), (0, None));
        // Both lists say so now.
        let keys = s.lib.keys().unwrap();
        assert!([&v1, &v2].iter().all(|v| Places::read(&keys, v).is_some_and(|l| l.hidden == ["Trips"] && l.files.len() == 2)));
        done(s);
    }
}

/// It wasn't encrypted at all then. Its entry goes along, with its tags, and nothing of it is left outside.
#[test]
fn an_ordinary_file_of_then_is_followed_into_its_folder() {
    let s = Set::with_pin("followed");
    let (sea, hill) = (id(&s.lib, "pics/sea.png"), id(&s.lib, "pics/deep/hill.png"));
    s.lib.db().execute_batch(&format!("insert into tags(id,name) values(5,'blue'); insert into item_tags(item_id,tag_id) select item_id,5 from files where id={sea};")).unwrap();
    let then = s.then();
    let secret = make(&s.lib, None, "Secret").unwrap();
    hide(&s.lib, secret, true).unwrap();
    put_in(&s.lib, &[sea], Some(secret), &Originals::Delete, &QUIET).unwrap();
    put_in(&s.lib, &[hill], Some(secret), &Originals::Stay, &QUIET).unwrap();
    let s = s.back(&then);
    for _ in 0..2 {
        s.days_go_by();
        assert_eq!(s.has(), ["Secret/hill.png", "Secret/sea.png"]);
        assert_eq!(n(&s.lib, "select count(*) from files where missing=1"), 0);
        assert_eq!((s.shows("hill"), s.pics.join("deep/hill.png").exists()), (1, true), "that one was only copied");
        assert_eq!(n(&s.lib, "select count(*) from item_tags t join files f on f.item_id=t.item_id join folders d on d.id=f.folder_id where t.tag_id=5 and d.path like '%Secret'"), 1);
    }
    done(s);
}

/// A folder was hidden and has another name since. The old name is gone, also if something was deleted from it, and
/// what was on its way into it.
#[test]
fn an_old_name_is_forgotten() {
    let s = Set::with_pin("old-name");
    let diary = make(&s.lib, None, "Diary").unwrap();
    let (sea, hill, day) = (id(&s.lib, "pics/sea.png"), id(&s.lib, "pics/deep/hill.png"), id(&s.lib, "day.mp4"));
    put_in(&s.lib, &[sea, hill], Some(diary), &Originals::Delete, &QUIET).unwrap();
    secure::retire(&s.lib.db(), hill, false).unwrap();
    s.lib.db().execute("update files set missing=1 where id=?1", [hill]).unwrap();
    secure::empty_trash(&s.lib, true).unwrap();
    let then = s.then();
    // Deleted for good since then.
    change(&s.lib, diary, Some("Work"), None).unwrap();
    hide(&s.lib, diary, true).unwrap();
    put_in(&s.lib, &[day], Some(diary), &Originals::Delete, &QUIET).unwrap();
    secure::retire(&s.lib.db(), sea, false).unwrap();
    s.lib.db().execute("update files set missing=1 where id=?1", [sea]).unwrap();
    secure::empty_trash(&s.lib, true).unwrap();
    keep(&s.lib);
    let s = s.back(&then);
    for _ in 0..2 {
        assert_eq!((s.shows("Diary"), s.shows("Work"), s.shows("hill")), (0, 0, 0));
        s.days_go_by();
        assert_eq!(s.has(), ["Work/day.mp4"]);
        assert_eq!(n(&s.lib, "select count(*) from folders where path like '%Diary%'"), 0);
        assert_eq!(n(&s.lib, "select count(*) from files where missing=0 and blob is not null"), 1);
    }
    done(s);
}

/// The backup of the vault has a list too. Pointing Hizou at it undoes nothing that came after.
#[test]
fn the_backups_list_is_older() {
    let s = Set::with_pin("backup-list");
    let trips = make(&s.lib, None, "Trips").unwrap();
    put_in(&s.lib, &[id(&s.lib, "pics/sea.png")], Some(trips), &Originals::Delete, &QUIET).unwrap();
    let backup = s.base.join("backup");
    secure::back_up(&s.lib, &backup, &QUIET).unwrap();
    std::fs::rename(s.vault(), s.base.join("broken")).unwrap();
    change(&s.lib, trips, Some("Journeys"), None).unwrap();
    make(&s.lib, None, "New").unwrap();
    let vid = n(&s.lib, "select min(id) from vaults");
    secure::repoint(&s.lib, vid, &backup).unwrap();
    s.days_go_by();
    assert_eq!((s.has(), n(&s.lib, "select count(*) from folders where name in ('Journeys','New')"), n(&s.lib, "select count(*) from folders where name='Trips'")), (vec!["Journeys/sea.png".to_string()], 2, 0));
    done(s);
}

/// It was in the bin then and was taken out of it since: it isn't deleted after all.
#[test]
fn what_came_back_from_the_bin_stays() {
    let s = Set::with_pin("bin-back");
    let (sea, hill) = (id(&s.lib, "pics/sea.png"), id(&s.lib, "pics/deep/hill.png"));
    let trips = make(&s.lib, None, "Trips").unwrap();
    put_in(&s.lib, &[sea, hill], Some(trips), &Originals::Delete, &QUIET).unwrap();
    for f in [sea, hill] {
        secure::retire(&s.lib.db(), f, false).unwrap();
        s.lib.db().execute("update files set missing=1 where id=?1", [f]).unwrap();
    }
    let then = s.then();
    let only = s.lib.db().query_row("select blob from vault_trash where file_id=?1", [sea], |r| r.get::<_, String>(0)).unwrap();
    secure::undelete(&s.lib, Some(&[only].into())).unwrap();
    assert_eq!(s.has(), ["Trips/sea.png"]);
    keep(&s.lib);
    let s = s.back(&then);
    assert_eq!((s.has(), n(&s.lib, "select count(*) from vault_trash")), (vec!["Trips/sea.png".to_string()], 1), "the other one is still in the bin");
    s.days_go_by();
    assert_eq!((s.has(), n(&s.lib, "select count(*) from vault_trash"), blobs(&s.vault())), (vec!["Trips/sea.png".to_string()], 0, 1));
    done(s);
}

/// Somebody put an older library there by hand, and the vault's drive is away.
#[test]
fn an_older_library_put_there_by_hand_hides_too() {
    let s = Set::with_pin("by-hand");
    let trips = make(&s.lib, None, "Trips").unwrap();
    put_in(&s.lib, &[id(&s.lib, "pics/sea.png")], Some(trips), &Originals::Delete, &QUIET).unwrap();
    secure::count_run(&s.lib).unwrap();
    let then = s.then();
    secure::count_run(&s.lib).unwrap();
    hide(&s.lib, trips, true).unwrap();
    std::fs::rename(s.vault(), s.base.join("off")).unwrap();
    let Set { base, lib, pics, _turn } = s;
    let (data, keys) = (base.join("data"), lib.keys().unwrap());
    drop(lib);
    for e in ["library.vdb-wal", "library.vdb-shm"] {
        let _ = std::fs::remove_file(data.join(e));
    }
    std::fs::write(data.join("library.vdb"), &then.0).unwrap();
    let lib = Lib::open(&data).unwrap();
    lib.enter(keys, false).unwrap();
    let s = Set { base, lib, pics, _turn };
    assert_eq!(s.shows("Trips"), 1);
    secure::count_run(&s.lib).unwrap();
    assert_eq!(s.shows("Trips"), 0);
    std::fs::rename(s.base.join("off"), s.vault()).unwrap();
    s.days_go_by();
    assert_eq!((s.shows("Trips"), s.has(), n(&s.lib, "select private from roots where path like '%<Vault>'")), (0, vec!["Trips/sea.png".to_string()], 0));
    done(s);
}

/// The list can't be read just now (a bad sector, or another program has it). Nothing is deleted until it can.
#[cfg(windows)]
#[test]
fn nothing_is_deleted_while_a_list_cant_be_read() {
    let s = Set::with_pin("unread");
    let sea = id(&s.lib, "pics/sea.png");
    s.lib.db().execute("update roots set guard=1", []).unwrap();
    secure::encrypt(&s.lib, &QUIET).unwrap();
    let then = s.then();
    let secret = make(&s.lib, None, "Secret").unwrap();
    hide(&s.lib, secret, true).unwrap();
    put_in(&s.lib, &[sea], Some(secret), &Originals::Delete, &QUIET).unwrap();
    std::fs::write(s.pics.join("sea.png"), b"quite another sea, with the same name").unwrap();
    use std::os::windows::fs::OpenOptionsExt;
    let held = std::fs::File::options().read(true).share_mode(0).open(s.vault().join(vault::PLACES[0])).unwrap();
    let s = s.back(&then);
    let before = blobs(&s.vault());
    for _ in 0..2 {
        s.days_go_by();
        assert_eq!(secure::empty_trash(&s.lib, true).unwrap(), 0);
        assert_eq!((blobs(&s.vault()), s.shows("Secret")), (before, 0));
    }
    drop(held);
    for _ in 0..2 {
        s.days_go_by();
        assert_eq!((s.has(), s.shows("Secret"), blobs(&s.vault())), (vec!["Secret/sea.png".to_string()], 0, before));
    }
    done(s);
}

/// It went into a hidden folder and was deleted there since. Its name doesn't show among the missing ones.
#[test]
fn what_was_deleted_in_a_hidden_folder_doesnt_show() {
    let s = Set::with_pin("deleted-hidden");
    let (sea, hill) = (id(&s.lib, "pics/sea.png"), id(&s.lib, "pics/deep/hill.png"));
    let trips = make(&s.lib, None, "Trips").unwrap();
    put_in(&s.lib, &[sea, hill], Some(trips), &Originals::Delete, &QUIET).unwrap();
    let then = s.then();
    let secret = make(&s.lib, None, "Secret").unwrap();
    hide(&s.lib, secret, true).unwrap();
    put_in(&s.lib, &[hill], Some(secret), &Originals::Delete, &QUIET).unwrap();
    secure::retire(&s.lib.db(), hill, false).unwrap();
    s.lib.db().execute("update files set missing=1 where id=?1", [hill]).unwrap();
    secure::empty_trash(&s.lib, true).unwrap();
    keep(&s.lib);
    let s = s.back(&then);
    for _ in 0..2 {
        assert_eq!((s.shows("hill"), s.shows("Secret"), s.has()), (0, 0, vec!["Trips/sea.png".to_string()]));
        s.days_go_by();
    }
    done(s);
}

/// A vault folder that this library never knew has a list of its own. What's hidden there is hidden here, also when a
/// backup was made over that list, and when there was nothing in the vault then.
#[test]
fn an_unknown_vault_folder_keeps_its_hidden_ones() {
    for over in [false, true] {
        let s = Set::with_pin(&format!("unknown-{over}"));
        let then = s.then();
        let secret = make(&s.lib, None, "Secret").unwrap();
        hide(&s.lib, secret, true).unwrap();
        put_in(&s.lib, &[id(&s.lib, "pics/sea.png"), id(&s.lib, "pics/deep/hill.png")], Some(secret), &Originals::Delete, &QUIET).unwrap();
        let (v1, other) = (s.vault(), s.base.join("other"));
        secure::back_up(&s.lib, &other, &QUIET).unwrap();
        std::fs::rename(&v1, s.base.join("broken")).unwrap();
        let s = s.back(&then);
        if over {
            // Another folder for now, and a backup of that over the older one.
            secure::use_dir(&s.lib, &s.base.join("v3")).unwrap();
            s.lib.unlocked.store(true, Ordering::Relaxed);
            put_in(&s.lib, &[id(&s.lib, "day.mp4")], None, &Originals::Delete, &QUIET).unwrap();
            assert_eq!(s.shows("day"), 0, "until the first one was read");
            secure::back_up(&s.lib, &other, &QUIET).unwrap();
        }
        let first = n(&s.lib, "select min(id) from vaults");
        secure::repoint(&s.lib, first, &other).unwrap();
        for _ in 0..2 {
            s.days_go_by();
            let mut want = vec!["Secret/hill.png".to_string(), "Secret/sea.png".into()];
            if over {
                want.push("day.mp4".into());
            }
            assert_eq!((s.has(), s.shows("Secret"), s.shows("hill"), s.lib.meta(UNSURE)), (want, 0, 0, None), "over {over}");
        }
        done(s);
    }
    // Known by none, and its list is the older one.
    let s = Set::with_pin("unknown-old");
    let then = s.then();
    let secret = make(&s.lib, None, "Secret").unwrap();
    hide(&s.lib, secret, true).unwrap();
    put_in(&s.lib, &[id(&s.lib, "pics/sea.png")], Some(secret), &Originals::Delete, &QUIET).unwrap();
    let other = s.base.join("other");
    secure::back_up(&s.lib, &other, &QUIET).unwrap();
    std::fs::remove_dir_all(s.vault()).unwrap();
    std::fs::create_dir_all(s.vault().join("files")).unwrap();
    std::fs::copy(other.join(vault::KEY_FILE), s.vault().join(vault::KEY_FILE)).unwrap();
    let s = s.back(&then);
    s.lib.unlocked.store(true, Ordering::Relaxed);
    make(&s.lib, None, "Ordinary").unwrap();
    s.days_go_by();
    secure::use_dir(&s.lib, &other).unwrap();
    s.days_go_by();
    assert_eq!((s.has(), s.shows("Secret")), (vec!["Secret/sea.png".to_string()], 0));
    done(s);
}

/// The backup was made while a file was on its way in. The folder has another name since, and is hidden.
#[test]
fn what_was_on_its_way_then_is_where_it_went() {
    let s = Set::with_pin("on-its-way");
    let (sea, hill) = (id(&s.lib, "pics/sea.png"), id(&s.lib, "pics/deep/hill.png"));
    let diary = make(&s.lib, None, "Diary").unwrap();
    put_in(&s.lib, &[hill], Some(diary), &Originals::Delete, &QUIET).unwrap();
    put_in(&s.lib, &[sea], Some(diary), &Originals::Delete, &QUIET).unwrap();
    let (blob, size, time): (String, i64, i64) = s.lib.db().query_row("select blob,size,mtime from files where id=?1", [sea], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
    // As it was in the middle of that.
    let at = s.pics.join("sea.png");
    s.lib.db().execute("update files set blob=null,original=1,folder_id=(select id from folders where path=?2) where id=?1", params![sea, s.pics.to_string_lossy()]).unwrap();
    s.lib.db().execute("insert into moving values(?1,?2,?3,'sea.png',?4,?5,?6,1)", params![blob, sea, diary, at.to_string_lossy(), size, time]).unwrap();
    let to = s.base.join("then.vdb");
    db::copy_db(&s.lib.db(), &to).unwrap();
    let then = Then(std::fs::read(to).unwrap());
    recover(&s.lib).unwrap();
    assert_eq!(s.has(), ["Diary/hill.png", "Diary/sea.png"]);
    change(&s.lib, diary, Some("Work"), None).unwrap();
    hide(&s.lib, diary, true).unwrap();
    keep(&s.lib);
    let s = s.back(&then);
    for _ in 0..2 {
        recover(&s.lib).unwrap();
        assert_eq!(s.shows("Diary"), 0);
        s.days_go_by();
        assert_eq!((s.has(), s.shows("Diary"), s.shows("Work"), n_moving(&s.lib)), (vec!["Work/hill.png".to_string(), "Work/sea.png".into()], 0, 0, 0));
    }
    done(s);
}
