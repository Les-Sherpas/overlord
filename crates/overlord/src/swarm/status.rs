//! `overlord status`, the workspace's sessions, scheduled jobs and pins in one
//! read, keys in TS's order.
//!
//! Its parts that later layers own are [`StatusSections`], whose default methods answer as the baseline does for a
//! workspace without the part: the `scouts` and `jobs` sections (11), `incidents` (13),
//! the review pool's sessions and `review_waiting` (14), `upgrade_behind` (17). [`Sections`] is the registry the verb runs with; each
//! later layer overrides its method there.

use std::collections::BTreeMap;
use std::fmt;

use overlord_core::Error;
use overlord_core::jobs::JOBS;
use overlord_core::state::iso;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde::Serialize;
use utoipa::ToSchema;

use super::Swarm;
use crate::cron::run::{RunView, job_run};
use crate::future::BoxFuture;
use crate::merge::policy::{AutoMerge, auto_merge};
use crate::merge::slots::{Size, Slot, SlotState, live_slots, review_gate, review_label};
use crate::merge::train::{TrainState, TrainView, carried_slot_rows};
use crate::pins::{EndedPin, PinView, Store};
use crate::profile::Profile;
use crate::reviewer::show::{ReviewerView, pool_view};
use crate::session_host::{SessionNode, SessionPane};
use crate::store::job_state::{cron_fire, last_end};
use crate::store::sessions::{
    ListOptions, ListScope, Session, SessionLoad, list_sessions, main_session, standing_sessions,
};
use crate::store::sessions::{NoRecord, no_record};
use crate::store::stored::stored_text;
use crate::store::tokens::ever_issued;
use crate::store::workspaces::{read_workspace, workspace_label};
use crate::supervisor::incidents::{Incident, incidents};
use crate::sweeper::checks::{PassView, recent_runs};
use crate::vigie::merge::ScoutItem;
use crate::watcher::store::{WatchersView, watchers_view};

/// The reviewer pool: its reviewers, by slot, and how many requests wait for one.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ReviewerPool {
    pub reviewers: Vec<ReviewerView>,
    pub waiting: usize,
}

/// What the session host says of one home.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct HomeView {
    /// Whether a child runs in it.
    pub bound: bool,
    #[schema(required = true)]
    pub agent: Option<String>,
    #[schema(required = true)]
    pub status: Option<String>,
    /// Whether the host knows no such home.
    pub pane_gone: bool,
    /// The node it runs on (its badge, whether that node answers, why it is parked, its last `load`); absent for a
    /// session this machine runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node: Option<SessionNode>,
}

/// A worker or bare session.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct WorkerSession {
    pub name: String,
    #[schema(required = true)]
    pub profile: Option<Profile>,
    #[schema(required = true)]
    pub instance: Option<String>,
    #[schema(required = true)]
    pub pane: Option<String>,
    #[schema(required = true)]
    pub home: Option<String>,
    /// Always null: a session has no tab of its own.
    #[schema(required = true)]
    pub tab: Option<String>,
    pub idle: bool,
    #[schema(required = true)]
    pub joined: Option<String>,
    #[serde(flatten)]
    pub view: HomeView,
}

/// The orchestrator or the sweeper.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct StandingSession {
    pub name: String,
    #[schema(required = true)]
    pub profile: Option<Profile>,
    #[schema(required = true)]
    pub instance: Option<String>,
    #[schema(required = true)]
    pub pane: Option<String>,
    #[schema(required = true)]
    pub home: Option<String>,
    /// Null: it runs the workspace's model.
    #[schema(required = true)]
    pub model: Option<String>,
    #[schema(required = true)]
    pub last_activity: Option<String>,
    #[serde(flatten)]
    pub view: HomeView,
}

/// One reviewer of the pool.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct ReviewerSession {
    pub name: String,
    pub profile: Profile,
    /// Its slot.
    pub instance: String,
    #[schema(required = true)]
    pub pane: Option<String>,
    #[schema(required = true)]
    pub home: Option<String>,
    pub slot: String,
    /// `idle` or `reviewing`.
    pub state: String,
    /// What it reviews (`owner/repo#12 abc1234`); null while idle.
    #[schema(required = true)]
    pub reviewing: Option<String>,
    /// Whole minutes it has held that review without a verdict; null while idle.
    #[schema(required = true)]
    pub held_minutes: Option<i64>,
    #[schema(required = true)]
    pub idle_since: Option<String>,
    #[schema(required = true)]
    pub model: Option<String>,
    #[schema(required = true)]
    pub last_activity: Option<String>,
    #[serde(flatten)]
    pub view: HomeView,
}

