//! A link's checks (docs/design/2026-12-12-task-prs): every check GitHub shows on a task link's current head, by name,
//! with what it says, since when, and the failed step and its log once overlordd read them from GitHub Actions. The slots
//! pass and the `prs` pass write them from their GitHub reads ([`record`]); the merge flow, the supervisor and the
//! task table read them. `merge.ignored-checks` applies when a verdict is read (`merge::ci`), not here, so a surface can
//! show an ignored check greyed.

use std::collections::HashMap;

use overlord_core::Error;
use overlord_core::github::{CheckRead, CheckState, CiCheck};
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

use super::task_links::{MergedLink, link_base_sql};

/// One stored check of a link's head.
#[derive(Debug, Clone, PartialEq)]
pub struct LinkCheck {
    pub check: CiCheck,
    pub state: CheckState,
    /// When it came to say what it says.
    pub since: f64,
    /// Its failed step (`rust/test`) and that step's log around its cause, once read.
    pub step: Option<String>,
    pub log: Option<String>,
    /// Pending and not started yet (`CheckRead::queued`).
    pub queued: bool,
    /// GitHub's start and finish times, epoch seconds (`CheckRead::started`, `finished`).
    pub started: Option<f64>,
    pub finished: Option<f64>,
}

/// How many of a check's newest passed runs `check_durations` keeps per repository.
const DURATIONS_KEPT: i64 = 20;
/// How many of those its usual duration is the median of.
const USUAL_SAMPLES: usize = 10;
/// Fewer passed runs than this tell no usual duration.
const USUAL_MIN_SAMPLES: usize = 3;

/// The checks of `reads` by name, a name read twice (a check run and a status both called `rust`) keeping its
/// worst state: failed, then running, then passed.
fn worst_by_name(reads: &[CheckRead]) -> Vec<&CheckRead> {
    let rank = |s: CheckState| match s {
        CheckState::Fail => 2,
        CheckState::Pending => 1,
        CheckState::Pass => 0,
    };
    let mut kept: Vec<&CheckRead> = Vec::new();
    for r in reads {
        match kept.iter_mut().find(|k| k.check.name == r.check.name) {
            Some(k) if rank(r.state) > rank(k.state) => *k = r,
            Some(_) => {}
            None => kept.push(r),
        }
    }
    kept
}

/// Record `reads`, the checks GitHub shows now on link `link_id`'s head `head`: a check keeps its `since` while it says
/// the same, a check gone from the head is dropped, and so is every row of an older head. A name read twice keeps its
/// worst state. A check that passed with both GitHub times adds its duration to its repository's `check_durations`,
/// which keeps the newest [`DURATIONS_KEPT`] per check.
pub fn record(
    db: &Db,
    key: &str,
    link_id: i64,
    head: &str,
    reads: &[CheckRead],
    now: f64,
) -> Result<(), Error> {
    let reads = worst_by_name(reads);
    db.atomically(|| -> Result<(), Error> {
        // Link IDs can be reused. Do not retain orphaned checks until this link has observed this head itself.
        db.conn().execute(
            "DELETE FROM task_link_checks WHERE workspace=?1 AND link_id=?2
               AND (head<>?3 OR EXISTS (
                   SELECT 1 FROM task_links p WHERE p.workspace=?1 AND p.link_id=?2 AND p.checks_head IS NOT ?3))",
            params![key, link_id, head],
        )?;
        db.conn().execute(
            "UPDATE task_links SET
               checks_head_ts=CASE WHEN checks_head=?1 THEN checks_head_ts ELSE ?2 END,
               checks_head=?1
             WHERE workspace=?3 AND link_id=?4",
            params![head, now, key, link_id],
        )?;
        let names: Vec<&str> = reads.iter().map(|r| r.check.name.as_str()).collect();
        let names_json = serde_json::to_string(&names).map_err(Error::internal)?;
        db.conn().execute(
            "DELETE FROM task_link_checks WHERE workspace=?1 AND link_id=?2
               AND name NOT IN (SELECT value FROM json_each(?3))",
            params![key, link_id, names_json],
        )?;
        for r in reads {
            db.conn().execute(
                "INSERT INTO task_link_checks
                   (workspace, link_id, head, name, state, url, since, queued, started, finished)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
                 ON CONFLICT (workspace, link_id, head, name) DO UPDATE SET
                   url=excluded.url,
                   since=CASE WHEN task_link_checks.state=excluded.state THEN task_link_checks.since
                              ELSE excluded.since END,
                   step=CASE WHEN task_link_checks.state=excluded.state THEN task_link_checks.step END,
                   log=CASE WHEN task_link_checks.state=excluded.state THEN task_link_checks.log END,
                   state=excluded.state,
                   queued=excluded.queued,
                   started=excluded.started,
                   finished=excluded.finished",
                params![
                    key,
                    link_id,
                    head,
                    r.check.name,
                    r.state.as_str(),
                    r.check.url,
                    now,
                    r.queued,
                    r.started,
                    r.finished
                ],
            )?;
            if let (CheckState::Pass, Some(started), Some(finished)) =
                (r.state, r.started, r.finished)
                && finished >= started
            {
                record_duration(db, key, link_id, head, &r.check.name, finished - started, finished)?;
            }
        }
        Ok(())
    })
}

/// Add the `seconds` check `name` took to pass on link `link_id`'s head `head`, finished at `finished`, to its
/// repository's history, keeping the newest [`DURATIONS_KEPT`] of that check. Nothing for a link with no row.
fn record_duration(
    db: &Db,
    key: &str,
    link_id: i64,
    head: &str,
    name: &str,
    seconds: f64,
    finished: f64,
) -> Result<(), Error> {
    db.conn().execute(
        "INSERT INTO check_durations (workspace, repo, name, head, seconds, finished)
         SELECT ?1, repo, ?3, ?4, ?5, ?6 FROM task_links WHERE workspace=?1 AND link_id=?2
         ON CONFLICT (workspace, repo, name, head) DO UPDATE SET
           seconds=excluded.seconds, finished=excluded.finished",
        params![key, link_id, name, head, seconds, finished],
    )?;
    db.conn().execute(
        "DELETE FROM check_durations
          WHERE workspace=?1 AND name=?3
            AND repo=(SELECT repo FROM task_links WHERE workspace=?1 AND link_id=?2)
            AND head NOT IN (
              SELECT d.head FROM check_durations d
               WHERE d.workspace=?1 AND d.name=?3
                 AND d.repo=(SELECT repo FROM task_links WHERE workspace=?1 AND link_id=?2)
               ORDER BY d.finished DESC LIMIT ?4)",
        params![key, link_id, name, DURATIONS_KEPT],
    )?;
    Ok(())
}

