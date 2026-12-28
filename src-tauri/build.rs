fn main() {
    // The Windows .exe resource icon and the default window icon are embedded
    // at compile time; rebuild when any icon or the config changes so a new
    // logo never leaves a stale icon in an incremental build.
    println!("cargo:rerun-if-changed=icons");
    println!("cargo:rerun-if-changed=tauri.conf.json");
    system_libraries_only();
    tauri_build::build();
}

/// Windows looks for the libraries the program is linked with only in System32,
/// not first in the folder of the program: a file placed beside the portable
/// copy, such as a false `mpr.dll`, is not loaded. The program brings no library
/// of its own. `tests/system_libraries.rs` checks the result.
fn system_libraries_only() {
    let target = |name| std::env::var(format!("CARGO_CFG_TARGET_{name}")).unwrap_or_default();
    if target("OS") == "windows" && target("ENV") == "msvc" {
        // 0x800 = LOAD_LIBRARY_SEARCH_SYSTEM32
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
}
