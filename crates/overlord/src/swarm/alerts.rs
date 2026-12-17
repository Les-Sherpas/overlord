//! overlordd's alert pass, with the alerts it reads and the ticket
//! alerts the reconcile pass keeps: each alert the main session must act on is told to her the
//! pass it appears, once per episode, the way its `notice` says: a notice. The rest, and every clearing, she reads on the panel. Open episodes live in `alerts.json` in the state dir,
//! so an overlordd restart neither re-sends nor forgets them; a notice that fails is not recorded, and the next
//! pass, a minute on, tries it again.
//!
//! Light ticket model: a ticket alert is a stall, a released wait its session never moved on, or a session that never
//! started its ticket (`SubjectAlertKind`). TS's contradictions (`blocked-active`, `done-open-pr`, `ask-unanswered`,
//! `queued-ready`) weigh a ticket's state, pull request state, coordinator or `after` chain, which the light row has
//! not; with them go the main session's nudge kinds and their `[nudge]` digest. A row of a dropped kind left by an older db is
//! never read. The panel's dismissals (`dismissedFile`, `forgetCleared`) are the panel's, not this pass's.

use std::collections::BTreeMap;
use std::path::Path;

use overlord_core::Error;
use overlord_core::json::stringify;
use overlord_core::state::{hhmm, iso, parse_ts};
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde::{Deserialize, Serialize};

use super::Swarm;
use super::status::unrecorded_homes;
use crate::backup::backup_failing;
use crate::backup::schedule::backup_schedule_problem;
use crate::daemon::boot::Pass;
use crate::future::BoxFuture;
use crate::idleness::records::{clear_broken, open_broken};
use crate::notice::{Notice, OVERLORD, tell_main};
use crate::store::blockers::BlockerKind;
use crate::store::sessions::{ListOptions, NoRecord, list_sessions, pane_gone, record_pane_read};
use crate::store::tickets::open_of_session;
use crate::store::workspaces::workspace_keys;
use crate::vocab::{Say, TermId, Vocabulary, a_word, vocabulary, word};

/// The episodes' file in the state dir.
pub const ALERTS_FILE: &str = "alerts.json";

/// What a pass observes about a ticket and keeps one open `subject_alerts` row for: the reconcile pass's idle stall,
/// released wait and silent starts, and the supervisor's stagnation (`supervisor::stagnation`: a session working with
/// nothing to show, a hung run, a retry loop).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubjectAlertKind {
    Stall,
    WaitReleased,
    AssignedNoTurn,
    AssignedNoTurnRed,
    Stagnant,
}

impl SubjectAlertKind {
    pub const ALL: [SubjectAlertKind; 5] = [
        SubjectAlertKind::Stall,
        SubjectAlertKind::WaitReleased,
        SubjectAlertKind::AssignedNoTurn,
        SubjectAlertKind::AssignedNoTurnRed,
        SubjectAlertKind::Stagnant,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            SubjectAlertKind::Stall => "stall",
            SubjectAlertKind::WaitReleased => "wait-released",
            SubjectAlertKind::AssignedNoTurn => "assigned-no-turn",
            SubjectAlertKind::AssignedNoTurnRed => "assigned-no-turn-red",
            SubjectAlertKind::Stagnant => "stagnant",
        }
    }

    /// How the main session hears it opened: a stalled session nothing restarts, a released wait its session never moved
    /// on, a session that never started past fifteen minutes are told; the ten-minute warning is the panel's, and the
    /// supervisor tells a stagnation itself, with its evidence.
    const fn notice(self) -> MainNotice {
        match self {
            SubjectAlertKind::AssignedNoTurn | SubjectAlertKind::Stagnant => MainNotice::None,
            _ => MainNotice::Notice,
        }
    }

    fn parse(kind: &str) -> Option<SubjectAlertKind> {
        SubjectAlertKind::ALL
            .into_iter()
            .find(|k| k.as_str() == kind)
    }
}

/// `IN (…)` of the kinds read: a dropped kind's row from an older db stays out.
fn kinds_sql() -> String {
    SubjectAlertKind::ALL
        .iter()
        .map(|k| format!("'{}'", k.as_str()))
        .collect::<Vec<_>>()
        .join(",")
}

/// What a pass saw for one kind while it holds: when it started and what it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Fact {
    pub since: f64,
    pub detail: String,
}

