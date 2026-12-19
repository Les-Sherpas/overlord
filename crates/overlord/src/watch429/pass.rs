//! overlordd's 429 watch, one pass a minute: read every source, group the sightings into
//! episodes, then give the oldest new episode a debugger ticket, or tell it to the one already open. At most one 429
//! ticket is open at a time, and one per account per cooldown. The sessions' files are read every pass; Mimic is read
//! every five minutes (`/status` and `/requests`, on Mimic's control API or its gateway: `mimic/reads.rs`) when
//! `anthropic429.mimic` is on: a failed read never holds
//! up the sessions' sightings, and three in a row make the next ticket say mimic is unavailable. An overlord with no
//! Mimic set up is no failure: the source is simply absent.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use overlord_core::exec::Exec;
use overlord_core::json::{dumps, js_number};
use overlord_core::{Env, Error};
use overlord_db::Db;
use rusqlite::{Connection, OptionalExtension as _};
use serde_json::{Map, Value, json};

use super::episodes::{Episode, pending, record, settle};
use super::settings::{COOLDOWN_DEFAULT, COOLDOWN_SETTING, MAC_CHOICES, MAC_DEFAULT, MAC_SETTING};
use super::sources::{
    HttpFeed, MacCursors, MacRead, MimicFeed, SessionEntry, Sighting, mac_sightings,
    session_sightings,
};
use super::ticket::{
    LaunchDeps, MacState, OpenTicket, TicketDispatch, WatchHost, launch, open_ticket, summary,
    tell_main,
};
use crate::daemon::boot::Pass;
use crate::locks::lock;
use crate::notice::{Notice, Notify, OVERLORD, tell};
use crate::rpc::backend::BoxFuture;
use crate::store::stored::{stored_choice, stored_int};
use crate::supervisor::pass::sessions_of;
use crate::swarm::Swarm;
use crate::swarm::dispatch::{Dispatch, dispatch, validate_dispatch};
use crate::swarm::models::Catalog;
use crate::swarm::set_model::{CatalogSource, LiveCatalog};

/// How often mimic is read.
pub const MAC_EVERY_S: f64 = 300.0;
/// Consecutive failed mimic reads after which a ticket says the source is unavailable.
pub const MAC_FAILURES: f64 = 3.0;

/// The workspace the watch dispatches into: `named` (`OVERLORD_429_WORKSPACE`), else the oldest workspace. mimic is
/// one per machine.
pub fn watch429_workspace(db: &Db, named: Option<&str>) -> Result<Option<String>, Error> {
    let conn = db.conn();
    Ok(match named {
        Some(named) => conn
            .query_row("SELECT key FROM workspaces WHERE key=?", [named], |r| {
                r.get(0)
            })
            .optional()?,
        None => conn
            .query_row(
                "SELECT key FROM workspaces ORDER BY created_ts, key LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?,
    })
}

fn cursors(db: &Db, workspace: &str) -> Result<BTreeMap<String, String>, Error> {
    let mut stmt = db
        .conn()
        .prepare("SELECT name, value FROM anthropic_429_cursors WHERE workspace=?")?;
    let rows = stmt
        .query_map([workspace], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<BTreeMap<String, String>>>()?;
    Ok(rows)
}

fn set_cursor(conn: &Connection, workspace: &str, name: &str, value: &str) -> Result<(), Error> {
    conn.execute(
        "INSERT INTO anthropic_429_cursors (workspace, name, value) VALUES (?, ?, ?)
         ON CONFLICT(workspace, name) DO UPDATE SET value=excluded.value",
        [workspace, name, value],
    )?;
    Ok(())
}

/// What one pass reads and acts through.
#[derive(Debug, Clone, Copy)]
pub struct WatchDeps<'a> {
    pub db: &'a Mutex<Db>,
    pub notify: &'a dyn Notify,
    pub host: &'a dyn WatchHost,
    /// Epoch seconds.
    pub now: f64,
    /// Mimic's 429 evidence.
    pub mimic: &'a dyn MimicFeed,
    /// `OVERLORD_429_WORKSPACE`.
    pub workspace: Option<&'a str>,
}

/// What one pass did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WatchOutcome {
    pub opened: usize,
    pub launched: Option<String>,
    pub appended: usize,
}

