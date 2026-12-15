//! A workspace's layer over one part of a session's stack: what it changed in the part the binary ships. The shipped
//! part ([`PromptDoc`]) stays the source; the layer is a delta over it, so a release that changes a rule the workspace
//! never touched reaches the workspace as is.
//!
//! - A block (header, footer; the whole text of a prose part) is the workspace's text when set, else the shipped one.
//! - A rule row is the workspace's edit of a repo rule (its text, examples, `when`, place, or switched off) or a rule of
//!   the workspace's own. A repo rule is never deleted: removing it is `active = false`.
//! - A repo rule row whose rule the shipped part no longer has is *stranded*: its text, when the workspace wrote one,
//!   is read as a rule of the workspace's own, where the repo rule stood ([`RuleLayer::base_after`]).
//!
//! [`apply`] reads a layer over a shipped part; [`delta`] is the layer that turns a shipped part into a given one, so a
//! whole text saved for a part (an older override, Settings' text editor) is stored as a layer that renders exactly
//! that text: `apply(shipped, &delta(shipped, target)) == target`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::prompt_doc::{Example, PromptDoc, Rule, When};

/// How [`Place::First`] is stored in a rule's `after` column: no rule id can be it.
pub const FIRST: &str = "^";

/// Where a rule is read among its part's rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Place {
    /// A repo rule: its place in the shipped part. A rule of the workspace's own: after every other rule, before the
    /// footer, workspace rules among themselves by id.
    Shipped,
    /// Before every other rule.
    First,
    /// Right after this rule; a rule the part no longer has places it as [`Place::Shipped`] does.
    After(String),
}

impl Place {
    /// The `after` column's value: `NULL`, [`FIRST`], or a rule id.
    pub fn to_column(&self) -> Option<&str> {
        match self {
            Place::Shipped => None,
            Place::First => Some(FIRST),
            Place::After(id) => Some(id),
        }
    }

    pub fn from_column(after: Option<String>) -> Place {
        match after {
            None => Place::Shipped,
            Some(a) if a == FIRST => Place::First,
            Some(id) => Place::After(id),
        }
    }
}

/// Who wrote a rule: a repo rule, edited here; or one of the workspace's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    Repo,
    Workspace,
}

impl Origin {
    pub const fn name(self) -> &'static str {
        match self {
            Origin::Repo => "repo",
            Origin::Workspace => "workspace",
        }
    }

    pub fn parse(s: &str) -> Option<Origin> {
        [Origin::Repo, Origin::Workspace]
            .into_iter()
            .find(|o| o.name() == s)
    }
}

/// The flag a rule row sets: read always, or only while a [`When`] holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleWhen {
    Always,
    UserUnnamed,
}

impl RuleWhen {
    /// The `when_flag` column's value.
    pub const fn name(self) -> &'static str {
        match self {
            RuleWhen::Always => "always",
            RuleWhen::UserUnnamed => "user_unnamed",
        }
    }

    pub fn parse(s: &str) -> Option<RuleWhen> {
        [RuleWhen::Always, RuleWhen::UserUnnamed]
            .into_iter()
            .find(|w| w.name() == s)
    }

    pub const fn of(when: Option<When>) -> RuleWhen {
        match when {
            None => RuleWhen::Always,
            Some(When::UserUnnamed) => RuleWhen::UserUnnamed,
        }
    }

    pub const fn when(self) -> Option<When> {
        match self {
            RuleWhen::Always => None,
            RuleWhen::UserUnnamed => Some(When::UserUnnamed),
        }
    }
}

/// A block the workspace wrote: a part's header or footer, or a prose part's whole text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockLayer {
    /// The workspace's text; may be empty (the shipped block left out).
    pub text: String,
    /// sha256 of the shipped block when the workspace wrote this one; none when it was not recorded.
    pub base_hash: Option<String>,
    pub set_ts: f64,
}

