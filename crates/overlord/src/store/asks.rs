//! Asks to the user, kept until answered. Three kinds share the table:
//! - `tool`: a session's own `ask` tool, which returns at once. The tool keeps it
//!   through `overlord ask raise` ([`raise_tool_ask`]); its answer reaches the asking session as a message ([`tool_answer_text`]).
//!   A child's exit leaves it pending: the answer goes to whichever child the asker runs then. A main session's move to another
//!   session leaves it `gone` ([`gone_tool_asks`]), and so does the close of the ticket it was raised for
//!   ([`gone_ticket_asks`]). A session holds at most one open `tool` ask: raising a new one
//!   closes the older as `superseded`, which no answer settles any more.
//! - `form`: the agent's native, blocking form, which overlordd's supervisor adds when a child raises it; a child's
//!   exit (or overlordd's own restart, which takes every child with it) leaves it `gone`.
//! - `lens`: a chat lens's buttons (`lens set` with `actions`, [`raise_lens_ask`]), its `html` the lens's id, title and
//!   actions as JSON and its `request` the lens id. A session holds one open ask per lens id: setting the lens again with
//!   the same actions keeps it, with other actions closes it as `superseded` and raises a new one, and setting it
//!   without actions or removing it closes it ([`close_lens_ask`]). Its answer is the button the user clicked
//!   ([`lens_answer_text`]). Only the main session's lens carries buttons.
//!
//! Every session's ask is kept ([`keep_ask`]); a `tool` ask is raised by the main session or by a session holding an open
//! ticket ([`raise_tool_ask`]). The row's `slug` is the ticket its asker held (none for the main session), its `urgent`
//! the reason the asker gave for needing the user now.

use std::fmt::Write as _;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use overlord_core::json::repr;
use overlord_core::state::iso;
use overlord_core::{Clock, Error};
use overlord_db::Db;
use regex::Regex;
use rusqlite::{OptionalExtension as _, Row};
use serde::Serialize;

use super::sessions::{find_session, recorded_main_name, workspace_of_main};
use super::tickets::open_of_session;
use crate::lenses::actions::{LensAction, MAX_NOTE};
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

/// How an ask waits: the agent's native form blocks its child's tool call, the main session's `ask` tool and a chat
/// lens's buttons returned at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskKind {
    Form,
    Tool,
    Lens,
}

impl AskKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            AskKind::Form => "form",
            AskKind::Tool => "tool",
            AskKind::Lens => "lens",
        }
    }

    /// The stored word read back: any word but `tool` and `lens` reads as a `form`, the column's default.
    fn from_stored(text: &str) -> AskKind {
        match text {
            "tool" => AskKind::Tool,
            "lens" => AskKind::Lens,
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
    /// The ticket the asker held when it asked; none for the main session.
    pub slug: Option<String>,
    /// Why the asker marked it urgent; none when it is not.
    pub urgent: Option<String>,
}

impl AskRow {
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

    /// The lens a `lens` ask holds; none for any other kind.
    pub fn lens(&self) -> Option<AskLens> {
        (self.kind == AskKind::Lens)
            .then(|| serde_json::from_str(&self.html).ok())
            .flatten()
    }
}

/// What a `lens` ask holds: the lens it was raised for and its buttons. `id` is the lens's id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct AskLens {
    pub id: String,
    pub title: String,
    pub actions: Vec<LensAction>,
}

impl AskLens {
    pub fn action(&self, id: &str) -> Option<&LensAction> {
        self.actions.iter().find(|a| a.id == id)
    }
}

/// A pending ask as the API and the panel show it: what to ask, and whose. `call` is the main session's `ask` tool call
/// it came from (a lens ask's, the lens id), so the chat draws it in place; a native form has none. A lens ask's `html`
/// is a form of its buttons ([`lens_form_html`]), for the places that answer any ask as a form; the chat draws the
/// lens itself.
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
    pub lens: Option<AskLens>,
    /// The ticket the asker held when it asked; null for the main session.
    #[schema(required = true)]
    pub slug: Option<String>,
    /// Why the asker marked it urgent; null when it is not.
    #[schema(required = true)]
    pub urgent: Option<String>,
}

