//! What a slot's head's checks say, and what the merge flow does with it: a red or unfinished head is never marked
//! ready (`ready_refusal`), a ready slot whose head turns red goes back to `preparing` (`slots::settlement`), a review is
//! dispatched only for a green head and a review running on a head that turns red is cancelled (`head_checks`, read by
//! `reviewer::requests`), and the supervisor and the task table read the red checks the passes last recorded on the
//! slot's link (`record_ci`, `slot_ci`, `store::task_link_checks`).
//!
//! The checks are GitHub's `statusCheckRollup` of the pull request's head (`gh::PrView::ci`): check runs and commit
//! statuses alike, GitHub Actions' `pr / <job>` among them. A head with no check at all is neither red nor
//! pending: a repository without CI is not blocked. Every check is stored; `merge.ignored-checks` applies as they are
//! read (`gating_checks`).

use overlord_core::Error;
use overlord_core::github::{CheckState, Ci, CiCheck, PrChecks, RollupItem, check_reads, ci_of};
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

use super::facts::glob_match;
use super::gh::ignored_checks;
use super::slots::Slot;
use crate::sha::short;
use crate::store::task_link_checks::{LinkCheck, checks_head, checks_of, record};
use crate::store::task_links::link_of_slot;

/// The checks the slot pass last read on the slot's pull request.
#[derive(Debug, Clone, PartialEq)]
pub struct SlotCi {
    /// The head those checks were read on.
    pub head: Option<String>,
    /// The checks that failed on `head`; empty when none did.
    pub red: Vec<CiCheck>,
    /// How many checks still ran on `head`.
    pub pending: i64,
    /// When `head` was first read red.
    pub red_since: Option<f64>,
    /// When the last of `head`'s checks came to say what it says: when a head whose checks all finished finished.
    pub settled_since: Option<f64>,
    /// The head the slot was marked ready on over its red checks (`merge_update` with `ci_override`).
    pub override_head: Option<String>,
    /// The names of the checks that were red then: the only ones the override covers.
    pub override_checks: Vec<String>,
}

impl SlotCi {
    /// The checks an override covers on `head`: those red when the slot was marked ready over them on that very head;
    /// none on any other head.
    pub fn covered_on(&self, head: &str) -> &[String] {
        if self.override_head.as_deref() == Some(head) {
            &self.override_checks
        } else {
            &[]
        }
    }

    /// The failed checks the flow acts on: those read on `head` itself that no override on it covers. A check the
    /// override did not name turning red counts.
    pub fn red_on(&self, head: &str) -> Vec<CiCheck> {
        if self.head.as_deref() != Some(head) {
            return Vec::new();
        }
        uncovered(&self.red, self.covered_on(head))
    }
}

/// The checks of `red` whose name `covered` does not hold.
pub fn uncovered(red: &[CiCheck], covered: &[String]) -> Vec<CiCheck> {
    red.iter()
        .filter(|c| !covered.contains(&c.name))
        .cloned()
        .collect()
}

fn names_of(text: Option<&str>) -> Vec<String> {
    text.and_then(|t| serde_json::from_str(t).ok())
        .unwrap_or_default()
}

/// Whether a check named `name` matches one of `ignored` (`merge.ignored-checks`, lowercased, `gh::ignored_checks`).
pub fn is_ignored(ignored: &[String], name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ignored.iter().any(|p| glob_match(p, &name))
}

/// The checks of link `link_id`'s head that gate it, as last read: every one whose name matches none of
/// `merge.ignored-checks`. `None` when none was read.
pub fn gating_checks(
    db: &Db,
    key: &str,
    link_id: i64,
) -> Result<Option<(String, Vec<LinkCheck>)>, Error> {
    let ignored = ignored_checks(db, key)?;
    Ok(checks_of(db, key, link_id)?.map(|(head, checks)| {
        let gating = checks
            .into_iter()
            .filter(|c| !is_ignored(&ignored, &c.check.name))
            .collect();
        (head, gating)
    }))
}

