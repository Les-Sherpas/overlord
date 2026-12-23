//! Output cleaning (docs/specs/2026-12-06-privileged-access.md section 6): every credential value overlordd hands out
//! (`with_credentials`) joins one [`Cleaner`], and from then on every form of it in a tool result, an answer, an audit
//! row or a refusal becomes `[secret]`, until overlordd restarts.
//!
//! The forms of a value `v`, matched longest first: `v`; its standard and URL-safe base64, padded and unpadded; the
//! same base64 shifted by one or two bytes (the characters that depend only on `v`, when the value sits after a
//! prefix of one or two bytes, at least [`FREE_TEXT_MIN_CHARS`] of them); its percent-encoding; its JSON-escaped body;
//! `v` reversed; the lowercase and uppercase hex of its bytes; for a value with line breaks, its `\n`-escaped text and
//! each of its lines of at least [`LINE_MIN_CHARS`] characters. A value shorter than [`FREE_TEXT_MIN_CHARS`] is
//! matched in no free text (a PIN must not blank every `1234`); it still counts for [`Cleaner::holds_value`].
//!
//! Masking is defence in depth, not a boundary: it matches literal forms only, and any transform this list does not
//! name (a split, a cipher, a character-by-character echo) defeats it. The boundary is that a grant needs the user's
//! Touch ID, and that [`output_transform`] lets `with_credentials` refuse a command that re-encodes its own output.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use regex::Regex;

use crate::guard::path::basename;
use crate::guard::rules::context::assignment;
use crate::guard::rules::programs::{SHELLS, Wrapped, find_exec_bodies, unwrap};
use crate::guard::shell::{Command, ParseLimits, Script, Segment, literal, parse};

/// What every match becomes.
pub const MASK: &str = "[secret]";
/// A value shorter than this (in characters) is not matched in free text.
pub const FREE_TEXT_MIN_CHARS: usize = 8;
/// A line of a multi-line value is matched on its own from this many characters.
pub const LINE_MIN_CHARS: usize = 16;

/// Issued session bearers encode 32 random bytes as 43 base64url characters without padding (`store/tokens.rs`).
/// Keep the same shape as the extension's local mask.
#[expect(clippy::expect_used, reason = "constant session bearer pattern")]
static SESSION_BEARER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"ovl_a_[A-Za-z0-9_-]{43}").expect("session bearer pattern compiles")
});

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

    /// Masks the union of registered forms and session bearer matches in the original text.
    pub fn clean_with_session_bearers(&self, text: String) -> String {
        let mut ranges: Vec<_> = SESSION_BEARER
            .find_iter(&text)
            .map(|hit| hit.range())
            .collect();
        for form in &self.held().forms {
            // Search again after the first character, not the whole match: occurrences can overlap.
            let step = form.ceil_char_boundary(1);
            let mut remaining = text.as_str();
            while let Some(start) = remaining.find(form.as_str()) {
                let offset = text.len() - remaining.len() + start;
                ranges.push(offset..offset + form.len());
                remaining = remaining.split_at(start + step).1;
            }
        }
        if ranges.is_empty() {
            return text;
        }

        ranges.sort_unstable_by_key(|range| range.start);
        let mut ranges = ranges.into_iter().peekable();
        let mut cleaned = String::with_capacity(text.len());
        let mut remaining = text.as_str();
        let mut offset = 0;
        while let Some(mut range) = ranges.next() {
            while let Some(next) = ranges.next_if(|next| next.start < range.end) {
                range.end = range.end.max(next.end);
            }
            // Both matchers report UTF-8 boundaries in the original text.
            let (before, tail) = remaining.split_at(range.start - offset);
            cleaned.push_str(before);
            cleaned.push_str(MASK);
            remaining = tail.split_at(range.len()).1;
            offset = range.end;
        }
        cleaned.push_str(remaining);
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

    /// Whether `text` holds a form [`Cleaner::hits`] matches that `known` does not already hold: the secret scan of a
    /// line whose file's base version is `known`.
    pub fn hits_beyond(&self, text: &str, known: &str) -> bool {
        self.held()
            .forms
            .iter()
            .any(|form| text.contains(form.as_str()) && !known.contains(form.as_str()))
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
        value.chars().rev().collect(),
        hex(bytes, false),
        hex(bytes, true),
    ];
    for alphabet in [STANDARD, URL_SAFE] {
        for prefix in 1..=2 {
            forms.extend(shifted_base64(bytes, alphabet, prefix));
        }
    }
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

/// `bytes` as hex digits, upper or lower case.
fn hex(bytes: &[u8], upper: bool) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        let _ = if upper {
            write!(out, "{byte:02X}")
        } else {
            write!(out, "{byte:02x}")
        };
    }
    out
}