/// What [`record_alert`] changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moved {
    Opened,
    Cleared,
}

impl Moved {
    pub const fn as_str(self) -> &'static str {
        match self {
            Moved::Opened => "opened",
            Moved::Cleared => "cleared",
        }
    }
}

/// The one writer: open the kind's row when the fact holds and none is open, clear the open one when it no longer
/// holds, with `cleared_by` saying what ended it. Returns what changed.
pub fn record_alert(
    db: &Db,
    key: &str,
    slug: &str,
    kind: SubjectAlertKind,
    fact: Option<&Fact>,
    now: f64,
    cleared_by: &str,
) -> Result<Option<Moved>, Error> {
    let open: Option<i64> = db
        .conn()
        .query_row(
            "SELECT id FROM subject_alerts WHERE workspace=? AND slug=? AND kind=? AND cleared_ts IS NULL",
            [key, slug, kind.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    match (fact, open) {
        (Some(fact), None) => {
            db.conn().execute(
                "INSERT INTO subject_alerts (workspace, slug, kind, since_ts, detail, opened_ts) VALUES (?,?,?,?,?,?)",
                rusqlite::params![key, slug, kind.as_str(), fact.since, fact.detail, now],
            )?;
            Ok(Some(Moved::Opened))
        }
        (None, Some(id)) => {
            db.conn().execute(
                "UPDATE subject_alerts SET cleared_ts=?, cleared_by=? WHERE id=?",
                rusqlite::params![now, cleared_by, id],
            )?;
            Ok(Some(Moved::Cleared))
        }
        _ => Ok(None),
    }
}

/// The open row's detail, rewritten when its fact still holds but now reads otherwise (a stagnation whose reason
/// changed: a hung run that timed out and was retried). Its `since`, and so its episode, stay.
pub fn set_open_detail(
    db: &Db,
    key: &str,
    slug: &str,
    kind: SubjectAlertKind,
    detail: &str,
) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE subject_alerts SET detail=? WHERE workspace=? AND slug=? AND kind=? AND cleared_ts IS NULL",
        rusqlite::params![detail, key, slug, kind.as_str()],
    )?;
    Ok(())
}

/// When the open row of a kind started, epoch seconds; `None` without one.
pub fn open_since(
    db: &Db,
    key: &str,
    slug: &str,
    kind: SubjectAlertKind,
) -> Result<Option<f64>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT since_ts FROM subject_alerts WHERE workspace=? AND slug=? AND kind=? AND cleared_ts IS NULL",
            [key, slug, kind.as_str()],
            |r| r.get(0),
        )
        .optional()?)
}

/// An open ticket alert as `overlord table` prints it and its ticket's row shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SubjectAlert {
    pub slug: String,
    pub kind: String,
    /// When the observed fact started, ISO.
    pub since: Option<String>,
    pub detail: String,
}

/// Every open ticket alert, by ticket then kind.
pub fn open_alerts(db: &Db, key: &str) -> Result<Vec<SubjectAlert>, Error> {
    let sql = format!(
        "SELECT slug, kind, since_ts, detail FROM subject_alerts
          WHERE workspace=?1 AND cleared_ts IS NULL AND kind IN ({}) ORDER BY slug, kind",
        kinds_sql(),
    );
    let mut stmt = db.conn().prepare(&sql)?;
    let rows = stmt.query_map([key], |r| {
        Ok(SubjectAlert {
            slug: r.get(0)?,
            kind: r.get(1)?,
            since: iso(Some(r.get(2)?)),
            detail: r.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Whether a ticket has an open alert of a kind the reconcile pass keeps, as SQL on the subjects row `s`.
pub fn open_alert_sql() -> String {
    format!(
        "EXISTS (SELECT 1 FROM subject_alerts x WHERE x.workspace=s.workspace AND x.slug=s.slug \
         AND x.cleared_ts IS NULL AND x.kind IN ({}))",
        kinds_sql()
    )
}

/// Where an alert comes from: each kind has its own detector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AlertKind {
    Incident,
    Pane,
    /// A session the host runs that this workspace has no live row for ([`unrecorded_homes`]): it can do nothing, and
    /// no list of the workspace names it.
    Unrecorded,
    Stall,
    Contradiction,
    Checkout,
    Backup,
    Host,
}

/// How the alert pass tells the main session an alert opened: a `notice`, or `none` (another detector tells it, or the
/// panel shows it). A clearing is never told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MainNotice {
    Notice,
    None,
}

/// One alert. `key` names its episode: the same breakage keeps its key from pass to pass, and a new stall of the same
/// ticket (a later `since`) is a new key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Alert {
    pub key: String,
    pub kind: AlertKind,
    pub what: String,
    pub why: String,
    pub session: Option<String>,
    pub subject: Option<String>,
    /// ISO time the breakage started, when the fact carries one.
    pub since: Option<String>,
    pub notice: MainNotice,
}

/// A live provider incident of the supervisor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncidentFact {
    pub session: String,
    pub model: Option<String>,
    pub error: String,
    pub since: Option<String>,
}

/// One session as the alerts read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionFact {
    pub name: String,
    pub pane_gone: bool,
}

