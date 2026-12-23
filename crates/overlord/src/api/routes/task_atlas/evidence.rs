//! Exact, scoped evidence from the Atlas read transaction. No scheduler reducers or provider reads.

use std::sync::LazyLock;

use overlord_core::time::iso;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, Row, types::ValueRef};

use super::super::conditions::pull_url;
use super::graph::{BlockageIdentity, BuildError, Projection, RecordKind};
use super::model::{
    AtlasAnnotationEvidence, AtlasAnnotationReason, AtlasBinding, AtlasBindingKind, AtlasCase,
    AtlasCondition, AtlasDelivery, AtlasDirection, AtlasOutcome, AtlasPhase, AtlasProvenance,
    AtlasReadRef,
};
use crate::conditions::{catalog, watch};
use crate::config::stored::{PROBE_BROKEN_RUNS, PROBE_BROKEN_RUNS_SETTING};
use crate::idleness::cases::{Case, parse_datetime, parse_timeout, parse_window};
use crate::idleness::readers::is_sha;
use crate::idleness::records::attached_ci_scope_fields;
use crate::store::asks::HANDOFF_WAIT_RECORDS;
use crate::store::blockers::{
    BlockerKind, ORDINARY_SETTLEMENT, WAIT_WAKE_FAILED, WAIT_WAKE_FAILURE,
};
use crate::store::stored::stored_int;

const HANDOFF_WAKE_UNCONFIRMED: &str = "handoff-wake-unconfirmed";

pub(super) fn read(db: &Db, projection: &mut Projection<'_>, now: f64) -> Result<(), BuildError> {
    read_dependencies(db, projection)?;
    read_cards(db, projection)?;
    read_questions(db, projection)?;
    read_delivery(db, projection, now)
}

fn text<'r>(row: &'r Row<'_>, name: &str) -> rusqlite::Result<Option<&'r str>> {
    Ok(match row.get_ref(name)? {
        ValueRef::Text(bytes) => std::str::from_utf8(bytes).ok(),
        _ => None,
    })
}

fn condition(case: AtlasCase, label: &str) -> AtlasCondition {
    AtlasCondition {
        case,
        label: label.to_owned(),
        target: None,
        head: None,
        horizon: None,
    }
}

fn blocker_binding(
    projection: &Projection<'_>,
    domain: &str,
    id: i64,
    kind: AtlasBindingKind,
    condition: AtlasCondition,
    raised: Option<f64>,
    phase: AtlasPhase,
) -> AtlasBinding {
    AtlasBinding {
        binding_key: projection.key(domain, &[&id.to_string()]),
        kind,
        read_ref: Some(projection.blocker_ref(id)),
        condition: Some(condition),
        phase,
        outcome: None,
        raised_at: iso(raised),
        provenance: None,
        ci_refs: Vec::new(),
    }
}

fn annotate_boundary(
    projection: &mut Projection<'_>,
    slug: &str,
    reason: AtlasAnnotationReason,
    read_ref: Option<AtlasReadRef>,
) -> Result<(), BuildError> {
    projection.annotate(
        slug,
        AtlasAnnotationEvidence {
            reason,
            direction: AtlasDirection::Upstream,
            read_ref,
            outcome: None,
            settled_at: None,
            delivery: None,
        },
    )
}

fn add_ticket_wait(
    db: &Db,
    projection: &mut Projection<'_>,
    waiter: &str,
    target: &str,
    id: i64,
    binding: impl FnOnce(&Projection<'_>) -> Result<AtlasBinding, BuildError>,
) -> Result<(), BuildError> {
    if projection.task(target).is_some() {
        let binding = binding(projection)?;
        return projection.add_task_wait(target, waiter, binding);
    }
    let closed = projection.owner_visible(target)
        && db.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM subjects WHERE workspace=?1 AND slug=?2 AND closed_ts IS NOT NULL)",
            (projection.workspace(), target),
            |r| r.get(0),
        )?;
    if closed {
        let read_ref = Some(projection.blocker_ref(id));
        annotate_boundary(
            projection,
            waiter,
            AtlasAnnotationReason::TargetClosedUnsettled,
            read_ref,
        )
    } else {
        // Missing and unauthorized targets are intentionally indistinguishable. A reader must not expose the target.
        annotate_boundary(
            projection,
            waiter,
            AtlasAnnotationReason::UnavailableHold,
            None,
        )
    }
}