const COLUMNS: &str = "id, session, pid, request, html, created_ts, state, kind, answered_ts, answer, answered_by, \
                       slug, urgent";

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
            let lens = a.lens();
            AskJson {
                html: lens.as_ref().map_or(a.html, lens_form_html),
                lens,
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
                .lens()
                .map_or_else(|| excerpt(&row.html), |lens| excerpt(&lens.title)),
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

/// The longest form a session's `ask` keeps, in bytes: a form is a few questions with their context, never a document.
pub const MAX_TOOL_FORM: usize = 64 * 1024;

/// Keep `session`'s `ask` tool call `call` until the user answers it; its row id, under the asker's ticket
/// ([`asker_slug`]) and, when `urgent` gives a reason, marked urgent. Its session's `tool` asks still open are
/// superseded by it: a session holds one open `tool` ask, its newest. A call kept already (the tool retried) keeps its
/// row and supersedes nothing. Refused for a session that is neither a workspace's main session nor the holder of an
/// open ticket, for a blank `urgent` reason, and for a form past [`MAX_TOOL_FORM`].
pub fn raise_tool_ask(
    db: &Db,
    key: &str,
    session: &str,
    call: &str,
    html: &str,
    urgent: Option<&str>,
    now: f64,
) -> Result<i64, Error> {
    let slug = asker_slug(db, Some(key), session)?;
    if slug.is_none() && !is_main(db, Some(key), session)? {
        return Err(Error::refused(format!(
            "only a ticket's session or the main session asks the user ({session} holds no open ticket)"
        )));
    }
    if urgent.is_some_and(|reason| reason.trim().is_empty()) {
        return Err(Error::refused(
            "urgent needs a reason: one sentence saying why the user must act now; leave it out otherwise",
        ));
    }
    if call.trim().is_empty() {
        return Err(Error::refused("the ask names no tool call"));
    }
    if html.len() > MAX_TOOL_FORM {
        return Err(Error::refused(format!(
            "the form is over {MAX_TOOL_FORM} bytes"
        )));
    }
    let kept: Option<i64> = db
        .conn()
        .query_row(
            "SELECT id FROM asks WHERE session=? AND request=? AND kind=?",
            rusqlite::params![session, call, AskKind::Tool.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = kept {
        return Ok(id);
    }
    db.atomically(|| {
        db.conn().execute(
            "UPDATE asks SET state=?, answered_ts=? WHERE session=? AND kind=? AND state=?",
            rusqlite::params![
                AskState::Superseded.as_str(),
                now,
                session,
                AskKind::Tool.as_str(),
                AskState::Pending.as_str()
            ],
        )?;
        db.conn().execute(
            "INSERT INTO asks (session, pid, request, html, created_ts, kind, slug, urgent) VALUES (?,0,?,?,?,?,?,?)",
            rusqlite::params![
                session,
                call,
                html,
                now,
                AskKind::Tool.as_str(),
                slug,
                urgent.map(str::trim)
            ],
        )?;
        Ok(db.conn().last_insert_rowid())
    })
}

/// What a non-main session is told when its lens asks the user something.
pub const LENS_GATE: &str = "only the main session asks Loup; mail your question to it, or set the lens without actions to only show it";

/// Keep the buttons of `session`'s chat lens `lens_id` (titled `title`) until the user clicks one. Only the main
/// session's lens carries buttons ([`LENS_GATE`]). The lens's open ask with the same actions stays as it is; one with
/// other actions closes as `superseded` and a new ask is raised. Answers the ask's row id. Without actions the open ask
/// closes instead ([`close_lens_ask`]) and there is none.
pub fn raise_lens_ask(
    db: &Db,
    session: &str,
    lens_id: &str,
    title: &str,
    actions: &[LensAction],
    now: f64,
) -> Result<Option<i64>, Error> {
    if actions.is_empty() {
        close_lens_ask(db, session, lens_id, now)?;
        return Ok(None);
    }
    if workspace_of_main(db, session)?.is_none() {
        return Err(Error::refused(format!(
            "{session} is no workspace's main session: {LENS_GATE}"
        )));
    }
    let held = AskLens {
        id: lens_id.to_owned(),
        title: title.to_owned(),
        actions: actions.to_vec(),
    };
    let json = serde_json::to_string(&held).map_err(Error::internal)?;
    db.atomically(|| -> Result<Option<i64>, Error> {
        if let Some(open) = open_lens_ask(db, session, lens_id)? {
            let same = serde_json::from_str::<AskLens>(&open.html)
                .is_ok_and(|was| was.actions == held.actions);
            if same {
                db.conn().execute(
                    "UPDATE asks SET html=? WHERE id=?",
                    rusqlite::params![json, open.id],
                )?;
                return Ok(Some(open.id));
            }
            db.conn().execute(
                "UPDATE asks SET state=?, answered_ts=? WHERE id=?",
                rusqlite::params![AskState::Superseded.as_str(), now, open.id],
            )?;
        }
        db.conn().execute(
            "INSERT INTO asks (session, pid, request, html, created_ts, kind) VALUES (?,0,?,?,?,?)",
            rusqlite::params![session, lens_id, json, now, AskKind::Lens.as_str()],
        )?;
        Ok(Some(db.conn().last_insert_rowid()))
    })
}

/// `session`'s open ask for lens `lens_id`, if it has one.
fn open_lens_ask(db: &Db, session: &str, lens_id: &str) -> Result<Option<AskRow>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM asks WHERE session=? AND kind=? AND state=? AND request=? ORDER BY id DESC LIMIT 1"
            ),
            rusqlite::params![
                session,
                AskKind::Lens.as_str(),
                AskState::Pending.as_str(),
                lens_id
            ],
            row_of,
        )
        .optional()?)
}