/// One rule row of a layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleLayer {
    pub id: String,
    pub origin: Origin,
    /// The workspace's text; `None`: the repo's (a workspace rule always has one).
    pub text: Option<String>,
    pub active: bool,
    /// The workspace's examples; `None`: the repo's (a workspace rule's: none).
    pub examples: Option<Vec<Example>>,
    /// The workspace's flag; `None`: the repo's (a workspace rule's: always).
    pub when: Option<RuleWhen>,
    pub place: Place,
    /// A repo rule: where it stood in the shipped part when the row was written, so its text stays there if a release
    /// drops the rule. `None`: not recorded (a stranded rule is then read after the others).
    pub base_after: Option<Place>,
    /// sha256 of the repo rule's trimmed text when the row was written; none for a workspace rule or when not recorded.
    pub base_hash: Option<String>,
    /// The repo text's hash the workspace was last told of, once it moved under the row.
    pub told_hash: Option<String>,
    pub set_ts: f64,
}

impl RuleLayer {
    /// A row with nothing but its id, origin and place set, for [`delta`] to fill.
    fn bare(id: &str, origin: Origin, place: Place) -> RuleLayer {
        RuleLayer {
            id: id.to_owned(),
            origin,
            text: None,
            active: true,
            examples: None,
            when: None,
            place,
            base_after: None,
            base_hash: None,
            told_hash: None,
            set_ts: 0.0,
        }
    }
}

/// A workspace's layer over one part. Empty: the part as shipped.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Layer {
    pub header: Option<BlockLayer>,
    pub footer: Option<BlockLayer>,
    /// A prose part's whole text.
    pub body: Option<BlockLayer>,
    /// By id.
    pub rules: Vec<RuleLayer>,
}

impl Layer {
    pub fn is_empty(&self) -> bool {
        self.header.is_none()
            && self.footer.is_none()
            && self.body.is_none()
            && self.rules.is_empty()
    }

    pub fn rule(&self, id: &str) -> Option<&RuleLayer> {
        self.rules.iter().find(|r| r.id == id)
    }
}

/// Where a repo rule stands in `shipped`: first, or after the rule before it. `None` for a rule `shipped` lacks.
pub fn shipped_place(shipped: &PromptDoc, id: &str) -> Option<Place> {
    let at = shipped.rules.iter().position(|r| r.id == id)?;
    Some(match at.checked_sub(1).and_then(|i| shipped.rules.get(i)) {
        None => Place::First,
        Some(before) => Place::After(before.id.clone()),
    })
}

/// One rule as [`apply`] orders it, before the inactive ones are dropped.
struct Placed {
    rule: Rule,
    active: bool,
}

/// `placed` among the rules in place when it keeps its shipped position, else waiting for its anchor.
fn enqueue(
    seq: &mut Vec<(String, Placed)>,
    pending: &mut Vec<(Place, String, Placed)>,
    place: Place,
    id: String,
    placed: Placed,
) {
    match place {
        Place::Shipped => seq.push((id, placed)),
        place => pending.push((place, id, placed)),
    }
}

