//! Asks to the user, kept until answered. Three kinds share the table:
//! - `question`: a session's `question` ([`crate::lenses::questions`]), the one way it asks the user, which returns at
//!   once ([`raise_question`]). Its `html` is the question as JSON, its `request` the question's id; a session holds one
//!   open question per id; a material revision replaces its numeric answer id. Its answer, checked against the question,
//!   reaches the asking session as a message (`questions::answer_text`). A child's exit leaves it pending: the answer
//!   goes to whichever child the asker runs then. A main session's move to another session leaves it `gone`
//!   ([`gone_tool_asks`]), and so does the close of the ticket it was raised for ([`gone_ticket_asks`]); its asker
//!   withdraws it as `superseded` ([`withdraw_question`]).
//! - `tool`: the retired free-HTML `ask` tool's form, kept so a session's answered asks read back (`ask show`) and one
//!   still open stays answerable ([`tool_answer_text`]); nothing raises one any more.
//! - `form`: the agent's native, blocking form, which overlordd's supervisor adds when a child raises it; a child's
//!   exit (or overlordd's own restart, which takes every child with it) leaves it `gone`.
//!
//! Every session's ask is kept ([`keep_ask`]); a question is raised by the main session or by a session holding an open
//! ticket ([`raise_question`]). The row's `slug` is the ticket its asker held or explicitly took the question for
//! ([`raise_handoff_question`]); `urgent` is the reason the asker gave for needing the user now.

use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use overlord_core::state::iso;
use overlord_core::{Clock, Error};
use overlord_db::Db;
use regex::Regex;
use rusqlite::{OptionalExtension as _, Row};
use serde::Serialize;

use super::sessions::{find_session, name_held_elsewhere, recorded_main_name, workspace_of_main};
use super::tickets::{open_of_session, record_of};
use crate::lenses::questions::{Question, render_html};
use crate::locks::lock;
use crate::rpc::backend::AskSink;
use overlord_node_proto::session::Ask as RaisedAsk;

/// A child's `ask` tool form, waiting for the host: the child that raised it (pid) and the agent's id for the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ask<'a> {
    pub session: &'a str,
    pub pid: i64,
    pub request: &'a str,
    pub html: &'a str,
}

/// Where a form stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskState {
    Pending,
    Answered,
    Cancelled,
    Gone,
    Superseded,
}

impl AskState {
    pub fn as_str(self) -> &'static str {
        match self {
            AskState::Pending => "pending",
            AskState::Answered => "answered",
            AskState::Cancelled => "cancelled",
            AskState::Gone => "gone",
            AskState::Superseded => "superseded",
        }
    }

    fn parse(text: &str) -> Option<AskState> {
        match text {
            "pending" => Some(AskState::Pending),
            "answered" => Some(AskState::Answered),
            "cancelled" => Some(AskState::Cancelled),
            "gone" => Some(AskState::Gone),
            "superseded" => Some(AskState::Superseded),
            _ => None,
        }
    }
}

/// How an ask waits: the agent's native form blocks its child's tool call; a question (and a retired `ask` tool's
/// form) returned at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskKind {
    Form,
    Tool,
    Question,
}

impl AskKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            AskKind::Form => "form",
            AskKind::Tool => "tool",
            AskKind::Question => "question",
        }
    }

    /// The stored word read back: any word but `tool` and `question` reads as a `form`, the column's default.
    fn from_stored(text: &str) -> AskKind {
        match text {
            "tool" => AskKind::Tool,
            "question" => AskKind::Question,
            _ => AskKind::Form,
        }
    }
}

/// One `asks` row. `request` is the agent's dialog id for a `form`, the tool call's id for a `tool`: the id its
/// `[ask <id>]` message names ([`answer_marker`]). `answered_by` is who settled it through the API (the user, from the
/// panel), none for a form its agent withdrew or one gone with its child.
#[derive(Debug, Clone, PartialEq)]
pub struct AskRow {
    pub id: i64,
    pub session: String,
    pub pid: i64,
    pub request: String,
    pub html: String,
    pub created_ts: f64,
    pub state: AskState,
    pub kind: AskKind,
    pub answered_ts: Option<f64>,
    pub answer: Option<String>,
    pub answered_by: Option<String>,
    /// The ticket the asker held or explicitly asked for on its holder's behalf.
    pub slug: Option<String>,
    /// Why the asker marked it urgent; none when it is not.
    pub urgent: Option<String>,
    /// Exact ticket identity for an explicitly linked main question. Its history survives ticket deletion.
    handoff_incarnation: Option<i64>,
    revision: i64,
}

impl AskRow {
    pub(crate) fn is_linked_handoff(&self) -> bool {
        self.handoff_incarnation.is_some()
    }