/// The usual time each check of workspace `key` takes to pass, in seconds, by repository then check name: the median of
/// its newest [`USUAL_SAMPLES`] passed runs. A check with fewer than [`USUAL_MIN_SAMPLES`] has none.
pub fn usual_seconds(db: &Db, key: &str) -> Result<HashMap<String, HashMap<String, f64>>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT repo, name, seconds FROM check_durations WHERE workspace=?1
          ORDER BY repo, name, finished DESC",
    )?;
    let mut runs: HashMap<String, HashMap<String, Vec<f64>>> = HashMap::new();
    for row in stmt.query_map(params![key], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, f64>(2)?,
        ))
    })? {
        let (repo, name, seconds) = row?;
        let newest = runs.entry(repo).or_default().entry(name).or_default();
        if newest.len() < USUAL_SAMPLES {
            newest.push(seconds);
        }
    }
    Ok(runs
        .into_iter()
        .map(|(repo, checks)| {
            let usual = checks
                .into_iter()
                .filter_map(|(name, seconds)| Some((name, median(seconds)?)))
                .collect();
            (repo, usual)
        })
        .filter(|(_, checks): &(String, HashMap<String, f64>)| !checks.is_empty())
        .collect())
}

/// The median of `seconds`; none with fewer than [`USUAL_MIN_SAMPLES`].
fn median(mut seconds: Vec<f64>) -> Option<f64> {
    if seconds.len() < USUAL_MIN_SAMPLES {
        return None;
    }
    seconds.sort_by(f64::total_cmp);
    let mid = seconds.len() / 2;
    if seconds.len().is_multiple_of(2) {
        Some((seconds.get(mid - 1)? + seconds.get(mid)?) / 2.0)
    } else {
        seconds.get(mid).copied()
    }
}

const CHECK_ROW_SQL: &str =
    "SELECT link_id, head, name, url, state, since, step, log, queued, started, finished
     FROM task_link_checks";

/// One `task_link_checks` row as [`CHECK_ROW_SQL`] selects it, its state still the stored text.
struct CheckRow {
    link_id: i64,
    head: String,
    name: String,
    url: String,
    state: String,
    since: f64,
    step: Option<String>,
    log: Option<String>,
    queued: bool,
    started: Option<f64>,
    finished: Option<f64>,
}

fn check_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<CheckRow> {
    Ok(CheckRow {
        link_id: r.get(0)?,
        head: r.get(1)?,
        name: r.get(2)?,
        url: r.get(3)?,
        state: r.get(4)?,
        since: r.get(5)?,
        step: r.get(6)?,
        log: r.get(7)?,
        queued: r.get(8)?,
        started: r.get(9)?,
        finished: r.get(10)?,
    })
}

/// Fold `rows` (by link, then name) into each link's head and its checks.
fn fold_checks(
    rows: impl Iterator<Item = rusqlite::Result<CheckRow>>,
) -> Result<HashMap<i64, (String, Vec<LinkCheck>)>, Error> {
    let mut out: HashMap<i64, (String, Vec<LinkCheck>)> = HashMap::new();
    for row in rows {
        let mut row = row?;
        let entry = out.entry(row.link_id).or_default();
        entry.0 = std::mem::take(&mut row.head);
        entry.1.push(link_check(row)?);
    }
    Ok(out)
}

/// The stored check `row` is.
fn link_check(row: CheckRow) -> Result<LinkCheck, Error> {
    let state = CheckState::parse(&row.state).ok_or_else(|| {
        Error::internal(format!(
            "check state {:?} of link {}: expected pass, fail or pending",
            row.state, row.link_id
        ))
    })?;
    Ok(LinkCheck {
        check: CiCheck {
            name: row.name,
            url: row.url,
        },
        state,
        since: row.since,
        step: row.step,
        log: row.log,
        queued: row.queued,
        started: row.started,
        finished: row.finished,
    })
}

/// The head link `link_id`'s checks were last read on, and those checks by name; `None` when none was read.
pub fn checks_of(
    db: &Db,
    key: &str,
    link_id: i64,
) -> Result<Option<(String, Vec<LinkCheck>)>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "{CHECK_ROW_SQL} WHERE workspace=?1 AND link_id=?2 ORDER BY name"
    ))?;
    let rows = stmt.query_map(params![key, link_id], check_row)?;
    Ok(fold_checks(rows)?.remove(&link_id))
}

/// Branch checks of the requested tasks, joined to each current link's observed head.
/// An unobserved replacement link must not expose rows orphaned by its predecessor.
pub fn checks_of_tasks(
    db: &Db,
    key: &str,
    slugs: &[String],
) -> Result<HashMap<i64, (String, Vec<LinkCheck>)>, Error> {
    let slugs_json = serde_json::to_string(slugs).map_err(Error::internal)?;
    let mut stmt = db.conn().prepare(&format!(
        "{CHECK_ROW_SQL} WHERE workspace=?1 AND (link_id, head) IN (
            SELECT p.link_id, p.checks_head FROM task_links p WHERE p.workspace=?1
              AND p.slug IN (SELECT value FROM json_each(?2))) ORDER BY link_id, name"
    ))?;
    let rows = stmt.query_map(params![key, slugs_json], check_row)?;
    fold_checks(rows)
}

/// Which trunk CI a link's trunk checks are: `main` the push pipeline of its merge commit on its base, `queue` écluse's
/// build of its merge-queue candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TrunkCiKind {
    Main,
    Queue,
}

