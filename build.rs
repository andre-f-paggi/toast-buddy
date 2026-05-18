fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() == "windows" {
        let mut res = winres::WindowsResource::new();
        res.set_manifest_file("src/toast-buddy.manifest");
        if std::path::Path::new("assets/tray.ico").exists() {
            res.set_icon("assets/tray.ico");
        }
        res.compile().expect("winres compile failed");
    }
}