    /// How it stands for whoever reads it: `open` while it waits, `answered`, `dismissed` (the user declined it; a `tool`
    /// ask is cancelled no other way), `withdrawn` (its agent took the form back), `gone` (nobody can answer it now),
    /// `superseded` (its session asked a newer one).
    pub fn outcome(&self) -> &'static str {
        match self.state {
            AskState::Pending => "open",
            AskState::Answered => "answered",
            AskState::Cancelled if self.kind != AskKind::Form || self.answered_by.is_some() => {
                "dismissed"
            }
            AskState::Cancelled => "withdrawn",
            AskState::Gone => "gone",
            AskState::Superseded => "superseded",
        }
    }

    /// The question a `question` ask holds; none for any other kind.
    pub fn question(&self) -> Option<Question> {
        (self.kind == AskKind::Question)
            .then(|| serde_json::from_str(&self.html).ok())
            .flatten()
    }
}

/// A pending ask as the API and the panel show it: what to ask, and whose. `call` is the question's id (a retired `ask`
/// tool form's, its tool call), so the chat draws it in place; a native form has none. A question's `html` is its
/// read-only render ([`render_html`]); the panel draws its card from `question`.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct AskJson {
    pub session: String,
    #[schema(required = true)]
    pub call: Option<String>,
    #[schema(required = true)]
    pub created: Option<String>,
    pub html: String,
    pub id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub question: Option<Question>,
    /// The ticket the asker held or explicitly asked for on its holder's behalf; null for an unlinked ask.
    #[schema(required = true)]
    pub slug: Option<String>,
    /// Why the asker marked it urgent; null when it is not.
    #[schema(required = true)]
    pub urgent: Option<String>,
}

const COLUMNS: &str = "id, session, pid, request, html, created_ts, state, kind, answered_ts, answer, answered_by, \
                       slug, urgent, handoff_incarnation, revision";

fn row_of(r: &Row<'_>) -> rusqlite::Result<AskRow> {
    let state: String = r.get(6)?;
    let kind: String = r.get(7)?;
    Ok(AskRow {
        kind: AskKind::from_stored(&kind),
        id: r.get(0)?,
        session: r.get(1)?,
        pid: r.get(2)?,
        request: r.get(3)?,
        html: r.get(4)?,
        created_ts: r.get(5)?,
        state: AskState::parse(&state).ok_or_else(|| {
            rusqlite::Error::FromSqlConversionFailure(
                6,
                rusqlite::types::Type::Text,
                format!("not an ask state: {state}").into(),
            )
        })?,
        answered_ts: r.get(8)?,
        answer: r.get(9)?,
        answered_by: r.get(10)?,
        slug: r.get(11)?,
        urgent: r.get(12)?,
        handoff_incarnation: r.get(13)?,
        revision: r.get(14)?,
    })
}

/// Keep a form a child raised; its row id is what the API answers it by.
pub fn add_ask(db: &Db, ask: &Ask<'_>, now: f64) -> Result<i64, Error> {
    db.conn().execute(
        "INSERT INTO asks (session, pid, request, html, created_ts) VALUES (?,?,?,?,?)",
        rusqlite::params![ask.session, ask.pid, ask.request, ask.html, now],
    )?;
    Ok(db.conn().last_insert_rowid())
}

/// Keep a form for the user, whichever session raised it, under the ticket its asker holds ([`asker_slug`]). A session
/// that is unknown, or whose name two workspaces hold, is kept with no ticket.
pub fn keep_ask(db: &Db, ask: &Ask<'_>, now: f64) -> Result<(), Error> {
    let slug = match asker_slug(db, None, ask.session) {
        Ok(slug) => slug,
        Err(e) if e.is_refusal() => None,
        Err(e) => return Err(e),
    };
    db.atomically(|| {
        let id = add_ask(db, ask, now)?;
        db.conn().execute(
            "UPDATE asks SET slug=? WHERE id=?",
            rusqlite::params![slug, id],
        )?;
        Ok(())
    })
}

/// The ticket `session` holds when it asks: its queue's head. None for a workspace's main session (it asks as itself)
/// and for a session with no open ticket. `key` scopes the name to the asker's workspace; with none, the name is looked
/// up in every workspace and refused when two hold it.
fn asker_slug(db: &Db, key: Option<&str>, session: &str) -> Result<Option<String>, Error> {
    if is_main(db, key, session)? {
        return Ok(None);
    }
    let Some(rec) = find_session(db, session, key)? else {
        return Ok(None);
    };
    Ok(open_of_session(db, &rec.workspace, session)?
        .into_iter()
        .next()
        .map(|t| t.slug))
}

pub fn ask_of(db: &Db, id: i64) -> Result<Option<AskRow>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!("SELECT {COLUMNS} FROM asks WHERE id=?"),
            [id],
            row_of,
        )
        .optional()?)
}

