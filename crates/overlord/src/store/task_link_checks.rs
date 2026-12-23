//! A link's checks (docs/design/2026-12-12-task-prs): every check GitHub shows on a task link's current head, by name,
//! with what it says, since when, and the failed step and its log once overlordd read them from GitHub Actions. The slots
//! pass and the `prs` pass write them from their GitHub reads ([`record`]); the merge flow, the supervisor and the
//! task table read them. `merge.ignored-checks` applies when a verdict is read (`merge::ci`), not here, so a surface can
//! show an ignored check greyed.

use std::collections::HashMap;
use std::sync::LazyLock;

use overlord_core::Error;
use overlord_core::github::{CheckRead, CheckState, CiCheck};
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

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
        db.conn().execute(
            "UPDATE task_links SET
               checks_head_ts=CASE WHEN checks_head=?1 THEN checks_head_ts ELSE ?2 END,
               checks_head=?1
             WHERE workspace=?3 AND link_id=?4",
            params![head, now, key, link_id],
        )?;
        db.conn().execute(
            "DELETE FROM task_link_checks WHERE workspace=?1 AND link_id=?2 AND head<>?3",
            params![key, link_id, head],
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

/// [`checks_of`] for every link of the tasks `slugs` of workspace `key` that has checks, by link: one read where a
/// surface lists many tasks.
pub fn checks_of_tasks(
    db: &Db,
    key: &str,
    slugs: &[String],
) -> Result<HashMap<i64, (String, Vec<LinkCheck>)>, Error> {
    let slugs_json = serde_json::to_string(slugs).map_err(Error::internal)?;
    let mut stmt = db.conn().prepare(&format!(
        "{CHECK_ROW_SQL} WHERE workspace=?1 AND link_id IN (SELECT p.link_id FROM task_links p WHERE p.workspace=?1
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

/// The PR owner and its lane captured before the Queue request. A numeric link ID alone can be reused.
#[derive(PartialEq, Eq)]
pub(crate) struct QueueLink {
    id: i64,
    incarnation: i64,
    repo_id: Option<i64>,
    slot_no: Option<i64>,
    base: Option<String>,
    checks_head: Option<String>,
    slot_head: Option<String>,
    state: String,
    slot_state: Option<String>,
    lane_revision: i64,
}

impl QueueLink {
    pub(crate) fn base(&self) -> Option<&str> {
        self.base.as_deref()
    }

    fn agrees_with_head(&self, head: &str) -> bool {
        [self.checks_head.as_deref(), self.slot_head.as_deref()]
            .into_iter()
            .all(|known| known.is_none_or(|known| known.is_empty() || known == head))
    }

    fn has_exact_lane(&self, base: &str, head: &str) -> bool {
        let lane_head = if self.slot_no.is_some() {
            self.slot_head.as_deref()
        } else {
            self.checks_head.as_deref()
        };
        self.base() == Some(base) && lane_head == Some(head) && self.agrees_with_head(head)
    }

    fn atlas_eligible(&self) -> bool {
        matches!(self.state.as_str(), "open" | "merged")
            && (self.slot_no.is_none()
                || matches!(
                    self.slot_state.as_deref(),
                    Some("preparing" | "ready" | "called" | "merged")
                ))
    }

    fn from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: r.get(0)?,
            incarnation: r.get(1)?,
            repo_id: r.get(2)?,
            slot_no: r.get(3)?,
            base: r.get(4)?,
            checks_head: r.get(5)?,
            slot_head: r.get(6)?,
            state: r.get(7)?,
            slot_state: r.get(8)?,
            lane_revision: r.get(9)?,
        })
    }
}

const QUEUE_LINKS_SQL: &str = "SELECT p.link_id,a.incarnation,p.repo_id,p.slot_no,
            CASE WHEN p.slot_no IS NULL THEN NULLIF(p.base,'')
                 ELSE NULLIF(q.base,'') END AS base,
            p.checks_head,q.head_sha,p.state,q.state,v.revision,p.repo,p.pr
       FROM task_links p JOIN ticket_assignments a ON a.workspace=p.workspace AND a.slug=p.slug
       JOIN task_link_queue_lane_revisions v ON v.link_id=p.link_id
       LEFT JOIN merge_slot q ON q.workspace=p.workspace AND q.slot_no=p.slot_no
             AND q.slug=p.slug AND lower(q.repo)=p.repo AND q.pr=p.pr
      WHERE p.workspace=?1 AND p.pr IS NOT NULL AND p.state IN ('open','merged','closed')";

fn queue_link(db: &Db, workspace: &str, repo: &str, pr: i64) -> Result<Option<QueueLink>, Error> {
    static LOOKUP: LazyLock<String> =
        LazyLock::new(|| format!("{QUEUE_LINKS_SQL} AND p.repo=lower(?2) AND p.pr=?3"));
    let mut statement = db.conn().prepare_cached(&LOOKUP)?;
    Ok(statement
        .query_row(params![workspace, repo, pr], QueueLink::from_row)
        .optional()?)
}

/// Take the owner/head snapshot before fetching Queue entries, not after: an in-flight response cannot be inherited.
pub(crate) fn queue_links(
    db: &Db,
    workspace: &str,
) -> Result<HashMap<String, HashMap<i64, QueueLink>>, Error> {
    let mut statement = db.conn().prepare_cached(QUEUE_LINKS_SQL)?;
    let mut rows = statement.query([workspace])?;
    let mut links = HashMap::<_, HashMap<_, _>>::new();
    while let Some(row) = rows.next()? {
        links
            .entry(row.get(10)?)
            .or_default()
            .insert(row.get(11)?, QueueLink::from_row(row)?);
    }
    Ok(links)
}

/// The exact legacy candidate still owing a verdict. The writer will recheck ownership and the SHA after fetching it.
pub(crate) fn legacy_queue_candidate(
    db: &Db,
    workspace: &str,
    link: &QueueLink,
) -> Result<Option<String>, Error> {
    let mut statement = db.conn().prepare_cached(
        "SELECT min(c.sha) FROM task_link_trunk_checks c JOIN task_link_queue_lane_revisions v
            ON v.link_id=c.link_id AND v.revision=?3
          WHERE c.workspace=?1 AND c.link_id=?2 AND c.kind='queue'
          HAVING min(c.sha)=max(c.sha) AND max(c.state='pending')",
    )?;
    Ok(statement
        .query_row(params![workspace, link.id, link.lane_revision], |r| {
            r.get(0)
        })
        .optional()?)
}

/// Candidate checks reported for a PR's exact head.
#[derive(Clone, Copy)]
pub(crate) struct QueueCandidate<'a> {
    /// The observed PR's own head, even when another batch entry built the candidate.
    pub head: &'a str,
    pub candidate: &'a str,
    /// Repository ID asserted by GitHub for this exact candidate, not copied from the local link.
    pub repo_id: Option<i64>,
    pub checks: &'a [CheckRead],
}

