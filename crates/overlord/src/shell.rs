//! Text as `/bin/sh` reads it.

/// `text` in POSIX single quotes: everything literal, a `'` closed, escaped and reopened.
pub fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::quote;

    #[test]
    fn quote_keeps_every_character_literal_even_a_single_quote() {
        assert_eq!(quote("a'b"), r"'a'\''b'");
        assert_eq!(quote("$HOME `x` \"y\" *"), "'$HOME `x` \"y\" *'");
        assert_eq!(quote(""), "''");
    }
}
