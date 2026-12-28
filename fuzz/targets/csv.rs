//! Host list as CSV.
#![no_main]

use rustremote_importer::{decode_text, import_csv, PortChoices};

libfuzzer_sys::fuzz_target!(|bytes: &[u8]| {
    let _ = import_csv(&decode_text(bytes), &PortChoices::default());
});