/// The verdict of link `link_id`'s gating checks ([`gating_checks`]): any failure fails, else anything unfinished is
/// pending, else they pass; `None` (the verdict) when it has none, `None` (the option) when none was read.
pub fn link_verdict(db: &Db, key: &str, link_id: i64) -> Result<Option<PrChecks>, Error> {
    Ok(gating_checks(db, key, link_id)?.map(|(_, checks)| {
        if checks.is_empty() {
            PrChecks::None
        } else if checks.iter().any(|c| c.state == CheckState::Fail) {
            PrChecks::Fail
        } else if checks.iter().any(|c| c.state == CheckState::Pending) {
            PrChecks::Pending
        } else {
            PrChecks::Pass
        }
    }))
}

/// The checks recorded on slot `slot_no`'s link, and its override; none for a slot that does not exist.
pub fn slot_ci(db: &Db, key: &str, slot_no: i64) -> Result<Option<SlotCi>, Error> {
    let Some((override_head, override_checks)) = db
        .conn()
        .query_row(
            "SELECT ci_override_head, ci_override_checks FROM merge_slot WHERE workspace=?1 AND slot_no=?2",
            params![key, slot_no],
            |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?)),
        )
        .optional()?
    else {
        return Ok(None);
    };
    let read = match link_of_slot(db, key, slot_no)? {
        Some(link) => gating_checks(db, key, link)?,
        None => None,
    };
    let (head, checks) = read.map_or((None, Vec::new()), |(head, checks)| (Some(head), checks));
    let failed: Vec<&LinkCheck> = checks
        .iter()
        .filter(|c| c.state == CheckState::Fail)
        .collect();
    Ok(Some(SlotCi {
        head,
        red_since: failed.iter().map(|c| c.since).reduce(f64::min),
        settled_since: checks.iter().map(|c| c.since).reduce(f64::max),
        red: failed.into_iter().map(|c| c.check.clone()).collect(),
        pending: i64::try_from(
            checks
                .iter()
                .filter(|c| c.state == CheckState::Pending)
                .count(),
        )
        .unwrap_or(i64::MAX),
        override_head,
        override_checks: names_of(override_checks.as_deref()),
    }))
}

/// Record what `rollup` (GitHub's checks on `head`, read now) says on slot `slot_no`'s link: each check keeps when it
/// came to say what it says (`store::task_link_checks::record`). The slot's row is left alone, so a settle that read it
/// before still applies. Nothing for a slot whose pull request no link holds.
pub fn record_ci(
    db: &Db,
    key: &str,
    slot_no: i64,
    head: &str,
    rollup: &[RollupItem],
    now: f64,
) -> Result<(), Error> {
    match link_of_slot(db, key, slot_no)? {
        Some(link) => record(db, key, link, head, &check_reads(rollup), now),
        None => Ok(()),
    }
}

/// The checks of `required` (its base's, `gh::required_checks`) that no check of `rollup` is named after, those
/// `merge.ignored-checks` matches left out: GitHub blocks the merge until each reports on the head.
pub fn missing_required(
    required: &[String],
    rollup: &[RollupItem],
    ignored: &[String],
) -> Vec<String> {
    required
        .iter()
        .filter(|name| !is_ignored(ignored, name) && !rollup.iter().any(|c| c.label() == *name))
        .cloned()
        .collect()
}

/// The seconds a head read with no check at all waits before it counts as green: GitHub shows a fresh push's checks a
/// few seconds after it, so a read in between must not let its review out before its checks run.
pub const NO_CHECKS_SETTLE_SECONDS: f64 = 120.0;

/// What a head's checks say to its review, at the slot pass's last read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HeadChecks {
    /// Every gating check passed (or none gates it), or no live slot holds the head: its review may go out. `since`:
    /// when it became so, when known.
    Green { since: Option<f64> },
    /// A gating check failed that no override covers.
    Red,
    /// A gating check still runs.
    Running,
    /// No check was read on this head yet, or it was read with none too recently to tell it has none.
    Unread,
}