impl TrunkCiKind {
    pub fn as_str(self) -> &'static str {
        match self {
            TrunkCiKind::Main => "main",
            TrunkCiKind::Queue => "queue",
        }
    }

    fn parse(text: &str) -> Option<TrunkCiKind> {
        match text {
            "main" => Some(TrunkCiKind::Main),
            "queue" => Some(TrunkCiKind::Queue),
            _ => None,
        }
    }
}

/// Record `reads`, the checks of `kind` read now on commit `sha` for link `link_id`, as [`record`] does for a head: a
/// check keeps its `since` while it says the same; a Main check also needs the same run URL to retain its time or
/// failed step. Missing checks and rows read on another SHA go. A duplicate name keeps its worst state.
/// A `queue` check that passed with both GitHub times adds its duration
/// to its repository's `check_durations` as [`record`] does: the merge queue's build runs the head's jobs, so a job
/// shares one history (and one usual time) on both. A `main` check keeps none: main's jobs are not the head's.
pub fn record_trunk(
    db: &Db,
    key: &str,
    link_id: i64,
    kind: TrunkCiKind,
    sha: &str,
    reads: &[CheckRead],
    now: f64,
) -> Result<(), Error> {
    let reads = worst_by_name(reads);
    let names: Vec<&str> = reads.iter().map(|r| r.check.name.as_str()).collect();
    let names_json = serde_json::to_string(&names).map_err(Error::internal)?;
    db.atomically(|| -> Result<(), Error> {
        db.conn().execute(
            "DELETE FROM task_link_trunk_checks WHERE workspace=?1 AND link_id=?2 AND kind=?3
               AND (sha<>?4 OR name NOT IN (SELECT value FROM json_each(?5)))",
            params![key, link_id, kind.as_str(), sha, names_json],
        )?;
        for r in reads {
            db.conn().execute(
                "INSERT INTO task_link_trunk_checks
                   (workspace, link_id, kind, sha, name, state, url, since, queued, started, finished)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
                 ON CONFLICT (workspace, link_id, kind, name) DO UPDATE SET
                   url=excluded.url,
                   since=CASE WHEN task_link_trunk_checks.state=excluded.state
                               AND (excluded.kind<>'main' OR task_link_trunk_checks.url=excluded.url)
                              THEN task_link_trunk_checks.since ELSE excluded.since END,
                   step=CASE WHEN task_link_trunk_checks.state=excluded.state
                              AND (excluded.kind<>'main' OR task_link_trunk_checks.url=excluded.url)
                             THEN task_link_trunk_checks.step END,
                   state=excluded.state,
                   queued=excluded.queued,
                   started=excluded.started,
                   finished=excluded.finished
                 WHERE excluded.kind<>'main'
                    OR task_link_trunk_checks.state IS NOT excluded.state
                    OR task_link_trunk_checks.url IS NOT excluded.url
                    OR task_link_trunk_checks.queued IS NOT excluded.queued
                    OR task_link_trunk_checks.started IS NOT excluded.started
                    OR task_link_trunk_checks.finished IS NOT excluded.finished",
                params![
                    key,
                    link_id,
                    kind.as_str(),
                    sha,
                    r.check.name,
                    r.state.as_str(),
                    r.check.url,
                    now,
                    r.queued,
                    r.started,
                    r.finished
                ],
            )?;
            if let (TrunkCiKind::Queue, CheckState::Pass, Some(started), Some(finished)) =
                (kind, r.state, r.started, r.finished)
                && finished >= started
            {
                record_duration(db, key, link_id, sha, &r.check.name, finished - started, finished)?;
            }
        }
        Ok(())
    })
}

/// The merged slot of link `p` still carries this pull request into its effective base.
macro_rules! main_merged_slot_sql {
    () => {
        concat!(
            "EXISTS (SELECT 1 FROM merge_slot q WHERE q.workspace=p.workspace AND q.slot_no=p.slot_no
                       AND q.slug=p.slug AND lower(q.repo)=p.repo AND q.pr=p.pr AND q.state='merged'
                       AND q.base=",
            $crate::store::task_links::link_base_sql!(),
            ")"
        )
    };
}
pub(crate) use main_merged_slot_sql;

/// An observation `o` still authenticates Main checks of the current task link `p`.
macro_rules! main_observation_match_sql {
    () => {
        concat!(
            "o.workspace=p.workspace AND o.link_id=p.link_id AND o.repo=p.repo AND o.repo_id=p.repo_id
               AND p.repo_id>0 AND o.pr=p.pr AND o.slot_no=p.slot_no AND o.merge_sha=p.merge_sha AND p.state='merged'
               AND o.base=",
            $crate::store::task_links::link_base_sql!(),
            " AND EXISTS (SELECT 1 FROM ticket_assignments a WHERE a.workspace=p.workspace AND a.slug=p.slug
                              AND a.incarnation=o.incarnation)
              AND ",
            $crate::store::task_link_checks::main_merged_slot_sql!(),
        )
    };
}
pub(crate) use main_observation_match_sql;

struct CurrentMainLink {
    sample_key: Option<String>,
}

fn current_main_link(
    db: &Db,
    key: &str,
    link: &MergedLink,
) -> Result<Option<CurrentMainLink>, Error> {
    Ok(db
        .conn()
        .query_row(
            concat!(
                "SELECT o.sample_key FROM task_links p
                   LEFT JOIN ticket_assignments a ON a.workspace=p.workspace AND a.slug=p.slug
                   LEFT JOIN task_link_main_observations o ON ",
                main_observation_match_sql!(),
                " WHERE p.workspace=?1 AND p.link_id=?2 AND p.slug=?3 AND a.incarnation IS ?4
                    AND p.repo=?5 AND (CASE WHEN p.repo_id>0 THEN p.repo_id END) IS ?6
                    AND p.pr=?7 AND p.slot_no=?8 AND p.merge_sha=?9 AND p.state='merged'
                    AND ",
                link_base_sql!(),
                "=?10 AND ",
                main_merged_slot_sql!(),
            ),
            params![
                key,
                link.link_id,
                link.slug,
                link.incarnation,
                link.repo,
                link.repo_id,
                link.pr,
                link.slot_no,
                link.merge_sha,
                link.base
            ],
            |row| {
                Ok(CurrentMainLink {
                    sample_key: row.get(0)?,
                })
            },
        )
        .optional()?)
}

