//! A brief's rules, each one a `<rule id="…">` block (`templates/worker.toml`): the map a session
//! read and the diff a re-read notice names. The tags stay in the rendered file, so what a session read is read back
//! from the file itself. The strict reader (`rule_spans`) and `replace_rule` serve the tests only.
//!
//! A rule map is a `BTreeMap`: TS's insertion-ordered object serialises its keys in span order, this one sorted; the
//! only reader of a stored map (`brief_notice`) compares it id by id, so the order is never observed.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use overlord_core::Error;
use overlord_core::json::js_trim;
use regex::Regex;
use serde::Serialize;

use overlord_core::prompt_doc::is_rule_id;

use crate::digest::sha256_hex;

/// One rule as a template or a rendered brief carries it: its tags on their own lines (`start`, `end`, 0-based line
/// indexes), its body between them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSpan {
    pub id: String,
    pub body: String,
    pub start: usize,
    pub end: usize,
}

static OPEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^[ \t]*<rule id="([^"]+)">[ \t]*$"#).unwrap_or_else(|_| unreachable!())
});
static CLOSE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[ \t]*</rule>[ \t]*$").unwrap_or_else(|_| unreachable!()));
/// The line `render_brief` puts first: overlord's own, so a version bump alone owes no re-read. Multi-line: in a
/// session's prompt file the brief follows the common prompt and the merge procedure.
static VERSION_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^Brief v\d+: [^\n]*\n+").unwrap_or_else(|_| unreachable!()));

/// Every span of `text`, in order. Refuses a duplicate id, a nested or unclosed tag, and an id [`is_rule_id`] refuses.
#[cfg(test)]
pub fn rule_spans(text: &str) -> Result<Vec<RuleSpan>, Error> {
    spans(text, Repeats::Refused)
}

/// What [`spans`] does with an id met a second time.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Repeats {
    /// A brief or a prompt on its own: its rules are named by id, so an id is one rule.
    #[cfg(test)]
    Refused,
    /// A session's prompt file, several prompts end to end that never saw each other's ids: its `n`th rule named `id`
    /// is `id#n` (`n` from 2, file order), so a collision between two parts never stops a rebrief.
    Numbered,
}

fn spans(text: &str, repeats: Repeats) -> Result<Vec<RuleSpan>, Error> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut spans = Vec::new();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut open: Option<(usize, String)> = None;
    for (i, line) in lines.iter().enumerate() {
        if let Some((at, id)) = &open {
            if OPEN.is_match(line) {
                return Err(Error::refused(format!(
                    "rule tags: a <rule> at line {} opens inside `{id}`",
                    i + 1
                )));
            }
            if CLOSE.is_match(line) {
                spans.push(RuleSpan {
                    body: lines.get(at + 1..i).unwrap_or_default().join("\n"),
                    end: i,
                    id: id.clone(),
                    start: *at,
                });
                open = None;
            }
            continue;
        }
        let Some(id) = OPEN
            .captures(line)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str())
        else {
            if CLOSE.is_match(line) {
                return Err(Error::refused(format!(
                    "rule tags: </rule> at line {} closes nothing",
                    i + 1
                )));
            }
            continue;
        };
        if !is_rule_id(id) {
            return Err(Error::refused(format!(
                "rule tags: `{id}` at line {} is no rule id",
                i + 1
            )));
        }
        let count = seen.entry(id.to_owned()).or_insert(0);
        *count += 1;
        let key = match (*count, repeats) {
            (1, _) => id.to_owned(),
            #[cfg(test)]
            (_, Repeats::Refused) => {
                return Err(Error::refused(format!("rule tags: `{id}` appears twice")));
            }
            (n, Repeats::Numbered) => format!("{id}#{n}"),
        };
        open = Some((i, key));
    }
    if let Some((at, id)) = open {
        return Err(Error::refused(format!(
            "rule tags: <rule id=\"{id}\"> at line {} is never closed",
            at + 1
        )));
    }
    Ok(spans)
}

pub(crate) fn digest(text: &str) -> String {
    sha256_hex(text.as_bytes())
}

/// The id a text outside every rule is known by: the whole of an untagged brief, or a brief's frame lines.
pub const FRAME: &str = "brief";

