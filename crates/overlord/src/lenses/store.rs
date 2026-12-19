//! A lens: HTML a session sets with `lens set` (an id, a title, a `body` or a [`super::templates`] template with its
//! fields, an optional refresh script), kept per workspace in `lenses` and drawn by a host: the dashboard (`placement`
//! `dashboard`, placed through the layout store under the ref `lens:<id>`) or one session's chat (`chat`). Its refresh
//! script is a probe of purpose `lens` named `lens:<id>`, reviewed by the main session exactly like a custom condition
//! before it runs ([`super::refresh`]); its last good output is what the lens shows, `body` until then.

use overlord_core::Error;
use overlord_core::json::js_trim;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, Row, params};
use serde::Serialize;
use serde_json::{Map, Value};
use utoipa::ToSchema;

use super::questions::{self, LENS_TEMPLATE, Question};
use super::rules::{MAX_BODY, MAX_TITLE, is_lens_id, js_len};
use super::templates;
use crate::caller::profile_in;
use crate::config::stored::stored_value;
use crate::idleness::cases::{Interpreter, interpreter_of};
use crate::plugins::lint::lint_lens_html;
use crate::profile::Profile;
use crate::store::asks::{self, AskState};
use crate::store::blockers::{self, NewProbe, ProbePurpose, ProbeState};
use crate::store::sessions::main_name;

/// The probe name of lens `id`'s refresh script is this and the id.
pub const PROBE_PREFIX: &str = "lens:";
/// The shortest refresh interval, in seconds.
pub const EVERY_MIN_S: i64 = 30;
/// The longest refresh interval, in seconds.
pub const EVERY_MAX_S: i64 = 86_400;
/// The interval a script runs at when `every` is not given.
pub const EVERY_DEFAULT_S: i64 = 300;
/// How many dashboard lenses a workspace holds.
pub const MAX_DASHBOARD: usize = 50;

/// The switch that lets a worker's sessions set dashboard lenses; the main session always may.
pub const WORKER_SETTING: &str = "sessions.lenses.worker";
/// The switch that lets a documentalist's sessions set dashboard lenses.
pub const DOCUMENTALIST_SETTING: &str = "sessions.lenses.documentalist";

/// Where a lens is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum LensPlacement {
    /// A card on the user's dashboard.
    Dashboard,
    /// In one session's chat.
    Chat,
}

impl LensPlacement {
    pub const fn as_str(self) -> &'static str {
        match self {
            LensPlacement::Dashboard => "dashboard",
            LensPlacement::Chat => "chat",
        }
    }

    pub fn parse(s: &str) -> Result<LensPlacement, Error> {
        match s {
            "dashboard" => Ok(LensPlacement::Dashboard),
            "chat" => Ok(LensPlacement::Chat),
            other => Err(Error::refused(format!(
                "`{other}` is no placement: dashboard or chat"
            ))),
        }
    }
}

/// The switch of `profile`'s sessions for dashboard lenses; none for a role that never sets one.
pub const fn setting_of(profile: Profile) -> Option<&'static str> {
    match profile {
        Profile::Worker => Some(WORKER_SETTING),
        Profile::Documentalist => Some(DOCUMENTALIST_SETTING),
        Profile::Lead | Profile::Orchestrator => None,
    }
}

/// Refused unless `session` may set or remove a lens of `placement` in workspace `key` shown to `target` (a chat
/// lens's session). The main session always may. A chat lens is any session's in its own chat. A dashboard lens is a
/// worker's or documentalist's while its role's switch is on; the refusal names the switch.
pub fn check_writer(
    db: &Db,
    key: &str,
    session: &str,
    placement: LensPlacement,
    target: Option<&str>,
) -> Result<(), Error> {
    let Some((profile, main)) = profile_in(db, key, session)? else {
        return Err(Error::refused(format!(
            "{session} is no session of this workspace"
        )));
    };
    if main {
        return Ok(());
    }
    let main_session = main_name(db, key)?;
    if placement == LensPlacement::Chat {
        return if target == Some(session) {
            Ok(())
        } else {
            Err(Error::refused(format!(
                "a session sets lenses in its own chat only: leave `session` out, or ask {main_session}"
            )))
        };
    }
    let Some(setting) = setting_of(profile) else {
        return Err(Error::refused(format!(
            "a {} session sets no dashboard lens: ask {main_session}",
            profile.name()
        )));
    };
    if stored_value(db, key, setting)? == "on" {
        return Ok(());
    }
    Err(Error::refused(format!(
        "dashboard lenses are the main session's while `{setting}` is off (Settings → Roles): ask {main_session} to set it, or the user to turn the switch on"
    )))
}

/// `every` as seconds: `<n>s`, `<n>m` or `<n>h`, from 30s to 24h.
pub fn parse_every(text: &str) -> Result<i64, Error> {
    let text = text.trim();
    let refused = || {
        Error::refused(format!(
            "`{text}` is no refresh interval: `every` is <n>s, <n>m or <n>h, from 30s to 24h, like 5m"
        ))
    };
    let unit = match text.chars().last() {
        Some('s') => 1,
        Some('m') => 60,
        Some('h') => 3_600,
        _ => return Err(refused()),
    };
    let n: i64 = text
        .get(..text.len() - 1)
        .and_then(|n| n.parse().ok())
        .ok_or_else(refused)?;
    match n.checked_mul(unit) {
        Some(s) if (EVERY_MIN_S..=EVERY_MAX_S).contains(&s) => Ok(s),
        _ => Err(refused()),
    }
}