fn read_dependencies(db: &Db, projection: &mut Projection<'_>) -> Result<(), BuildError> {
    let mut statement = db.conn().prepare(
        "SELECT d.slug, d.card_id, d.declared_ts,
                CASE WHEN length(CAST(d.on_slug AS BLOB))<=1024 THEN d.on_slug END AS on_slug
           FROM task_deps d JOIN subjects s USING (workspace, slug)
          WHERE d.workspace=?1 AND s.closed_ts IS NULL AND d.resolved_ts IS NULL
          ORDER BY d.card_id",
    )?;
    let mut rows = statement.query([projection.workspace()])?;
    while let Some(row) = rows.next()? {
        let Some(slug) = text(row, "slug")?.filter(|slug| projection.task(slug).is_some()) else {
            continue;
        };
        let Some(id) = row.get::<_, Option<i64>>("card_id")? else {
            annotate_boundary(
                projection,
                slug,
                AtlasAnnotationReason::UnavailableHold,
                None,
            )?;
            continue;
        };
        if !projection.record_visible(RecordKind::Blocker, id) {
            continue;
        }
        let Some(target) = text(row, "on_slug")? else {
            annotate_boundary(
                projection,
                slug,
                AtlasAnnotationReason::UnavailableHold,
                None,
            )?;
            continue;
        };
        add_ticket_wait(db, projection, slug, target, id, |projection| {
            Ok(blocker_binding(
                projection,
                "task_dependency",
                id,
                AtlasBindingKind::TaskDependency,
                condition(AtlasCase::TaskDependency, "Task dependency"),
                row.get("declared_ts")?,
                AtlasPhase::Waiting,
            ))
        })?;
    }
    Ok(())
}

// Payload reads use byte bounds before SQLite hands text to the Rust decoders. In particular probe detail after a
// poll is provider output, not identity; only the attached native CI case has a defined scope in that column.
const CARDS: &str = "SELECT b.id, b.slug, b.raised_ts, b.next_ts,
        CASE WHEN b.name GLOB 'probe:*' AND typeof(b.broken_runs)='integer' AND b.broken_runs>=0
             THEN b.broken_runs END AS broken_runs,
        CASE WHEN length(CAST(b.kind AS BLOB))<=16 THEN b.kind END AS kind,
        CASE WHEN length(CAST(b.name AS BLOB))<=128 THEN b.name END AS name,
        CASE WHEN b.kind IN ('wait','parked') AND length(CAST(b.target AS BLOB))<=8192
             THEN b.target END AS target,
        b.target IS NOT NULL AS has_target,
        b.raised_by='overlord' AS derived,
        b.owner='user' AS user_owned,
        b.owner IS NULL AS no_owner_scope,
        b.detail IS NULL OR (b.checks>0 AND b.last_ts IS NOT NULL) AS no_probe_scope,
        b.detail IS NOT NULL AS has_detail,
        CASE WHEN b.kind='wait' AND b.name='pr-checks-done' AND b.raised_by='overlord'
                  AND length(CAST(b.detail AS BLOB))<=64 THEN b.detail END AS ci_detail
      FROM blockers b JOIN subjects s USING (workspace, slug)
     WHERE b.workspace=?1 AND s.closed_ts IS NULL AND b.cleared_ts IS NULL
     ORDER BY b.id";

struct Card<'a> {
    id: i64,
    slug: &'a str,
    kind: BlockerKind,
    name: &'a str,
    target: Option<&'a str>,
    raised: Option<f64>,
    next: Option<f64>,
    broken_runs: i64,
    head: Option<&'a str>,
    shareable_probe: bool,
}

