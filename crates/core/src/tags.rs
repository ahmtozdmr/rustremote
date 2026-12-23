//! Free-form tags on folders and hosts.
//!
//! A tag on a folder counts for every host in it. Upper and lower case mean the
//! same tag; the spelling used first is the one that is shown.

use std::collections::BTreeSet;

/// Longest tag in characters.
pub const MAX_TAG_CHARS: usize = 40;

/// Characters with a meaning in tag lists and smart folder rules.
const RESERVED: &[char] = &['#', ',', ';', '|', '+', '*', '"'];

/// A tag as it is stored: reserved characters and repeated spaces are gone.
/// `None` when nothing is left.
pub fn normalize_tag(raw: &str) -> Option<String> {
    let plain: String = raw
        .chars()
        .map(|c| {
            if c.is_control() || RESERVED.contains(&c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let joined = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = joined.chars().take(MAX_TAG_CHARS).collect();
    let tag = short.trim_end();
    (!tag.is_empty()).then(|| tag.to_owned())
}

/// What makes two tags the same: case is ignored and every Turkish i is an "i"
/// (`tagKey` in the UI does the same).
pub fn tag_key(tag: &str) -> String {
    tag.to_lowercase()
        .replace('\u{307}', "")
        .replace('\u{131}', "i")
}

/// Normalized tags without repetitions, in alphabetical order.
pub fn clean_tags<S: AsRef<str>>(raw: impl IntoIterator<Item = S>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut tags: Vec<String> = raw
        .into_iter()
        .filter_map(|tag| normalize_tag(tag.as_ref()))
        .filter(|tag| seen.insert(tag_key(tag)))
        .collect();
    tags.sort_by_key(|tag| tag_key(tag));
    tags
}

/// Tags of a text such as a CSV field, separated by `,`, `;` or `|`.
pub fn split_tags(text: &str) -> Vec<String> {
    clean_tags(text.split([',', ';', '|']))
}

/// Whether `tags` has `tag`, in any spelling.
pub fn has_tag(tags: &[String], tag: &str) -> bool {
    let key = tag_key(tag);
    tags.iter().any(|have| tag_key(have) == key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_cleaned_and_compared_without_case() {
        assert_eq!(normalize_tag("  #AKM   Kat 2 "), Some("AKM Kat 2".into()));
        assert_eq!(normalize_tag("a,b|c"), Some("a b c".into()));
        assert_eq!(normalize_tag(" #* "), None);
        assert_eq!(
            normalize_tag(&"x".repeat(90)).map(|t| t.len()),
            Some(MAX_TAG_CHARS)
        );
        assert_eq!(tag_key("L\u{130}NUX"), "linux");
        assert_eq!(tag_key("l\u{131}nux"), "linux");
        assert_eq!(
            clean_tags(["proxmox", "Ceph", "PROXMOX", ""]),
            ["Ceph", "proxmox"]
        );
        assert_eq!(split_tags("b; a,B | c"), ["a", "b", "c"]);
        assert!(has_tag(&["Ceph".into()], "ceph"));
    }
}
