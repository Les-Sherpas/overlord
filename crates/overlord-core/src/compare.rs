//! Python's `sorted()` on strings, as TS's `<` computes it: by UTF-16 code unit. Rust's
//! `Ord for str` orders by code point, which differs for characters past U+FFFF against U+E000–U+FFFF (`😀` sorts
//! before `！` in TS, after it in Rust): sort with this wherever the order must match TS's.

use std::cmp::Ordering;

/// `a` against `b` by UTF-16 code unit.
pub fn compare_strings(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

#[cfg(test)]
mod tests {
    use super::compare_strings;
    use std::cmp::Ordering;

    /// Expected values from `bun -e 'console.log(a < b)'`.
    #[test]
    fn orders_by_utf16_unit_as_ts_does() {
        assert_eq!(compare_strings("a", "b"), Ordering::Less);
        assert_eq!(compare_strings("b", "a"), Ordering::Greater);
        assert_eq!(compare_strings("Z", "a"), Ordering::Less);
        assert_eq!(compare_strings("ab", "ab"), Ordering::Equal);
        assert_eq!(compare_strings("ab", "abc"), Ordering::Less);
        assert_eq!(compare_strings("\u{1F600}", "\u{FF01}"), Ordering::Less);
        assert!("\u{1F600}" > "\u{FF01}");
    }
}