fn attest_main_sample(
    db: &Db,
    key: &str,
    link: &MergedLink,
    repo_id: i64,
    incarnation: i64,
) -> Result<(), Error> {
    // The change triggers already cleared any replaced sample; a no-op refresh keeps its key.
    db.conn().execute(
        "INSERT INTO task_link_main_observations
           (workspace, link_id, incarnation, repo, repo_id, pr, base, slot_no, merge_sha, sample_key)
         SELECT ?1,?2,?3,?4,?5,?6,?7,?8,?9,lower(hex(randomblob(16)))
          WHERE NOT EXISTS (SELECT 1 FROM task_link_main_observations WHERE workspace=?1 AND link_id=?2)",
        params![
            key, link.link_id, incarnation, link.repo, repo_id, link.pr, link.base,
            link.slot_no, link.merge_sha
        ],
    )?;
    Ok(())
}

/// Whether the poll identified a different repository than the link's recorded repository.
pub(crate) fn main_repo_mismatch(link: &MergedLink, provider_repo_id: Option<i64>) -> bool {
    matches!(
        (provider_repo_id, link.repo_id),
        (Some(provider), Some(recorded)) if provider > 0 && provider != recorded
    )
}

/// Record Main checks only while the link and its merged slot still match the poll's local snapshot.
/// An exact, nonempty observation authenticates the rows for Atlas; a known repository mismatch
/// revokes that proof without changing the owner checks.
pub(crate) fn record_main_observation(
    db: &Db,
    key: &str,
    link: &MergedLink,
    provider_repo_id: Option<i64>,
    reads: &[CheckRead],
    now: f64,
) -> Result<(), Error> {
    let provider_repo_id = provider_repo_id.filter(|id| *id > 0);
    db.atomically(|| {
        let Some(CurrentMainLink { sample_key }) = current_main_link(db, key, link)? else {
            return Ok(());
        };

        if main_repo_mismatch(link, provider_repo_id) {
            if let Some(sample_key) = sample_key {
                db.conn().execute(
                    "DELETE FROM task_link_main_observations WHERE workspace=?1 AND link_id=?2 AND sample_key=?3",
                    params![key, link.link_id, sample_key],
                )?;
            }
            return Ok(());
        }

        let record = || {
            record_trunk(
                db,
                key,
                link.link_id,
                TrunkCiKind::Main,
                &link.merge_sha,
                reads,
                now,
            )
        };
        let (Some(repo_id), Some(incarnation), Some(_)) =
            (link.repo_id, link.incarnation, provider_repo_id)
        else {
            // Keep the owner bar, but no longer vouch for a refresh without identity.
            db.conn().execute(
                "DELETE FROM task_link_main_observations WHERE workspace=?1 AND link_id=?2",
                params![key, link.link_id],
            )?;
            return record();
        };

        if sample_key.is_none() {
            // Legacy or differently scoped rows must not lend their pending times or failed steps to this proof.
            db.conn().execute(
                "DELETE FROM task_link_trunk_checks WHERE workspace=?1 AND link_id=?2 AND kind='main'",
                params![key, link.link_id],
            )?;
        }
        record()?;
        if !reads.is_empty() {
            attest_main_sample(db, key, link, repo_id, incarnation)?;
        }
        Ok(())
    })
}

/// Enrich only the check from the same exact local Main poll. A changed step replaces an existing sample key;
/// a step write cannot attest a sample that was not already proved.
pub(crate) fn record_main_step(
    db: &Db,
    key: &str,
    link: &MergedLink,
    provider_repo_id: Option<i64>,
    check: &CiCheck,
    step: &str,
) -> Result<(), Error> {
    let provider_repo_id = provider_repo_id.filter(|id| *id > 0);
    if main_repo_mismatch(link, provider_repo_id) {
        return Ok(());
    }
    db.atomically(|| {
        let Some(CurrentMainLink { sample_key }) = current_main_link(db, key, link)? else {
            return Ok(());
        };
        let proof = link
            .repo_id
            .zip(link.incarnation)
            .filter(|(repo_id, _)| Some(*repo_id) == provider_repo_id);
        if sample_key.is_some() && proof.is_none() {
            return Ok(());
        }
        let changed = db.conn().execute(
            "UPDATE task_link_trunk_checks SET step=?6
              WHERE workspace=?1 AND link_id=?2 AND kind='main' AND sha=?3 AND name=?4 AND url=?5
                AND state='fail' AND step IS NOT ?6",
            params![
                key,
                link.link_id,
                link.merge_sha,
                check.name,
                check.url,
                step
            ],
        )?;
        if changed != 0
            && sample_key.is_some()
            && let Some((repo_id, incarnation)) = proof
        {
            attest_main_sample(db, key, link, repo_id, incarnation)?;
        }
        Ok(())
    })
}

/// Record `step`, the failed step read for trunk check `name` of `kind` on link `link_id`'s commit `sha`, while that check
/// is still recorded red there; a later state change drops it ([`record_trunk`]).
#[allow(
    clippy::too_many_arguments,
    reason = "one trunk check's whole key, and the step"
)]
#[cfg(test)]
fn record_trunk_step(
    db: &Db,
    key: &str,
    link_id: i64,
    kind: TrunkCiKind,
    sha: &str,
    name: &str,
    step: &str,
) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE task_link_trunk_checks SET step=?6
          WHERE workspace=?1 AND link_id=?2 AND kind=?3 AND sha=?4 AND name=?5 AND state='fail'",
        params![key, link_id, kind.as_str(), sha, name, step],
    )?;
    Ok(())
}

