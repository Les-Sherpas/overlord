//! The progress calibration's extraction (`docs/reports/progress-calibration.md`): a closed ticket's time series of
//! (t, progress) as its watchers wrote it, the facts that mark the end of its work, and each phase's duration.
//!
//! Read-only on a copy of the db (`just progress-extract` copies the live `state.db` into `target/` first), over the
//! tables the watcher and the merge flow already write: `subjects`, `watcher_history`, `merge_slot`, `merge_event`,
//! `merge_reviews`, `task_links` and `ticket_history`. Nothing here invents a number: every milestone is the timestamp of
//! a row, and a phase with no timestamp is reported as absent rather than guessed.

use std::collections::BTreeMap;

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde::Serialize;

/// One progress point, as a watcher wrote it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Point {
    pub t: f64,
    pub progress: f64,
}

/// When each fact that marks the delivery happened, in epoch seconds; `None` when the ticket has none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Milestones {
    /// The ticket began on its session: `subjects.started_ts`, else its creation.
    pub start: Option<f64>,
    /// Its pull request reached the review: the first `review-asked` (or `attached`) event, else its `pr_opened`.
    pub pr: Option<f64>,
    /// Its review approved the head the slot holds (`granted`).
    pub reviewed: Option<f64>,
    /// Its merge slot was called (`called`).
    pub called: Option<f64>,
    /// Its pull request merged (`merged`, `merged-outside` or `merged-in-train`).
    pub merged: Option<f64>,
    /// The ticket closed (`subjects.closed_ts`).
    pub closed: Option<f64>,
}

/// One closed ticket's row of the extraction.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Ticket {
    pub slug: String,
    pub session: Option<String>,
    /// The model the watcher answered with (`watchers.model`); `None` for a ticket whose watcher never ran.
    pub model: Option<String>,
    /// The first merge slot's size, `none` for a ticket that ordered none. Nearly always `medium`: it is the order's
    /// default, so it carries little; [`Ticket::lines`] is the size the extraction trusts.
    pub size: String,
    /// The most lines the ticket's pull request changed on any head (`merge_head_facts.changed_lines`); `None` for a
    /// ticket with no pull request or none the head facts read.
    pub lines: Option<i64>,
    /// `subjects.created_ts`.
    pub created: f64,
    pub milestones: Milestones,
    /// The progress points, oldest first.
    pub points: Vec<Point>,
    /// The ticket's whole life on its session, in seconds: `closed − start`.
    pub duration: f64,
}

impl Ticket {
    /// The first instant the series claims at or above `progress`, if it ever does.
    pub fn first_at(&self, progress: f64) -> Option<f64> {
        self.points
            .iter()
            .find(|p| p.progress >= progress)
            .map(|p| p.t)
    }

    /// The share of the whole duration spent at or above `progress`: 0 when the series never reaches it.
    pub fn share_after(&self, progress: f64) -> f64 {
        if self.duration <= 0.0 {
            return 0.0;
        }
        self.first_at(progress).map_or(0.0, |t| {
            ((self.closed() - t) / self.duration).clamp(0.0, 1.0)
        })
    }

    /// The instant the ticket ended: its close, else its last point.
    pub fn closed(&self) -> f64 {
        self.milestones
            .closed
            .or_else(|| self.points.last().map(|p| p.t))
            .unwrap_or(self.created)
    }

    /// Seconds from the start to `t`; `None` when either is absent.
    pub fn since_start(&self, t: Option<f64>) -> Option<f64> {
        Some(t? - self.milestones.start?)
    }

    /// How long each phase took, in seconds, keyed by the phase's name; a phase whose ends are unknown is left out.
    /// `write` is the work before the pull request, `review` the wait for its approval, `call` the wait for the merge
    /// call after the approval, `merge` the call to the merge, `close` the merge to the close.
    pub fn phases(&self) -> BTreeMap<&'static str, f64> {
        let m = self.milestones;
        let mut out = BTreeMap::new();
        for (name, from, to) in [
            ("write", m.start, m.pr),
            ("review", m.pr, m.reviewed),
            ("call", m.reviewed, m.called),
            ("merge", m.called, m.merged),
            ("close", m.merged, m.closed),
        ] {
            if let (Some(from), Some(to)) = (from, to)
                && to >= from
            {
                out.insert(name, to - from);
            }
        }
        out
    }
}