fn read_cards(db: &Db, projection: &mut Projection<'_>) -> Result<(), BuildError> {
    let mut statement = db.conn().prepare(CARDS)?;
    let mut rows = statement.query([projection.workspace()])?;
    let mut broken_after = None;
    while let Some(row) = rows.next()? {
        let Some(slug) = text(row, "slug")?.filter(|slug| projection.task(slug).is_some()) else {
            continue;
        };
        let id = row.get("id")?;
        if !projection.record_visible(RecordKind::Blocker, id) {
            continue;
        }
        let Some(kind) = text(row, "kind")?.and_then(BlockerKind::parse) else {
            annotate_boundary(
                projection,
                slug,
                AtlasAnnotationReason::UnavailableHold,
                None,
            )?;
            continue;
        };
        let name = text(row, "name")?.unwrap_or_default();
        match kind {
            BlockerKind::Rule | BlockerKind::BrokenInfra | BlockerKind::BrokenAgent => {
                // Delivery alerts are themselves derived from the exact receipts read below. They may outlive
                // reassignment or pruning temporarily and cannot be used as evidence in their own right.
                if kind == BlockerKind::BrokenInfra
                    && matches!(name, WAIT_WAKE_FAILED | HANDOFF_WAKE_UNCONFIRMED)
                {
                    continue;
                }
                let read_ref = Some(projection.blocker_ref(id));
                if kind == BlockerKind::BrokenAgent
                    && name == crate::idleness::gate::UNDECLARED_STOP
                {
                    annotate_boundary(
                        projection,
                        slug,
                        AtlasAnnotationReason::UnavailableHold,
                        read_ref,
                    )?;
                } else {
                    projection.annotate(
                        slug,
                        AtlasAnnotationEvidence {
                            reason: AtlasAnnotationReason::Warning,
                            direction: AtlasDirection::None,
                            read_ref,
                            outcome: None,
                            settled_at: None,
                            delivery: None,
                        },
                    )?;
                }
                continue;
            }
            BlockerKind::Wait | BlockerKind::Parked => {}
        }
        let target = text(row, "target")?;
        let derived = row.get("derived")?;
        let ci_detail = text(row, "ci_detail")?;
        if (target.is_none() && row.get("has_target")?)
            || (derived
                && name == "pr-checks-done"
                && kind == BlockerKind::Wait
                && ci_detail.is_none()
                && row.get("has_detail")?)
        {
            annotate_boundary(
                projection,
                slug,
                AtlasAnnotationReason::UnavailableHold,
                None,
            )?;
            continue;
        }
        let attached_ci = attached_ci_scope_fields(kind, name, derived, ci_detail);
        let target = if let Some(scope) = attached_ci {
            match attached_target(db, projection.workspace(), slug, scope, target)? {
                Some(AttachedTarget::Current { exact_destination }) => {
                    target.filter(|_| exact_destination)
                }
                Some(AttachedTarget::Superseded) => continue,
                None => {
                    annotate_boundary(
                        projection,
                        slug,
                        AtlasAnnotationReason::UnavailableHold,
                        None,
                    )?;
                    continue;
                }
            }
        } else {
            target
        };
        let broken_runs: Option<i64> = row.get("broken_runs")?;
        if name.starts_with("probe:") && broken_runs.is_none() {
            let read_ref = Some(projection.blocker_ref(id));
            annotate_boundary(
                projection,
                slug,
                AtlasAnnotationReason::UnavailableHold,
                read_ref,
            )?;
            continue;
        }
        let card = Card {
            id,
            slug,
            kind,
            name,
            target,
            raised: row.get("raised_ts")?,
            next: row.get("next_ts")?,
            broken_runs: broken_runs.unwrap_or_default(),
            head: attached_ci
                .map(|(_, head)| head)
                .filter(|head| is_sha(head)),
            shareable_probe: kind == BlockerKind::Wait
                && !derived
                && row.get("no_owner_scope")?
                && row.get("no_probe_scope")?,
        };
        let manual_park = kind == BlockerKind::Parked
            && name == "parked"
            && target.is_none()
            && row.get::<_, Option<bool>>("user_owned")? == Some(true);
        add_card(db, projection, &card, manual_park, &mut broken_after)?;
    }
    Ok(())
}

enum AttachedTarget {
    Current { exact_destination: bool },
    Superseded,
}

fn attached_target(
    db: &Db,
    workspace: &str,
    slug: &str,
    (slot, head): (i64, &str),
    target: Option<&str>,
) -> Result<Option<AttachedTarget>, BuildError> {
    let pr = target.and_then(canonical_pull);
    let params = (
        workspace,
        slug,
        slot,
        pr.as_ref().map(|(repo, _)| repo.as_str()),
        pr.as_ref().map(|(_, number)| *number),
        head,
    );
    // A transfer moves the sole link, but leaves the old slot's PR and cancellation intact.
    // Only that exact cancelled attachment can prove supersession without the owning link.
    let mut statement = db.conn().prepare_cached(
        "SELECT s.state='cancelled' OR s.head_sha<>?6 OR (l.checks_head IS NOT NULL AND l.checks_head<>?6),
                COALESCE(lower(s.repo)=lower(?4) AND s.pr=?5, 0)
           FROM merge_slot s LEFT JOIN task_links l
             ON l.workspace=s.workspace AND l.slot_no=s.slot_no AND l.slug=s.slug
                AND l.repo=lower(s.repo) AND l.pr=s.pr
          WHERE s.workspace=?1 AND s.slug=?2 AND s.slot_no=?3
            AND (l.link_id IS NOT NULL OR (s.state='cancelled' AND s.pr IS NOT NULL
                 AND (?5 IS NULL OR (lower(s.repo)=lower(?4) AND s.pr=?5))))",
    )?;
    Ok(statement
        .query_row(params, |row| {
            if row.get(0)? {
                Ok(AttachedTarget::Superseded)
            } else {
                Ok(AttachedTarget::Current {
                    exact_destination: row.get(1)?,
                })
            }
        })
        .optional()?)
}

