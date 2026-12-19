//! Text as `/bin/sh` reads it.

/// `text` in POSIX single quotes: everything literal, a `'` closed, escaped and reopened.
pub fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}
