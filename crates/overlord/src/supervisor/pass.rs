//! The per-minute pass overlordd runs for the supervisor job
//! (`supervisor.pass`, the `supervisor-pass` cron row). Three steps in one pass, and none costs a model call:
//!  1. provider incidents: every session file's tail is read; an error persisting past [`persistent`]'s threshold is
//!     stored and told to the main session once, and nothing in between; a transient one is no incident. A recovery
//!     (the next request succeeds, or the run drops under the threshold) is a quiet kind: recorded and logged, never
//!     sent. The main session decides what to do about an incident.
//!  2. stagnation: a working session whose run hung, whose command is retried unchanged or that shows no progress
//!     is told to the main session once ([`super::stagnation`]).
//!  3. the pushes: every nudge and tell [`super::tickets`] has due goes out now, worded from its template
//!     ([`super::push`]).
//!
//! Not ported (light ticket model): the progress notes (`note.ts`: no `progress_note` or claim on the row) and the
//! peer asks (`peers.ts`: the pipeline's plan validations), with the outcome's `notes` and `peers`.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::jobs::JobName;
use overlord_core::json::stringify;
use overlord_core::state::iso;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde::Serialize;
use serde_json::Value;

use super::incidents::{
    Found, IncidentChange, classify, from_restart, incident_of, persistent, process_boot_ts, record,
};
use super::push::{PushDeps, send_due};
use super::stagnation::{StagnationDeps, check};
use super::stalls::{StallDeps, StallSeams, check_reviews, check_stalls};
use super::tickets::observe;
use crate::idleness::records::{clear_broken, covered, open_broken};
use crate::locks::lock;
use crate::notice::{Notice, Notify, OVERLORD, tell};
use crate::processes::tree::ProcessTrees;
use crate::profile::Profile;
use crate::role_models::lead_selector;
use crate::rpc::Backend;
use crate::session_files::entry::tail_error;
use crate::store::blockers::{
    self, BlockerKind, PROVIDER_REFUSAL, PROVIDER_REFUSAL_PROSE, RefusalTurn,
    provider_refusal_origin,
};
use crate::store::job_state::mark_end;
use crate::store::sessions::{
    ListOptions, ListScope, list_sessions, live_session_file_of, main_name, main_session,
    standing_sessions,
};
use crate::store::tickets::open_of_session;
use crate::swarm::fallback::refusal_card_evidence;
use crate::vocab::{Say, TermId, Vocabulary, vocabulary, word};

/// `supervisor.incident-window-seconds`'s code default in seconds: how long a provider error stays live with a
/// workspace that stored nothing.
#[cfg(test)]
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a whole number of seconds"
)]
pub const INCIDENT_WINDOW: f64 = crate::config::stored::INCIDENT_WINDOW_SECONDS as f64;

/// What one pass runs on.
#[derive(Clone, Copy)]
pub struct PassDeps<'a> {
    pub db: &'a Mutex<Db>,
    pub key: &'a str,
    pub now: f64,
    pub notify: &'a dyn Notify,
    /// `supervisor.incident-window-seconds` unless a test shortens it.
    pub window: f64,
    /// The session host seam: the live children's sessions and states.
    pub rpc: &'a dyn Backend,
    /// What the stagnation check reads a stalled run by: overlordd's processing queue directory, the process table and
    /// git.
    pub stagnation: StagnationSeams<'a>,
    /// What the stall checks relaunch a dead holder with, and remember its first sighting in ([`super::stalls`]).
    pub stalls: StallSeams<'a>,
}

/// The stagnation check's reads of the machine (see [`super::stagnation`]).
#[derive(Clone, Copy, Debug)]
pub struct StagnationSeams<'a> {
    pub processes: Option<&'a std::path::Path>,
    pub trees: &'a dyn ProcessTrees,
    pub exec: &'a dyn Exec,
}

impl std::fmt::Debug for PassDeps<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PassDeps")
            .field("key", &self.key)
            .field("now", &self.now)
            .field("window", &self.window)
            .finish_non_exhaustive()
    }
}