impl WatchOutcome {
    /// `{appended, launched, opened}`, as TS logs it.
    pub fn json(&self) -> Value {
        json!({ "appended": self.appended, "launched": self.launched, "opened": self.opened })
    }
}

/// Every live session and the session it runs: the supervisor's [`sessions_of`] (the main session, the sessions, the special sessions).
fn session_entries(db: &Db, key: &str, now: f64) -> Result<Vec<SessionEntry>, Error> {
    Ok(sessions_of(db, key, now, &BTreeMap::new())?
        .into_iter()
        .map(|a| SessionEntry {
            name: a.name,
            session_file: a.session_file,
        })
        .collect())
}

/// The cursor holding when a session's last recorded 429 began: its tail error reads again on every pass of its window,
/// and is one sighting.
fn session_cursor(name: &str) -> String {
    format!("session:{name}")
}

/// The sessions' 429s not yet recorded, each with its session's name: Overlord's own session files. A failure is logged,
/// never the pass's.
fn sessions_read(
    deps: &WatchDeps<'_>,
    key: &str,
    stored: &BTreeMap<String, String>,
) -> Vec<(String, Sighting)> {
    match session_entries(&lock(deps.db), key, deps.now) {
        Ok(sessions) => sessions
            .iter()
            .flat_map(|entry| {
                let cursor = session_cursor(&entry.name);
                let recorded = stored
                    .contains_key(&cursor)
                    .then(|| number(stored, &cursor));
                session_sightings(std::slice::from_ref(entry), deps.now)
                    .into_iter()
                    .filter(move |s| recorded.is_none_or(|at| s.at > at))
                    .map(|s| (entry.name.clone(), s))
            })
            .collect(),
        Err(e) => {
            tracing::info!("overlordd: anthropic429: sessions: {}", e.message());
            Vec::new()
        }
    }
}

/// `Number(text ?? 0)` of a stored cursor; one that does not parse reads as 0.
fn number(stored: &BTreeMap<String, String>, name: &str) -> f64 {
    stored
        .get(name)
        .and_then(|v| v.trim().parse::<f64>().ok())
        .unwrap_or(0.0)
}

/// The cursors the mimic source keeps between passes.
mod mac_cursor {
    /// Consecutive failed reads (`Number` text, as TS wrote it).
    pub const FAILURES: &str = "mac:failures";
    /// Why the last read failed.
    pub const WHY: &str = "mac:why";
    /// When the source was last read.
    pub const LAST_RUN: &str = "mac:last-run";
    /// The newest sequence number read.
    pub const SEQ: &str = "mac:seq";
    /// Each error key's newest time read, as a JSON object.
    pub const ERRORS: &str = "mac:errors";
}

/// The mimic source's state after `failures` failed reads in a row, the last for `why`.
fn mac_state(failures: f64, why: String) -> MacState {
    MacState {
        unavailable: failures >= MAC_FAILURES,
        why,
    }
}

