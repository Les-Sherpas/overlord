//! The `Carries #a, #b` line of a train's body: the pull requests an attach registers as carried.

/// The pull requests a body's `Carries …` lines name, in order, each once. A line is one when it starts with the word
/// `Carries` (a list marker, bold or quote mark before it is fine), an optional `:`, then only bare `#n` references
/// separated by commas, `and` or `&`: prose that merely starts with "Carries" is no line, and the list ends at the first
/// word that is no reference (so `owner/repo#n`, another repository's, ends it). Lines inside a code fence are skipped.
pub fn parse_carries(body: &str) -> Vec<i64> {
    let mut out: Vec<i64> = Vec::new();
    let mut fenced = false;
    for line in body.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        let lead = line
            .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '>' | '-' | '*' | '_'));
        let Some(word) = lead.get(..7).filter(|w| w.eq_ignore_ascii_case("carries")) else {
            continue;
        };
        if fenced {
            continue;
        }
        let rest = lead[word.len()..].trim_start_matches([':', '*', '_']);
        if rest.starts_with(|c: char| c.is_alphanumeric()) {
            continue;
        }
        for token in rest.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '&')) {
            if token.is_empty() || token.eq_ignore_ascii_case("and") {
                continue;
            }
            let Some(n) = token
                .strip_prefix('#')
                .and_then(|digits| digits.parse::<i64>().ok())
            else {
                break;
            };
            if !out.contains(&n) {
                out.push(n);
            }
        }
    }
    out
}
