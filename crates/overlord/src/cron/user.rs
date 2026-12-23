//! User schedules: a `crons` row whose action is [`SCHEDULE_ACTION`], each firing dispatching a ticket (`cron::dispatch`).
//! Every other row is a system row, changed only by the `cron` verbs and Settings → Schedules.
//!
//! Authorship: a caller with no claimed session (the panel, the user's shell, a token) is the user ([`Author::User`]).
//! A session's add or edit leaves the schedule paused with `proposed_by` naming it; only the user enables it (a resume,
//! or an add or edit with `enabled`), which clears `proposed_by`. A session's resume or run is refused while
//! `proposed_by` is set; it may pause or remove. Every verb here refuses a system row.

use std::sync::{Arc, Mutex};

use overlord_core::exec::Exec;
use overlord_core::json::{repr, stringify};
use overlord_core::state::iso;
use overlord_core::{Env, Error};
use overlord_db::Db;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use super::index::{next_runs, publish_change, run_now as fire_now};
use super::row::{
    COLUMNS, CronDbRow, SCHEDULE_INCARNATION_PATH, ensure_schedule_incarnation, find_row,
    new_schedule_incarnation,
};
use super::scheduler::FireDeps;
use super::trigger::trigger;
use crate::locks::lock;
use crate::profile::Profile;
use crate::role_models::{RoleCatalog, RoleLaunch};
use crate::session_files::session::SessionModel;
use crate::store::workspaces::{assert_workspace, read_workspace};
use crate::swarm::dispatch::ticket_repo;
use crate::swarm::models::{check_launch_choice, check_launch_selector};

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

/// The role a schedule dispatches to when none is given.
pub const DEFAULT_PROFILE: &str = "worker";

/// A user schedule's `args`: what each firing dispatches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleArgs {
    pub title: String,
    /// The ticket role (`crate::roles::ticket_role`): `worker`, `documentalist` or a custom role of the workspace.
    pub profile: String,
    /// The legacy selector/label; `None`: the role's model at run time (the workspace's default).
    pub model: Option<String>,
    /// What a successful save resolved; missing from older rows and jobs with only a legacy selector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_choice: Option<SessionModel>,
    pub prompt: String,
    /// The clone each run's ticket works in, resolved when the schedule was written (`check_repo`); `None`: the
    /// workspace's repository. Absent from the rows written before schedules named one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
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
    /// The ticket role it dispatches to: `worker`, `documentalist` or a custom role (`role_list`).
    pub profile: String,
    /// The legacy selector/label; `null`: the role's model at run time.
    #[schema(required = true)]
    pub model: Option<String>,
    /// The exact model and effort when already resolved at save time.
    #[serde(rename = "modelChoice", skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub model_choice: Option<SessionModel>,
    pub prompt: String,
    /// The clone each run's ticket works in (its path); `null`: the workspace's repository.
    #[schema(required = true)]
    pub repo: Option<String>,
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
    /// The name a schedule's `profile` holds.
    pub id: String,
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
    pub profile: String,
    pub model: Option<String>,
    pub prompt: String,
    /// A path, `owner/name` or a clone's name, as `dispatch --repo` takes it; `None` or empty: the workspace's.
    pub repo: Option<String>,
    /// The user's choice; an agent's schedule is paused whatever it says.
    pub enabled: bool,
}

/// Where a schedule's repository is looked up: the clones under the code roots of `env`, read through `exec` (git).
#[derive(Clone, Copy)]
pub struct RepoLookup<'a> {
    pub exec: &'a dyn Exec,
    pub env: &'a Env,
}

impl std::fmt::Debug for RepoLookup<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RepoLookup").finish_non_exhaustive()
    }
}

/// What an edit changes: each `Some` field replaces the stored one. `model: Some(None)` goes back to the role's model,
/// `repo: Some(None)` (or empty) to the workspace's repository.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScheduleChange {
    pub title: Option<String>,
    pub schedule: Option<String>,
    pub profile: Option<String>,
    pub model: Option<Option<String>>,
    pub prompt: Option<String>,
    pub repo: Option<Option<String>>,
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
fn check_model(model: Option<&str>) -> Result<Option<&str>, Error> {
    let Some(model) = model.map(str::trim).filter(|m| !m.is_empty()) else {
        return Ok(None);
    };
    if model.contains(char::is_whitespace) || !model.contains('/') {
        return Err(Error::refused(format!(
            "model {} is not a provider/id, e.g. mimic/claude-opus-5-5",
            repr(model)
        )));
    }
    Ok(Some(model))
}

