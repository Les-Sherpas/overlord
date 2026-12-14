//! Output cleaning (docs/specs/2026-12-06-privileged-access.md section 6): every credential value overlordd hands out
//! (`with_credentials`) joins one [`Cleaner`], and from then on every form of it in a tool result, an answer, an audit
//! row or a refusal becomes `[secret]`, until overlordd restarts.
//!
//! The forms of a value `v`, matched longest first: `v`; its standard and URL-safe base64, padded and unpadded; its
//! percent-encoding; its JSON-escaped body; for a value with line breaks, its `\n`-escaped text and each of its lines of
//! at least [`LINE_MIN_CHARS`] characters. A value shorter than [`FREE_TEXT_MIN_CHARS`] is matched in no free text (a
//! PIN must not blank every `1234`); it still counts for [`Cleaner::holds_value`].

use std::collections::BTreeSet;
use std::fmt;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// What every match becomes.
pub const MASK: &str = "[secret]";
/// A value shorter than this (in characters) is not matched in free text.
pub const FREE_TEXT_MIN_CHARS: usize = 8;
/// A line of a multi-line value is matched on its own from this many characters.
pub const LINE_MIN_CHARS: usize = 16;

#[derive(Default)]
struct Held {
    /// Every value added, any length.
    values: BTreeSet<String>,
    /// Every form of every value of at least [`FREE_TEXT_MIN_CHARS`], longest first.
    forms: Vec<String>,
}

/// The values handed out since overlordd started, and the forms that clean them from any text.
#[derive(Default)]
pub struct Cleaner {
    held: Mutex<Held>,
}

impl fmt::Debug for Cleaner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let held = self.held();
        f.debug_struct("Cleaner")
            .field("values", &held.values.len())
            .field("forms", &held.forms.len())
            .finish()
    }
}

impl Cleaner {
    pub fn new() -> Cleaner {
        Cleaner::default()
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `value` was handed out: it and all its forms join. An empty value is no value.
    pub fn add(&self, value: &str) {
        if value.is_empty() {
            return;
        }
        let mut held = self.held();
        if !held.values.insert(value.to_owned()) {
            return;
        }
        if value.chars().count() < FREE_TEXT_MIN_CHARS {
            return;
        }
        let mut forms: BTreeSet<String> = held.forms.drain(..).collect();
        forms.extend(forms_of(value));
        let mut forms: Vec<String> = forms.into_iter().collect();
        forms.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        held.forms = forms;
    }

    /// Whether any value was added since overlordd started: before that, cleaning changes nothing.
    pub fn active(&self) -> bool {
        !self.held().values.is_empty()
    }

    /// `text` with every form of every value of at least [`FREE_TEXT_MIN_CHARS`] replaced by [`MASK`].
    pub fn clean(&self, text: &str) -> String {
        let held = self.held();
        let mut cleaned = text.to_owned();
        for form in &held.forms {
            if cleaned.contains(form.as_str()) {
                cleaned = cleaned.replace(form.as_str(), MASK);
            }
        }
        cleaned
    }

    /// Whether `text` holds any value, of any length, or any form of one: what keeps values out of a `command`.
    pub fn holds_value(&self, text: &str) -> bool {
        let held = self.held();
        held.values
            .iter()
            .any(|value| text.contains(value.as_str()))
            || held.forms.iter().any(|form| text.contains(form.as_str()))
    }

    /// Whether `text` holds any form of any value of at least [`FREE_TEXT_MIN_CHARS`]: the secret scan.
    pub fn hits(&self, text: &str) -> bool {
        self.held()
            .forms
            .iter()
            .any(|form| text.contains(form.as_str()))
    }
}

/// Every form of `value` (section 6), each non-empty.
fn forms_of(value: &str) -> Vec<String> {
    let bytes = value.as_bytes();
    let mut forms = vec![
        value.to_owned(),
        base64(bytes, STANDARD, true),
        base64(bytes, STANDARD, false),
        base64(bytes, URL_SAFE, true),
        base64(bytes, URL_SAFE, false),
        percent_encoded(bytes),
        json_body(value),
    ];
    if value.contains(['\n', '\r']) {
        forms.push(value.replace('\r', "\\r").replace('\n', "\\n"));
        forms.extend(
            value
                .lines()
                .map(|line| line.trim_end_matches('\r'))
                .filter(|line| line.chars().count() >= LINE_MIN_CHARS)
                .map(str::to_owned),
        );
    }
    forms.retain(|form| !form.is_empty());
    forms
}

const STANDARD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const URL_SAFE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// `bytes` in base64 over `alphabet`, with `=` padding or without.
fn base64(bytes: &[u8], alphabet: &[u8; 64], padded: bool) -> String {
    let symbol = |index: u32| {
        let at = usize::try_from(index & 63).unwrap_or_default();
        char::from(alphabet.get(at).copied().unwrap_or(b'A'))
    };
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let n = (b(0) << 16) | (b(1) << 8) | b(2);
        out.push(symbol(n >> 18));
        out.push(symbol(n >> 12));
        if chunk.len() > 1 {
            out.push(symbol(n >> 6));
        } else if padded {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(symbol(n));
        } else if padded {
            out.push('=');
        }
    }
    out
}