/// A session the session host holds a home for whose workspace has no live `sessions` row: nothing of the workspace's
/// lists it, so `status` names it here instead of hiding it. Its child ran once (a session token was issued for it in
/// this workspace), and whoever removed the row did not stop it: it keeps its own view of the workspace and every verb
/// it calls answers 401. overlordd stops its child and drops the home on the next tick.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct UnrecordedSession {
    pub name: String,
    /// Why it has no record: `absent` (its row was deleted, or renamed to another session in place) or `retired`.
    pub reason: NoRecord,
    #[serde(flatten)]
    pub view: HomeView,
}

/// One session of the swarm as `status` lists it, by its kind.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(untagged)]
pub enum StatusSession {
    Worker(WorkerSession),
    // Before `Standing`: the generated union tries its members in order and strips the keys a member does not name,
    // and a reviewer carries every key of a standing session, so the wider variant goes first.
    Reviewer(ReviewerSession),
    Standing(StandingSession),
}

/// The merge that landed a slot's train.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct Landed {
    #[schema(required = true)]
    pub train: Option<i64>,
    pub sha: String,
    #[schema(required = true)]
    pub at: Option<String>,
}

/// One merge slot as the panel reads it: its state, the review label on its head, its place in the plan and the train
/// it carries or rides.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SlotRow {
    pub slot: i64,
    pub repo: String,
    #[schema(required = true)]
    pub pr: Option<i64>,
    pub base: String,
    /// The repository's default branch as GitHub said at the order; empty when it was not recorded.
    pub default_base: String,
    /// Its pull request's base is not the repository's default branch.
    pub off_default: bool,
    pub slug: String,
    pub session: String,
    pub state: SlotState,
    pub head: String,
    pub areas: Vec<String>,
    pub size: Size,
    #[schema(required = true)]
    pub eta_minutes: Option<i64>,
    pub depends: Vec<i64>,
    #[schema(required = true)]
    pub position: Option<usize>,
    /// One line on what it waits for, or why it is not callable.
    pub waiting: String,
    pub review: String,
    #[schema(required = true)]
    pub expires: Option<String>,
    pub carries: Vec<i64>,
    /// The train's pull request that carries it; null for a carriage of one only declared.
    #[schema(required = true)]
    pub carried_by: Option<i64>,
    #[schema(required = true)]
    pub train: Option<i64>,
    #[schema(required = true)]
    pub train_state: Option<TrainState>,
    #[schema(required = true)]
    pub landed: Option<Landed>,
    pub age_seconds: f64,
    /// Its pull request's checks as last read (`swarm::links`); empty while it has none.
    pub checks: crate::swarm::links::LinkChecks,
}

/// A scheduled job the workspace runs: its last end and run state.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct JobView {
    pub cron: String,
    #[schema(required = true)]
    pub last_end: Option<String>,
    pub run: RunView,
    /// The sweeper's record of what it saw, handed over, resolved and why it skipped, newest first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runs: Option<Vec<PassView>>,
}

/// The session map, the later layers' parts and the open pins (`overlord status`).
#[derive(Debug, Serialize, ToSchema)]
pub struct SwarmStatus {
    pub workspace: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upgrade_behind: Option<String>,
    pub main: String,
    #[schema(required = true)]
    pub main_pane: Option<String>,
    pub main_bound: bool,
    pub sessions: Vec<StatusSession>,
    /// The homes the session host holds for sessions of this workspace it has no live row for, which no part of the
    /// session map below names (an older overlordd or a half-removed session): the anomaly shows here, without reading
    /// the db. Absent while every home has a live row.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unrecorded: Option<Vec<UnrecordedSession>>,
    /// Vigie's scouts; null while Vigie is off or does not answer.
    #[schema(required = true)]
    pub scouts: Option<Vec<ScoutItem>>,
    /// Absent while the workspace runs no pool.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_waiting: Option<usize>,
    pub merge_slots: Vec<SlotRow>,
    pub merge_trains: Vec<TrainView>,
    /// `merge.auto-merge`: whether the orchestrator calls a ready slot (`yes`), never (`no`) or asks first (`ask`).
    pub auto_merge: AutoMerge,
    /// The one line that says what the move from merge lanes to `merge.auto-merge` changed, until the user sets the
    /// option themselves; null otherwise.
    #[schema(required = true)]
    pub auto_merge_change: Option<String>,
    /// The scheduled jobs the workspace runs, by job; absent for none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jobs: Option<BTreeMap<String, JobView>>,
    /// The ticket watchers' model, switch and interval; each ticket's own watcher is its table row's `watcher`.
    pub watchers: WatchersView,
    /// The supervisor's open incidents; absent while it does not run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub incidents: Option<Vec<Incident>>,
    /// What is still to do: the open pins whose end does not hold yet.
    pub pins: Vec<PinView>,
    /// The main session's notes and documents and the artifacts' pins that ended in the last week, newest first.
    pub pins_done: Vec<EndedPin>,
}

