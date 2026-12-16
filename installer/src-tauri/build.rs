fn main() {
    println!("cargo:rerun-if-changed=../../src-tauri/icons/icon.ico");
    // Load the DLLs this exe depends on from System32 only, never from the folder it runs in
    // (a setup in Downloads or Temp could otherwise pick up a planted DLL).
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg=/DEPENDENTLOADFLAG:0x800");
    }
    // Keep only digests in setup. A locally changed player script or notice stays.
    use sha2::{Digest, Sha256};
    let mut table = String::from("&[");
    for (name, source) in [
        ("player/player.lua", "src-tauri/player/player.lua"),
        ("licenses/Hizou.txt", "LICENSE"),
        ("licenses/Hizou additional terms.txt", "ADDITIONAL-TERMS.md"),
        ("licenses/Third party.txt", "THIRD_PARTY.md"),
        ("licenses/libraries.txt", "licenses/libraries.txt"),
        ("licenses/IBM Plex.txt", "installer/ui/fonts/OFL.txt"),
        ("licenses/onnxruntime.txt", "vendor/ort/LICENSE"),
        ("licenses/onnxruntime-third-party.txt", "vendor/ort/ThirdPartyNotices.txt"),
        ("licenses/DirectML.txt", "vendor/ort/LICENSE.txt"),
    ] {
        let path = format!("../../{source}");
        println!("cargo:rerun-if-changed={path}");
        let bytes = std::fs::read(path).expect("missing setup resource");
        table.push_str(&format!("({name:?}, {}, \"{:x}\"),", bytes.len(), Sha256::digest(&bytes)));
    }
    table.push(']');
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out.join("inventory.rs"), table).unwrap();
    tauri_build::build()
}