/// The forms still waiting on these sessions, oldest first.
pub fn pending_asks(db: &Db, sessions: &[String]) -> Result<Vec<AskRow>, Error> {
    if sessions.is_empty() {
        return Ok(Vec::new());
    }
    let marks = vec!["?"; sessions.len()].join(",");
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLUMNS} FROM asks WHERE state=? AND session IN ({marks}) ORDER BY created_ts, id"
    ))?;
    let params =
        std::iter::once(AskState::Pending.as_str()).chain(sessions.iter().map(String::as_str));
    let rows = stmt
        .query_map(rusqlite::params_from_iter(params), row_of)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The pending forms of these sessions, oldest first, as JSON.
pub fn pending_ask_json(db: &Db, sessions: &[String]) -> Result<Vec<AskJson>, Error> {
    Ok(pending_asks(db, sessions)?
        .into_iter()
        .map(|a| {
            let question = a.question();
            AskJson {
                html: question.as_ref().map_or(a.html, render_html),
                question,
                call: (a.kind != AskKind::Form).then_some(a.request),
                session: a.session,
                created: iso(Some(a.created_ts)),
                id: a.id,
                slug: a.slug,
                urgent: a.urgent,
            }
        })
        .collect())
}

/// Every ask whose `request` is `id`, newest first.
pub fn asks_by_request(db: &Db, id: &str) -> Result<Vec<AskRow>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLUMNS} FROM asks WHERE request=? ORDER BY created_ts DESC, id DESC"
    ))?;
    let rows = stmt
        .query_map([id], row_of)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// `session`'s asks, the open ones first, each part newest first; at most `limit`.
pub fn asks_of_session(db: &Db, session: &str, limit: i64) -> Result<Vec<AskRow>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLUMNS} FROM asks WHERE session=? ORDER BY state=? DESC, created_ts DESC, id DESC LIMIT ?"
    ))?;
    let rows = stmt
        .query_map(
            rusqlite::params![session, AskState::Pending.as_str(), limit],
            row_of,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// One ask as `ask show` prints it: its id (the tool call's, for a `tool` ask), whose it is, how it stands
/// ([`AskRow::outcome`]), when it was asked and settled and by whom, the whole form, and the answer's form data.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AskRecord {
    pub id: String,
    pub session: String,
    pub kind: &'static str,
    /// [`AskRow::outcome`]'s word, kept as `state` on the wire.
    #[serde(rename = "state")]
    pub outcome: &'static str,
    pub created: Option<String>,
    pub answered: Option<String>,
    pub answered_by: Option<String>,
    pub html: String,
    pub answer: Option<serde_json::Value>,
}

impl From<AskRow> for AskRecord {
    fn from(row: AskRow) -> AskRecord {
        AskRecord {
            outcome: row.outcome(),
            kind: row.kind.as_str(),
            created: iso(Some(row.created_ts)),
            answered: iso(row.answered_ts),
            answer: row
                .answer
                .map(|text| serde_json::from_str(&text).unwrap_or(serde_json::Value::String(text))),
            id: row.request,
            session: row.session,
            answered_by: row.answered_by,
            html: row.html,
        }
    }
}

/// One ask as `ask list` prints it: its id, how it stands, when it was asked, and the start of its form's text.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AskLine {
    pub id: String,
    /// [`AskRow::outcome`]'s word, kept as `state` on the wire.
    #[serde(rename = "state")]
    pub outcome: &'static str,
    pub created: Option<String>,
    pub excerpt: String,
}

impl From<&AskRow> for AskLine {
    fn from(row: &AskRow) -> AskLine {
        AskLine {
            id: row.request.clone(),
            outcome: row.outcome(),
            created: iso(Some(row.created_ts)),
            excerpt: row
                .question()
                .map_or_else(|| excerpt(&row.html), |q| excerpt(&q.title)),
        }
    }
}

/// The longest excerpt `ask list` shows, in characters: enough to tell asks apart at a glance, never to identify one.
const EXCERPT_CHARS: usize = 100;

static TAG: LazyLock<Regex> = LazyLock::new(|| {
    #[expect(
        clippy::expect_used,
        reason = "a constant pattern: the excerpt tests compile it, so a bad edit fails them, never a user"
    )]
    Regex::new(r"<[^>]*>").expect("TAG compiles")
});