fn add_card(
    db: &Db,
    projection: &mut Projection<'_>,
    card: &Card<'_>,
    manual_park: bool,
    broken_after: &mut Option<i64>,
) -> Result<(), BuildError> {
    if card.name == watch::TICKET_CLOSED_CARD {
        let Some(target) = watch::ticket_closed_target(card.target) else {
            return annotate_boundary(
                projection,
                card.slug,
                AtlasAnnotationReason::UnavailableHold,
                None,
            );
        };
        return add_ticket_wait(db, projection, card.slug, &target, card.id, |projection| {
            let phase = probe_phase(db, projection.workspace(), card, broken_after)?;
            Ok(blocker_binding(
                projection,
                "blocker",
                card.id,
                AtlasBindingKind::TicketClosedWatch,
                condition(AtlasCase::TicketClosed, "Ticket closed"),
                card.raised,
                phase,
            ))
        });
    }
    let evidence = if let Some(name) = card
        .name
        .strip_prefix("probe:")
        .filter(|name| !name.is_empty())
    {
        read_probe(db, projection.workspace(), card, name, broken_after)?
    } else if manual_park {
        Some((condition(AtlasCase::Parked, "Parked"), AtlasPhase::Waiting))
    } else if card.kind == BlockerKind::Wait {
        native_condition(card)
    } else {
        None
    };
    let Some((condition, phase)) = evidence else {
        let read_ref = Some(projection.blocker_ref(card.id));
        return annotate_boundary(
            projection,
            card.slug,
            AtlasAnnotationReason::UnavailableHold,
            read_ref,
        );
    };
    let shareable_url = (condition.case == AtlasCase::CatalogPrMerged
        && card.shareable_probe
        && card.next.is_some_and(f64::is_finite))
    .then(|| condition.target.clone())
    .flatten();
    let identity = shareable_url
        .as_deref()
        .map_or(BlockageIdentity::Record, |url| {
            BlockageIdentity::CatalogPrMerge { url }
        });
    // Native merge waits only follow links of the waiting ticket; catalog and outside-PR watches follow the PR.
    let required_owner = (condition.case == AtlasCase::PrMerged).then_some(card.slug);
    let provenance = pull_provenance(db, projection, condition.target.as_deref(), required_owner)?;
    let mut binding = blocker_binding(
        projection,
        "blocker",
        card.id,
        AtlasBindingKind::Blockage,
        condition,
        card.raised,
        phase,
    );
    binding.provenance = provenance;
    projection.add_blockage(card.slug, identity, binding)
}

fn probe_phase(
    db: &Db,
    workspace: &str,
    card: &Card<'_>,
    broken_after: &mut Option<i64>,
) -> Result<AtlasPhase, BuildError> {
    let threshold = if let Some(value) = *broken_after {
        value
    } else {
        let value = stored_int(db, workspace, PROBE_BROKEN_RUNS_SETTING, PROBE_BROKEN_RUNS)?;
        *broken_after = Some(value);
        value
    };
    Ok(if card.next.is_none_or(|value| !value.is_finite()) {
        AtlasPhase::Unarmed
    } else if card.broken_runs >= threshold {
        AtlasPhase::Broken
    } else {
        AtlasPhase::Watching
    })
}

fn read_probe(
    db: &Db,
    workspace: &str,
    card: &Card<'_>,
    name: &str,
    broken_after: &mut Option<i64>,
) -> Result<Option<(AtlasCondition, AtlasPhase)>, BuildError> {
    if let Some(tool) = catalog::tool(name) {
        let mut args = watch::args_of(card.target);
        if args.len() != tool.params.len() || tool.params.iter().any(|key| !args.contains_key(*key))
        {
            return Ok(None);
        }
        let mut evidence = condition(
            match name {
                "pr-merged" => AtlasCase::CatalogPrMerged,
                "release-tag-exists" => AtlasCase::ReleaseTag,
                _ => AtlasCase::Probe,
            },
            tool.title,
        );
        if name == "pr-merged" {
            let Some(url) = args.remove("pr") else {
                return Ok(None);
            };
            if canonical_pull(&url).is_some() {
                evidence.target = Some(url);
            } else if pull_url(url.trim()).is_none() {
                return Ok(None);
            }
            // An alternate spelling the reader can use is still an exact B hold, but not a shareable destination.
        } else if name == "release-tag-exists"
            && let (Some(repo), Some(tag)) = (args.get("repo"), args.get("tag"))
            && crate::github_broker::valid_repo(repo)
            && (1..=255).contains(&tag.len())
            && tag
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._/-".contains(&b))
        {
            evidence.target = Some(format!("{repo} · {tag}"));
        }
        return Ok(Some((
            evidence,
            probe_phase(db, workspace, card, broken_after)?,
        )));
    }
    // Only the decision word is needed. The stored probe loader also reads its script, params, and review prose.
    let review: Option<i64> = db
        .conn()
        .query_row(
            "SELECT CASE state WHEN 'accepted' THEN 1 WHEN 'rejected' THEN 2 ELSE 0 END
           FROM probes WHERE workspace=?1 AND name=?2 AND purpose<>'lens'",
            (workspace, name),
            |row| row.get(0),
        )
        .optional()?;
    let phase = match review {
        Some(1) => probe_phase(db, workspace, card, broken_after)?,
        Some(2) => AtlasPhase::Broken,
        Some(_) => AtlasPhase::PendingReview,
        None => return Ok(None),
    };
    Ok(Some((
        condition(AtlasCase::Probe, "Condition watch"),
        phase,
    )))
}

