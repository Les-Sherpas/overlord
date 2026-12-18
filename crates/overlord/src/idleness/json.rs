//! The Blockers list as the API shows it: every open card and every open task link, oldest first, in one shape.

use overlord_core::Error;
use overlord_core::state::iso;
use overlord_db::Db;
use serde::Serialize;

use super::cases::Case;
use overlord_core::guard::Rule;

use crate::config::stored::{PROBE_BROKEN_RUNS, PROBE_BROKEN_RUNS_SETTING};
use crate::guard::rule_grants::{self, RuleGrant, switch_id, switched_on};
use crate::store::blockers::{self, BlockerKind, BlockerRow};
use crate::store::stored::stored_int;
use crate::store::task_deps;
use crate::store::tickets::record_of;

/// One entry of the Blockers list: a `blockers` card, or an open `task_deps` link drawn as a blue card.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct BlockerJson {
    /// `B12` for a card, `D:<slug>:<on_slug>` for a link.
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
    pub description: String,
    pub script: String,
    pub checks: i64,
    /// Its last runs failed to run: `idleness.probe-broken-runs` in a row.
    pub broken: bool,
    /// RFC 3339; null when no run is due.
    #[schema(required = true)]
    pub next: Option<String>,
}

fn tone(kind: BlockerKind, broken_probe: bool) -> &'static str {
    match kind {
        BlockerKind::Wait if broken_probe => "warn",
        BlockerKind::Wait | BlockerKind::Parked => "info",
        BlockerKind::Rule => "warn",
        BlockerKind::BrokenInfra | BlockerKind::BrokenAgent => "danger",
    }
}

fn card_json(
    db: &Db,
    key: &str,
    row: BlockerRow,
    broken_after: i64,
    now: f64,
) -> Result<BlockerJson, Error> {
    let session = record_of(db, key, &row.slug)?.session;
    let (name, probe) = match (row.kind, Case::parse(&row.name)) {
        (BlockerKind::Wait, Ok(case)) => {
            let probe = match &case {
                Case::Probe(p) => blockers::probe(db, key, p)?.map(|stored| ProbeJson {
                    name: stored.name,
                    description: stored.description,
                    script: stored.script,
                    checks: row.checks,
                    broken: row.broken_runs >= broken_after,
                    next: iso(row.next_ts),
                }),
                _ => None,
            };
            (case.slug(), probe)
        }
        _ => (row.name.clone(), None),
    };
    let broken = probe.as_ref().is_some_and(|p| p.broken);
    let rule = match (row.kind, Rule::parse(&row.name)) {
        (BlockerKind::Rule, Some(rule)) => Some(RuleSwitchJson {
            setting: switch_id(rule),
            label: rule.label().to_owned(),
            on: switched_on(db, key, rule)?,
            grants: rule_grants::live(db, key, Some(&row.raised_by), now)?
                .into_iter()
                .filter(|g| g.rule == rule.as_str())
                .collect(),
        }),
        _ => None,
    };
    Ok(BlockerJson {
        id: format!("B{}", row.id),
        kind: row.kind.as_str().to_owned(),
        tone: tone(row.kind, broken).to_owned(),
        slug: row.slug,
        session,
        name,
        target: row.target,
        prose: row.prose,
        detail: row.detail,
        owner: row.owner,
        raised_by: row.raised_by,
        raised: iso(Some(row.raised_ts)).unwrap_or_default(),
        probe,
        rung: row.rung,
        rule,
    })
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
                id: format!("D:{}:{}", dep.slug, dep.on_slug),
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
            },
        ));
    }
    all.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
    Ok(all.into_iter().map(|(_, j)| j).collect())
}
