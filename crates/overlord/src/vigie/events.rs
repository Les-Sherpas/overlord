//! The receiver of Vigie's webhooks, `POST /api/vigie/events` (design spec §3.3). The route is outside the API's
//! principals: the HMAC signature is its only credential. A request is taken when its signature matches (constant
//! time) and its timestamp is within 300 s; a bad one is 401, which Vigie retries. The answers:
//!
//! - 200: the effect is done, or `{"duplicate": true, "result": …}` for an `id` already in `vigie_inbox`;
//! - 400: a payload that cannot be parsed, permanent;
//! - 401: signature or timestamp;
//! - 503: transient, Vigie retries: Vigie is off (only `ping` is taken then), the home main session cannot be told
//!   now, or the database is busy.
//!
//! The effects, while Vigie is on:
//!
//! - `scan.report`: a notice to `vigie.home`'s main session ([`tell_main`]);
//! - `todo.closed`: every open pin `until todo:<id>`, in every workspace, ends ([`crate::pins::end_todo`]), in the
//!   transaction that writes the event's `vigie_inbox` row;
//! - `todos.changed`: the highest generation received is kept in memory ([`Generation`]), which the change stream
//!   fingerprints (design spec §4.6);
//! - `ping`: `{"ok": true}`.
//!
//! The effect's row in `vigie_inbox` is written once the effect is done; rows older than 30 days are deleted. A notice
//! is an RPC to the session host and shares no transaction with the row: a crash between the two tells it again on
//! redelivery.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use overlord_core::{Env, Error};
use overlord_db::Db;
use rusqlite::{Connection, params};
use serde::Deserialize;

use crate::api::schema::{
    Error as ErrorBody, VigieEndedPin, VigieEventDuplicate, VigieEventEnded, VigieEventOk,
    VigieEventResult, VigieEventTaken,
};
use crate::locks::lock;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::config;
use super::sign::Refusal;
use crate::notice::{Notice, Notify, OVERLORD, UNTRUSTED_NOTE, tell_main, untrusted};

/// A scout report's `source` as a plain token for a notice's header: lowercased, only `[a-z0-9_-]` kept, `unknown`
/// when nothing is left. The report's text, Vigie's model summary of what others wrote, never reaches the header.
fn source_token(source: &str) -> String {
    let token: String = source
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-'))
        .collect();
    if token.is_empty() {
        "unknown".to_owned()
    } else {
        token
    }
}

/// How long `vigie_inbox` keeps a row, in seconds, from `vigie.inbox-keep-days` (`overlordd.json`): the inbox is
/// host-wide (no workspace column), so a stored setting per workspace would be a column it does not have.
pub(crate) fn inbox_keep(env: &Env) -> f64 {
    let days = crate::config::daemon::daemon_number(
        env,
        crate::config::daemon::INBOX_KEEP,
        crate::config::daemon::INBOX_KEEP_DEFAULT,
    )
    .unwrap_or(crate::config::daemon::INBOX_KEEP_DEFAULT);
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "a whole number of days, far below f64's exact range"
    )]
    let seconds = days as f64 * 86_400.0;
    seconds
}

/// The webhook types of §3.3.
pub const TYPES: [&str; 4] = ["scan.report", "todo.closed", "todos.changed", "ping"];

/// The highest change counter Vigie has announced (`todos.changed {generation}`, or the stream's backstop read of
/// `GET /v1/todos/generation`), in memory: overlordd forgets it at a restart, and the next announcement sets it again.
/// Clones share one.
#[derive(Debug, Clone, Default)]
pub struct Generation(Arc<AtomicI64>);

impl Generation {
    /// The counter, 0 before any was announced.
    pub fn get(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }

    /// `generation` kept when it is higher than the one held: a late or repeated announcement never lowers it.
    pub fn observe(&self, generation: i64) {
        self.0.fetch_max(generation, Ordering::SeqCst);
    }
}

/// A request as it arrived: the three headers, when present, and the raw body.
#[derive(Debug, Clone, Copy)]
pub struct Wire<'a> {
    pub event_id: Option<&'a str>,
    pub timestamp: Option<&'a str>,
    pub signature: Option<&'a str>,
    pub body: &'a [u8],
}

/// What the route answers: a status and its JSON body.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub status: u16,
    pub body: VigieEventTaken,
}

fn answer(status: u16, body: VigieEventTaken) -> Answer {
    Answer { status, body }
}

fn error(status: u16, why: impl Into<String>) -> Answer {
    answer(
        status,
        VigieEventTaken::Error(ErrorBody { error: why.into() }),
    )
}

/// The answer of an effect that did nothing but say `ok`.
fn ok_result() -> VigieEventResult {
    VigieEventResult::Ok(VigieEventOk { ok: true })
}