/// Whether a check of `kind` of some link of workspace `key`, recorded since `since`, still runs.
pub fn trunk_running(db: &Db, key: &str, kind: TrunkCiKind, since: f64) -> Result<bool, Error> {
    Ok(db.conn().query_row(
        "SELECT EXISTS (SELECT 1 FROM task_link_trunk_checks
           WHERE workspace=?1 AND kind=?2 AND state='pending' AND since>=?3)",
        params![key, kind.as_str(), since],
        |r| r.get(0),
    )?)
}

/// One link's trunk CI of one kind: the commit read and its checks by name.
#[derive(Debug, Clone, PartialEq)]
pub struct TrunkChecks {
    pub kind: TrunkCiKind,
    pub sha: String,
    pub checks: Vec<LinkCheck>,
    /// The opaque proof of these Main checks, absent for unmatched rows and Queue.
    pub sample_key: Option<String>,
}

/// The trunk checks of every link of the tasks `slugs` of workspace `key` that has any, by link, `main` before `queue`.
pub fn trunk_of_tasks(
    db: &Db,
    key: &str,
    slugs: &[String],
) -> Result<HashMap<i64, Vec<TrunkChecks>>, Error> {
    let slugs_json = serde_json::to_string(slugs).map_err(Error::internal)?;
    let mut stmt = db.conn().prepare(concat!(
        "SELECT c.link_id, c.kind, c.sha, c.name, c.url, c.state, c.since, c.queued, c.started, c.finished, c.step,
                o.sample_key
           FROM task_link_trunk_checks c JOIN task_links p ON p.workspace=c.workspace AND p.link_id=c.link_id
           LEFT JOIN task_link_main_observations o ON c.kind='main' AND c.sha=o.merge_sha AND ",
        main_observation_match_sql!(),
        " WHERE c.workspace=?1 AND p.slug IN (SELECT value FROM json_each(?2))
          ORDER BY c.link_id, c.kind, c.name",
    ))?;
    let rows = stmt.query_map(params![key, slugs_json], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            CheckRow {
                link_id: r.get(0)?,
                head: String::new(),
                name: r.get(3)?,
                url: r.get(4)?,
                state: r.get(5)?,
                since: r.get(6)?,
                step: r.get(10)?,
                log: None,
                queued: r.get(7)?,
                started: r.get(8)?,
                finished: r.get(9)?,
            },
            r.get::<_, Option<String>>(11)?,
        ))
    })?;
    let mut out: HashMap<i64, Vec<TrunkChecks>> = HashMap::new();
    for row in rows {
        let (link_id, kind_text, sha, row, sample_key) = row?;
        let kind = TrunkCiKind::parse(&kind_text).ok_or_else(|| {
            Error::internal(format!(
                "task_link_trunk_checks.kind {kind_text:?} of link {link_id}: expected main or queue"
            ))
        })?;
        let check = link_check(row)?;
        let of_link = out.entry(link_id).or_default();
        match of_link.last_mut() {
            Some(last) if last.kind == kind => {
                if last.sample_key != sample_key {
                    last.sample_key = None;
                }
                last.checks.push(check);
            }
            _ => of_link.push(TrunkChecks {
                kind,
                sha,
                checks: vec![check],
                sample_key,
            }),
        }
    }
    Ok(out)
}

