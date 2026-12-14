//! [`Secret`]: a master password, a vault session token or a two-step code while the node daemon holds it.

use std::fmt;

/// A secret the node daemon holds in memory: its `Debug` and `Display` print `[secret]`, and it is never serialized,
/// so no log line, frame or error text can carry it by accident. [`Secret::expose`] is the one way to its text, for the
/// pipe or the variable it goes to.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(text: impl Into<String>) -> Secret {
        Secret(text.into())
    }

    /// The text, for the one stdin, pipe or child variable it is meant for.
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[secret]")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[secret]")
    }
}