/// The parts of `status` later layers fill.
pub trait StatusSections: Send + Sync + fmt::Debug {
    /// 17: the note saying the install is behind its target (it reads the pin and the checkout through `s.env`);
    /// none prints no `upgrade_behind`.
    fn upgrade_behind<'a>(&'a self, _s: &'a Swarm) -> BoxFuture<'a, Option<String>> {
        Box::pin(async { Ok(None) })
    }

    /// 11: Vigie's scouts, each source switched on, by source; none (printed `null`) while Vigie is off or does not
    /// answer.
    fn scouts<'a>(&'a self, _s: &'a Swarm) -> BoxFuture<'a, Option<Vec<ScoutItem>>> {
        Box::pin(async { Ok(Some(Vec::new())) })
    }

    /// 14: the reviewer pool; none (or no reviewer) prints no `reviewers` and no `review_waiting`.
    fn reviewers(&self, _db: &Db, _key: &str, _now: f64) -> Result<Option<ReviewerPool>, Error> {
        Ok(None)
    }

    /// 11: the scheduled jobs the workspace runs (their cron row exists), by job; empty prints no `jobs`.
    fn jobs(&self, _db: &Db, _key: &str, _now: f64) -> Result<BTreeMap<String, JobView>, Error> {
        Ok(BTreeMap::new())
    }

    /// 13: the supervisor's open incidents, read only when `jobs` holds `supervisor`.
    fn incidents(&self, _db: &Db, _key: &str) -> Result<Vec<Incident>, Error> {
        Ok(Vec::new())
    }
}

/// The registry `overlord status` runs with: every part a ported layer fills.
#[derive(Debug, Default, Clone, Copy)]
pub struct Sections;

impl StatusSections for Sections {
    /// `behindNote`: the installed version against the newest release the last check of the host's channel found.
    fn upgrade_behind<'a>(&'a self, s: &'a Swarm) -> BoxFuture<'a, Option<String>> {
        Box::pin(async move {
            let channel = crate::upgrade::channel::host_channel_in(&s.db(), &s.env)?;
            Ok(crate::upgrade::behind::behind_note(&s.env, channel))
        })
    }

    /// Vigie's scouts (`GET /v1/scouts`); none while Vigie is off or does not answer.
    fn scouts<'a>(&'a self, s: &'a Swarm) -> BoxFuture<'a, Option<Vec<ScoutItem>>> {
        Box::pin(async move { Ok(crate::vigie::merge::scouts(&s.env).await) })
    }

    /// The scheduled jobs the workspace runs (their cron row exists): their last end and run state.
    fn jobs(&self, db: &Db, key: &str, now: f64) -> Result<BTreeMap<String, JobView>, Error> {
        let mut out = BTreeMap::new();
        for (job, spec) in JOBS {
            if cron_fire(db, key, spec.cron)?.is_some() {
                let runs = (job == overlord_core::jobs::JobName::Sweeper)
                    .then(|| recent_runs(db, key, RECENT_RUNS_LISTED))
                    .transpose()?;
                out.insert(
                    job.name().to_owned(),
                    JobView {
                        cron: spec.cron.to_owned(),
                        last_end: iso(last_end(db, key, job)?),
                        run: job_run(db, key, job, now)?,
                        runs,
                    },
                );
            }
        }
        Ok(out)
    }

    /// `poolView`: each reviewer of the pool by slot, and how many requests wait for an idle one.
    fn reviewers(&self, db: &Db, key: &str, now: f64) -> Result<Option<ReviewerPool>, Error> {
        let pool = pool_view(db, key, now)?;
        Ok(Some(ReviewerPool {
            reviewers: pool.reviewers,
            waiting: pool.waiting.len(),
        }))
    }

