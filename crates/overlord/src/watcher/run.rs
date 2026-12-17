//! One watcher tick: read the ticket agent's session since the stored cursor, render the `watcher-state` prompt
//! with the stored state and the new turns, make one strict-tool model call straight over HTTP (`call`: Anthropic or
//! Mimic, never the agent), validate the answer and record it. No new turns and no session are a skip (no model call);
//! every failure keeps the previous state and backs off.

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use overlord_core::Env;
use overlord_core::Error;
use overlord_core::json::slice_utf16;
use overlord_core::state::iso;
use overlord_core::template::{TemplateValue, Values};
use overlord_db::Db;
use serde_json::json;

use super::call::{self, Transport};
use super::progress;
use super::state::{self, TicketState};
use super::store::{self, ReadTo, Success, WatcherRow};
use crate::prompts;
use crate::session_files::cursor::{Cursor, ReadEntry, read_session};
use crate::session_files::entry::entry_ts;
use crate::session_files::transcript::{Role, blob_dir, entries_of};
use crate::store::asks::pending_asks;
use crate::store::blockers::{self, BlockerKind, BlockerRow};
use crate::store::{sessions, task_deps, tickets};
use crate::swarm::waiting_on::{WaitingKind, WaitingOn, waiting_on_one};

/// How long one structured call may take.
pub const MODEL_TIMEOUT: Duration = Duration::from_secs(90);
/// The most of one run's turns the prompt carries, newest first.
pub const TURNS_WINDOW: usize = 24_000;
/// The longest text kept of each kind of turn (UTF-16 units).
const USER_MAX: usize = 2_000;
const TOOL_MAX: usize = 200;
const RESULT_MAX: usize = 500;
/// The error text a row keeps of one failure (the db column's own cap).
const ERROR_MAX: usize = 2_000;
/// The prompt id a run renders.
pub const PROMPT: &str = "watcher-state";

/// What a tick needs: the HTTP client the model call goes through, the env its secret and Mimic's control file are
/// read from, and the per-run jitter.
#[derive(Clone)]
pub struct WatcherDeps {
    pub http: Arc<dyn Transport>,
    pub env: Env,
    /// The seconds added to the interval before the next run (`±U{5..10}` in the daemon).
    pub jitter: Arc<dyn Fn() -> f64 + Send + Sync>,
}

impl std::fmt::Debug for WatcherDeps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WatcherDeps").finish_non_exhaustive()
    }
}

/// The daemon's deps: the shared HTTP client.
pub fn deps(env: Env) -> Result<WatcherDeps, Error> {
    Ok(WatcherDeps {
        http: Arc::new(overlord_core::http::HttpClient::new(&env)?),
        env,
        jitter: Arc::new(jitter),
    })
}

/// A random shift in `[-10, -5] ∪ [5, 10]` seconds (the user: 30 s ± a random shift of 5–10 s).
fn jitter() -> f64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| f64::from(d.subsec_nanos()));
    let a = nanos / 1e9;
    let sign = if a < 0.5 { -1.0 } else { 1.0 };
    sign * (5.0 + (a * 91.0).fract() * 5.0)
}

