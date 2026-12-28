//! The program file must tell Windows to look for its libraries only in System32,
//! see `build.rs`.

fn number<const N: usize>(bytes: &[u8], at: usize) -> usize {
    let mut wide = [0; 8];
    wide[..N].copy_from_slice(&bytes[at..at + N]);
    usize::try_from(u64::from_le_bytes(wide)).unwrap()
}

/// `DependentLoadFlags` in the load configuration of a 64-bit program file.
fn dependent_load_flags(exe: &[u8]) -> usize {
    let pe = number::<4>(exe, 0x3c);
    assert_eq!(&exe[pe..pe + 4], b"PE\0\0", "not a Windows program");
    let optional = pe + 24;
    assert_eq!(number::<2>(exe, optional), 0x20b, "not 64-bit");
    // Entry 10 of the data directories, which start at 112.
    let config = number::<4>(exe, optional + 112 + 10 * 8);
    assert_ne!(config, 0, "no load configuration");

    let sections = optional + number::<2>(exe, pe + 20);
    let offset = (0..number::<2>(exe, pe + 6))
        .map(|n| sections + n * 40)
        .find_map(|at| {
            let start = number::<4>(exe, at + 12);
            let size = number::<4>(exe, at + 16);
            let inside = (start..start + size).contains(&config);
            inside.then(|| config - start + number::<4>(exe, at + 20))
        })
        .expect("the load configuration is in no section");
    number::<2>(exe, offset + 78)
}

#[test]
#[cfg(all(windows, target_env = "msvc"))]
fn libraries_come_from_system32_only() {
    let exe = std::fs::read(env!("CARGO_BIN_EXE_rustremote")).unwrap();
    assert_eq!(dependent_load_flags(&exe), 0x800);
}

/// Any other program: `RUSTREMOTE_EXE=<file> cargo test --test system_libraries -- --ignored`
#[test]
#[ignore = "needs a file"]
fn libraries_of_a_given_file_come_from_system32_only() {
    let exe = std::fs::read(std::env::var("RUSTREMOTE_EXE").unwrap()).unwrap();
    assert_eq!(dependent_load_flags(&exe), 0x800);
}