    /// The supervisor's incidents still open.
    fn incidents(&self, db: &Db, key: &str) -> Result<Vec<Incident>, Error> {
        Ok(incidents(db, key)?
            .into_iter()
            .filter(|i| i.cleared.is_none())
            .collect())
    }
}

/// The homes the session host holds for sessions of `key` that have no live `sessions` row: each with why
/// ([`no_record`]), by name. A home whose session ran at least once (a session token was issued for its name in this
/// workspace, [`ever_issued`]) is one: something deleted or retired its row without stopping its child, so no row of
/// the session map below names it. A home never started is none, and a name another workspace's ghost holds alone is
/// none here.
async fn unrecorded_sessions(s: &Swarm, key: &str) -> Result<Vec<UnrecordedSession>, Error> {
    let mut out = Vec::new();
    for (name, reason) in unrecorded_homes(s, key).await? {
        out.push(UnrecordedSession {
            view: view(s, Some(&name)).await?,
            name,
            reason,
        });
    }
    Ok(out)
}

/// The homes the session host holds for sessions of `key` that have no live `sessions` row, each with why
/// ([`no_record`]), by name: what [`status`] lists as unrecorded and the alert pass draws, from one read.
pub(crate) async fn unrecorded_homes(
    s: &Swarm,
    key: &str,
) -> Result<Vec<(String, NoRecord)>, Error> {
    let names: Vec<String> = s.host.homes().await?.into_keys().collect();
    let db = s.db();
    let mut found = Vec::new();
    for name in names {
        let Some(no) = no_record(&db, key, &name)? else {
            continue;
        };
        if ever_issued(&db, key, &name)? {
            found.push((name, no));
        }
    }
    Ok(found)
}

/// What the session host says of one home: none when the row records none or the host knows none.
async fn home_of(s: &Swarm, pane: Option<&str>) -> Result<Option<SessionPane>, Error> {
    match pane.filter(|p| !p.is_empty()) {
        Some(pane) => s.host.status(pane).await,
        None => Ok(None),
    }
}

/// What the session host says of one home: `bound` while a child runs in it.
async fn view(s: &Swarm, pane: Option<&str>) -> Result<HomeView, Error> {
    let p = home_of(s, pane).await?;
    Ok(HomeView {
        bound: p.as_ref().is_some_and(|p| p.session.is_some()),
        agent: p.as_ref().and_then(|p| p.session.clone()),
        status: p.as_ref().and_then(|p| p.status.clone()),
        pane_gone: p.is_none(),
        node: pane.filter(|p| !p.is_empty()).and_then(|p| s.host.node(p)),
    })
}

/// Every live slot (`ordered` … `expired`), and each slot a train carries: what the orchestrator has to decide or
/// watch, and which train carries the ones that are not called on their own. Each row carries its base, its head, the
/// verdict on it, its plan position and what it carries or rides (`merge::train`), so the panel draws one row per
/// train rather than N unrelated requests.
fn merge_slots(db: &Db, key: &str, now: f64) -> Result<Vec<SlotRow>, Error> {
    let mut rows: Vec<Slot> = live_slots(db, key)?;
    let named: std::collections::HashSet<i64> = rows.iter().map(|s| s.slot_no).collect();
    rows.extend(
        carried_slot_rows(db, key)?
            .into_iter()
            .filter(|s| !named.contains(&s.slot_no)),
    );
    rows.sort_by(|a, b| {
        (a.repo.as_str(), a.base.as_str())
            .cmp(&(b.repo.as_str(), b.base.as_str()))
            .then(a.ordered_ts.total_cmp(&b.ordered_ts))
            .then(a.slot_no.cmp(&b.slot_no))
    });
    let board = crate::merge::slots::plan(db, key, now)?;
    let places: std::collections::HashMap<i64, &crate::merge::slots::Place> =
        board.places.iter().map(|p| (p.slot_no, p)).collect();
    rows.into_iter()
        .map(|s| slot_row_of(db, key, &s, now, places.get(&s.slot_no).copied()))
        .collect()
}

