//! A ticket's history: the append-only story the Tasks panel shows newest first. One [`NewEntry`] is one line of it: a
//! kind, a tier (milestone or routine), a headline of at most [`HEADLINE_MAX`] characters, an optional detail, and
//! the natural key (`source`) of the fact it was made from, so replaying a source twice stores it once.
//!
//! Pure: how a note, a watcher summary revision or a merge event becomes an entry. The table and its writers are
//! `overlord_db::history` and `overlord::store::history`.

use serde_json::{Value, json};

/// The longest headline. A longer text keeps its first characters, and the whole text moves to the detail.
pub const HEADLINE_MAX: usize = 280;
/// The longest detail.
pub const DETAIL_MAX: usize = 4000;
/// Progress points (0 to 1) a summary revision must move to be a milestone.
pub const SUMMARY_MILESTONE_PROGRESS: f64 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Created,
    Dispatched,
    Note,
    Blocked,
    Unblocked,
    PrOpened,
    PrMerged,
    Review,
    MergeTicket,
    Reassigned,
    Closed,
    Summary,
}

impl Kind {
    /// The stored and served name.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Created => "created",
            Kind::Dispatched => "dispatched",
            Kind::Note => "note",
            Kind::Blocked => "blocked",
            Kind::Unblocked => "unblocked",
            Kind::PrOpened => "pr_opened",
            Kind::PrMerged => "pr_merged",
            Kind::Review => "review",
            Kind::MergeTicket => "merge_ticket",
            Kind::Reassigned => "reassigned",
            Kind::Closed => "closed",
            Kind::Summary => "summary",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    Milestone,
    Routine,
}

impl Tier {
    pub fn as_str(self) -> &'static str {
        match self {
            Tier::Milestone => "milestone",
            Tier::Routine => "routine",
        }
    }
}

/// One entry to append.
#[derive(Debug, Clone, PartialEq)]
#[must_use]
pub struct NewEntry {
    pub ts: f64,
    pub kind: Kind,
    pub tier: Tier,
    pub text: String,
    pub detail: Option<String>,
    /// Who wrote it: a session's name, `watcher`; none for overlordd's own events.
    pub author: Option<String>,
    /// Kind-specific facts as JSON (`{"repo","pr"}`, `{"on"}`, a summary's `{"patch","progress"}`).
    pub data: Option<Value>,
    /// The natural key of the fact: `note:12`, `watcher:1765211453.2`, `created`. Unique per ticket.
    pub source: String,
}

/// `text` cut to at most `max` characters, with an ellipsis when it was cut.
pub fn cap(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
    let trimmed = cut.trim_end().len();
    cut.truncate(trimmed);
    cut.push('…');
    cut
}

impl NewEntry {
    /// An entry whose headline is `text` as given (capped), with no detail.
    pub fn new(ts: f64, kind: Kind, tier: Tier, text: &str, source: impl Into<String>) -> NewEntry {
        NewEntry {
            ts,
            kind,
            tier,
            text: cap(text.trim(), HEADLINE_MAX),
            detail: None,
            author: None,
            data: None,
            source: source.into(),
        }
    }

    pub fn by(mut self, author: &str) -> NewEntry {
        self.author = Some(author.to_owned());
        self
    }

    pub fn detail(mut self, detail: &str) -> NewEntry {
        let detail = detail.trim();
        self.detail = (!detail.is_empty()).then(|| cap(detail, DETAIL_MAX));
        self
    }

    pub fn data(mut self, data: Value) -> NewEntry {
        self.data = Some(data);
        self
    }
}

/// A session's note as an entry: the first paragraph is the headline (its lines joined), and the whole text is the
/// detail whenever it says more than the headline does, so no note loses a word.
pub fn note_entry(ts: f64, session: &str, text: &str, source: impl Into<String>) -> NewEntry {
    let text = text.trim();
    let first = text.split("\n\n").next().unwrap_or(text);
    let headline = first.split_whitespace().collect::<Vec<_>>().join(" ");
    let entry = NewEntry::new(ts, Kind::Note, Tier::Milestone, &headline, source).by(session);
    if entry.text == text {
        entry
    } else {
        entry.detail(text)
    }
}

/// The sentences of a summary, in order: split after `.`, `!`, `?` or a line break followed by whitespace, so a version
/// such as `v3.21.0` or a path stays whole.
pub fn sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\n' {
            push_sentence(&mut out, &mut current);
            continue;
        }
        current.push(ch);
        if matches!(ch, '.' | '!' | '?') && chars.peek().is_none_or(|next| next.is_whitespace()) {
            push_sentence(&mut out, &mut current);
        }
    }
    push_sentence(&mut out, &mut current);
    out
}

fn push_sentence(out: &mut Vec<String>, current: &mut String) {
    let sentence = current.split_whitespace().collect::<Vec<_>>().join(" ");
    current.clear();
    if !sentence.is_empty() {
        out.push(sentence);
    }
}

