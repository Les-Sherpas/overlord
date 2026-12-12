//! Tool-call markup a model leaked into a free-text field (`…</parameter> <parameter name="progress">0.93`). Only the
//! call vocabulary is matched, never angle brackets in general: prose may name `Vec<T>`.

/// What opens leaked call markup, in a model's function-call syntax.
pub const MARKERS: [&str; 6] = [
    "<parameter",
    "</parameter>",
    "<invoke",
    "</invoke>",
    "antml:",
    "function_calls",
];

/// `text` cut at its first call-markup marker, the prose before it trimmed (the `<` or `</` that opens a marker
/// without being part of it goes too); `None` when the text holds no marker. `Some("")` is text that was only markup.
#[must_use]
pub fn cut(text: &str) -> Option<&str> {
    let at = MARKERS
        .iter()
        .filter_map(|marker| text.find(marker))
        .min()?;
    let head = text.get(..at)?;
    let head = head
        .strip_suffix("</")
        .or_else(|| head.strip_suffix('<'))
        .unwrap_or(head);
    Some(head.trim())
}

#[cfg(test)]
mod tests {
    use super::cut;

    #[test]
    fn cuts_at_the_first_marker_and_trims() {
        assert_eq!(
            cut("Final merge remains.</parameter> <parameter name=\"progress\">0.93"),
            Some("Final merge remains.")
        );
        assert_eq!(cut("Done. <invoke name=\"x\">"), Some("Done."));
    }

    #[test]
    fn drops_the_bracket_a_namespaced_marker_leaves() {
        let closing = format!("Done.{}{}", "\u{3c}/", "antml:parameter>");
        assert_eq!(cut(&closing), Some("Done."));
        let opening = format!("Done. {}{}", "\u{3c}", "antml:invoke name=\"x\">");
        assert_eq!(cut(&opening), Some("Done."));
    }

    #[test]
    fn prose_with_angle_brackets_has_no_marker() {
        assert_eq!(cut("Returns Vec<T> when a < b and c > d."), None);
    }

    #[test]
    fn only_markup_cuts_to_nothing() {
        assert_eq!(cut("</parameter><parameter name=\"progress\">1"), Some(""));
    }
}