/// `shipped` read through `layer`: the part a session of this workspace reads, inactive rules left out.
pub fn apply(shipped: &PromptDoc, layer: &Layer) -> PromptDoc {
    let rows: BTreeMap<&str, &RuleLayer> = layer.rules.iter().map(|r| (r.id.as_str(), r)).collect();
    let shipped_ids: BTreeSet<&str> = shipped.rules.iter().map(|r| r.id.as_str()).collect();
    // Rules in place: the shipped ones not moved, in shipped order; then the workspace's own (stranded ones with no
    // recorded place among them) not placed, by id. Placed ones wait for their anchor.
    let mut seq: Vec<(String, Placed)> = Vec::new();
    let mut pending: Vec<(Place, String, Placed)> = Vec::new();
    for s in &shipped.rules {
        let row = rows.get(s.id.as_str());
        let rule = Rule {
            id: s.id.clone(),
            when: match row.and_then(|r| r.when) {
                Some(w) => w.when(),
                None => s.when,
            },
            body: row
                .and_then(|r| r.text.clone())
                .unwrap_or_else(|| s.body.clone()),
            examples: row
                .and_then(|r| r.examples.clone())
                .unwrap_or_else(|| s.examples.clone()),
        };
        let placed = Placed {
            rule,
            active: row.is_none_or(|r| r.active),
        };
        let place = row.map_or(Place::Shipped, |r| r.place.clone());
        enqueue(&mut seq, &mut pending, place, s.id.clone(), placed);
    }
    for row in rows.values() {
        if shipped_ids.contains(row.id.as_str()) {
            continue;
        }
        let Some(body) = row.text.clone() else {
            continue;
        };
        let place = match (&row.place, row.origin, &row.base_after) {
            (Place::Shipped, Origin::Repo, Some(stood)) => stood.clone(),
            (place, _, _) => place.clone(),
        };
        let placed = Placed {
            rule: Rule {
                id: row.id.clone(),
                when: row.when.and_then(RuleWhen::when),
                body,
                examples: row.examples.clone().unwrap_or_default(),
            },
            active: row.active,
        };
        enqueue(&mut seq, &mut pending, place, row.id.clone(), placed);
    }
    PromptDoc {
        header: layer
            .header
            .as_ref()
            .map_or_else(|| shipped.header.clone(), |b| b.text.clone()),
        rules: order_by_anchor(seq, pending)
            .into_iter()
            .filter(|(_, p)| p.active)
            .map(|(_, p)| p.rule)
            .collect(),
        footer: layer
            .footer
            .as_ref()
            .map_or_else(|| shipped.footer.clone(), |b| b.text.clone()),
    }
}

/// `seq` with each of `pending` inserted right after its anchor (`Place::First`: before every rule), after the rules
/// already placed there, ids in order; an anchor may be a rule placed in the same pass. A rule whose anchor never comes
/// (gone, or a loop) is read last, by id. `pending` holds no `Place::Shipped`.
fn order_by_anchor<T>(
    mut seq: Vec<(String, T)>,
    mut pending: Vec<(Place, String, T)>,
) -> Vec<(String, T)> {
    pending.sort_by(|a, b| a.1.cmp(&b.1));
    let mut runs: BTreeMap<Option<String>, usize> = BTreeMap::new();
    loop {
        let before = pending.len();
        let mut waiting = Vec::new();
        for (place, id, placed) in pending {
            let anchor = match &place {
                Place::First => None,
                Place::After(a) => Some(a.clone()),
                Place::Shipped => unreachable!("only placed rules wait"),
            };
            let at = match &anchor {
                None => Some(0),
                Some(a) => seq.iter().position(|(sid, _)| sid == a).map(|i| i + 1),
            };
            let Some(at) = at else {
                waiting.push((place, id, placed));
                continue;
            };
            let run = runs.entry(anchor).or_insert(0);
            let at = at + *run;
            *run += 1;
            seq.insert(at.min(seq.len()), (id, placed));
        }
        pending = waiting;
        if pending.is_empty() || pending.len() == before {
            break;
        }
    }
    seq.extend(pending.into_iter().map(|(_, id, placed)| (id, placed)));
    seq
}

/// A prose part's text read through `layer`.
pub fn apply_prose(shipped: &str, layer: &Layer) -> String {
    layer
        .body
        .as_ref()
        .map_or_else(|| shipped.to_owned(), |b| b.text.clone())
}

/// The indexes of `positions`' longest strictly increasing subsequence.
fn longest_increasing(positions: &[(usize, usize)]) -> BTreeSet<usize> {
    // (index into `positions` ending the best run of each length, its predecessor)
    let mut tails: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = Vec::with_capacity(positions.len());
    for (i, &(_, pos)) in positions.iter().enumerate() {
        let at = tails.partition_point(|&t| positions.get(t).is_some_and(|p| p.1 < pos));
        before.push(at.checked_sub(1).and_then(|j| tails.get(j).copied()));
        if at == tails.len() {
            tails.push(i);
        } else if let Some(t) = tails.get_mut(at) {
            *t = i;
        }
    }
    let mut kept = BTreeSet::new();
    let mut at = tails.last().copied();
    while let Some(i) = at {
        if let Some(p) = positions.get(i) {
            kept.insert(p.0);
        }
        at = before.get(i).copied().flatten();
    }
    kept
}