/// One ticket's run: a skip, a success or a recorded failure. A paused or closed row is a no-op.
pub async fn tick(
    db: Db,
    key: &str,
    slug: &str,
    deps: &WatcherDeps,
    now: f64,
) -> Result<(), Error> {
    let Some(row) = store::row(&db, key, slug)? else {
        return Ok(());
    };
    if row.next_run_ts.is_none() {
        return Ok(());
    }
    let (enabled, interval) = store::settings(&db, key)?;
    let Some(Runnable { session, started }) = runnable(&db, key, slug, enabled)? else {
        return Ok(());
    };
    let run = Tick {
        key,
        slug,
        row: &row,
        interval,
        deps,
        now,
    };
    let session_file = sessions::session_file_of(&db, key, &session)?;
    let skip = |cursor: Option<&str>| {
        run.skip(
            &db,
            ReadTo {
                session: session_file.as_deref(),
                cursor,
            },
        )
    };
    let (lines, cursor) = match read_turns(&run, session_file.as_deref(), started)? {
        Turns::None(cursor) => return skip(cursor),
        Turns::Unchanged(cursor) => return skip(Some(cursor.as_str())),
        Turns::Read(lines, cursor) => (lines, cursor),
    };
    let previous = row
        .state
        .as_deref()
        .and_then(|text| serde_json::from_str::<TicketState>(text).ok());
    let (mut value, model) = match infer(&db, &run, &lines, previous.as_ref()).await {
        Ok(inferred) => inferred,
        Err(err) => return run.fail(&db, &err),
    };
    // Overlord's own facts beat the model's guess; a store that fails to read leaves the model's state as it is.
    let held = match held_by_someone_else(&db, key, slug, &session) {
        Ok(held) => held,
        Err(err) => {
            tracing::warn!("watchers: {key}/{slug}: idleness records unread: {err}");
            Held::default()
        }
    };
    let fact = match waiting_on_one(&db, key, slug, now) {
        Ok(fact) => fact.as_ref().and_then(|on| fact_of(on, held.first_card)),
        Err(err) => {
            tracing::warn!("watchers: {key}/{slug}: waiting fact unread: {err}");
            None
        }
    };
    state::settle(
        &mut value,
        fact.as_ref(),
        held.any || blocked_marked(&lines),
        previous.as_ref(),
    );
    // Overlord's own milestones set the band the number may live in, whatever the model claimed: a ticket with no pull
    // request cannot read 90%, and only a merged or closed one reads 100%.
    if let Ok(stage) = progress::stage(&db, key, slug) {
        value.progress = stage.band().clamp(value.progress);
    }
    store::record_success(
        &db,
        key,
        slug,
        &Success {
            state: &value,
            read: ReadTo {
                session: session_file.as_deref(),
                cursor: Some(&cursor),
            },
            model: &model,
            next: next_run(interval, deps, now),
        },
        now,
    )
}

/// What a runnable row's tick reads of its ticket: the ticket's session, and when the ticket started.
struct Runnable {
    session: String,
    started: f64,
}

/// The ticket's [`Runnable`] when the row's watcher may run now; else none, and the row paused: watchers are off, the
/// ticket is closed, or it has no session.
fn runnable(db: &Db, key: &str, slug: &str, enabled: bool) -> Result<Option<Runnable>, Error> {
    if enabled {
        let ticket = tickets::record_of(db, key, slug)?;
        if ticket.is_open()
            && let Some(session) = &ticket.session
        {
            return Ok(Some(Runnable {
                session: session.clone(),
                started: ticket.started(),
            }));
        }
    }
    store::pause(db, key, slug)?;
    Ok(None)
}

/// One tick's row and settings, what its skip and its failure record against. It holds no `Db`: a tick's future
/// owns its db across the model call, and a borrow of it there would need `Db: Sync`.
struct Tick<'a> {
    key: &'a str,
    slug: &'a str,
    row: &'a WatcherRow,
    interval: i64,
    deps: &'a WatcherDeps,
    now: f64,
}

impl Tick<'_> {
    /// A run with nothing to summarise: the cursor advances (when there is one) and the next run is scheduled. What
    /// `read` leaves out keeps the row's own.
    fn skip(&self, db: &Db, read: ReadTo<'_>) -> Result<(), Error> {
        let next = next_run(self.interval, self.deps, self.now);
        store::record_skip(
            db,
            self.key,
            self.slug,
            ReadTo {
                session: read.session.or(self.row.session_file.as_deref()),
                cursor: read.cursor.or(self.row.cursor.as_deref()),
            },
            next,
            self.now,
        )
    }

    /// Keep a failure, back off, and log once per three consecutive ones.
    fn fail(&self, db: &Db, err: &Error) -> Result<(), Error> {
        let (key, slug) = (self.key, self.slug);
        let message = slice_utf16(err.message(), ERROR_MAX);
        let failures = store::record_failure(db, key, slug, message, self.interval, self.now)?;
        if failures % 3 == 0 {
            tracing::info!("watchers: {key}/{slug}: {message} (failure {failures})");
        }
        Ok(())
    }
}