/// Resolve legacy input once; preserve its spelling for old clients but never reparse it at dispatch.
async fn resolve_model(
    env: &Env,
    model: Option<&str>,
    exact: Option<&SessionModel>,
) -> Result<(Option<String>, Option<SessionModel>), Error> {
    if let Some(choice) = exact {
        check_launch_choice(env, choice).await?;
        return Ok((Some(choice.label()), Some(choice.clone())));
    }
    let Some(selector) = check_model(model)? else {
        return Ok((None, None));
    };
    let choice = check_launch_selector(env, selector).await?;
    Ok((Some(selector.to_owned()), Some(choice)))
}

/// What a schedule's repository is resolved from, read under the db lock; [`RepoAsk::resolve`] runs `git` without it.
struct RepoAsk {
    /// The built-in the schedule's role runs on: whether it needs a repository.
    profile: Profile,
    /// The workspace's directory: its repository when the schedule names none.
    cwd: Option<String>,
    /// The repo given, trimmed; `None` for none or blank.
    given: Option<String>,
}

impl RepoAsk {
    /// Refused for an unknown role.
    fn read(db: &Db, key: &str, profile: &str, given: Option<&str>) -> Result<RepoAsk, Error> {
        Ok(RepoAsk {
            profile: crate::roles::ticket_role(db, key, profile)?.profile,
            cwd: read_workspace(db, key)?.cwd,
            given: given
                .map(str::trim)
                .filter(|r| !r.is_empty())
                .map(str::to_owned),
        })
    }

    /// The repository the schedule stores: the given clone's path, resolved now so a bad repo is refused when the
    /// schedule is written rather than at its first run, and a run never re-reads a name a new clone made ambiguous.
    /// `None` when none is given. Refused, in a dispatch's own words (`ticket_repo`), for a repo that names no clone
    /// or several, and for a delivering role (the worker) given none in a workspace whose directory is no repository.
    fn resolve(&self, repos: RepoLookup<'_>, key: &str) -> Result<Option<String>, Error> {
        let repo = ticket_repo(
            repos.exec,
            repos.env,
            key,
            self.cwd.as_deref(),
            self.given.as_deref(),
            self.profile,
        )?;
        Ok(self.given.as_ref().map(|_| repo))
    }
}

/// Refused when the workspace already has a row `name`.
fn check_free(db: &Db, key: &str, name: &str) -> Result<(), Error> {
    let Some(taken) = find_row(db, key, name)? else {
        return Ok(());
    };
    let what = if taken.action == SCHEDULE_ACTION {
        "a schedule"
    } else {
        "a system schedule"
    };
    Err(Error::refused(format!(
        "{what} named {name} already exists: pick another name"
    )))
}

