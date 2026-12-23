use super::*;
use crate::vault::KeyFile;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

/// The power goes, without a word: other tests count the crashes that are noted.
pub fn power(goes: bool) {
    if goes {
        std::panic::resume_unwind(Box::new(()));
    }
}
const QUIET: Go = Go { say: &|_, _| {}, stop: &|| false };
const PASSWORD: &str = "a good password";

/// Tests run beside each other, so each folder has a number of its own.
fn next() -> u32 {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    NEXT.fetch_add(1, Ordering::SeqCst)
}

/// A new library and an old readable list. No real user files or persistent database.
fn rebuilt_library() -> Rebuilt {
    use std::io::Write;
    let stamp = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
    let base = std::env::temp_dir().join(format!("hizou-check-{}-{stamp}-{}", std::process::id(), next()));
    std::fs::create_dir(&base).unwrap();
    std::fs::File::create_new(base.join("library.vdb")).unwrap();
    let lib = Lib::open(&base).unwrap();
    *lib.db() = db::blank().unwrap();
    let (_, keys) = KeyFile::create("Synthetic sunset", "AAAA").unwrap();
    lib.new_keys(keys);
    lib.set_meta("pin",Some("sample")).unwrap();
    lib.has_pin.store(true,Ordering::SeqCst);
    lib.unlocked.store(false,Ordering::SeqCst);
    let one = base.join("one");
    std::fs::create_dir_all(one.join("files")).unwrap();
    for (id,path) in [(1,one.clone()),(2,base.join("missing"))] {
        lib.db().execute("insert into vaults(id,path) values(?1,?2)",params![id,path.to_string_lossy()]).unwrap();
    }
    lib.set_meta("vault_dir", Some("2")).unwrap();
    let list = Places { turn: 1, folders: vec!["Garden".into()], ..Places::default() };
    let packed = vault::seal_picture(&lib.keys().unwrap(),"places",&serde_json::to_vec(&list).unwrap()).unwrap();
    std::fs::File::create_new(one.join(vault::PLACES[0])).unwrap().write_all(&packed).unwrap();
    Rebuilt(Some(lib))
}
/// Takes its folder away when the test is done. (Not when it failed.)
struct Rebuilt(Option<Lib>);
impl std::ops::Deref for Rebuilt {
    type Target = Lib;
    fn deref(&self) -> &Lib {
        self.0.as_ref().unwrap()
    }
}
impl Drop for Rebuilt {
    fn drop(&mut self) {
        let base = self.dir.clone();
        self.0 = None;
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(base);
        }
    }
}

#[test]
fn missing_drive_holds_unknown_files() {
    let lib = rebuilt_library();
    // Even a file whose header cannot be parsed must wait before adoption tries to open it.
    std::fs::File::create_new(lib.dir.join("one/files/sample.hzv")).unwrap();
    secure::adopt(&lib).unwrap();
    assert_eq!(told(&lib.db()).unwrap().1,vec![2]);
    assert!(needed(&lib,&lib.keys().unwrap()).unwrap().contains(&2));
    assert!(go_on(&lib,2).is_err());
    let path=lib.dir.join("missing");
    remember(&lib.db(),&[(2,path.clone())].into()).unwrap();
    assert!(unresolved(&lib,&lib.keys().unwrap()).unwrap().is_empty());
    std::fs::create_dir_all(path.join("files")).unwrap();
    std::fs::File::create_new(path.join(vault::PLACES[0])).unwrap();
    assert_eq!(unresolved(&lib,&lib.keys().unwrap()).unwrap(),vec![2]);
    assert!(accepted(&lib.db()).unwrap().is_empty());
}

#[test]
fn older_list_cannot_publish_folder_names() {
    use std::io::Write;
    for state in ["disconnected", "damaged", "returned", "approved"] {
        let lib = rebuilt_library();
        let keys = lib.keys().unwrap();
        let dir = lib.dir.join("missing");
        if state == "damaged" {
            std::fs::create_dir_all(dir.join("files")).unwrap();
            std::fs::File::create_new(dir.join(vault::PLACES[0])).unwrap();
        }
        catch_up(&lib, &keys).unwrap();
        assert_eq!(n(&lib, "select count(*) from folders where path like '%Garden'"), 0, "{state}");
        assert_eq!(turn(&lib), None);
        assert_eq!(told(&lib.db()).unwrap().1, vec![2]);
        if state == "returned" {
            std::fs::create_dir_all(dir.join("files")).unwrap();
            let list = Places { turn: 2, folders: vec!["Garden".into()], hidden: vec!["Garden".into()], ..Places::default() };
            let packed = vault::seal_picture(&keys, "places", &serde_json::to_vec(&list).unwrap()).unwrap();
            std::fs::File::create_new(dir.join(vault::PLACES[0])).unwrap().write_all(&packed).unwrap();
            catch_up(&lib, &keys).unwrap();
            assert_eq!(turn(&lib), Some(2));
            assert_eq!(n(&lib, "select count(*) from roots where private=1 and path like '%Garden'"), 1);
        } else if state == "approved" {
            remember(&lib.db(), &[(2,dir)].into()).unwrap();
            catch_up(&lib, &keys).unwrap();
            assert_eq!(turn(&lib), Some(1));
            assert_eq!(n(&lib, "select count(*) from folders where path like '%Garden'"), 1);
        }
    }
}

/// A backup still knows an ordinary folder, but the current list remembers
/// that the file later went into a hidden vault folder.
#[test]
fn binned_file_does_not_show_in_a_restored_ordinary_folder() {
    for case in ["taken out", "original", "different size", "different time", "different folder", "binned", "pruned"] {
        let lib = rebuilt_library();
        let old = lib.dir.join("album");
        std::fs::create_dir(&old).unwrap();
        let path = old.join("sample.jpg");
        let (size, time) = if case == "original" {
            std::fs::File::create_new(&path).unwrap();
            stamp(&path).unwrap()
        } else { (12, 20_000) };
        let old = old.to_string_lossy().into_owned();
        {
            let db = lib.db();
            db.execute("insert into roots(id,path) values(1,?1)", [&old]).unwrap();
            db.execute("insert into folders(id,root_id,name,path) values(1,1,'album',?1)", [&old]).unwrap();
            db.execute("insert into items(id,kind,added,media) values(1,1,0,1)", []).unwrap();
            db.execute("insert into files(id,item_id,folder_id,name,size,mtime,added) values(1,1,1,'sample.jpg',?1,?2,0)", params![size as i64, time]).unwrap();
        }
        let name = "ab12.hzv".to_string();
        let mut b = Beside::default();
        b.dirs.push(lib.dir.join("one").to_string_lossy().into_owned());
        b.from.push(if case == "different folder" { "Other".into() } else { old });
        b.places.files.insert(name.clone(), "Garden/sample.jpg".into());
        b.places.hidden.push("Garden".into());
        if case != "pruned" { b.places.folders.push("Garden".into()); }
        if case != "taken out" { b.places.bin.insert(name.clone()); }
        b.came.push(Came { id: 1, from: 0, size: size as i64 + i64::from(case == "different size"),
            mtime: time + if case == "different time" { 2000 } else { 0 }, now: Some((0, name)) });
        fill_in(&lib, &b.places, false).unwrap();
        assert!(secure::gone(&lib.db(), "1/ab12.hzv"));
        for _ in 0..2 {
            came_since(&lib, &b).unwrap();
            let count = n(&lib, "select count(*) from files f join folders d on f.folder_id=d.id join roots r on d.root_id=r.id where r.private=0");
            let private = matches!(case, "binned" | "pruned");
            assert_eq!(count, i64::from(!private), "{case}");
            assert_eq!(n(&lib, "select count(*) from files where missing=1 and blob is null"), i64::from(private));
            assert_eq!(n(&lib, "select count(*) from vault_trash"), 0);
        }
    }
}

#[test]
fn outgoing_list_checkpoint_waits_then_preserves_the_unread_list() {
    use std::time::Duration;
    let lib = rebuilt_library();
    let at = lib.dir.join("one").join(vault::PLACES[0]);
    let before = std::fs::read(&at).unwrap();
    assert!(!checkpoint(Duration::from_millis(4999), || panic!("too early")));
    for time in [5000, 7000] {
        assert!(checkpoint(Duration::from_millis(time), || {
            assert!(!kept(&lib));
        }));
        assert_eq!(std::fs::read(&at).unwrap(), before);
        assert!(!lib.dir.join(BESIDE).exists());
        assert_eq!(turn(&lib), None);
    }
}

struct Set {
    base: PathBuf,
    lib: Lib,
    pics: PathBuf,
}