/// What the checks on `sha` of `repo#pr` say to its review ([`HeadChecks`]). Only a head the live slot of the pull
/// request holds is gated: a slot merged ahead of its review landed on green checks, and a request no live slot holds
/// is closed by the pool's settle. A slot whose pull request no task link holds has no recorded checks, so, as
/// `merge_update` with `ready` reads them, it is green.
pub fn head_checks(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
    sha: &str,
    now: f64,
) -> Result<HeadChecks, Error> {
    let Some(slot) = super::slots::slot_of_pr(db, key, repo, pr)?.filter(|s| s.head_sha == sha)
    else {
        return Ok(HeadChecks::Green { since: None });
    };
    let Some(link) = link_of_slot(db, key, slot.slot_no)? else {
        return Ok(HeadChecks::Green { since: None });
    };
    if let Some(ci) = slot_ci(db, key, slot.slot_no)?
        && ci.head.as_deref() == Some(sha)
    {
        return Ok(if !ci.red_on(sha).is_empty() {
            HeadChecks::Red
        } else if ci.pending > 0 {
            HeadChecks::Running
        } else {
            HeadChecks::Green {
                since: ci.settled_since,
            }
        });
    }
    Ok(match checks_head(db, key, link)? {
        Some((head, first_read)) if head == sha && now - first_read >= NO_CHECKS_SETTLE_SECONDS => {
            HeadChecks::Green {
                since: Some(first_read + NO_CHECKS_SETTLE_SECONDS),
            }
        }
        _ => HeadChecks::Unread,
    })
}

/// The checks of a head's rollup that gate it: every one whose name matches none of `ignored` (`merge.ignored-checks`,
/// lowercased, `gh::ignored_checks`).
pub fn ci_gating(rollup: &[RollupItem], ignored: &[String]) -> Ci {
    let gating: Vec<RollupItem> = rollup
        .iter()
        .filter(|c| {
            let name = c.label().to_ascii_lowercase();
            !ignored.iter().any(|p| glob_match(p, &name))
        })
        .cloned()
        .collect();
    ci_of(&gating)
}