/// One incident change the pass told (a recovery: logged).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    pub session: String,
    pub change: String,
    pub error: String,
}

/// What one pass did, in TS's key order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PassOutcome {
    pub incidents: Vec<Change>,
    pub pass: Option<String>,
    /// The pushes this pass sent: kind, then the ticket's id and slug.
    pub pushed: Vec<String>,
    pub workspace: String,
    /// One line: what this pass did, as the run button shows it.
    pub summary: String,
}

/// A session of the workspace with its session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub name: String,
    pub profile: String,
    pub model: Option<String>,
    pub session_file: Option<String>,
    /// The session's own home: what the main session acts on when she restarts it.
    pub pane: Option<String>,
}

/// Every session of the workspace with its session: the main session, the workers, the standing profiles.
pub fn sessions_of(
    db: &Db,
    key: &str,
    now: f64,
    live: &BTreeMap<String, String>,
) -> Result<Vec<Session>, Error> {
    let session = |name: &str| live_session_file_of(db, key, name, live);
    let workspace = db
        .conn()
        .query_row("SELECT 1 FROM workspaces WHERE key=?", [key], |_| Ok(()))
        .optional()?;
    let mut sessions = Vec::new();
    if workspace.is_some()
        && let Ok(main) = main_session(db, key)
    {
        sessions.push(Session {
            session_file: session(&main.name)?,
            profile: Profile::Lead.name().to_owned(),
            model: lead_selector(db, key)?,
            pane: main.pane,
            name: main.name,
        });
    }
    let workers = ListOptions {
        scope: ListScope::Every,
        ..ListOptions::default()
    };
    for w in list_sessions(db, key, now, workers)? {
        if w.profile.is_some_and(Profile::is_standing) {
            continue;
        }
        let w = w.session;
        sessions.push(Session {
            session_file: session(&w.name)?,
            profile: w.profile.map_or("", Profile::name).to_owned(),
            model: w.model,
            pane: w.pane,
            name: w.name,
        });
    }
    for s in standing_sessions(db, key)? {
        sessions.push(Session {
            session_file: session(&s.name)?,
            profile: s.profile.map_or("", Profile::name).to_owned(),
            model: s.model,
            pane: s.pane,
            name: s.name,
        });
    }
    Ok(sessions)
}

fn seen(session: &Session, now: f64, window: f64) -> Option<Found> {
    let session_file = session.session_file.as_deref()?;
    let err = tail_error(std::path::Path::new(session_file), now, window)?;
    Some(Found {
        session: session.name.clone(),
        error: err.message,
        model: err.model.or_else(|| session.model.clone()),
        retries: i64::from(err.retries),
        profile: session.profile.clone(),
        since: err.since.unwrap_or(now),
        last: err.last.unwrap_or(now),
        status: err.status,
    })
}

/// A session's profile as the workspace says it: the word of the profile's term.
fn profile_word(v: &Vocabulary, profile: &str) -> String {
    Profile::parse(profile).map_or_else(|| profile.to_owned(), |p| word(v, p.term(), Say::ONE))
}

fn incident_body(found: &Found, pane: Option<&str>, v: &Vocabulary) -> String {
    [
        format!(
            "**{}** ({}{}) is stuck on the model provider.",
            found.session,
            profile_word(v, &found.profile),
            pane.filter(|p| !p.is_empty())
                .map_or_else(String::new, |p| format!(", {p}"))
        ),
        String::new(),
        format!("- model: `{}`", found.model.as_deref().unwrap_or("unknown")),
        format!("- error, verbatim: `{}`", found.error),
        format!("- failed retries in a row: {}", found.retries),
        format!("- since: {}", iso(Some(found.since)).unwrap_or_default()),
        String::new(),
        format!(
            "The {} does not act on this: you decide (restart the session, switch its model with your tool `session_set_model`, or leave it).",
            word(v, TermId::Supervisor, Say::ONE)
        ),
    ]
    .join("\n")
}

/// JS `String(n)` of a timestamp.
fn number_text(n: f64) -> String {
    stringify(&Value::from(n))
}

