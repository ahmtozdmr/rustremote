//! Device passwords from an Excel file.
#![no_main]

use rustremote_importer::read_device_table;

libfuzzer_sys::fuzz_target!(|bytes: &[u8]| {
    let _ = read_device_table(bytes, None);
});