/// The exact canonical URL is also the condition endpoint's argument. The pull reader chooses the same daemon App
/// repository installation (or the same account fallback) for it, and its train fallback is keyed by workspace and
/// this URL lowercased. The catalog script reads only that pull state, not the waiter, card role, head, slot or clock.
/// Do not canonicalize alternate paths, numeric spellings or repository casing into a shared key.
fn canonical_pull(url: &str) -> Option<(String, i64)> {
    let (repo, number) = pull_url(url)?;
    let spelling = url.rsplit_once('/')?.1;
    if spelling.starts_with('0')
        || !spelling.bytes().all(|b| b.is_ascii_digit())
        || !crate::github_broker::valid_repo(&repo)
    {
        return None;
    }
    Some((repo, i64::try_from(number).ok()?))
}

fn canonical_run(url: &str) -> bool {
    url.strip_prefix("https://github.com/")
        .and_then(|url| url.split_once("/actions/runs/"))
        .is_some_and(|(repo, run)| {
            crate::github_broker::valid_repo(repo)
                && !run.starts_with('0')
                && run.bytes().all(|b| b.is_ascii_digit())
                && run.parse::<u64>().is_ok()
        })
}

fn pull_provenance(
    db: &Db,
    projection: &Projection<'_>,
    url: Option<&str>,
    required_owner: Option<&str>,
) -> Result<Option<AtlasProvenance>, BuildError> {
    let Some((repo, number)) = url.and_then(canonical_pull) else {
        return Ok(None);
    };
    let repo = repo.to_ascii_lowercase();
    let mut statement = db.conn().prepare_cached(
        "SELECT s.slug, s.id FROM task_links l JOIN subjects s USING (workspace, slug)
          WHERE l.workspace=?1 AND l.repo=?2 AND l.pr=?3 AND l.seen_ts>=s.created_ts
            AND (?4 IS NULL OR l.slug=?4)
            AND length(CAST(s.slug AS BLOB)) BETWEEN 1 AND 1024
            AND length(CAST(s.id AS BLOB)) BETWEEN 1 AND 128",
    )?;
    let mut rows = statement.query((projection.workspace(), &repo, number, required_owner))?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let Some(slug) = text(row, "slug")?.filter(|slug| projection.owner_visible(slug)) else {
        return Ok(None);
    };
    Ok(text(row, "id")?
        .filter(|id| !id.chars().any(char::is_control))
        .map(|id| AtlasProvenance {
            owner: projection.task_ref(slug, id),
            // The common owner reader uses the stored repository spelling, not the wait's condition spelling.
            url: format!("https://github.com/{repo}/pull/{number}"),
        }))
}

fn native_condition(card: &Card<'_>) -> Option<(AtlasCondition, AtlasPhase)> {
    let case = Case::parse(card.name).ok()?;
    let target = card.target;
    let (case, label, public_target, horizon) = match case {
        Case::PrChecksDone | Case::PrMerged => {
            let public_target = match target {
                Some(url) => Some(url).filter(|url| canonical_pull(url).is_some()),
                None => None,
            };
            if target.is_some() && public_target.is_none() {
                return None;
            }
            if case == Case::PrChecksDone {
                (
                    AtlasCase::PrChecksDone,
                    "Pull request checks done",
                    public_target,
                    None,
                )
            } else {
                (
                    AtlasCase::PrMerged,
                    "Pull request merged",
                    public_target,
                    None,
                )
            }
        }
        Case::TrunkChecksDone | Case::OutsidePrMerged => {
            let url = target.filter(|url| canonical_pull(url).is_some())?;
            if case == Case::TrunkChecksDone {
                (
                    AtlasCase::TrunkChecksDone,
                    "Trunk checks done",
                    Some(url),
                    None,
                )
            } else {
                (
                    AtlasCase::OutsidePrMerged,
                    "Outside pull request merged",
                    Some(url),
                    None,
                )
            }
        }
        Case::RunDone => (
            AtlasCase::RunDone,
            "Actions run done",
            Some(target.filter(|url| canonical_run(url))?),
            None,
        ),
        Case::NodeOnline => {
            target.filter(|node| !node.trim().is_empty())?;
            (AtlasCase::NodeOnline, "Node online", None, None)
        }
        Case::OverlordLive => (
            AtlasCase::OverlordLive,
            "Overlord release live",
            Some(target.filter(|sha| is_sha(sha))?),
            None,
        ),
        Case::DatetimeReached => (
            AtlasCase::DatetimeReached,
            "Scheduled time reached",
            None,
            iso(Some(parse_datetime(target?).ok()?)),
        ),
        Case::WindowOpened => {
            parse_window(target?).ok()?;
            (
                AtlasCase::WindowOpened,
                "Time window opens",
                None,
                iso(card.next),
            )
        }
        Case::Timeout => {
            parse_timeout(target?).ok()?;
            (AtlasCase::Timeout, "Timeout elapsed", None, iso(card.next))
        }
        Case::LocalJobsDone => (AtlasCase::LocalJobsDone, "Local work settled", None, None),
        Case::SlackReply => {
            let after = crate::slack_reply::recorded_watch_after(target?)?;
            (AtlasCase::SlackReply, "Slack reply", None, Some(after))
        }
        Case::Probe(_) => return None,
    };
    let phase = if matches!(
        case,
        AtlasCase::DatetimeReached | AtlasCase::WindowOpened | AtlasCase::Timeout
    ) && card.next.is_none_or(|value| !value.is_finite())
    {
        AtlasPhase::Unarmed
    } else {
        AtlasPhase::Waiting
    };
    let mut evidence = condition(case, label);
    evidence.target = public_target.map(str::to_owned);
    evidence.head = card.head.map(str::to_owned);
    evidence.horizon = horizon;
    Some((evidence, phase))
}