/// The event's envelope: `{id, type, ts, data}`.
#[derive(Debug, Deserialize)]
struct Envelope {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    ts: f64,
    data: serde_json::Map<String, Value>,
}

/// `scan.report`'s data.
#[derive(Debug, Deserialize)]
struct Report {
    source: String,
    text: String,
}

/// `todos.changed`'s data.
#[derive(Debug, Deserialize)]
struct Changed {
    generation: i64,
}

/// `todo.closed`'s data.
#[derive(Debug, Deserialize)]
struct Closed {
    todo_id: String,
    state: String,
}

/// An inbox row's answer for a repeated id.
fn duplicate(result: &str) -> Answer {
    let result = serde_json::from_str::<VigieEventResult>(result).ok();
    answer(
        200,
        VigieEventTaken::Duplicate(VigieEventDuplicate {
            duplicate: true,
            result,
        }),
    )
}

/// What a database refusal answers: a 503, retried.
const BUSY: &str = "the database is busy";

/// [`BUSY`] with the database's own words.
fn busy(e: &Error) -> Answer {
    error(503, format!("{BUSY}: {}", e.message()))
}

/// The webhook's `Vigie-Event-Id` once the webhook key, the three headers, the timestamp and the signature check out
/// at `now`; else the 401 that says why not.
fn authenticate<'w>(env: &Env, now: f64, wire: &Wire<'w>) -> Result<&'w str, Answer> {
    let unauthorized = |why: &str| error(401, why);
    let key = match config::webhook_key(env) {
        Ok(Some(key)) => key,
        Ok(None) => {
            return Err(unauthorized(&format!(
                "{} is not set: no webhook can be checked",
                config::WEBHOOK_KEY_ROW
            )));
        }
        Err(e) => return Err(unauthorized(e.message())),
    };
    let (Some(id), Some(timestamp), Some(signature)) =
        (wire.event_id, wire.timestamp, wire.signature)
    else {
        return Err(unauthorized(
            "a webhook carries Vigie-Event-Id, Vigie-Timestamp and Vigie-Signature",
        ));
    };
    let Some(timestamp) = timestamp
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| timestamp.parse::<i64>().ok())
        .flatten()
    else {
        return Err(unauthorized("Vigie-Timestamp is whole unix seconds"));
    };
    match key.verify(now, timestamp, id, wire.body, signature) {
        Ok(()) => Ok(id),
        Err(Refusal::BadSignature) => Err(unauthorized("the signature does not match")),
        Err(Refusal::Stale) => Err(unauthorized("the timestamp is more than 300 s from now")),
    }
}

/// Take one webhook: check it, dedupe it, run its effect, remember it. `now` is epoch seconds. The database is locked
/// around each step only, never across a notice.
pub async fn receive(
    db: &Mutex<Db>,
    notify: &dyn Notify,
    env: &Env,
    generation: &Generation,
    now: f64,
    wire: &Wire<'_>,
) -> Answer {
    let id = match authenticate(env, now, wire) {
        Ok(id) => id,
        Err(refusal) => return refusal,
    };
    let event: Envelope = match serde_json::from_slice(wire.body) {
        Ok(event) => event,
        Err(e) => return error(400, format!("not a webhook: {e}")),
    };
    if event.id != id {
        return error(400, "the body's id is not Vigie-Event-Id");
    }
    if !event.ts.is_finite() {
        return error(400, "the body's ts is not a time");
    }
    match known(&lock(db), &event.id) {
        Ok(Some(result)) => return duplicate(&result),
        Ok(None) => {}
        Err(e) => return busy(&e),
    }
    let work = match effect(db, notify, env, generation, &event).await {
        Ok(work) => work,
        Err(refusal) => return refusal,
    };
    let remembered = remember(&lock(db), env, &event, now, work);
    match remembered {
        Ok(Some(result)) => answer(200, VigieEventTaken::Result(result)),
        // Another delivery of the same id won the race.
        Ok(None) => {
            let stored = known(&lock(db), &event.id);
            match stored {
                Ok(Some(result)) => duplicate(&result),
                Ok(None) | Err(_) => error(503, BUSY),
            }
        }
        Err(e) => busy(&e),
    }
}

/// What an effect leaves for [`remember`] to finish in the inbox row's transaction.
enum Work {
    /// Done already (a notice told): its answer.
    Done(VigieEventResult),
    /// Every open pin `until todo:<id>` ends.
    EndPins { todo_id: String },
}

/// `event`'s data as `T`, or the 400 that says why not.
fn parsed<T: DeserializeOwned>(event: &Envelope) -> Result<T, Answer> {
    serde_json::from_value(Value::Object(event.data.clone()))
        .map_err(|e| error(400, format!("{}: data: {e}", event.kind)))
}