/// The cause of a 4a card a provider incident opens on the session's head ticket, cleared with the incident.
const INCIDENT_CAUSE: &str = "provider-incident";
/// Keep the cards of `session`'s head ticket in step with what its session file shows. A session holding no ticket
/// has nowhere to put one.
fn sync_cards(d: &PassDeps<'_>, session: &Session, found: Option<&Found>) -> Result<(), Error> {
    let db = lock(d.db);
    let Some(head) = open_of_session(&db, d.key, &session.name)?
        .into_iter()
        .next()
    else {
        return Ok(());
    };
    match found {
        Some(f) => {
            let prose = format!(
                "{} is stuck on the model provider: {}",
                session.name, f.error
            );
            open_broken(
                &db,
                d.key,
                &head.slug,
                BlockerKind::BrokenInfra,
                INCIDENT_CAUSE,
                &prose,
                Some(&f.error),
                d.now,
            )?;
        }
        None => {
            clear_broken(&db, d.key, &head.slug, INCIDENT_CAUSE, d.now)?;
        }
    }
    sync_refusal_cards(&db, d.key, &head.slug, session, d.now)
}

fn sync_refusal_cards(
    db: &Db,
    key: &str,
    slug: &str,
    session: &Session,
    now: f64,
) -> Result<(), Error> {
    let (refusal, success) = session
        .session_file
        .as_deref()
        .map_or_default(|file| refusal_card_evidence(Path::new(file), now));
    let open = blockers::open_of(db, key, slug)?;
    let mut cards = open
        .iter()
        .filter(|card| card.kind == BlockerKind::BrokenAgent && card.name == PROVIDER_REFUSAL)
        .peekable();
    if refusal.is_none() && cards.peek().is_none() {
        return Ok(());
    }

    let declared = covered(db, key, slug, Some(&session.name), now)?.declared();
    for card in cards {
        if declared {
            blockers::clear(db, key, card.id, "overlord", "cleared", now)?;
            continue;
        }
        let Some((origin, since)) = provider_refusal_origin(card)? else {
            continue;
        };
        if origin != session.name {
            continue;
        }
        let outcome = if success.is_some_and(|at| at > since) {
            "session completed a turn after the provider refusal"
        } else if refusal.as_ref().is_some_and(|r| r.since > since) {
            "superseded by a later provider refusal"
        } else {
            continue;
        };
        blockers::clear(db, key, card.id, "overlord", outcome, now)?;
    }
    if !declared && let Some(r) = refusal {
        let prose = format!(
            "{}{PROVIDER_REFUSAL_PROSE}{}): {}",
            session.name, r.model, r.message
        );
        blockers::raise_provider_refusal(
            db,
            key,
            slug,
            &RefusalTurn {
                session: session.name.as_str().into(),
                entry: r.entry.as_str().into(),
                since: r.since,
            },
            &prose,
            &r.message,
            now,
        )?;
    }
    Ok(())
}