/// mimic, when on and due; updates the failure count. Returns the sightings and whether the source is unavailable.
async fn mac_read(
    deps: &WatchDeps<'_>,
    key: &str,
    stored: &BTreeMap<String, String>,
) -> Result<(Vec<Sighting>, MacState), Error> {
    let failures = number(stored, mac_cursor::FAILURES);
    let why = stored.get(mac_cursor::WHY).cloned().unwrap_or_default();
    let on = stored_choice(&lock(deps.db), key, MAC_SETTING, &MAC_CHOICES, MAC_DEFAULT)? == "on";
    if !on {
        return Ok((Vec::new(), MacState::default()));
    }
    if deps.now - number(stored, mac_cursor::LAST_RUN) < MAC_EVERY_S {
        return Ok((Vec::new(), mac_state(failures, why)));
    }
    set_cursor(
        lock(deps.db).conn(),
        key,
        mac_cursor::LAST_RUN,
        &js_number(deps.now),
    )?;
    let errors: BTreeMap<String, f64> =
        serde_json::from_str(stored.get(mac_cursor::ERRORS).map_or("{}", String::as_str))?;
    let cursors = MacCursors {
        errors,
        seq: number(stored, mac_cursor::SEQ),
    };
    match mac_sightings(deps.mimic, &cursors).await? {
        MacRead::Failed { why, missing: true } => {
            set_cursor(lock(deps.db).conn(), key, mac_cursor::WHY, &why)?;
            Ok((
                Vec::new(),
                MacState {
                    unavailable: false,
                    why,
                },
            ))
        }
        MacRead::Failed {
            why,
            missing: false,
        } => {
            let n = record_mac_failure(deps, key, failures, &why)?;
            Ok((Vec::new(), mac_state(n, why)))
        }
        MacRead::Ok { sightings, cursors } => {
            record_mac_read(deps, key, &cursors)?;
            Ok((sightings, mac_state(0.0, String::new())))
        }
    }
}

/// One more failed read after `failures`, for `why`: stored, and logged on the first and at [`MAC_FAILURES`]. Answers
/// the new count.
fn record_mac_failure(
    deps: &WatchDeps<'_>,
    key: &str,
    failures: f64,
    why: &str,
) -> Result<f64, Error> {
    let n = failures + 1.0;
    {
        let db = lock(deps.db);
        set_cursor(db.conn(), key, mac_cursor::FAILURES, &js_number(n))?;
        set_cursor(db.conn(), key, mac_cursor::WHY, why)?;
    }
    #[allow(
        clippy::float_cmp,
        reason = "a count of whole failures, compared as TS compares it"
    )]
    if n == 1.0 || n == MAC_FAILURES {
        tracing::info!(
            "overlordd: anthropic429: mimic read failed ({}): {why}",
            js_number(n)
        );
    }
    Ok(n)
}

/// A read that succeeded: the failures reset and the read's cursors kept for the next one.
fn record_mac_read(deps: &WatchDeps<'_>, key: &str, cursors: &MacCursors) -> Result<(), Error> {
    let db = lock(deps.db);
    set_cursor(db.conn(), key, mac_cursor::FAILURES, "0")?;
    set_cursor(db.conn(), key, mac_cursor::SEQ, &js_number(cursors.seq))?;
    let errors: Map<String, Value> = cursors
        .errors
        .iter()
        .map(|(k, v)| (k.clone(), json!(v)))
        .collect();
    set_cursor(
        db.conn(),
        key,
        mac_cursor::ERRORS,
        &Value::Object(errors).to_string(),
    )?;
    Ok(())
}

/// An episode while a ticket is open: settled on that ticket first, then told to its session (best effort) and logged
/// for the main session (quiet). Never fails the pass: a settle that failed tells nobody and is tried again next pass,
/// so a session is told of one episode once.
async fn append(deps: &WatchDeps<'_>, key: &str, e: &Episode, open: &OpenTicket) {
    let body = match summary(e) {
        Ok(body) => body,
        Err(err) => {
            tracing::warn!(
                "overlordd: anthropic429: episode {}: {}",
                e.id,
                err.message()
            );
            return;
        }
    };
    if let Err(err) = settle(&lock(deps.db), e.id, &open.slug, deps.now) {
        tracing::warn!(
            "overlordd: anthropic429: episode {} not settled: {}",
            e.id,
            err.message()
        );
        return;
    }
    if let Some(session) = &open.session {
        let told = format!(
            "{body}\n\nA new Anthropic 429 episode while this ticket is open: weigh it in the note you record on it (`subject_note`)."
        );
        let notice = Notice {
            tag: &open.slug,
            subject: "another Anthropic 429 episode",
            from: OVERLORD,
            body: &told,
        };
        if let Err(err) = tell(deps.notify, session, &notice).await {
            tracing::warn!(
                "overlordd: anthropic429: episode {}: {session} not told: {}",
                e.id,
                err.message()
            );
        }
    }
    tell_main(
        key,
        &open.slug,
        "another Anthropic 429 episode",
        &format!(
            "{body}\n\nTold to the open ticket `{}`'s session; no second ticket is started.",
            open.slug
        ),
    );
}

