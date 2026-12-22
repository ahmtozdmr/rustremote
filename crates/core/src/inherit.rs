//! Generic inheritance wrapper for folder/connection settings.

use serde::{Deserialize, Serialize};

/// A setting value that either inherits from its parent layer or explicitly overrides it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Inheritable<T> {
    /// Inherit the effective value from the enclosing folder or tree defaults.
    #[default]
    Inherit,
    /// Explicitly override the inherited value.
    Value(T),
}

impl<T: Clone> Inheritable<T> {
    /// Returns `true` when this field inherits from its parent layer.
    pub fn is_inherit(&self) -> bool {
        matches!(self, Self::Inherit)
    }

    /// Returns the explicit override value, if set.
    pub fn as_value(&self) -> Option<&T> {
        match self {
            Self::Inherit => None,
            Self::Value(value) => Some(value),
        }
    }

    /// Overwrite `target` if this layer specifies an explicit value.
    pub fn apply_to(&self, target: &mut T) {
        if let Self::Value(value) = self {
            *target = value.clone();
        }
    }
}

impl<T> From<T> for Inheritable<T> {
    fn from(value: T) -> Self {
        Self::Value(value)
    }
}

#[cfg(test)]
mod tests {
    use super::Inheritable;

    #[test]
    fn default_is_inherit() {
        let field: Inheritable<String> = Inheritable::default();
        assert!(field.is_inherit());
        assert_eq!(field.as_value(), None);
    }

    #[test]
    fn apply_to_overwrites_only_on_value() {
        let mut target = "initial".to_string();

        let inherited: Inheritable<String> = Inheritable::Inherit;
        inherited.apply_to(&mut target);
        assert_eq!(target, "initial");

        let explicit = Inheritable::from("override".to_string());
        assert!(!explicit.is_inherit());
        assert_eq!(explicit.as_value().map(String::as_str), Some("override"));
        explicit.apply_to(&mut target);
        assert_eq!(target, "override");
    }
}
