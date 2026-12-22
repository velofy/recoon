//! Puts the icon, the version and the manifest into the Windows program.
fn main() {
    println!("cargo:rerun-if-changed=recoon.ico");
    println!("cargo:rerun-if-changed=windows.manifest");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{dir}\\windows.manifest");
    // Editions of Windows without media features lack these. Recoon then starts and says so.
    println!("cargo:rustc-link-arg-bins=delayimp.lib");
    for library in ["mf", "mfplat", "mfreadwrite"] {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{library}.dll");
    }
    println!("cargo:rustc-link-arg-bins=/IGNORE:4199");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("recoon.ico")
        .set("ProductName", "Recoon")
        .set("FileDescription", "Recoon")
        .set("CompanyName", "Velofy")
        .set("LegalCopyright", "Velofy. MIT License.")
        .set("OriginalFilename", "Recoon.exe")
        .compile()
        .expect("the icon");
}