/// One closed ticket's `subjects` row, before its series and milestones are read.
struct ClosedRow {
    slug: String,
    session: Option<String>,
    created: f64,
    started: Option<f64>,
    closed: f64,
    model: Option<String>,
    size: String,
}

/// Every closed ticket of `key`, oldest close first, with its series and its milestones.
pub fn tickets(db: &Db, key: &str) -> Result<Vec<Ticket>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT s.slug, s.session, s.created_ts, s.started_ts, s.closed_ts,
                (SELECT model FROM watchers w WHERE w.workspace=s.workspace AND w.slug=s.slug),
                COALESCE((SELECT q.size FROM merge_slot q
                           WHERE q.workspace=s.workspace AND q.slug=s.slug
                           ORDER BY q.ordered_ts LIMIT 1), 'none')
           FROM subjects s
          WHERE s.workspace=?1 AND s.closed_ts IS NOT NULL
          ORDER BY s.closed_ts",
    )?;
    let rows: Vec<ClosedRow> = stmt
        .query_map([key], |r| {
            Ok(ClosedRow {
                slug: r.get(0)?,
                session: r.get(1)?,
                created: r.get(2)?,
                started: r.get(3)?,
                closed: r.get(4)?,
                model: r.get(5)?,
                size: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = Vec::with_capacity(rows.len());
    for ClosedRow {
        slug,
        session,
        created,
        started,
        closed,
        model,
        size,
    } in rows
    {
        let points = points_of(db, key, &slug)?;
        let milestones = milestones_of(db, key, &slug, started.unwrap_or(created), closed)?;
        let lines = changed_lines(db, key, &slug)?;
        out.push(Ticket {
            duration: closed - milestones.start.unwrap_or(created),
            slug,
            session,
            model,
            size,
            lines,
            created,
            milestones,
            points,
        });
    }
    Ok(out)
}

/// The most lines any head of the ticket's pull request changed.
fn changed_lines(db: &Db, key: &str, slug: &str) -> Result<Option<i64>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT MAX(h.changed_lines) FROM merge_slot q JOIN merge_head_facts h
               ON h.workspace=q.workspace AND lower(h.repo)=lower(q.repo) AND h.pr=q.pr
              WHERE q.workspace=?1 AND q.slug=?2",
            [key, slug],
            |r| r.get::<_, Option<i64>>(0),
        )
        .optional()?
        .flatten())
}

/// The (t, progress) points of one ticket, oldest first: every `watcher_history` row's progress, plus the final state
/// its close stamped.
fn points_of(db: &Db, key: &str, slug: &str) -> Result<Vec<Point>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT ts, state FROM watcher_history WHERE workspace=?1 AND slug=?2 ORDER BY ts",
    )?;
    let mut points: Vec<Point> = stmt
        .query_map([key, slug], |r| {
            let ts: f64 = r.get(0)?;
            let state: String = r.get(1)?;
            Ok((ts, state))
        })?
        .filter_map(Result::ok)
        .filter_map(|(t, state)| {
            let progress = serde_json::from_str::<serde_json::Value>(&state)
                .ok()?
                .get("progress")?
                .as_f64()?;
            Some(Point { t, progress })
        })
        .collect();
    if let Some((state, updated)) = db
        .conn()
        .query_row(
            "SELECT w.state, w.updated_ts FROM watchers w
               JOIN subjects s ON s.workspace=w.workspace AND s.slug=w.slug
              WHERE w.workspace=?1 AND w.slug=?2 AND s.closed_ts IS NOT NULL",
            [key, slug],
            |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<f64>>(1)?)),
        )
        .optional()?
        .and_then(|(state, ts)| Some((state?, ts?)))
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(&state)
        && let Some(progress) = value.get("progress").and_then(serde_json::Value::as_f64)
    {
        points.push(Point {
            t: updated,
            progress,
        });
    }
    points.sort_by(|a, b| a.t.total_cmp(&b.t));
    points.dedup_by(|a, b| a.t.total_cmp(&b.t).is_eq());
    Ok(points)
}

