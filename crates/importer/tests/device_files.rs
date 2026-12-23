//! Device password tables in real Excel files (sample data only).

use rustremote_importer::{read_device_table, ImportError, SkipReason};

fn read(name: &str) -> Vec<u8> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");
    std::fs::read(format!("{dir}{name}")).expect("test file")
}

#[test]
fn excel_files_with_merged_cells_numbers_and_dates() {
    for name in ["devices.xlsx", "devices.xls"] {
        let table = read_device_table(&read(name), None).expect(name);
        assert_eq!(table.sheets, ["Notlar", "Şifreler"], "{name}");
        // The first sheet has no table.
        assert_eq!(table.sheet.as_deref(), Some("Şifreler"), "{name}");
        let map = table.suggested();
        assert_eq!(
            (map.host, map.ip, map.password),
            (Some(1), Some(2), Some(5))
        );
        assert_eq!(table.columns()[0].1.letter, "B");

        let found = table.logins(&map);
        let rows: Vec<_> = found
            .rows
            .iter()
            .map(|r| {
                let address = r.login.address().to_string();
                (
                    r.line,
                    address,
                    r.login.username.as_str(),
                    r.password.as_str(),
                )
            })
            .collect();
        let row = |line, address: &str, user, password| (line, address.to_owned(), user, password);
        assert_eq!(
            rows,
            [
                row(4, "192.0.2.5", "root", "ornek-1"),
                row(5, "192.0.2.5", "root@pam", "ornek-2"),
                row(6, "192.0.2.2", "admin", "123456"),
                row(8, "192.0.2.1", "admin", " bosluk "),
            ],
            "{name}"
        );
        assert!(found.rows[2].number && !found.rows[0].number);
        assert!(found.rows[3].spaces);
        // Excel turned this password into a date.
        assert_eq!(found.skipped, [(7, SkipReason::Unusable)]);
    }
}

#[test]
fn another_sheet_can_be_chosen() {
    let table = read_device_table(&read("devices.xlsx"), Some("Notlar")).expect("sheet");
    assert_eq!((table.len(), table.suggested().password), (1, None));
    assert!(read_device_table(&read("devices.xlsx"), Some("yok")).is_err());
}

#[test]
fn a_file_with_a_password_says_so() {
    let refused = read_device_table(&read("protected.xlsx"), None);
    assert!(matches!(refused, Err(ImportError::ProtectedFile)));
}
