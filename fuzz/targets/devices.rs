//! Inventory, state and firewall answers. The first byte chooses the device type.
#![no_main]

use rustremote_core::device_config::ConfigKind;
use rustremote_core::device_inventory::read_inventory;
use rustremote_core::device_state::{read_state, state_commands};
use rustremote_core::policy_lookup::FirewallKind;

const KINDS: [ConfigKind; 5] = [
    ConfigKind::Huawei,
    ConfigKind::Juniper,
    ConfigKind::Cisco,
    ConfigKind::Fortigate,
    ConfigKind::Paloalto,
];

libfuzzer_sys::fuzz_target!(|bytes: &[u8]| {
    let Some((first, text)) = bytes.split_first() else {
        return;
    };
    let kind = KINDS[usize::from(*first) % KINDS.len()];
    let text = String::from_utf8_lossy(text);
    read_inventory(kind, &text);
    for (topic, _) in state_commands(kind) {
        read_state(kind, *topic, &text);
    }
    for firewall in [
        FirewallKind::Fortigate,
        FirewallKind::Paloalto,
        FirewallKind::Juniper,
    ] {
        firewall.read(&text);
    }
});
