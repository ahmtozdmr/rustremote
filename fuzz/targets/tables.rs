//! Port, neighbour, MAC and ARP tables. The first byte chooses the device type.
#![no_main]

use rustremote_core::net_tables::{read_tables, NetKind, NetScope};

libfuzzer_sys::fuzz_target!(|bytes: &[u8]| {
    let Some((first, text)) = bytes.split_first() else {
        return;
    };
    let kind = NetKind::ALL[usize::from(*first) % NetKind::ALL.len()];
    let text = String::from_utf8_lossy(text).into_owned();
    for scope in [NetScope::Ports, NetScope::Where] {
        let answers = vec![text.clone(); kind.reads(scope).len()];
        read_tables(kind, scope, &answers, true);
    }
});