/// A refresh script as `lens set` gives it.
#[derive(Debug, Clone, Copy)]
pub struct NewScript<'a> {
    pub script: &'a str,
    /// One sentence of what its output shows, read by its reviewer.
    pub description: &'a str,
    pub every_s: i64,
    /// The author keeps a shell script after the nudge toward Python or Bun.
    pub shell: bool,
}

/// A lens as `lens set` gives it: it replaces any lens of the same id whole. `body` and `template` are exclusive; a
/// template's `fields` render its first HTML, and with a script each run's output is its fields.
#[derive(Debug, Clone, Copy)]
pub struct NewLens<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub placement: LensPlacement,
    /// The chat a `chat` lens shows in; none for the dashboard.
    pub session: Option<&'a str>,
    pub body: Option<&'a str>,
    pub template: Option<&'a str>,
    pub fields: Option<&'a Map<String, Value>>,
    pub script: Option<NewScript<'a>>,
}

/// What `lens set` says to a lens that asks: a lens only shows; `question` asks.
pub const LENS_NEVER_ASKS: &str = "a lens never asks the user: ask with `question` (templates go, choice, multi, value, draft, done), and keep lenses for what you show";

/// Advisory style notes for `html`: each says what breaks the design system and what would fit. Never a refusal;
/// the lens is stored and shown regardless ([`lint_lens_html`]).
pub fn lint_notes(html: &str) -> Vec<String> {
    lint_lens_html(html)
        .into_iter()
        .map(|f| format!("{}: {}; {}", f.rule, f.message, f.fix))
        .collect()
}

/// `script` with an interpreter line: one that has a `#!` line is returned as is; else bun for TypeScript or
/// JavaScript text, python3 otherwise (shell is never inferred: it needs its own `#!` and `shell`).
pub fn with_interpreter_line(script: &str) -> std::borrow::Cow<'_, str> {
    if script.starts_with("#!") {
        return script.into();
    }
    let js = [
        "console.log",
        "const ",
        "let ",
        "=>",
        "await ",
        "require(",
        "process.",
        "ovlGet",
        "fetch(",
    ]
    .iter()
    .any(|m| script.contains(m))
        && !script.contains("ovl_get")
        && !script.contains("def ");
    let line = if js {
        "#!/usr/bin/env bun"
    } else {
        "#!/usr/bin/env python3"
    };
    format!("{line}\n{script}").into()
}

/// Why `lens` is not stored, naming the fix; `None` when it is. The id, title and body follow the lens rule; style is never
/// refused ([`lint_notes`]), and a lens never asks ([`LENS_NEVER_ASKS`]).
pub fn lens_problem(lens: &NewLens<'_>) -> Option<String> {
    if matches!(lens.template, Some("decision" | LENS_TEMPLATE)) {
        return Some(LENS_NEVER_ASKS.to_owned());
    }
    if !is_lens_id(lens.id) {
        return Some(format!(
            "the id `{}` is not kebab-case: use lowercase words joined by dashes, at most 64 characters",
            lens.id
        ));
    }
    let title = js_trim(lens.title);
    if title.is_empty() || title.contains('\n') {
        return Some("the lens has no title: give it one line of 1 to 120 characters".to_owned());
    }
    if js_len(title) > MAX_TITLE {
        return Some(format!(
            "the title is over {MAX_TITLE} characters: shorten it and put the rest in the body"
        ));
    }
    if (lens.placement == LensPlacement::Chat) != lens.session.is_some() {
        return Some("a chat lens names its session, a dashboard lens none".to_owned());
    }
    if lens.body.is_some() && lens.template.is_some() {
        return Some("give `body` or `template` with its `fields`, not both".to_owned());
    }
    if lens.fields.is_some() && lens.template.is_none() {
        return Some("`fields` go with a `template`: name it".to_owned());
    }
    if let Some(name) = lens.template {
        if templates::template(name).is_none() {
            return Some(format!(
                "no lens template `{name}`: the templates are {}",
                templates::names()
            ));
        }
        if lens.fields.is_none() && lens.script.is_none() {
            return Some(format!(
                "template `{name}` needs its `fields`, or a `script` that prints them"
            ));
        }
    }
    if lens.body.is_some_and(|b| js_len(b) > MAX_BODY) {
        return Some(format!(
            "the body is over {MAX_BODY} characters: cut it, and inline no large image"
        ));
    }
    match lens.script {
        None if lens.template.is_none() && lens.body.is_none_or(|b| js_trim(b).is_empty()) => Some(
            "a lens shows a `body`, a `template` with its `fields`, or a `script`'s output: give one".to_owned(),
        ),
        None => None,
        Some(script) => {
            match interpreter_of(script.script) {
                Ok(Interpreter::Bash | Interpreter::Sh) if !script.shell => {
                    return Some(
                        "write the script in Python or Bun, not shell: start it with #!/usr/bin/env python3 or #!/usr/bin/env bun, read OVERLORD_URL and OVERLORD_TOKEN, and print the HTML (or the template's fields as JSON); keep a shell script only with a reason, passing `shell: true`"
                            .to_owned(),
                    );
                }
                Ok(_) => {}
                Err(e) => return Some(e.message().to_owned()),
            }
            let description = js_trim(script.description);
            if description.is_empty() || description.contains('\n') {
                return Some(
                    "a script needs a `description`: one sentence of what its output shows, for its reviewer"
                        .to_owned(),
                );
            }
            (!(EVERY_MIN_S..=EVERY_MAX_S).contains(&script.every_s))
                .then(|| "`every` is from 30s to 24h".to_owned())
        }
    }
}

