//! A ticket's progress, derived from the facts overlord already holds instead of from the model's optimism
//! (`docs/reports/progress-calibration.md`): the stage the ticket has reached sets the band its number may live in, and
//! the watcher's claim only fills that band. A ticket with no pull request cannot read 90%, and one that is not merged or
//! closed cannot read 100%.
//!
//! The caps come from the measured curve: on the closed tickets of this workspace the pull request was attached at a
//! median 85% of the ticket's wall clock, so a task that reads "done" before its pull request exists is the plateau the user
//! reported. The floors are commitments, not measurements: once the pull request exists most of the work is behind the
//! ticket, and the panel should not sag because the model got cautious.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;

/// The furthest stage a ticket has reached, as overlord's own stores know it. Ordered: a later stage implies the
/// earlier ones, so a ticket is in exactly one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Stage {
    /// No pull request yet.
    #[default]
    Writing,
    /// A pull request exists (a link or a slot that names one).
    PullRequest,
    /// Its review approved the head the slot holds (a `granted` merge event, or an `approved` verdict on that head).
    Reviewed,
    /// Its merge slot was called: the merge belongs to the orchestrator's queue, not the session.
    Called,
    /// Its pull request merged (a `merged`, `merged-outside` or `merged-in-train` event), or the ticket closed.
    Done,
}

/// The interval `progress` must fall in, decided by the [`Stage`]. `ceiling` is what an agent may claim; `floor` is what
/// the stage has already made true.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Band {
    pub floor: f64,
    pub ceiling: f64,
}

impl Band {
    /// The number a claim `claimed` lands on: inside the band, cut to it at both ends.
    pub fn clamp(self, claimed: f64) -> f64 {
        claimed.clamp(self.floor, self.ceiling)
    }
}

impl Stage {
    /// The band this stage allows.
    pub fn band(self) -> Band {
        let (floor, ceiling) = match self {
            Stage::Writing => (0.0, 0.8),
            Stage::PullRequest => (0.6, 0.85),
            Stage::Reviewed => (0.75, 0.9),
            Stage::Called => (0.85, 0.97),
            Stage::Done => (1.0, 1.0),
        };
        Band { floor, ceiling }
    }
}