impl QueueCandidate<'_> {
    fn valid_for(&self, link: &QueueLink) -> bool {
        crate::sha::is_sha40(self.head)
            && crate::sha::is_sha40(self.candidate)
            && !matches!((link.repo_id, self.repo_id),
                (Some(expected), Some(observed)) if expected != observed)
    }
}

/// What the provider saw on one exact queue base for a PR.
#[derive(Clone, Copy)]
pub(crate) enum QueueObservation<'a> {
    Live(QueueCandidate<'a>),
    Recent(QueueCandidate<'a>),
    /// A former base can report a terminal verdict only for the already-stored legacy SHA.
    LegacyTerminal(QueueCandidate<'a>),
    /// The newest attempt has no usable build. An older build can only settle its existing legacy rows.
    Superseded {
        head: &'a str,
    },
}

/// Publish checks and provenance together, under the owner and both heads observed before the provider request.
/// A superseding attempt removes only its own lane's provenance, not the legacy check rows.
///
/// # Errors
///
/// Returns an error if the owner cannot be read or the observation cannot be persisted.
pub(crate) fn record_queue(
    db: &Db,
    workspace: &str,
    (repo, pr): (&str, i64),
    link: &QueueLink,
    base: &str,
    observation: QueueObservation<'_>,
    now: f64,
) -> Result<(), Error> {
    if base.is_empty()
        || (link.base().is_some_and(|known| known != base)
            && !matches!(observation, QueueObservation::LegacyTerminal(_)))
    {
        return Ok(());
    }
    db.atomically(|| -> Result<(), Error> {
        if queue_link(db, workspace, repo, pr)?.as_ref() != Some(link) {
            return Ok(());
        }
        let observed = match observation {
            QueueObservation::Live(c) | QueueObservation::Recent(c)
                if link.agrees_with_head(c.head) =>
            {
                c
            }
            QueueObservation::Live(_) => return Ok(()),
            QueueObservation::Recent(c) | QueueObservation::LegacyTerminal(c) => {
                return settle_queue(db, workspace, link, base, c, now);
            }
            QueueObservation::Superseded { head } => {
                if link.has_exact_lane(base, head) {
                    // This lane has no current candidate. Remove even a receipt for its prior head so
                    // a later push back to that head cannot revive it without a fresh provider observation.
                    db.conn().execute(
                        "DELETE FROM task_link_queue_observations
                          WHERE workspace=?1 AND link_id=?2 AND incarnation=?3 AND repo=lower(?4)
                            AND repo_id=?5 AND pr=?6 AND slot_no IS ?7 AND base=?8",
                        params![workspace, link.id, link.incarnation, repo, link.repo_id, pr, link.slot_no, base],
                    )?;
                }
                return Ok(());
            }
        };
        if !observed.valid_for(link) {
            return Ok(());
        }

        let QueueCandidate {
            head,
            candidate,
            repo_id,
            checks,
        } = observed;
        let verified_repo = repo_id.filter(|&id| {
            Some(id) == link.repo_id
                && id > 0
                && link.has_exact_lane(base, head)
                && link.atlas_eligible()
        });
        let params = params![workspace, link.id, link.incarnation, repo, verified_repo, pr, link.slot_no, base, head, candidate, link.lane_revision];
        if verified_repo.is_some() {
            db.conn().execute(
                "DELETE FROM task_link_trunk_checks
                  WHERE workspace=?1 AND link_id=?2 AND kind='queue' AND NOT EXISTS (
                     SELECT 1 FROM task_link_queue_observations
                      WHERE workspace=?1 AND link_id=?2 AND incarnation=?3 AND repo=lower(?4)
                        AND repo_id=?5 AND pr=?6 AND slot_no IS ?7 AND base=?8 AND head=?9 AND candidate=?10
                        AND lane_revision=?11)",
                params,
            )?;
        }
        record_trunk(db, workspace, link.id, TrunkCiKind::Queue, candidate, checks, now)?;
        if verified_repo.is_some() && !checks.is_empty() {
            db.conn().execute(
                "INSERT INTO task_link_queue_observations
                    (workspace,link_id,incarnation,repo,repo_id,pr,slot_no,base,head,candidate,lane_revision)
                 VALUES (?1,?2,?3,lower(?4),?5,?6,?7,?8,?9,?10,?11)
                 ON CONFLICT (link_id) DO UPDATE SET
                    workspace=excluded.workspace,incarnation=excluded.incarnation,repo=excluded.repo,repo_id=excluded.repo_id,
                    pr=excluded.pr,slot_no=excluded.slot_no,base=excluded.base,head=excluded.head,
                    candidate=excluded.candidate,lane_revision=excluded.lane_revision",
                params,
            )?;
        }
        Ok(())
    })
}

/// Finish a superseded build only if its exact candidate is still stored. The legacy writer's triggers
/// invalidate provenance, so do not touch a candidate already attributed to another lane.
fn settle_queue(
    db: &Db,
    workspace: &str,
    link: &QueueLink,
    base: &str,
    observed: QueueCandidate<'_>,
    now: f64,
) -> Result<(), Error> {
    if !observed.valid_for(link)
        || observed.checks.is_empty()
        || observed
            .checks
            .iter()
            .any(|r| r.state == CheckState::Pending)
    {
        return Ok(());
    }
    let stored: bool = db.conn().query_row(
        "SELECT EXISTS (SELECT 1 FROM task_link_trunk_checks
                  WHERE workspace=?1 AND link_id=?2 AND kind='queue'
                  GROUP BY link_id HAVING min(sha)=?3 AND max(sha)=?3 AND max(state='pending'))
            AND NOT EXISTS (SELECT 1 FROM task_link_queue_observations
                  WHERE workspace=?1 AND link_id=?2 AND (candidate<>?3 OR base<>?4 OR head<>?5))",
        params![workspace, link.id, observed.candidate, base, observed.head],
        |r| r.get(0),
    )?;
    if stored {
        record_trunk(
            db,
            workspace,
            link.id,
            TrunkCiKind::Queue,
            observed.candidate,
            observed.checks,
            now,
        )?;
    }
    Ok(())
}

/// Record `reads`, the checks of `kind` read now on commit `sha` for link `link_id`, as [`record`] does for a head: a
/// check keeps its `since` while it says the same, a check gone is dropped, and every row of `kind` read on another sha
/// goes. A name read twice keeps its worst state. A `queue` check that passed with both GitHub times adds its duration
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
                   since=CASE WHEN task_link_trunk_checks.state=excluded.state THEN task_link_trunk_checks.since
                              ELSE excluded.since END,
                   step=CASE WHEN task_link_trunk_checks.state=excluded.state THEN task_link_trunk_checks.step
                             ELSE NULL END,
                   state=excluded.state,
                   queued=excluded.queued,
                   started=excluded.started,
                   finished=excluded.finished",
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

/// Record `step`, the failed step read for trunk check `name` of `kind` on link `link_id`'s commit `sha`, while that check
/// is still recorded red there; a later state change drops it ([`record_trunk`]).
#[allow(
    clippy::too_many_arguments,
    reason = "one trunk check's whole key, and the step"
)]
pub fn record_trunk_step(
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
}

