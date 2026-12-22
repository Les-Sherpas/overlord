//! The events overlordd sends to Vigie (design spec §3.4): rows of `vigie_outbox`, written in the transaction of the
//! change that causes one, sent by [`OutboxLoop`] as signed `POST {vigie.url}/v1/events`. A failed send retries after
//! 1 s, doubling to 5 min, without end; a 2xx marks the row delivered; a 4xx but 401, 408 and 429 is permanent: the row
//! stays undelivered with its `last_error`, counted as stuck, never sent again until [`retry`] and never dropped.
//! One sender, the oldest `next_ts` first; nothing relies on the order.

use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use overlord_core::{Clock, Env, Error};
use overlord_db::Db;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

use super::client::{Caller, Request, Timeout, Vigie};
use super::config;
use super::sign::{EVENT_ID_HEADER, SIGNATURE_HEADER, TIMESTAMP_HEADER, WebhookKey};
use crate::daemon::{Loop, Stop};
use crate::digest::random_bytes;
use crate::locks::lock;

/// The wait after a first failed send, in seconds; each failure doubles it.
pub const FIRST_DELAY: f64 = 1.0;
/// The longest wait between two sends of one event, in seconds.
pub const MAX_DELAY: f64 = 300.0;
/// How many due events one query takes.
const BATCH: usize = 20;
/// The most of an answer's body a `last_error` quotes.
const QUOTE_MAX: usize = 300;

/// What a 4xx other than 401/408/429 leaves in `last_status`: the row is not due again.
const PERMANENT: &str = "(last_status IS NOT NULL AND last_status BETWEEN 400 AND 499 AND last_status NOT IN (401, 408, 429))";

const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// A ULID of `now` (epoch seconds) and 10 random bytes: 26 Crockford base32 characters, sortable by time.
pub fn ulid(now: f64, random: &[u8; 10]) -> String {
    #[allow(
        clippy::as_conversions,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a millisecond count of a present-day clock fits 48 bits"
    )]
    let ms = (now.max(0.0) * 1000.0) as u128 & ((1 << 48) - 1);
    let tail = random
        .iter()
        .fold(0_u128, |acc, b| (acc << 8) | u128::from(*b));
    let value = (ms << 80) | tail;
    (0..26)
        .rev()
        .map(|i| {
            let digit = usize::try_from((value >> (5 * i)) & 31).unwrap_or_default();
            char::from(CROCKFORD.get(digit).copied().unwrap_or(b'0'))
        })
        .collect()
}

/// A new event id.
pub fn new_id(now: f64) -> Result<String, Error> {
    let bytes = random_bytes(10)?;
    let mut random = [0_u8; 10];
    random.copy_from_slice(&bytes);
    Ok(ulid(now, &random))
}

/// Queue event `kind` with `data` in `conn`'s transaction, due at once; the new row's id. A `coalesce_key` replaces the
/// undelivered rows that carry it.
pub fn enqueue(
    conn: &Connection,
    now: f64,
    kind: &str,
    data: &Value,
    coalesce_key: Option<&str>,
) -> Result<String, Error> {
    let id = new_id(now)?;
    if let Some(key) = coalesce_key {
        conn.execute(
            "DELETE FROM vigie_outbox WHERE coalesce_key = ? AND delivered_ts IS NULL",
            [key],
        )?;
    }
    conn.execute(
        "INSERT INTO vigie_outbox (id, type, payload, coalesce_key, created_ts, next_ts) VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
        params![id, kind, data.to_string(), coalesce_key, now],
    )?;
    Ok(id)
}

/// `ticket.opened`: `dispatch --todo` opened ticket `slug` in `workspace` on `todo_ids` (resolved ids). Queued in
/// `conn`'s transaction while Vigie is on. The row's id, none while it is off.
pub fn ticket_opened(
    conn: &Connection,
    env: &Env,
    now: f64,
    workspace: &str,
    slug: &str,
    todo_ids: &[String],
) -> Result<Option<String>, Error> {
    if !config::enabled(env)? {
        return Ok(None);
    }
    let data = json!({"workspace": workspace, "slug": slug, "todo_ids": todo_ids});
    enqueue(conn, now, "ticket.opened", &data, None).map(Some)
}