fn read_questions(db: &Db, projection: &mut Projection<'_>) -> Result<(), BuildError> {
    let mut statement = db.conn().prepare(HANDOFF_WAIT_RECORDS)?;
    let mut rows = statement.query([projection.workspace()])?;
    while let Some(row) = rows.next()? {
        let Some(slug) = text(row, "slug")? else {
            continue;
        };
        let Some(task) = projection.task(slug) else {
            continue;
        };
        let id = row.get("id")?;
        if !projection.record_visible(RecordKind::Question, id)
            || task.incarnation != row.get::<_, i64>("incarnation")?
        {
            continue;
        }
        let pending: bool = row.get("pending")?;
        let pending_reader = pending && row.get::<_, bool>("current_main")?;
        let (phase, label) = if pending {
            (AtlasPhase::PendingAnswer, "Main question")
        } else {
            (AtlasPhase::Dispatching, "Delivering answer")
        };
        let binding = AtlasBinding {
            binding_key: projection.key("question", &[&id.to_string()]),
            kind: AtlasBindingKind::Blockage,
            read_ref: if pending_reader {
                projection.question_ref(id)
            } else {
                None
            },
            condition: Some(condition(AtlasCase::Question, label)),
            phase,
            outcome: None,
            raised_at: iso(row.get("created_ts")?),
            provenance: None,
            ci_refs: Vec::new(),
        };
        projection.add_blockage(slug, BlockageIdentity::Record, binding)?;
    }
    Ok(())
}

// Active receipts and recent results of the exact current assignment, not a reconstruction from woken_ts.
// A receipt may be present after card deletion, dependency redeclaration, or reassignment; none of those receipts
// can annotate the replacement. The associated reader only displays open B/Qs, so receipts get no reader ref.
static OUTBOX: LazyLock<String> = LazyLock::new(|| {
    let receipt = |source: &str, alert: &str| {
        format!(
    "SELECT w.slug AS slug, w.card_id AS card_id, w.state AS state, {alert} AS alert_id,
        COALESCE(b.cleared_ts,d.resolved_ts) AS settled,
        CASE WHEN substr(CAST(COALESCE(b.outcome,d.outcome) AS BLOB),1,9)=CAST('cleared: ' AS BLOB)
             THEN 'cleared'
             WHEN length(CAST(COALESCE(b.outcome,d.outcome) AS BLOB))<=32
             THEN COALESCE(b.outcome,d.outcome) END AS outcome,
        d.on_slug,
        COALESCE(b.name=?3, 0) AS ticket_watch,
        CASE WHEN b.name=?3 AND length(CAST(b.target AS BLOB))<=8192 THEN b.target END AS watch_target,
        b.target IS NOT NULL AS watch_has_target,
        COALESCE(b.tracked_probe_wake AND b.cleared_by<>'overlord', 0) AS managed_manual_clear
      FROM {source}
      CROSS JOIN subjects s ON s.workspace=w.workspace AND s.slug=w.slug AND s.session=w.session
      CROSS JOIN ticket_assignments a ON a.workspace=w.workspace AND a.slug=w.slug
           AND a.incarnation=w.incarnation AND a.epoch=w.epoch
      LEFT JOIN sessions holder ON holder.workspace=w.workspace AND holder.name=w.session
      LEFT JOIN blockers b ON b.workspace=w.workspace AND b.slug=w.slug AND b.id=w.card_id
           AND b.kind IN ('wait','parked') AND b.cleared_ts IS NOT NULL
           AND (NOT b.tracked_probe_wake OR b.managed_clear_epoch=a.epoch)
      LEFT JOIN task_deps d ON d.workspace=w.workspace AND d.slug=w.slug AND d.card_id=w.card_id
           AND d.resolved_ts IS NOT NULL AND EXISTS (SELECT 1 FROM subjects prerequisite
               WHERE prerequisite.workspace=d.workspace AND prerequisite.slug=d.on_slug)
     WHERE w.workspace=?1 AND s.closed_ts IS NULL AND (b.id IS NOT NULL OR d.card_id IS NOT NULL)"
    )
    };
    // Seek the workspace's active partial index. For terminal receipts the timestamp index is global;
    // seek the workspace prefix of the session index instead and apply the time bounds within that scope.
    let active = receipt("task_link_wakes w INDEXED BY task_link_wakes_hold", "NULL");
    let terminal = receipt("task_link_wakes w INDEXED BY wait_wake_session", "NULL");
    // Walk the workspace's open-alert index once, then look up each matching wake by its primary key.
    // The integer lookup is only a candidate: the alert must contain the exact canonical card id text.
    let failed = receipt(
        "blockers alert INDEXED BY blockers_open
         CROSS JOIN task_link_wakes w NOT INDEXED ON w.card_id=CAST(alert.target AS INTEGER)
          AND w.workspace=alert.workspace AND w.slug=alert.slug
          AND CAST(w.card_id AS TEXT)=alert.target",
        "alert.id",
    );
    format!(
        "{active}
           AND w.state IN ('pending','claimed') AND w.deadline>?4
         UNION ALL
         {terminal}
           AND w.terminal_ts>=?2 AND w.terminal_ts>=COALESCE(holder.last_activity_ts,?2)
           AND NOT COALESCE(({ORDINARY_SETTLEMENT} AND {WAIT_WAKE_FAILURE}), 0)
         UNION ALL
         {failed}
           AND alert.workspace=?1 AND alert.cleared_ts IS NULL
           AND alert.name=?5 AND alert.kind='broken-infra'
           AND {ORDINARY_SETTLEMENT} AND {WAIT_WAKE_FAILURE}
         ORDER BY card_id, alert_id"
    )
});

