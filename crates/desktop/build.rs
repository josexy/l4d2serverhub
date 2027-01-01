fn main() {
    let target = std::env::var("CARGO_CFG_TARGET_OS").expect("target operating system");
    if target == "linux" {
        println!("cargo:rerun-if-env-changed=HUB_LINUX_LIB_DIR");
        if let Some(dir) = std::env::var_os("HUB_LINUX_LIB_DIR") {
            println!(
                "cargo:rustc-link-search=native={}",
                std::path::PathBuf::from(dir).display()
            );
        }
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
