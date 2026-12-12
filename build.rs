// Embeds the icon in the Windows executable (needs rc.exe from the Windows SDK).
fn main() {
    println!("cargo:rerun-if-changed=assets/basalt.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/basalt.ico");
        res.set("FileDescription", "Basalt Manager");
        res.set("ProductName", "Basalt Manager");
        res.set("LegalCopyright", "Copyright (c) 2026 Alejandro Gil Segura, MIT license");
        if let Err(e) = res.compile() {
            println!("cargo:warning=could not embed the icon: {e}");
        }
    }
}