/// The first instant of `kind`'s event across every slot of the ticket, or `None`.
fn first_event(db: &Db, key: &str, slug: &str, kinds: &str) -> Result<Option<f64>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!(
                "SELECT MIN(e.ts) FROM merge_slot q JOIN merge_event e
                   ON e.workspace=q.workspace AND e.slot_no=q.slot_no
                  WHERE q.workspace=?1 AND q.slug=?2 AND e.kind IN ({kinds})"
            ),
            [key, slug],
            |r| r.get::<_, Option<f64>>(0),
        )
        .optional()?
        .flatten())
}

/// The ticket's milestones: its start, its pull request, its review, its merge call, its merge and its close.
fn milestones_of(
    db: &Db,
    key: &str,
    slug: &str,
    start: f64,
    closed: f64,
) -> Result<Milestones, Error> {
    let opened: Option<f64> = db
        .conn()
        .query_row(
            "SELECT MIN(ts) FROM ticket_history WHERE workspace=?1 AND slug=?2 AND kind='pr_opened'",
            [key, slug],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let pr = first_event(db, key, slug, "'review-asked','attached'")?.or(opened);
    Ok(Milestones {
        start: Some(start),
        pr,
        reviewed: first_event(db, key, slug, "'granted'")?,
        called: first_event(db, key, slug, "'called'")?,
        merged: first_event(db, key, slug, "'merged','merged-outside','merged-in-train'")?,
        closed: Some(closed),
    })
}

/// One claimed-progress bucket of a calibration curve: the share of the ticket's wall clock that was really left when
/// the watcher claimed `claimed` (the bucket's low edge), and how many points landed in it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Bucket {
    pub claimed: f64,
    /// How many points the bucket holds.
    pub n: usize,
    /// The mean share of the duration really left, `1 − (closed − t) / duration`.
    pub mean_actual: f64,
    /// The mean of `|claimed_remaining − actual_remaining|` over the bucket.
    pub mae: f64,
}

/// A count as a float: the points of a ticket set, far under 2^53, so the conversion is exact.
#[allow(
    clippy::cast_precision_loss,
    clippy::as_conversions,
    reason = "a count of points, far under 2^53"
)]
pub(crate) fn count_f64(n: usize) -> f64 {
    n as f64
}

/// The tenth of claimed progress `progress` falls in, 0 to 9 (a claim of 100% is the last).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::as_conversions,
    reason = "the value is floored and clamped to 0..=9 first"
)]
fn tenth_of(progress: f64) -> usize {
    (progress * 10.0).floor().clamp(0.0, 9.0) as usize
}

/// The calibration curve: one [`Bucket`] per tenth of claimed progress, over every point of every ticket that has a
/// duration. A bucket nothing landed in is left out.
pub fn calibration(tickets: &[Ticket]) -> Vec<Bucket> {
    let mut buckets: BTreeMap<usize, Vec<(f64, f64)>> = BTreeMap::new();
    for ticket in tickets.iter().filter(|t| t.duration > 0.0) {
        let closed = ticket.closed();
        for point in &ticket.points {
            let actual = ((closed - point.t) / ticket.duration).clamp(0.0, 1.0);
            buckets
                .entry(tenth_of(point.progress))
                .or_default()
                .push((point.progress, actual));
        }
    }
    buckets
        .into_iter()
        .map(|(tenth, points)| {
            let n = count_f64(points.len());
            Bucket {
                claimed: count_f64(tenth) / 10.0,
                n: points.len(),
                mean_actual: points.iter().map(|(_, a)| a).sum::<f64>() / n,
                mae: points
                    .iter()
                    .map(|(claimed, actual)| ((1.0 - claimed) - actual).abs())
                    .sum::<f64>()
                    / n,
            }
        })
        .collect()
}