#[test]
#[allow(clippy::unwrap_used)]
fn failed_wakes_read_open_alerts_once_and_seek_each_link_wake_by_id() {
    let db = overlord_db::testdb();
    let mut statement = db
        .conn()
        .prepare(&format!("EXPLAIN QUERY PLAN {}", *OUTBOX))
        .unwrap();
    let plan = statement
        .query_map(
            ("/synthetic", 0.0, "ticket-closed", 1.0, "wait-wake-failed"),
            |r| r.get::<_, String>(3),
        )
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    let wakes: Vec<_> = plan
        .iter()
        .map(String::as_str)
        .filter(|line| line.starts_with("SEARCH w ") || line.starts_with("SCAN w "))
        .collect();
    assert_eq!(wakes.len(), 3, "{plan:?}");
    for seek in [
        "SEARCH w USING INDEX task_link_wakes_hold (workspace=?)",
        "SEARCH w USING INDEX wait_wake_session (workspace=?)",
        "SEARCH w USING INTEGER PRIMARY KEY (rowid=?)",
    ] {
        assert!(wakes.contains(&seek), "{seek}: {plan:?}");
    }
    assert_eq!(
        plan.iter()
            .filter(|line| line.starts_with("SEARCH alert ") || line.starts_with("SCAN alert "))
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["SEARCH alert USING INDEX blockers_open (workspace=?)"],
        "{plan:?}"
    );
}

// For outstanding Main failures start from the existing indexed open alerts. Never walk old cleared alerts or
// turn a retained answer without a current failure alert into an outstanding delivery problem.
const HANDOFF_RECEIPTS: &str = "SELECT t.slug AS slug, a.id AS ask_id, a.answered_ts AS answered_ts,
           a.state AS state, NULL AS alert_id
      FROM asks a JOIN ticket_assignments t ON t.incarnation=a.handoff_incarnation AND t.epoch=a.handoff_epoch
      JOIN subjects s ON s.workspace=t.workspace AND s.slug=t.slug
      LEFT JOIN sessions holder ON holder.workspace=t.workspace AND holder.name=s.session
     WHERE t.workspace=?1 AND s.closed_ts IS NULL AND a.kind='question' AND a.state IN ('answered','cancelled')
       AND a.handoff_sent_ts IS NOT NULL AND a.handoff_wake_accepted_ts IS NOT NULL
       AND a.answered_ts>=MAX(?2,COALESCE(holder.last_activity_ts,?2))
     UNION ALL
     SELECT f.slug, a.id, a.answered_ts, a.state, b.id AS alert_id
       FROM blockers b JOIN unconfirmed_handoff_wakes f
         ON f.workspace=b.workspace AND f.slug=b.slug AND f.ask_id=CAST(b.target AS INTEGER)
          AND CAST(f.ask_id AS TEXT)=b.target
       JOIN asks a ON a.id=f.ask_id
      WHERE b.workspace=?1 AND b.name=?3 AND b.kind='broken-infra' AND b.cleared_ts IS NULL
        AND a.kind='question' AND a.state IN ('answered','cancelled')
     ORDER BY ask_id, alert_id";

