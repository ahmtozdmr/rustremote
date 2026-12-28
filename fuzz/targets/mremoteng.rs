//! `confCons.xml` of mRemoteNG.
#![no_main]

use rustremote_importer::{import_confcons, PortChoices};

libfuzzer_sys::fuzz_target!(|xml: &str| {
    let _ = import_confcons(xml, None, &PortChoices::default());
});
