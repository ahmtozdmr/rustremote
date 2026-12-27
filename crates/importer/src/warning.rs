//! What an import could not take over as it was.

use std::fmt;

use serde::Serialize;

/// A warning as a code with its values: the UI has the text in every language.
/// Never carries a password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportWarning {
    /// Key of the text, such as `no_host`.
    pub code: &'static str,
    /// Line in the file, 0 without one.
    pub line: usize,
    /// Name of the connection or column.
    pub name: String,
    /// What was found there.
    pub value: String,
    /// How many are meant.
    pub n: usize,
}

impl ImportWarning {
    /// A warning without any values.
    pub fn new(code: &'static str) -> Self {
        Self {
            code,
            line: 0,
            name: String::new(),
            value: String::new(),
            n: 0,
        }
    }

    /// Of a line of the file.
    pub fn at(line: usize, code: &'static str) -> Self {
        Self {
            line,
            ..Self::new(code)
        }
    }

    /// Add the name of a connection or column.
    pub fn name(mut self, name: &str) -> Self {
        name.clone_into(&mut self.name);
        self
    }

    /// Add what was found.
    pub fn value(mut self, value: &str) -> Self {
        value.clone_into(&mut self.value);
        self
    }

    /// Add how many are meant.
    pub fn count(mut self, n: usize) -> Self {
        self.n = n;
        self
    }
}

/// For logs and tests, not for the person.
impl fmt::Display for ImportWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} (line {}, name `{}`, value `{}`, count {})",
            self.code, self.line, self.name, self.value, self.n
        )
    }
}
