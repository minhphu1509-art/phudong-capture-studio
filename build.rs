fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=installer/app.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set_manifest_file("installer/app.manifest");
        res.set("ProductName", "PhuDong Capture Studio");
        res.set(
            "FileDescription",
            "Screenshot and screen recorder by PhuDong AI",
        );
        res.set("CompanyName", "PhuDong AI - 0766771509");
        res.set("LegalCopyright", "Copyright © PhuDong AI - 0766771509");
        if let Err(e) = res.compile() {
            eprintln!("warning: Windows resource compile failed: {e}");
        }
    }
}