/// One slot as the panel reads it: its state, the review label on its head, its place in the plan and the train it
/// carries or rides.
fn slot_row_of(
    db: &Db,
    key: &str,
    s: &Slot,
    now: f64,
    place: Option<&crate::merge::slots::Place>,
) -> Result<SlotRow, Error> {
    let gate = review_gate(db, key, &s.repo)?;
    let carries = match s.pr {
        Some(pr) => crate::merge::train::carried_prs(db, key, &s.repo, pr)?,
        None => Vec::new(),
    };
    let lands = crate::merge::train::landed_of_slot(db, key, s.slot_no)?;
    let train = crate::merge::train::carrying_slot(db, key, s.slot_no)?;
    Ok(SlotRow {
        slot: s.slot_no,
        repo: s.repo.clone(),
        pr: s.pr,
        base: s.base.clone(),
        default_base: s.default_base.clone(),
        off_default: s.off_default(),
        slug: s.slug.clone(),
        session: s.session.clone(),
        state: s.state,
        head: s.head_sha.clone(),
        areas: s.areas.clone(),
        size: s.size,
        eta_minutes: s.eta_minutes,
        depends: s.depends.clone(),
        position: place.and_then(|p| p.position),
        waiting: place.map_or_default(|p| p.waiting.clone()),
        review: review_label(db, key, s, gate)?,
        expires: iso(s.expires_ts),
        carries,
        carried_by: train.as_ref().and_then(|r| r.train_pr),
        train: train.as_ref().map(|r| r.id),
        train_state: train.as_ref().map(|r| r.state),
        landed: lands.map(|(pr, sha, at)| Landed {
            train: pr,
            sha,
            at: iso(Some(at)),
        }),
        age_seconds: (now - s.ordered_ts).max(0.0).round(),
        checks: match crate::store::task_links::link_of_slot(db, key, s.slot_no)? {
            Some(link) => crate::swarm::links::link_checks(
                db,
                key,
                link,
                &crate::merge::gh::ignored_checks(db, key)?,
            )?,
            None => crate::swarm::links::LinkChecks::default(),
        },
    })
}

/// Every merge train of the workspace, open ones first: its base and driver, its state, its pull request while it has
/// one, what it carries, whether its driver is gone (a declaration nothing will finish) and what it waits for.
fn merge_trains(db: &Db, key: &str, now: f64) -> Result<Vec<TrainView>, Error> {
    crate::merge::train::open_trains_of(db, key)?
        .iter()
        .map(|t| crate::merge::train::train_view(db, key, t, now))
        .collect()
}

/// The line the step that replaced the merge lanes left (`crate::merge::policy::AUTO_MERGE_MIGRATED`), shown until the
/// user sets `merge.auto-merge` after it.
fn auto_merge_change(db: &Db, key: &str) -> Result<Option<String>, Error> {
    let stamp = |id: &str| -> Result<Option<f64>, Error> {
        Ok(db
            .conn()
            .query_row(
                "SELECT updated_ts FROM settings WHERE workspace=?1 AND id=?2",
                [key, id],
                |r| r.get(0),
            )
            .optional()?)
    };
    let Some(noted) = stamp(crate::merge::policy::AUTO_MERGE_MIGRATED)? else {
        return Ok(None);
    };
    if stamp(crate::merge::policy::AUTO_MERGE)?.is_some_and(|set| set > noted) {
        return Ok(None);
    }
    Ok(Some(stored_text(
        db,
        key,
        crate::merge::policy::AUTO_MERGE_MIGRATED,
        "",
    )?))
}

/// How far back the Brief's Done part lists ended notes and documents, and how many at most.
const ENDED_WINDOW_SECONDS: f64 = 7.0 * 86_400.0;
const ENDED_LIMIT: usize = 30;

/// How many of the sweeper's newest runs the jobs part lists.
const RECENT_RUNS_LISTED: usize = 10;

/// The workers and bare sessions of `rows` (every session but the standing ones), in their order, each with its pane's
/// view.
async fn worker_sessions(s: &Swarm, rows: &[SessionLoad]) -> Result<Vec<StatusSession>, Error> {
    let mut out = Vec::new();
    for w in rows
        .iter()
        .filter(|w| !w.profile.is_some_and(Profile::is_standing))
    {
        out.push(StatusSession::Worker(WorkerSession {
            name: w.name.clone(),
            profile: w.profile,
            instance: w.instance.clone(),
            pane: w.pane.clone(),
            home: w.home.clone(),
            tab: None,
            idle: w.idle,
            joined: iso(w.joined_ts),
            view: view(s, w.pane.as_deref()).await?,
        }));
    }
    Ok(out)
}