/// A user schedule's row, refused when it is a system row, 404 when the workspace has no row `name`.
pub(crate) fn user_row(db: &Db, key: &str, name: &str) -> Result<CronDbRow, Error> {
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

fn stored_args(args: &ScheduleArgs, incarnation: i64) -> Result<String, Error> {
    #[derive(Serialize)]
    struct StoredArgs<'a> {
        #[serde(flatten)]
        args: &'a ScheduleArgs,
        #[serde(rename = "_schedule_incarnation")]
        incarnation: i64,
    }
    Ok(stringify(&serde_json::to_value(StoredArgs {
        args,
        incarnation,
    })?))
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

/// Record one run of `name` at `ts`, keeping its newest [`RUNS_KEPT`]. Nothing unless the firing's row still owns it.
pub(crate) fn record_run(
    db: &Db,
    key: &str,
    name: &str,
    incarnation: i64,
    ts: f64,
    outcome: &RunOutcome,
) -> Result<(), Error> {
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
    db.tx(|conn| -> Result<(), Error> {
        let added = conn.execute(
            "INSERT INTO schedule_runs (workspace, name, ts, status, ticket, session, error)
             SELECT workspace, name, ?3, ?4, ?5, ?6, ?7 FROM crons
              WHERE workspace=?1 AND name=?2 AND action=?8
                AND CASE WHEN json_valid(args) THEN json_type(args, ?9)='integer'
                    AND json_extract(args, ?9)=?10 END",
            rusqlite::params![key, name, ts, status.name(), ticket, session, error, SCHEDULE_ACTION, SCHEDULE_INCARNATION_PATH, incarnation],
        )?;
        if added == 0 {
            return Ok(());
        }
        conn.execute(
            "DELETE FROM schedule_runs WHERE workspace=?1 AND name=?2 AND id NOT IN (
               SELECT id FROM schedule_runs WHERE workspace=?1 AND name=?2 ORDER BY ts DESC, id DESC LIMIT ?3)",
            rusqlite::params![key, name, RUNS_KEPT],
        )?;
        Ok(())
    })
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
        model_choice: args.model_choice,
        prompt: args.prompt,
        repo: args.repo,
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

/// A built-in ticket profile's label and description in the schedules picker.
fn builtin_label_about(p: Profile) -> (String, String) {
    let about = crate::roles::builtin_description(p);
    let mut label = p.name().to_owned();
    if let Some(first) = label.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    let mut about = format!("{about}.");
    if let Some(first) = about.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    (label, about)
}

/// The roles a schedule can dispatch to (the built-in ticket profiles, then the workspace's custom roles), each with
/// the model a schedule without its own runs on now.
pub(crate) async fn roles(
    env: &Env,
    db: &Mutex<Db>,
    key: &str,
) -> Result<Vec<ScheduleRole>, Error> {
    let drafts = {
        let db = lock(db);
        crate::roles::ticket_role_names(&db, key)?
            .into_iter()
            .map(|name| {
                let role = crate::roles::ticket_role(&db, key, &name)?;
                let (label, about) = match &role.custom {
                    Some(c) => (c.name.clone(), c.description.clone()),
                    None => builtin_label_about(role.profile),
                };
                let (model, launch) = match role.model() {
                    Some(model) => (Some(model.to_owned()), None),
                    None => (None, Some(RoleLaunch::read(&db, key, role.profile)?)),
                };
                Ok::<_, Error>((name, label, about, model, launch))
            })
            .collect::<Result<Vec<_>, _>>()?
    };
    let catalog =
        RoleCatalog::for_previews(env, drafts.iter().filter_map(|draft| draft.4.as_ref())).await;
    Ok(drafts
        .into_iter()
        .map(|(id, label, about, model, launch)| ScheduleRole {
            id,
            label,
            about,
            default_model: model.unwrap_or_else(|| {
                match launch.map(|launch| launch.choice(&catalog)) {
                    Some(Ok(Some(choice))) => choice.label(),
                    Some(Err(_)) => "unavailable".to_owned(),
                    Some(Ok(None)) | None => "the agent's default".to_owned(),
                }
            }),
        })
        .collect())
}

/// `(enabled, proposed_by)` a write by `who` leaves: the user's choice, else paused and proposed by the session.
fn authored(who: &Author, enabled: bool) -> (bool, Option<&str>) {
    match who {
        Author::User => (enabled, None),
        Author::Agent(session) => (false, Some(session.as_str())),
    }
}

/// Add a schedule. Refused in this order: unknown workspace, bad title, bad or taken name, bad cron, unknown role,
/// bad repository (`RepoAsk::resolve`), bad model, empty prompt. The db is not locked while `git` resolves the
/// repository or while OMP lists its models.
pub async fn add(
    db: &Mutex<Db>,
    repos: RepoLookup<'_>,
    key: &str,
    draft: &ScheduleDraft,
    who: &Author,
    now: f64,
) -> Result<UserSchedule, Error> {
    add_with_model_choice(db, repos, key, draft, None, who, now).await
}

/// As [`add`], but when given an exact pair, take it instead of the legacy selector.
pub(crate) async fn add_with_model_choice(
    db: &Mutex<Db>,
    repos: RepoLookup<'_>,
    key: &str,
    draft: &ScheduleDraft,
    model_choice: Option<&SessionModel>,
    who: &Author,
    now: f64,
) -> Result<UserSchedule, Error> {
    let (title, name, ask) = {
        let db = lock(db);
        assert_workspace(&db, key)?;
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
        check_free(&db, key, &name)?;
        trigger(&draft.schedule)?;
        let ask = RepoAsk::read(&db, key, &draft.profile, draft.repo.as_deref())?;
        (title, name, ask)
    };
    let repo = ask.resolve(repos, key)?;
    let (model, model_choice) =
        resolve_model(repos.env, draft.model.as_deref(), model_choice).await?;
    let args = ScheduleArgs {
        title: title.to_owned(),
        profile: draft.profile.clone(),
        model,
        model_choice,
        prompt: draft.prompt.clone(),
        repo,
    };
    check_prompt(&args.prompt)?;
    let (enabled, proposer) = authored(who, draft.enabled);
    let db = lock(db);
    db.tx(|conn| -> Result<(), Error> {
        // Taken during validation: refused as before, never a constraint error.
        check_free(&db, key, &name)?;
        let incarnation = new_schedule_incarnation(&db, key, &name)?;
        let args = stored_args(&args, incarnation)?;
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
        )?;
        Ok(())
    })?;
    show(&db, key, &name)
}

