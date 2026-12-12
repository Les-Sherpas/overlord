//! Commit shas as overlord checks and prints them.

/// `/^[0-9a-f]{40}$/`: a full lowercase commit sha, as git prints an object id.
pub fn is_sha40(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `/^[0-9a-f]{7,40}$/`, case-insensitive: a commit named in full or abbreviated as git abbreviates one.
pub fn is_sha_abbrev(text: &str) -> bool {
    (7..=40).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Whether `a` and `b` name the same commit: both [`is_sha_abbrev`], the shorter a prefix of the longer, case ignored.
/// `725db9c` and its full 40-hex sha are the same commit; `placeholder` is no commit at all.
pub fn same_commit(a: &str, b: &str) -> bool {
    if !is_sha_abbrev(a) || !is_sha_abbrev(b) {
        return false;
    }
    let n = a.len().min(b.len());
    a[..n].eq_ignore_ascii_case(&b[..n])
}

/// A commit's short form, for a note or a mail line: `sha.slice(0, 7)`.
#[must_use]
pub fn short(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}