/// id → sha256 of a rule's trimmed body, plus `frame` for the text outside them.
pub type RuleMap = BTreeMap<String, String>;

/// The rules of `text`, and `frame` (`brief` for a session's brief, `role` for a role file, so the two frames never
/// overwrite each other) for the text outside them. An untagged text is one rule, the frame. `text` may be a session's
/// whole prompt file, so a repeated id is numbered, never refused ([`Repeats::Numbered`]).
pub fn rule_map(text: &str, frame: &str) -> Result<RuleMap, Error> {
    let plain = VERSION_LINE.replace(text, "");
    let spans = spans(&plain, Repeats::Numbered)?;
    if spans.is_empty() {
        return Ok(RuleMap::from([(frame.to_owned(), digest(js_trim(&plain)))]));
    }
    let mut map = RuleMap::new();
    let mut inside = BTreeSet::new();
    for s in &spans {
        map.insert(s.id.clone(), digest(js_trim(&s.body)));
        inside.extend(s.start + 1..s.end);
    }
    let outside: Vec<&str> = plain
        .split('\n')
        .enumerate()
        .filter(|(i, _)| !inside.contains(i))
        .map(|(_, line)| line)
        .collect();
    map.insert(frame.to_owned(), digest(js_trim(&outside.join("\n"))));
    Ok(map)
}

/// Whether `map` is a text from before rule ids: one untagged rule and nothing else.
pub fn untagged(map: &RuleMap) -> bool {
    map.len() == 1 && map.contains_key(FRAME)
}

/// The ids that differ between what a session read and what its brief now says, each list sorted; fields in TS's
/// serialised order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct RuleDiff {
    pub added: Vec<String>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
}

impl RuleDiff {
    pub fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.added.is_empty() && self.removed.is_empty()
    }
}

pub fn diff_rules(read: &RuleMap, now: &RuleMap) -> RuleDiff {
    let mut out = RuleDiff::default();
    for (id, hash) in now {
        match read.get(id) {
            None => out.added.push(id.clone()),
            Some(before) if before != hash => out.changed.push(id.clone()),
            Some(_) => {}
        }
    }
    out.removed = read
        .keys()
        .filter(|id| !now.contains_key(*id))
        .cloned()
        .collect();
    out
}

/// `text` with rule `id`'s body replaced, its tags and indentation kept. Refuses an id the text lacks.
#[cfg(test)]
pub fn replace_rule(text: &str, id: &str, body: &str) -> Result<String, Error> {
    let span = rule_spans(text)?
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| Error::refused(format!("`{id}` is no rule of this brief")))?;
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out: Vec<&str> = lines.get(..=span.start).unwrap_or_default().to_vec();
    out.extend(body.split('\n'));
    out.extend(lines.get(span.end..).unwrap_or_default());
    Ok(out.join("\n"))
}

/// A rule the workspace wrote the text of (a `part_rules` row of the worker's part, `swarm::rule_store`): over a repo
/// rule's text, or one the repo lacks (`added`). Fields in TS's serialised order.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Amendment {
    pub added: bool,
    pub base_hash: Option<String>,
    pub id: String,
    #[serde(serialize_with = "js_number")]
    pub set_ts: f64,
    pub text: String,
    pub told_hash: Option<String>,
}

/// A number as `JSON.stringify` prints it: a whole one without a fraction.
#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's `serialize_with` takes the field by reference"
)]
fn js_number<S: serde::Serializer>(n: &f64, s: S) -> Result<S::Ok, S::Error> {
    if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        #[allow(
            clippy::as_conversions,
            clippy::cast_possible_truncation,
            reason = "a whole number below 2^53, checked just before"
        )]
        return s.serialize_i64(*n as i64);
    }
    s.serialize_f64(*n)
}

