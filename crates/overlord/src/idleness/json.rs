//! The Blockers list as the API shows it: every open card and every open task link, oldest first, in one shape.

use std::collections::BTreeMap;

use overlord_core::Error;
use overlord_core::state::iso;
use overlord_db::Db;
use serde::Serialize;

use super::cases::Case;
use overlord_core::guard::Rule;

use super::engine::pr_label;
use crate::conditions::watch::{args_of, lookup};
use crate::config::stored::{PROBE_BROKEN_RUNS, PROBE_BROKEN_RUNS_SETTING};
use crate::guard::rule_grants::{self, RuleGrant, switch_id, switched_on};
use crate::store::blockers::{
    self, BlockerKind, BlockerRow, PROVIDER_REFUSAL, provider_refusal_origin,
};
use crate::store::stored::stored_int;
use crate::store::task_deps;
use crate::store::task_links::primary_pr;
use crate::store::tickets::record_of;

/// One entry of the Blockers list: a `blockers` card, or an open `task_deps` link drawn as a blue card.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct BlockerJson {
    /// `B12`: a card's or a task link's number, one sequence for both.
    pub id: String,
    /// `wait-task` (a link), `wait`, `parked`, `rule`, `broken-infra` or `broken-agent`.
    pub kind: String,
    /// `info` (blue), `warn` (amber) or `danger` (red).
    pub tone: String,
    /// The task held.
    pub slug: String,
    /// Its session; null when it has none.
    #[schema(required = true)]
    pub session: Option<String>,
    /// `wait-pr-checks-done`, `parked`, the rule id, the cause, or `wait-task`.
    pub name: String,
    #[schema(required = true)]
    pub target: Option<String>,
    pub prose: String,
    #[schema(required = true)]
    pub detail: Option<String>,
    #[schema(required = true)]
    pub owner: Option<String>,
    pub raised_by: String,
    /// RFC 3339.
    pub raised: String,
    /// The probe a `wait-<name>` card runs.
    #[schema(required = true)]
    pub probe: Option<ProbeJson>,
    /// The broken-agent ladder step reached, 0 to 3.
    pub rung: i64,
    /// A `rule` card's rule as Settings switches it: null on any other card.
    #[schema(required = true)]
    pub rule: Option<RuleSwitchJson>,
    /// What ends the entry by itself. Every entry also ends when its task closes.
    pub clears: ClearsJson,
    /// A parked card nothing can watch: the user presses Done when they did their step. False for every card a
    /// condition watches, which clears itself.
    pub done_button: bool,
}

/// What ends a Blockers entry without anyone's hand, as `kind` and the one thing it names (`ref`); the panel words it
/// (`clearsLabel`). Kinds and their `ref`:
/// - `checks` (`o/r#n`, null for the task's own pull request): the checks on that pull request finish, or it merges or closes.
/// - `trunk-checks` (`o/r#n`): the checks on its merge commit finish.
/// - `run` (the run's URL): that Actions run finishes.
/// - `merged` (`o/r#n` of the task's pull request, null before it has one): every pull request of the task merged, or
///   its merge slot expired.
/// - `outside-pr` (`o/r#n`): that pull request merges or closes.
/// - `node` (the node): it is online. `live` (the sha): the commit runs where it ships.
/// - `time` (ISO 8601): the moment passes. `window` (the window): it opens.
/// - `probe` (the probe's name): its script exits 0.
/// - `local-jobs` (the session): no sub-agent of its agent runs and omp reports no background job pending.
/// - `task` (the slug waited on): that task closes.
/// - `moved-on` (the session that was refused): its next call passes or its turn ends.
/// - `declared` (the session): it records what it waits on.
/// - `declared-or-works` (the session): it records what it waits on, or works again after the card opened.
/// - `moves` (the session): it takes a turn on the task again.
/// - `recovers` (the session): its agent runs again.
/// - `provider` (the session): its model provider's incident ends.
/// - `hand` (the owner, or null): nothing machine-checked; its owner, the main session or the user clears it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct ClearsJson {
    pub kind: String,
    #[serde(rename = "ref")]
    #[schema(required = true)]
    pub reference: Option<String>,
}

impl ClearsJson {
    fn new(kind: &str, reference: Option<String>) -> Self {
        ClearsJson {
            kind: kind.to_owned(),
            reference,
        }
    }
}

