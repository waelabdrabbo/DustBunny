fn main() {
    // macOS dev builds embed icon.icns in the binary and set it as the
    // application icon, so an icon change has to re-run this build script.
    println!("cargo:rerun-if-changed=icons");
    tauri_build::build()
}