/// The standing sessions but the reviewers (whose rows the review pool gives), each with its pane's view.
async fn standing_sessions_view(
    s: &Swarm,
    standing: &[Session],
) -> Result<Vec<StatusSession>, Error> {
    let mut out = Vec::new();
    for a in standing
        .iter()
        .filter(|a| a.profile != Some(Profile::Reviewer))
    {
        out.push(StatusSession::Standing(StandingSession {
            name: a.name.clone(),
            profile: a.profile,
            instance: a.instance.clone(),
            pane: a.pane.clone(),
            home: a.home.clone(),
            model: a.model.clone(),
            last_activity: iso(a.last_activity_ts),
            view: view(s, a.pane.as_deref()).await?,
        }));
    }
    Ok(out)
}

/// The review pool's reviewers by slot, each with its pane's view and the model and last activity of its standing
/// session row in `standing`.
async fn reviewer_sessions(
    s: &Swarm,
    reviewers: Vec<ReviewerView>,
    standing: &[Session],
) -> Result<Vec<StatusSession>, Error> {
    let mut out = Vec::new();
    for r in reviewers {
        let own: Option<&Session> = standing.iter().find(|a| a.name == r.session);
        out.push(StatusSession::Reviewer(ReviewerSession {
            view: view(s, r.pane.as_deref()).await?,
            name: r.session,
            profile: Profile::Reviewer,
            instance: r.slot.clone(),
            pane: r.pane,
            home: r.home,
            slot: r.slot,
            state: r.state.to_owned(),
            reviewing: r.reviewing,
            held_minutes: r.held_minutes,
            idle_since: r.idle_since,
            model: own.and_then(|a| a.model.clone()),
            last_activity: own.and_then(|a| iso(a.last_activity_ts)),
        }));
    }
    Ok(out)
}

/// The session map: db rows joined with the session host's view of each home, the
/// later layers' parts, and the open pins. `sessions` lists every session but the main one, each with its `profile`
/// and `instance`: the workers and bare sessions in creation order, then the standing ones (the orchestrator, the
/// review pool by slot), each with its `model` and `last_activity`. `merge_slots` lists the live merge slots.
pub async fn status(
    s: &Swarm,
    key: &str,
    sections: &dyn StatusSections,
) -> Result<SwarmStatus, Error> {
    let now = s.now();
    let every = ListOptions {
        scope: ListScope::Every,
        ..ListOptions::default()
    };
    let rows = list_sessions(&s.db(), key, now, every)?;
    let mut sessions = worker_sessions(s, &rows).await?;
    let standing = standing_sessions(&s.db(), key)?;
    sessions.extend(standing_sessions_view(s, &standing).await?);
    let unrecorded = unrecorded_sessions(s, key).await?;
    let pool = sections.reviewers(&s.db(), key, now)?.unwrap_or_default();
    let pooled = !pool.reviewers.is_empty();
    sessions.extend(reviewer_sessions(s, pool.reviewers, &standing).await?);

    let jobs = sections.jobs(&s.db(), key, now)?;
    let (r, main) = {
        let db = s.db();
        (read_workspace(&db, key)?, main_session(&db, key)?)
    };
    let behind = sections.upgrade_behind(s).await?;
    let main_bound = home_of(s, main.pane.as_deref())
        .await?
        .is_some_and(|p| p.session.is_some());
    let supervised = jobs.contains_key("supervisor");
    let incidents = if supervised {
        Some(sections.incidents(&s.db(), key)?)
    } else {
        None
    };
    let scouts = sections.scouts(s).await?;
    let db = s.db();
    Ok(SwarmStatus {
        workspace: workspace_label(&r.key, r.name.as_deref()),
        upgrade_behind: behind,
        main: main.name.clone(),
        main_pane: main.pane.clone(),
        main_bound,
        sessions,
        unrecorded: (!unrecorded.is_empty()).then_some(unrecorded),
        scouts,
        review_waiting: pooled.then_some(pool.waiting),
        merge_slots: merge_slots(&db, key, now)?,
        merge_trains: merge_trains(&db, key, now)?,
        auto_merge: auto_merge(&db, key)?,
        auto_merge_change: auto_merge_change(&db, key)?,
        jobs: (!jobs.is_empty()).then_some(jobs),
        watchers: watchers_view(&db, key)?,
        incidents,
        pins: Store::new(&db, key).open_now(now)?,
        pins_done: Store::new(&db, key).ended_since(now, ENDED_WINDOW_SECONDS, ENDED_LIMIT)?,
    })
}
