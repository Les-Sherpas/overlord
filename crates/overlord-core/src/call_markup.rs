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