/// The form's text, tags dropped, entities read, blanks collapsed, cut at [`EXCERPT_CHARS`] with an ellipsis.
pub fn excerpt(html: &str) -> String {
    let text = TAG
        .replace_all(html, " ")
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() <= EXCERPT_CHARS {
        return words;
    }
    let cut: String = words.chars().take(EXCERPT_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

/// A pending form's end: answered or cancelled through the API (`by`, who did), or gone with its child. Only a pending
/// one moves.
#[cfg(test)]
pub fn settle_ask(
    db: &Db,
    id: i64,
    state: AskState,
    answer: Option<&str>,
    by: Option<&str>,
    now: f64,
) -> Result<bool, Error> {
    if state == AskState::Pending {
        return Err(Error::internal(
            "a form settles to answered, cancelled or gone",
        ));
    }
    let changed = db.conn().execute(
        "UPDATE asks SET state=?, answer=?, answered_by=?, answered_ts=? WHERE id=? AND state=?",
        rusqlite::params![
            state.as_str(),
            answer,
            by,
            now,
            id,
            AskState::Pending.as_str()
        ],
    )?;
    Ok(changed > 0)
}

/// Claim the exact revision validated by the caller, once. A claimed handoff keeps its hold until delivery
/// finishes (an answered/cancelled row without `answered_ts`); other asks settle at claim time.
pub(crate) fn claim_user_answer(
    db: &Db,
    observed: &AskRow,
    state: AskState,
    answer: Option<&str>,
    by: &str,
    now: f64,
) -> Result<Option<bool>, Error> {
    Ok(db
        .conn()
        .query_row(
            "UPDATE asks SET state=?2, answer=?3, answered_by=?4,
             answered_ts=CASE WHEN handoff_incarnation IS NULL THEN ?5 END,
             handoff_epoch=(SELECT epoch FROM ticket_assignments WHERE incarnation=asks.handoff_incarnation)
           WHERE id=?1 AND state='pending' AND revision=?6 RETURNING handoff_incarnation IS NOT NULL",
            (observed.id, state.as_str(), answer, by, now, observed.revision),
            |r| r.get(0),
        )
        .optional()?)
}

/// Main received the answer. Record when the worker wake starts without ending the hold while dispatch is in flight.
pub(crate) fn handoff_answer_sent(db: &Db, id: i64, now: f64) -> Result<bool, Error> {
    db.atomically(|| {
        let confirmed = db.conn().execute(
            "UPDATE asks SET handoff_sent_ts=?2 WHERE id=?1 AND handoff_incarnation IS NOT NULL
               AND state IN ('answered', 'cancelled') AND answered_ts IS NULL",
            (id, now),
        )? == 1;
        if confirmed {
            db.conn().execute(
                "UPDATE ticket_assignments SET handoff_close_epoch=epoch
                  WHERE (incarnation, epoch)=(SELECT handoff_incarnation, handoff_epoch FROM asks WHERE id=?1)",
                [id],
            )?;
        }
        Ok(confirmed)
    })
}

/// Transport acceptance is not evidence that the worker consumed the notice.
#[derive(Clone, Copy)]
pub(crate) enum HandoffWake {
    Accepted,
    Unconfirmed,
}

/// Release the hold, keeping a confirmed answer to Main even if the worker wake was not accepted.
pub(crate) fn finish_handoff_dispatch(
    db: &Db,
    id: i64,
    wake: HandoffWake,
    now: f64,
) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE asks SET state=CASE WHEN handoff_sent_ts IS NULL THEN 'gone' ELSE state END, answered_ts=?2,
                        handoff_wake_accepted_ts=CASE WHEN handoff_sent_ts IS NOT NULL AND ?3 THEN ?2 END
           WHERE id=?1 AND handoff_incarnation IS NOT NULL AND state IN ('answered', 'cancelled')
             AND answered_ts IS NULL",
        (id, now, matches!(wake, HandoffWake::Accepted)),
    )?;
    Ok(())
}

/// Keep `session`'s question `q` until the user answers it; its row id, under the asker's ticket ([`asker_slug`]) and,
/// when `urgent` gives a reason, marked urgent. A material revision atomically retires the old answer id so a queued
/// click cannot answer the replacement. Identical declarations reuse the open card. Only Main and open-ticket holders
/// may ask; `urgent`, if present, must not be blank.
pub fn raise_question(
    db: &Db,
    key: &str,
    session: &str,
    q: &Question,
    urgent: Option<&str>,
    now: f64,
) -> Result<i64, Error> {
    save_question(db, (key, session), q, urgent, None, now)
}

/// Keep the main session's question as the declared wait of one open, held ticket in its workspace.
///
/// Revisions preserve the link. To use the same question id for another ticket, withdraw the open question first.
pub(crate) fn raise_handoff_question(
    db: &Db,
    key: &str,
    session: &str,
    q: &Question,
    urgent: Option<&str>,
    ticket: &str,
    now: f64,
) -> Result<i64, Error> {
    save_question(db, (key, session), q, urgent, Some(ticket), now)
}

