//! Display cells of the status text a todo's investigation writes, as Bun's `stringWidth` counts them.

/// Characters of no display cell: controls, combining marks and zero-width characters, as inclusive code point
/// ranges, sorted and disjoint.
const ZERO_WIDTH: &[(u32, u32)] = &[
    (0x0, 0x1F),
    (0x7F, 0x9F),
    (0x300, 0x36F),
    (0x483, 0x489),
    (0x591, 0x5BD),
    (0x610, 0x61A),
    (0x64B, 0x65F),
    (0x1AB0, 0x1AFF),
    (0x1DC0, 0x1DFF),
    (0x200B, 0x200F),
    (0x2028, 0x202E),
    (0x2060, 0x2064),
    (0x20D0, 0x20FF),
    (0xFE00, 0xFE0F),
    (0xFE20, 0xFE2F),
    (0xFEFF, 0xFEFF),
    (0xE0000, 0xE01EF),
];

/// Characters of two display cells: East Asian wide and fullwidth characters and emoji, as inclusive code point
/// ranges, sorted and disjoint.
const WIDE: &[(u32, u32)] = &[
    (0x1100, 0x115F),
    (0x231A, 0x231B),
    (0x2329, 0x232A),
    (0x23E9, 0x23EC),
    (0x25FD, 0x25FE),
    (0x2614, 0x2615),
    (0x2648, 0x2653),
    (0x26AA, 0x26AB),
    (0x26BD, 0x26BE),
    (0x26C4, 0x26C5),
    (0x26F2, 0x26F5),
    (0x2705, 0x2705),
    (0x270A, 0x270B),
    (0x274C, 0x274C),
    (0x2753, 0x2757),
    (0x2795, 0x2797),
    (0x2B1B, 0x2B1C),
    (0x2E80, 0x303E),
    (0x3041, 0x33FF),
    (0x3400, 0x4DBF),
    (0x4E00, 0x9FFF),
    (0xA000, 0xA4CF),
    (0xA960, 0xA97F),
    (0xAC00, 0xD7A3),
    (0xF900, 0xFAFF),
    (0xFE10, 0xFE19),
    (0xFE30, 0xFE6F),
    (0xFF00, 0xFF60),
    (0xFFE0, 0xFFE6),
    (0x1F004, 0x1F004),
    (0x1F0CF, 0x1F0CF),
    (0x1F18E, 0x1F18E),
    (0x1F191, 0x1F19A),
    (0x1F200, 0x1F251),
    (0x1F300, 0x1F64F),
    (0x1F680, 0x1F6FF),
    (0x1F7E0, 0x1F7EB),
    (0x1F90C, 0x1F9FF),
    (0x1FA70, 0x1FAFF),
    (0x20000, 0x3FFFD),
];

/// Whether `u` falls in one of `ranges` (sorted and disjoint).
fn in_ranges(ranges: &[(u32, u32)], u: u32) -> bool {
    ranges
        .binary_search_by(|&(lo, hi)| {
            if hi < u {
                std::cmp::Ordering::Less
            } else if lo > u {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// One character's display cells, as Bun's `stringWidth` counts them: none for [`ZERO_WIDTH`], two for [`WIDE`],
/// one otherwise.
fn char_cells(c: char) -> usize {
    let u = u32::from(c);
    if in_ranges(ZERO_WIDTH, u) {
        0
    } else if in_ranges(WIDE, u) {
        2
    } else {
        1
    }
}

/// `text`'s display cells (Bun's `stringWidth`).
pub(super) fn string_width(text: &str) -> usize {
    text.chars().map(char_cells).sum()
}

/// `text` cut to at most `cells` display cells, never splitting a character.
pub(super) fn fit_cells(text: &str, cells: usize) -> String {
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        used += char_cells(c);
        if used > cells {
            break;
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use super::{WIDE, ZERO_WIDTH, fit_cells, in_ranges, string_width};

    #[test]
    fn cells_count_wide_characters_twice_and_never_split_one() {
        assert_eq!(string_width("abc"), 3);
        assert_eq!(string_width("日本"), 4);
        assert_eq!(string_width("e\u{301}"), 1);
        assert_eq!(fit_cells("日本語", 5), "日本");
        assert_eq!(fit_cells(&"a".repeat(70), 60), "a".repeat(60));
    }

    #[test]
    fn the_width_tables_are_sorted_and_disjoint_and_searched_like_a_scan() {
        for table in [ZERO_WIDTH, WIDE] {
            for pair in table.windows(2) {
                assert!(pair[0].0 <= pair[0].1 && pair[0].1 < pair[1].0, "{pair:?}");
            }
            for &(lo, hi) in table {
                for u in [lo.saturating_sub(1), lo, hi, hi + 1] {
                    let scanned = table.iter().any(|&(a, b)| (a..=b).contains(&u));
                    assert_eq!(in_ranges(table, u), scanned, "{u:#X}");
                }
            }
        }
    }
}