/// A stored lens.
#[derive(Debug, Clone, PartialEq)]
pub struct LensRow {
    pub id: String,
    pub placement: LensPlacement,
    pub session: Option<String>,
    pub title: String,
    pub template: Option<String>,
    pub body: Option<String>,
    /// Its script's interval; none for a lens without a script.
    pub every_s: Option<i64>,
    /// Its script's last good output, rendered.
    pub shown: Option<String>,
    pub shown_ts: Option<f64>,
    /// Its script's last failure, cleared by a good run.
    pub error: Option<String>,
    /// When its script last ran, well or not.
    pub run_ts: Option<f64>,
    pub set_by: String,
    pub set_ts: f64,
    /// When it was first set; setting it again keeps it.
    pub created_ts: f64,
}

impl LensRow {
    /// Whether it is a question's lens ([`set_question`]), which only `question` revises.
    pub fn is_question(&self) -> bool {
        self.template.as_deref() == Some(LENS_TEMPLATE)
    }
}

const COLUMNS: &str = "id, placement, session, title, template, body, every_s, shown, shown_ts, error, run_ts, set_by, set_ts, created_ts";

fn row_of(r: &Row<'_>) -> rusqlite::Result<LensRow> {
    let placement: String = r.get(1)?;
    Ok(LensRow {
        id: r.get(0)?,
        placement: if placement == "chat" {
            LensPlacement::Chat
        } else {
            LensPlacement::Dashboard
        },
        session: r.get(2)?,
        title: r.get(3)?,
        template: r.get(4)?,
        body: r.get(5)?,
        every_s: r.get(6)?,
        shown: r.get(7)?,
        shown_ts: r.get(8)?,
        error: r.get(9)?,
        run_ts: r.get(10)?,
        set_by: r.get(11)?,
        set_ts: r.get(12)?,
        created_ts: r.get(13)?,
    })
}

/// The probe name of lens `id`'s refresh script.
pub fn probe_name(id: &str) -> String {
    format!("{PROBE_PREFIX}{id}")
}

/// Lens `id`, if workspace `key` has it.
pub fn get(db: &Db, key: &str, id: &str) -> Result<Option<LensRow>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!("SELECT {COLUMNS} FROM lenses WHERE workspace=?1 AND id=?2"),
            params![key, id],
            row_of,
        )
        .optional()?)
}

/// Which lenses a read wants: all, or those of one placement, or of one chat.
#[derive(Debug, Clone, Copy, Default)]
pub struct Filter<'a> {
    pub placement: Option<LensPlacement>,
    pub session: Option<&'a str>,
}

/// Workspace `key`'s lenses `filter` keeps, oldest first.
pub fn all(db: &Db, key: &str, filter: Filter<'_>) -> Result<Vec<LensRow>, Error> {
    let conn = db.conn();
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM lenses WHERE workspace=?1 AND (?2 IS NULL OR placement=?2) AND (?3 IS NULL OR session=?3)
         ORDER BY created_ts, id"
    ))?;
    let rows = stmt.query_map(
        params![
            key,
            filter.placement.map(LensPlacement::as_str),
            filter.session
        ],
        row_of,
    )?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Store `lens` in place of any lens of its id, set by `by`. A template's fields are rendered into its body. A script
/// that is new or changed waits for its review again and what it showed is dropped; the same script keeps its verdict
/// and its last output. Answers whether the script now waits for a review. Refused with [`lens_problem`]'s words, past
/// [`MAX_DASHBOARD`] dashboard lenses, and for an id another placement or chat holds.
pub fn set(db: &Db, key: &str, lens: &NewLens<'_>, by: &str, now: f64) -> Result<bool, Error> {
    if let Some(problem) = lens_problem(lens) {
        return Err(Error::refused(problem));
    }
    let body = match (lens.template, lens.fields) {
        (Some(name), Some(fields)) => {
            let html = templates::render(name, fields)?;
            if js_len(&html) > MAX_BODY {
                return Err(Error::refused(format!(
                    "template `{name}` renders over {MAX_BODY} characters: pass fewer fields"
                )));
            }
            Some(html)
        }
        _ => lens.body.map(str::to_owned),
    };
    let probe = probe_name(lens.id);
    db.atomically(|| -> Result<bool, Error> {
        let old = get(db, key, lens.id)?;
        if old.as_ref().is_some_and(LensRow::is_question) {
            return Err(Error::refused(format!(
                "the id `{}` is a question: revise it with `question`, or pick another id for a lens",
                lens.id
            )));
        }
        if let Some(old) = &old
            && (old.placement != lens.placement || old.session.as_deref() != lens.session)
        {
            return Err(Error::refused(format!(
                "the id `{}` is a lens of {}: pick another id",
                lens.id,
                old.session
                    .as_deref()
                    .map_or_else(|| "the dashboard".to_owned(), |s| format!("{s}'s chat"))
            )));
        }
        if old.is_none()
            && lens.placement == LensPlacement::Dashboard
            && all(
                db,
                key,
                Filter {
                    placement: Some(LensPlacement::Dashboard),
                    session: None,
                },
            )?
            .len()
                >= MAX_DASHBOARD
        {
            return Err(Error::refused(format!(
                "the dashboard holds {MAX_DASHBOARD} lenses: remove one (`lens_remove`) before adding another"
            )));
        }
        let old_script = blockers::probe(db, key, &probe)?.map(|p| p.script);
        let pending = if let Some(script) = lens.script {
            blockers::put_lens_probe(
                db,
                key,
                &NewProbe {
                    name: &probe,
                    title: js_trim(lens.title),
                    description: js_trim(script.description),
                    script: script.script,
                    params: &[],
                },
                by,
                now,
            )?
        } else {
            blockers::remove_probe(db, key, &probe)?;
            false
        };
        let kept = lens
            .script
            .is_some_and(|s| old_script.as_deref() == Some(s.script))
            && old.as_ref().is_some_and(|o| o.template.as_deref() == lens.template);
        db.conn().execute(
            "INSERT INTO lenses (workspace, id, placement, session, title, template, body, every_s, set_by, set_ts, created_ts)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)
             ON CONFLICT (workspace, id) DO UPDATE SET title=excluded.title, template=excluded.template,
               body=excluded.body, every_s=excluded.every_s, set_by=excluded.set_by, set_ts=excluded.set_ts,
               shown=CASE WHEN ?11 THEN shown END, shown_ts=CASE WHEN ?11 THEN shown_ts END,
               error=CASE WHEN ?11 THEN error END, run_ts=CASE WHEN ?11 THEN run_ts END",
            params![
                key,
                lens.id,
                lens.placement.as_str(),
                lens.session,
                js_trim(lens.title),
                lens.template,
                body,
                lens.script.map(|s| s.every_s),
                by,
                now,
                kept
            ],
        )?;
        Ok(pending)
    })
}