/// What one summary revision changed: the sentences it added and the ones it dropped.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Patch {
    pub add: Vec<String>,
    pub del: Vec<String>,
}

/// The patch from `prev` to `next`, sentence by sentence (`prev` is empty for a ticket's first summary).
pub fn patch(prev: &str, next: &str) -> Patch {
    let before = sentences(prev);
    let after = sentences(next);
    Patch {
        add: after
            .iter()
            .filter(|s| !before.contains(s))
            .cloned()
            .collect(),
        del: before
            .iter()
            .filter(|s| !after.contains(s))
            .cloned()
            .collect(),
    }
}

/// A watcher state as the history reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct SummaryState<'a> {
    pub status: &'a str,
    pub summary: &'a str,
    pub progress: f64,
}

/// The entry of a summary revision from `prev` (none for a first state) to `next`, or none when nothing changed. A
/// revision that changes the status or moves progress by [`SUMMARY_MILESTONE_PROGRESS`] is a milestone.
pub fn summary_entry(
    ts: f64,
    prev: Option<&SummaryState<'_>>,
    next: &SummaryState<'_>,
    source: impl Into<String>,
) -> Option<NewEntry> {
    let patch = patch(prev.map_or("", |p| p.summary), next.summary);
    if patch.add.is_empty() && patch.del.is_empty() {
        return None;
    }
    let before = prev.map_or(0.0, |p| p.progress);
    let moved = (next.progress - before).abs() >= SUMMARY_MILESTONE_PROGRESS;
    let status_changed = prev.is_some_and(|p| p.status != next.status);
    let tier = if moved || status_changed || prev.is_none() {
        Tier::Milestone
    } else {
        Tier::Routine
    };
    let text = if patch.add.is_empty() {
        format!("Dropped: {}", patch.del.join(" "))
    } else {
        patch.add.join(" ")
    };
    let data = json!({
        "patch": { "add": patch.add, "del": patch.del },
        "progress": [before, next.progress],
        "status": next.status,
    });
    Some(
        NewEntry::new(ts, Kind::Summary, tier, &text, source)
            .by("watcher")
            .data(data),
    )
}

/// "`subject` revoked", with the reason `detail` gives when it is not blank.
fn revoked_text(subject: &str, detail: &str) -> String {
    match detail.trim() {
        "" => format!("{subject} revoked."),
        reason => format!("{subject} revoked: {reason}"),
    }
}

/// A merge event (`merge_event.kind`, `detail`) on `repo#pr` as an entry, or none for an event the story leaves out
/// (train bookkeeping).
pub fn merge_event_entry(
    ts: f64,
    kind: &str,
    detail: &str,
    repo: &str,
    pr: i64,
    source: impl Into<String>,
) -> Option<NewEntry> {
    let label = format!("{repo} #{pr}");
    let data = json!({ "repo": repo, "pr": pr });
    let (entry_kind, tier, text) = match kind {
        "requested" => (
            Kind::MergeTicket,
            Tier::Routine,
            format!("Merge requested for {label}."),
        ),
        "granted" => (
            Kind::MergeTicket,
            Tier::Routine,
            format!("Merge ticket granted for {label}."),
        ),
        "revoked" => (
            Kind::MergeTicket,
            Tier::Milestone,
            revoked_text(&format!("Merge ticket for {label}"), detail),
        ),
        "withdrawn" => (
            Kind::MergeTicket,
            Tier::Routine,
            format!("Merge request for {label} withdrawn."),
        ),
        "merged" | "merged-outside" | "merged-in-train" => {
            (Kind::PrMerged, Tier::Milestone, format!("{label} merged."))
        }
        _ => return None,
    };
    Some(NewEntry::new(ts, entry_kind, tier, &text, source).data(data))
}

/// A merge slot's event (`merge_event.kind`, `detail`) as an entry of the ticket that holds the slot, or none for an
/// event the story leaves out (train bookkeeping). `pr` is the slot's pull request once attached;
/// the kind string stays `merge_ticket`, the name the rows already stored under it (and their readers) use.
pub fn slot_event_entry(
    ts: f64,
    kind: &str,
    detail: &str,
    slot_no: i64,
    repo: &str,
    pr: Option<i64>,
    source: impl Into<String>,
) -> Option<NewEntry> {
    let names = SlotNames {
        slot: format!("Merge slot #{slot_no}"),
        pull: pr.map_or_else(|| repo.to_owned(), |n| format!("{repo} #{n}")),
        repo,
    };
    let data = json!({ "slot": slot_no, "repo": repo, "pr": pr });
    if matches!(kind, "merged" | "merged-outside" | "merged-in-train") {
        pr?;
        let text = format!("{} merged.", names.pull);
        return Some(NewEntry::new(ts, Kind::PrMerged, Tier::Milestone, &text, source).data(data));
    }
    let (tier, text) = slot_text(kind, detail, &names)?;
    Some(NewEntry::new(ts, Kind::MergeTicket, tier, &text, source).data(data))
}

