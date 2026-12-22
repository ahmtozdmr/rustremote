//! The bundle icons must exist with the sizes Windows / the installers expect.

use std::path::Path;

fn read(rel: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Width and height from a PNG's IHDR chunk.
fn png_size(bytes: &[u8]) -> (u32, u32) {
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "not a PNG");
    let w = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let h = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    (w, h)
}

#[test]
fn bundle_icons_exist_with_expected_sizes() {
    let conf = String::from_utf8(read("tauri.conf.json")).unwrap();
    for icon in [
        "icons/32x32.png",
        "icons/128x128.png",
        "icons/128x128@2x.png",
        "icons/icon.ico",
    ] {
        assert!(conf.contains(icon), "bundle.icon is missing {icon}");
    }
    assert_eq!(png_size(&read("icons/32x32.png")), (32, 32));
    assert_eq!(png_size(&read("icons/128x128.png")), (128, 128));
    assert_eq!(png_size(&read("icons/128x128@2x.png")), (256, 256));
    let (w, h) = png_size(&read("icons/icon.png"));
    assert!(w >= 512 && w == h);
}

#[test]
fn windows_ico_has_taskbar_and_explorer_sizes() {
    let ico = read("icons/icon.ico");
    assert_eq!(&ico[..4], &[0, 0, 1, 0], "not an ICO file");
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    // ICONDIRENTRY: width byte, 0 means 256.
    let sizes: Vec<u32> = (0..count)
        .map(|i| match ico[6 + i * 16] {
            0 => 256,
            w => u32::from(w),
        })
        .collect();
    for needed in [16, 24, 32, 48, 256] {
        assert!(
            sizes.contains(&needed),
            "icon.ico lacks {needed}px ({sizes:?})"
        );
    }
}
