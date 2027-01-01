fn main() {
    let target = std::env::var("CARGO_CFG_TARGET_OS").expect("target operating system");
    if !matches!(target.as_str(), "windows" | "macos") {
        panic!("L4D2 Server Hub supports Windows and macOS only (target: {target})");
    }
    #[cfg(windows)]
    if target == "windows" {
        println!("cargo:rerun-if-changed=../../assets/icons/icon.ico");
        winresource::WindowsResource::new()
            .set_icon("../../assets/icons/icon.ico")
            .set("ProductName", "L4D2 Server Hub")
            .set("FileDescription", "L4D2 Server Hub")
            .set("CompanyName", "l4d2serverhub")
            .set("LegalCopyright", "Copyright (c) 2026 joxrays")
            .set("OriginalFilename", "l4d2-server-hub.exe")
            .compile()
            .expect("compile application icon and version resources");
    }
}