fn save_question(
    db: &Db,
    (key, session): (&str, &str),
    q: &Question,
    urgent: Option<&str>,
    for_ticket: Option<&str>,
    now: f64,
) -> Result<i64, Error> {
    if urgent.is_some_and(|reason| reason.trim().is_empty()) {
        return Err(Error::refused(
            "urgent needs a reason: one sentence saying why the user must act now; leave it out otherwise",
        ));
    }
    let json = serde_json::to_string(q).map_err(Error::internal)?;
    let urgent = urgent.map(str::trim);
    db.atomically(|| {
        let main = is_main(db, Some(key), session)?;
        let worker_ticket = if main {
            None
        } else {
            if for_ticket.is_some() {
                return Err(Error::refused("only the main session sets `for_ticket`"));
            }
            Some(asker_slug(db, Some(key), session)?.ok_or_else(|| {
                Error::refused(format!(
                    "only a ticket's session or the main session asks the user ({session} holds no open ticket)"
                ))
            })?)
        };
        let handoff = if let Some(ticket) = for_ticket {
            if name_held_elsewhere(db.conn(), key, session)?.is_some() {
                return Err(Error::refused("`for_ticket` requires a unique main session name"));
            }
            let record = record_of(db, key, ticket)?;
            if !record.is_open() || record.session.as_deref().is_none_or(|name| name == session) {
                return Err(Error::refused("`for_ticket` needs an open ticket held by a worker"));
            }
            Some(db.conn().query_row(
                "SELECT incarnation FROM ticket_assignments WHERE workspace=? AND slug=?",
                (key, ticket),
                |r| r.get::<_, i64>(0),
            )?)
        } else {
            None
        };
        let slug = for_ticket.or(worker_ticket.as_deref());
        let open = open_question(db, session, &q.id)?;
        let (slug, handoff, created_ts) = if let Some(open) = open.as_ref() {
            if let Some(old) = open.handoff_incarnation
                && handoff.is_some_and(|new| new != old)
            {
                return Err(Error::refused(format!(
                    "question `{}` already waits for ticket `{}`; withdraw it before asking for another ticket",
                    q.id,
                    open.slug.as_deref().unwrap_or_default()
                )));
            }
            let (slug, handoff) = match open.handoff_incarnation {
                Some(incarnation) => (open.slug.as_deref(), Some(incarnation)),
                None => (slug, handoff),
            };
            if (open.html.as_str(), open.urgent.as_deref(), open.slug.as_deref(), open.handoff_incarnation)
                == (json.as_str(), urgent, slug, handoff)
            {
                return Ok(open.id);
            }
            db.conn().execute(
                "UPDATE asks SET state='superseded', answered_ts=?2, handoff_epoch=NULL WHERE id=?1",
                (open.id, now),
            )?;
            (slug, handoff, open.created_ts)
        } else {
            (slug, handoff, now)
        };
        db.conn().execute(
            "INSERT INTO asks (session, pid, request, html, created_ts, kind, slug, urgent, handoff_incarnation)
                VALUES (?,0,?,?,?,?,?,?,?)",
            rusqlite::params![
                session,
                q.id,
                json,
                created_ts,
                AskKind::Question.as_str(),
                slug,
                urgent,
                handoff
            ],
        )?;
        Ok(db.conn().last_insert_rowid())
    })
}

/// A Main question waits for the user until claimed, then for dispatch instead.
#[derive(Clone, Copy)]
pub(crate) enum HandoffWait {
    Answer,
    Dispatch,
}

impl HandoffWait {
    fn from_pending(pending: bool) -> Self {
        if pending {
            Self::Answer
        } else {
            Self::Dispatch
        }
    }
}

// Both readers use the same authority and dispatch-epoch predicate. The task status groups by slug;
// Atlas must preserve every immutable ask id without reading question content.
macro_rules! handoff_wait_from {
    () => {
        " FROM asks a JOIN ticket_assignments t ON t.incarnation=a.handoff_incarnation
         WHERE t.workspace=?1
           AND (a.state='pending' OR
                (a.state IN ('answered', 'cancelled') AND a.answered_ts IS NULL AND a.handoff_epoch=t.epoch))
           AND (a.handoff_sent_ts IS NOT NULL OR EXISTS (
               SELECT 1 FROM sessions m WHERE m.workspace=t.workspace AND m.main=1 AND m.name=a.session))"
    };
}

const HANDOFF_WAITS: &str = concat!(
    "SELECT t.slug, MAX(a.state='pending')",
    handoff_wait_from!(),
    " AND (?2 IS NULL OR t.slug=?2) GROUP BY t.slug"
);

pub(crate) const HANDOFF_WAIT_RECORDS: &str = concat!(
    "SELECT t.slug, t.incarnation, a.id, a.state='pending' AS pending, a.created_ts,
            EXISTS (SELECT 1 FROM sessions m WHERE m.workspace=t.workspace AND m.main=1 AND m.name=a.session) AS current_main",
    handoff_wait_from!(),
    " AND a.kind='question' AND EXISTS (SELECT 1 FROM subjects s WHERE s.workspace=t.workspace
                                       AND s.slug=t.slug AND s.closed_ts IS NULL) ORDER BY a.id"
);

pub(crate) fn handoff_wait(db: &Db, key: &str, slug: &str) -> Result<Option<HandoffWait>, Error> {
    Ok(db
        .conn()
        .query_row(HANDOFF_WAITS, (key, slug), |r| r.get(1))
        .optional()?
        .map(HandoffWait::from_pending))
}