/// One ticket with its open alerts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubjectFact {
    pub slug: Option<String>,
    pub title: String,
    pub session: Option<String>,
    pub alerts: Vec<SubjectAlert>,
}

/// The off-host backup's failed runs in a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupFact {
    pub runs: i64,
    pub since: Option<String>,
    pub error: String,
}

/// A `backup.target` configured with no hourly schedule to fill it: the one breakage a failed run never shows, because
/// no run happens at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupScheduleFact {
    /// The cause's token ([`crate::backup::schedule::BackupScheduleCause::as_str`]): the episode's key.
    pub cause: String,
    /// The breakage and its fix.
    pub why: String,
}

/// A host alert as the alerts read it: raised over the API by a process outside overlordd.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostAlertFact {
    pub key: String,
    pub what: String,
    pub why: String,
    /// When the episode began, ISO (the panel's time).
    pub since: Option<String>,
    /// The episode's token ([`host_episode`]); `AlertFacts` is `Eq`, which an `f64` would break.
    pub episode: String,
}

/// A host alert episode's token: when it began, epoch seconds with three decimals (`iso` floors to the second, so a
/// clear and a re-raise within one second would share an id).
pub fn host_episode(since: f64) -> String {
    format!("{since:.3}")
}

/// A host alert's episode id: the caller's key and the episode's token, so one cleared and raised again is a new
/// episode a dismissal of the old one does not hide.
pub fn host_alert_id(key: &str, episode: &str) -> String {
    format!("host:{key}:{episode}")
}

/// A session the host runs that this workspace has no live row for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnrecordedFact {
    pub name: String,
    pub reason: NoRecord,
}

/// The facts an alert is read from.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AlertFacts {
    pub incidents: Vec<IncidentFact>,
    pub sessions: Vec<SessionFact>,
    pub unrecorded: Vec<UnrecordedFact>,
    pub subjects: Vec<SubjectFact>,
    /// The panel's alone: why the checkout's CLI refused its read.
    pub checkout: Option<String>,
    pub backup: Option<BackupFact>,
    /// The scheduled half of the backup: read even when no run has failed, and when none ever runs.
    pub backup_schedule: Option<BackupScheduleFact>,
    pub host: Vec<HostAlertFact>,
}

/// `HH:MM` of an ISO timestamp on the workspace's wall clock; none or unreadable stays none.
fn clock_of(iso: Option<&str>) -> Option<String> {
    parse_ts(iso?).ok().map(hhmm)
}

/// Every alert, by detector, in the order the panel draws them: the supervisor's provider incidents, a session whose
/// pane is gone or that no mail reaches, the sessions with no record at all, the ticket alerts, then the mail path, the
/// checkout, the backup, then the host's own.
pub fn alerts(facts: &AlertFacts, v: &Vocabulary) -> Vec<Alert> {
    let mut found = incident_alerts(facts, v);
    found.extend(session_alerts(facts, v));
    found.extend(unrecorded_alerts(facts));
    found.extend(subject_alerts(facts, v));
    found.extend(singleton_alerts(facts));
    found.extend(host_alerts(facts));
    found
}