fn set(name: &str) -> Set {
    // (Some tests run another one once more, at the same time.)
    let base = std::env::temp_dir().join(format!("hizou-safe-{name}-{}-{}", std::process::id(), next()));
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
    Set { base, lib, pics }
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
    // Nor to one that doesn't show pictures: the next look would take it out of the library.
    s.lib.db().execute("update roots set images=0 where path=?1", [s.pics.to_string_lossy()]).unwrap();
    for to in [None, Some(s.pics.join("new").to_string_lossy().into_owned())] {
        let d = put_out(&s.lib, &[sea], to.as_deref(), &QUIET).unwrap();
        assert_eq!((d.done, d.failed), (0, 1));
        assert!(d.why[0].contains("only shows videos"), "{:?}", d.why);
    }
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
/// once in the library, and nothing is left lying around. One test for each way and kind of folder: they take
/// long, and run beside each other like this. (`--nocapture` lists every case.)
fn cut_off_anywhere(how: &str, guard: i64) {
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
        let Set { base, lib, pics } = s;
        // Hizou starts again.
        let keys = lib.keys().unwrap();
        drop(lib);
        let lib = Lib::open(&base.join("data")).unwrap();
        lib.enter(keys, false).unwrap();
        look_again(&lib);
        let what = format!("{how}, {guard}, step {step}");
        println!("case: {what}, cut off {cut}");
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
        let again = Set { base, lib, pics };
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
mod cut_off_anywhere_no_file_is_lost {
    use super::{cut_off_anywhere, secure::{COPY, ONLY}};
    macro_rules! each {
        ($($name:ident: $how:literal, $guard:expr;)*) => { $(#[test] fn $name() { cut_off_anywhere($how, $guard); })* };
    }
    each! {
        stay: "stay", 0;
        stay_with_copies: "stay", COPY;
        stay_only_in_hizou: "stay", ONLY;
        delete: "delete", 0;
        delete_with_copies: "delete", COPY;
        delete_only_in_hizou: "delete", ONLY;
        bin: "bin", 0;
        bin_with_copies: "bin", COPY;
        bin_only_in_hizou: "bin", ONLY;
        half_a_bin: "bin, half of them", 0;
        half_a_bin_with_copies: "bin, half of them", COPY;
        half_a_bin_only_in_hizou: "bin, half of them", ONLY;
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
    let Set { base, lib, pics } = s;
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
    bare_if_so(&base.join("data"));
    let lib = Lib::open(&base.join("data")).unwrap();
    lib.enter(keys, false).unwrap();
    keep(&lib); // what it says about the one the library doesn't know stays in it
    look_again(&lib);
    assert_eq!(inside(&lib), ["Trips/sea.png", "Trips/Newer/hill.png"]);
    done(Set { base, lib, pics });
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
    let saw = std::sync::atomic::AtomicBool::new(false);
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
    let Set { base, lib, pics } = s;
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
    bare_if_so(&data);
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
    done(Set { base, lib, pics });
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
        let Set { base, lib, pics } = s;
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
    bare_if_so(&data);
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
        done(Set { base, lib, pics });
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

thread_local!(static BARE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
/// Without the list beside the library: an older Hizou didn't write one, or it's damaged.
fn bare_if_so(data: &Path) {
    if BARE.get() {
        let _ = std::fs::remove_file(data.join(BESIDE));
    }
}
macro_rules! bare_too {
    ($($f:ident)*) => {
        mod without_the_list_beside {
            $(
                #[test]
                fn $f() {
                    super::BARE.set(true);
                    super::$f();
                    super::BARE.set(false);
                }
            )*
        }
    };
}
bare_too! {
    what_was_hidden_since_a_backup_stays_hidden an_older_library_shows_nothing_that_was_hidden_since
    another_picture_with_the_same_name_doesnt_take_its_place a_list_from_elsewhere_doesnt_show_what_is_hidden
    an_ordinary_file_of_then_is_followed_into_its_folder an_old_name_is_forgotten the_backups_list_is_older
    what_came_back_from_the_bin_stays an_older_library_put_there_by_hand_hides_too
    what_was_deleted_in_a_hidden_folder_doesnt_show an_unknown_vault_folder_keeps_its_hidden_ones
    what_was_on_its_way_then_is_where_it_went an_older_library_finds_the_newer_files
    an_earlier_version_that_came_back_stays back_from_the_bin_is_written_down deleted_on_a_drive_that_comes_later
    the_list_remembers_files_on_a_drive_thats_away a_vault_folder_thats_needed_keeps_its_address
    a_dead_drive_can_be_given_up a_damaged_list_isnt_taken_for_one_that_was_read a_vault_folder_without_files_is_there
    what_arrived_meanwhile_isnt_taken_away
}
#[cfg(windows)]
#[test]
fn nothing_is_deleted_while_a_list_cant_be_read_without_the_one_beside() {
    BARE.set(true);
    nothing_is_deleted_while_a_list_cant_be_read();
    BARE.set(false);
}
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
        let Set { base, lib, pics } = self;
        let (data, keys) = (base.join("data"), lib.keys().unwrap());
        drop(lib);
        for e in ["library.vdb", "library.vdb-wal", "library.vdb-shm"] {
            let _ = std::fs::remove_file(data.join(e));
        }
        let _ = std::fs::remove_dir_all(data.join("backups"));
        std::fs::create_dir_all(data.join("backups")).unwrap();
        std::fs::write(data.join("backups/library-2026-01-01.vdb"), &then.0).unwrap();
        bare_if_so(&data);
        let lib = Lib::open(&data).unwrap();
        lib.enter_restored(keys).unwrap();
        assert!(!data.join("library-back.vdb").exists());
        Set { base, lib, pics }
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
    let s = s.back(&then);
    assert_eq!((s.has(), n(&s.lib, "select count(*) from vault_trash")), (vec!["Trips/sea.png".to_string()], 1), "the other one is still in the bin");
    s.days_go_by();
    assert_eq!((s.has(), n(&s.lib, "select count(*) from vault_trash"), blobs(&s.vault())), (vec!["Trips/sea.png".to_string()], 1, 2), "what was in there then stays until somebody deletes it");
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
    let Set { base, lib, pics } = s;
    let (data, keys) = (base.join("data"), lib.keys().unwrap());
    drop(lib);
    for e in ["library.vdb-wal", "library.vdb-shm"] {
        let _ = std::fs::remove_file(data.join(e));
    }
    std::fs::write(data.join("library.vdb"), &then.0).unwrap();
    bare_if_so(&data);
    let lib = Lib::open(&data).unwrap();
    lib.enter(keys, false).unwrap();
    let s = Set { base, lib, pics };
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
        if BARE.get() {
            s.days_go_by();
            assert_eq!(secure::empty_trash(&s.lib, true).unwrap(), 0);
        }
        assert_eq!((blobs(&s.vault()), s.shows("Secret"), s.lib.meta(UNSURE).is_some()), (before, 0, BARE.get()));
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
            assert_eq!(s.shows("day"), if BARE.get() { 0 } else { 1 }, "until the first one was read, if that's needed");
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

fn in_the_bin(s: &Set, f: i64) {
    secure::retire(&s.lib.db(), f, false).unwrap();
    s.lib.db().execute("update files set missing=1 where id=?1", [f]).unwrap();
}
fn deleted_for_good(s: &Set, f: i64) {
    in_the_bin(s, f);
    secure::empty_trash(&s.lib, true).unwrap();
}
fn blob_of(s: &Set, f: i64) -> String {
    s.lib.db().query_row("select blob from files where id=?1", [f], |r| r.get(0)).unwrap()
}
/// Is this encrypted file anywhere in the set's folder?
fn on_disk(s: &Set, blob: &str) -> bool {
    walk(&s.base).iter().any(|p| p.file_name().unwrap().to_string_lossy() == bare(blob))
}
fn list_in(s: &Set, vault: &Path) -> Places {
    Places::sure(&s.lib.keys().unwrap(), vault).unwrap().unwrap()
}
fn waiting(s: &Set) -> bool {
    waits(&s.lib.db()).unwrap()
}

/// A video was cut, and the whole one was taken out of the bin after the backup. It isn't deleted with the bin of then.
#[test]
fn an_earlier_version_that_came_back_stays() {
    for only in [false, true] {
        let s = Set::with_pin(&format!("earlier-{only}"));
        let day = id(&s.lib, "day.mp4");
        let trips = make(&s.lib, None, "Trips").unwrap();
        put_in(&s.lib, &[day], Some(trips), &Originals::Delete, &QUIET).unwrap();
        let first = blob_of(&s, day);
        // As edit::in_vault and clip.rs do it.
        let (vault, dir) = secure::vault_dir(&s.lib).unwrap();
        let meta = vault::Meta { path: at(&long(SAFE, "Trips"), "day.mp4"), root: SAFE.into(), size: 0, mtime: now(), btime: None, sha256: String::new() };
        let (made, _) = vault::seal_bytes(&s.lib.keys().unwrap(), b"a cut one", meta, &dir).unwrap();
        secure::retire(&s.lib.db(), day, true).unwrap();
        s.lib.db().execute("update files set blob=?2,size=9,mtime=?3,original=0 where id=?1", params![day, format!("{vault}/{made}"), now()]).unwrap();
        let then = s.then();
        assert_eq!(secure::undelete(&s.lib, Some(&[first.clone()].into())).unwrap(), 1);
        if only {
            deleted_for_good(&s, day);
        }
        let want = if only { 1 } else { 2 };
        assert_eq!(s.has().len(), want);
        let s = s.back(&then);
        for _ in 0..3 {
            s.days_go_by();
            assert!(on_disk(&s, &first), "only {only}");
            assert_eq!(s.has().len(), want, "{:?}", s.has());
        }
        done(s);
    }
}

/// Nobody has to write the list by hand after something came back from the bin, or went into it.
#[test]
fn back_from_the_bin_is_written_down() {
    let s = Set::with_pin("bin-list");
    let day = id(&s.lib, "day.mp4");
    put_in(&s.lib, &[day], None, &Originals::Delete, &QUIET).unwrap();
    let b = blob_of(&s, day);
    in_the_bin(&s, day);
    let then = s.then();
    assert!(list_in(&s, &s.vault()).bin.contains(bare(&b)));
    assert_eq!(crate::trash::restore(&s.lib, &[format!("v:{b}")], &|_| Vec::new()).unwrap().done, 1);
    let l = list_in(&s, &s.vault());
    assert!(l.files.contains_key(bare(&b)) && l.bin.is_empty());
    let s = s.back(&then);
    s.days_go_by();
    s.days_go_by();
    assert!(on_disk(&s, &b));
    assert_eq!(s.has(), ["day.mp4"]);
    done(s);
}

/// Its folder has another name since and is hidden, and the file was deleted for good. Its drive comes back last.
#[test]
fn deleted_on_a_drive_that_comes_later() {
    let s = Set::with_pin("comes-later");
    let (day, hill) = (id(&s.lib, "day.mp4"), id(&s.lib, "pics/deep/hill.png"));
    let (v2, off) = (s.base.join("vault2"), s.base.join("off"));
    let diary = make(&s.lib, None, "Diary").unwrap();
    put_in(&s.lib, &[hill], Some(diary), &Originals::Delete, &QUIET).unwrap();
    secure::use_dir(&s.lib, &v2).unwrap();
    put_in(&s.lib, &[day], Some(diary), &Originals::Delete, &QUIET).unwrap();
    let then = s.then();
    change(&s.lib, diary, Some("Work"), None).unwrap();
    hide(&s.lib, diary, true).unwrap();
    deleted_for_good(&s, day);
    std::fs::rename(&v2, &off).unwrap();
    let s = s.back(&then);
    for _ in 0..2 {
        s.days_go_by();
        assert_eq!((s.shows("Diary"), s.shows("day")), (0, 0), "away");
    }
    std::fs::rename(&off, &v2).unwrap();
    for _ in 0..3 {
        s.days_go_by();
        assert_eq!((s.shows("Diary"), s.shows("day"), s.has(), waiting(&s)), (0, 0, vec!["Work/hill.png".to_string()], false));
    }
    assert_eq!(s.lib.meta(UNSEEN), None);
    done(s);
}

/// The library doesn't know a file on a drive that's away. The lists that are written meanwhile still do.
#[test]
fn the_list_remembers_files_on_a_drive_thats_away() {
    let s = Set::with_pin("remembers");
    let (day, hill) = (id(&s.lib, "day.mp4"), id(&s.lib, "pics/deep/hill.png"));
    let (v1, v2, off) = (s.vault(), s.base.join("vault2"), s.base.join("off"));
    secure::use_dir(&s.lib, &v2).unwrap();
    let trips = make(&s.lib, None, "Trips").unwrap();
    put_in(&s.lib, &[hill], Some(trips), &Originals::Delete, &QUIET).unwrap();
    let then = s.then();
    put_in(&s.lib, &[day], Some(trips), &Originals::Delete, &QUIET).unwrap();
    secure::use_dir(&s.lib, &v1).unwrap();
    std::fs::rename(&v2, &off).unwrap();
    let secret = make(&s.lib, None, "Secret").unwrap();
    hide(&s.lib, secret, true).unwrap();
    put_in(&s.lib, &[day], Some(secret), &Originals::Delete, &QUIET).unwrap();
    let s = s.back(&then);
    s.lib.unlocked.store(true, Ordering::Relaxed);
    for i in 0..2 {
        s.days_go_by();
        make(&s.lib, None, &format!("New {i}")).unwrap();
    }
    std::fs::rename(&off, &v2).unwrap();
    for _ in 0..3 {
        s.days_go_by();
        assert_eq!((s.has(), s.shows("day")), (vec!["Secret/day.mp4".to_string(), "Trips/hill.png".into()], 0));
    }
    // What's deleted while a drive is away isn't remembered for ever.
    std::fs::rename(&v1, &off).unwrap();
    let hill = id(&s.lib, "Trips/hill.png");
    let b = blob_of(&s, hill);
    deleted_for_good(&s, hill);
    keep(&s.lib);
    assert!(!list_in(&s, &v2).files.contains_key(bare(&b)));
    std::fs::rename(&off, &v1).unwrap();
    keep(&s.lib);
    assert!([&v1, &v2].iter().all(|v| !list_in(&s, v).files.contains_key(bare(&b))));
    assert_eq!(s.lib.meta(WENT), None);
    done(s);
}

/// Nothing that this library knows is in that vault folder, and its drive is away. Its address is kept all the same.
#[test]
fn a_vault_folder_thats_needed_keeps_its_address() {
    let s = Set::with_pin("address");
    let (v1, v2) = (s.vault(), s.base.join("vault2"));
    let (day, hill) = (id(&s.lib, "day.mp4"), id(&s.lib, "pics/deep/hill.png"));
    secure::use_dir(&s.lib, &v2).unwrap();
    let trips = make(&s.lib, None, "Trips").unwrap();
    put_in(&s.lib, &[day], Some(trips), &Originals::Delete, &QUIET).unwrap();
    let then = s.then();
    secure::use_dir(&s.lib, &v1).unwrap();
    std::fs::rename(&v2, s.base.join("off2")).unwrap();
    hide(&s.lib, trips, true).unwrap();
    put_in(&s.lib, &[hill], Some(trips), &Originals::Delete, &QUIET).unwrap();
    std::fs::rename(s.base.join("off2"), &v2).unwrap();
    std::fs::rename(&v1, s.base.join("off1")).unwrap();
    let s = s.back(&then);
    for _ in 0..3 {
        s.days_go_by();
        assert_eq!((s.shows("Trips"), n(&s.lib, "select count(*) from vaults")), (0, 2));
    }
    std::fs::rename(s.base.join("off1"), &v1).unwrap();
    for _ in 0..3 {
        s.days_go_by();
        assert_eq!((s.has(), s.shows("Trips"), waiting(&s)), (vec!["Trips/day.mp4".to_string(), "Trips/hill.png".into()], 0, false));
    }
    done(s);
}

/// That drive never comes back.
#[test]
fn a_dead_drive_can_be_given_up() {
    let s = Set::with_pin("dead");
    let (day, hill, sea) = (id(&s.lib, "day.mp4"), id(&s.lib, "pics/deep/hill.png"), id(&s.lib, "pics/sea.png"));
    let v2 = s.base.join("vault2");
    put_in(&s.lib, &[hill], None, &Originals::Delete, &QUIET).unwrap();
    secure::use_dir(&s.lib, &v2).unwrap();
    put_in(&s.lib, &[day, sea], None, &Originals::Delete, &QUIET).unwrap();
    let then = s.then();
    std::fs::remove_dir_all(s.vault()).unwrap();
    let s = s.back(&then);
    let b = blob_of(&s, day);
    in_the_bin(&s, day);
    let covered = "select private from roots where path like '%<Vault>'";
    assert_eq!(waiting(&s), BARE.get());
    if BARE.get() {
        s.days_go_by();
        assert_eq!((on_disk(&s, &b), n(&s.lib, covered)), (true, 1));
        assert!(go_on(&s.lib, 1).is_err(), "the PIN first");
        s.lib.unlocked.store(true, Ordering::Relaxed);
        go_on(&s.lib, 1).unwrap();
    }
    assert_eq!((waiting(&s), n(&s.lib, covered)), (false, 0));
    s.days_go_by();
    assert!(!on_disk(&s, &b), "the bin goes on");
    // The library still says what was on it.
    assert_eq!((s.has(), n(&s.lib, "select count(*) from vaults")), (vec!["hill.png".to_string(), "sea.png".into()], 2));
    done(s);
}

/// A damaged list says nothing about what was hidden last. Neither does one that isn't there any more.
#[test]
fn a_damaged_list_isnt_taken_for_one_that_was_read() {
    for what in ["newest", "both", "gone"] {
        let s = Set::with_pin(&format!("damaged-{what}"));
        let trips = make(&s.lib, None, "Trips").unwrap();
        put_in(&s.lib, &[id(&s.lib, "day.mp4")], Some(trips), &Originals::Delete, &QUIET).unwrap();
        let then = s.then();
        hide(&s.lib, trips, true).unwrap();
        for p in &vault::PLACES[..if what == "newest" { 1 } else { 2 }] {
            let at = s.vault().join(p);
            if what == "gone" {
                std::fs::remove_file(at).unwrap();
                continue;
            }
            let mut b = std::fs::read(&at).unwrap();
            let m = b.len() / 2;
            b[m] ^= 1;
            std::fs::write(at, b).unwrap();
        }
        let s = s.back(&then);
        for _ in 0..2 {
            s.days_go_by();
            assert_eq!((s.shows("Trips"), s.shows("day"), waiting(&s)), (0, 0, BARE.get()), "{what}");
        }
        if BARE.get() {
            s.lib.unlocked.store(true, Ordering::Relaxed);
            go_on(&s.lib, 1).unwrap();
        }
        s.days_go_by();
        assert_eq!((waiting(&s), s.has()), (false, vec!["Trips/day.mp4".to_string()]), "{what}");
        assert_eq!(list_in(&s, &s.vault()).files.len(), 1, "{what}: there's a good one again");
        done(s);
    }
}

/// Files that nobody knows, and the list that would say where they belong can't be read. They wait for that, or for
/// somebody to decide.
#[cfg(windows)]
#[test]
fn files_without_a_list_wait() {
    use std::os::windows::fs::OpenOptionsExt;
    for damaged in [false, true] {
        let s = Set::with_pin(&format!("no-list-{damaged}"));
        let (hill, sea) = (id(&s.lib, "pics/deep/hill.png"), id(&s.lib, "pics/sea.png"));
        s.lib.db().execute("update roots set guard=1", []).unwrap();
        secure::encrypt(&s.lib, &QUIET).unwrap();
        let v1 = s.vault();
        let secret = make(&s.lib, None, "Secret").unwrap();
        hide(&s.lib, secret, true).unwrap();
        put_in(&s.lib, &[hill, sea], Some(secret), &Originals::Delete, &QUIET).unwrap();
        let all = blobs(&v1);
        // Another library, with a PIN and a vault folder of its own.
        let file = KeyFile::read(&s.base.join("data").join(vault::KEY_FILE)).unwrap();
        let keys = s.lib.keys().unwrap();
        let Set { base, lib, pics } = s;
        drop(lib);
        let new = Lib::open(&base.join("data2")).unwrap();
        secure::encrypt_library(&new, &file, keys).unwrap();
        new.set_meta("pin", Some("x")).unwrap();
        new.has_pin.store(true, Ordering::Relaxed);
        new.unlocked.store(false, Ordering::Relaxed);
        secure::use_dir(&new, &base.join("v9")).unwrap();
        make(&new, None, "Ordinary").unwrap();
        let s = Set { base, lib: new, pics };
        let list = v1.join(vault::PLACES[0]);
        if damaged {
            std::fs::write(&list, b"rubbish").unwrap();
            std::fs::remove_file(v1.join(vault::PLACES[1])).unwrap();
        }
        let held = std::fs::File::options().read(true).share_mode(if damaged { 7 } else { 0 }).open(&list).unwrap();
        secure::use_dir(&s.lib, &v1).unwrap();
        let vid = n(&s.lib, "select max(id) from vaults");
        for _ in 0..2 {
            s.days_go_by();
            assert_eq!((n(&s.lib, "select count(*) from files where blob is not null"), told(&s.lib.db()).unwrap()), (0, (vec![], vec![vid])));
        }
        drop(held);
        if damaged {
            assert_eq!(std::fs::read(&list).unwrap(), b"rubbish", "not written over");
            assert!(go_on(&s.lib, vid).is_err(), "the PIN first");
            s.lib.unlocked.store(true, Ordering::Relaxed);
            go_on(&s.lib, vid).unwrap();
        }
        for _ in 0..2 {
            s.days_go_by();
            assert_eq!((n(&s.lib, "select count(*) from files where blob is not null and missing=0") as usize, told(&s.lib.db()).unwrap()), (all, (vec![], vec![])));
            if !damaged {
                assert_eq!((s.has(), s.shows("hill"), s.shows("Secret")), (vec!["Secret/hill.png".to_string(), "Secret/sea.png".into()], 0, 0));
            }
        }
        done(s);
    }
}

/// The vault folder is there, but nothing is in it any more.
#[test]
fn a_vault_folder_without_files_is_there() {
    let s = Set::with_pin("no-files");
    put_in(&s.lib, &[id(&s.lib, "day.mp4")], None, &Originals::Delete, &QUIET).unwrap();
    let then = s.then();
    std::fs::remove_dir_all(s.vault().join("files")).unwrap();
    let s = s.back(&then);
    s.days_go_by();
    assert!(!waiting(&s));
    done(s);
}

/// The backup was made while a file was on its way in. It has arrived since, and a copy was saved to where it came from.
/// The first thing that happens is a look through the folders.
#[test]
fn what_arrived_meanwhile_isnt_taken_away() {
    let s = Set::with_pin("arrived");
    let day = id(&s.lib, "day.mp4");
    let secret = make(&s.lib, None, "Secret").unwrap();
    hide(&s.lib, secret, true).unwrap();
    let turn_then = s.lib.meta(super::TURN).unwrap();
    put_in(&s.lib, &[day], Some(secret), &Originals::Delete, &QUIET).unwrap();
    let (blob, size, time): (String, i64, i64) = s.lib.db().query_row("select blob,size,mtime from files where id=?1", [day], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
    let at = s.pics.join("day.mp4");
    // As it was in the middle of that.
    s.lib.db().execute("update files set blob=null,original=1,folder_id=(select id from folders where path=?2) where id=?1", params![day, s.pics.to_string_lossy()]).unwrap();
    s.lib.db().execute("insert into moving values(?1,?2,?3,'day.mp4',?4,?5,?6,1)", params![blob, day, secret, at.to_string_lossy(), size, time]).unwrap();
    s.lib.set_meta(super::TURN, Some(&turn_then)).unwrap();
    let to = s.base.join("then.vdb");
    db::copy_db(&s.lib.db(), &to).unwrap();
    let then = Then(std::fs::read(to).unwrap());
    std::fs::write(&at, vec![7u8; 300_000]).unwrap();
    std::fs::rename(s.vault(), s.base.join("off")).unwrap();
    let s = s.back(&then);
    std::fs::rename(s.base.join("off"), s.vault()).unwrap();
    for _ in 0..2 {
        look_again(&s.lib);
        assert!(on_disk(&s, &blob));
        assert_eq!(s.has(), ["Secret/day.mp4"]);
    }
    done(s);
}

/// What only the list beside the library can know: the vault's drive was away when it happened, or it's in a vault
/// folder that the older library never knew.
#[test]
fn what_happened_while_the_drive_was_away() {
    let s = Set::with_pin("meanwhile");
    let trips = make(&s.lib, None, "Trips").unwrap();
    put_in(&s.lib, &[id(&s.lib, "day.mp4")], Some(trips), &Originals::Delete, &QUIET).unwrap();
    let then = s.then();
    let (v1, v2, off) = (s.vault(), s.base.join("vault2"), s.base.join("off"));
    std::fs::rename(&v1, &off).unwrap();
    hide(&s.lib, trips, true).unwrap();
    let s = s.back(&then);
    assert_eq!((s.shows("Trips"), waiting(&s)), (0, false), "away");
    std::fs::rename(&off, &v1).unwrap();
    s.days_go_by();
    assert_eq!((s.shows("Trips"), s.has(), list_in(&s, &v1).hidden), (0, vec!["Trips/day.mp4".to_string()], vec!["Trips".to_string()]));
    s.lib.unlocked.store(true, Ordering::Relaxed);
    secure::use_dir(&s.lib, &v2).unwrap();
    let trips = s.lib.db().query_row("select id from folders where name='Trips'", [], |r| r.get(0)).unwrap();
    put_in(&s.lib, &[id(&s.lib, "pics/deep/hill.png")], Some(trips), &Originals::Delete, &QUIET).unwrap();
    std::fs::rename(&v2, &off).unwrap();
    let s = s.back(&then);
    for _ in 0..2 {
        s.days_go_by();
        assert_eq!((s.shows("Trips"), n(&s.lib, "select count(*) from vaults")), (0, 2));
    }
    std::fs::rename(&off, &v2).unwrap();
    s.days_go_by();
    assert_eq!((s.shows("Trips"), s.has()), (0, vec!["Trips/day.mp4".to_string(), "Trips/hill.png".into()]));
    assert_eq!(secure::vault_dir(&s.lib).unwrap().1, v2, "new files go there");
    done(s);
}

#[test]
fn a_library_from_before_the_pin() {
    for vaults in [true, false] {
        let s = set(&format!("before-pin-{vaults}"));
        s.lib.unlocked.store(true, Ordering::Relaxed);
        if !vaults {
            s.lib.db().execute_batch("delete from vaults; delete from meta where key='vault_dir'").unwrap();
        }
        let then = s.then();
        secure::use_dir(&s.lib, &s.vault()).unwrap();
        let trips = make(&s.lib, None, "Trips").unwrap();
        s.lib.set_meta("pin", Some("x")).unwrap();
        s.lib.has_pin.store(true, Ordering::Relaxed);
        s.lib.db().execute("update roots set private=1 where path=?1", [s.pics.to_string_lossy()]).unwrap();
        hide(&s.lib, trips, true).unwrap();
        put_in(&s.lib, &[id(&s.lib, "day.mp4")], Some(trips), &Originals::Delete, &QUIET).unwrap();
        let s = s.back(&then);
        assert!(!library::open(&s.lib), "it asks for the PIN");
        for _ in 0..2 {
            s.days_go_by();
            assert_eq!((s.shows("Trips"), s.shows("day"), s.shows("hill"), s.has()), (0, 0, 0, vec!["Trips/day.mp4".to_string()]), "vaults {vaults}");
        }
        done(s);
    }
}

/// Nothing beside the library that can't be opened, or that's from before, is taken for the newest.
#[test]
fn the_list_beside_the_library_can_be_wrong() {
    for what in ["damaged", "older"] {
        let s = Set::with_pin(&format!("beside-{what}"));
        let trips = make(&s.lib, None, "Trips").unwrap();
        put_in(&s.lib, &[id(&s.lib, "day.mp4")], Some(trips), &Originals::Delete, &QUIET).unwrap();
        keep(&s.lib);
        let at = s.lib.dir.join(BESIDE);
        let old = std::fs::read(&at).unwrap();
        make(&s.lib, None, "More").unwrap();
        let then = s.then();
        hide(&s.lib, trips, true).unwrap();
        std::fs::write(&at, if what == "older" { &old[..] } else { b"rubbish" }).unwrap();
        std::fs::rename(s.vault(), s.base.join("off")).unwrap();
        let s = s.back(&then);
        assert_eq!((s.shows("Trips"), waiting(&s)), (0, true), "{what}");
        std::fs::rename(s.base.join("off"), s.vault()).unwrap();
        s.days_go_by();
        assert_eq!((s.shows("Trips"), waiting(&s), s.has()), (0, false, vec!["Trips/day.mp4".to_string()]), "{what}");
        assert!(Beside::read(&s.lib, &s.lib.keys().unwrap()).is_some_and(|b| b.places.hidden == ["Trips"]), "{what}");
        done(s);
    }
}

/// By the time the originals go, the lists say where the encrypted ones are.
#[test]
fn the_list_is_written_before_originals_go() {
    let s = Set::with_pin("list-first");
    let (hill, sea) = (id(&s.lib, "pics/deep/hill.png"), id(&s.lib, "pics/sea.png"));
    s.lib.db().execute("update roots set guard=1", []).unwrap();
    secure::encrypt(&s.lib, &QUIET).unwrap();
    let secret = make(&s.lib, None, "Secret").unwrap();
    hide(&s.lib, secret, true).unwrap();
    let seen = std::cell::Cell::new(0);
    {
        let put = bin(&s.base);
        let look = |p: &[PathBuf], w: &[(u64, i64)]| {
            for l in [list_in(&s, &s.vault()), Beside::read(&s.lib, &s.lib.keys().unwrap()).unwrap().places] {
                seen.set(seen.get() + l.files.values().filter(|f| f.starts_with("Secret/")).count());
            }
            put(p, w)
        };
        fine(&put_in(&s.lib, &[hill, sea], Some(secret), &Originals::Bin(&look), &QUIET).unwrap(), 2);
    }
    assert_eq!(seen.get(), 4);
    done(s);
}

/// `media/older` goes by the file's number, and an older library gives numbers again.
#[test]
fn an_older_version_stays_with_its_own_picture() {
    let s = Set::with_pin("own-version");
    let png = |c: u8| {
        let mut o = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(8, 8, image::Rgb([c, c, c])).write_to(&mut o, image::ImageFormat::Png).unwrap();
        o.into_inner()
    };
    let then = s.then();
    std::fs::write(s.pics.join("aaa.png"), png(10)).unwrap();
    look_again(&s.lib);
    let a = id(&s.lib, "aaa.png");
    crate::edit::put(&s.lib, a, png(200), "png", Some(crate::edit::Dates::now())).unwrap();
    assert_eq!(crate::edit::older(&s.lib, a).unwrap().len(), 1, "its own is there");
    let secret = make(&s.lib, None, "Secret").unwrap();
    hide(&s.lib, secret, true).unwrap();
    put_in(&s.lib, &[a], Some(secret), &Originals::Delete, &QUIET).unwrap();
    std::fs::rename(s.vault(), s.base.join("off")).unwrap();
    let s = s.back(&then);
    s.lib.unlocked.store(false, Ordering::Relaxed);
    std::thread::sleep(std::time::Duration::from_millis(5));
    std::fs::write(s.pics.join("zzz.png"), png(99)).unwrap();
    look_again(&s.lib);
    let z = id(&s.lib, "zzz.png");
    assert_eq!(a, z, "the same number");
    let kept = crate::edit::kept(&s.lib);
    assert_eq!((kept.len(), crate::edit::older(&s.lib, z).unwrap().len()), (1, 0));
    assert!(crate::edit::older_bytes(&s.lib, z, &format!("k:{}", kept[0].0)).is_err());
    assert!(crate::trash::list(&s.lib).unwrap().0.iter().all(|e| e.file != z));
    done(s);
}

/// The PC's library brings a PIN, while a list of the phone's still has to be read.
#[test]
fn a_pin_from_the_pc_covers_the_phones_too() {
    let s = Set::with_pin("pc-pin");
    let copy = s.base.join("copy");
    secure::back_up(&s.lib, &copy, &QUIET).unwrap();
    s.lib.db().execute("delete from meta where key='pin'", []).unwrap();
    let without = s.base.join("without");
    secure::back_up(&s.lib, &without, &QUIET).unwrap();
    let phone = Lib::open(&s.base.join("phone")).unwrap();
    db::number_high(&phone.db()).unwrap();
    crate::bring::bring(&phone, &without, PASSWORD).unwrap();
    secure::use_dir(&phone, &s.base.join("own")).unwrap();
    make(&phone, None, "Trips").unwrap();
    behind(&phone.db()).unwrap();
    let covered = "select private from roots where path='<Vault>'";
    assert_eq!(n(&phone, covered), 0, "no PIN");
    // (Its list can't be read now.)
    std::fs::remove_file(phone.dir.join(BESIDE)).unwrap();
    std::fs::rename(s.base.join("own"), s.base.join("card")).unwrap();
    crate::bring::bring(&phone, &copy, PASSWORD).unwrap();
    assert!(phone.has_pin.load(Ordering::Relaxed));
    assert_eq!(n(&phone, covered), 1);
    drop(phone);
    done(s);
}

/* What the second review found. */

impl Set {
    /// Put there by hand: only the library itself, and then what a start does.
    fn by_hand(self, then: &Then) -> Set {
        let Set { base, lib, pics } = self;
        let (data, keys) = (base.join("data"), lib.keys().unwrap());
        drop(lib);
        for e in ["library.vdb", "library.vdb-wal", "library.vdb-shm"] {
            let _ = std::fs::remove_file(data.join(e));
        }
        std::fs::write(data.join("library.vdb"), &then.0).unwrap();
        let lib = Lib::open(&data).unwrap();
        lib.enter(keys, false).unwrap();
        let s = Set { base, lib, pics };
        secure::count_run(&s.lib).unwrap();
        s
    }
    /// How many entries with this name there are in ordinary folders that show.
    fn ordinary(&self, name: &str) -> i64 {
        n(&self.lib, &format!("select count(*) from files f join folders d on d.id=f.folder_id join roots r on r.id=d.root_id where r.private=0 and d.name<>'deep' and f.name like '%{name}%'"))
    }
}

/// In an ordinary folder that only Hizou keeps. No list says that it came back from the bin, so it waits there.
#[test]
fn what_was_in_the_bin_of_an_older_library_stays_there() {
    for by_hand in [false, true] {
        let s = Set::with_pin(&format!("old-bin-{by_hand}"));
        s.lib.db().execute("update roots set guard=2", []).unwrap();
        secure::encrypt(&s.lib, &QUIET).unwrap();
        secure::remove_originals(&s.lib, 0, true, &QUIET).unwrap();
        let (day, hill) = (id(&s.lib, "day.mp4"), id(&s.lib, "hill.png"));
        assert!(!s.pics.join("day.mp4").exists());
        let (b, h) = (blob_of(&s, day), blob_of(&s, hill));
        secure::count_run(&s.lib).unwrap();
        in_the_bin(&s, day);
        let then = s.then();
        assert_eq!(crate::trash::restore(&s.lib, &[format!("v:{b}")], &|_| Vec::new()).unwrap().done, 1);
        let s = if by_hand { s.by_hand(&then) } else { s.back(&then) };
        in_the_bin(&s, id(&s.lib, "hill.png"));
        for _ in 0..3 {
            s.days_go_by();
        }
        assert!(on_disk(&s, &b) && !on_disk(&s, &h), "what's deleted after that goes as always");
        s.lib.unlocked.store(true, Ordering::Relaxed);
        let all = crate::trash::list(&s.lib).unwrap().0;
        assert!(all.len() == 1 && all[0].stays && all[0].name == "day.mp4", "{all:?}");
        // It came back, and is deleted again: 30 days like any other.
        assert_eq!(crate::trash::restore(&s.lib, &[format!("v:{b}")], &|_| Vec::new()).unwrap().done, 1);
        assert_eq!(s.lib.meta(secure::STAYS), None);
        in_the_bin(&s, id(&s.lib, "day.mp4"));
        s.days_go_by();
        assert!(!on_disk(&s, &b));
        done(s);
    }
}

#[test]
fn what_stays_in_the_bin_goes_when_somebody_says_so() {
    let s = Set::with_pin("old-bin-go");
    let day = id(&s.lib, "day.mp4");
    put_in(&s.lib, &[day], None, &Originals::Delete, &QUIET).unwrap();
    let b = blob_of(&s, day);
    in_the_bin(&s, day);
    let then = s.then();
    let s = s.back(&then);
    s.days_go_by();
    assert!(on_disk(&s, &b));
    s.lib.unlocked.store(true, Ordering::Relaxed);
    assert_eq!(crate::trash::delete_now(&s.lib, &[format!("v:{b}")]).unwrap().done, 1);
    assert!(!on_disk(&s, &b));
    assert!(secure::staying(&s.lib.db()).unwrap().is_empty());
    done(s);
}

/// Another program has the list beside the library open, so it can't be replaced. Then it isn't taken for the newest.
#[cfg(windows)]
#[test]
fn a_list_that_cant_be_replaced_isnt_the_newest() {
    use std::os::windows::fs::OpenOptionsExt;
    for share in [0u32, 1, 3] {
        let s = Set::with_pin(&format!("held-{share}"));
        let trips = make(&s.lib, None, "Trips").unwrap();
        put_in(&s.lib, &[id(&s.lib, "day.mp4")], Some(trips), &Originals::Delete, &QUIET).unwrap();
        let then = s.then();
        let held = std::fs::File::options().read(true).share_mode(share).open(s.lib.dir.join(BESIDE)).unwrap();
        hide(&s.lib, trips, true).unwrap();
        drop(held);
        assert!(Beside::read(&s.lib, &s.lib.keys().unwrap()).is_none());
        std::fs::rename(s.vault(), s.base.join("off")).unwrap();
        let s = s.back(&then);
        assert_eq!((s.shows("Trips"), s.shows("day"), waiting(&s)), (0, 0, true), "share {share}");
        std::fs::rename(s.base.join("off"), s.vault()).unwrap();
        s.days_go_by();
        assert_eq!((s.shows("Trips"), s.shows("day"), waiting(&s)), (0, 0, false), "share {share}");
        // And it's written again.
        keep(&s.lib);
        assert!(Beside::newest(&s.lib, &s.lib.keys().unwrap()).is_some_and(|b| b.places.hidden == ["Trips"]));
        assert!(!s.lib.dir.join(BESIDE_OLD).exists());
        done(s);
    }
}

/// An older Hizou was used in between. It counts, but it doesn't write this list.
#[test]
fn a_list_from_before_an_older_hizou_isnt_the_newest() {
    let s = Set::with_pin("downgrade");
    let trips = make(&s.lib, None, "Trips").unwrap();
    put_in(&s.lib, &[id(&s.lib, "day.mp4")], Some(trips), &Originals::Delete, &QUIET).unwrap();
    secure::count_run(&s.lib).unwrap();
    keep(&s.lib);
    let list = std::fs::read(s.lib.dir.join(BESIDE)).unwrap();
    secure::count_run(&s.lib).unwrap();
    let then = s.then();
    hide(&s.lib, trips, true).unwrap();
    std::fs::write(s.lib.dir.join(BESIDE), list).unwrap();
    std::fs::rename(s.vault(), s.base.join("off")).unwrap();
    let s = s.back(&then);
    assert_eq!((s.shows("Trips"), s.shows("day"), waiting(&s)), (0, 0, true));
    done(s);
}

/// The file was an ordinary one when the backup was made. Its drive, and the phone's card, are away.
#[test]
fn hidden_since_and_its_drive_away() {
    for (guard, how) in [(0, "in"), (1, "in"), (0, "bin"), (0, "gone"), (0, "moved")] {
        let what = format!("since-{guard}-{how}");
        let s = Set::with_pin(&what);
        s.lib.unlocked.store(true, Ordering::Relaxed);
        if guard == 1 {
            s.lib.db().execute("update roots set guard=1", []).unwrap();
            secure::encrypt(&s.lib, &QUIET).unwrap();
        }
        let then = s.then();
        let secret = make(&s.lib, None, "Secret").unwrap();
        hide(&s.lib, secret, true).unwrap();
        let sea = id(&s.lib, "pics/sea.png");
        {
            let lib = &s.lib;
            let put = |p: &[PathBuf], w: &[(u64, i64)]| p.iter().zip(w).filter(|(p, w)| crate::trash::hide(lib, p, **w).is_some()).map(|(p, _)| p.clone()).collect::<Vec<_>>();
            fine(&put_in(lib, &[sea], Some(secret), &Originals::Bin(&put), &QUIET).unwrap(), 1);
        }
        let b = blob_of(&s, sea);
        match how {
            "bin" => in_the_bin(&s, sea),
            "gone" => deleted_for_good(&s, sea),
            "moved" => rename(&s.lib, sea, "lake.png").unwrap(),
            _ => {}
        }
        keep(&s.lib);
        let locked = |s: &Set| {
            s.lib.unlocked.store(false, Ordering::SeqCst);
            (s.ordinary("sea"), crate::trash::list(&s.lib).unwrap().0.len(), s.shows("Secret"), waiting(s))
        };
        assert_eq!(locked(&s), (0, 0, 0, false), "{what} before");
        std::fs::rename(s.vault(), s.base.join("off")).unwrap();
        let s = s.back(&then);
        assert_eq!(locked(&s), (0, 0, 0, false), "{what} right after");
        s.days_go_by();
        look_again(&s.lib);
        assert_eq!(locked(&s), (0, 0, 0, false), "{what} later");
        std::fs::rename(s.base.join("off"), s.vault()).unwrap();
        for _ in 0..2 {
            look_again(&s.lib);
            assert_eq!(locked(&s), (0, 0, 0, false), "{what} back");
        }
        s.lib.unlocked.store(true, Ordering::SeqCst);
        match how {
            "in" | "moved" => {
                let name = if how == "in" { "Secret/sea.png" } else { "Secret/lake.png" };
                assert_eq!((s.has(), on_disk(&s, &b)), (vec![name.to_string()], true));
                assert_eq!((id(&s.lib, name), read(&s.lib, sea)), (sea, b"the sea".to_vec()), "the same entry");
            }
            "bin" => {
                assert!(s.has().is_empty() && on_disk(&s, &b));
                assert_eq!(crate::trash::restore(&s.lib, &[format!("v:{b}")], &|_| Vec::new()).unwrap().done, 1);
                assert_eq!(s.has(), ["Secret/sea.png"]);
            }
            _ => assert!(s.has().is_empty() && !on_disk(&s, &b)),
        }
        done(s);
    }
}

/// Saved again to where it came from: that's an ordinary file now, and it shows.
#[test]
fn an_ordinary_file_thats_there_isnt_hidden() {
    let s = Set::with_pin("there-again");
    let then = s.then();
    let secret = make(&s.lib, None, "Secret").unwrap();
    hide(&s.lib, secret, true).unwrap();
    let (sea, at) = (id(&s.lib, "pics/sea.png"), s.pics.join("sea.png"));
    let time = std::fs::metadata(&at).unwrap().modified().unwrap();
    put_in(&s.lib, &[sea], Some(secret), &Originals::Delete, &QUIET).unwrap();
    std::fs::write(&at, b"the sea").unwrap();
    std::fs::File::options().write(true).open(&at).unwrap().set_modified(time).unwrap();
    std::fs::rename(s.vault(), s.base.join("off")).unwrap();
    let s = s.back(&then);
    look_again(&s.lib);
    assert_eq!(s.ordinary("sea"), 1);
    std::fs::rename(s.base.join("off"), s.vault()).unwrap();
    look_again(&s.lib);
    assert_eq!((s.ordinary("sea"), s.has()), (1, vec!["Secret/sea.png".to_string()]));
    done(s);
}

/// Put there by hand on the day of the backup: it was open as often as it says beside it.
#[test]
fn by_hand_on_the_same_day() {
    for vault in [false, true] {
        let s = set(&format!("same-day-{vault}"));
        s.lib.unlocked.store(true, Ordering::Relaxed);
        secure::count_run(&s.lib).unwrap();
        let trips = make(&s.lib, None, "Trips").unwrap();
        let then = s.then();
        s.lib.set_meta("pin", Some("x")).unwrap();
        s.lib.has_pin.store(true, Ordering::Relaxed);
        s.lib.db().execute("update roots set private=1 where path=?1", [s.pics.to_string_lossy()]).unwrap();
        keep(&s.lib);
        if vault {
            hide(&s.lib, trips, true).unwrap();
        }
        let s = s.by_hand(&then);
        for _ in 0..2 {
            assert_eq!((library::open(&s.lib), s.ordinary("day"), s.shows("Trips")), (false, 0, i64::from(!vault)));
            s.days_go_by();
        }
        done(s);
    }
    // A PIN that was taken away, or changed, isn't brought back by the next start.
    let s = Set::with_pin("pin-gone");
    secure::count_run(&s.lib).unwrap();
    keep(&s.lib);
    for pin in [Some("another"), None] {
        s.lib.set_meta("pin", pin).unwrap();
        keep(&s.lib);
        secure::count_run(&s.lib).unwrap();
        assert_eq!(s.lib.meta("pin").as_deref(), pin);
        keep(&s.lib);
    }
    done(s);
}

/// The newest list of a vault folder is damaged, and the one before it says that nothing was hidden.
#[test]
fn the_one_before_a_damaged_list_shows_nothing() {
    let s = Set::with_pin("one-before");
    let trips = make(&s.lib, None, "Trips").unwrap();
    put_in(&s.lib, &[id(&s.lib, "day.mp4")], Some(trips), &Originals::Delete, &QUIET).unwrap();
    hide(&s.lib, trips, true).unwrap();
    let v1 = s.vault();
    std::fs::write(v1.join(vault::PLACES[0]), b"rubbish").unwrap();
    // A phone that gets the PC's folder without its library.
    let phone = Lib::open(&s.base.join("phone")).unwrap();
    db::number_high(&phone.db()).unwrap();
    assert!(crate::bring::bring(&phone, &v1, PASSWORD).unwrap_err().contains("damaged"));
    assert_eq!(n(&phone, "select count(*) from files where blob is not null"), 0);
    drop(phone);
    // Another library with a PIN.
    let file = KeyFile::read(&s.base.join("data").join(vault::KEY_FILE)).unwrap();
    let keys = s.lib.keys().unwrap();
    let Set { base, lib, pics } = s;
    drop(lib);
    let new = Lib::open(&base.join("data2")).unwrap();
    secure::encrypt_library(&new, &file, keys).unwrap();
    new.set_meta("pin", Some("x")).unwrap();
    new.has_pin.store(true, Ordering::Relaxed);
    new.unlocked.store(false, Ordering::Relaxed);
    secure::use_dir(&new, &base.join("v9")).unwrap();
    let s = Set { base, lib: new, pics };
    secure::use_dir(&s.lib, &v1).unwrap();
    let vid = n(&s.lib, "select max(id) from vaults");
    for _ in 0..2 {
        s.days_go_by();
        assert_eq!((s.shows("day"), told(&s.lib.db()).unwrap()), (0, (vec![], vec![vid])));
    }
    s.lib.unlocked.store(true, Ordering::Relaxed);
    go_on(&s.lib, vid).unwrap();
    s.days_go_by();
    assert_eq!((s.has(), told(&s.lib.db()).unwrap()), (vec!["Trips/day.mp4".to_string()], (vec![], vec![])));
    done(s);
}

/// The import gives files the date that Stash has. The number it got was another file's once.
#[test]
fn a_number_thats_given_again_has_no_older_versions() {
    let s = Set::with_pin("again");
    let png = |c: u8| {
        let mut o = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(8, 8, image::Rgb([c, c, c])).write_to(&mut o, image::ImageFormat::Png).unwrap();
        o.into_inner()
    };
    let then = s.then();
    std::fs::write(s.pics.join("aaa.png"), png(10)).unwrap();
    look_again(&s.lib);
    let a = id(&s.lib, "aaa.png");
    crate::edit::put(&s.lib, a, png(200), "png", Some(crate::edit::Dates::now())).unwrap();
    let s = s.back(&then);
    std::fs::write(s.pics.join("zzz.png"), png(99)).unwrap();
    std::fs::remove_file(s.pics.join("aaa.png")).unwrap();
    look_again(&s.lib);
    let z = id(&s.lib, "zzz.png");
    assert_eq!(a, z);
    s.lib.db().execute("update files set added=added-86400000 where id=?1", [z]).unwrap();
    assert!(crate::edit::older(&s.lib, z).unwrap().is_empty());
    // Its own are there.
    std::thread::sleep(std::time::Duration::from_millis(5));
    crate::edit::put(&s.lib, z, png(50), "png", Some(crate::edit::Dates::now())).unwrap();
    assert_eq!(crate::edit::older(&s.lib, z).unwrap().len(), 1);
    done(s);
}

/// No list can be written anywhere. Then the originals stay.
#[cfg(windows)]
#[test]
fn without_any_list_the_originals_stay() {
    use std::os::windows::fs::OpenOptionsExt;
    for guard in [0, 1] {
        let s = Set::with_pin(&format!("no-list-no-move-{guard}"));
        s.lib.db().execute("update roots set guard=?1", [guard]).unwrap();
        if guard == 1 {
            secure::encrypt(&s.lib, &QUIET).unwrap();
        }
        let secret = make(&s.lib, None, "Secret").unwrap();
        hide(&s.lib, secret, true).unwrap();
        let (day, before) = (id(&s.lib, "day.mp4"), blobs(&s.vault()));
        let hold = |p: PathBuf| std::fs::File::options().read(true).share_mode(3).open(p).unwrap();
        let held = (hold(s.lib.dir.join(BESIDE)), hold(s.vault().join(vault::PLACES[0])));
        let d = put_in(&s.lib, &[day], Some(secret), &Originals::Delete, &QUIET).unwrap();
        assert_eq!((d.done, d.failed, s.pics.join("day.mp4").exists(), s.has().len(), blobs(&s.vault())), (0, 1, true, 0, before), "{d:?}");
        // One of the two is enough.
        drop(held.0);
        fine(&put_in(&s.lib, &[day], Some(secret), &Originals::Delete, &QUIET).unwrap(), 1);
        drop(held.1);
        assert!(!s.pics.join("day.mp4").exists());
        assert_eq!(s.has(), ["Secret/day.mp4"]);
        done(s);
    }
}

/// Going through Hizou's own folder leaves what's just being written there alone.
#[test]
fn tidying_leaves_the_list_thats_being_written() {
    let s = Set::with_pin("tidy-list");
    let p = s.lib.dir.join("vault.list.partial");
    std::fs::write(&p, b"half").unwrap();
    secure::tidy(&s.lib, &|_, _, _| {}, &|| false).unwrap();
    assert!(p.exists());
    keep(&s.lib);
    done(s);
}

/// The PC's folder comes without its library, and the phone has a vault folder with a list of its own.
#[test]
fn the_pcs_files_without_a_library_beside_the_phones_list() {
    let s = Set::with_pin("pc-files");
    // (Nothing in the vault's own folders: here both are Windows, so they'd be the same ones.)
    s.lib.db().execute("update roots set guard=1", []).unwrap();
    secure::encrypt(&s.lib, &QUIET).unwrap();
    let copy = s.base.join("copy");
    secure::back_up(&s.lib, &copy, &QUIET).unwrap();
    let phone = Lib::open(&s.base.join("phone")).unwrap();
    db::number_high(&phone.db()).unwrap();
    crate::bring::bring(&phone, &copy, PASSWORD).unwrap();
    secure::use_dir(&phone, &s.base.join("own")).unwrap();
    make(&phone, None, "Mine").unwrap();
    let turn = phone.meta(super::TURN);
    assert!(turn.is_some());
    std::fs::remove_dir_all(copy.join("library")).unwrap();
    crate::bring::bring(&phone, &copy, PASSWORD).unwrap();
    assert!(phone.meta(super::TURN) >= turn);
    assert_eq!(n(&phone, "select count(*) from folders where name='Mine'"), 1);
    assert_eq!(n(&phone, "select count(*) from files where name='day.mp4' and missing=0"), 1);
    drop(phone);
    done(s);
}

/// Without folders in the vault there never was a list in it, and none is waited for.
#[test]
fn without_vault_folders_no_list_is_waited_for() {
    let s = Set::with_pin("never-any");
    s.lib.db().execute("update roots set guard=2", []).unwrap();
    secure::encrypt(&s.lib, &QUIET).unwrap();
    keep(&s.lib);
    assert!(s.lib.meta(super::TURN).is_some());
    let then = s.then();
    std::fs::remove_file(s.lib.dir.join(BESIDE)).unwrap();
    let s = s.back(&then);
    assert!(!waiting(&s));
    done(s);
}

/* What the third look found. */

impl Set {
    /// What secure::wake does, in its order.
    fn wake(&self) {
        if secure::count_run(&self.lib).is_ok() {
            let _ = secure::empty_trash(&self.lib, false);
        }
        keep(&self.lib);
        let _ = recover(&self.lib);
        keep(&self.lib);
    }
    /// Closed and opened again.
    fn again(self) -> Set {
        let Set { base, lib, pics } = self;
        let (data, keys) = (base.join("data"), lib.keys().unwrap());
        drop(lib);
        let lib = Lib::open(&data).unwrap();
        lib.enter(keys, false).unwrap();
        let s = Set { base, lib, pics };
        s.wake();
        s
    }
    fn place(&self, f: i64) -> (String, bool, bool) {
        self.lib.db().query_row("select d.path||'/'||f.name,f.blob is not null,f.missing from files f join folders d on d.id=f.folder_id where f.id=?1", [f], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap()
    }
}
fn picture(c: u8, n: u32) -> Vec<u8> {
    let mut o = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(n, n, image::Rgb([c, c, c])).write_to(&mut o, image::ImageFormat::Png).unwrap();
    o.into_inner()
}

/// The vault folder has another address than in the backup. What was in the bin then stays all the same.
#[test]
fn what_stays_in_the_bin_stays_at_another_address() {
    for (i, how) in ["the list beside knows", "chosen by hand", "two become one"].into_iter().enumerate() {
        let s = Set::with_pin(&format!("stays-moved-{i}"));
        s.lib.db().execute("update roots set guard=2", []).unwrap();
        secure::encrypt(&s.lib, &QUIET).unwrap();
        secure::remove_originals(&s.lib, 0, true, &QUIET).unwrap();
        secure::count_run(&s.lib).unwrap();
        keep(&s.lib);
        let day = id(&s.lib, "day.mp4");
        let b = blob_of(&s, day);
        in_the_bin(&s, day);
        let then = s.then();
        assert_eq!(crate::trash::restore(&s.lib, &[format!("v:{b}")], &|_| Vec::new()).unwrap().done, 1);
        let moved = s.base.join("vault-f");
        std::fs::rename(s.vault(), &moved).unwrap();
        if i == 0 {
            secure::repoint(&s.lib, 1, &moved).unwrap();
            keep(&s.lib);
        }
        let s = s.back(&then);
        s.wake();
        if i == 1 {
            secure::use_dir(&s.lib, &moved).unwrap();
            keep(&s.lib);
        }
        if i == 2 {
            s.lib.db().execute("insert into vaults(path) values(?1)", [moved.to_string_lossy()]).unwrap();
            secure::repoint(&s.lib, 1, &moved).unwrap();
            keep(&s.lib);
        }
        for _ in 0..3 {
            s.days_go_by();
        }
        let mut all = Vec::new();
        vault::find_sealed(&moved.join("files"), &mut all);
        assert!(all.iter().any(|p| p.ends_with(bare(&b))), "{how}: it's the only one");
        assert!(secure::staying(&s.lib.db()).unwrap().contains(bare(&b)), "{how}");
        done(s);
    }
}

/// Turning encryption on isn't putting a library back.
#[test]
fn the_first_start_after_turning_it_on_is_an_ordinary_one() {
    for restores in [false, true] {
        let s = Set::with_pin(&format!("first-start-{restores}"));
        let (day, hill) = (id(&s.lib, "day.mp4"), id(&s.lib, "pics/deep/hill.png"));
        put_in(&s.lib, &[day, hill], None, &Originals::Delete, &QUIET).unwrap();
        let (b, h) = (blob_of(&s, day), blob_of(&s, hill));
        in_the_bin(&s, day);
        in_the_bin(&s, hill);
        let s = if restores {
            assert_eq!(crate::trash::restore(&s.lib, &[format!("v:{h}")], &|_| Vec::new()).unwrap().done, 1);
            s
        } else {
            s.again()
        };
        s.lib.unlocked.store(true, Ordering::Relaxed);
        assert!(crate::trash::list(&s.lib).unwrap().0.iter().all(|e| !e.stays));
        s.days_go_by();
        assert!(!on_disk(&s, &b) && on_disk(&s, &h) == restores);
        done(s);
    }
}

/// Another program looks at the counter for a moment while Hizou starts.
#[cfg(windows)]
#[test]
fn a_counter_thats_held_isnt_a_backup() {
    use std::os::windows::fs::OpenOptionsExt;
    let s = Set::with_pin("counter-held");
    let day = id(&s.lib, "day.mp4");
    put_in(&s.lib, &[day], None, &Originals::Delete, &QUIET).unwrap();
    in_the_bin(&s, day);
    let held = std::fs::File::options().read(true).share_mode(0).open(s.lib.dir.join("vault.run")).unwrap();
    std::thread::scope(|x| {
        x.spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(120));
            drop(held);
        });
        secure::count_run(&s.lib).unwrap();
    });
    assert!(secure::staying(&s.lib.db()).unwrap().is_empty());
    done(s);
}

/// Cut off before the lists were written, and the drive it went to is away at the next start.
#[test]
fn what_was_taken_out_isnt_hidden_again() {
    let s = Set::with_pin("out-cut");
    s.wake();
    let secret = make(&s.lib, None, "Secret").unwrap();
    hide(&s.lib, secret, true).unwrap();
    let day = id(&s.lib, "day.mp4");
    put_in(&s.lib, &[day], Some(secret), &Originals::Delete, &QUIET).unwrap();
    let lists = [s.lib.dir.join(BESIDE), s.vault().join(vault::PLACES[0])].map(|p| (std::fs::read(&p).unwrap(), p));
    fine(&put_out(&s.lib, &[day], None, &QUIET).unwrap(), 1);
    lists.iter().for_each(|l| std::fs::write(&l.1, &l.0).unwrap());
    s.lib.db().execute("update meta set value=?1 where key='places_turn'", [Beside::read(&s.lib, &s.lib.keys().unwrap()).unwrap().places.turn.to_string()]).unwrap();
    std::fs::rename(&s.pics, s.base.join("pics-off")).unwrap();
    let s = s.again();
    assert!(!mine(&s.place(day).0), "{:?}", s.place(day));
    std::fs::rename(s.base.join("pics-off"), &s.pics).unwrap();
    look_again(&s.lib);
    let s = s.again();
    look_again(&s.lib);
    let p = s.place(day);
    assert!(p.0.ends_with("day.mp4") && !mine(&p.0) && !p.1 && !p.2, "{p:?}");
    assert_eq!(n(&s.lib, "select count(*) from files where name like 'day%'"), 1);
    done(s);
}

/// Another picture has the name that the hidden one had.
#[test]
fn another_picture_with_its_old_name_shows_nothing_of_it() {
    let s = Set::with_pin("old-name");
    let at = s.pics.join("one.png");
    std::fs::write(&at, picture(10, 8)).unwrap();
    look_again(&s.lib);
    let one = id(&s.lib, "one.png");
    let item = n(&s.lib, &format!("select item_id from files where id={one}"));
    let then = s.then();
    let secret = make(&s.lib, None, "Secret").unwrap();
    hide(&s.lib, secret, true).unwrap();
    put_in(&s.lib, &[one], Some(secret), &Originals::Delete, &QUIET).unwrap();
    std::fs::write(&at, picture(250, 30)).unwrap();
    look_again(&s.lib);
    std::fs::rename(s.vault(), s.base.join("off")).unwrap();
    let s = s.back(&then);
    s.wake();
    let shown = |s: &Set| n(&s.lib, &format!("select count(*) from files f join folders d on d.id=f.folder_id join roots r on r.id=d.root_id where r.private=0 and f.item_id={item}"));
    assert_eq!(shown(&s), 0);
    look_again(&s.lib);
    assert_eq!((shown(&s), s.ordinary("one")), (0, 1), "the other one is an ordinary picture");
    std::fs::rename(s.base.join("off"), s.vault()).unwrap();
    s.days_go_by();
    assert_eq!((shown(&s), s.ordinary("one"), s.has()), (0, 1, vec!["Secret/one.png".to_string()]));
    done(s);
}

/// An entry with the same number that was another size or had another time isn't the hidden file.
#[test]
fn only_the_same_file_goes_out_of_sight() {
    for what in ["size", "mtime"] {
        let s = Set::with_pin(&format!("same-only-{what}"));
        let then = s.then();
        let secret = make(&s.lib, None, "Secret").unwrap();
        hide(&s.lib, secret, true).unwrap();
        let sea = id(&s.lib, "pics/sea.png");
        put_in(&s.lib, &[sea], Some(secret), &Originals::Delete, &QUIET).unwrap();
        std::fs::rename(s.vault(), s.base.join("off")).unwrap();
        let keys = s.lib.keys().unwrap();
        let mut b = Beside::newest(&s.lib, &keys).unwrap();
        assert_eq!(b.came.len(), 1);
        if what == "size" { b.came[0].size += 1 } else { b.came[0].mtime -= 5000 }
        b.write(&s.lib, &keys).unwrap();
        let s = s.back(&then);
        assert_eq!(s.ordinary("sea"), 1, "{what}");
        done(s);
    }
}

/// Cut off while the originals go, the library damaged, and the drive away.
#[test]
fn hidden_while_it_was_moving_in() {
    let s = Set::with_pin("moving-hidden");
    s.wake();
    let then = s.then();
    let secret = make(&s.lib, None, "Secret").unwrap();
    hide(&s.lib, secret, true).unwrap();
    let held = std::cell::RefCell::new(Vec::new());
    let beside = s.lib.dir.join(BESIDE);
    let put = |p: &[PathBuf], _: &[(u64, i64)]| {
        *held.borrow_mut() = std::fs::read(&beside).unwrap();
        p.iter().for_each(|p| std::fs::remove_file(p).unwrap());
        p.to_vec()
    };
    fine(&put_in(&s.lib, &[id(&s.lib, "day.mp4")], Some(secret), &Originals::Bin(&put), &QUIET).unwrap(), 1);
    std::fs::write(&beside, &*held.borrow()).unwrap();
    std::fs::rename(s.vault(), s.base.join("off")).unwrap();
    let s = s.back(&then);
    s.wake();
    assert_eq!(s.ordinary("day"), 0);
    std::fs::rename(s.base.join("off"), s.vault()).unwrap();
    for _ in 0..2 {
        s.days_go_by();
    }
    assert_eq!((s.ordinary("day"), s.has()), (0, vec!["Secret/day.mp4".to_string()]));
    done(s);
}

/// Two vault folders. The newest list is damaged, and the other folder has an older one.
#[test]
fn another_folders_older_list_shows_nothing() {
    let s = Set::with_pin("older-list");
    let trips = make(&s.lib, None, "Trips").unwrap();
    let v2 = s.base.join("v2");
    secure::use_dir(&s.lib, &v2).unwrap();
    put_in(&s.lib, &[id(&s.lib, "day.mp4")], Some(trips), &Originals::Delete, &QUIET).unwrap();
    keep(&s.lib);
    std::fs::rename(s.vault(), s.base.join("off")).unwrap();
    hide(&s.lib, trips, true).unwrap();
    std::fs::rename(s.base.join("off"), s.vault()).unwrap();
    let v1 = s.vault();
    let file = KeyFile::read(&s.base.join("data").join(vault::KEY_FILE)).unwrap();
    let keys = s.lib.keys().unwrap();
    let Set { base, lib, pics } = s;
    drop(lib);
    std::fs::write(v2.join(vault::PLACES[0]), b"rubbish").unwrap();
    let new = Lib::open(&base.join("data2")).unwrap();
    secure::encrypt_library(&new, &file, keys).unwrap();
    new.set_meta("pin", Some("x")).unwrap();
    new.has_pin.store(true, Ordering::Relaxed);
    new.unlocked.store(false, Ordering::Relaxed);
    secure::use_dir(&new, &v2).unwrap();
    secure::use_dir(&new, &v1).unwrap();
    let s = Set { base, lib: new, pics };
    s.days_go_by();
    assert_eq!(s.shows("day"), 0);
    let told = told(&s.lib.db()).unwrap();
    assert_eq!(told.1.len(), 1, "{told:?}");
    s.lib.unlocked.store(true, Ordering::Relaxed);
    go_on(&s.lib, told.1[0]).unwrap();
    s.days_go_by();
    assert_eq!(s.has(), ["Trips/day.mp4"]);
    done(s);
}

/// An address that leads nowhere is forgotten, and stays so.
#[test]
fn a_dead_address_doesnt_come_back() {
    let s = Set::with_pin("dead-address");
    put_in(&s.lib, &[id(&s.lib, "day.mp4")], None, &Originals::Delete, &QUIET).unwrap();
    s.lib.db().execute("insert into vaults(path) values('Z:/gone')", []).unwrap();
    keep(&s.lib);
    let s = s.again();
    let gone = n(&s.lib, "select id from vaults where path='Z:/gone'");
    // With a PIN, a drive that's away may hold the only list of what was hidden since: it's waited for
    // until somebody who unlocked says to go on without it (Astra's round 2, 0001).
    secure::adopt(&s.lib).unwrap();
    assert_eq!(n(&s.lib, "select count(*) from vaults"), 2, "waited for, not forgotten by itself");
    assert_eq!(told(&s.lib.db()).unwrap().1, [gone]);
    s.lib.unlocked.store(true, Ordering::Relaxed);
    go_on(&s.lib, gone).unwrap();
    assert_eq!(n(&s.lib, "select count(*) from vaults"), 1);
    let s = s.again();
    secure::adopt(&s.lib).unwrap();
    assert_eq!(n(&s.lib, "select count(*) from vaults"), 1, "and it doesn't come back");
    let s = s.again();
    assert_eq!(n(&s.lib, "select count(*) from vaults"), 1);
    done(s);
}

/// A phone that brings the PC's library again keeps its own PIN in the list beside it.
#[test]
fn the_list_is_written_after_bringing() {
    let s = Set::with_pin("after-bringing");
    put_in(&s.lib, &[id(&s.lib, "day.mp4")], None, &Originals::Delete, &QUIET).unwrap();
    let copy = s.base.join("copy");
    secure::back_up(&s.lib, &copy, &QUIET).unwrap();
    let phone = Lib::open(&s.base.join("phone")).unwrap();
    db::number_high(&phone.db()).unwrap();
    crate::bring::bring(&phone, &copy, PASSWORD).unwrap();
    secure::use_dir(&phone, &s.base.join("own")).unwrap();
    make(&phone, None, "Mine").unwrap();
    crate::bring::bring(&phone, &copy, PASSWORD).unwrap();
    let b = Beside::read(&phone, &phone.keys().unwrap()).expect("a list beside it");
    assert_eq!(b.pin, phone.meta("pin"));
    drop(phone);
    done(s);
}

/// The damaged list is in another vault folder than the files it's about. It isn't written over then.
#[test]
fn a_damaged_list_stays_while_it_may_say_whats_hidden() {
    for looked in [false, true] {
        let s = Set::with_pin(&format!("damaged-stays-{looked}"));
        let v1 = s.vault();
        let trips = make(&s.lib, None, "Trips").unwrap();
        put_in(&s.lib, &[id(&s.lib, "day.mp4")], Some(trips), &Originals::Delete, &QUIET).unwrap();
        let v2 = s.base.join("v2");
        secure::use_dir(&s.lib, &v2).unwrap();
        keep(&s.lib);
        std::fs::rename(&v1, s.base.join("off")).unwrap();
        hide(&s.lib, trips, true).unwrap();
        std::fs::rename(s.base.join("off"), &v1).unwrap();
        let file = KeyFile::read(&s.base.join("data").join(vault::KEY_FILE)).unwrap();
        let keys = s.lib.keys().unwrap();
        let Set { base, lib, pics } = s;
        drop(lib);
        std::fs::write(v2.join(vault::PLACES[0]), b"rubbish").unwrap();
        let new = Lib::open(&base.join("data2")).unwrap();
        secure::encrypt_library(&new, &file, keys).unwrap();
        new.set_meta("pin", Some("x")).unwrap();
        new.has_pin.store(true, Ordering::Relaxed);
        new.unlocked.store(false, Ordering::Relaxed);
        secure::use_dir(&new, &v2).unwrap();
        secure::use_dir(&new, &v1).unwrap();
        let s = Set { base, lib: new, pics };
        if looked {
            secure::adopt(&s.lib).unwrap();
        }
        for _ in 0..3 {
            s.days_go_by();
            assert_eq!(s.shows("day"), 0);
            assert_eq!(told(&s.lib.db()).unwrap().1.len(), 1);
        }
        s.lib.unlocked.store(true, Ordering::Relaxed);
        let unread = told(&s.lib.db()).unwrap().1[0];
        go_on(&s.lib, unread).unwrap();
        s.days_go_by();
        assert_eq!((s.has(), told(&s.lib.db()).unwrap().1.len()), (vec!["Trips/day.mp4".to_string()], 0), "somebody decided");
        done(s);
    }
}

/// A phone that opened the PC's library: its next start is an ordinary one, and what it's about goes along.
#[test]
fn the_first_start_after_bringing_is_an_ordinary_one() {
    let s = Set::with_pin("first-after-bringing");
    put_in(&s.lib, &[id(&s.lib, "day.mp4")], None, &Originals::Delete, &QUIET).unwrap();
    let copy = s.base.join("copy");
    secure::back_up(&s.lib, &copy, &QUIET).unwrap();
    let phone = Lib::open(&s.base.join("phone")).unwrap();
    db::number_high(&phone.db()).unwrap();
    phone.set_meta(library::SHOTS, Some("1")).unwrap();
    crate::bring::bring(&phone, &copy, PASSWORD).unwrap();
    assert_eq!(phone.meta(library::SHOTS).as_deref(), Some("1"));
    secure::use_dir(&phone, &s.base.join("own")).unwrap();
    phone.db().execute("insert into vault_trash values('1/ab.hzv',7,?1,0)", [now()]).unwrap();
    secure::count_run(&phone).unwrap();
    assert!(secure::staying(&phone.db()).unwrap().is_empty());
    phone.set_meta(secure::STAYS, Some("ab.hzv")).unwrap();
    crate::bring::bring(&phone, &copy, PASSWORD).unwrap();
    assert!(secure::staying(&phone.db()).unwrap().contains("ab.hzv"));
    drop(phone);
    done(s);
}