/// The names of `checks`, `rust, web`.
pub fn names(checks: &[CiCheck]) -> String {
    checks
        .iter()
        .map(|c| c.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The checks with their pages, `rust (https://…), web (https://…)`.
pub fn described(checks: &[CiCheck]) -> String {
    checks
        .iter()
        .map(CiCheck::describe)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Whether `ci_override` may stand in for green checks on `ci`: only over checks already red, never while one still
/// runs (it may turn red, or green, by itself). The refusal when it may not.
pub fn override_refusal(slot: &Slot, head: &str, ci: &Ci) -> Option<String> {
    (!ci.pending.is_empty()).then(|| {
        format!(
            "slot {} is not ready: CI is still running on {}: {}. `ci_override` covers only checks that already failed: \
             `subject_block` (`case: pr-checks-done`, `target` the pull request's URL), end your turn, and mark it ready once every check finished (over the red ones, if one must).",
            slot.label(),
            short(head),
            described(&ci.pending)
        )
    })
}

/// Why `slot` may not be marked ready on its pull request's `head` with `ci`; none when its checks are all green (or it
/// has none).
pub fn ready_refusal(slot: &Slot, head: &str, ci: &Ci) -> Option<String> {
    let (what, checks) = if ci.is_red() {
        ("red", &ci.red)
    } else if ci.is_running() {
        ("still running", &ci.pending)
    } else {
        return None;
    };
    let then = if ci.is_red() {
        "Read the failed check's log, fix it, push, `merge_update` the slot's `head`, and mark it ready once every check on \
         the new head is green."
    } else {
        "`subject_block` (`case: pr-checks-done`, `target` the pull request's URL), end your turn, and mark it ready once every check on it is green."
    };
    Some(format!(
        "slot {} is not ready: CI is {what} on {}: {}. {then} A real exception (a CI outage, a check this pull request \
         cannot affect), once every check finished: `merge_update` with `ready` and `ci_override` naming why. It covers \
         the checks red then and no other, is logged on the slot and shown to the main session and the orchestrator.",
        slot.label(),
        short(head),
        described(checks),
    ))
}

/// A rollup whose `red` checks failed and whose `pending` ones still run, for tests.
#[cfg(test)]
pub(crate) fn rollup_of(red: &[&str], pending: &[&str]) -> Vec<RollupItem> {
    let item = |name: &str, state: &str| RollupItem {
        name: Some(name.to_owned()),
        status: Some("COMPLETED".to_owned()),
        conclusion: Some(state.to_owned()),
        ..RollupItem::default()
    };
    red.iter()
        .map(|n| item(n, "FAILURE"))
        .chain(pending.iter().map(|n| item(n, "PENDING")))
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use serde_json::json;

    use super::*;

    fn rollup(items: &serde_json::Value) -> Vec<RollupItem> {
        serde_json::from_value(items.clone()).unwrap()
    }

    #[test]
    fn a_required_check_is_missing_until_a_status_or_a_check_run_of_its_name_reports_unless_ignored()
     {
        let required: Vec<String> = [
            "ci/woodpecker/pr/unit",
            "ci/woodpecker/pr/lint",
            "rust",
            "flaky",
        ]
        .map(str::to_owned)
        .to_vec();
        let on_head = rollup(&json!([
            { "context": "ci/woodpecker/pr/unit", "state": "PENDING" },
            { "name": "rust", "status": "COMPLETED", "conclusion": "SUCCESS" },
        ]));
        assert_eq!(
            missing_required(&required, &on_head, &["fla*".to_owned()]),
            ["ci/woodpecker/pr/lint"]
        );
        assert_eq!(
            missing_required(&required, &[], &[]),
            required,
            "a head nothing reported on misses them all"
        );
    }

    #[test]
    fn a_rollup_reads_as_red_and_running_checks_by_name_with_their_links() {
        let items = rollup(&json!([
            {"context": "ci/woodpecker/pr/linux-rust", "state": "FAILURE",
             "targetUrl": "https://ci.example/repos/1/pipeline/7/1"},
            {"context": "ci/woodpecker/pr/linux-web", "state": "PENDING"},
            {"name": "build", "status": "COMPLETED", "conclusion": "TIMED_OUT",
             "detailsUrl": "https://github.com/o/r/runs/1"},
            {"name": "lint", "status": "COMPLETED", "conclusion": "SUCCESS"},
            {"name": "skipped", "status": "COMPLETED", "conclusion": "SKIPPED"},
        ]));
        let ci = ci_gating(&items, &[]);
        assert_eq!(ci.total, 5);
        assert_eq!(
            ci.red,
            [
                CiCheck {
                    name: "linux-rust".to_owned(),
                    url: "https://ci.example/repos/1/pipeline/7/1".to_owned()
                },
                CiCheck {
                    name: "build".to_owned(),
                    url: "https://github.com/o/r/runs/1".to_owned()
                },
            ]
        );
        assert_eq!(names(&ci.pending), "linux-web");
        assert!(ci.is_red() && !ci.is_running());
    }

    #[test]
    fn ignored_checks_are_neither_red_nor_running_and_no_check_at_all_is_green() {
        let items = rollup(&json!([
            {"context": "pr / docs", "state": "FAILURE"},
            {"context": "release / docs", "state": "PENDING"},
            {"context": "pr / rust", "state": "SUCCESS"},
        ]));
        let ignored = vec!["*/ docs".to_owned()];
        let ci = ci_gating(&items, &ignored);
        assert!(!ci.is_red() && !ci.is_running(), "{ci:?}");
        assert!(
            ci_gating(&items, &[]).is_red(),
            "nothing ignored: docs gates"
        );
        assert_eq!(ci_gating(&[], &ignored), Ci::default());
    }
}
