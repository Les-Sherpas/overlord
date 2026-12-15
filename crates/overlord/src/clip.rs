//! Text cut to a length with a closing `…`, for titles, notes and notices. Each caller keeps its own unit: UTF-16 units
//! where the text meets a TS-side limit counted in JS string length, chars elsewhere.

use overlord_core::json::slice_utf16;

/// `text` cut to `max` UTF-16 units: the first `max - 1` and a closing `…` when longer, else `text` whole.
pub fn clip_utf16(text: &str, max: usize) -> String {
    if text.encode_utf16().count() <= max {
        return text.to_owned();
    }
    format!("{}…", slice_utf16(text, max.saturating_sub(1)))
}

/// `text` cut to `max` chars: the first `max - 1` and a closing `…` when longer, else `text` whole.
pub fn clip_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// `text` on one line: each run of whitespace, line breaks included, as one space, none at either end.
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_keeps_text_that_fits_and_cuts_to_exactly_max_with_an_ellipsis() {
        assert_eq!(clip_chars("abcd", 4), "abcd");
        assert_eq!(clip_chars("abcde", 4), "abc…");
        assert_eq!(clip_utf16("abcd", 4), "abcd");
        assert_eq!(clip_utf16("abcde", 4), "abc…");
        assert_eq!(clip_chars("", 0), "");
        assert_eq!(clip_chars("a", 0), "…");
    }

    #[test]
    fn clip_counts_its_own_unit() {
        // 😀 is one char and two UTF-16 units.
        assert_eq!(clip_chars("😀😀😀", 3), "😀😀😀");
        assert_eq!(clip_utf16("😀😀😀", 3), "😀…");
        assert_eq!(clip_chars("😀😀😀😀", 3), "😀😀…");
    }

    #[test]
    fn one_line_collapses_every_whitespace_run() {
        assert_eq!(one_line("  a\n\tb   c \r\n"), "a b c");
    }
}