/// A linked hold by exact ticket, not by the Main or worker session name.
pub(crate) fn handoff_waits(
    db: &Db,
    key: &str,
) -> Result<std::collections::HashMap<String, HandoffWait>, Error> {
    let conn = db.conn();
    let mut stmt = conn.prepare(HANDOFF_WAITS)?;
    Ok(stmt
        .query_map((key, None::<&str>), |r| {
            Ok((r.get(0)?, HandoffWait::from_pending(r.get(1)?)))
        })?
        .collect::<Result<_, _>>()?)
}

pub(crate) fn pending_handoff(db: &Db, key: &str, slug: &str) -> Result<bool, Error> {
    Ok(handoff_wait(db, key, slug)?.is_some())
}

/// Terminal events of the current assignment; a later abandonment cannot erase an earlier wake's grace.
pub(crate) struct HandoffEnd {
    pub latest_at: Option<f64>,
    pub answer_at: Option<f64>,
    pub abandoned_at: Option<f64>,
}

pub(crate) fn handoff_end_since(
    db: &Db,
    key: &str,
    slug: &str,
    since: f64,
) -> Result<HandoffEnd, Error> {
    Ok(db.conn().query_row(
        "SELECT MAX(CASE WHEN a.handoff_sent_ts IS NULL OR a.handoff_wake_accepted_ts IS NOT NULL
                         THEN a.answered_ts END),
                MAX(a.handoff_wake_accepted_ts),
                MAX(CASE WHEN a.state IN ('gone','superseded') THEN a.answered_ts END)
           FROM asks a JOIN ticket_assignments t ON t.incarnation=a.handoff_incarnation AND t.epoch=a.handoff_epoch
          WHERE t.workspace=?1 AND t.slug=?2 AND a.state<>'pending' AND a.answered_ts>=?3",
        (key, slug, since),
        |r| Ok(HandoffEnd { latest_at: r.get(0)?, answer_at: r.get(1)?, abandoned_at: r.get(2)? }),
    )?)
}

/// Whether a handoff without a confirmed answer ended since the holder last took a turn.
pub(crate) fn handoff_end_unseen(
    db: &Db,
    key: &str,
    slug: &str,
    session: &str,
) -> Result<bool, Error> {
    let last = super::sessions::read_session(db, key, session)?.and_then(|s| s.last_activity_ts);
    let since = match last {
        Some(last) => last,
        None => record_of(db, key, slug)?.started(),
    };
    Ok(handoff_end_since(db, key, slug, since)?
        .abandoned_at
        .is_some())
}

/// The current holder to wake after a main question settles. An ordinary worker question wakes its own asker.
pub(crate) fn handoff_holder(db: &Db, id: i64) -> Result<Option<(String, String)>, Error> {
    let holder: Option<(String, String, String)> = db
        .conn()
        .query_row(
            "SELECT t.workspace, t.slug, s.name
               FROM asks a JOIN ticket_assignments i ON i.incarnation=a.handoff_incarnation
               JOIN subjects t ON t.workspace=i.workspace AND t.slug=i.slug
               JOIN sessions s ON s.workspace=t.workspace AND s.name=t.session
               WHERE a.id=?1 AND a.handoff_epoch=i.epoch AND a.state IN ('answered', 'cancelled')
                 AND t.closed_ts IS NULL AND s.main=0
                 AND s.retired_ts IS NULL AND s.gone_ts IS NULL",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((key, slug, session)) = holder else {
        return Ok(None);
    };
    // Notification addresses are session names, not workspace-qualified.
    Ok(name_held_elsewhere(db.conn(), &key, &session)?
        .is_none()
        .then_some((slug, session)))
}

/// `session`'s open question `id`, if it has one.
fn open_question(db: &Db, session: &str, id: &str) -> Result<Option<AskRow>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM asks WHERE session=? AND kind=? AND state=? AND request=? ORDER BY id DESC LIMIT 1"
            ),
            rusqlite::params![
                session,
                AskKind::Question.as_str(),
                AskState::Pending.as_str(),
                id
            ],
            row_of,
        )
        .optional()?)
}

/// Withdraw `session`'s open question `id` as `superseded`: its asker no longer needs it, or its lens was removed.
/// Answers whether one was open.
pub fn withdraw_question(db: &Db, session: &str, id: &str, now: f64) -> Result<bool, Error> {
    let changed = db.conn().execute(
        "UPDATE asks SET state=?, answered_ts=?,
             handoff_epoch=(SELECT epoch FROM ticket_assignments WHERE incarnation=asks.handoff_incarnation)
           WHERE session=? AND kind=? AND state=? AND request=?",
        rusqlite::params![
            AskState::Superseded.as_str(),
            now,
            session,
            AskKind::Question.as_str(),
            AskState::Pending.as_str(),
            id
        ],
    )?;
    Ok(changed > 0)
}