/// When the watch began on `workspace`: its first pass, kept across restarts. mimic's records and the sessions are
/// The user's too, so a sighting older than this is their history, not an episode; one made while overlordd was down is not.
fn watched_since(
    db: &Db,
    workspace: &str,
    now: f64,
    stored: &BTreeMap<String, String>,
) -> Result<f64, Error> {
    if stored.contains_key("since") {
        return Ok(number(stored, "since"));
    }
    set_cursor(db.conn(), workspace, "since", &js_number(now))?;
    Ok(now)
}

/// `watch429`: one pass.
pub async fn watch429(deps: &WatchDeps<'_>) -> Result<WatchOutcome, Error> {
    let Some(key) = watch429_workspace(&lock(deps.db), deps.workspace)? else {
        return Ok(WatchOutcome::default());
    };
    let key = key.as_str();
    let (stored, since, cooldown) = watch_state(&lock(deps.db), key, deps.now)?;
    let sessions: Vec<(String, Sighting)> = sessions_read(deps, key, &stored)
        .into_iter()
        .filter(|(_, s)| s.at >= since)
        .collect();
    let (mimic, mac) = mac_read(deps, key, &stored).await?;
    let seen: Vec<Sighting> = sessions
        .iter()
        .map(|(_, s)| s.clone())
        .chain(mimic)
        .filter(|s| s.at >= since)
        .collect();
    #[allow(
        clippy::cast_precision_loss,
        clippy::as_conversions,
        reason = "minutes × 60 as seconds: far below 2^53"
    )]
    let cooldown_s = cooldown.saturating_mul(60) as f64;
    let opened = record(&lock(deps.db), key, &seen, cooldown_s)?;
    set_session_cursors(&lock(deps.db), key, &sessions)?;
    let (launched, appended) = serve_waiting(deps, key, &mac).await?;
    Ok(WatchOutcome {
        opened: opened.len(),
        launched,
        appended,
    })
}

/// What the pass reads before it looks: the stored cursors, the time sightings count from, and the cooldown (minutes).
fn watch_state(
    db: &Db,
    key: &str,
    now: f64,
) -> Result<(BTreeMap<String, String>, f64, i64), Error> {
    let stored = cursors(db, key)?;
    let since = watched_since(db, key, now, &stored)?;
    let cooldown = stored_int(db, key, COOLDOWN_SETTING, COOLDOWN_DEFAULT)?;
    Ok((stored, since, cooldown))
}

/// Each session's cursor moves to the 429 just recorded for it.
fn set_session_cursors(db: &Db, key: &str, sessions: &[(String, Sighting)]) -> Result<(), Error> {
    for (name, s) in sessions {
        set_cursor(db.conn(), key, &session_cursor(name), &js_number(s.at))?;
    }
    Ok(())
}

/// The waiting episodes: each joins the open debugger ticket, and with none open the first launches one. Returns the
/// launched ticket's slug and how many episodes joined.
async fn serve_waiting(
    deps: &WatchDeps<'_>,
    key: &str,
    mac: &MacState,
) -> Result<(Option<String>, usize), Error> {
    let mut launched: Option<String> = None;
    let mut appended = 0;
    let waiting = pending(&lock(deps.db), key)?;
    for e in &waiting {
        let open = open_ticket(&lock(deps.db), key)?;
        if let Some(open) = open {
            append(deps, key, e, &open).await;
            appended += 1;
            continue;
        }
        if launched.is_some() {
            break;
        }
        launched = Some(match launch_ticket(deps, key, e, mac).await? {
            Some(slug) => slug,
            None => break,
        });
    }
    Ok((launched, appended))
}

