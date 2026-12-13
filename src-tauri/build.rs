fn main() {
    println!("cargo:rerun-if-changed=icons/icon.ico");
    // Load the DLLs this exe depends on from System32 only, never from the folder it runs in.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg=/DEPENDENTLOADFLAG:0x800");
    }
    cutter();
    tauri_build::build()
}

/// What cuts videos: cut/cut.c, with the part of FFmpeg that tools/cutter.ps1 makes.
fn cutter() {
    println!("cargo:rerun-if-changed=cut/cut.c");
    let android = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android");
    let dir = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../vendor").join(if android { "cutter-android" } else { "cutter" });
    let first = dir.join(if android { "libavformat.a" } else { "avformat.lib" });
    println!("cargo:rerun-if-changed={}", first.display());
    if !first.is_file() {
        panic!("{} isn't there. Make it with tools/cutter.ps1 (see docs/building.md).", first.display());
    }
    // The NDK's tools can't open paths with Japanese letters in them, so they get a copy elsewhere.
    let dir = if android { away(&dir) } else { dir };
    cc::Build::new().file("cut/cut.c").include(dir.join("include")).std("c11").warnings(false).flag_if_supported("-fwrapv").compile("hizoucut");
    println!("cargo:rustc-link-search=native={}", dir.display());
    for l in ["avformat", "avcodec", "avutil"] {
        println!("cargo:rustc-link-lib=static={l}");
    }
    if !android {
        for l in ["bcrypt", "user32", "ole32"] {
            println!("cargo:rustc-link-lib={l}");
        }
    }
}

fn away(dir: &std::path::Path) -> std::path::PathBuf {
    fn copy(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let to = to.join(e.file_name());
            if e.path().is_dir() { copy(&e.path(), &to) } else { let _ = std::fs::copy(e.path(), to).unwrap(); }
        }
    }
    let to = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("cutter");
    copy(dir, &to);
    to
}