/// Close `session`'s open ask for lens `lens_id` as `superseded`: its lens lost its buttons or was removed.
pub fn close_lens_ask(db: &Db, session: &str, lens_id: &str, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE asks SET state=?, answered_ts=? WHERE session=? AND kind=? AND state=? AND request=?",
        rusqlite::params![
            AskState::Superseded.as_str(),
            now,
            session,
            AskKind::Lens.as_str(),
            AskState::Pending.as_str(),
            lens_id
        ],
    )?;
    Ok(())
}

/// The latest ask raised for `session`'s lens `lens_id` that was not superseded, as its lens shows it.
pub fn lens_ask_of(db: &Db, session: &str, lens_id: &str) -> Result<Option<AskRow>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM asks WHERE session=? AND kind=? AND state<>? AND request=? ORDER BY id DESC LIMIT 1"
            ),
            rusqlite::params![
                session,
                AskKind::Lens.as_str(),
                AskState::Superseded.as_str(),
                lens_id
            ],
            row_of,
        )
        .optional()?)
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// A lens ask's buttons as a form (`action`, one radio per button, the default checked; an optional `note`), for the
/// places that answer any pending ask as a form: their data is what the chat's buttons post.
pub fn lens_form_html(lens: &AskLens) -> String {
    let mut radios = String::new();
    for a in &lens.actions {
        let _ = write!(
            radios,
            "<label><input type=\"radio\" name=\"action\" value=\"{}\"{}> {}</label>",
            escape_html(&a.id),
            if a.default { " checked" } else { "" },
            escape_html(&a.label)
        );
    }
    format!(
        "<form><fieldset><legend>{}</legend>{radios}</fieldset><label>Note (optional) <textarea name=\"note\"></textarea></label></form>",
        escape_html(&lens.title)
    )
}