/// `args` with the edit's role and repository applied: what the repository check reads.
fn edited_args(mut args: ScheduleArgs, change: &ScheduleChange) -> ScheduleArgs {
    if let Some(profile) = &change.profile {
        args.profile.clone_from(profile);
    }
    if let Some(repo) = &change.repo {
        args.repo.clone_from(repo);
    }
    args
}

/// Change a schedule; its name stays. An agent's edit pauses it until the user enables it. Its role and repository
/// are checked again whatever changed (`RepoAsk`). The db is not locked while `git` resolves the repository or while
/// OMP lists its models. Editing another field does not require the unchanged model's provider to still be connected.
pub async fn edit(
    db: &Mutex<Db>,
    repos: RepoLookup<'_>,
    key: &str,
    name: &str,
    change: &ScheduleChange,
    who: &Author,
    now: f64,
) -> Result<UserSchedule, Error> {
    edit_with_model_choice(db, repos, key, name, (change, None), who, now).await
}

/// As [`edit`], but an exact pair takes precedence over the legacy selector, including on an equal label.
pub(crate) async fn edit_with_model_choice(
    db: &Mutex<Db>,
    repos: RepoLookup<'_>,
    key: &str,
    name: &str,
    (change, exact): (&ScheduleChange, Option<&SessionModel>),
    who: &Author,
    now: f64,
) -> Result<UserSchedule, Error> {
    let (incarnation, validated, ask) = {
        let db = lock(db);
        db.tx(|_| -> Result<_, Error> {
            let row = user_row(&db, key, name)?;
            let validated = edited_args(args_of(&row)?, change);
            let ask = RepoAsk::read(&db, key, &validated.profile, validated.repo.as_deref())?;
            let incarnation = ensure_schedule_incarnation(&db, &row)?;
            Ok((incarnation, validated, ask))
        })?
    };
    if let Some(title) = &change.title {
        check_title(title)?;
    }
    if let Some(schedule) = &change.schedule {
        trigger(schedule)?;
    }
    let resolved = ask.resolve(repos, key)?;
    let model = change.model.as_ref().map(|model| model.as_deref());
    let changing_model = match exact {
        Some(choice) => validated.model_choice.as_ref() != Some(choice),
        None => model.is_some_and(|model| model.map(str::trim) != validated.model.as_deref()),
    };
    let model = if changing_model {
        Some(resolve_model(repos.env, model.flatten(), exact).await?)
    } else {
        None
    };
    if let Some(prompt) = &change.prompt {
        check_prompt(prompt)?;
    }
    let db = lock(db);
    db.tx(|conn| -> Result<(), Error> {
        let changed = || {
            Error::refused(format!(
                "schedule {name} changed while its repository was being resolved: edit it again"
            ))
        };
        // Same incarnation, current fields: a pause, resume or compatible edit made meanwhile stays.
        let row = user_row(&db, key, name)?;
        if row.schedule_incarnation != Some(incarnation) {
            return Err(changed());
        }
        let mut args = edited_args(args_of(&row)?, change);
        if (&args.profile, &args.repo) != (&validated.profile, &validated.repo) {
            return Err(changed());
        }
        args.repo = resolved;
        if let Some(title) = &change.title {
            check_title(title)?.clone_into(&mut args.title);
        }
        if let Some((model, choice)) = model {
            args.model = model;
            args.model_choice = choice;
        }
        if let Some(prompt) = &change.prompt {
            args.prompt.clone_from(prompt);
        }
        let schedule = change
            .schedule
            .as_deref()
            .map_or(row.schedule.as_str(), str::trim);
        let args = stored_args(&args, incarnation)?;
        let (enabled, proposer) = match who {
            Author::User => match change.enabled {
                Some(true) => (true, None),
                Some(false) => (false, proposed_by(&db, key, name)?),
                None => (row.enabled, proposed_by(&db, key, name)?),
            },
            Author::Agent(session) => (false, Some(session.clone())),
        };
        conn.execute(
            "UPDATE crons SET schedule=?, args=?, enabled=?, proposed_by=?, updated_ts=? WHERE workspace=? AND name=?",
            rusqlite::params![schedule, args, i64::from(enabled), proposer, now, key, name],
        )?;
        publish_change(&db, key, name)?;
        Ok(())
    })?;
    show(&db, key, name)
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