fn incident_alerts(facts: &AlertFacts, v: &Vocabulary) -> Vec<Alert> {
    facts
        .incidents
        .iter()
        .map(|incident| {
            let since = clock_of(incident.since.as_deref());
            Alert {
                key: format!(
                    "incident:{}:{}",
                    incident.session,
                    incident.since.as_deref().unwrap_or("")
                ),
                kind: AlertKind::Incident,
                // The supervisor pass tells the incident.
                notice: MainNotice::None,
                since: incident.since.clone(),
                subject: None,
                what: format!(
                    "{} {} {}",
                    incident.session,
                    word(v, TermId::AlertStuck, Say::ONE),
                    incident.model.as_deref().unwrap_or("its model")
                ),
                why: format!(
                    "{}{}",
                    incident.error,
                    since.map_or_else(String::new, |s| format!(" since {s}"))
                ),
                session: Some(incident.session.clone()),
            }
        })
        .collect()
}

/// The sessions the host runs that this workspace has no live row for: nothing of the workspace lists one, so the
/// panel is the only place the owner sees it. Nobody is told: overlordd stops the child by itself, and there is no
/// remedy to ask for.
fn unrecorded_alerts(facts: &AlertFacts) -> Vec<Alert> {
    facts
        .unrecorded
        .iter()
        .map(|ghost| Alert {
            session: None,
            key: format!("unrecorded:{}", ghost.name),
            kind: AlertKind::Unrecorded,
            notice: MainNotice::None,
            since: None,
            subject: None,
            what: format!("{} runs with no session record", ghost.name),
            why: format!(
                "{}, so it can do nothing: every call it makes is refused",
                match ghost.reason {
                    NoRecord::Absent => "its sessions row was deleted",
                    NoRecord::Retired => "its sessions row is retired",
                }
            ),
        })
        .collect()
}

fn session_alerts(facts: &AlertFacts, v: &Vocabulary) -> Vec<Alert> {
    let mut found = Vec::new();
    for session in &facts.sessions {
        if session.pane_gone {
            found.push(Alert {
                session: Some(session.name.clone()),
                key: format!("pane:{}", session.name),
                kind: AlertKind::Pane,
                notice: MainNotice::Notice,
                since: None,
                subject: None,
                what: format!(
                    "{} {}",
                    session.name,
                    word(v, TermId::AlertPaneGone, Say::ONE)
                ),
                why: String::new(),
            });
        }
    }
    found
}

fn subject_alerts(facts: &AlertFacts, v: &Vocabulary) -> Vec<Alert> {
    let mut found = Vec::new();
    for subject in &facts.subjects {
        let slug = subject.slug.as_deref().unwrap_or(&subject.title);
        for alert in &subject.alerts {
            let since = clock_of(alert.since.as_deref());
            let stall = alert.kind == "stall";
            // A session that never started is a stall that never began: the same bookkeeping, in its own words.
            let silent = alert.kind == "assigned-no-turn" || alert.kind == "assigned-no-turn-red";
            // A session working with nothing to show: a stall whose detail says what it is stuck on.
            let stagnant = alert.kind == SubjectAlertKind::Stagnant.as_str();
            let who = subject
                .session
                .clone()
                .unwrap_or_else(|| a_word(v, TermId::Session, false));
            let what = if stall || stagnant {
                format!("{who} {} {slug}", word(v, TermId::AlertStalled, Say::ONE))
            } else if silent {
                format!("{who} {} {slug}", word(v, TermId::AlertNoTurn, Say::ONE))
            } else {
                format!("{slug} {}", alert.detail)
            };
            let why = if silent || stagnant {
                alert.detail.clone()
            } else {
                match (stall, since) {
                    (true, Some(since)) => format!("since {since}"),
                    _ => String::new(),
                }
            };
            found.push(Alert {
                session: subject.session.clone(),
                key: format!(
                    "subject:{slug}:{}:{}",
                    alert.kind,
                    alert.since.as_deref().unwrap_or("")
                ),
                kind: if stall || silent || stagnant {
                    AlertKind::Stall
                } else {
                    AlertKind::Contradiction
                },
                notice: SubjectAlertKind::parse(&alert.kind)
                    .map_or(MainNotice::None, SubjectAlertKind::notice),
                since: alert.since.clone(),
                subject: Some(slug.to_owned()),
                what,
                why,
            });
        }
    }
    found
}

