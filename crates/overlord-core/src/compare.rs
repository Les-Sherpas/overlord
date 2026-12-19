//! String order by UTF-16 code unit, as JavaScript's `<` computes it. Rust's `Ord for str` orders by code point, which
//! differs for characters past U+FFFF against U+E000–U+FFFF (`😀` sorts before `！` in JS, after it in Rust): sort
//! with this wherever the order must match JavaScript's.

use std::cmp::Ordering;

/// `a` against `b` by UTF-16 code unit.
pub fn compare_strings(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}