async fn alert_incidents(
    d: &PassDeps<'_>,
    live: &BTreeMap<String, String>,
) -> Result<Vec<Change>, Error> {
    let (main_session, v, sessions) = {
        let db = lock(d.db);
        (
            main_name(&db, d.key)?,
            vocabulary(&db, d.key)?,
            sessions_of(&db, d.key, d.now, live)?,
        )
    };
    let mut changes = Vec::new();
    for session in sessions {
        // An error that follows overlordd's own boot within the window is its restart, not a provider fault.
        let found = seen(&session, d.now, d.window)
            .filter(|f| persistent(f) && !from_restart(f.since, process_boot_ts(), d.window));
        sync_cards(d, &session, found.as_ref())?;
        let old = incident_of(&lock(d.db), d.key, &session.name)?;
        let Some(change) = classify(old.as_ref(), found.as_ref()) else {
            record(
                &lock(d.db),
                d.key,
                &session.name,
                found.as_ref(),
                None,
                d.now,
            )?;
            continue;
        };
        let (body, subject, quiet) = match (&found, change) {
            (Some(found), IncidentChange::New | IncidentChange::Changed) => (
                incident_body(found, session.pane.as_deref(), &v),
                format!(
                    "provider incident: {} ({})",
                    session.name,
                    found.model.as_deref().unwrap_or("unknown")
                ),
                false,
            ),
            _ => (
                format!(
                    "**{}** ({}) recovered: no provider error in its session for {}s.",
                    session.name,
                    profile_word(&v, &session.profile),
                    number_text(d.window)
                ),
                format!("provider recovered: {}", session.name),
                true,
            ),
        };
        let notice = Notice {
            tag: "supervisor",
            subject: &subject,
            from: OVERLORD,
            body: &body,
        };
        if quiet {
            tracing::info!(
                "supervisor pass {}: main session not told (quiet): {}",
                d.key,
                notice.text()
            );
        } else if let Err(e) = tell(d.notify, &main_session, &notice).await {
            // Nothing recorded: the next pass classifies the same change and tells it again.
            tracing::warn!(
                "supervisor pass {}: {} {} not told: {}",
                d.key,
                session.name,
                change.as_str(),
                e.message()
            );
            continue;
        }
        record(
            &lock(d.db),
            d.key,
            &session.name,
            found.as_ref(),
            Some(change),
            d.now,
        )?;
        changes.push(Change {
            session: session.name,
            change: change.as_str().to_owned(),
            error: found.map_or_else(String::new, |f| f.error),
        });
    }
    Ok(changes)
}

/// One pass for one workspace: incidents, stagnation, then the due pushes.
pub async fn pass_workspace(d: &PassDeps<'_>) -> Result<PassOutcome, Error> {
    let observed = observe(d.db, d.key, d.rpc).await?;
    let live = &observed.sessions;
    let incidents = alert_incidents(d, live).await?;
    // A failed read costs this minute's check: a stall is told the next pass, and nothing else depends on it.
    let stalled = check(&StagnationDeps {
        db: d.db,
        key: d.key,
        now: d.now,
        observed: &observed,
        processes: d.stagnation.processes,
        trees: d.stagnation.trees,
        exec: d.stagnation.exec,
    })
    .await
    .unwrap_or_else(|e| {
        tracing::info!("supervisor pass {}: stagnation: {}", d.key, e.message());
        Vec::new()
    });
    let push = PushDeps {
        db: d.db,
        key: d.key,
        now: d.now,
        notify: d.notify,
        observed: &observed,
    };
    // A failed read costs this minute's checks, as the stagnation's does.
    let stalls = check_stalls(&StallDeps {
        push,
        rpc: d.rpc,
        seams: d.stalls,
    })
    .await
    .unwrap_or_else(|e| {
        tracing::info!("supervisor pass {}: stalls: {}", d.key, e.message());
        Vec::new()
    });
    let due = send_due(&push).await;
    // CI nudges take precedence over review for the same recipient in this pass.
    let reviews = check_reviews(&push, due.as_deref().unwrap_or_default())
        .await
        .unwrap_or_else(|e| {
            tracing::info!("supervisor pass {}: missing review: {}", d.key, e.message());
            Vec::new()
        });
    let pushed: Vec<String> = stalls
        .into_iter()
        .chain(due?)
        .chain(reviews)
        .map(|p| {
            format!(
                "{} {} {}",
                p.kind,
                p.id.as_deref().unwrap_or("null"),
                p.slug
            )
        })
        .collect();
    mark_end(&lock(d.db), d.key, JobName::Supervisor, d.now)?;
    let parts: Vec<String> = [
        (!stalled.is_empty()).then(|| format!("stalled: {}", stalled.join(", "))),
        (!pushed.is_empty()).then(|| format!("pushed: {}", pushed.join(", "))),
    ]
    .into_iter()
    .flatten()
    .collect();
    let summary = if parts.is_empty() {
        "nothing to report".to_owned()
    } else {
        parts.join("; ")
    };
    tracing::info!(
        "supervisor pass {}: {} incident change(s), {summary}",
        d.key,
        incidents.len()
    );
    Ok(PassOutcome {
        incidents,
        pass: iso(Some(d.now)),
        pushed,
        workspace: d.key.to_owned(),
        summary,
    })
}