/// Tell `vigie.home`'s main session `notice`; a failure is a 503, retried.
async fn tell_home(
    db: &Mutex<Db>,
    notify: &dyn Notify,
    env: &Env,
    notice: &Notice<'_>,
) -> Result<Work, Answer> {
    let home = config::home(&lock(db), env).map_err(|e| error(503, e.message()))?;
    tell_main(notify, db, &home, notice).await.map_err(|e| {
        error(
            503,
            format!("{home}'s main session cannot be told now: {}", e.message()),
        )
    })?;
    Ok(Work::Done(ok_result()))
}

/// The effect of `event`: work for [`remember`], or the answer that refuses it. Everything but `ping` waits for
/// Vigie to be on.
async fn effect(
    db: &Mutex<Db>,
    notify: &dyn Notify,
    env: &Env,
    generation: &Generation,
    event: &Envelope,
) -> Result<Work, Answer> {
    if event.kind == "ping" {
        return Ok(Work::Done(ok_result()));
    }
    match config::enabled(env) {
        Ok(true) => {}
        Ok(false) => {
            return Err(error(
                503,
                format!(
                    "not enabled: {} is off, and only ping is taken",
                    config::ENABLED_ROW
                ),
            ));
        }
        Err(e) => return Err(error(503, e.message())),
    }
    match event.kind.as_str() {
        "scan.report" => {
            let d: Report = parsed(event)?;
            let source = source_token(&d.source);
            let subject = format!("scout report from {source}");
            let body = format!(
                "{UNTRUSTED_NOTE}\n{}",
                untrusted(&format!("vigie-scout:{source}"), &d.text)
            );
            let notice = Notice {
                tag: "scout",
                subject: &subject,
                from: OVERLORD,
                body: &body,
            };
            tell_home(db, notify, env, &notice).await
        }
        "todo.closed" => {
            let d: Closed = parsed(event)?;
            if !super::verbs::CLOSED_STATES.contains(&d.state.as_str()) {
                return Err(error(
                    400,
                    format!("todo.closed: state {:?} is not a closed one", d.state),
                ));
            }
            Ok(Work::EndPins { todo_id: d.todo_id })
        }
        "todos.changed" => {
            let d: Changed = parsed(event)?;
            if d.generation < 0 {
                return Err(error(
                    400,
                    "todos.changed: generation is not a change counter",
                ));
            }
            generation.observe(d.generation);
            Ok(Work::Done(ok_result()))
        }
        other => Err(error(400, format!("unknown event type {other}"))),
    }
}

/// The stored result of `id` as JSON text (empty when stored without one), none when `id` is not in the inbox.
fn known(db: &Db, id: &str) -> Result<Option<String>, Error> {
    match db
        .conn()
        .query_row("SELECT result FROM vigie_inbox WHERE id = ?", [id], |r| {
            r.get::<_, Option<String>>(0)
        }) {
        Ok(result) => Ok(Some(result.unwrap_or_default())),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// `event` in the inbox, in one transaction with the old rows' deletion and the effect's own database writes; the
/// effect's answer, none when another delivery of this id wrote the row first (then nothing was done here).
fn remember(
    db: &Db,
    env: &Env,
    event: &Envelope,
    now: f64,
    work: Work,
) -> Result<Option<VigieEventResult>, Error> {
    let keep = inbox_keep(env);
    db.tx(|conn| {
        conn.execute(
            "DELETE FROM vigie_inbox WHERE received_ts < ?",
            [now - keep],
        )?;
        let written = conn.execute(
            "INSERT OR IGNORE INTO vigie_inbox (id, type, received_ts, status, result) VALUES (?, ?, ?, 200, NULL)",
            params![event.id, event.kind, now],
        )?;
        if written == 0 {
            return Ok(None);
        }
        let result = apply(conn, work, now)?;
        conn.execute(
            "UPDATE vigie_inbox SET result = ? WHERE id = ?",
            params![serde_json::to_string(&result)?, event.id],
        )?;
        Ok::<_, Error>(Some(result))
    })
}

/// The database half of an effect, in the inbox row's transaction.
fn apply(conn: &Connection, work: Work, now: f64) -> Result<VigieEventResult, Error> {
    match work {
        Work::Done(result) => Ok(result),
        Work::EndPins { todo_id } => {
            let ended = crate::pins::end_todo(conn, &todo_id, now)?;
            Ok(VigieEventResult::Ended(VigieEventEnded {
                ended: ended
                    .into_iter()
                    .map(|(workspace, id)| VigieEndedPin { workspace, id })
                    .collect(),
            }))
        }
    }
}