/// How a slot event's entry names its slot (`Merge slot #452`), what the slot is for (`acme/app #7`, the repository
/// alone before a pull request is attached) and its repository.
struct SlotNames<'a> {
    slot: String,
    pull: String,
    repo: &'a str,
}

/// The tier and text of a slot event other than a merge, or none for an event the story leaves out.
fn slot_text(kind: &str, detail: &str, names: &SlotNames<'_>) -> Option<(Tier, String)> {
    let SlotNames { slot, pull, repo } = names;
    let after_two_words = || detail.splitn(3, ' ').nth(2).unwrap_or_default();
    Some(match kind {
        "ordered" => (Tier::Routine, format!("{slot} ordered for {repo}.")),
        "attached" => (Tier::Routine, format!("{slot} attached to {pull}.")),
        "ready" => (Tier::Routine, format!("{slot} ready for {pull}.")),
        "called" => (Tier::Routine, format!("{slot} called for {pull}.")),
        "self-review" => (
            Tier::Routine,
            format!("{slot} for {pull} self-reviewed: {}", detail.trim()),
        ),
        "cancelled" => (Tier::Routine, format!("{slot} for {pull} cancelled.")),
        "expired" => (Tier::Routine, format!("{slot}'s call for {pull} expired.")),
        "revoked" => (
            Tier::Milestone,
            revoked_text(&format!("{slot}'s call for {pull}"), detail),
        ),
        "ci-red" => (
            Tier::Milestone,
            format!("{slot} for {pull} back to preparing: its head's CI turned red."),
        ),
        "migration-collision" => (
            Tier::Milestone,
            format!(
                "{slot} for {pull}: {}: the orchestrator renumbers it at its call.",
                after_two_words()
            ),
        ),
        "land-renumber-asked" => (
            Tier::Milestone,
            format!(
                "{slot} for {pull}: the orchestrator was asked to renumber `{}` onto its base.",
                after_two_words()
            ),
        ),
        "land-renumbered" => (
            Tier::Milestone,
            format!(
                "{slot} for {pull}: renumbered by the orchestrator as {}; its checks follow.",
                detail.get(..7).unwrap_or(detail)
            ),
        ),
        "ci-override" => (
            Tier::Milestone,
            format!(
                "{slot} for {pull} marked ready over its CI: {}",
                detail.trim()
            ),
        ),
        "dependency-waived" => (
            Tier::Milestone,
            format!("{slot} no longer waits for {}.", detail.trim()),
        ),
        "holder-moved" => (Tier::Routine, format!("{slot} moved {}.", detail.trim())),
        "mass-deletion-allowed" => (
            Tier::Milestone,
            format!(
                "{slot} for {pull} may land a mass deletion: {}",
                detail.trim()
            ),
        ),
        _ => return None,
    })
}

/// The entry of a review verdict on `repo#pr`.
pub fn review_entry(
    ts: f64,
    repo: &str,
    pr: i64,
    verdict: &str,
    note: &str,
    source: impl Into<String>,
) -> NewEntry {
    let text = if verdict == "approved" {
        format!("Review of {repo} #{pr}: approved.")
    } else {
        format!("Review of {repo} #{pr}: changes requested.")
    };
    NewEntry::new(ts, Kind::Review, Tier::Milestone, &text, source)
        .detail(note)
        .data(json!({ "repo": repo, "pr": pr, "verdict": verdict }))
}

/// What a wait (`waits.kind`, `waits.target`) waits on, in words: `the main session`, `acme/app#12 to merge`,
/// `node laptop to come back`.
pub fn wait_subject(kind: &str, target: &str) -> String {
    match kind {
        "main" | "lead" => "the main session".to_owned(),
        "merged" => format!("{target} to merge"),
        "live" => format!("{target} to be live"),
        "node" => format!("node {target} to come back"),
        other => format!("{other} {target}").trim().to_owned(),
    }
}

/// The entry of a wait declared: a milestone, since who a ticket waits on is the thing a reader looks for.
pub fn wait_declared_entry(
    ts: f64,
    kind: &str,
    target: &str,
    session: &str,
    source: impl Into<String>,
) -> NewEntry {
    let on = wait_subject(kind, target);
    NewEntry::new(
        ts,
        Kind::Blocked,
        Tier::Milestone,
        &format!("Waiting on {on}."),
        source,
    )
    .by(session)
    .data(json!({ "on": on, "kind": kind, "target": target }))
}

/// The entry of a wait released (`evidence` is what released it, when known).
pub fn wait_released_entry(
    ts: f64,
    kind: &str,
    target: &str,
    evidence: &str,
    source: impl Into<String>,
) -> NewEntry {
    let on = wait_subject(kind, target);
    let evidence = evidence.trim();
    let text = if evidence.is_empty() {
        format!("No longer waiting on {on}.")
    } else {
        format!("No longer waiting on {on}: {evidence}.")
    };
    NewEntry::new(ts, Kind::Unblocked, Tier::Routine, &text, source)
        .data(json!({ "on": on, "kind": kind, "target": target }))
}
