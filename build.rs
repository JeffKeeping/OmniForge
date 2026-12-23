fn main() {
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-changed=icons/32x32.png");
    println!("cargo:rerun-if-changed=icons/128x128.png");
    println!("cargo:rerun-if-changed=icons/icon.png");
    println!("cargo:rerun-if-changed=app.manifest");

    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("icons/icon.ico");
        res.set_manifest_file("app.manifest");
        res.set("ProductName", "OmniForge");
        res.set("FileDescription", "OmniForge — Pure Rust Windows System Utility Suite");
        res.set("LegalCopyright", "Copyright (c) OmniForge");
        if let Err(e) = res.compile() {
            eprintln!("warning: winresource compile failed: {e}");
        }
    }
}