/// What the session holds for this ticket since the stored cursor.
enum Turns<'a> {
    /// No file to read (no session file recorded, or none written yet): the cursor to keep, if any.
    None(Option<&'a str>),
    /// The file was read, with no turn of this ticket in it: the cursor past what was read.
    Unchanged(String),
    /// The ticket's new lines, and the cursor past them.
    Read(Vec<String>, String),
}

/// Read `session_file` from the row's cursor, keeping the lines of the turns since the ticket `started`.
fn read_turns<'a>(
    run: &Tick<'a>,
    session_file: Option<&str>,
    started: f64,
) -> Result<Turns<'a>, Error> {
    let row = run.row;
    let Some(path) = session_file.map(Path::new) else {
        return Ok(Turns::None(None));
    };
    // A changed session is a new file: the stored cursor means nothing there, and a skip must not carry it on.
    let resumed = row.session_file.as_deref() == session_file;
    let cursor = if resumed {
        row.cursor
            .as_deref()
            .and_then(|text| serde_json::from_str::<Cursor>(text).ok())
    } else {
        None
    };
    let Some(read) = read_session(path, cursor.as_ref()) else {
        // No file (a session that has not written a turn yet): a skip, never a failure.
        return Ok(Turns::None(if resumed {
            row.cursor.as_deref()
        } else {
            None
        }));
    };
    if let Some(why) = read.reset.as_deref() {
        tracing::info!(
            "watchers: {}/{}: session cursor reset ({why}); reading from its tail",
            run.key,
            run.slug
        );
    }
    let blobs = blob_dir(path);
    // A reused session's file (or the one still recorded for it) holds its earlier tickets' turns: none of them is this
    // ticket's.
    let mut lines = Vec::new();
    for entry in read
        .entries
        .iter()
        .filter(|e| entry_ts(&e.entry).is_some_and(|ts| ts >= started))
    {
        push_lines(&mut lines, entry, &blobs);
    }
    let next_cursor = serde_json::to_string(&read.next)
        .map_err(|err| Error::internal(format!("the watcher cursor does not serialize: {err}")))?;
    Ok(if lines.is_empty() {
        Turns::Unchanged(next_cursor)
    } else {
        Turns::Read(lines, next_cursor)
    })
}

/// The model's reading of `lines`: the rendered prompt, the workspace's model, one structured call and its answer
/// validated against `previous`; with the model it came from. Any step's error is the run's failure. The db is read
/// before the future starts, so the future holds no borrow of it across the call.
fn infer<'a>(
    db: &Db,
    run: &'a Tick<'a>,
    lines: &[String],
    previous: Option<&'a TicketState>,
) -> impl Future<Output = Result<(TicketState, String), Error>> + 'a {
    let asked = (|| -> Result<_, Error> {
        let prompt = prompt(db, run.row, &window(lines), run.now)?;
        let model = store::model(db, run.key)?;
        let target = call::target(&model)?;
        let schema = state::wire_schema()?;
        Ok((prompt, model, target, schema))
    })();
    async move {
        let (prompt, model, target, schema) = asked?;
        let value = call::call(
            &target,
            &prompt,
            &schema,
            &run.deps.http,
            &run.deps.env,
            MODEL_TIMEOUT,
        )
        .await?;
        let state = state::parse(run.slug, value, previous, run.now)?;
        Ok((state, model))
    }
}