/// Where the workspace's own rules read last by default start in `rules`: the longest run at their end, from index
/// `after_kept` on, of rules `shipped_at` (the shipped rules' positions, by id) does not hold, reading in id order.
/// `rules.len()` when there is none.
fn tail_start(rules: &[Rule], shipped_at: &BTreeMap<&str, usize>, after_kept: usize) -> usize {
    let mut tail_from = rules.len();
    while let Some(i) = tail_from.checked_sub(1)
        && i >= after_kept
        && rules
            .get(i)
            .is_some_and(|r| !shipped_at.contains_key(r.id.as_str()))
        && rules
            .get(i + 1)
            .is_none_or(|next| rules.get(i).is_some_and(|r| r.id < next.id))
    {
        tail_from = i;
    }
    tail_from
}

/// The row of repo rule `s` read as `r` at `place`; none when it reads as shipped, where shipped.
fn repo_row(shipped: &PromptDoc, r: &Rule, s: &Rule, place: Place) -> Option<RuleLayer> {
    let row = RuleLayer {
        text: (r.body != s.body).then(|| r.body.clone()),
        examples: (r.examples != s.examples).then(|| r.examples.clone()),
        when: (r.when != s.when).then_some(RuleWhen::of(r.when)),
        base_after: shipped_place(shipped, &r.id),
        ..RuleLayer::bare(&r.id, Origin::Repo, place)
    };
    let changed = row.text.is_some()
        || row.examples.is_some()
        || row.when.is_some()
        || row.place != Place::Shipped;
    changed.then_some(row)
}

/// The row of the workspace's own rule `r` at `place`.
fn workspace_row(r: &Rule, place: Place) -> RuleLayer {
    RuleLayer {
        text: Some(r.body.clone()),
        examples: (!r.examples.is_empty()).then(|| r.examples.clone()),
        when: r.when.map(|w| RuleWhen::of(Some(w))),
        ..RuleLayer::bare(&r.id, Origin::Workspace, place)
    }
}

/// The rows that turn off each shipped rule `target` does not read, in shipped order.
fn dropped_rows(shipped: &PromptDoc, target: &PromptDoc) -> Vec<RuleLayer> {
    let read: BTreeSet<&str> = target.rules.iter().map(|r| r.id.as_str()).collect();
    shipped
        .rules
        .iter()
        .filter(|s| !read.contains(s.id.as_str()))
        .map(|s| RuleLayer {
            active: false,
            base_after: shipped_place(shipped, &s.id),
            ..RuleLayer::bare(&s.id, Origin::Repo, Place::Shipped)
        })
        .collect()
}

/// The layer that turns `shipped` into `target`: [`apply`]`(shipped, &delta(shipped, target)) == target`. A block or
/// rule `target` reads as `shipped` does gets no row. The rows' metadata (hashes, times) is left for the store to set.
pub fn delta(shipped: &PromptDoc, target: &PromptDoc) -> Layer {
    let block = |mine: &str, repo: &str| {
        (mine != repo).then(|| BlockLayer {
            text: mine.to_owned(),
            base_hash: None,
            set_ts: 0.0,
        })
    };
    let at: BTreeMap<&str, usize> = shipped
        .rules
        .iter()
        .enumerate()
        .map(|(i, r)| (r.id.as_str(), i))
        .collect();
    // The repo rules `target` reads in shipped order stay in place; every other rule is placed after the one before it.
    let in_repo: Vec<(usize, usize)> = target
        .rules
        .iter()
        .enumerate()
        .filter_map(|(i, r)| at.get(r.id.as_str()).map(|&pos| (i, pos)))
        .collect();
    let kept = longest_increasing(&in_repo);
    // The workspace's own rules after the last kept one, when they read in id order, are read last by default.
    let tail_from = tail_start(&target.rules, &at, kept.last().map_or(0, |&k| k + 1));
    let mut rows: Vec<RuleLayer> = Vec::new();
    for (i, r) in target.rules.iter().enumerate() {
        let after_previous = match i.checked_sub(1).and_then(|p| target.rules.get(p)) {
            None => Place::First,
            Some(prev) => Place::After(prev.id.clone()),
        };
        let repo_rule = at
            .get(r.id.as_str())
            .and_then(|&pos| shipped.rules.get(pos));
        let in_place = if repo_rule.is_some() {
            kept.contains(&i)
        } else {
            i >= tail_from
        };
        let place = if in_place {
            Place::Shipped
        } else {
            after_previous
        };
        if let Some(s) = repo_rule {
            rows.extend(repo_row(shipped, r, s, place));
        } else {
            rows.push(workspace_row(r, place));
        }
    }
    rows.extend(dropped_rows(shipped, target));
    rows.sort_by(|a, b| a.id.cmp(&b.id));
    Layer {
        header: block(&target.header, &shipped.header),
        footer: block(&target.footer, &shipped.footer),
        body: None,
        rules: rows,
    }
}