/// Queue `ticket.closed` in `conn`'s transaction. With no recorded closure time, use `now` for a new event.
/// An undelivered close keeps its ID and retry state unless the ticket's record shows a distinct close.
/// Returns the new row's ID, or `None` if the existing row was kept or Vigie is off.
pub fn ticket_closed(
    conn: &Connection,
    env: &Env,
    now: f64,
    workspace: &str,
    slug: &str,
    recorded_closed_ts: Option<f64>,
) -> Result<Option<String>, Error> {
    if !config::enabled(env)? {
        return Ok(None);
    }
    let key = format!("ticket.closed:{workspace}:{slug}");
    let already_queued: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM vigie_outbox WHERE coalesce_key = ?1 AND delivered_ts IS NULL
          AND (?2 IS NULL OR json_extract(payload, '$.closed_ts') = ?2))",
        params![key, recorded_closed_ts],
        |r| r.get(0),
    )?;
    if already_queued {
        return Ok(None);
    }
    let closed_ts = recorded_closed_ts.unwrap_or(now);
    let data = json!({"workspace": workspace, "slug": slug, "closed_ts": closed_ts});
    enqueue(conn, now, "ticket.closed", &data, Some(&key)).map(Some)
}

/// `scouts.paused {reason, paused}`: queued whether Vigie is on or not, so it holds the state when it is turned on. One undelivered row per reason: each carries the state
/// it announces, so the newest replaces the one Vigie has not taken.
pub fn scouts_paused(
    conn: &Connection,
    now: f64,
    reason: &str,
    paused: bool,
) -> Result<String, Error> {
    let data = json!({"reason": reason, "paused": paused});
    let key = format!("scouts.paused:{reason}");
    enqueue(conn, now, "scouts.paused", &data, Some(&key))
}

/// [`scouts_paused`] for a change in workspace `key`: queued only when `key` is the home workspace `home`
/// ([`super::config::home`]), the one whose section and stop govern Vigie's scouts (§4.2). Whether it was queued.
pub fn home_paused(
    conn: &Connection,
    home: &str,
    key: &str,
    now: f64,
    reason: &str,
    paused: bool,
) -> Result<bool, Error> {
    if home != key {
        return Ok(false);
    }
    scouts_paused(conn, now, reason, paused)?;
    Ok(true)
}

/// One event due to be sent.
#[derive(Debug, Clone, PartialEq)]
pub struct Due {
    pub id: String,
    pub kind: String,
    /// The event's `data`, as JSON text.
    pub payload: String,
    pub created_ts: f64,
    pub attempts: i64,
}