/// What the ticket's idleness records say of who moves it (docs/specs/2026-12-17-agent-idleness.md).
#[derive(Debug, Default, Clone, Copy)]
struct Held {
    /// Only someone else moves it: its session's open ask to the user, an open link to another ticket
    /// (`subject_depend`), or an open `parked` card another session or the user owns.
    any: bool,
    /// Its oldest open card, the one its Blockers fact names, is such a `parked` card.
    first_card: bool,
}

fn held_by_someone_else(db: &Db, key: &str, slug: &str, session: &str) -> Result<Held, Error> {
    let cards = blockers::open_of(db, key, slug)?;
    let others =
        |c: &&BlockerRow| c.kind == BlockerKind::Parked && c.owner.as_deref() != Some(session);
    let first_card = cards.first().as_ref().is_some_and(others);
    let any = first_card
        || cards.iter().any(|c| others(&c))
        || !task_deps::open_of(db, key, slug)?.is_empty()
        || !pending_asks(db, &[session.to_owned()])?.is_empty();
    Ok(Held { any, first_card })
}

/// The state a waiting fact sets (`state::Fact`). Strong: the session stopped for it (queued behind its head, a dependency or
/// Blockers card, the user's ask, `merge.auto-merge` keeping a ready slot, a ready merge slot waiting for its call). Weak: it only names a wait the model
/// saw (checks running). None where the session works on (a failing check, a called or expired
/// slot, an attached slot whose gate runs, review changes) or nothing explains it. A wait on the user is `blocked`, and so
/// are a link to another ticket and a `parked` card someone else owns (`parked`: the fact's card is one); a wait on the
/// session's own work or an outside event is `waiting`.
fn fact_of(on: &WaitingOn, parked: bool) -> Option<state::Fact> {
    let (status, strong) = match on.kind {
        WaitingKind::Blocker if parked => (state::BLOCKED, true),
        WaitingKind::Queued
        | WaitingKind::Blocker
        | WaitingKind::ReviewWaiting
        | WaitingKind::InReview
        | WaitingKind::BaseBusy
        | WaitingKind::MergeCall => (state::WAITING, true),
        WaitingKind::Ask | WaitingKind::MergeAwaitsUser | WaitingKind::Dep => {
            (state::BLOCKED, true)
        }
        WaitingKind::CiRunning => (state::WAITING, false),
        WaitingKind::Unassigned
        | WaitingKind::SessionGone
        | WaitingKind::Starting
        | WaitingKind::CiFailing
        | WaitingKind::MergeCalled
        | WaitingKind::MergeExpired
        | WaitingKind::MergePreparing
        | WaitingKind::ReviewChanges
        | WaitingKind::Unknown => return None,
    };
    Some(state::Fact {
        status,
        object: on.object.clone(),
        strong,
    })
}

/// Whether the turns show a real block (the records' is [`held_by_someone_else`]): the session's own `BLOCKED:` or
/// `QUESTION:` (older briefs' markers for a message the main session must act on), or a merge refused for want of a
/// called slot. A prompt or message the session received never counts: the
/// markers are read only from its own text, tool calls and their results.
fn blocked_marked(lines: &[String]) -> bool {
    lines.iter().any(|line| {
        let mut parts = line.splitn(3, ' ');
        let (_, role, text) = (parts.next(), parts.next(), parts.next().unwrap_or_default());
        match role {
            Some("assistant" | "tool") => text.contains("BLOCKED:") || text.contains("QUESTION:"),
            Some("result") => text.contains("merge slot") && text.to_lowercase().contains("refus"),
            _ => false,
        }
    })
}