/// The hash an amendment remembers: sha256 of the rule's trimmed body.
pub fn rule_hash(body: &str) -> String {
    digest(js_trim(body))
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {

    use super::{FRAME, RuleMap, diff_rules, replace_rule, rule_map, rule_spans, untagged};

    const TWO: &str = "Intro line.\n\n<rule id=\"merge\">\nPush it.\nEnqueue it.\n</rule>\n\n<rule id=\"ship\">\nOverlord ships it.\n</rule>\n\nTail.";

    fn refusal(text: &str) -> String {
        rule_spans(text).unwrap_err().message().to_owned()
    }

    #[test]
    fn spans_read_each_rules_id_and_body() {
        let spans: Vec<(String, String)> = rule_spans(TWO)
            .unwrap()
            .into_iter()
            .map(|s| (s.id, s.body))
            .collect();
        assert_eq!(
            spans,
            vec![
                ("merge".to_owned(), "Push it.\nEnqueue it.".to_owned()),
                ("ship".to_owned(), "Overlord ships it.".to_owned()),
            ]
        );
    }

    #[test]
    fn spans_refuse_a_duplicate_a_nested_an_unclosed_and_a_bad_id() {
        assert!(refusal("<rule id=\"a\">\n<rule id=\"b\">\n</rule>").contains("opens inside `a`"));
        assert!(refusal("<rule id=\"a\">\nx").contains("is never closed"));
        assert!(refusal("<rule id=\"Merge\">\nx\n</rule>").contains("no rule id"));
        assert!(
            refusal(&format!("{TWO}\n<rule id=\"merge\">\nagain\n</rule>"))
                .contains("`merge` appears twice")
        );
        assert!(refusal("x\n</rule>").contains("closes nothing"));
    }

    #[test]
    fn a_map_hashes_each_rule_and_the_frame_and_an_untagged_text_is_one_rule() {
        let map = rule_map(TWO, FRAME).unwrap();
        assert_eq!(
            map.keys().cloned().collect::<Vec<_>>(),
            ["brief", "merge", "ship"]
        );
        let plain = rule_map("just words", FRAME).unwrap();
        assert!(untagged(&plain));
        assert_eq!(plain.keys().cloned().collect::<Vec<_>>(), ["brief"]);
        assert!(!untagged(&map));
    }

    #[test]
    fn the_version_line_is_no_rule() {
        let v1 = format!("Brief v1: words.\n\n{TWO}");
        let v2 = format!("Brief v2: words.\n\n{TWO}");
        assert_eq!(rule_map(&v1, FRAME).unwrap(), rule_map(&v2, FRAME).unwrap());
    }

    /// A prompt file is several prompts end to end: an id two of them carry is numbered in file order, each rule hashed
    /// on its own, where a brief alone refuses it.
    #[test]
    fn a_map_numbers_an_id_met_again_where_spans_refuse_it() {
        let file = format!(
            "{TWO}\n<rule id=\"merge\">\nAgain.\n</rule>\n<rule id=\"merge\">\nThrice.\n</rule>"
        );
        let map = rule_map(&file, FRAME).unwrap();
        assert_eq!(
            map.keys().cloned().collect::<Vec<_>>(),
            ["brief", "merge", "merge#2", "merge#3", "ship"]
        );
        assert_eq!(map["merge"], rule_map(TWO, FRAME).unwrap()["merge"]);
        assert_ne!(map["merge#2"], map["merge#3"]);
    }

    #[test]
    fn a_diff_sorts_each_id_into_changed_added_and_removed() {
        let map = |pairs: &[(&str, &str)]| -> RuleMap {
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect()
        };
        let read = map(&[("a", "1"), ("b", "2"), ("c", "3")]);
        let now = map(&[("a", "1"), ("b", "9"), ("d", "4")]);
        let d = diff_rules(&read, &now);
        assert_eq!(
            (d.added, d.changed, d.removed),
            (
                vec!["d".to_owned()],
                vec!["b".to_owned()],
                vec!["c".to_owned()]
            )
        );
        assert!(diff_rules(&read, &read).is_empty());
    }

    #[test]
    fn replace_swaps_one_body_and_keeps_the_rest() {
        assert_eq!(
            replace_rule(TWO, "ship", "It ships.").unwrap(),
            TWO.replace("Overlord ships it.", "It ships.")
        );
        let e = replace_rule(TWO, "merge2", "x").unwrap_err();
        assert!(e.message().contains("is no rule of this brief"));
    }
}