fn singleton_alerts(facts: &AlertFacts) -> Vec<Alert> {
    let mut found = Vec::new();
    if let Some(checkout) = facts.checkout.as_deref().filter(|c| !c.is_empty()) {
        found.push(Alert {
            session: None,
            key: "checkout".to_owned(),
            kind: AlertKind::Checkout,
            // The panel's own read: overlordd's alert pass never sees it.
            notice: MainNotice::None,
            since: None,
            subject: None,
            what: "panel on the installed overlord".to_owned(),
            why: checkout.to_owned(),
        });
    }
    if let Some(backup) = &facts.backup {
        let since = clock_of(backup.since.as_deref());
        found.push(Alert {
            session: None,
            // One episode per run of failures: a success ends it, the next run of failures is a new one.
            key: format!("backup:{}", backup.since.as_deref().unwrap_or("")),
            kind: AlertKind::Backup,
            // Nothing else tells anyone: the job only records each failure and retries.
            notice: MainNotice::Notice,
            since: backup.since.clone(),
            subject: None,
            what: "off-host backup failing".to_owned(),
            why: format!(
                "{} runs in a row{}: {}",
                backup.runs,
                since.map_or_else(String::new, |s| format!(" since {s}")),
                backup.error.split('\n').next().unwrap_or("").trim()
            ),
        });
    }
    // A target with nothing scheduled to fill it: no run fails, so no failed run can report it. One episode per cause,
    // so fixing one cause and hitting the next is told again.
    if let Some(schedule) = &facts.backup_schedule {
        found.push(Alert {
            session: None,
            key: format!("backup-schedule:{}", schedule.cause),
            kind: AlertKind::Backup,
            // The start only logs its `not added: …` line, and a switched-off row is silent.
            notice: MainNotice::Notice,
            since: None,
            subject: None,
            what: "off-host backup not scheduled".to_owned(),
            why: schedule.why.clone(),
        });
    }
    found
}

fn host_alerts(facts: &AlertFacts) -> Vec<Alert> {
    facts
        .host
        .iter()
        .map(|h| Alert {
            session: None,
            key: host_alert_id(&h.key, &h.episode),
            kind: AlertKind::Host,
            // Whoever raised it chose to say so on the panel: the main session is not told.
            notice: MainNotice::None,
            since: h.since.clone(),
            subject: None,
            what: h.what.clone(),
            why: h.why.clone(),
        })
        .collect()
}

/// An alert as one line of text: `⚠ what · why`.
pub fn alert_line(alert: &Alert) -> String {
    if alert.why.is_empty() {
        format!("⚠ {}", alert.what)
    } else {
        format!("⚠ {} · {}", alert.what, alert.why)
    }
}

