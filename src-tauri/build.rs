fn main() {
    // The Windows .exe resource icon and the default window icon are embedded
    // at compile time; rebuild when any icon or the config changes so a new
    // logo never leaves a stale icon in an incremental build.
    println!("cargo:rerun-if-changed=icons");
    println!("cargo:rerun-if-changed=tauri.conf.json");
    tauri_build::build();
}