fn read_delivery(db: &Db, projection: &mut Projection<'_>, now: f64) -> Result<(), BuildError> {
    // The writer normally prunes after seven days; don't surface a settled ledger if pruning has not run.
    let since = now - 7.0 * 24.0 * 3600.0;
    let mut statement = db.conn().prepare_cached(&OUTBOX)?;
    let mut rows = statement.query((
        projection.workspace(),
        since,
        watch::TICKET_CLOSED_CARD,
        now,
        WAIT_WAKE_FAILED,
    ))?;
    let mut shown_wake = None;
    while let Some(row) = rows.next()? {
        let Some(slug) = text(row, "slug")?.filter(|slug| projection.task(slug).is_some()) else {
            continue;
        };
        let id = row.get("card_id")?;
        if shown_wake == Some(id)
            || !projection.record_visible(RecordKind::Blocker, id)
            || text(row, "on_slug")?.is_some_and(|target| !projection.owner_visible(target))
        {
            continue;
        }
        let outcome = text(row, "outcome")?.and_then(outcome);
        if row.get::<_, bool>("ticket_watch")? {
            // The watch stores only a slug. Timestamps cannot fence a closure receipt to
            // the target incarnation. An exact managed manual clear is about its own card.
            if outcome != Some(AtlasOutcome::Cleared)
                || !row.get::<_, bool>("managed_manual_clear")?
            {
                continue;
            }
            let target = text(row, "watch_target")?;
            if (target.is_none() && row.get::<_, bool>("watch_has_target")?)
                || watch::ticket_closed_target(target)
                    .is_some_and(|target| !projection.owner_visible(&target))
            {
                continue;
            }
        }
        if let Some(alert) = row.get::<_, Option<i64>>("alert_id")?
            && !projection.record_visible(RecordKind::Blocker, alert)
        {
            continue;
        }
        let delivery = match text(row, "state")? {
            Some("pending" | "claimed") => AtlasDelivery::Pending,
            Some("accepted") => AtlasDelivery::Accepted,
            Some("unconfirmed") => AtlasDelivery::Unconfirmed,
            Some("expired") => AtlasDelivery::Expired,
            Some("ineligible") => AtlasDelivery::Ineligible,
            _ => continue,
        };
        annotate_delivery(projection, slug, delivery, outcome, row.get("settled")?)?;
        shown_wake = Some(id);
    }
    let mut statement = db.conn().prepare_cached(HANDOFF_RECEIPTS)?;
    let mut rows = statement.query((projection.workspace(), since, HANDOFF_WAKE_UNCONFIRMED))?;
    let mut shown = None;
    while let Some(row) = rows.next()? {
        let Some(slug) = text(row, "slug")?.filter(|slug| projection.task(slug).is_some()) else {
            continue;
        };
        let id = row.get("ask_id")?;
        if shown == Some(id) || !projection.record_visible(RecordKind::Question, id) {
            continue;
        }
        let delivery = match row.get::<_, Option<i64>>("alert_id")? {
            Some(alert) if projection.record_visible(RecordKind::Blocker, alert) => {
                AtlasDelivery::Unconfirmed
            }
            Some(_) => continue,
            None => AtlasDelivery::Accepted,
        };
        shown = Some(id);
        let outcome = match text(row, "state")? {
            Some("answered") => Some(AtlasOutcome::Answered),
            Some("cancelled") => Some(AtlasOutcome::Dismissed),
            _ => None,
        };
        annotate_delivery(projection, slug, delivery, outcome, row.get("answered_ts")?)?;
    }
    Ok(())
}

fn annotate_delivery(
    projection: &mut Projection<'_>,
    slug: &str,
    delivery: AtlasDelivery,
    outcome: Option<AtlasOutcome>,
    settled_at: Option<f64>,
) -> Result<(), BuildError> {
    projection.annotate(
        slug,
        AtlasAnnotationEvidence {
            reason: AtlasAnnotationReason::Delivery,
            direction: AtlasDirection::None,
            read_ref: None,
            outcome,
            settled_at: iso(settled_at),
            delivery: Some(delivery),
        },
    )
}

fn outcome(word: &str) -> Option<AtlasOutcome> {
    Some(match word {
        "passed" => AtlasOutcome::Passed,
        "failed" => AtlasOutcome::Failed,
        "rejected" => AtlasOutcome::Rejected,
        "merged" => AtlasOutcome::Merged,
        "closed" => AtlasOutcome::Closed,
        "expired" => AtlasOutcome::Expired,
        "cant-hold" => AtlasOutcome::CantHold,
        "live" => AtlasOutcome::Live,
        "online" => AtlasOutcome::Online,
        "reached" => AtlasOutcome::Reached,
        "opened" => AtlasOutcome::Opened,
        "settled" => AtlasOutcome::Settled,
        "died" => AtlasOutcome::Died,
        "elapsed" => AtlasOutcome::Elapsed,
        "held" => AtlasOutcome::Held,
        "missing" => AtlasOutcome::Missing,
        "head-moved" => AtlasOutcome::HeadMoved,
        "Slack reply arrived" => AtlasOutcome::ReplyReceived,
        "cleared" => AtlasOutcome::Cleared,
        _ => return None,
    })
}