/// The debugger ticket of `e`, launched; `None` when it could not start, which the main session is told.
async fn launch_ticket(
    deps: &WatchDeps<'_>,
    key: &str,
    e: &Episode,
    mac: &MacState,
) -> Result<Option<String>, Error> {
    let launch_deps = LaunchDeps {
        db: deps.db,
        key,
        now: deps.now,
        host: deps.host,
    };
    match launch(&launch_deps, e, mac).await {
        Ok(slug) => Ok(Some(slug)),
        Err(err) => {
            let why = err.message().to_owned();
            tracing::info!(
                "overlordd: anthropic429: episode {} not launched: {why}",
                e.id
            );
            tell_main(
                key,
                "429",
                "an Anthropic 429 ticket could not start",
                &format!(
                    "{}\n\nIts debugger ticket could not start: {why}. overlordd tries again each minute.",
                    summary(e)?
                ),
            );
            Ok(None)
        }
    }
}

/// The real [`WatchHost`]: the agent's live catalog, `validate_dispatch`, and `dispatch` to a session it spawns.
#[derive(Debug)]
pub struct SwarmHost<'a> {
    pub swarm: &'a Swarm,
    pub exec: Arc<dyn Exec>,
    pub catalog: LiveCatalog,
}

/// The worker dispatch of a 429 ticket: no `to`, so the dispatch spawns its session on the ticket's model.
fn worker_dispatch(d: &TicketDispatch) -> Dispatch<'_> {
    Dispatch {
        to: None,
        slug: &d.slug,
        title: &d.title,
        body: &d.body,
        repo: None,
        todos: &[],
        opened_by: None,
        follows: None,
        project: None,
        profile: crate::profile::Profile::Worker,
        custom: None,
        model: Some(&d.model),
        placement: &overlord_core::placement::NO_PLACEMENT_INPUTS,
    }
}

impl WatchHost for SwarmHost<'_> {
    fn catalog(&self) -> BoxFuture<'_, Catalog> {
        self.catalog.catalog()
    }

    fn check(&self, key: &str, d: &TicketDispatch) -> Result<(), Error> {
        validate_dispatch(self.swarm, self.exec.as_ref(), key, &worker_dispatch(d)).map(|_| ())
    }

    fn dispatch<'a>(&'a self, key: &'a str, d: &'a TicketDispatch) -> BoxFuture<'a, String> {
        Box::pin(async move {
            let sent = dispatch(self.swarm, self.exec.as_ref(), key, &worker_dispatch(d)).await?;
            sent.get("session")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| Error::internal("a dispatch answered with no session"))
        })
    }
}

/// The boot loop's `anthropic429` pass: one [`watch429`] on the round's swarm. A failure is logged, never the round's.
#[derive(Debug)]
pub struct Anthropic429Pass {
    exec: Arc<dyn Exec>,
}

impl Anthropic429Pass {
    pub fn new(exec: Arc<dyn Exec>) -> Anthropic429Pass {
        Anthropic429Pass { exec }
    }
}

/// `OVERLORD_429_WORKSPACE`, empty as unset.
fn named_workspace(env: &Env) -> Option<String> {
    env.get("OVERLORD_429_WORKSPACE").map(str::to_owned)
}

impl Pass for Anthropic429Pass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let host = SwarmHost {
                swarm: s,
                exec: Arc::clone(&self.exec),
                catalog: LiveCatalog { env: s.env.clone() },
            };
            let feed = HttpFeed { env: s.env.clone() };
            let workspace = named_workspace(&s.env);
            let deps = WatchDeps {
                db: &s.db,
                notify: s.notify.as_ref(),
                host: &host,
                now: s.clock.now(),
                mimic: &feed,
                workspace: workspace.as_deref(),
            };
            match watch429(&deps).await {
                Ok(out) if out.launched.is_some() || out.appended > 0 => {
                    tracing::info!("overlordd: anthropic429: {}", dumps(&out.json()));
                }
                Ok(_) => {}
                Err(e) => tracing::info!("overlordd: anthropic429: {}", e.message()),
            }
            Ok(())
        })
    }
}