/// Record the failed step of check `name` on link `link_id`'s head `head` and its log around the cause. Nothing when
/// the row is gone (a newer head was read meanwhile).
pub fn record_step(
    db: &Db,
    key: &str,
    link_id: i64,
    head: &str,
    name: &str,
    step: &str,
    log: &str,
) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE task_link_checks SET step=?1, log=?2
          WHERE workspace=?3 AND link_id=?4 AND head=?5 AND name=?6",
        params![step, log, key, link_id, head, name],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;
    use crate::store::task_links::merged_since;

    fn read(name: &str, state: CheckState) -> CheckRead {
        CheckRead {
            check: CiCheck {
                name: name.to_owned(),
                url: format!("https://ci/{name}"),
            },
            state,
            queued: false,
            started: None,
            finished: None,
        }
    }

    fn passed(name: &str, started: f64, finished: f64) -> CheckRead {
        CheckRead {
            started: Some(started),
            finished: Some(finished),
            ..read(name, CheckState::Pass)
        }
    }

    fn with_link(db: &Db, link_id: i64, repo: &str) {
        db.conn()
            .execute(
                "INSERT INTO task_links (workspace, link_id, slug, repo, base, branch, pr, state, how, seen_ts)
                 VALUES ('w', ?1, 't', ?2, 'main', 'feat/t', ?1, 'open', 'branch', 0)",
                params![link_id, repo],
            )
            .unwrap();
    }

    #[test]
    fn a_passed_run_adds_its_duration_and_the_usual_is_the_median_of_three_or_more() {
        let db = db();
        db.conn()
            .execute_batch(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('w', 0, 0);
                 INSERT INTO subjects (workspace, slug, title, created_ts) VALUES ('w', 't', '', 0);",
            )
            .unwrap();
        with_link(&db, 1, "o/r");
        with_link(&db, 2, "o/q");
        record(&db, "w", 1, "h1", &[passed("rust", 100.0, 400.0)], 500.0).unwrap();
        record(&db, "w", 1, "h2", &[passed("rust", 100.0, 200.0)], 500.0).unwrap();
        assert_eq!(
            usual_seconds(&db, "w").unwrap(),
            HashMap::new(),
            "two runs tell no usual time"
        );
        record(&db, "w", 1, "h2", &[passed("rust", 100.0, 200.0)], 600.0).unwrap();
        assert_eq!(
            usual_seconds(&db, "w").unwrap().len(),
            0,
            "a head counts once"
        );
        record(&db, "w", 1, "h3", &[passed("rust", 100.0, 1100.0)], 700.0).unwrap();
        record(&db, "w", 2, "h4", &[passed("rust", 0.0, 9.0)], 700.0).unwrap();
        let mut pending = read("web", CheckState::Pending);
        pending.started = Some(100.0);
        record(&db, "w", 1, "h5", &[pending], 800.0).unwrap();
        assert_eq!(
            usual_seconds(&db, "w").unwrap(),
            HashMap::from([(
                "o/r".to_owned(),
                HashMap::from([("rust".to_owned(), 300.0)])
            )]),
            "the median of 100, 300 and 1000; another repository's run and a running check count apart"
        );
        let (_, checks) = checks_of(&db, "w", 1).unwrap().unwrap();
        assert_eq!(
            (checks[0].queued, checks[0].started, checks[0].finished),
            (false, Some(100.0), None)
        );
    }

    #[test]
    fn a_check_keeps_only_its_newest_durations() {
        let db = db();
        db.conn()
            .execute_batch(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('w', 0, 0);
                 INSERT INTO subjects (workspace, slug, title, created_ts) VALUES ('w', 't', '', 0);",
            )
            .unwrap();
        with_link(&db, 1, "o/r");
        for i in 0..25 {
            let at = f64::from(i) * 100.0;
            record(
                &db,
                "w",
                1,
                &format!("h{i}"),
                &[passed("rust", at, at + 10.0)],
                at,
            )
            .unwrap();
        }
        let kept: i64 = db
            .conn()
            .query_row("SELECT count(*) FROM check_durations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(kept, DURATIONS_KEPT);
    }

    fn db() -> Db {
        overlord_db::testdb()
    }

    #[test]
    fn a_check_keeps_its_since_while_it_says_the_same_and_a_new_head_starts_over() {
        let db = db();
        record(
            &db,
            "w",
            1,
            "h1",
            &[read("rust", CheckState::Pending)],
            10.0,
        )
        .unwrap();
        record(
            &db,
            "w",
            1,
            "h1",
            &[read("rust", CheckState::Pending)],
            20.0,
        )
        .unwrap();
        let (head, checks) = checks_of(&db, "w", 1).unwrap().unwrap();
        assert_eq!((head.as_str(), checks[0].since), ("h1", 10.0));
        record(&db, "w", 1, "h1", &[read("rust", CheckState::Fail)], 30.0).unwrap();
        record_step(&db, "w", 1, "h1", "rust", "rust/test", "boom").unwrap();
        record(&db, "w", 1, "h1", &[read("rust", CheckState::Fail)], 40.0).unwrap();
        let (_, checks) = checks_of(&db, "w", 1).unwrap().unwrap();
        assert_eq!(
            (checks[0].state, checks[0].since, checks[0].step.as_deref()),
            (CheckState::Fail, 30.0, Some("rust/test")),
            "a red check keeps when it turned red and its failed step"
        );
        record(&db, "w", 1, "h2", &[read("web", CheckState::Pass)], 50.0).unwrap();
        let (head, checks) = checks_of(&db, "w", 1).unwrap().unwrap();
        assert_eq!(head, "h2");
        assert_eq!(checks.len(), 1, "the older head's rows are gone");
        assert_eq!(checks[0].check.name, "web");
    }

    #[test]
    fn a_check_gone_from_the_head_is_dropped_and_another_links_checks_stay() {
        let db = db();
        record(
            &db,
            "w",
            1,
            "h1",
            &[
                read("rust", CheckState::Fail),
                read("web", CheckState::Pass),
            ],
            10.0,
        )
        .unwrap();
        record(&db, "w", 2, "h9", &[read("rust", CheckState::Pass)], 10.0).unwrap();
        record(&db, "w", 1, "h1", &[read("web", CheckState::Pass)], 20.0).unwrap();
        let (_, checks) = checks_of(&db, "w", 1).unwrap().unwrap();
        assert_eq!(checks.len(), 1);
        assert_eq!(checks[0].check.name, "web");
        assert_eq!(checks_of(&db, "w", 2).unwrap().unwrap().1.len(), 1);
        assert_eq!(checks_of(&db, "w", 3).unwrap(), None);
    }

    /// A trunk CI as `(kind, sha, [(name, state, since)])`.
    type TrunkState = (TrunkCiKind, String, Vec<(String, CheckState, f64)>);

    fn trunk_states(db: &Db, link_id: i64) -> Vec<TrunkState> {
        trunk_of_tasks(db, "w", &["t".to_owned()])
            .unwrap()
            .remove(&link_id)
            .unwrap_or_default()
            .into_iter()
            .map(|t| {
                let checks = t
                    .checks
                    .into_iter()
                    .map(|c| (c.check.name, c.state, c.since))
                    .collect();
                (t.kind, t.sha, checks)
            })
            .collect()
    }

    fn merged_db() -> Db {
        let db = db();
        db.conn()
            .execute_batch(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('w', 0, 0);
                 INSERT INTO subjects (workspace, slug, title, created_ts) VALUES ('w', 't', '', 0);
                 INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, state, ordered_ts, updated_ts)
                 VALUES ('w', 1, 'O/R', 'main', 't', 'Ann', 1, 'merged', 0, 0);
                 INSERT INTO merge_event (workspace, slot_no, ts, kind) VALUES ('w', 1, 5, 'merged');
                 INSERT INTO task_links (workspace, link_id, slug, repo, repo_id, pr, state, how, slot_no, merge_sha, seen_ts)
                 VALUES ('w', 1, 't', 'o/r', 42, 1, 'merged', 'merge-slot', 1, 'landed', 5);",
            )
            .unwrap();
        db
    }

    fn merged_link(db: &Db) -> MergedLink {
        merged_since(db, "w", 0.0).unwrap().pop().unwrap()
    }

    fn trunk(db: &Db) -> Vec<TrunkChecks> {
        trunk_of_tasks(db, "w", &["t".to_owned()])
            .unwrap()
            .remove(&1)
            .unwrap_or_default()
    }

    #[test]
    fn a_new_main_proof_cannot_inherit_checks_from_a_prior_repository_and_never_touches_queue() {
        let db = merged_db();
        let link = merged_link(&db);
        let checks = [
            read("rust", CheckState::Fail),
            read("web", CheckState::Pending),
        ];
        for kind in [TrunkCiKind::Main, TrunkCiKind::Queue] {
            record_trunk(&db, "w", 1, kind, "landed", &checks, 10.0).unwrap();
            record_trunk_step(&db, "w", 1, kind, "landed", "rust", "old test step").unwrap();
        }
        let queue_before = trunk(&db).pop().unwrap();
        db.conn()
            .execute(
                "INSERT INTO task_link_main_observations
                   (workspace, link_id, incarnation, repo, repo_id, pr, base, slot_no, merge_sha, sample_key)
                 SELECT 'w', 1, incarnation, 'o/r', 7, 1, 'main', 1, 'landed', 'retired'
                   FROM ticket_assignments WHERE workspace='w' AND slug='t'",
                [],
            )
            .unwrap();

        record_main_observation(&db, "w", &link, Some(42), &checks, 20.0).unwrap();

        let shown = trunk(&db);
        let main = &shown[0];
        let key = main.sample_key.as_deref().unwrap();
        assert_ne!(key, "retired");
        assert_eq!(
            (main.checks[0].since, main.checks[0].step.as_deref()),
            (20.0, None)
        );
        assert_eq!(main.checks[1].since, 20.0);
        assert_eq!(shown[1], queue_before);
        assert_eq!(shown[1].sample_key, None);
    }

    #[test]
    fn a_delayed_main_result_cannot_overwrite_the_current_owner_bar() {
        for changed in [
            "UPDATE task_links SET repo_id=43",
            "UPDATE task_links SET merge_sha='different'",
            "UPDATE merge_slot SET state='cancelled'",
            "UPDATE merge_slot SET base='other'",
            "DELETE FROM subjects WHERE workspace='w' AND slug='t';
             INSERT INTO subjects (workspace, slug, title, created_ts) VALUES ('w', 't', '', 0);",
        ] {
            let db = merged_db();
            let old = merged_link(&db);
            record_trunk(
                &db,
                "w",
                1,
                TrunkCiKind::Main,
                "landed",
                &[read("current", CheckState::Pass)],
                20.0,
            )
            .unwrap();
            db.conn().execute_batch(changed).unwrap();
            let before = trunk(&db);

            record_main_observation(
                &db,
                "w",
                &old,
                Some(42),
                &[read("stale", CheckState::Fail)],
                30.0,
            )
            .unwrap();

            assert_eq!(trunk(&db), before, "{changed}");
        }
    }

    #[test]
    fn a_stale_main_mismatch_cannot_revoke_a_replacement_links_proof() {
        let db = merged_db();
        let old = merged_link(&db);
        db.conn()
            .execute("UPDATE task_links SET repo_id=43", [])
            .unwrap();
        let replacement = merged_link(&db);
        let checks = [read("web", CheckState::Pending)];
        record_main_observation(&db, "w", &replacement, Some(43), &checks, 20.0).unwrap();
        let before = trunk(&db);
        assert!(before[0].sample_key.is_some());

        record_main_observation(&db, "w", &old, Some(43), &[], 30.0).unwrap();

        assert_eq!(trunk(&db), before);
    }

    #[test]
    fn a_reused_branch_link_never_inherits_a_prior_repositorys_failure_details() {
        let db = merged_db();
        let mut failure = read("rust", CheckState::Fail);
        let head = "same head in both repositories";
        record(&db, "w", 1, head, std::slice::from_ref(&failure), 10.0).unwrap();
        record_step(&db, "w", 1, head, "rust", "old repo step", "old repo log").unwrap();

        crate::store::tickets::remove(&db, "w", "t").unwrap();
        db.conn().execute_batch(
            "INSERT INTO subjects (workspace, slug, title, created_ts) VALUES ('w','mirror','',15);
             INSERT INTO task_links (workspace,slug,repo,repo_id,pr,state,how,seen_ts)
             VALUES ('w','mirror','mirror/r',43,1,'open','recorded',15);",
        ).unwrap();
        assert_eq!(db.conn().last_insert_rowid(), 1);
        failure.check.url = "https://ci/mirror/rust".into();
        record(&db, "w", 1, head, &[failure], 20.0).unwrap();

        let (_, checks) = checks_of(&db, "w", 1).unwrap().unwrap();
        assert_eq!(checks[0].state, CheckState::Fail);
        assert_eq!(checks[0].since, 20.0);
        assert_eq!(checks[0].step, None);
        assert_eq!(checks[0].log, None);
    }

    #[test]
    fn exact_main_keeps_a_key_only_for_an_unchanged_sample() {
        let db = merged_db();
        let link = merged_link(&db);
        let mut checks = vec![
            read("rust", CheckState::Fail),
            read("web", CheckState::Pending),
        ];
        record_main_observation(&db, "w", &link, Some(42), &checks, 10.0).unwrap();
        let key = trunk(&db).remove(0).sample_key.unwrap();
        record_main_step(&db, "w", &link, Some(42), &checks[0].check, "test").unwrap();
        let enriched = trunk(&db).remove(0).sample_key.unwrap();
        assert_ne!(enriched, key);
        record_main_step(&db, "w", &link, Some(43), &checks[0].check, "other repo").unwrap();
        record_main_step(&db, "w", &link, None, &checks[0].check, "unproved refresh").unwrap();
        checks.push(read("z", CheckState::Pass));

        record_main_observation(&db, "w", &link, Some(42), &checks, 20.0).unwrap();

        let before = trunk(&db);
        let main = &before[0];
        let refreshed = main.sample_key.as_deref().unwrap();
        assert_ne!(refreshed, enriched);
        record_main_observation(&db, "w", &link, Some(42), &checks, 24.0).unwrap();
        assert_eq!(
            trunk(&db),
            before,
            "the same observations keep the same key"
        );
        assert_eq!(
            (main.checks[0].since, main.checks[0].step.as_deref()),
            (10.0, Some("test"))
        );
        assert_eq!(main.checks[1].since, 10.0);
        assert_eq!(main.checks[2].check.name, "z");

        record_main_observation(&db, "w", &link, Some(42), &[], 30.0).unwrap();
        assert_eq!(trunk(&db), []);
        record_main_observation(&db, "w", &link, Some(42), &checks, 40.0).unwrap();
        let new_key = trunk(&db).remove(0).sample_key.unwrap();
        assert_ne!(
            new_key, refreshed,
            "an empty observation ends the prior sample"
        );
    }

    #[test]
    fn a_main_rerun_at_the_same_commit_cannot_inherit_the_previous_runs_age_or_failed_step() {
        let db = merged_db();
        let link = merged_link(&db);
        let mut checks = [
            read("rust", CheckState::Fail),
            read("web", CheckState::Pending),
        ];
        record_main_observation(&db, "w", &link, Some(42), &checks, 10.0).unwrap();
        let previous_rust = checks[0].check.clone();
        record_main_step(&db, "w", &link, Some(42), &previous_rust, "previous step").unwrap();
        let stale_capture = trunk(&db).remove(0).sample_key.unwrap();

        checks[0].check.url = "https://ci/rust/rerun".into();
        checks[1].check.url = "https://ci/web/rerun".into();
        record_main_observation(&db, "w", &link, Some(42), &checks, 20.0).unwrap();
        record_main_step(
            &db,
            "w",
            &link,
            Some(42),
            &previous_rust,
            "late step from old run",
        )
        .unwrap();

        let shown = trunk(&db);
        let main = &shown[0];
        assert_ne!(main.sample_key.as_deref().unwrap(), stale_capture);
        assert_eq!(main.checks[0].check.url, checks[0].check.url);
        assert_eq!(main.checks[0].step, None);
        assert_eq!(main.checks[0].since, 20.0);
        assert_eq!(main.checks[1].since, 20.0);
    }

    #[test]
    fn missing_provider_or_local_identity_only_refreshes_owner_main() {
        for (setup, provider_id) in [
            ("", None),
            ("UPDATE task_links SET repo_id=NULL", Some(42)),
            (
                "DELETE FROM ticket_assignments WHERE workspace='w' AND slug='t'",
                Some(42),
            ),
        ] {
            let db = merged_db();
            db.conn().execute_batch(setup).unwrap();
            let link = merged_link(&db);
            let checks = [read("web", CheckState::Pending)];

            record_main_observation(&db, "w", &link, provider_id, &checks, 10.0).unwrap();
            record_main_observation(&db, "w", &link, provider_id, &checks, 20.0).unwrap();

            let main = trunk(&db).remove(0);
            assert_eq!(
                (main.checks[0].since, main.sample_key),
                (10.0, None),
                "{setup}"
            );
        }

        let db = merged_db();
        let link = merged_link(&db);
        record_main_observation(
            &db,
            "w",
            &link,
            Some(42),
            &[read("web", CheckState::Pass)],
            10.0,
        )
        .unwrap();
        record_main_observation(
            &db,
            "w",
            &link,
            None,
            &[read("web", CheckState::Fail)],
            20.0,
        )
        .unwrap();
        let main = trunk(&db).remove(0);
        assert_eq!(
            (main.checks[0].state, main.sample_key),
            (CheckState::Fail, None),
            "an unproved update cannot wear the prior proof"
        );
    }

    #[test]
    fn trunk_checks_are_kept_per_kind_and_a_new_sha_replaces_only_its_kinds_rows() {
        let db = db();
        db.conn()
            .execute_batch(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('w', 0, 0);
                 INSERT INTO subjects (workspace, slug, title, created_ts) VALUES ('w', 't', '', 0);",
            )
            .unwrap();
        with_link(&db, 1, "o/r");
        let main = TrunkCiKind::Main;
        let queue = TrunkCiKind::Queue;
        record_trunk(
            &db,
            "w",
            1,
            main,
            "m1",
            &[read("main / rust", CheckState::Pending)],
            10.0,
        )
        .unwrap();
        record_trunk(
            &db,
            "w",
            1,
            queue,
            "q1",
            &[
                read("main / rust", CheckState::Pending),
                read("main / web", CheckState::Pass),
            ],
            10.0,
        )
        .unwrap();
        record_trunk(
            &db,
            "w",
            1,
            main,
            "m1",
            &[read("main / rust", CheckState::Pending)],
            20.0,
        )
        .unwrap();
        assert_eq!(
            trunk_states(&db, 1),
            [
                (
                    main,
                    "m1".to_owned(),
                    vec![("main / rust".to_owned(), CheckState::Pending, 10.0)]
                ),
                (
                    queue,
                    "q1".to_owned(),
                    vec![
                        ("main / rust".to_owned(), CheckState::Pending, 10.0),
                        ("main / web".to_owned(), CheckState::Pass, 10.0),
                    ]
                ),
            ],
            "a check keeps its since while it says the same; main before queue"
        );
        record_trunk(
            &db,
            "w",
            1,
            queue,
            "q2",
            &[read("main / rust", CheckState::Fail)],
            30.0,
        )
        .unwrap();
        assert_eq!(
            trunk_states(&db, 1),
            [
                (
                    main,
                    "m1".to_owned(),
                    vec![("main / rust".to_owned(), CheckState::Pending, 10.0)]
                ),
                (
                    queue,
                    "q2".to_owned(),
                    vec![("main / rust".to_owned(), CheckState::Fail, 30.0)]
                ),
            ],
            "a new candidate replaces every queue row and leaves main's alone"
        );
        assert_eq!(
            checks_of(&db, "w", 1).unwrap(),
            None,
            "the head's checks stay apart"
        );
        let durations: i64 = db
            .conn()
            .query_row("SELECT count(*) FROM check_durations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(durations, 0, "a trunk check adds no head duration");
    }

    #[test]
    fn a_name_read_twice_keeps_its_worst_state_whatever_the_order() {
        let db = db();
        record(
            &db,
            "w",
            1,
            "h1",
            &[
                read("rust", CheckState::Fail),
                read("rust", CheckState::Pass),
                read("web", CheckState::Pass),
                read("web", CheckState::Pending),
            ],
            10.0,
        )
        .unwrap();
        let (_, checks) = checks_of(&db, "w", 1).unwrap().unwrap();
        let states: Vec<(&str, CheckState)> = checks
            .iter()
            .map(|c| (c.check.name.as_str(), c.state))
            .collect();
        assert_eq!(
            states,
            [("rust", CheckState::Fail), ("web", CheckState::Pending)]
        );
    }
}