/// The unpadded base64 characters of `bytes` that stay the same whatever `prefix` bytes (1 or 2) come before them and
/// whatever follows: those whose six bits lie wholly inside `bytes`. `None` when fewer than [`FREE_TEXT_MIN_CHARS`]
/// remain.
fn shifted_base64(bytes: &[u8], alphabet: &[u8; 64], prefix: usize) -> Option<String> {
    let mut shifted = vec![0_u8; prefix];
    shifted.extend_from_slice(bytes);
    let encoded = base64(&shifted, alphabet, false);
    let first = (8 * prefix).div_ceil(6);
    let end = 8 * (prefix + bytes.len()) / 6;
    let core = encoded.get(first..end.min(encoded.len()))?;
    (core.chars().count() >= FREE_TEXT_MIN_CHARS).then(|| core.to_owned())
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

/// Programs that re-encode, split or reshape what they read, so their output no longer holds a value in a literal
/// form: encoders and decoders, byte and character slicers, stream editors, compressors. Line-order tools (`tac`,
/// `sort`, `head`) and `jq` keep literal text and are not listed.
const TRANSFORMS: &[&str] = &[
    "rev",
    "xxd",
    "od",
    "hexdump",
    "hd",
    "base64",
    "base32",
    "basenc",
    "uuencode",
    "uudecode",
    "cut",
    "tr",
    "sed",
    "awk",
    "gawk",
    "mawk",
    "nawk",
    "fold",
    "iconv",
    "openssl",
    "gzip",
    "gunzip",
    "zcat",
    "xz",
    "unxz",
    "xzcat",
    "zstd",
    "unzstd",
    "bzip2",
    "bunzip2",
    "bzcat",
    "compress",
    "uncompress",
    "split",
    "csplit",
    "dd",
    "rot13",
    "colrm",
];
/// How many wrappers, shells and substitutions deep the walk goes before it refuses.
const TRANSFORM_DEPTH: usize = 16;

/// Why `command` re-encodes or reshapes output (the program that does, or why it cannot be told), `None` for a
/// command that only runs programs whose output stays literal. Every pipeline and list is walked, substitutions,
/// function bodies, wrappers (`env`, `sudo`, `xargs`, `timeout`, ...), `eval` and `sh -c` text included; a word in
/// quotes is text, not a program. A command that does not parse, one whose program is not a literal word, and one
/// nested deeper than [`TRANSFORM_DEPTH`] are refused.
pub fn output_transform(command: &str) -> Option<String> {
    transform_in_text(command, 0)
}

fn transform_in_text(text: &str, depth: usize) -> Option<String> {
    if depth > TRANSFORM_DEPTH {
        return Some("a command nested too deep to read".to_owned());
    }
    match parse(text, ParseLimits::default()) {
        Ok(script) => transform_in_script(&script, depth),
        Err(_) => Some("a command that does not parse".to_owned()),
    }
}

fn transform_in_script(script: &Script, depth: usize) -> Option<String> {
    script
        .commands
        .iter()
        .chain(script.functions.iter().flat_map(|(_, body)| body))
        .find_map(|cmd| transform_in_command(cmd, depth))
}

fn transform_in_command(cmd: &Command, depth: usize) -> Option<String> {
    let nested = cmd
        .words
        .iter()
        .chain(&cmd.herestring)
        .chain(&cmd.reads)
        .chain(&cmd.writes)
        .find_map(|word| transform_in_word(word, depth));
    if nested.is_some() {
        return nested;
    }
    let mut words = Vec::with_capacity(cmd.words.len());
    let mut program_seen = false;
    for word in &cmd.words {
        let text = literal(word);
        let shown = text.clone().unwrap_or_else(|| lossy(word));
        let assigns = assignment(&shown).is_some();
        if text.is_none() && !program_seen && !assigns {
            return Some("a program named by a variable or a substitution".to_owned());
        }
        program_seen |= !assigns;
        words.push(shown);
    }
    transform_in_words(&words, cmd, depth)
}

fn transform_in_word(word: &[Segment], depth: usize) -> Option<String> {
    word.iter().find_map(|segment| match segment {
        Segment::Sub { script, .. } => transform_in_script(script, depth + 1),
        Segment::Param { arg: Some(arg), .. } => transform_in_script(arg, depth + 1),
        Segment::Param { .. } | Segment::Lit { .. } => None,
    })
}

/// A word's literal parts joined, a parameter or substitution left out: enough to read an option or a path.
fn lossy(word: &[Segment]) -> String {
    word.iter()
        .filter_map(|segment| match segment {
            Segment::Lit { text, .. } => Some(text.as_str()),
            Segment::Param { .. } | Segment::Sub { .. } => None,
        })
        .collect()
}

fn transform_in_words(words: &[String], cmd: &Command, depth: usize) -> Option<String> {
    let start = words.iter().take_while(|w| assignment(w).is_some()).count();
    let (head, rest) = words.get(start..)?.split_first()?;
    let name = basename(head);
    let name = name.as_str();
    match unwrap(name, rest) {
        Wrapped::NotAWrapper => {}
        Wrapped::RunsNothing => return None,
        Wrapped::Runs(inner) => return transform_in_words(&inner, cmd, depth + 1),
    }
    if TRANSFORMS.contains(&name) {
        return Some(name.to_owned());
    }
    if name == "eval" {
        return transform_in_text(&rest.join(" "), depth + 1);
    }
    if SHELLS.contains(&name) {
        return transform_in_shell(rest, cmd, name == "fish", depth);
    }
    if name == "find" {
        return transform_in_find(rest, cmd, depth);
    }
    None
}

/// A shell runs text from an argument when any `-` cluster holds `c` (`-c`, `-ec`, `-ce`), `--command` is given, or,
/// in fish, `-C` / `--init-command`. Shells disagree on which options take a value (`-o pipefail`, `-euo pipefail`,
/// zsh's `-opipefail`, fish's `-d 3`), so every operand is read as the text: a value or a `$0` name read as a command
/// only refuses more. A `--command=TEXT` value is read too. With no such option, a here-document or here-string is
/// the script.
fn transform_in_shell(args: &[String], cmd: &Command, fish: bool, depth: usize) -> Option<String> {
    let mut inline = false;
    let mut operands = Vec::with_capacity(args.len());
    for arg in args {
        if let Some(long) = arg.strip_prefix("--") {
            let (name, value) = long
                .split_once('=')
                .map_or((long, None), |(n, v)| (n, Some(v)));
            if name == "command" || (fish && name == "init-command") {
                inline = true;
                operands.extend(value);
            }
        } else if let Some(cluster) = arg.strip_prefix('-') {
            inline |= cluster.contains('c') || (fish && cluster.contains('C'));
        } else if !arg.starts_with('+') {
            operands.push(arg.as_str());
        }
    }
    if inline {
        return operands
            .into_iter()
            .find_map(|text| transform_in_text(text, depth + 1));
    }
    let mut piped = cmd
        .stdin
        .iter()
        .cloned()
        .chain(cmd.herestring.as_deref().and_then(literal));
    piped.find_map(|text| transform_in_text(&text, depth + 1))
}

/// `find ... -exec PROGRAM ARGS ;` (also `-execdir`, `-ok`, `-okdir`) runs PROGRAM.
fn transform_in_find(args: &[String], cmd: &Command, depth: usize) -> Option<String> {
    find_exec_bodies(args).find_map(|body| transform_in_words(body, cmd, depth + 1))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{Cleaner, MASK, STANDARD, URL_SAFE, base64, hex, output_transform};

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
    fn session_bearers_and_registered_values_can_overlap_in_either_direction() {
        let bearer = format!("ovl_a_{}synthetic00", "0123abcd".repeat(4));
        for (value, combined) in [
            (
                "vault-prefix/ovl_a_0123abcd",
                format!("vault-prefix/{bearer}"),
            ),
            ("synthetic00/vault-suffix", format!("{bearer}/vault-suffix")),
            ("0123abcd", bearer),
        ] {
            let cleaner = cleaner_of(value);
            let text = format!("métadata \"{combined}\"; done");
            assert_eq!(
                cleaner.clean_with_session_bearers(text),
                "métadata \"[secret]\"; done"
            );
        }
    }

    #[test]
    fn a_registered_form_can_overlap_another_occurrence_of_itself() {
        let cleaner = cleaner_of("éabcdefgé");
        assert_eq!(
            cleaner.clean_with_session_bearers("quoted: «éabcdefgéabcdefgé»".to_owned()),
            "quoted: «[secret]»"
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
    fn the_reversed_value_and_its_hex_are_masked() {
        let cleaner = cleaner_of(VALUE);
        let reversed: String = VALUE.chars().rev().collect();
        for form in [
            reversed,
            hex(VALUE.as_bytes(), false),
            hex(VALUE.as_bytes(), true),
        ] {
            let masked = cleaner.clean(&format!("out: {form}\n"));
            assert_eq!(masked, format!("out: {MASK}\n"), "{form}");
            assert!(cleaner.hits(&form));
        }
    }

    #[test]
    fn base64_shifted_by_one_or_two_bytes_is_masked() {
        let cleaner = cleaner_of(VALUE);
        for alphabet in [STANDARD, URL_SAFE] {
            for prefix in ["x", "xy"] {
                let mut bytes = prefix.as_bytes().to_vec();
                bytes.extend_from_slice(VALUE.as_bytes());
                bytes.extend_from_slice(b"\n");
                let encoded = base64(&bytes, alphabet, true);
                let masked = cleaner.clean(&format!("see {encoded} end"));
                let middle = encoded.get(4..encoded.len() - 4).unwrap();
                assert!(cleaner.hits(&encoded), "{encoded}");
                assert!(!masked.contains(middle), "{encoded} -> {masked}");
                assert!(masked.contains(MASK));
            }
        }
    }

    #[test]
    fn a_value_too_short_for_a_shifted_core_has_no_shifted_form() {
        let cleaner = cleaner_of("abcdefgh");
        let encoded = base64(b"xabcdefgh", STANDARD, false);
        assert!(!cleaner.hits(&encoded[..4]));
    }

    #[test]
    fn output_transforms_are_found_in_programs_not_in_quoted_words() {
        for command in [
            "printf %s \"$T\" | rev",
            "echo \"$T\" | xxd -p",
            "printf x%s \"$T\" | base64",
            "echo \"$T\" | cut -c1-10",
            "echo \"$T\" | tr a-z A-Z",
            "echo \"$T\" | sed 's/./& /g'",
            "bash -c 'echo $T | rev'",
            "env FOO=1 base64 <<< \"$T\"",
            "echo $T | sudo -n /usr/bin/awk '{print}'",
            "echo $(echo $T | rev)",
            "echo $T | xargs -n1 od -c",
            "find . -exec tr a b {} +",
            "eval 'echo $T | fold -w1'",
            "echo $T | (cat; rev)",
            "echo $T; if true; then rev; fi",
            "$PROG $T",
            "echo 'unterminated",
        ] {
            assert!(output_transform(command).is_some(), "{command}");
        }
        for command in [
            "gh api user -H \"Authorization: token $T\" | jq .login",
            "curl -sH \"Authorization: Bearer $GH_TOKEN\" x",
            "gh issue comment 1 --body 'use cut and tr'",
            "echo \"rev\" > notes.txt",
            "FOO=bar ./deploy.sh --env prod",
            "bash -c 'gh pr view 1'",
        ] {
            assert_eq!(output_transform(command), None, "{command}");
        }
    }

    #[test]
    fn a_shell_runs_its_text_whatever_options_come_before_it() {
        for command in [
            "bash -o pipefail -c 'cat f | base64'",
            "bash +o pipefail -c 'cat f | base64'",
            "bash -eo pipefail -c 'cat f | base64'",
            "bash -euo pipefail -c 'cat f | base64'",
            "bash -O extglob -c rev",
            "bash --rcfile x -c rev",
            "bash --noprofile --norc -c rev",
            "bash -ce rev",
            "bash -ec rev",
            "bash -c -- rev",
            "bash -e -c rev",
            "zsh -o pipefail -c rev",
            "zsh -opipefail -c rev",
            "sh -c 'echo $T | od -c'",
            "dash -c xxd",
            "ksh -c xxd",
            "mksh -c 'cat f | base64'",
            "/bin/mksh -o pipefail -c rev",
            "ash -c rev",
            "fish -c 'cat f | base64'",
            "fish -d 3 -c rev",
            "fish --command='cat f | base64'",
            "fish --command rev",
            "fish -C rev",
            "fish --init-command=rev",
            "mksh <<< 'rev'",
            "bash -C <<< rev",
        ] {
            assert!(output_transform(command).is_some(), "{command}");
        }
        for command in [
            "bash -o pipefail -c 'gh pr view 1'",
            "bash -euo pipefail -c 'gh pr view 1 | jq .title'",
            "mksh -c 'gh pr view 1'",
            "fish -c 'gh pr view 1'",
            "fish --command='gh pr view 1'",
            "bash -C <<< 'gh pr view 1'",
        ] {
            assert_eq!(output_transform(command), None, "{command}");
        }
    }

    #[test]
    fn an_appending_assignment_before_a_program_is_skipped_like_any_other() {
        for command in [
            "A+=1 base64",
            "A+=1 B=2 base64 <<< \"$T\"",
            "_A+=x rev",
            "A+=$(cat f) xxd -p",
            "env A+=1 base64",
            "A+=1 bash -o pipefail -c 'cat f | base64'",
        ] {
            assert!(output_transform(command).is_some(), "{command}");
        }
        for command in ["A+=1 ./deploy.sh", "PATH+=:/opt/bin gh pr view 1"] {
            assert_eq!(output_transform(command), None, "{command}");
        }
    }

    #[test]
    fn its_debug_prints_no_value() {
        let cleaner = cleaner_of(VALUE);
        assert!(!format!("{cleaner:?}").contains("s3cr3t"));
    }
}
