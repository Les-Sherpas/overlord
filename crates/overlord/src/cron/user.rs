//! User schedules: a `crons` row whose action is [`SCHEDULE_ACTION`], each firing dispatching a ticket (`cron::dispatch`).
//! Every other row is a system row, changed only by the `cron` verbs and Settings → Schedules.
//!
//! Authorship: a caller with no claimed session (the panel, the user's shell, a token) is the user ([`Author::User`]).
//! A session's add or edit leaves the schedule paused with `proposed_by` naming it; only the user enables it (a resume,
//! or an add or edit with `enabled`), which clears `proposed_by`. A session's resume or run is refused while
//! `proposed_by` is set; it may pause or remove. Every verb here refuses a system row.

use std::sync::{Arc, Mutex};

use overlord_core::Error;
use overlord_core::json::{repr, stringify};
use overlord_core::state::iso;
use overlord_db::Db;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use super::index::{next_runs, publish_change, run_now as fire_now};
use super::row::{COLUMNS, CronDbRow, find_row};
use super::scheduler::FireDeps;
use super::trigger::trigger;
use crate::locks::lock;
use crate::profile::Profile;
use crate::store::workspaces::assert_workspace;

/// The job a user schedule's firing queues.
pub const SCHEDULE_ACTION: &str = "schedule.dispatch";
/// The longest title a schedule takes (the ticket's title is cut to `tickets::TITLE_MAX`).
pub const TITLE_MAX: usize = 80;
/// The longest schedule name: the ticket slug adds `-YYYYMMDD-HHMM` and a collision suffix.
pub const NAME_MAX: usize = 40;
/// Runs kept per schedule; an insert deletes the older ones.
pub const RUNS_KEPT: i64 = 50;
/// Runs a listing carries per schedule, newest first.
pub const RUNS_LISTED: i64 = 20;

/// Who adds or changes a schedule: the user, or the named session (an agent), whose writes wait for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Author {
    User,
    Agent(String),
}

impl Author {
    /// The session a caller claims, else the user.
    pub fn of(claimed_session: Option<String>) -> Author {
        claimed_session.map_or(Author::User, Author::Agent)
    }
}

/// The profile of the session a schedule's ticket is dispatched to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ScheduleProfile {
    Worker,
    Documentalist,
}

impl ScheduleProfile {
    pub const ALL: [ScheduleProfile; 2] = [ScheduleProfile::Worker, ScheduleProfile::Documentalist];

    pub const fn profile(self) -> Profile {
        match self {
            ScheduleProfile::Worker => Profile::Worker,
            ScheduleProfile::Documentalist => Profile::Documentalist,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            ScheduleProfile::Worker => "worker",
            ScheduleProfile::Documentalist => "documentalist",
        }
    }

    /// `worker` or `documentalist`; refused otherwise.
    pub fn parse(text: &str) -> Result<ScheduleProfile, Error> {
        ScheduleProfile::ALL
            .into_iter()
            .find(|p| p.name() == text)
            .ok_or_else(|| {
                Error::refused(format!(
                    "no schedule profile {}: worker (changes code, through a pull request) or documentalist (reports, research, no pull request)",
                    repr(text)
                ))
            })
    }

    const fn about(self) -> &'static str {
        match self {
            ScheduleProfile::Worker => {
                "Changes code: a worktree, a branch and a pull request through the merge queue."
            }
            ScheduleProfile::Documentalist => "Reports, research, documents: no pull request.",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            ScheduleProfile::Worker => "Worker",
            ScheduleProfile::Documentalist => "Documentalist",
        }
    }
}

/// A user schedule's `args`: what each firing dispatches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleArgs {
    pub title: String,
    pub profile: ScheduleProfile,
    /// `None`: the role's model at run time (the workspace's default).
    pub model: Option<String>,
    pub prompt: String,
}

/// How one run of a schedule ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ScheduleRunStatus {
    Dispatched,
    Failed,
}

impl ScheduleRunStatus {
    const fn name(self) -> &'static str {
        match self {
            ScheduleRunStatus::Dispatched => "dispatched",
            ScheduleRunStatus::Failed => "failed",
        }
    }
}

/// One run of a schedule: the ticket and session it dispatched, or why it failed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct ScheduleRun {
    pub id: i64,
    /// When it ran (ISO).
    pub at: String,
    pub status: ScheduleRunStatus,
    #[schema(required = true)]
    pub ticket: Option<String>,
    #[schema(required = true)]
    pub session: Option<String>,
    #[schema(required = true)]
    pub error: Option<String>,
}