/// The trunk checks of every link of the tasks `slugs` of workspace `key` that has any, by link, `main` before `queue`.
pub fn trunk_of_tasks(
    db: &Db,
    key: &str,
    slugs: &[String],
) -> Result<HashMap<i64, Vec<TrunkChecks>>, Error> {
    let slugs_json = serde_json::to_string(slugs).map_err(Error::internal)?;
    let mut stmt = db.conn().prepare(
        "SELECT link_id, kind, sha, name, url, state, since, queued, started, finished, step
           FROM task_link_trunk_checks
          WHERE workspace=?1 AND link_id IN (SELECT p.link_id FROM task_links p WHERE p.workspace=?1
            AND p.slug IN (SELECT value FROM json_each(?2)))
          ORDER BY link_id, kind, name",
    )?;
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
        ))
    })?;
    let mut out: HashMap<i64, Vec<TrunkChecks>> = HashMap::new();
    for row in rows {
        let (link_id, kind_text, sha, row) = row?;
        let kind = TrunkCiKind::parse(&kind_text).ok_or_else(|| {
            Error::internal(format!(
                "task_link_trunk_checks.kind {kind_text:?} of link {link_id}: expected main or queue"
            ))
        })?;
        let check = link_check(row)?;
        let of_link = out.entry(link_id).or_default();
        match of_link.last_mut() {
            Some(last) if last.kind == kind => last.checks.push(check),
            _ => of_link.push(TrunkChecks {
                kind,
                sha,
                checks: vec![check],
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