/// The latest ask of `session`'s question `id`, whatever its state: what its card shows.
pub fn latest_question(db: &Db, session: &str, id: &str) -> Result<Option<AskRow>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM asks WHERE session=? AND kind=? AND request=? ORDER BY id DESC LIMIT 1"
            ),
            rusqlite::params![session, AskKind::Question.as_str(), id],
            row_of,
        )
        .optional()?)
}

/// A settled `tool` or `question` ask whose answer never reached its session: pending again, so the user can send it
/// once more; superseded instead when its session asked a newer `tool` ask meanwhile, or a newer ask of the same question.
pub fn reopen_ask(db: &Db, id: i64, now: f64) -> Result<(), Error> {
    db.atomically(|| {
        let changed = db.conn().execute(
        "UPDATE asks SET answer=NULL, answered_by=NULL, answered_ts=NULL, revision=revision+1,
           state = CASE WHEN handoff_incarnation IS NOT NULL AND NOT EXISTS (
                           SELECT 1 FROM ticket_assignments i
                             JOIN subjects t ON t.workspace=i.workspace AND t.slug=i.slug
                             JOIN sessions m ON m.workspace=i.workspace AND m.main=1 AND m.name=asks.session
                            WHERE i.incarnation=asks.handoff_incarnation AND t.closed_ts IS NULL)
                        THEN 'gone'
                        WHEN EXISTS (SELECT 1 FROM asks n WHERE n.session=asks.session AND n.kind=asks.kind
                                      AND n.id>asks.id AND (asks.kind<>'question' OR n.request=asks.request))
                        THEN 'superseded' ELSE 'pending' END
         WHERE id=?1 AND state IN ('answered', 'cancelled') AND handoff_sent_ts IS NULL",
            [id],
        )?;
        if changed != 0 {
            db.conn().execute(
                "UPDATE asks SET answered_ts=?2 WHERE id=?1 AND handoff_incarnation IS NOT NULL
                   AND state IN ('gone', 'superseded')",
                (id, now),
            )?;
        }
        Ok(())
    })
}

/// The marker that opens every message answering an ask: `[ask <id>]`, `id` the question's own id (a retired `ask`
/// form's, its tool call). The snapshot gives the web that id as the ask's `call`, so the chat draws the card in place of
/// the `question` call and answers the row it names (`POST /api/asks/{row}/answer`); this marker then carries the row's
/// `request` back. The id is the question's identity, never a title: `ask show --id <id>` (`ask_show`) reads the whole
/// ask by it. The web chat finds the ask's answer by it too.
pub fn answer_marker(call: &str) -> String {
    format!("[ask {call}]")
}

/// The message the main session gets for the user's answer to its `ask` call `call` ([`answer_marker`]): the marker, the user's
/// answers as they read them (`lines`, the web's), and the form data as JSON; `None` data is a dismissal.
pub fn tool_answer_text(call: &str, data: Option<&serde_json::Value>, lines: &str) -> String {
    let marker = answer_marker(call);
    let Some(data) = data else {
        return format!(
            "{marker} the user dismissed your ask without answering it. Don't ask it again unless something changed."
        );
    };
    let pretty = serde_json::to_string_pretty(data).unwrap_or_else(|_| data.to_string());
    let lines = lines.trim();
    if lines.is_empty() {
        format!("{marker} the user answered your ask:\n\n```json\n{pretty}\n```")
    } else {
        format!("{marker} the user answered your ask:\n{lines}\n\n```json\n{pretty}\n```")
    }
}

/// A settled answer that never reached its child: `gone`, never pending again.
pub fn undelivered_ask(db: &Db, id: i64, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE asks SET state=?, answer=NULL, answered_ts=? WHERE id=?",
        rusqlite::params![AskState::Gone.as_str(), now, id],
    )?;
    Ok(())
}

/// The agent withdrew one form (its timeout, or the tool was aborted): it is cancelled, nobody answered it.
pub fn withdraw_ask(
    db: &Db,
    session: &str,
    pid: i64,
    request: &str,
    now: f64,
) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE asks SET state=?, answered_ts=? WHERE session=? AND pid=? AND request=? AND state=?",
        rusqlite::params![
            AskState::Cancelled.as_str(),
            now,
            session,
            pid,
            request,
            AskState::Pending.as_str()
        ],
    )?;
    Ok(())
}

/// Every pending form of one `child` (session, pid), or of every child when overlordd restarted: they are gone.
/// A tool ask or unanswered question survives a restart. An interrupted handoff dispatch is not replayed.
pub fn gone_asks(db: &Db, now: f64, child: Option<(&str, i64)>) -> Result<(), Error> {
    match child {
        None => db.conn().execute(
            "UPDATE asks SET state=CASE WHEN handoff_sent_ts IS NULL THEN ?1 ELSE state END,
                 answered_ts=?2 WHERE (state=?3 AND kind=?4)
                OR (handoff_incarnation IS NOT NULL AND state IN ('answered', 'cancelled') AND answered_ts IS NULL)",
            rusqlite::params![
                AskState::Gone.as_str(),
                now,
                AskState::Pending.as_str(),
                AskKind::Form.as_str()
            ],
        )?,
        Some((session, pid)) => db.conn().execute(
            "UPDATE asks SET state=?, answered_ts=? WHERE session=? AND pid=? AND state=? AND kind=?",
            rusqlite::params![
                AskState::Gone.as_str(),
                now,
                session,
                pid,
                AskState::Pending.as_str(),
                AskKind::Form.as_str()
            ],
        )?,
    };
    Ok(())
}