/// A user schedule as the panel, the CLI and the tools show it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct UserSchedule {
    pub name: String,
    pub title: String,
    /// The crontab expression, Europe/Paris.
    pub schedule: String,
    pub profile: ScheduleProfile,
    /// `null`: the role's model at run time.
    #[schema(required = true)]
    pub model: Option<String>,
    pub prompt: String,
    pub enabled: bool,
    /// The session whose add or edit waits for the user to enable it.
    #[schema(required = true)]
    pub proposed_by: Option<String>,
    pub created: String,
    pub updated: String,
    #[schema(required = true)]
    pub last_run: Option<String>,
    /// When it fires next (ISO, Europe/Paris); `null` while paused.
    #[schema(required = true)]
    pub next_run: Option<String>,
    /// Newest first.
    pub runs: Vec<ScheduleRun>,
}

/// A role a schedule can dispatch to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ScheduleRole {
    pub id: ScheduleProfile,
    pub label: String,
    pub about: String,
    /// The model a schedule with no model of its own runs on now.
    pub default_model: String,
}

/// What a new schedule or a whole edit carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleDraft {
    pub title: String,
    /// `None`: slugified from the title.
    pub name: Option<String>,
    pub schedule: String,
    pub profile: ScheduleProfile,
    pub model: Option<String>,
    pub prompt: String,
    /// The user's choice; an agent's schedule is paused whatever it says.
    pub enabled: bool,
}

/// What an edit changes: each `Some` field replaces the stored one. `model: Some(None)` goes back to the role's model.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScheduleChange {
    pub title: Option<String>,
    pub schedule: Option<String>,
    pub profile: Option<ScheduleProfile>,
    pub model: Option<Option<String>>,
    pub prompt: Option<String>,
    /// The user's choice; `None` keeps the row's state. Ignored for an agent, whose edit pauses the row.
    pub enabled: Option<bool>,
}

/// `text` as a schedule name: lower case, ASCII letters and digits, each other run a single `-` (common Latin accents
/// folded first), cut to [`NAME_MAX`].
pub fn slugify(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        let c = fold(c);
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let mut slug: String = out.trim_end_matches('-').chars().take(NAME_MAX).collect();
    while slug.ends_with('-') {
        slug.pop();
    }
    slug
}

fn fold(c: char) -> char {
    match c {
        'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' => 'a',
        'ç' => 'c',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'î' | 'ï' | 'í' | 'ì' => 'i',
        'ô' | 'ö' | 'ó' | 'ò' | 'õ' => 'o',
        'ù' | 'û' | 'ü' | 'ú' => 'u',
        'ÿ' | 'ý' => 'y',
        'ñ' => 'n',
        other => other,
    }
}

/// Refused unless `name` is `^[a-z0-9][a-z0-9-]{0,39}$`.
fn check_name(name: &str) -> Result<(), Error> {
    let mut chars = name.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let rest_ok = chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if first_ok && rest_ok && name.len() <= NAME_MAX {
        return Ok(());
    }
    Err(Error::refused(format!(
        "schedule name {}: lower-case letters, digits and '-', starting with a letter or digit, at most {NAME_MAX} characters",
        repr(name)
    )))
}

fn check_title(title: &str) -> Result<&str, Error> {
    let title = title.trim();
    if title.is_empty() {
        return Err(Error::refused("a schedule needs a title"));
    }
    let n = title.chars().count();
    if n > TITLE_MAX {
        return Err(Error::refused(format!(
            "the title is {n} characters, the limit is {TITLE_MAX}"
        )));
    }
    Ok(title)
}

fn check_prompt(prompt: &str) -> Result<(), Error> {
    if prompt.trim().is_empty() {
        return Err(Error::refused(
            "a schedule needs a prompt: what each run's ticket asks",
        ));
    }
    Ok(())
}

/// A model is a spaceless `provider/id`, an effort suffix allowed (`mimic/claude-opus-5-5:high`); empty is none.
fn check_model(model: Option<&str>) -> Result<Option<String>, Error> {
    let Some(model) = model.map(str::trim).filter(|m| !m.is_empty()) else {
        return Ok(None);
    };
    if model.contains(char::is_whitespace) || !model.contains('/') {
        return Err(Error::refused(format!(
            "model {} is not a provider/id, e.g. mimic/claude-opus-5-5",
            repr(model)
        )));
    }
    Ok(Some(model.to_owned()))
}