/// The ticket's stage, read from `subjects`, `task_links`, `merge_slot`, `merge_event` and `merge_reviews`: the furthest
/// fact any of them holds. A ticket the db does not hold is [`Stage::Writing`]: nothing has happened yet.
pub fn stage(db: &Db, key: &str, slug: &str) -> Result<Stage, Error> {
    let found: Option<i64> = db
        .conn()
        .query_row(
            "SELECT CASE
                WHEN s.closed_ts IS NOT NULL
                  OR EXISTS (SELECT 1 FROM merge_slot q JOIN merge_event e
                               ON e.workspace=q.workspace AND e.slot_no=q.slot_no
                              WHERE q.workspace=s.workspace AND q.slug=s.slug
                                AND e.kind IN ('merged','merged-outside','merged-in-train')) THEN 4
                WHEN EXISTS (SELECT 1 FROM merge_slot q JOIN merge_event e
                               ON e.workspace=q.workspace AND e.slot_no=q.slot_no
                              WHERE q.workspace=s.workspace AND q.slug=s.slug AND e.kind='called') THEN 3
                WHEN EXISTS (SELECT 1 FROM merge_slot q JOIN merge_event e
                               ON e.workspace=q.workspace AND e.slot_no=q.slot_no
                              WHERE q.workspace=s.workspace AND q.slug=s.slug AND e.kind='granted')
                  OR EXISTS (SELECT 1 FROM merge_slot q JOIN merge_reviews r
                               ON r.workspace=q.workspace AND lower(r.repo)=lower(q.repo)
                              AND r.pr=q.pr AND r.sha=q.head_sha
                              WHERE q.workspace=s.workspace AND q.slug=s.slug AND r.verdict='approved') THEN 2
                WHEN EXISTS (SELECT 1 FROM task_links p WHERE p.workspace=s.workspace AND p.slug=s.slug AND p.pr IS NOT NULL)
                  OR EXISTS (SELECT 1 FROM merge_slot q
                              WHERE q.workspace=s.workspace AND q.slug=s.slug AND q.pr IS NOT NULL) THEN 1
                ELSE 0 END
               FROM subjects s WHERE s.workspace=?1 AND s.slug=?2",
            [key, slug],
            |r| r.get(0),
        )
        .optional()?;
    Ok(match found {
        Some(4) => Stage::Done,
        Some(3) => Stage::Called,
        Some(2) => Stage::Reviewed,
        Some(1) => Stage::PullRequest,
        _ => Stage::Writing,
    })
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]
    use super::*;
    use overlord_db::Db;
    use rusqlite::params;

    const KEY: &str = "/test/workspace";
    const SLUG: &str = "fix-login";

    fn world() -> Db {
        let db = overlord_db::testdb();
        db.conn()
            .execute(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES (?, 0, 0)",
                [KEY],
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO sessions (workspace, name, created_ts) VALUES (?, 'Ann', 0)",
                [KEY],
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO subjects (workspace, slug, title, session, created_ts)
                 VALUES (?, ?, 'Fix the login', 'Ann', 10)",
                [KEY, SLUG],
            )
            .unwrap();
        db
    }

    fn slot(db: &Db, pr: Option<i64>, head: &str, state: &str) -> i64 {
        db.conn()
            .execute(
                "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, head_sha, state,
                                         ordered_ts, updated_ts)
                 VALUES (?1, 1, 'o/r', 'main', ?2, 'Ann', ?3, ?4, ?5, 20, 20)",
                params![KEY, SLUG, pr, head, state],
            )
            .unwrap();
        1
    }

    fn event(db: &Db, slot_no: i64, kind: &str) {
        db.conn()
            .execute(
                "INSERT INTO merge_event (workspace, slot_no, ts, kind) VALUES (?1, ?2, 30, ?3)",
                params![KEY, slot_no, kind],
            )
            .unwrap();
    }

    fn clamped(db: &Db, claimed: f64) -> f64 {
        stage(db, KEY, SLUG).unwrap().band().clamp(claimed)
    }

    #[test]
    fn a_ticket_with_no_pull_request_may_not_claim_the_tail() {
        let db = world();
        assert_eq!(stage(&db, KEY, SLUG).unwrap(), Stage::Writing);
        assert_eq!(clamped(&db, 0.97), 0.8);
        assert_eq!(clamped(&db, 0.2), 0.2);
    }

    #[test]
    fn each_milestone_raises_the_cap_and_only_merged_or_closed_reads_a_hundred() {
        let db = world();
        let slot_no = slot(&db, Some(7), "abc", "ready");
        assert_eq!(stage(&db, KEY, SLUG).unwrap(), Stage::PullRequest);
        assert_eq!(clamped(&db, 0.99), 0.85, "a PR alone stops below 90%");

        db.conn()
            .execute(
                "INSERT INTO merge_reviews (workspace, repo, pr, sha, reviewer, verdict, ts)
                 VALUES (?, 'o/r', 7, 'abc', 'Riv', 'approved', 30)",
                [KEY],
            )
            .unwrap();
        assert_eq!(
            clamped(&db, 0.99),
            0.9,
            "the review approved the head the slot holds"
        );

        event(&db, slot_no, "called");
        assert_eq!(clamped(&db, 0.99), 0.97);

        event(&db, slot_no, "merged");
        assert_eq!(clamped(&db, 0.4), 1.0);
    }

    #[test]
    fn a_verdict_on_another_head_does_not_count_as_reviewed() {
        let db = world();
        slot(&db, Some(7), "new-head", "ready");
        db.conn()
            .execute(
                "INSERT INTO merge_reviews (workspace, repo, pr, sha, reviewer, verdict, ts)
                 VALUES (?, 'o/r', 7, 'old-head', 'Riv', 'approved', 30)",
                [KEY],
            )
            .unwrap();
        assert_eq!(
            stage(&db, KEY, SLUG).unwrap(),
            Stage::PullRequest,
            "the approved sha is not the slot's"
        );
    }

    #[test]
    fn a_slot_ordered_before_its_pull_request_claims_no_pull_request() {
        let db = world();
        slot(&db, None, "", "ordered");
        assert_eq!(stage(&db, KEY, SLUG).unwrap(), Stage::Writing);
    }

    #[test]
    fn a_closed_ticket_reads_a_hundred_whatever_else_it_holds() {
        let db = world();
        db.conn()
            .execute(
                "UPDATE subjects SET closed_ts=40 WHERE workspace=? AND slug=?",
                [KEY, SLUG],
            )
            .unwrap();
        assert_eq!(stage(&db, KEY, SLUG).unwrap(), Stage::Done);
        assert_eq!(clamped(&db, 0.3), 1.0);
    }

    #[test]
    fn a_ticket_the_db_does_not_hold_reads_as_if_nothing_happened() {
        assert_eq!(stage(&world(), KEY, "gone").unwrap(), Stage::Writing);
    }
}
