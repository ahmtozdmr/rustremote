//! What kind of device a host is: a switch of some maker, a Linux server, a database.
//!
//! The kinds themselves are in `ui/src/commands.ts` (`DEVICE_KINDS`), because only
//! the UI decides by them what it offers. Here they are ids that are kept as they
//! are, also those of a later version.

use crate::inherit::Inheritable;

/// Longest stored id.
const MAX_CHARS: usize = 32;

/// Clean the field of a settings layer; what cannot be an id is taken as not set.
pub fn clean_device_kind(field: &mut Inheritable<Option<String>>) {
    let usable = |id: &str| {
        !id.is_empty()
            && id.len() <= MAX_CHARS
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    };
    if let Inheritable::Value(id) = field {
        *id = id
            .take()
            .map(|text| text.trim().to_owned())
            .filter(|text| usable(text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ids_are_kept() {
        for (raw, kept) in [
            ("cisco", Some("cisco")),
            (" other ", Some("other")),
            ("", None),
            ("Cisco IOS", None),
            ("a\nb", None),
            (&"x".repeat(33), None),
        ] {
            let mut field = Inheritable::Value(Some(raw.to_owned()));
            clean_device_kind(&mut field);
            assert_eq!(field, Inheritable::Value(kept.map(str::to_owned)), "{raw}");
        }
        let mut field = Inheritable::Inherit;
        clean_device_kind(&mut field);
        assert!(field.is_inherit());
    }
}