/// Ask the user `q` as `session`: its chat lens (template [`LENS_TEMPLATE`], its body the question's read-only render)
/// and its ask ([`asks::raise_question`]), together. The same id revises the open card in place. Answers the ask's row.
/// Refused for an id an informational lens or another session's question holds, and as `raise_question` refuses.
pub fn set_question(
    db: &Db,
    key: &str,
    session: &str,
    q: &Question,
    urgent: Option<&str>,
    now: f64,
) -> Result<i64, Error> {
    let body = questions::render_html(q);
    db.atomically(|| -> Result<i64, Error> {
        if let Some(old) = get(db, key, &q.id)?
            && (!old.is_question() || old.session.as_deref() != Some(session))
        {
            return Err(Error::refused(format!(
                "the id `{}` is {}: pick another id",
                q.id,
                if old.is_question() {
                    "another session's question".to_owned()
                } else {
                    format!(
                        "a lens of {}",
                        old.session
                            .as_deref()
                            .map_or_else(|| "the dashboard".to_owned(), |s| format!("{s}'s chat"))
                    )
                }
            )));
        }
        let row = asks::raise_question(db, key, session, q, urgent, now)?;
        db.conn().execute(
            "INSERT INTO lenses (workspace, id, placement, session, title, template, body, every_s, set_by, set_ts, created_ts)
             VALUES (?1, ?2, 'chat', ?3, ?4, ?5, ?6, NULL, ?3, ?7, ?7)
             ON CONFLICT (workspace, id) DO UPDATE SET title=excluded.title, body=excluded.body, set_ts=excluded.set_ts",
            params![key, q.id, session, q.title, LENS_TEMPLATE, body, now],
        )?;
        Ok(row)
    })
}

/// Remove lens `id` and its script; false when workspace `key` has no such lens. Its open review closes by itself, and
/// so does its open ask. Its egress hosts and secret consents go with it: a later lens of the same id asks again.
pub fn remove(db: &Db, key: &str, id: &str, now: f64) -> Result<bool, Error> {
    db.atomically(|| -> Result<bool, Error> {
        blockers::remove_probe(db, key, &probe_name(id))?;
        crate::egress::store::forget_owner(db, key, &crate::egress::Owner::Lens(id.to_owned()))?;
        if let Some(old) = get(db, key, id)?
            && old.is_question()
            && let Some(session) = old.session
        {
            asks::withdraw_question(db, &session, id, now)?;
        }
        let gone = db.conn().execute(
            "DELETE FROM lenses WHERE workspace=?1 AND id=?2",
            params![key, id],
        )?;
        Ok(gone == 1)
    })
}

/// What a script's run left: the HTML to show, or why it failed.
pub fn record_run(
    db: &Db,
    key: &str,
    id: &str,
    run: Result<&str, &str>,
    now: f64,
) -> Result<(), Error> {
    match run {
        Ok(html) => db.conn().execute(
            "UPDATE lenses SET shown=?3, shown_ts=?4, error=NULL, run_ts=?4 WHERE workspace=?1 AND id=?2",
            params![key, id, html, now],
        )?,
        Err(why) => db.conn().execute(
            "UPDATE lenses SET error=?3, run_ts=?4 WHERE workspace=?1 AND id=?2",
            params![key, id, why, now],
        )?,
    };
    Ok(())
}

/// A lens whose script is due: its id, the script its reviewer accepted, and the template its output fills.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueRun {
    pub id: String,
    pub script: String,
    pub template: Option<String>,
}