/// What ends a wait card of `case`: `primary` is the task's own pull request, read only for the cases that use it.
fn wait_clears(case: &Case, target: Option<&str>, primary: Option<String>) -> ClearsJson {
    let target_owned = || target.map(str::to_owned);
    let pr = || target.map(pr_label);
    match case {
        Case::PrChecksDone => ClearsJson::new("checks", pr().or(primary)),
        Case::TrunkChecksDone => ClearsJson::new("trunk-checks", pr()),
        Case::RunDone => ClearsJson::new("run", target_owned()),
        Case::PrMerged => ClearsJson::new("merged", primary),
        Case::OutsidePrMerged => ClearsJson::new("outside-pr", pr()),
        Case::NodeOnline => ClearsJson::new("node", target_owned()),
        Case::OverlordLive => ClearsJson::new("live", target_owned()),
        // The delay, like `30m`: "clears when 30m passes".
        Case::DatetimeReached | Case::Timeout => ClearsJson::new("time", target_owned()),
        Case::WindowOpened => ClearsJson::new("window", target_owned()),
        // Its target is the omp child's pid, which no reader needs: the card names the session ([`card_clears`]).
        Case::LocalJobsDone => ClearsJson::new("local-jobs", None),
        Case::SlackReply => ClearsJson::new(crate::slack_reply::CASE, None),
        Case::Probe(name) => ClearsJson::new("probe", Some(name.clone())),
    }
}

/// What ends a broken card of `cause`, opened on the task `session` holds: the pass that opened it clears it once its
/// fact no longer stands. A cause no pass clears is the main session's or the user's to end.
fn broken_clears(cause: &str, session: Option<&str>) -> ClearsJson {
    let kind = match cause {
        super::gate::UNDECLARED_STOP | PROVIDER_REFUSAL => "declared-or-works",
        "stalled" | "lost-wake" | "no-turn" => "moves",
        "hung" | "pane-gone" | "host-failed" => "recovers",
        "provider-incident" => "provider",
        super::local_jobs::CAUSE_OVERRAN => "local-jobs",
        super::local_jobs::CAUSE_DIED => "declared",
        crate::supervisor::stalls::UNCHECKED_WAIT_CAUSE => "wait-checked",
        _ => return ClearsJson::new("hand", None),
    };
    ClearsJson::new(kind, session.map(str::to_owned))
}

fn card_clears(
    db: &Db,
    key: &str,
    row: &BlockerRow,
    case: Option<&Case>,
    session: Option<&str>,
) -> Result<ClearsJson, Error> {
    Ok(match (row.kind, case) {
        (BlockerKind::Parked, Some(Case::Probe(name))) => {
            ClearsJson::new("probe", Some(name.clone()))
        }
        (BlockerKind::Wait, Some(Case::LocalJobsDone)) => {
            ClearsJson::new("local-jobs", session.map(str::to_owned))
        }
        (BlockerKind::Wait, Some(case)) => {
            let uses_primary = matches!(case, Case::PrMerged)
                || (matches!(case, Case::PrChecksDone) && row.target.is_none());
            let primary = if uses_primary {
                primary_pr(db, key, &row.slug)?.map(|(repo, n)| format!("{repo}#{n}"))
            } else {
                None
            };
            wait_clears(case, row.target.as_deref(), primary)
        }
        (BlockerKind::Rule, _) => ClearsJson::new("moved-on", Some(row.raised_by.clone())),
        (BlockerKind::BrokenAgent, _) if row.name == PROVIDER_REFUSAL => {
            let origin = provider_refusal_origin(row)?;
            match session {
                None => ClearsJson::new("hand", None),
                Some(holder) if origin.as_ref().is_some_and(|(name, _)| name == holder) => {
                    broken_clears(&row.name, session)
                }
                Some(holder) => ClearsJson::new("declared", Some(holder.to_owned())),
            }
        }
        (BlockerKind::BrokenInfra | BlockerKind::BrokenAgent, _) => {
            broken_clears(&row.name, session)
        }
        (BlockerKind::Wait | BlockerKind::Parked, _) => ClearsJson::new("hand", row.owner.clone()),
    })
}

/// A refusing rule as its card shows it: its Settings switch, and the passes the user gave the refused session.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct RuleSwitchJson {
    /// The Settings row of its switch: `guard.rule.<id>`.
    pub setting: String,
    pub label: String,
    /// Whether the switch is on; off, no session's guard checks the rule.
    pub on: bool,
    /// The live passes of the session the card's refusal was its, on this rule.
    pub grants: Vec<RuleGrant>,
}