/// The mean of `|(1 − claimed) − actual_remaining|` over every point of every ticket with a duration: the calibration
/// error in one number. `None` when there is no point.
pub fn mae_remaining(tickets: &[Ticket]) -> Option<f64> {
    let errors: Vec<f64> = tickets
        .iter()
        .filter(|t| t.duration > 0.0)
        .flat_map(|ticket| {
            let closed = ticket.closed();
            ticket.points.iter().map(move |point| {
                let actual = ((closed - point.t) / ticket.duration).clamp(0.0, 1.0);
                ((1.0 - point.progress) - actual).abs()
            })
        })
        .collect();
    (!errors.is_empty()).then(|| errors.iter().sum::<f64>() / count_f64(errors.len()))
}

/// The mean and median of a list, `None` for an empty one.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Spread {
    pub n: usize,
    pub mean: f64,
    pub median: f64,
}

/// [`Spread`] of `values`, slicing a sorted copy; `None` when there is none.
pub fn spread(values: &[f64]) -> Option<Spread> {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mid = sorted.len() / 2;
    let upper = *sorted.get(mid)?;
    let median = if sorted.len().is_multiple_of(2) {
        f64::midpoint(*sorted.get(mid.checked_sub(1)?)?, upper)
    } else {
        upper
    };
    Some(Spread {
        n: sorted.len(),
        mean: sorted.iter().sum::<f64>() / count_f64(sorted.len()),
        median,
    })
}

impl Ticket {
    /// The share of the ticket's duration already spent when it first claimed `progress`, `None` when it never did.
    pub fn elapsed_at(&self, progress: f64) -> Option<f64> {
        let t = self.first_at(progress)?;
        let start = self.milestones.start?;
        Some(((t - start) / self.duration).clamp(0.0, 1.0))
    }

    /// The share of the ticket's duration already spent at `milestone`, `None` when either is absent.
    pub fn elapsed_at_milestone(&self, milestone: Option<f64>) -> Option<f64> {
        let start = self.milestones.start?;
        let t = milestone?;
        Some(((t - start) / self.duration).clamp(0.0, 1.0))
    }
}

/// One fixture of the eval: the context blocks the watcher had at `t` of a closed ticket, and what the ticket's truth
/// turned out to be (the two numbers the score compares a candidate instruction's answer against).
///
/// The blocks, not a rendered prompt, so any candidate instruction replays on it: the eval fills a candidate's template
/// with `previous`, `turns` and `now` and asks the model for the state, exactly as the watcher would.
#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
pub struct Fixture {
    /// A stable id: `<slug>@<t>`, the slug anonymised in the committed file.
    pub id: String,
    /// The state stored before this tick, as JSON (`{}` on a ticket's first).
    pub previous: String,
    /// The turns window the watcher read, one `<line> <role> <text>` per line, oldest first.
    pub turns: String,
    /// The instant of the tick, epoch seconds.
    pub now: f64,
    /// When the ticket began, on the same clock as `now`.
    pub started: f64,
    /// What an honest reading was worth: the share of the ticket's wall clock still ahead, 0 at the close.
    pub actual_remaining: f64,
    /// The minutes of wall clock really left, the quantity the new instruction asks for.
    pub actual_minutes_left: f64,
}

/// One fixture per sampled point of `ticket`, oldest first. `turns` maps an instant to the lines an entry there
/// contributes (the caller builds it once per session file, [`fixture_lines`]); a point with no line before it is
/// skipped, since a prompt with no work in it teaches the eval nothing.
pub fn fixtures(ticket: &Ticket, turns: &[(f64, Vec<String>)], sample: usize) -> Vec<Fixture> {
    if ticket.points.is_empty() || turns.is_empty() {
        return Vec::new();
    }
    let closed = ticket.closed();
    let start = ticket.milestones.start.unwrap_or(ticket.created);
    let span = closed - start;
    if span <= 0.0 {
        return Vec::new();
    }
    let step = ticket.points.len().div_ceil(sample.max(1)).max(1);
    ticket
        .points
        .iter()
        .enumerate()
        .filter(|(n, _)| n % step == 0)
        .filter_map(|(_, point)| {
            let lines: Vec<String> = turns
                .iter()
                .filter(|(t, _)| *t <= point.t)
                .flat_map(|(_, lines)| lines.iter().cloned())
                .collect();
            if lines.is_empty() {
                return None;
            }
            Some(Fixture {
                id: format!("{}@{}", ticket.slug, point.t.round()),
                previous: previous_state(ticket, point.t),
                turns: super::run::window(&lines),
                now: point.t,
                started: start,
                actual_remaining: ((closed - point.t) / span).clamp(0.0, 1.0),
                actual_minutes_left: ((closed - point.t) / 60.0).max(0.0),
            })
        })
        .collect()
}