/// The layer that turns a prose part's `shipped` text into `target`.
pub fn delta_prose(shipped: &str, target: &str) -> Layer {
    Layer {
        body: (shipped != target).then(|| BlockLayer {
            text: target.to_owned(),
            base_hash: None,
            set_ts: 0.0,
        }),
        ..Layer::default()
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::{
        BlockLayer, Layer, Origin, Place, RuleLayer, RuleWhen, apply, apply_prose, delta,
        delta_prose, order_by_anchor,
    };
    use crate::prompt_doc::{Example, ExampleKind, PromptDoc, Rule, When};

    fn rule(id: &str, body: &str) -> Rule {
        Rule {
            id: id.to_owned(),
            when: None,
            body: body.to_owned(),
            examples: Vec::new(),
        }
    }

    #[test]
    fn order_by_anchor_places_after_anchors_and_leaves_the_unanchored_last() {
        let after = |anchor: &str| Place::After(anchor.to_owned());
        let seq = vec![("s1".to_owned(), ()), ("s2".to_owned(), ())];
        let pending = [
            (after("s1"), "b"),
            (after("s1"), "a"),
            (Place::First, "f"),
            (after("a"), "c"),
            (after("gone"), "z"),
            (after("y"), "x"),
            (after("x"), "y"),
        ]
        .into_iter()
        .map(|(place, id)| (place, id.to_owned(), ()))
        .collect();
        let order: Vec<String> = order_by_anchor(seq, pending)
            .into_iter()
            .map(|(id, ())| id)
            .collect();
        assert_eq!(order, ["f", "s1", "a", "c", "b", "s2", "x", "y", "z"]);
    }

    fn doc(header: &str, rules: &[Rule], footer: &str) -> PromptDoc {
        PromptDoc {
            header: header.to_owned(),
            rules: rules.to_vec(),
            footer: footer.to_owned(),
        }
    }

    fn shipped() -> PromptDoc {
        doc(
            "Head.",
            &[
                rule("a", "Rule a."),
                Rule {
                    when: Some(When::UserUnnamed),
                    ..rule("b", "Rule b.")
                },
                Rule {
                    examples: vec![Example {
                        kind: ExampleKind::Pass,
                        text: "Did c.".to_owned(),
                    }],
                    ..rule("c", "Rule c.")
                },
                rule("d", "Rule d."),
            ],
            "Foot.",
        )
    }

    fn ids(d: &PromptDoc) -> Vec<&str> {
        d.rules.iter().map(|r| r.id.as_str()).collect()
    }

    /// Each target `delta` stores reads back through `apply` as exactly that target.
    #[test]
    fn a_layer_from_any_target_reads_back_as_that_target() {
        let s = shipped();
        let r = |id: &str| s.rules.iter().find(|r| r.id == id).unwrap().clone();
        let targets = [
            s.clone(),
            doc("", &[], ""),
            doc("Mine only.", &[], ""),
            doc("Head.", &[r("d"), r("c"), r("b"), r("a")], "Foot."),
            doc(
                "Head.",
                &[
                    rule("w0", "Mine first."),
                    r("a"),
                    r("c"),
                    rule("w1", "Mine."),
                ],
                "",
            ),
            doc(
                "Head.",
                &[
                    r("a"),
                    rule("zz", "Z."),
                    r("b"),
                    r("c"),
                    r("d"),
                    rule("x2", "Late."),
                    rule("x1", "Later, out of id order."),
                ],
                "Foot.",
            ),
            doc(
                "Head.",
                &[
                    Rule {
                        when: None,
                        body: "Edited b.".to_owned(),
                        ..r("b")
                    },
                    Rule {
                        examples: Vec::new(),
                        ..r("c")
                    },
                    Rule {
                        when: Some(When::UserUnnamed),
                        examples: vec![Example {
                            kind: ExampleKind::Fail,
                            text: "No.".to_owned(),
                        }],
                        ..rule("w", "Mine, while unnamed.")
                    },
                ],
                "Foot.",
            ),
        ];
        for target in targets {
            let layer = delta(&s, &target);
            assert_eq!(apply(&s, &layer), target, "{layer:#?}");
        }
        assert!(delta(&s, &s).is_empty());
    }

    /// A rule of the workspace's own added at the end, in id order, is read after the repo's rules by default, so a
    /// release's new rule still comes before it.
    #[test]
    fn the_workspace_rules_ending_a_target_in_id_order_are_read_last_by_default() {
        let s = shipped();
        let mut target = s.clone();
        target
            .rules
            .extend([rule("m1", "One."), rule("m2", "Two.")]);
        let layer = delta(&s, &target);
        assert!(layer.rules.iter().all(|r| r.place == Place::Shipped));
        let mut next = s.clone();
        next.rules.push(rule("e", "New in a release."));
        assert_eq!(
            ids(&apply(&next, &layer)),
            ["a", "b", "c", "d", "e", "m1", "m2"]
        );
    }

    /// A repo rule the workspace leaves out is switched off, never deleted: a release's edit of its text stays off.
    #[test]
    fn a_repo_rule_left_out_is_switched_off() {
        let s = shipped();
        let mut target = s.clone();
        target.rules.retain(|r| r.id != "c");
        let layer = delta(&s, &target);
        let c = layer.rule("c").unwrap();
        assert!(!c.active && c.origin == Origin::Repo && c.text.is_none());
        let mut next = s.clone();
        next.rules[2].body = "Rule c, reworded.".to_owned();
        assert_eq!(ids(&apply(&next, &layer)), ["a", "b", "d"]);
    }

    /// The repo drops a rule the workspace had edited: the workspace's text stays, where the rule stood.
    #[test]
    fn a_stranded_edit_is_read_as_the_workspaces_own_rule_where_the_repo_rule_stood() {
        let s = shipped();
        let mut target = s.clone();
        target.rules[2].body = "My c.".to_owned();
        let layer = delta(&s, &target);
        assert_eq!(
            layer.rule("c").unwrap().base_after,
            Some(Place::After("b".into()))
        );
        let mut next = s.clone();
        next.rules.retain(|r| r.id != "c");
        let read = apply(&next, &layer);
        assert_eq!(ids(&read), ["a", "b", "c", "d"]);
        assert_eq!(read.rules[2].body, "My c.");
        assert_eq!(read.rules[2].examples, []);
        // Switched off, or edited without text: nothing of it stays.
        let off = delta(&s, &doc("Head.", &[s.rules[0].clone()], "Foot."));
        assert_eq!(ids(&apply(&next, &off)), ["a"]);
    }

    /// A stranded rule whose recorded place is gone too, or that has none, is read after the others.
    #[test]
    fn a_stranded_rule_with_no_place_left_is_read_last() {
        let s = shipped();
        let layer = Layer {
            rules: vec![RuleLayer {
                text: Some("Old.".into()),
                base_after: Some(Place::After("gone".into())),
                ..row("old", Origin::Repo)
            }],
            ..Layer::default()
        };
        assert_eq!(ids(&apply(&s, &layer)), ["a", "b", "c", "d", "old"]);
    }

    fn row(id: &str, origin: Origin) -> RuleLayer {
        RuleLayer {
            id: id.into(),
            origin,
            text: None,
            active: true,
            examples: None,
            when: None,
            place: Place::Shipped,
            base_after: None,
            base_hash: None,
            told_hash: None,
            set_ts: 0.0,
        }
    }

    /// Two rules placed after the same rule read in id order; a rule whose anchor is gone, or that loops, is read last.
    #[test]
    fn placed_rules_sharing_an_anchor_read_by_id_and_a_lost_anchor_reads_last() {
        let s = shipped();
        let layer = Layer {
            rules: vec![
                RuleLayer {
                    text: Some("Q.".into()),
                    place: Place::After("a".into()),
                    ..row("q", Origin::Workspace)
                },
                RuleLayer {
                    text: Some("P.".into()),
                    place: Place::After("a".into()),
                    ..row("p", Origin::Workspace)
                },
                RuleLayer {
                    text: Some("X.".into()),
                    place: Place::After("y".into()),
                    ..row("x", Origin::Workspace)
                },
                RuleLayer {
                    text: Some("Y.".into()),
                    place: Place::After("x".into()),
                    ..row("y", Origin::Workspace)
                },
            ],
            ..Layer::default()
        };
        assert_eq!(
            ids(&apply(&s, &layer)),
            ["a", "p", "q", "b", "c", "d", "x", "y"]
        );
    }

    #[test]
    fn a_rule_flag_set_to_always_reads_the_rule_always() {
        let s = shipped();
        let layer = Layer {
            rules: vec![RuleLayer {
                when: Some(RuleWhen::Always),
                ..row("b", Origin::Repo)
            }],
            ..Layer::default()
        };
        assert_eq!(apply(&s, &layer).rules[1].when, None);
    }

    #[test]
    fn a_prose_part_reads_the_workspace_text_when_it_has_one() {
        assert!(delta_prose("Same.", "Same.").is_empty());
        let layer = delta_prose("Shipped.", "Mine.");
        assert_eq!(apply_prose("Shipped.", &layer), "Mine.");
        assert_eq!(apply_prose("Shipped.", &Layer::default()), "Shipped.");
        let empty_header = Layer {
            header: Some(BlockLayer {
                text: String::new(),
                base_hash: None,
                set_ts: 0.0,
            }),
            ..Layer::default()
        };
        assert_eq!(apply(&shipped(), &empty_header).header, "");
    }

    #[test]
    fn a_place_reads_back_from_its_column() {
        for place in [Place::Shipped, Place::First, Place::After("a".into())] {
            assert_eq!(
                Place::from_column(place.to_column().map(str::to_owned)),
                place
            );
        }
    }

    #[test]
    fn tail_start_is_the_end_run_of_workspace_rules_in_id_order_after_the_kept_ones() {
        let rules = |ids: &[&str]| ids.iter().map(|id| rule(id, "b")).collect::<Vec<_>>();
        let shipped_at = std::collections::BTreeMap::from([("s1", 0), ("s2", 1)]);
        // w1 < w2 at the end: both read last.
        assert_eq!(
            super::tail_start(&rules(&["s1", "s2", "w1", "w2"]), &shipped_at, 2),
            2
        );
        // w2 before w1: only the last is in id order.
        assert_eq!(
            super::tail_start(&rules(&["s1", "w2", "w1"]), &shipped_at, 1),
            2
        );
        // A shipped rule last: no tail.
        assert_eq!(super::tail_start(&rules(&["w1", "s1"]), &shipped_at, 0), 2);
        // Never before the last kept rule.
        assert_eq!(
            super::tail_start(&rules(&["w1", "w2", "s1", "w3"]), &shipped_at, 3),
            3
        );
        assert_eq!(super::tail_start(&rules(&["w1", "w2"]), &shipped_at, 0), 0);
    }
}
