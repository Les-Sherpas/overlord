//! What the guard shows of a command: credentials masked, then cut.
//!
//! The JS patterns carry the `u` flag, where `\w`, `\d` and `\b` are ASCII and `\s` is JS whitespace: they are
//! spelled out here (`[A-Za-z0-9_]`, `(?-u:\b)`, the `SPACE` class), `i` as `(?i)`.
//!
//! One known drift: under `iu`, JS also counts `ſ` (U+017F) and `K` (U+212A) as word characters for `\b`, which
//! `(?-u:\b)` does not, so a token touching one of those two may be masked here where TS leaves it. The mask only
//! ever covers more, never less; no command overlord sees is expected to hold them.

use crate::json::slice_utf16;
use std::sync::LazyLock;

use regex::Regex;

/// The most of a command a refusal shows, in UTF-16 units (JS `.length`).
pub(crate) const COMMAND_MAX: usize = 300;

/// JS `\s` (`WhiteSpace` and `LineTerminator`), as the inside of a character class.
pub const SPACE: &str =
    r"\t\n\x0B\x0C\r \xA0\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}";

static SECRETS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    let s = format!("[{SPACE}]");
    let not_s = format!("[^{SPACE}]");
    [
        (format!(r#"(?i)(Authorization{s}*:{s}*)[^'"\n]+"#), "${1}***"),
        (format!(r"(?i)(?-u:\b)(Bearer|token|Basic){s}+[A-Za-z0-9_.~+/=-]{{8,}}"), "${1} ***"),
        (r"(?-u:\b)gh[pousr]_[A-Za-z0-9]{8,}".to_owned(), "***"),
        (r"(?-u:\b)github_pat_[A-Za-z0-9_]{8,}".to_owned(), "***"),
        (r"(?-u:\b)xox[abprs]-[A-Za-z0-9_-]{8,}".to_owned(), "***"),
        (r"(?-u:\b)sk-[A-Za-z0-9_-]{16,}".to_owned(), "***"),
        (r"(?-u:\b)AKIA[0-9A-Z]{16}(?-u:\b)".to_owned(), "***"),
        // overlordd's client tokens (a session's `ovl_a_`, the user's `ovl_u_`).
        (r"(?-u:\b)ovl_[au]_[A-Za-z0-9_-]{16,}".to_owned(), "***"),
        (format!("(--(?:token|password)[= ]{s}*){not_s}+"), "${1}***"),
        // curl's `-u user:pass` / `--user user:pass`, attached or not.
        (
            format!(r#"((?:^|{s})(?:-u{s}*|--user[= ]{s}*)['"]?)[^{SPACE}'":]*:[^{SPACE}'"]+"#),
            "${1}***",
        ),
        // Any assignment whose name says it holds a secret: `*SECRET*=`, `*TOKEN*=`, `*PASSWORD*=`, `*PASSWD*=`,
        // `*_KEY=`, and a vault session (1Password's `OP_SESSION_<account>=`, Bitwarden's `BW_SESSION=`), which opens
        // the vault. The value stops before `;`, `&`, `|`.
        (
            format!(
                r#"(?i)(?-u:\b)([A-Za-z0-9_]*(?:SECRET|TOKEN|PASSWORD|PASSWD)[A-Za-z0-9_]*=|[A-Za-z0-9_]+_KEY=|OP_SESSION_[A-Za-z0-9_]+=|BW_SESSION=)(?:'[^']*'|"[^"]*"|[^{SPACE};&|]+)"#
            ),
            "${1}***",
        ),
        (format!("(//)[^/{SPACE}:@]+:[^/{SPACE}@]+@"), "${1}***@"),
    ]
    .into_iter()
    .map(|(pattern, mask)| (compile(&pattern), mask))
    .collect()
});

#[expect(
    clippy::expect_used,
    reason = "constant patterns: the redact tests compile every one, so a bad edit fails them, never a user"
)]
fn compile(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a redact pattern compiles")
}

/// `text` with every token form above masked, cut to `COMMAND_MAX` UTF-16 units (the last one `…`).
///
/// Where TS's `slice` would split a surrogate pair at the cut (keeping a lone high surrogate, which a Rust string
/// cannot hold), the whole pair goes and the result is one unit shorter.
pub fn redact(text: &str) -> String {
    let mut out = text.to_owned();
    for (pattern, mask) in SECRETS.iter() {
        if let std::borrow::Cow::Owned(masked) = pattern.replace_all(&out, *mask) {
            out = masked;
        }
    }
    if out.encode_utf16().count() <= COMMAND_MAX {
        return out;
    }
    format!("{}…", slice_utf16(&out, COMMAND_MAX - 1))
}

/// The plan's `redact` cases (no TS test file covered `redact` directly): one sample per pattern and the cut, each
/// expectation produced by running the TS `redact` under `bun`.
#[cfg(test)]
mod tests {
    use super::{COMMAND_MAX, redact};

    #[test]
    fn masks_one_sample_per_pattern() {
        let cases = [
            (
                "curl -H 'Authorization: Bearer abcdefghij' x",
                "curl -H 'Authorization: ***' x",
            ),
            ("Bearer abcdefgh1234", "Bearer ***"),
            ("token ghp_abcdefgh12345", "token ***"),
            ("x ghp_abcdefgh12345", "x ***"),
            ("github_pat_abcdefgh123", "***"),
            ("xoxb-1234-abcdefgh", "***"),
            ("sk-abcdefghijklmnop12", "***"),
            ("AKIAABCDEFGHIJKLMNOP", "***"),
            ("x ovl_a_abcdefgh12345678-_", "x ***"),
            (
                "--token=secret123 --password hunter2",
                "--token=*** --password ***",
            ),
            ("curl -u user:pass x", "curl -u *** x"),
            ("curl --user='bob:pw' x", "curl --user='***' x"),
            (
                "MY_SECRET=abc; API_KEY=\"x y\" OP_SESSION_me=zzz|cat",
                "MY_SECRET=***; API_KEY=*** OP_SESSION_me=***|cat",
            ),
            (
                "BW_SESSION=abc123== bw list items",
                "BW_SESSION=*** bw list items",
            ),
            (
                "git clone https://bob:pw@github.com/x",
                "git clone https://***@github.com/x",
            ),
            ("plain words", "plain words"),
        ];
        for (text, masked) in cases {
            assert_eq!(redact(text), masked, "{text}");
        }
    }

    #[test]
    fn cuts_at_300_utf16_units() {
        let cut = redact(&"a".repeat(400));
        assert_eq!(cut, format!("{}…", "a".repeat(299)));
        assert_eq!(cut.encode_utf16().count(), COMMAND_MAX);
        assert_eq!(redact(&"a".repeat(300)), "a".repeat(300));
        assert_eq!(redact(&"é".repeat(305)), format!("{}…", "é".repeat(299)));
        // 149 pairs fill 298 units; the 150th would split at 299.
        assert_eq!(redact(&"👍".repeat(200)), format!("{}…", "👍".repeat(149)));
    }
}