/// The workspace's live supervisor incidents, newest first.
fn live_incidents(db: &Db, key: &str) -> Result<Vec<IncidentFact>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT session, model, error, since_ts FROM supervisor_incidents
          WHERE workspace=? AND cleared_ts IS NULL ORDER BY since_ts DESC",
    )?;
    let rows = stmt
        .query_map([key], |r| {
            Ok(IncidentFact {
                session: r.get(0)?,
                model: r.get(1)?,
                error: r.get(2)?,
                since: iso(Some(r.get(3)?)),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// What reading the workspace's alerts does with each session's pane read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneRead {
    /// The alert pass: record each read, so a pane gone for `GONE_SECONDS` reads gone without waiting for the
    /// reconcile pass.
    Record,
    /// A reader: only read the recorded mark.
    ReadOnly,
}

/// The workspace's alerts now, [`alerts_now`] with `record` as [`PaneRead::Record`] and otherwise
/// [`PaneRead::ReadOnly`]. Only the pass tests read alerts this way; the API reads [`alerts_now`] read-only.
#[cfg(test)]
pub async fn current_alerts(
    s: &Swarm,
    key: &str,
    now: f64,
    record: bool,
) -> Result<Vec<Alert>, Error> {
    let pane_read = if record {
        PaneRead::Record
    } else {
        PaneRead::ReadOnly
    };
    alerts_now(s, key, now, pane_read).await
}

/// The 4a `pane-gone` card on the ticket `session` holds (its head): open while its pane reads gone, cleared once it
/// does not. A session retired (a stop the main session made) is never listed, so it never gets one; nor does a
/// workspace that was stopped.
fn pane_gone_card(db: &Db, key: &str, session: &str, gone: bool, now: f64) -> Result<(), Error> {
    let stopped: Option<f64> = db
        .conn()
        .query_row(
            "SELECT stopped_ts FROM workspaces WHERE key=?",
            [key],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let Some(head) = open_of_session(db, key, session)?.into_iter().next() else {
        return Ok(());
    };
    if gone && stopped.is_none() {
        open_broken(
            db,
            key,
            &head.slug,
            BlockerKind::BrokenInfra,
            "pane-gone",
            &format!("{session}'s pane is gone"),
            None,
            now,
        )?;
    } else {
        clear_broken(db, key, &head.slug, "pane-gone", now)?;
    }
    Ok(())
}

/// The workspace's alerts now, each session's pane read handled as `pane_read` says.
pub async fn alerts_now(
    s: &Swarm,
    key: &str,
    now: f64,
    pane_read: PaneRead,
) -> Result<Vec<Alert>, Error> {
    // Read before the db guard below is taken: the host is asked over the mesh, and the guard must not be held across it.
    let unrecorded = unrecorded_homes(s, key).await?;
    let listed = list_sessions(&s.db(), key, now, ListOptions::default())?;
    let mut sessions = Vec::new();
    for w in listed.into_iter().map(|w| w.session) {
        let pane = match w.pane.as_deref().filter(|p| !p.is_empty()) {
            Some(pane) => s.host.status(pane).await.ok().flatten(),
            None => None,
        };
        let db = s.db();
        let gone = match pane_read {
            PaneRead::Record => record_pane_read(&db, key, &w.name, pane.is_none(), now)?,
            PaneRead::ReadOnly => pane_gone(&db, key, &w.name, pane.is_none(), now)?,
        };
        if pane_read == PaneRead::Record
            && let Err(e) = pane_gone_card(&db, key, &w.name, gone, now)
        {
            tracing::info!("alerts: {key} {}: pane-gone card: {}", w.name, e.message());
        }
        sessions.push(SessionFact {
            name: w.name,
            pane_gone: gone,
        });
    }
    let db = s.db();
    let mut open: BTreeMap<String, Vec<SubjectAlert>> = BTreeMap::new();
    for a in open_alerts(&db, key)? {
        open.entry(a.slug.clone()).or_default().push(a);
    }
    let mut stmt = db
        .conn()
        .prepare("SELECT slug, title, session FROM subjects WHERE workspace=?")?;
    let subjects = stmt
        .query_map([key], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .map(|(slug, title, session)| SubjectFact {
            alerts: open.remove(&slug).unwrap_or_default(),
            slug: Some(slug),
            title,
            session,
        })
        .collect();
    drop(stmt);
    let facts = AlertFacts {
        incidents: live_incidents(&db, key)?,
        sessions,
        unrecorded: unrecorded
            .into_iter()
            .map(|(name, reason)| UnrecordedFact { name, reason })
            .collect(),
        subjects,
        checkout: None,
        backup: backup_failing(&db, key)?.map(|b| BackupFact {
            runs: b.runs,
            since: iso(Some(b.since)),
            error: b.error,
        }),
        backup_schedule: backup_schedule_problem(&db, &s.env, key)?.map(|p| BackupScheduleFact {
            cause: p.cause.as_str().to_owned(),
            why: p.why,
        }),
        host: crate::store::host_alerts::live(&db, now)?
            .into_iter()
            .map(|h| HostAlertFact {
                key: h.key,
                what: h.what,
                why: h.why,
                since: iso(Some(h.since)),
                episode: host_episode(h.since),
            })
            .collect(),
    };
    Ok(alerts(&facts, &vocabulary(&db, key)?))
}

/// One open episode: what it said, when the pass first saw it (epoch seconds), and whether the main session was told. One not
/// yet told is told again on the next pass, under the same `opened` and so the same mail key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Episode {
    pub line: String,
    #[serde(rename = "agent")]
    pub session: Option<String>,
    pub subject: Option<String>,
    pub since: Option<String>,
    pub opened: f64,
    /// Absent from a file written before it: every episode such a file holds was told.
    #[serde(default = "told", skip_serializing_if = "is_told")]
    pub told: bool,
}

fn told() -> bool {
    true
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's `skip_serializing_if` takes the field by reference"
)]
fn is_told(told: &bool) -> bool {
    *told
}

/// Per workspace key, its open episodes by alert key.
pub type Episodes = BTreeMap<String, BTreeMap<String, Episode>>;

/// The open episodes, or none when the file is missing or unreadable: the worst case is one repeated alert.
pub fn load_episodes(dir: &Path) -> Episodes {
    std::fs::read_to_string(dir.join(ALERTS_FILE))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save_episodes(episodes: &Episodes, dir: &Path) -> Result<(), Error> {
    let file = dir.join(ALERTS_FILE);
    let tmp = dir.join(format!("{ALERTS_FILE}.tmp"));
    let value = serde_json::to_value(episodes).map_err(Error::internal)?;
    std::fs::write(&tmp, format!("{}\n", stringify(&value)))?;
    std::fs::rename(&tmp, &file)?;
    Ok(())
}

/// The facts a notification names, one per line, in the workspace's words.
fn facts_of(episode: &Episode, v: &Vocabulary) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(session) = &episode.session {
        lines.push(format!(
            "- {}: {session}",
            word(v, TermId::Session, Say::ONE)
        ));
    }
    if let Some(subject) = &episode.subject {
        lines.push(format!(
            "- {}: {subject}",
            word(v, TermId::Ticket, Say::ONE)
        ));
    }
    lines.push(format!(
        "- since: {}",
        episode
            .since
            .clone()
            .or_else(|| iso(Some(episode.opened)))
            .unwrap_or_default()
    ));
    lines
}

/// Tell the main session a new alert the way its `notice` says; resolves once she has been told.
async fn opened(s: &Swarm, key: &str, alert: &Alert, episode: &Episode) -> Result<(), Error> {
    if alert.notice == MainNotice::None {
        return Ok(());
    }
    let body = {
        let db = s.db();
        let mut body = vec![episode.line.clone(), String::new()];
        body.extend(facts_of(episode, &vocabulary(&db, key)?));
        body.join("\n")
    };
    tell_main(
        s.notify.as_ref(),
        &s.db,
        key,
        &Notice {
            tag: "alert",
            subject: &alert.what,
            from: OVERLORD,
            body: &body,
        },
    )
    .await
}

/// One workspace: every new alert told as its notice says; returns the episodes still open, a cleared one dropped.
async fn workspace_pass(
    s: &Swarm,
    key: &str,
    now: f64,
    open: &BTreeMap<String, Episode>,
) -> Result<BTreeMap<String, Episode>, Error> {
    let mut next = BTreeMap::new();
    for alert in alerts_now(s, key, now, PaneRead::Record).await? {
        let episode = match open.get(&alert.key) {
            Some(known) if known.told => {
                next.insert(alert.key.clone(), known.clone());
                continue;
            }
            Some(known) => known.clone(),
            None => Episode {
                line: alert_line(&alert),
                opened: now,
                since: alert.since.clone(),
                subject: alert.subject.clone(),
                session: alert.session.clone(),
                told: false,
            },
        };
        match opened(s, key, &alert, &episode).await {
            Ok(()) => {
                tracing::info!(
                    "alerts: {key}: {}{}",
                    episode.line,
                    if alert.notice == MainNotice::None {
                        " (panel only)"
                    } else {
                        ""
                    }
                );
                next.insert(
                    alert.key.clone(),
                    Episode {
                        told: true,
                        ..episode
                    },
                );
            }
            Err(e) => {
                tracing::info!("alerts: {key}: {} not told: {}", alert.key, e.message());
                next.insert(alert.key.clone(), episode);
            }
        }
    }
    Ok(next)
}

/// Every workspace's pass, in the boot loop after reconcile: the stall it flags is an alert this same minute. `dir`
/// is the state dir, which keeps `alerts.json`.
pub async fn alert_pass(s: &Swarm, dir: &Path) -> Result<(), Error> {
    let episodes = load_episodes(dir);
    let keys = workspace_keys(&s.db())?;
    let mut out = Episodes::new();
    for key in keys {
        let open = episodes.get(&key).cloned().unwrap_or_default();
        let now = s.now();
        match workspace_pass(s, &key, now, &open).await {
            Ok(next) => {
                out.insert(key, next);
            }
            Err(e) => {
                tracing::info!("alerts: {key}: {}", e.message());
                out.insert(key, open);
            }
        }
    }
    save_episodes(&out, dir)
}

/// The boot loop's `alert` pass, over the state dir.
#[derive(Debug, Default, Clone, Copy)]
pub struct AlertPass;

impl Pass for AlertPass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let dir = s.state_dir()?;
            alert_pass(s, dir.path()).await
        })
    }
}