/// A user schedule's row, refused when it is a system row, 404 when the workspace has no row `name`.
fn user_row(db: &Db, key: &str, name: &str) -> Result<CronDbRow, Error> {
    assert_workspace(db, key)?;
    let row = find_row(db, key, name)?.ok_or_else(|| {
        Error::NotFound(format!(
            "no schedule {} in workspace {}",
            repr(name),
            repr(key)
        ))
    })?;
    if row.action != SCHEDULE_ACTION {
        return Err(system_row(name));
    }
    Ok(row)
}

/// The refusal for a system row named to a schedule verb.
pub fn system_row(name: &str) -> Error {
    Error::refused(format!(
        "{name} is a system schedule: change it in Settings → Schedules"
    ))
}

/// Whether the workspace's row `name` is a user schedule.
pub fn is_user_row(db: &Db, key: &str, name: &str) -> Result<bool, Error> {
    Ok(find_row(db, key, name)?.is_some_and(|r| r.action == SCHEDULE_ACTION))
}

fn proposed_by(db: &Db, key: &str, name: &str) -> Result<Option<String>, Error> {
    Ok(db.conn().query_row(
        "SELECT proposed_by FROM crons WHERE workspace=? AND name=?",
        [key, name],
        |r| r.get(0),
    )?)
}

/// Refused for an agent while the row waits for the user.
fn not_awaiting_user(db: &Db, key: &str, name: &str, who: &Author) -> Result<(), Error> {
    if let Author::Agent(session) = who
        && let Some(by) = proposed_by(db, key, name)?
    {
        return Err(Error::refused(format!(
            "schedule {name} was proposed by {by} and waits for the user to enable it in Schedules (you are {session})"
        )));
    }
    Ok(())
}

fn args_of(row: &CronDbRow) -> Result<ScheduleArgs, Error> {
    serde_json::from_str(&row.args).map_err(|e| {
        Error::internal(format!(
            "schedule {}: its args are no schedule: {e}",
            row.name
        ))
    })
}

/// The schedule's last [`RUNS_LISTED`] runs (or `limit`), newest first.
pub fn runs(db: &Db, key: &str, name: &str, limit: i64) -> Result<Vec<ScheduleRun>, Error> {
    let mut stmt = db.conn().prepare_cached(
        "SELECT id, ts, status, ticket, session, error FROM schedule_runs
          WHERE workspace=? AND name=? ORDER BY ts DESC, id DESC LIMIT ?",
    )?;
    let rows = stmt
        .query_map(rusqlite::params![key, name, limit], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, f64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .map(|(id, ts, status, ticket, session, error)| ScheduleRun {
            id,
            at: iso(Some(ts)).unwrap_or_default(),
            status: if status == "dispatched" {
                ScheduleRunStatus::Dispatched
            } else {
                ScheduleRunStatus::Failed
            },
            ticket,
            session,
            error,
        })
        .collect())
}

/// What one run did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunOutcome {
    Dispatched { ticket: String, session: String },
    Failed { error: String },
}

/// Record one run of `name` at `ts`, keeping its newest [`RUNS_KEPT`]. Nothing when the row is gone since it fired.
pub fn record_run(
    db: &Db,
    key: &str,
    name: &str,
    ts: f64,
    outcome: &RunOutcome,
) -> Result<(), Error> {
    if find_row(db, key, name)?.is_none() {
        return Ok(());
    }
    let (status, ticket, session, error) = match outcome {
        RunOutcome::Dispatched { ticket, session } => (
            ScheduleRunStatus::Dispatched,
            Some(ticket.as_str()),
            Some(session.as_str()),
            None,
        ),
        RunOutcome::Failed { error } => {
            (ScheduleRunStatus::Failed, None, None, Some(error.as_str()))
        }
    };
    db.tx(|conn| {
        conn.execute(
            "INSERT INTO schedule_runs (workspace, name, ts, status, ticket, session, error) VALUES (?,?,?,?,?,?,?)",
            rusqlite::params![key, name, ts, status.name(), ticket, session, error],
        )?;
        conn.execute(
            "DELETE FROM schedule_runs WHERE workspace=?1 AND name=?2 AND id NOT IN (
               SELECT id FROM schedule_runs WHERE workspace=?1 AND name=?2 ORDER BY ts DESC, id DESC LIMIT ?3)",
            rusqlite::params![key, name, RUNS_KEPT],
        )
        .map(|_| ())
    })?;
    Ok(())
}