/// Workspace `key`'s lenses whose accepted script has not run for its interval at `now`, the longest waiting first.
pub fn due(db: &Db, key: &str, now: f64) -> Result<Vec<DueRun>, Error> {
    let conn = db.conn();
    let mut stmt = conn.prepare(
        "SELECT v.id, p.script, v.template FROM lenses v
         JOIN probes p ON p.workspace = v.workspace AND p.name = ?2 || v.id
         WHERE v.workspace = ?1 AND v.every_s IS NOT NULL AND p.purpose = 'lens' AND p.state = 'accepted'
           AND (v.run_ts IS NULL OR v.run_ts + v.every_s <= ?3)
         ORDER BY ifnull(v.run_ts, 0), v.id",
    )?;
    let rows = stmt.query_map(params![key, PROBE_PREFIX, now], |r| {
        Ok(DueRun {
            id: r.get(0)?,
            script: r.get(1)?,
            template: r.get(2)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Where a lens's refresh script stands.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct LensScript {
    /// Seconds between runs.
    pub every_s: i64,
    /// `pending` until the main session reads it; only an `accepted` script runs.
    #[schema(value_type = String, example = "accepted")]
    pub review: &'static str,
    /// The reviewer's reasons, when rejected.
    #[schema(required = true)]
    pub reasons: Option<String>,
    /// When it last ran well.
    #[schema(required = true)]
    pub refreshed_ts: Option<f64>,
    /// Its last run's failure (exit code or timeout, and its output's tail); none after a good run.
    #[schema(required = true)]
    pub error: Option<String>,
}

/// A lens as its hosts draw it and `lens list` shows it.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct Lens {
    pub id: String,
    pub placement: LensPlacement,
    /// The chat a `chat` lens shows in; none on the dashboard.
    #[schema(required = true)]
    pub session: Option<String>,
    pub title: String,
    /// The template that renders it, when one does.
    #[schema(required = true)]
    pub template: Option<String>,
    /// What to draw now, in the sandboxed lens frame: the script's last good output, else the body; none before
    /// either exists.
    #[schema(required = true)]
    pub html: Option<String>,
    #[schema(required = true)]
    pub script: Option<LensScript>,
    /// The question it asks, for a question's lens (`question`); none for every other lens, which only shows.
    #[schema(required = true)]
    pub question: Option<LensQuestion>,
    /// Who set it: a session's name, or the user.
    pub set_by: String,
    pub set_ts: f64,
    /// When it was first set (epoch s); setting it again keeps it. A chat draws a chat lens no `lens_set` call of its
    /// transcript anchors (one set from a shell or a script) at this point of the conversation.
    pub created_ts: f64,
}

/// A question's lens: the question as its asker set it last, and where its ask stands.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct LensQuestion {
    /// The asks row, which `POST /api/asks/{row}/answer` answers.
    pub row: i64,
    pub state: QuestionState,
    pub question: Question,
    /// What the user sent, once answered.
    #[schema(required = true, value_type = Option<Object>)]
    pub answer: Option<Map<String, Value>>,
    /// Why its asker marked it urgent; none when it is not.
    #[schema(required = true)]
    pub urgent: Option<String>,
}

/// How a question stands: waiting, answered, dismissed by the user, withdrawn or replaced by its asker (`superseded`),
/// or `gone` (its ticket closed, or its session moved on).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum QuestionState {
    Open,
    Answered,
    Dismissed,
    Superseded,
    Gone,
}

impl QuestionState {
    fn of(state: AskState) -> QuestionState {
        match state {
            AskState::Pending => QuestionState::Open,
            AskState::Answered => QuestionState::Answered,
            AskState::Cancelled => QuestionState::Dismissed,
            AskState::Superseded => QuestionState::Superseded,
            AskState::Gone => QuestionState::Gone,
        }
    }
}

/// Lenses of a workspace.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct Lenses {
    pub lenses: Vec<Lens>,
}

/// `row` as it is shown, its script's review read from its probe.
pub fn lens(db: &Db, key: &str, row: LensRow) -> Result<Lens, Error> {
    let question = match row.session.as_deref() {
        Some(session) if row.is_question() => asks::latest_question(db, session, &row.id)?
            .and_then(|a| {
                Some(LensQuestion {
                    question: a.question()?,
                    row: a.id,
                    state: QuestionState::of(a.state),
                    answer: a
                        .answer
                        .as_deref()
                        .and_then(|t| serde_json::from_str(t).ok()),
                    urgent: a.urgent,
                })
            }),
        _ => None,
    };
    let script = match row.every_s {
        None => None,
        Some(every_s) => {
            let probe = blockers::probe(db, key, &probe_name(&row.id))?
                .filter(|p| p.purpose == ProbePurpose::Lens);
            Some(LensScript {
                every_s,
                review: probe
                    .as_ref()
                    .map_or(ProbeState::Pending, |p| p.state)
                    .as_str(),
                reasons: probe.and_then(|p| p.reasons),
                refreshed_ts: row.shown_ts,
                error: row.error,
            })
        }
    };
    Ok(Lens {
        question,
        html: row.shown.or(row.body),
        id: row.id,
        placement: row.placement,
        session: row.session,
        title: row.title,
        template: row.template,
        script,
        set_by: row.set_by,
        set_ts: row.set_ts,
        created_ts: row.created_ts,
    })
}