/// Whether `session` is the main session of `key`, or of any workspace when `key` is none.
fn is_main(db: &Db, key: Option<&str>, session: &str) -> Result<bool, Error> {
    Ok(match key {
        Some(key) => recorded_main_name(db, key)?.as_deref() == Some(session),
        None => workspace_of_main(db, session)?.is_some(),
    })
}

/// Retire the handoffs of this ticket incarnation. Historical worker asks are not safe to match by a deleted slug.
pub(crate) fn gone_ticket_handoffs(db: &Db, key: &str, slug: &str) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE asks SET state=CASE WHEN handoff_sent_ts IS NULL THEN 'gone' ELSE state END,
             answered_ts=handoff_sent_ts
           WHERE handoff_incarnation=(SELECT incarnation FROM ticket_assignments WHERE workspace=?1 AND slug=?2)
             AND (state='pending' OR (state IN ('answered', 'cancelled') AND answered_ts IS NULL))",
        (key, slug),
    )?;
    Ok(())
}

/// Retire the ticket's pending asks when it closes.
pub fn gone_ticket_asks(db: &Db, key: &str, slug: &str) -> Result<(), Error> {
    gone_ticket_handoffs(db, key, slug)?;
    db.conn().execute(
        "UPDATE asks SET state=?1 WHERE slug=?2 AND kind IN (?3,?4) AND state=?5
           AND handoff_incarnation IS NULL AND session IN (SELECT name FROM sessions WHERE workspace=?6)",
        rusqlite::params![
            AskState::Gone.as_str(),
            slug,
            AskKind::Tool.as_str(),
            AskKind::Question.as_str(),
            AskState::Pending.as_str(),
            key
        ],
    )?;
    Ok(())
}

/// The main session's own pending asks and questions, once her conversation moved to another session: gone, never answered.
pub fn gone_tool_asks(db: &Db, main_session: &str) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE asks SET state=?1,
             answered_ts=CASE WHEN handoff_incarnation IS NOT NULL THEN unixepoch('subsec') ELSE answered_ts END,
             handoff_epoch=CASE WHEN state='pending' THEN (
                SELECT epoch FROM ticket_assignments WHERE incarnation=asks.handoff_incarnation) ELSE handoff_epoch END
           WHERE session=?2 AND kind IN (?3,?4) AND handoff_sent_ts IS NULL AND (state=?5 OR
             (handoff_incarnation IS NOT NULL AND state IN ('answered', 'cancelled') AND answered_ts IS NULL))",
        rusqlite::params![
            AskState::Gone.as_str(),
            main_session,
            AskKind::Tool.as_str(),
            AskKind::Question.as_str(),
            AskState::Pending.as_str()
        ],
    )?;
    Ok(())
}

/// overlordd's [`AskSink`]: the forms its own children raise go to this table ([`keep_ask`]), their withdrawals and
/// exits settle them ([`withdraw_ask`], [`gone_asks`]).
#[derive(Debug)]
pub struct StoreAsks {
    db: Arc<Mutex<Db>>,
    clock: Arc<dyn Clock>,
}

impl StoreAsks {
    pub fn new(db: Db, clock: Arc<dyn Clock>) -> StoreAsks {
        StoreAsks {
            db: Arc::new(Mutex::new(db)),
            clock,
        }
    }

    fn db(&self) -> MutexGuard<'_, Db> {
        lock(&self.db)
    }
}

impl AskSink for StoreAsks {
    fn raised(&self, ask: &RaisedAsk) -> Result<Option<String>, Error> {
        let kept = Ask {
            session: &ask.session,
            pid: i64::from(ask.pid),
            request: &ask.request,
            html: &ask.html,
        };
        keep_ask(&self.db(), &kept, self.clock.now())?;
        Ok(None)
    }

    fn withdrawn(&self, session: &str, pid: u32, request: &str) {
        let now = self.clock.now();
        if let Err(e) = withdraw_ask(&self.db(), session, i64::from(pid), request, now) {
            tracing::info!("asks: withdraw {session}'s {request}: {}", e.message());
        }
    }

    fn gone(&self, child: Option<(&str, u32)>) {
        let child = child.map(|(session, pid)| (session, i64::from(pid)));
        if let Err(e) = gone_asks(&self.db(), self.clock.now(), child) {
            tracing::info!("asks: gone: {}", e.message());
        }
    }
}