fn view(
    db: &Db,
    row: &CronDbRow,
    next: Option<String>,
    runs_limit: i64,
) -> Result<UserSchedule, Error> {
    let args = args_of(row)?;
    Ok(UserSchedule {
        name: row.name.clone(),
        title: args.title,
        schedule: row.schedule.clone(),
        profile: args.profile,
        model: args.model,
        prompt: args.prompt,
        enabled: row.enabled,
        proposed_by: proposed_by(db, &row.workspace, &row.name)?,
        created: iso(Some(row.created_ts)).unwrap_or_default(),
        updated: iso(Some(row.updated_ts)).unwrap_or_default(),
        last_run: iso(row.last_run_ts),
        next_run: next.filter(|_| row.enabled),
        runs: runs(db, &row.workspace, &row.name, runs_limit)?,
    })
}

/// One user schedule, with its newest runs.
pub fn show(db: &Db, key: &str, name: &str) -> Result<UserSchedule, Error> {
    let row = user_row(db, key, name)?;
    let next = next_runs(db, key)?.remove(name);
    view(db, &row, next, RUNS_LISTED)
}

/// The workspace's user schedules by name, each with its newest runs.
pub fn list(db: &Db, key: &str) -> Result<Vec<UserSchedule>, Error> {
    assert_workspace(db, key)?;
    let next = next_runs(db, key)?;
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLUMNS} FROM crons WHERE workspace=? AND action=? ORDER BY name"
    ))?;
    let rows = stmt
        .query_map([key, SCHEDULE_ACTION], CronDbRow::from_sql)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.iter()
        .map(|r| view(db, r, next.get(&r.name).cloned(), RUNS_LISTED))
        .collect()
}

/// The roles a schedule can dispatch to, each with the model a schedule without its own runs on now.
pub fn roles(db: &Db, key: &str) -> Result<Vec<ScheduleRole>, Error> {
    ScheduleProfile::ALL
        .into_iter()
        .map(|p| {
            Ok(ScheduleRole {
                id: p,
                label: p.label().to_owned(),
                about: p.about().to_owned(),
                default_model: crate::role_models::launch_model(db, key, p.profile())?
                    .unwrap_or_else(|| "the agent's default".to_owned()),
            })
        })
        .collect()
}

/// `(enabled, proposed_by)` a write by `who` leaves: the user's choice, else paused and proposed by the session.
fn authored(who: &Author, enabled: bool) -> (bool, Option<&str>) {
    match who {
        Author::User => (enabled, None),
        Author::Agent(session) => (false, Some(session.as_str())),
    }
}

/// Add a schedule. Refused in this order: unknown workspace, bad title, bad or taken name, bad cron, bad model, empty
/// prompt.
pub fn add(
    db: &Db,
    key: &str,
    draft: &ScheduleDraft,
    who: &Author,
    now: f64,
) -> Result<UserSchedule, Error> {
    assert_workspace(db, key)?;
    let title = check_title(&draft.title)?;
    let given = draft
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty());
    let name = if let Some(given) = given {
        given.to_owned()
    } else {
        let slug = slugify(title);
        if slug.is_empty() {
            return Err(Error::refused(format!(
                "the title {} gives no name: pass a name (lower-case letters, digits and '-')",
                repr(title)
            )));
        }
        slug
    };
    check_name(&name)?;
    if let Some(taken) = find_row(db, key, &name)? {
        let what = if taken.action == SCHEDULE_ACTION {
            "a schedule"
        } else {
            "a system schedule"
        };
        return Err(Error::refused(format!(
            "{what} named {name} already exists: pick another name"
        )));
    }
    trigger(&draft.schedule)?;
    let args = ScheduleArgs {
        title: title.to_owned(),
        profile: draft.profile,
        model: check_model(draft.model.as_deref())?,
        prompt: draft.prompt.clone(),
    };
    check_prompt(&args.prompt)?;
    let (enabled, proposer) = authored(who, draft.enabled);
    let args = stringify(&serde_json::to_value(&args)?);
    db.tx(|conn| {
        conn.execute(
            "INSERT INTO crons (workspace, name, schedule, action, args, enabled, created_ts, updated_ts, proposed_by)
             VALUES (?,?,?,?,?,?,?,?,?)",
            rusqlite::params![
                key,
                name,
                draft.schedule.trim(),
                SCHEDULE_ACTION,
                args,
                i64::from(enabled),
                now,
                now,
                proposer
            ],
        )
        .map(|_| ())
    })?;
    publish_change(db, key, &name)?;
    show(db, key, &name)
}