/// The lines one session entry contributes: user and assistant text, a tool's line, a result (thinking, asks, cards
/// and notices are dropped), each cut to its kind's limit.
pub(crate) fn push_lines(lines: &mut Vec<String>, entry: &ReadEntry, blobs: &Path) {
    for item in entries_of(entry, blobs, false) {
        let max = match item.role {
            Role::User | Role::Assistant | Role::Irc => USER_MAX,
            Role::Tool => TOOL_MAX,
            Role::Result => RESULT_MAX,
            Role::Thinking | Role::Ask | Role::Card | Role::Notice => continue,
        };
        let text = item.text.trim();
        if text.is_empty() {
            continue;
        }
        lines.push(format!(
            "{} {} {}",
            entry.line,
            item.role.as_str(),
            slice_utf16(text, max)
        ));
    }
}

/// The newest lines that fit [`TURNS_WINDOW`], oldest first, with a marker naming how many older ones were left out.
pub(crate) fn window(lines: &[String]) -> String {
    let mut kept: Vec<&str> = Vec::new();
    let mut used = 0;
    for line in lines.iter().rev() {
        let size = line.chars().count() + 1;
        if used + size > TURNS_WINDOW {
            break;
        }
        used += size;
        kept.push(line);
    }
    let omitted = lines.len() - kept.len();
    let mut out = String::new();
    if omitted > 0 {
        let _ = writeln!(out, "[… {omitted} earlier entries omitted]");
    }
    for line in kept.into_iter().rev() {
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// The rendered prompt: the stored state (or `{}`), the turns and now.
pub(crate) fn prompt(db: &Db, row: &WatcherRow, turns: &str, now: f64) -> Result<String, Error> {
    let template = prompts::effective(db, PROMPT)?;
    let mut values = Values::new();
    values.insert(
        "PREVIOUS".to_owned(),
        TemplateValue::Text(row.state.clone().unwrap_or_else(|| json!({}).to_string())),
    );
    values.insert("TURNS".to_owned(), TemplateValue::Text(turns.to_owned()));
    values.insert(
        "NOW".to_owned(),
        TemplateValue::Text(iso(Some(now)).unwrap_or_else(|| now.to_string())),
    );
    overlord_core::template::render(&template, &values, "the Watcher state prompt")
}

/// The prompt's three blocks, filled into `template` (the `watcher-state` prompt's text as shipped or as edited):
/// `PREVIOUS`, `TURNS` and `NOW`. The eval replays a fixture with any candidate template through this, so its context is
/// byte for byte the watcher's.
pub(crate) fn prompt_text(template: &str, previous: &str, turns: &str, now: f64) -> Option<String> {
    let mut values = Values::new();
    values.insert(
        "PREVIOUS".to_owned(),
        TemplateValue::Text(previous.to_owned()),
    );
    values.insert("TURNS".to_owned(), TemplateValue::Text(turns.to_owned()));
    values.insert(
        "NOW".to_owned(),
        TemplateValue::Text(iso(Some(now)).unwrap_or_else(|| now.to_string())),
    );
    overlord_core::template::render(template, &values, "the Watcher state prompt").ok()
}

/// The instant of the next run: the interval plus the jitter, never less than a second ahead.
fn next_run(interval: i64, deps: &WatcherDeps, now: f64) -> f64 {
    let interval = f64::from(i32::try_from(interval).unwrap_or(i32::MAX));
    (now + interval + (deps.jitter)()).max(now + 1.0)
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::cast_precision_loss,
        clippy::as_conversions
    )]
    use super::*;

    #[test]
    fn the_jitter_stays_inside_the_five_to_ten_second_shift() {
        for _ in 0..200 {
            let shift = jitter();
            let magnitude = shift.abs();
            assert!(
                (5.0..=10.0).contains(&magnitude),
                "shift {shift} outside ±[5,10]"
            );
        }
    }

    #[test]
    fn the_next_run_never_lands_in_the_past() {
        let deps = WatcherDeps {
            http: Arc::new(overlord_core::http::HttpClient::new(&Env::empty()).unwrap()),
            env: Env::empty(),
            jitter: Arc::new(|| -120.0),
        };
        assert!(next_run(30, &deps, 1_000.0) >= 1_001.0);
    }
}