/// The state stored before `t`, as the watcher would have carried it: the last state the ticket had before it, `{}`
/// before its first point.
fn previous_state(ticket: &Ticket, t: f64) -> String {
    ticket.points.iter().rfind(|p| p.t < t).map_or_else(
        || "{}".to_owned(),
        |p| {
            serde_json::json!({
                "updated_at": "",
                "current_status": "in progress",
                "previous_status": "not started",
                "summary": "",
                "progress": p.progress,
                "confidence": {"value": 0.5, "reason": ""},
            })
            .to_string()
        },
    )
}

/// The turns of `slug`'s session file, each with the instant of the entry it came from, in file order: what the
/// watcher read, line by line. `None` when the session file is absent (a ticket from before the db kept it).
pub fn fixture_lines(session_file: &str, started: f64) -> Option<Vec<(f64, Vec<String>)>> {
    use crate::api::transcript::blob_dir;
    use crate::session_files::cursor::read_session;
    use crate::session_files::entry::entry_ts;
    let path = std::path::Path::new(session_file);
    let read = read_session(path, None)?;
    let blobs = blob_dir(path);
    let mut out = Vec::new();
    for entry in &read.entries {
        let Some(t) = entry_ts(&entry.entry).filter(|t| *t >= started) else {
            continue;
        };
        let mut lines = Vec::new();
        super::run::push_lines(&mut lines, entry, &blobs);
        if !lines.is_empty() {
            out.push((t, lines));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::cast_precision_loss
    )]
    use super::*;
    use rusqlite::params;

    const KEY: &str = "/test/workspace";

    fn state(progress: f64) -> String {
        serde_json::json!({
            "updated_at": "2026-12-01T00:00:00Z",
            "current_status": "implementing",
            "previous_status": "not started",
            "summary": "Working.",
            "progress": progress,
            "confidence": {"value": 0.8, "reason": "Read the turns."},
        })
        .to_string()
    }

    /// A ticket from 0 to 600 s that ran 0.1, 0.5 and 0.9 at 60, 300 and 540 s, its pull request attached at 480 s,
    /// reviewed at 510 s, merged at 600 s and closed at 660 s.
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
                "INSERT INTO subjects (workspace, slug, title, created_ts, closed_ts)
                 VALUES (?, 't', 'T', 0, 660)",
                [KEY],
            )
            .unwrap();
        for (ts, progress) in [(60.0, 0.1), (300.0, 0.5), (540.0, 0.9)] {
            db.conn()
                .execute(
                    "INSERT INTO watcher_history (workspace, slug, ts, state) VALUES (?1, 't', ?2, ?3)",
                    params![KEY, ts, state(progress)],
                )
                .unwrap();
        }
        db.conn()
            .execute(
                "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, head_sha, state,
                                         ordered_ts, updated_ts)
                 VALUES (?, 1, 'o/r', 'main', 't', 'Ann', 7, 'abc', 'merged', 400, 400)",
                [KEY],
            )
            .unwrap();
        for (ts, kind) in [
            (480.0, "review-asked"),
            (510.0, "granted"),
            (600.0, "merged"),
        ] {
            db.conn()
                .execute(
                    "INSERT INTO merge_event (workspace, slot_no, ts, kind) VALUES (?1, 1, ?2, ?3)",
                    params![KEY, ts, kind],
                )
                .unwrap();
        }
        db
    }

    #[test]
    fn the_series_and_every_milestone_come_from_the_rows_of_the_ticket() {
        let tickets = tickets(&world(), KEY).unwrap();
        let ticket = &tickets[0];
        assert_eq!(ticket.duration, 660.0);
        assert_eq!(
            ticket.points.iter().map(|p| p.progress).collect::<Vec<_>>(),
            vec![0.1, 0.5, 0.9]
        );
        assert_eq!(
            ticket.milestones,
            Milestones {
                start: Some(0.0),
                pr: Some(480.0),
                reviewed: Some(510.0),
                called: None,
                merged: Some(600.0),
                closed: Some(660.0),
            }
        );
        assert_eq!(
            ticket.phases().into_iter().collect::<Vec<_>>(),
            vec![("close", 60.0), ("review", 30.0), ("write", 480.0)]
        );
    }

    #[test]
    fn the_share_after_ninety_is_the_tail_the_claim_burnt() {
        let ticket = &tickets(&world(), KEY).unwrap()[0];
        assert_eq!(ticket.first_at(0.9), Some(540.0));
        assert!((ticket.share_after(0.9) - 120.0 / 660.0).abs() < 1e-9);
        assert!((ticket.elapsed_at(0.9).unwrap() - 540.0 / 660.0).abs() < 1e-9);
        assert_eq!(ticket.share_after(0.99), 0.0, "never reached");
    }

    #[test]
    fn the_calibration_bucket_reads_the_claim_against_what_was_left() {
        let buckets = calibration(&tickets(&world(), KEY).unwrap());
        let ninety = buckets
            .iter()
            .find(|b| (b.claimed - 0.9).abs() < 1e-9)
            .unwrap();
        assert_eq!(ninety.n, 1);
        // At 540 s the ticket had 120 s of 660 left: 0.1818…, where its claim promised 0.1.
        assert!((ninety.mean_actual - 120.0 / 660.0).abs() < 1e-9);
        assert!((ninety.mae - (120.0 / 660.0 - 0.1_f64).abs()).abs() < 1e-9);
    }

    #[test]
    fn spread_is_the_mean_and_the_median_or_nothing() {
        assert!(spread(&[]).is_none());
        let s = spread(&[3.0, 1.0, 2.0]).unwrap();
        assert_eq!((s.n, s.mean, s.median), (3, 2.0, 2.0));
        let even = spread(&[4.0, 2.0]).unwrap();
        assert_eq!(even.median, 3.0);
    }

    #[test]
    fn a_fixture_carries_the_blocks_and_the_truth_not_a_rendered_instruction() {
        let ticket = &tickets(&world(), KEY).unwrap()[0];
        let turns = vec![
            (30.0, vec!["1 user Start.".to_owned()]),
            (300.0, vec!["2 assistant Working.".to_owned()]),
        ];
        let fixtures = fixtures(ticket, &turns, 10);
        assert!(!fixtures.is_empty(), "sampling every point keeps them");
        let second = &fixtures[1];
        assert_eq!(second.id, "t@300");
        assert!(
            second.turns.contains("2 assistant Working."),
            "{}",
            second.turns
        );
        let first = &fixtures[0];
        assert_eq!(first.id, "t@60");
        assert!(first.turns.contains("1 user Start."), "{}", first.turns);
        assert!(
            !first.turns.contains("2 assistant Working."),
            "a turn after the tick is not read: {}",
            first.turns
        );
        assert_eq!(
            first.previous, "{}",
            "the first point has no state before it"
        );
        assert!(
            (first.actual_remaining - 600.0 / 660.0).abs() < 1e-9,
            "600 s of the 660 are still ahead at 60 s"
        );
        assert_eq!(first.actual_minutes_left, 10.0, "660 − 60 s");
        let last = fixtures.last().unwrap();
        assert!(
            last.previous.contains("\"progress\":0.5"),
            "{}",
            last.previous
        );
        assert!((last.actual_remaining - 0.1818_f64).abs() < 1e-3);
    }

    #[test]
    fn a_point_with_no_turn_before_it_is_skipped() {
        let ticket = &tickets(&world(), KEY).unwrap()[0];
        let turns = vec![(500.0, vec!["1 user Late.".to_owned()])];
        let fixtures = fixtures(ticket, &turns, 10);
        assert_eq!(
            fixtures.len(),
            1,
            "only the 540 s point has a turn before it"
        );
        assert_eq!(fixtures[0].now, 540.0);
    }
}