/// A probe as its card shows it: what it is for, its script, how often it ran and whether it runs at all.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct ProbeJson {
    pub name: String,
    /// A few words naming the condition.
    pub title: String,
    pub description: String,
    pub script: String,
    /// The arguments the card gave it, by param.
    pub args: BTreeMap<String, String>,
    /// `catalog`, or a custom condition's review: `pending` (not run until the main session reads it), `accepted` or
    /// `rejected`.
    pub review: String,
    /// Why the reviewer rejected it.
    #[schema(required = true)]
    pub reasons: Option<String>,
    pub checks: i64,
    /// Its last runs failed to run: `idleness.probe-broken-runs` in a row.
    pub broken: bool,
    /// RFC 3339; null when no run is due.
    #[schema(required = true)]
    pub next: Option<String>,
}

fn tone(kind: BlockerKind, stuck: bool) -> &'static str {
    match kind {
        BlockerKind::Wait if stuck => "warn",
        BlockerKind::Wait | BlockerKind::Parked => "info",
        BlockerKind::Rule => "warn",
        BlockerKind::BrokenInfra | BlockerKind::BrokenAgent => "danger",
    }
}

pub(crate) fn grant_eligible_rule(row: &BlockerRow) -> Option<Rule> {
    if row.kind != BlockerKind::Rule || row.cleared_ts.is_some() {
        return None;
    }
    let rule = Rule::parse(&row.name)?;
    // The guard records this exact target for the always-on private restore-store refusal.
    if rule == Rule::SessionHostReach && row.target.as_deref() == Some("session-host.json") {
        return None;
    }
    Some(rule)
}

fn card_json(
    db: &Db,
    key: &str,
    row: BlockerRow,
    broken_after: i64,
    now: f64,
) -> Result<BlockerJson, Error> {
    let session = record_of(db, key, &row.slug)?.session;
    let case = matches!(row.kind, BlockerKind::Wait | BlockerKind::Parked)
        .then(|| Case::parse(&row.name).ok())
        .flatten()
        .filter(|c| row.kind == BlockerKind::Wait || matches!(c, Case::Probe(_)));
    let clears = card_clears(db, key, &row, case.as_ref(), session.as_deref())?;
    // Only the user's upgrade makes an Overlord commit live: the card is theirs to act on.
    let owner = match (row.kind, &case) {
        (BlockerKind::Wait, Some(Case::OverlordLive)) => {
            row.owner.clone().or_else(|| Some("user".to_owned()))
        }
        _ => row.owner.clone(),
    };
    let (name, probe) = match (row.kind, case) {
        (BlockerKind::Wait | BlockerKind::Parked, Some(Case::Probe(p))) => {
            let probe = lookup(db, key, &p)?.map(|c| ProbeJson {
                name: c.name,
                title: c.title,
                description: c.description,
                script: c.script,
                args: args_of(row.target.as_deref()),
                review: c.review.as_str().to_owned(),
                reasons: c.reasons,
                checks: row.checks,
                broken: row.broken_runs >= broken_after,
                next: iso(row.next_ts),
            });
            let name = if row.kind == BlockerKind::Wait {
                Case::Probe(p).slug()
            } else {
                row.name.clone()
            };
            (name, probe)
        }
        (BlockerKind::Wait, Some(case)) => (case.slug(), None),
        _ => (row.name.clone(), None),
    };
    let stuck = probe.as_ref().is_some_and(|p| p.broken);
    let rule = match grant_eligible_rule(&row) {
        Some(rule) => Some(RuleSwitchJson {
            setting: switch_id(rule),
            label: rule.label().to_owned(),
            on: switched_on(db, key, rule)?,
            grants: rule_grants::live(db, key, Some(&row.raised_by), now)?
                .into_iter()
                .filter(|g| g.rule == rule.as_str())
                .collect(),
        }),
        None => None,
    };
    let done_button = row.kind == BlockerKind::Parked
        && row.name == "parked"
        && row.owner.as_deref() == Some("user");
    Ok(BlockerJson {
        id: format!("B{}", row.id),
        kind: row.kind.as_str().to_owned(),
        tone: tone(row.kind, stuck).to_owned(),
        slug: row.slug,
        session,
        target: if clears.kind == crate::slack_reply::CASE
            || row.kind == BlockerKind::BrokenAgent && name == PROVIDER_REFUSAL
        {
            None
        } else {
            row.target
        },
        name,
        prose: row.prose,
        detail: row.detail,
        owner,
        raised_by: row.raised_by,
        raised: iso(Some(row.raised_ts)).unwrap_or_default(),
        probe,
        rung: row.rung,
        rule,
        clears,
        done_button,
    })
}

