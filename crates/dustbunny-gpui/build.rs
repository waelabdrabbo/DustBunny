fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    {
        if std::env::var("OUT_DIR").is_ok_and(|dir| dir.contains("desktop-dev")) {
            return;
        }
        let icon = "../../src-tauri/icons/icon.ico";
        println!("cargo:rerun-if-changed={icon}");
        tauri_winres::WindowsResource::new()
            .set_icon(icon)
            .set("ProductName", "DustBunny")
            .set("FileDescription", "DustBunny")
            .compile()
            .expect("the Windows icon and version resource");
    }
}