/// Up to [`BATCH`] undelivered events due at `now` and not permanently refused, the oldest `next_ts` first.
pub fn due(conn: &Connection, now: f64) -> Result<Vec<Due>, Error> {
    let mut statement = conn.prepare(&format!(
        "SELECT id, type, payload, created_ts, attempts FROM vigie_outbox
          WHERE delivered_ts IS NULL AND next_ts <= ?1 AND NOT ({PERMANENT})
          ORDER BY next_ts, created_ts, id LIMIT {BATCH}"
    ))?;
    let rows = statement.query_map([now], |r| {
        Ok(Due {
            id: r.get(0)?,
            kind: r.get(1)?,
            payload: r.get(2)?,
            created_ts: r.get(3)?,
            attempts: r.get(4)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// How one send ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Delivered {
        status: u16,
    },
    /// To send again after the backoff: `status` none when Vigie did not answer.
    Retry {
        status: Option<u16>,
        error: String,
    },
    /// Refused for good: stuck until [`retry`].
    Permanent {
        status: u16,
        error: String,
    },
}

/// What Vigie's answer (or its silence) means for the event.
pub fn classify(sent: Result<super::client::Answer, Error>) -> Outcome {
    let quote = |status: u16, body: &str| {
        let body: String = body.trim().chars().take(QUOTE_MAX).collect();
        if body.is_empty() {
            format!("HTTP {status}")
        } else {
            format!("HTTP {status}: {body}")
        }
    };
    match sent {
        Ok(answer) if (200..300).contains(&answer.status) => Outcome::Delivered {
            status: answer.status,
        },
        Ok(answer)
            if (400..500).contains(&answer.status) && ![401, 408, 429].contains(&answer.status) =>
        {
            Outcome::Permanent {
                status: answer.status,
                error: quote(answer.status, &answer.body),
            }
        }
        Ok(answer) => Outcome::Retry {
            status: Some(answer.status),
            error: quote(answer.status, &answer.body),
        },
        Err(e) => Outcome::Retry {
            status: None,
            error: e.message().to_owned(),
        },
    }
}

/// The wait before send number `attempts + 1`, in seconds: 1, 2, 4 … up to [`MAX_DELAY`].
pub fn backoff(attempts: i64) -> f64 {
    let doublings = u32::try_from((attempts - 1).clamp(0, 16)).unwrap_or(16);
    (FIRST_DELAY * f64::from(1_u32 << doublings)).min(MAX_DELAY)
}

/// Record how the send of `event` ended, at `now`.
pub fn record(conn: &Connection, event: &Due, now: f64, outcome: &Outcome) -> Result<(), Error> {
    let attempts = event.attempts + 1;
    match outcome {
        Outcome::Delivered { status } => conn.execute(
            "UPDATE vigie_outbox SET attempts=?2, delivered_ts=?3, last_status=?4, last_error=NULL WHERE id=?1",
            params![event.id, attempts, now, status],
        )?,
        Outcome::Retry { status, error } => conn.execute(
            "UPDATE vigie_outbox SET attempts=?2, next_ts=?3, last_status=?4, last_error=?5 WHERE id=?1",
            params![event.id, attempts, now + backoff(attempts), status, error],
        )?,
        Outcome::Permanent { status, error } => conn.execute(
            "UPDATE vigie_outbox SET attempts=?2, last_status=?3, last_error=?4 WHERE id=?1",
            params![event.id, attempts, status, error],
        )?,
    };
    Ok(())
}

/// A permanently refused event made due again (Vigie fixed): its attempts and its last failure forgotten. Whether `id`
/// named a stuck event.
pub fn retry(conn: &Connection, id: &str, now: f64) -> Result<bool, Error> {
    let changed = conn.execute(
        &format!(
            "UPDATE vigie_outbox SET attempts=0, next_ts=?2, last_status=NULL, last_error=NULL
              WHERE id=?1 AND delivered_ts IS NULL AND {PERMANENT}"
        ),
        params![id, now],
    )?;
    Ok(changed > 0)
}

/// What the outbox holds that Vigie has not taken.
#[derive(Debug, Clone, PartialEq)]
pub struct Stats {
    /// Undelivered events, stuck ones included.
    pub pending: i64,
    /// Those refused for good.
    pub stuck: i64,
    /// When the oldest undelivered one was queued.
    pub oldest_ts: Option<f64>,
}

pub fn stats(conn: &Connection) -> Result<Stats, Error> {
    Ok(conn.query_row(
        &format!(
            "SELECT count(*), coalesce(sum({PERMANENT}), 0), min(created_ts) FROM vigie_outbox WHERE delivered_ts IS NULL"
        ),
        [],
        |r| {
            Ok(Stats {
                pending: r.get(0)?,
                stuck: r.get(1)?,
                oldest_ts: r.get(2)?,
            })
        },
    )?)
}

/// The values of the three signature headers: id, timestamp, signature.
pub type SignedHeaders = [(&'static str, String); 3];

/// The signed request that carries `event` at `now`: the body, and the headers' values (id, timestamp, signature).
/// The timestamp is the send's, so an event retried for a day is never stale; the body is the event's.
pub fn signed(key: &WebhookKey, event: &Due, now: f64) -> Result<(String, SignedHeaders), Error> {
    let data: Value = serde_json::from_str(&event.payload).map_err(Error::internal)?;
    let body = json!({"id": event.id, "type": event.kind, "ts": event.created_ts, "data": data})
        .to_string();
    #[allow(
        clippy::as_conversions,
        clippy::cast_possible_truncation,
        reason = "whole seconds of a present-day clock"
    )]
    let timestamp = now.floor() as i64;
    let signature = key.sign(timestamp, &event.id, body.as_bytes());
    Ok((
        body,
        [
            (EVENT_ID_HEADER, event.id.clone()),
            (TIMESTAMP_HEADER, timestamp.to_string()),
            (SIGNATURE_HEADER, signature),
        ],
    ))
}

/// How an [`OutboxLoop`] sends: the real client, or a test's.
async fn send(vigie: &Vigie, key: &WebhookKey, event: &Due, now: f64) -> Outcome {
    let sent = async {
        let (body, headers) = signed(key, event, now)?;
        let headers: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let request = Request {
            method: "POST",
            path: "/events",
            query: &[],
            body: Some(body),
            bytes: None,
            caller: Some(&Caller::Service),
            timeout: Timeout::Mutation,
            headers: &headers,
        };
        vigie.send(&request).await
    }
    .await;
    classify(sent)
}

/// The daemon's sender: every second, the due events one after another, each recorded as it ends.
pub struct OutboxLoop {
    db: Arc<Mutex<Db>>,
    env: overlord_core::Env,
    clock: Arc<dyn Clock>,
    cap: Option<Duration>,
    stop: Option<Stop>,
}

impl std::fmt::Debug for OutboxLoop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OutboxLoop").finish_non_exhaustive()
    }
}

impl OutboxLoop {
    pub fn new(db: Db, env: overlord_core::Env, clock: Arc<dyn Clock>) -> OutboxLoop {
        OutboxLoop {
            db: Arc::new(Mutex::new(db)),
            env,
            clock,
            cap: None,
            stop: None,
        }
    }

    /// Every send's timeout shortened to at most `cap` (tests).
    #[must_use]
    pub fn capped(mut self, cap: Duration) -> OutboxLoop {
        self.cap = Some(cap);
        self
    }

    fn stopped(&self) -> bool {
        self.stop.as_ref().is_some_and(Stop::is_set)
    }

    /// One pass: send what is due, oldest first, until nothing is. Vigie or its keys unset leave the events queued.
    pub async fn run_once(&self) -> Result<usize, Error> {
        if !config::enabled(&self.env)? {
            return Ok(0);
        }
        let mut sent = 0;
        let mut tried: Vec<String> = Vec::new();
        loop {
            if self.stopped() {
                return Ok(sent);
            }
            let now = self.clock.now();
            let batch: Vec<Due> = {
                let db = lock(&self.db);
                due(db.conn(), now)?
                    .into_iter()
                    .filter(|event| !tried.contains(&event.id))
                    .collect()
            };
            if batch.is_empty() {
                return Ok(sent);
            }
            let (vigie, key) = (Vigie::load(&self.env)?, config::webhook_key(&self.env)?);
            let Some(key) = key else {
                return Err(Error::Unavailable(format!(
                    "Vigie is not configured: {} is not set",
                    config::WEBHOOK_KEY_ROW
                )));
            };
            let vigie = match self.cap {
                Some(cap) => vigie.capped(cap),
                None => vigie,
            };
            for event in batch {
                if self.stopped() {
                    return Ok(sent);
                }
                let now = self.clock.now();
                let outcome = send(&vigie, &key, &event, now).await;
                record(lock(&self.db).conn(), &event, self.clock.now(), &outcome)?;
                tried.push(event.id);
                sent += 1;
            }
        }
    }
}

impl Loop for OutboxLoop {
    fn name(&self) -> &'static str {
        "vigie outbox"
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(1)
    }

    fn started(&mut self, stop: Stop) {
        self.stop = Some(stop);
    }

    fn pass(&mut self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(async move {
            match self.run_once().await {
                // Vigie not set up leaves the events queued: not a line a second.
                Ok(_) | Err(Error::Unavailable(_)) => {}
                Err(e) => tracing::info!("vigie: outbox: {}", e.message()),
            }
        })
    }
}