/// Change a schedule; its name stays. An agent's edit pauses it until the user enables it.
pub fn edit(
    db: &Db,
    key: &str,
    name: &str,
    change: &ScheduleChange,
    who: &Author,
    now: f64,
) -> Result<UserSchedule, Error> {
    let row = user_row(db, key, name)?;
    let mut args = args_of(&row)?;
    if let Some(title) = &change.title {
        check_title(title)?.clone_into(&mut args.title);
    }
    let schedule = match &change.schedule {
        Some(schedule) => {
            trigger(schedule)?;
            schedule.trim().to_owned()
        }
        None => row.schedule.clone(),
    };
    if let Some(profile) = change.profile {
        args.profile = profile;
    }
    if let Some(model) = &change.model {
        args.model = check_model(model.as_deref())?;
    }
    if let Some(prompt) = &change.prompt {
        check_prompt(prompt)?;
        args.prompt.clone_from(prompt);
    }
    let (enabled, proposer) = match who {
        Author::User => match change.enabled {
            Some(true) => (true, None),
            Some(false) => (false, proposed_by(db, key, name)?),
            None => (row.enabled, proposed_by(db, key, name)?),
        },
        Author::Agent(session) => (false, Some(session.clone())),
    };
    let args = serde_json::to_value(&args)?;
    db.tx(|conn| {
        conn.execute(
            "UPDATE crons SET schedule=?, args=?, enabled=?, proposed_by=?, updated_ts=? WHERE workspace=? AND name=?",
            rusqlite::params![schedule, stringify(&args), i64::from(enabled), proposer, now, key, name],
        )
        .map(|_| ())
    })?;
    publish_change(db, key, name)?;
    show(db, key, name)
}

/// Pause a schedule: anyone may; a proposal stays one.
pub fn pause(db: &Db, key: &str, name: &str, now: f64) -> Result<UserSchedule, Error> {
    user_row(db, key, name)?;
    set_state(db, key, name, false, now)?;
    show(db, key, name)
}

/// Enable a schedule. The user's resume clears `proposed_by`; an agent's is refused while it is set.
pub fn resume(
    db: &Db,
    key: &str,
    name: &str,
    who: &Author,
    now: f64,
) -> Result<UserSchedule, Error> {
    user_row(db, key, name)?;
    not_awaiting_user(db, key, name, who)?;
    set_state(db, key, name, true, now)?;
    show(db, key, name)
}

fn set_state(db: &Db, key: &str, name: &str, enabled: bool, now: f64) -> Result<(), Error> {
    db.tx(|conn| {
        let sql = if enabled {
            "UPDATE crons SET enabled=1, proposed_by=NULL, updated_ts=? WHERE workspace=? AND name=?"
        } else {
            "UPDATE crons SET enabled=0, updated_ts=? WHERE workspace=? AND name=?"
        };
        conn.execute(sql, rusqlite::params![now, key, name])
            .map(|_| ())
    })?;
    publish_change(db, key, name)?;
    Ok(())
}

/// Delete a schedule and its runs: `{removed}`.
pub fn remove(db: &Db, key: &str, name: &str) -> Result<String, Error> {
    user_row(db, key, name)?;
    db.tx(|conn| {
        conn.execute(
            "DELETE FROM crons WHERE workspace=? AND name=?",
            [key, name],
        )
        .map(|_| ())
    })?;
    publish_change(db, key, name)?;
    Ok(name.to_owned())
}

/// Fire a schedule now through the scheduler's own path (`cron::index::run_now`): the schedule and the job it queued.
/// Refused while paused, and for an agent while the schedule waits for the user.
pub async fn run_now(
    db: &Arc<Mutex<Db>>,
    key: &str,
    name: &str,
    who: &Author,
    deps: &FireDeps,
) -> Result<(UserSchedule, String), Error> {
    {
        let db = lock(db);
        let row = user_row(&db, key, name)?;
        not_awaiting_user(&db, key, name, who)?;
        if !row.enabled {
            return Err(Error::refused(format!(
                "schedule {name} is paused: resume it first (schedule resume --name {name})"
            )));
        }
    }
    let fired = fire_now(db, key, name, deps).await?;
    let job = fired
        .get("job")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let schedule = show(&lock(db), key, name)?;
    Ok((schedule, job))
}