/// `bytes` percent-encoded: every byte but the unreserved ones (RFC 3986: letters, digits, `-`, `.`, `_`, `~`) as
/// `%XX`.
fn percent_encoded(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 3);
    for &byte in bytes {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// `value` as a JSON string's body: what sits between its quotes.
fn json_body(value: &str) -> String {
    let quoted = serde_json::Value::String(value.to_owned()).to_string();
    quoted
        .strip_prefix('"')
        .and_then(|body| body.strip_suffix('"'))
        .map_or(quoted.clone(), str::to_owned)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{Cleaner, MASK, STANDARD, URL_SAFE, base64};

    const VALUE: &str = "s3cr3t/value+with?odd&chars";

    fn cleaner_of(value: &str) -> Cleaner {
        let cleaner = Cleaner::new();
        cleaner.add(value);
        cleaner
    }

    #[test]
    fn base64_matches_the_rfc_4648_vectors() {
        for (text, padded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(text.as_bytes(), STANDARD, true), padded);
            assert_eq!(
                base64(text.as_bytes(), STANDARD, false),
                padded.trim_end_matches('=')
            );
        }
        assert_eq!(base64(&[0xfb, 0xff], STANDARD, true), "+/8=");
        assert_eq!(base64(&[0xfb, 0xff], URL_SAFE, false), "-_8");
    }

    #[test]
    fn an_inactive_cleaner_changes_nothing() {
        let cleaner = Cleaner::new();
        assert!(!cleaner.active());
        assert_eq!(cleaner.clean("anything at all"), "anything at all");
        assert!(!cleaner.hits("anything"));
        assert!(!cleaner.holds_value("anything"));
        cleaner.add("");
        assert!(!cleaner.active());
    }

    #[test]
    fn the_raw_value_is_masked() {
        let cleaner = cleaner_of(VALUE);
        assert!(cleaner.active());
        assert_eq!(
            cleaner.clean(&format!("a {VALUE} b")),
            format!("a {MASK} b")
        );
    }

    #[test]
    fn each_base64_form_is_masked() {
        let cleaner = cleaner_of(VALUE);
        for (alphabet, padded) in [
            (STANDARD, true),
            (STANDARD, false),
            (URL_SAFE, true),
            (URL_SAFE, false),
        ] {
            let form = base64(VALUE.as_bytes(), alphabet, padded);
            assert_eq!(
                cleaner.clean(&format!("x={form};")),
                format!("x={MASK};"),
                "{form}"
            );
            assert!(cleaner.hits(&form));
        }
    }

    #[test]
    fn the_padded_form_wins_over_the_unpadded_one() {
        let value = "eight+char?";
        let cleaner = cleaner_of(value);
        let padded = base64(value.as_bytes(), STANDARD, true);
        assert!(padded.ends_with('='));
        assert_eq!(
            cleaner.clean(&format!("{padded} end")),
            format!("{MASK} end")
        );
    }

    #[test]
    fn the_percent_encoding_is_masked() {
        let cleaner = cleaner_of(VALUE);
        let encoded = "s3cr3t%2Fvalue%2Bwith%3Fodd%26chars";
        assert_eq!(
            cleaner.clean(&format!("https://x/?p={encoded}")),
            format!("https://x/?p={MASK}")
        );
    }

    #[test]
    fn the_json_escaped_body_is_masked() {
        let value = "pa\"ss\\word-123";
        let cleaner = cleaner_of(value);
        let body = serde_json::to_string(&serde_json::json!({ "p": value })).unwrap();
        assert_eq!(cleaner.clean(&body), format!("{{\"p\":\"{MASK}\"}}"));
    }

    #[test]
    fn a_multi_line_value_is_masked_escaped_and_line_by_line() {
        let value = "-----BEGIN KEY-----\nabcdefghijklmnopqrstuvwxyz\nshort\n-----END KEY-----";
        let cleaner = cleaner_of(value);
        let escaped = value.replace('\n', "\\n");
        assert_eq!(cleaner.clean(&format!("[{escaped}]")), format!("[{MASK}]"));
        assert_eq!(
            cleaner.clean("line: abcdefghijklmnopqrstuvwxyz"),
            format!("line: {MASK}")
        );
        assert_eq!(cleaner.clean("short and sweet"), "short and sweet");
    }

    #[test]
    fn a_short_value_is_not_matched_in_free_text_but_counts_for_holds_value() {
        let cleaner = cleaner_of("1234");
        assert!(cleaner.active());
        assert_eq!(cleaner.clean("pin 1234"), "pin 1234");
        assert!(!cleaner.hits("pin 1234"));
        assert!(cleaner.holds_value("echo 1234"));
        assert!(!cleaner.holds_value("echo 123"));
    }

    #[test]
    fn holds_value_sees_every_form() {
        let cleaner = cleaner_of(VALUE);
        assert!(cleaner.holds_value(&base64(VALUE.as_bytes(), URL_SAFE, false)));
        assert!(!cleaner.holds_value("nothing here"));
    }

    #[test]
    fn its_debug_prints_no_value() {
        let cleaner = cleaner_of(VALUE);
        assert!(!format!("{cleaner:?}").contains("s3cr3t"));
    }
}
