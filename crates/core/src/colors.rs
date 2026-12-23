//! Colour names a folder or host can be marked with.
//!
//! Only the name is stored; the UI decides the exact tone.

use crate::inherit::Inheritable;

/// Every colour name the UI knows how to draw.
pub const COLORS: &[&str] = &[
    "red", "orange", "yellow", "green", "teal", "blue", "violet", "pink",
];

/// The known name behind a user supplied one; `None` when it is empty or unknown.
pub fn normalize_color(raw: &str) -> Option<String> {
    let name = raw.trim().to_ascii_lowercase();
    COLORS.contains(&name.as_str()).then_some(name)
}

/// Replace an unknown colour in a settings field with "no colour".
pub fn clean_color(field: &mut Inheritable<Option<String>>) {
    if let Inheritable::Value(value) = field {
        *value = value.as_deref().and_then(normalize_color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_names_are_kept() {
        assert_eq!(normalize_color(" Red "), Some("red".into()));
        assert_eq!(normalize_color("#ff0000"), None);
        assert_eq!(normalize_color(""), None);

        let mut field = Inheritable::Value(Some("mauve".to_owned()));
        clean_color(&mut field);
        assert_eq!(field, Inheritable::Value(None));
        let mut inherit = Inheritable::Inherit;
        clean_color(&mut inherit);
        assert!(inherit.is_inherit());
    }
}
