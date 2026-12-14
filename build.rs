// Embeds the icon in the Windows executable (needs rc.exe from the Windows SDK).
fn main() {
    println!("cargo:rerun-if-changed=assets/magma.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/magma.ico");
        res.set("FileDescription", "Magma");
        res.set("ProductName", "Magma");
        res.set("LegalCopyright", "Copyright (c) 2026 Alejandro Gil Segura, GPL-3.0 license");
        if let Err(e) = res.compile() {
            println!("cargo:warning=could not embed the icon: {e}");
        }
    }
}