/// One open card as the Blockers list shows it: what the Tasks table's status reads for a ticket a card holds.
pub fn blocker_card_json(
    db: &Db,
    key: &str,
    row: BlockerRow,
    now: f64,
) -> Result<BlockerJson, Error> {
    let broken_after = stored_int(db, key, PROBE_BROKEN_RUNS_SETTING, PROBE_BROKEN_RUNS)?;
    card_json(db, key, row, broken_after, now)
}

/// Every open card and every open link of the workspace, oldest first.
pub fn blockers_json(db: &Db, key: &str, now: f64) -> Result<Vec<BlockerJson>, Error> {
    let broken_after = stored_int(db, key, PROBE_BROKEN_RUNS_SETTING, PROBE_BROKEN_RUNS)?;
    let mut all: Vec<(f64, BlockerJson)> = Vec::new();
    for row in blockers::open_all(db, key)? {
        all.push((row.raised_ts, card_json(db, key, row, broken_after, now)?));
    }
    for dep in task_deps::open_all(db, key)? {
        let session = record_of(db, key, &dep.slug)?.session;
        all.push((
            dep.declared_ts,
            BlockerJson {
                id: format!("B{}", dep.card_id),
                kind: "wait-task".to_owned(),
                tone: "info".to_owned(),
                slug: dep.slug,
                session,
                name: "wait-task".to_owned(),
                target: Some(dep.on_slug.clone()),
                prose: format!("Waits on {}: {}", dep.on_slug, dep.reason),
                detail: None,
                owner: None,
                raised_by: dep.declared_by,
                raised: iso(Some(dep.declared_ts)).unwrap_or_default(),
                probe: None,
                rung: 0,
                rule: None,
                clears: ClearsJson::new("task", Some(dep.on_slug.clone())),
                done_button: false,
            },
        ));
    }
    all.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
    Ok(all.into_iter().map(|(_, j)| j).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clears(kind: &str, reference: Option<&str>) -> ClearsJson {
        ClearsJson::new(kind, reference.map(str::to_owned))
    }

    #[test]
    fn a_wait_names_its_pull_request_as_o_r_number_and_falls_back_to_the_tasks_own() {
        let url = Some("https://github.com/o/r/pull/7");
        let own = || Some("o/r#3".to_owned());
        assert_eq!(
            wait_clears(&Case::PrChecksDone, url, own()),
            clears("checks", Some("o/r#7"))
        );
        assert_eq!(
            wait_clears(&Case::PrChecksDone, None, own()),
            clears("checks", Some("o/r#3"))
        );
        assert_eq!(
            wait_clears(&Case::PrMerged, None, own()),
            clears("merged", Some("o/r#3"))
        );
        assert_eq!(
            wait_clears(&Case::PrMerged, None, None),
            clears("merged", None)
        );
        assert_eq!(
            wait_clears(&Case::OutsidePrMerged, url, None),
            clears("outside-pr", Some("o/r#7"))
        );
        assert_eq!(
            wait_clears(&Case::Probe("deploy-finished".to_owned()), None, None),
            clears("probe", Some("deploy-finished"))
        );
    }

    #[test]
    fn a_broken_card_clears_by_its_cause_and_an_unknown_cause_only_by_hand() {
        let ann = Some("Ann");
        assert_eq!(
            broken_clears("undeclared-stop", ann),
            clears("declared-or-works", ann)
        );
        assert_eq!(
            broken_clears("provider-refusal", ann),
            clears("declared-or-works", ann)
        );
        assert_eq!(broken_clears("stalled", ann), clears("moves", ann));
        assert_eq!(broken_clears("hung", ann), clears("recovers", ann));
        assert_eq!(
            broken_clears("provider-incident", ann),
            clears("provider", ann)
        );
        assert_eq!(
            broken_clears("local-jobs-overran", ann),
            clears("local-jobs", ann)
        );
        assert_eq!(
            broken_clears("local-jobs-died", ann),
            clears("declared", ann)
        );
        assert_eq!(broken_clears("review-stale", ann), clears("hand", None));
        assert_eq!(broken_clears("dep-unmerged", ann), clears("hand", None));
    }
}