/// Workspace `key`'s lenses `filter` keeps, as shown.
pub fn lenses(db: &Db, key: &str, filter: Filter<'_>) -> Result<Lenses, Error> {
    let lenses = all(db, key, filter)?
        .into_iter()
        .map(|row| lens(db, key, row))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Lenses { lenses })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use overlord_db::testdb;
    use serde_json::json;

    const KEY: &str = "/test/lenses";
    const T0: f64 = 1_800_000_000.0;
    const SCRIPT: &str = "#!/usr/bin/env python3\nprint('<p>3 deploys</p>')";

    fn world() -> Db {
        let db = testdb();
        init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
        db
    }

    fn plain<'a>(id: &'a str, body: &'a str) -> NewLens<'a> {
        NewLens {
            id,
            title: "Deploys",
            placement: LensPlacement::Dashboard,
            session: None,
            body: Some(body),
            template: None,
            fields: None,
            script: None,
        }
    }

    fn scripted(script: &str) -> NewLens<'_> {
        NewLens {
            body: Some("<p>…</p>"),
            script: Some(NewScript {
                script,
                description: "This week's deploys.",
                every_s: 60,
                shell: false,
            }),
            ..plain("deploys", "")
        }
    }

    fn dashboard(db: &Db) -> Vec<Lens> {
        lenses(
            db,
            KEY,
            Filter {
                placement: Some(LensPlacement::Dashboard),
                session: None,
            },
        )
        .unwrap()
        .lenses
    }

    #[test]
    fn a_lens_is_created_then_replaced_by_its_id_and_removed() {
        let db = world();
        assert!(!set(&db, KEY, &plain("deploys", "<p>1</p>"), "Ann", T0).unwrap());
        set(&db, KEY, &plain("notes", "<p>n</p>"), "Ann", T0 + 1.0).unwrap();
        set(&db, KEY, &plain("deploys", "<p>2</p>"), "Bob", T0 + 2.0).unwrap();
        let shown: Vec<(String, Option<String>, String)> = dashboard(&db)
            .into_iter()
            .map(|v| (v.id, v.html, v.set_by))
            .collect();
        assert_eq!(
            shown,
            [
                ("deploys".into(), Some("<p>2</p>".into()), "Bob".into()),
                ("notes".into(), Some("<p>n</p>".into()), "Ann".into())
            ],
            "a set by id replaces the lens in its place"
        );
        assert!(remove(&db, KEY, "deploys", T0).unwrap());
        assert!(!remove(&db, KEY, "deploys", T0).unwrap());
        assert_eq!(dashboard(&db).len(), 1);
    }

    #[test]
    fn a_chat_lens_is_read_by_its_session_and_its_id_is_not_another_placement_s() {
        let db = world();
        let chat = NewLens {
            placement: LensPlacement::Chat,
            session: Some("Ann"),
            ..plain("note", "<p>hi</p>")
        };
        set(&db, KEY, &chat, "Ann", T0).unwrap();
        set(&db, KEY, &plain("board", "<p/>"), "Lead", T0).unwrap();
        let ann = lenses(
            &db,
            KEY,
            Filter {
                placement: Some(LensPlacement::Chat),
                session: Some("Ann"),
            },
        )
        .unwrap()
        .lenses;
        assert_eq!(ann.len(), 1);
        assert_eq!(ann[0].session.as_deref(), Some("Ann"));
        assert_eq!(dashboard(&db).len(), 1);
        let e = set(&db, KEY, &plain("note", "<p/>"), "Lead", T0).unwrap_err();
        assert!(e.message().contains("Ann's chat"), "{}", e.message());
    }

    #[test]
    fn a_template_renders_its_fields_and_a_script_s_output_through_it() {
        let db = world();
        let fields = json!({"value": 3, "label": "deploys"});
        let lens = NewLens {
            body: None,
            template: Some("stat"),
            fields: fields.as_object(),
            ..plain("deploys", "")
        };
        set(&db, KEY, &lens, "Ann", T0).unwrap();
        let html = dashboard(&db)[0].html.clone().unwrap();
        assert!(html.contains("ov-stat-count\">3<"), "{html}");
        let bad = json!({"value": 3});
        let e = set(
            &db,
            KEY,
            &NewLens {
                fields: bad.as_object(),
                ..lens
            },
            "Ann",
            T0,
        )
        .unwrap_err();
        assert!(
            e.message().contains("`label` is missing"),
            "{}",
            e.message()
        );
        let both = NewLens {
            body: Some("<p/>"),
            ..lens
        };
        assert!(lens_problem(&both).unwrap().contains("not both"));
    }

    #[test]
    fn a_script_runs_only_once_accepted_and_shows_its_last_good_output() {
        let db = world();
        assert!(set(&db, KEY, &scripted(SCRIPT), "Ann", T0).unwrap());
        let v = dashboard(&db).remove(0);
        assert_eq!(v.html.as_deref(), Some("<p>…</p>"));
        assert_eq!(v.script.as_ref().unwrap().review, "pending");
        assert!(due(&db, KEY, T0).unwrap().is_empty(), "pending never runs");
        let probe = probe_name("deploys");
        blockers::review_probe(&db, KEY, &probe, true, None, "Rev", T0).unwrap();
        assert_eq!(
            due(&db, KEY, T0).unwrap(),
            [DueRun {
                id: "deploys".into(),
                script: SCRIPT.into(),
                template: None,
            }]
        );
        record_run(&db, KEY, "deploys", Ok("<p>3 deploys</p>"), T0 + 1.0).unwrap();
        assert_eq!(due(&db, KEY, T0 + 30.0).unwrap().len(), 0);
        assert_eq!(due(&db, KEY, T0 + 61.0).unwrap().len(), 1);
        record_run(&db, KEY, "deploys", Err("exit 2: boom"), T0 + 61.0).unwrap();
        let v = dashboard(&db).remove(0);
        assert_eq!(
            v.html.as_deref(),
            Some("<p>3 deploys</p>"),
            "a failure keeps the last good output"
        );
        let script = v.script.unwrap();
        assert_eq!(
            (script.review, script.error.as_deref()),
            ("accepted", Some("exit 2: boom"))
        );

        // The same script set again keeps its verdict and output; another one is reviewed again and shows the body.
        assert!(!set(&db, KEY, &scripted(SCRIPT), "Ann", T0 + 70.0).unwrap());
        assert_eq!(dashboard(&db)[0].html.as_deref(), Some("<p>3 deploys</p>"));
        assert!(
            set(
                &db,
                KEY,
                &scripted("#!/usr/bin/env python3\nprint('<p>other</p>')"),
                "Ann",
                T0 + 80.0
            )
            .unwrap()
        );
        let v = dashboard(&db).remove(0);
        assert_eq!(v.html.as_deref(), Some("<p>…</p>"));
        assert_eq!(v.script.as_ref().unwrap().review, "pending");
        assert_eq!(v.script.unwrap().error, None);

        assert!(remove(&db, KEY, "deploys", T0).unwrap());
        assert!(
            blockers::probe(&db, KEY, &probe).unwrap().is_none(),
            "the script goes with its lens"
        );
    }

    #[test]
    fn a_script_is_never_a_close_condition() {
        let db = world();
        set(&db, KEY, &scripted(SCRIPT), "Ann", T0).unwrap();
        assert_eq!(
            crate::conditions::watch::lookup(&db, KEY, &probe_name("deploys")).unwrap(),
            None
        );
    }

    #[test]
    fn a_lens_is_refused_for_what_the_lens_rule_refuses() {
        let refused = |lens: NewLens<'_>| lens_problem(&lens).unwrap();
        assert!(refused(plain("Not Kebab", "<p/>")).contains("kebab-case"));
        assert!(
            refused(NewLens {
                title: " ",
                ..plain("a", "<p/>")
            })
            .contains("no title")
        );
        let long = "t".repeat(121);
        assert!(
            refused(NewLens {
                title: &long,
                ..plain("a", "<p/>")
            })
            .contains("over 120")
        );
        let huge = "x".repeat(MAX_BODY + 1);
        assert!(refused(plain("a", &huge)).contains("over 65536"));
        assert!(
            refused(NewLens {
                body: None,
                ..plain("a", "")
            })
            .contains("give one")
        );
        assert!(
            refused(NewLens {
                placement: LensPlacement::Chat,
                ..plain("a", "<p/>")
            })
            .contains("names its session")
        );
        let bad_script = NewLens {
            script: Some(NewScript {
                script: "echo hi",
                description: "d",
                every_s: 60,
                shell: false,
            }),
            ..plain("a", "<p/>")
        };
        assert!(
            lens_problem(&bad_script).is_some(),
            "a script needs its #! line"
        );
        let shell = NewLens {
            script: Some(NewScript {
                script: "#!/bin/sh\necho hi",
                description: "d",
                every_s: 60,
                shell: false,
            }),
            ..plain("a", "<p/>")
        };
        assert!(
            lens_problem(&shell)
                .unwrap()
                .contains("Python or Bun, not shell")
        );
        let kept = NewLens {
            script: Some(NewScript {
                script: "#!/bin/sh\necho hi",
                description: "d",
                every_s: 60,
                shell: true,
            }),
            ..plain("a", "<p/>")
        };
        assert_eq!(
            lens_problem(&kept),
            None,
            "a shell script kept on purpose runs"
        );
        let undescribed = NewLens {
            script: Some(NewScript {
                script: SCRIPT,
                description: "",
                every_s: 60,
                shell: false,
            }),
            ..plain("a", "<p/>")
        };
        assert!(refused(undescribed).contains("description"));
        assert_eq!(lens_problem(&plain("a", "<p/>")), None);
    }

    #[test]
    fn every_is_thirty_seconds_to_a_day() {
        assert_eq!(parse_every("30s").unwrap(), 30);
        assert_eq!(parse_every(" 5m ").unwrap(), 300);
        assert_eq!(parse_every("24h").unwrap(), 86_400);
        for bad in ["29s", "25h", "5", "m", "-1m", "1d", ""] {
            assert!(parse_every(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_dashboard_holds_at_most_fifty_lenses() {
        let db = world();
        let ids: Vec<String> = (0..MAX_DASHBOARD).map(|n| format!("i{n}")).collect();
        for id in &ids {
            set(&db, KEY, &plain(id, "<p/>"), "Ann", T0).unwrap();
        }
        let e = set(&db, KEY, &plain("one-more", "<p/>"), "Ann", T0).unwrap_err();
        assert!(e.message().contains("remove one"), "{}", e.message());
        set(&db, KEY, &plain("i0", "<p>again</p>"), "Ann", T0).unwrap();
    }

    #[test]
    fn a_body_with_raw_style_is_stored_and_noted_never_refused() {
        let raw = "<p style=\"color:#ff0000; padding: 13px\">x</p><style>p { color: #fff }</style>";
        assert_eq!(lens_problem(&plain("a", raw)), None);
        set(&world(), KEY, &plain("a", raw), "Ann", T0).unwrap();
        let notes = lint_notes(raw);
        assert!(notes.iter().any(|n| n.contains("var(--")), "{notes:?}");
        assert!(notes.iter().any(|n| n.contains("13px")), "{notes:?}");
        assert_eq!(lint_notes("<p>ok</p>").len(), 0);
    }

    #[test]
    fn a_script_output_with_raw_style_is_shown() {
        let bad = "<p style=\"color:#ff0000\">x</p>";
        let ended = |stdout: &str| {
            crate::lenses::refresh::html_of(
                crate::idleness::probes::ScriptEnd::Exited {
                    code: Some(0),
                    stdout: stdout.to_owned(),
                    stderr: String::new(),
                },
                None,
            )
        };
        assert_eq!(ended(bad).unwrap(), bad);
    }

    #[test]
    fn a_script_without_a_shebang_gets_one_inferred() {
        assert_eq!(
            with_interpreter_line("print(ovl_get('/api/x'))"),
            "#!/usr/bin/env python3\nprint(ovl_get('/api/x'))"
        );
        assert!(
            with_interpreter_line("const r = await ovlGet('/x');")
                .starts_with("#!/usr/bin/env bun\n")
        );
        assert_eq!(with_interpreter_line("#!/bin/sh\necho"), "#!/bin/sh\necho");
    }

    fn go(id: &str, title: &str) -> Question {
        Question {
            id: id.to_owned(),
            title: title.to_owned(),
            context: vec!["PR #257 is green".to_owned()],
            recommendation: None,
            kind: questions::QuestionKind::Go {
                sets_going: "the release".to_owned(),
                reversal: "a revert".to_owned(),
            },
        }
    }

    fn lens_of(db: &Db, id: &str) -> Option<Lens> {
        lenses(db, KEY, Filter::default())
            .unwrap()
            .lenses
            .into_iter()
            .find(|l| l.id == id)
    }

    #[test]
    fn a_question_lens_is_read_with_its_question_open_then_answered_then_asked_again() {
        let db = world();
        let row = set_question(
            &db,
            KEY,
            "Lead",
            &go("ship", "Ship 13.2?"),
            Some(" now "),
            T0,
        )
        .unwrap();
        let lens = lens_of(&db, "ship").unwrap();
        assert_eq!(
            (
                lens.placement,
                lens.session.as_deref(),
                lens.template.as_deref()
            ),
            (LensPlacement::Chat, Some("Lead"), Some(LENS_TEMPLATE))
        );
        assert!(lens.html.unwrap().contains("Ship 13.2?"));
        let q = lens.question.unwrap();
        assert_eq!(
            (q.row, q.state, q.question, q.answer, q.urgent.as_deref()),
            (
                row,
                QuestionState::Open,
                go("ship", "Ship 13.2?"),
                None,
                Some("now")
            )
        );
        // The same id while open revises the card in place.
        assert_eq!(
            set_question(
                &db,
                KEY,
                "Lead",
                &go("ship", "Ship 13.2.1?"),
                None,
                T0 + 1.0
            )
            .unwrap(),
            row
        );
        let lens = lens_of(&db, "ship").unwrap();
        assert_eq!(lens.title, "Ship 13.2.1?");
        assert_eq!(lens.question.unwrap().question.title, "Ship 13.2.1?");

        asks::settle_ask(
            &db,
            row,
            AskState::Answered,
            Some(r#"{"action":"go"}"#),
            Some("user"),
            T0 + 2.0,
        )
        .unwrap();
        let q = lens_of(&db, "ship").unwrap().question.unwrap();
        assert_eq!(
            (q.row, q.state, q.answer),
            (
                row,
                QuestionState::Answered,
                json!({"action": "go"}).as_object().cloned()
            )
        );
        // Asked again once answered: a new card state, open.
        let again =
            set_question(&db, KEY, "Lead", &go("ship", "Ship 13.3?"), None, T0 + 3.0).unwrap();
        assert_ne!(again, row);
        let q = lens_of(&db, "ship").unwrap().question.unwrap();
        assert_eq!(
            (q.row, q.state, q.answer),
            (again, QuestionState::Open, None)
        );
    }

    #[test]
    fn a_question_s_id_is_no_lens_s_and_a_lens_s_id_no_question_s() {
        let db = world();
        set_question(&db, KEY, "Lead", &go("ship", "Ship?"), None, T0).unwrap();
        let chat = NewLens {
            placement: LensPlacement::Chat,
            session: Some("Lead"),
            ..plain("ship", "<p>shown</p>")
        };
        let e = set(&db, KEY, &chat, "Lead", T0 + 1.0).unwrap_err();
        assert!(e.message().contains("is a question"), "{}", e.message());
        assert_eq!(
            lens_of(&db, "ship").unwrap().template.as_deref(),
            Some(LENS_TEMPLATE),
            "a refused set leaves the question"
        );
        set(&db, KEY, &plain("board", "<p/>"), "Lead", T0).unwrap();
        let e = set_question(&db, KEY, "Lead", &go("board", "Board?"), None, T0).unwrap_err();
        assert!(
            e.message().contains("a lens of the dashboard"),
            "{}",
            e.message()
        );
        assert_eq!(asks::latest_question(&db, "Lead", "board").unwrap(), None);
    }

    #[test]
    fn removing_a_question_lens_withdraws_its_open_question() {
        let db = world();
        let row = set_question(&db, KEY, "Lead", &go("ship", "Ship?"), None, T0).unwrap();
        assert!(remove(&db, KEY, "ship", T0 + 1.0).unwrap());
        assert_eq!(get(&db, KEY, "ship").unwrap(), None);
        let ask = asks::ask_of(&db, row).unwrap().unwrap();
        assert_eq!(
            (ask.state, ask.outcome()),
            (AskState::Superseded, "superseded")
        );
    }

    #[test]
    fn a_lens_set_with_the_decision_or_question_template_is_refused_toward_question() {
        let db = world();
        let fields = json!({});
        for template in ["decision", LENS_TEMPLATE] {
            let lens = NewLens {
                body: None,
                template: Some(template),
                fields: fields.as_object(),
                ..plain("ask", "")
            };
            assert_eq!(
                lens_problem(&lens).as_deref(),
                Some(LENS_NEVER_ASKS),
                "{template}"
            );
            let e = set(&db, KEY, &lens, "Lead", T0).unwrap_err();
            assert_eq!(e.message(), LENS_NEVER_ASKS, "{template}");
        }
        assert_eq!(get(&db, KEY, "ask").unwrap(), None);
    }
}