/// The message the main session gets for the user's click on its lens `lens`, whose ask's request is `call`
/// ([`answer_marker`]): the button's label and id, and the user's note when they wrote one. `data` is `{action, note?}`;
/// `None` is a dismissal. Refused for an action the lens has not, or a note past [`MAX_NOTE`].
pub fn lens_answer_text(
    call: &str,
    lens: &AskLens,
    data: Option<&serde_json::Map<String, serde_json::Value>>,
) -> Result<String, Error> {
    let marker = answer_marker(call);
    let Some(data) = data else {
        return Ok(format!(
            "{marker} the user dismissed your lens \"{}\" without choosing. Don't raise it again unless something changed.",
            lens.title
        ));
    };
    let chosen = data
        .get("action")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    let action = lens.action(chosen).ok_or_else(|| {
        Error::refused(format!(
            "the lens \"{}\" has no action {}",
            lens.title,
            repr(chosen)
        ))
    })?;
    let note = data
        .get("note")
        .and_then(serde_json::Value::as_str)
        .map_or("", str::trim);
    if note.encode_utf16().count() > MAX_NOTE {
        return Err(Error::refused(format!(
            "the note is over {MAX_NOTE} characters"
        )));
    }
    let chose = format!(
        "{marker} Card \"{}\": the user chose \"{}\" ({}).",
        lens.title, action.label, action.id
    );
    Ok(if note.is_empty() {
        chose
    } else {
        format!("{chose}\nTheir note: {note}")
    })
}

/// A settled `tool` or `lens` ask whose answer never reached the main session: pending again, so the user can send it
/// once more; superseded instead when its session asked a newer `tool` ask meanwhile, or a newer ask of the same lens.
pub fn reopen_ask(db: &Db, id: i64) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE asks SET answer=NULL, answered_by=NULL, answered_ts=NULL,
           state = CASE WHEN EXISTS (SELECT 1 FROM asks n WHERE n.session = asks.session AND n.kind = asks.kind
                                       AND n.id > asks.id
                                       AND (asks.kind <> ?1 OR json_extract(n.html, '$.id') = json_extract(asks.html, '$.id')))
                        THEN ?2 ELSE ?3 END
         WHERE id=?4",
        rusqlite::params![
            AskKind::Lens.as_str(),
            AskState::Superseded.as_str(),
            AskState::Pending.as_str(),
            id
        ],
    )?;
    Ok(())
}

/// The marker that opens every message answering a `tool` ask: `[ask <id>]`, `id` the main session's own `ask` tool
/// call. The chain: overlord-ask's `execute` gets the call's id from omp and raises the ask with it (`overlord ask
/// raise`, [`raise_tool_ask`] keeps it as the row's `request`); the snapshot gives the web that id as the ask's `call`,
/// so the chat draws the ask in place of that very call and answers the row it names (`POST /api/asks/{row}/answer`);
/// this marker then carries the row's `request` back. The id is the question's identity, never a title: `ask show
/// --id <id>` (the main session's `ask_show`) reads the whole ask by it. The web chat finds the ask's answer by it too.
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

/// Every pending form of one `child` (session, pid), or of every child when none (overlordd restarted): they are gone.
/// A `tool` ask outlives its child: nothing in a child waits on it.
pub fn gone_asks(db: &Db, now: f64, child: Option<(&str, i64)>) -> Result<(), Error> {
    match child {
        None => db.conn().execute(
            "UPDATE asks SET state=?, answered_ts=? WHERE state=? AND kind=?",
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

/// The pending `tool` asks raised for ticket `slug` of `key`, by whichever session held it then, once the ticket
/// closed: gone, never answered, since an answer would reach nobody working on it.
pub fn gone_ticket_asks(db: &Db, key: &str, slug: &str) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE asks SET state=? WHERE slug=? AND kind=? AND state=?
            AND session IN (SELECT name FROM sessions WHERE workspace=?)",
        rusqlite::params![
            AskState::Gone.as_str(),
            slug,
            AskKind::Tool.as_str(),
            AskState::Pending.as_str(),
            key
        ],
    )?;
    Ok(())
}

/// The main session's own pending asks and lens asks, once her conversation moved to another session: gone, never answered.
pub fn gone_tool_asks(db: &Db, main_session: &str) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE asks SET state=? WHERE session=? AND kind IN (?,?) AND state=?",
        rusqlite::params![
            AskState::Gone.as_str(),
            main_session,
            AskKind::Tool.as_str(),
            AskKind::Lens.as_str(),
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
