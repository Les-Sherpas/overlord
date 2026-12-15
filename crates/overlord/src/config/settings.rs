//! Every runtime setting the workspace has, in one read, and the writes no other verb
//! covers.
//!
//! Each row says where the value lives, whether a change applies at once or waits for a restart, and the exact
//! `overlord` argv that changes it. The web settings page (layer 19) draws these rows and writes through
//! [`set_setting`] / [`unset_setting`], never a setting's file or row itself. A secret is a row with a null value, so
//! no read here ever carries one.
//!
//! The rows come in a fixed sequence of slots. Three are filled by the layer owning their data, through
//! [`register_slot`]: Schedules (11) and Scout (14); until one registers, its slot is empty.

use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError, RwLock};

use overlord_core::json::{js_trim, repr};
use overlord_core::main_only::main_only;
use overlord_core::{Env, Error};
use overlord_db::Db;

use super::daemon::{DaemonFile, DaemonRow, daemon_row, daemon_spec, write_daemon_row};
use super::own_verb::OwnVerb;
use super::panel::announce_section;
use super::prompt_rows::prompt_rows;
use super::row::{Applies, Control, PanelFlag, PromptInfo, Section, Setting, Toggle, VALUE};
use super::secret_rows::secret_rows;
use super::stored::{
    CALLABLE_NUDGE_SETTING, CALLABLE_PIN_SETTING, CAPACITY_SCALE_IN, CHAT_NOTICES, CI_RED_SETTING,
    CI_STALE_AFTER_SETTING, DOC_TTL_SETTING, DOCUMENTALIST_CLOSE_AFTER_IDLE_SETTING,
    FAILURE_PIN_EVERY_SETTING, FALLBACK_SETTING, FOOTPRINT_MODEL, IDLE_HELD_SETTING,
    IDLE_NUDGE_SETTING, INCIDENT_WINDOW_SETTING, LAVISH_KEEP_SETTING, MAIN_WAIT_REMIND_SETTING,
    MEMORY_API_MODEL, MEMORY_BACKEND, MEMORY_EMBEDDER, MEMORY_RERANK, MEMORY_SESSIONS,
    NO_TURN_RED_SETTING, NO_TURN_SETTING, NOTE_TTL_SETTING, NUDGE_WINDOW_SETTING, PANEL_INTERVAL,
    PLACEMENT_LONG_TASK_SETTING, PLACEMENT_MIN_DISK_SETTING, POOL_SIZE, PR_TTL_SETTING,
    RESUME_SETTLE_POLL_SETTING, RESUME_SETTLE_SETTING, SPAWN_BACKOFF_SETTING,
    STALL_ESCALATE_SETTING, STALL_HELD_SETTING, STALL_HUNG_SESSION_SETTING, STALL_HUNG_SETTING,
    STALL_PROGRESS_SETTING, STARVED_BACKOFF_SETTING, STUCK_SETTING, SWEEPER_ENABLED,
    SWEEPER_RECHECK_SETTING, SWEEPER_TURN_SETTING, StoredSpec, TICKET_NUDGE_SETTING,
    TICKET_TTL_SETTING, TITLES_ENABLED, TITLES_MODEL, TOOL_CALL_GRACE_SETTING, UPGRADE_AUTO,
    UPGRADE_CHANNEL, USAGE_RESET, WAIT_STALL_SETTING, WATCHER_HISTORY_SETTING, WATCHERS_ENABLED,
    WATCHERS_INTERVAL, WATCHERS_MODEL, WORKING_HELD_SETTING, forget_stored, stored_row,
    stored_spec, write_stored,
};
use super::vocab_rows::{vocab_rows, vocab_term, write_vocab};
use crate::profile::Profile;
use crate::store::workspaces::{assert_workspace, read_workspace};
use crate::vocab::{Say, TermId, Vocabulary, WordCase, vocabulary, word};

/// The slots a later layer fills with its rows, writer and unset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Slot {
    /// `crate::cron::settings`, layer 11.
    Schedules,
}

/// A write a slot validated for one id and value, applied once [`set_setting`] has read the row before it.
pub type SlotWrite = Box<dyn FnOnce(&Db, f64) -> Result<(), Error>>;

/// What a slot's layer gives the settings: its rows, the writer of the ids it owns, and their unset.
pub trait SlotSource: Send + Sync {
    /// The slot's rows, in order. Its `STORED` rows come through [`stored_row`].
    fn rows(&self, db: &Db, env: &Env, key: &str, v: &Vocabulary) -> Result<Vec<Setting>, Error>;

    /// The write of `value` to `id`, checked; none when `id` is not this slot's (the default: a read-only slot). A
    /// refusal stops the write. The slot sends any notice its write owes itself.
    fn writer(
        &self,
        _db: &Db,
        _env: &Env,
        _key: &str,
        _id: &str,
        _value: &str,
    ) -> Result<Option<SlotWrite>, Error> {
        Ok(None)
    }

    /// Give `row` its default back; false when the row is not this slot's (the default: a read-only slot).
    fn unset(&self, _db: &Db, _env: &Env, _key: &str, _row: &Setting) -> Result<bool, Error> {
        Ok(false)
    }
}

static SLOTS: RwLock<BTreeMap<Slot, Arc<dyn SlotSource>>> = RwLock::new(BTreeMap::new());

/// Fill `slot` with `source`, replacing what it held: the owning layer calls it where the process starts.
pub fn register_slot(slot: Slot, source: Arc<dyn SlotSource>) {
    SLOTS
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(slot, source);
}

fn slot(slot: Slot) -> Option<Arc<dyn SlotSource>> {
    SLOTS
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&slot)
        .cloned()
}

fn slots() -> Vec<Arc<dyn SlotSource>> {
    SLOTS
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .values()
        .cloned()
        .collect()
}

fn slot_rows(
    which: Slot,
    db: &Db,
    env: &Env,
    key: &str,
    v: &Vocabulary,
) -> Result<Vec<Setting>, Error> {
    slot(which).map_or_else(|| Ok(Vec::new()), |source| source.rows(db, env, key, v))
}

/// The settings a main-only id falls under: the page writes those itself.
fn is_direct_id(id: &str) -> bool {
    main_only(id).is_some()
}

fn argv(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

/// The Models slot: the workspace's name (drawn under Sessions), then the stored model settings: the fallback, the 429
/// watch, the reviewers' pool (drawn under Sessions), the footprint, the watchers, each role's access (drawn under
/// Roles), the navigator's titles and the memory. A role's model and effort are no row: the Roles API sets them
/// (`role_models`).
fn model_rows(db: &Db, key: &str, v: &Vocabulary) -> Result<Vec<Setting>, Error> {
    let workspace = read_workspace(db, key)?;
    let mut rows = vec![Setting {
        note: "The panel and notices show it at once.".to_owned(),
        set: Some(argv(&["rename", "--project", key, "--name", VALUE])),
        source: "workspaces.name".to_owned(),
        value: Some(workspace.name.clone().unwrap_or_default()),
        ..Setting::new(
            "workspace.name",
            Section::Sessions,
            &format!(
                "{} name",
                word(v, TermId::Workspace, Say::case(WordCase::Title))
            ),
            Applies::Live,
            Control::text(),
        )
    }];
    for id in [
        FALLBACK_SETTING,
        crate::watch429::settings::MAC_SETTING,
        crate::watch429::settings::COOLDOWN_SETTING,
        POOL_SIZE,
        IDLE_HELD_SETTING,
        WORKING_HELD_SETTING,
        FOOTPRINT_MODEL,
        SWEEPER_ENABLED,
        SWEEPER_RECHECK_SETTING,
        SWEEPER_TURN_SETTING,
        WATCHERS_ENABLED,
        WATCHERS_INTERVAL,
        WATCHERS_MODEL,
        crate::session_access::mcp_setting_id(Profile::Lead),
        crate::session_access::skills_setting_id(Profile::Lead),
        crate::browser::setting_id(Profile::Lead),
        crate::session_access::mcp_setting_id(Profile::Orchestrator),
        crate::session_access::skills_setting_id(Profile::Orchestrator),
        crate::browser::setting_id(Profile::Orchestrator),
        crate::session_access::mcp_setting_id(Profile::Sweeper),
        crate::session_access::skills_setting_id(Profile::Sweeper),
        crate::browser::setting_id(Profile::Sweeper),
        crate::session_access::mcp_setting_id(Profile::Reviewer),
        crate::session_access::skills_setting_id(Profile::Reviewer),
        crate::browser::setting_id(Profile::Reviewer),
        crate::session_access::mcp_setting_id(Profile::Worker),
        crate::session_access::skills_setting_id(Profile::Worker),
        crate::browser::setting_id(Profile::Worker),
        crate::session_access::mcp_setting_id(Profile::Documentalist),
        crate::session_access::skills_setting_id(Profile::Documentalist),
        crate::browser::setting_id(Profile::Documentalist),
        TITLES_ENABLED,
        TITLES_MODEL,
        MEMORY_BACKEND,
        MEMORY_SESSIONS,
        MEMORY_EMBEDDER,
        MEMORY_API_MODEL,
        MEMORY_RERANK,
        // The timeout policy's Sessions rows: the sweeper's failure pin, the reviewer pool's two backoffs, and the
        // watcher history. A `run_process` run's own timeouts are host-wide (the processing queue serves every
        // workspace) and sit under Capacity below.
        FAILURE_PIN_EVERY_SETTING,
        SPAWN_BACKOFF_SETTING,
        STARVED_BACKOFF_SETTING,
        WATCHER_HISTORY_SETTING,
    ] {
        rows.push(stored_row(db, key, id, v)?);
    }
    // Roles, then Models, then Sessions, each in the order pushed: the page reads its sections in sequence.
    rows.sort_by_key(|row| row.section);
    Ok(rows)
}

/// A section flag's row: an on/off toggle (the panel flips it); `config set` writes it too.
fn flag_row(db: &Db, key: &str, flag: PanelFlag, v: &Vocabulary) -> Result<Setting, Error> {
    let id = flag.id();
    let mut row = stored_row(db, key, id, v)?;
    row.set = None;
    let side = |value: &str| {
        argv(&[
            "config",
            "set",
            "--project",
            key,
            "--id",
            id,
            "--value",
            value,
        ])
    };
    row.toggle = Some(Toggle {
        enabled: row.value.as_deref() == Some("on"),
        off: side("off"),
        on: side("on"),
    });
    Ok(row)
}

fn daemon(env: &Env, key: &str, id: &str) -> Result<Setting, Error> {
    let spec = daemon_spec(id)
        .ok_or_else(|| Error::internal(format!("no daemon setting {}", repr(id))))?;
    daemon_row(env, key, spec)
}

/// `overlord config get`: every setting, in slot order.
pub fn settings(db: &Db, env: &Env, key: &str) -> Result<Vec<Setting>, Error> {
    let v = vocabulary(db, key)?;
    let stored = |id: &str| stored_row(db, key, id, &v);
    let mut rows = model_rows(db, key, &v)?;
    // The user's name sits beside the workspace's name, under Sessions.
    let after_name = rows
        .iter()
        .position(|row| row.id == "workspace.name")
        .map_or(0, |i| i + 1);
    rows.insert(after_name, stored(crate::vocab::USER_NAME_SETTING)?);
    // Mimic's address and key lead the Models section: nothing below works without them. Then the address nodes reach
    // it at, which only a central with nodes sets.
    let models = rows
        .iter()
        .position(|row| row.section == Section::Models)
        .unwrap_or(rows.len());
    rows.insert(
        models,
        daemon(env, key, crate::mimic::config::NODE_URL_ROW)?,
    );
    rows.insert(models, crate::mimic::config::key_row(env, key)?);
    rows.insert(models, daemon(env, key, crate::mimic::config::URL_ROW)?);
    // The timeout policy's Sessions and MCP login rows, whose readers hold no workspace: the RPC compaction timeout,
    // and the MCP logins pass's two clocks. They close the Sessions group and open the MCP logins one, in section
    // order before the schedules.
    rows.push(daemon(env, key, crate::config::daemon::COMPACT_TIMEOUT)?);
    rows.push(daemon(env, key, crate::config::daemon::HIBERNATE_AFTER)?);
    rows.push(daemon(env, key, crate::config::daemon::MCP_CHECK_EVERY)?);
    rows.push(daemon(env, key, crate::config::daemon::MCP_RELOAD_LIMIT)?);
    rows.extend(slot_rows(Slot::Schedules, db, env, key, &v)?);
    // Integrations: whether Vigie is on, where it answers, and what it is reached with. Its own rows (scouts, models,
    // prompts, delivery) join them when Vigie is on and answers.
    rows.push(daemon(env, key, crate::vigie::config::ENABLED_ROW)?);
    rows.push(daemon(env, key, crate::vigie::config::URL_ROW)?);
    rows.push(daemon(env, key, crate::vigie::config::HOME_ROW)?);
    rows.push(crate::vigie::config::token_row(env, key));
    rows.push(crate::vigie::config::webhook_key_row(env, key));
    rows.push(daemon(env, key, crate::config::daemon::INBOX_KEEP)?);
    rows.push(stored(CAPACITY_SCALE_IN)?);
    rows.push(stored(STALL_HUNG_SETTING)?);
    rows.push(stored(STALL_PROGRESS_SETTING)?);
    rows.push(stored(STALL_ESCALATE_SETTING)?);
    rows.push(daemon(env, key, "capacity.job-consumers")?);
    rows.push(daemon(env, key, "processes.enabled")?);
    // The timeout policy's Capacity rows: the supervisor's own clocks (the stall, the nudge and the resume), the
    // CLI's verb timeout, a node's approvals, doctor's steps and the processing queue's waits.
    for id in [
        WAIT_STALL_SETTING,
        STALL_HELD_SETTING,
        TICKET_NUDGE_SETTING,
        NO_TURN_SETTING,
        NO_TURN_RED_SETTING,
        IDLE_NUDGE_SETTING,
        NUDGE_WINDOW_SETTING,
        MAIN_WAIT_REMIND_SETTING,
        INCIDENT_WINDOW_SETTING,
        STALL_HUNG_SESSION_SETTING,
        TOOL_CALL_GRACE_SETTING,
        RESUME_SETTLE_SETTING,
        RESUME_SETTLE_POLL_SETTING,
    ] {
        rows.push(stored(id)?);
    }
    for id in [
        crate::config::daemon::VERB_TIMEOUT,
        crate::config::daemon::APPROVAL_REQUEST_TTL,
        crate::config::daemon::APPROVAL_RUN,
        crate::config::daemon::DOCTOR_STEP_TIMEOUT,
        crate::config::daemon::QUEUE_WAIT,
        crate::config::daemon::RUN,
        crate::config::daemon::RUN_MAX,
    ] {
        rows.push(daemon(env, key, id)?);
    }
    rows.push(stored(PLACEMENT_LONG_TASK_SETTING)?);
    rows.push(stored(PLACEMENT_MIN_DISK_SETTING)?);
    rows.push(stored(crate::node::replica::GENERATED_SETTING)?);
    rows.push(stored(crate::vault::route::NODE_PREFERENCE_SETTING)?);
    // `merge.auto-merge` leads the Merge section, then the user's ladders: `--admin`, then a push to a protected branch.
    rows.push(stored(crate::merge::policy::AUTO_MERGE)?);
    rows.push(stored(crate::config::stored::ADMIN_MERGE)?);
    rows.push(stored(crate::config::stored::ADMIN_MERGE_WINDOW)?);
    rows.push(stored(crate::config::stored::PROTECTED_PUSH)?);
    rows.push(stored(crate::config::stored::PROTECTED_PUSH_WINDOW)?);
    rows.push(stored(STUCK_SETTING)?);
    rows.push(stored(CI_RED_SETTING)?);
    rows.push(stored(TICKET_TTL_SETTING)?);
    // The timeout policy's Merge rows: an uncalled slot's nudge and pin, and the age at which a commit on main with
    // no status counts as no pipeline.
    rows.push(stored(CALLABLE_NUDGE_SETTING)?);
    rows.push(stored(CALLABLE_PIN_SETTING)?);
    rows.push(stored(CI_STALE_AFTER_SETTING)?);
    rows.push(stored(crate::merge::gh::IGNORED_CHECKS)?);
    for id in [
        crate::merge::policy::GITHUB_ACCOUNTS,
        crate::merge::policy::CONVENTIONAL_OWNERS,
        crate::merge::policy::DEPLOYS,
        crate::ci_main::pass::REPO_SETTING,
        crate::merge::facts::ASYNC_REPOS,
        crate::merge::facts::ASYNC_ALLOW,
        crate::merge::facts::ASYNC_PROTECTED,
        crate::merge::facts::ASYNC_MAX_LINES,
        DOCUMENTALIST_CLOSE_AFTER_IDLE_SETTING,
    ] {
        rows.push(stored(id)?);
    }
    for id in [
        "backup.target",
        "backup.workspace",
        "backup.recipient",
        "backup.identity",
    ] {
        rows.push(daemon(env, key, id)?);
    }
    rows.push(daemon(env, key, crate::config::daemon::BACKUP_KEEP)?);
    rows.extend(secret_rows(db, env)?);
    rows.push(daemon(env, key, crate::config::daemon::SECRET_COOLDOWN)?);
    rows.push(daemon(
        env,
        key,
        crate::config::daemon::SECRET_AUTHORIZATION_TTL,
    )?);
    for id in [
        "otel.enabled",
        "otel.logs",
        "otel.endpoint",
        "otel.protocol",
        "otel.service.name",
        "otel.sample_ratio",
    ] {
        rows.push(daemon(env, key, id)?);
    }
    rows.extend(vocab_rows(db, key)?);
    rows.push(stored(UPGRADE_AUTO)?);
    for id in [
        crate::config::daemon::UPGRADE_STEP_TIMEOUT,
        crate::config::daemon::UPGRADE_DOWNLOAD_TIMEOUT,
        crate::config::daemon::RELEASE_POLL,
        crate::config::daemon::UPGRADE_COUNTDOWN,
        crate::config::daemon::UPGRADE_NO_RESULT,
    ] {
        rows.push(daemon(env, key, id)?);
    }
    rows.push(stored(UPGRADE_CHANNEL)?);
    rows.push(stored(USAGE_RESET)?);
    // The panel's own rows, then its section flags: `PanelFlag::ALL` puts the experimental ones last, and each flag's
    // own `section()` sends it to its tab (the preferences to Panel, the experimental ones to Experimental).
    for flag in PanelFlag::SECTIONS {
        rows.push(flag_row(db, key, flag, &v)?);
    }
    rows.push(stored(PANEL_INTERVAL)?);
    // The timeout policy's Panel rows: how long a Keep in mind note, a document pin and a pull request note are
    // shown, and how long an ended lavish artifact and a capability link live.
    for id in [NOTE_TTL_SETTING, DOC_TTL_SETTING, PR_TTL_SETTING] {
        rows.push(stored(id)?);
    }
    rows.push(stored(LAVISH_KEEP_SETTING)?);
    rows.push(daemon(env, key, crate::config::daemon::CAPABILITY_TTL)?);
    rows.push(daemon(env, key, crate::plugins::dev::DEV_DIRS_ID)?);
    rows.push(stored(CHAT_NOTICES)?);
    rows.push(stored(crate::config::stored::PLUGINS_ENABLED)?);
    rows.extend(prompt_rows(db, key)?);
    for flag in PanelFlag::EXPERIMENTAL {
        rows.push(flag_row(db, key, flag, &v)?);
    }
    // The page writes these itself: their verb is main-only, or the change is the owner's keypress alone.
    for row in &mut rows {
        if (row.set.is_some() || row.toggle.is_some()) && is_direct_id(&row.id) {
            row.direct = true;
        }
    }
    Ok(rows)
}

/// One row of [`settings`] by id.
pub fn setting(db: &Db, env: &Env, key: &str, id: &str) -> Result<Option<Setting>, Error> {
    Ok(settings(db, env, key)?.into_iter().find(|row| row.id == id))
}

/// Who writes, and how. `caller`: who a slot's notice names. `own_verb`: runs a row whose editor is
/// another verb (a schedule's switch, a session's model) through that verb; without it such a row is refused, naming
/// the verb.
#[derive(Default)]
pub struct Writer<'a> {
    pub caller: Option<&'a str>,
    pub own_verb: Option<&'a dyn OwnVerb>,
}

impl std::fmt::Debug for Writer<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Writer")
            .field("caller", &self.caller)
            .field("own_verb", &self.own_verb.is_some())
            .finish()
    }
}

/// The audit row's word for a row's control kind (`allowlist`, `prompt`), else none.
pub fn control_kind(control: &Control) -> Option<&'static str> {
    match control {
        Control::Allowlist { .. } => Some("allowlist"),
        Control::Prompt => Some("prompt"),
        _ => None,
    }
}

/// What a write's audit row says of its value: nothing of a secret, added or removed of an allowlist's contact, the
/// length of a prompt (the user's own writing), else the value. The CLI's `config set` and the web's PUT share it.
pub fn written_detail(secret: bool, control: Option<&str>, value: &str) -> String {
    match control {
        _ if secret => String::new(),
        Some("allowlist") if value.trim().starts_with('-') => "removed one".to_owned(),
        Some("allowlist") => "added one".to_owned(),
        Some("prompt") => format!("{} bytes", value.len()),
        _ => value.to_owned(),
    }
}

fn no_setting(id: &str) -> Error {
    Error::refused(format!(
        "no setting {}: overlord config get lists them",
        repr(id)
    ))
}

/// The argv of a row's own verb for `value`: its switch's side, else its `set` with the value in place of VALUE.
fn own_argv(row: &Setting, value: &str) -> Result<Option<Vec<String>>, Error> {
    if let Some(toggle) = &row.toggle {
        return match js_trim(value) {
            "on" => Ok(Some(toggle.on.clone())),
            "off" => Ok(Some(toggle.off.clone())),
            _ => Err(Error::refused(format!(
                "{} takes on or off, not {}",
                row.id,
                repr(value)
            ))),
        };
    }
    // VALUE is a word of its own (`--name {value}`), or the end of a flag's explicit form (`--text={value}`): a value
    // that starts with `-` reads as a flag on its own, never in the explicit form.
    Ok(row.set.as_ref().map(|set| {
        set.iter()
            .map(|w| match w.strip_suffix(VALUE) {
                Some(head) if head.is_empty() || head.ends_with('=') => format!("{head}{value}"),
                _ => w.clone(),
            })
            .collect()
    }))
}

/// An id [`plan_set`] writes by its kind, with no row lookup.
enum StaticRow {
    Stored(&'static StoredSpec),
    MimicKey,
    VigieToken,
    VigieWebhookKey,
    Daemon(&'static DaemonRow),
    Vocab,
}

fn static_row(id: &str) -> Option<StaticRow> {
    if let Some(spec) = stored_spec(id) {
        return Some(StaticRow::Stored(spec));
    }
    if id == crate::mimic::config::KEY_ROW {
        return Some(StaticRow::MimicKey);
    }
    if id == crate::vigie::config::TOKEN_ROW {
        return Some(StaticRow::VigieToken);
    }
    if id == crate::vigie::config::WEBHOOK_KEY_ROW {
        return Some(StaticRow::VigieWebhookKey);
    }
    if let Some(spec) = daemon_spec(id) {
        return Some(StaticRow::Daemon(spec));
    }
    vocab_term(id).map(|_| StaticRow::Vocab)
}

/// The write of an id no other verb covers, or none.
fn static_write(
    db: &Db,
    env: &Env,
    key: &str,
    id: &str,
    value: &str,
    v: &Vocabulary,
    now: f64,
) -> Option<Result<(), Error>> {
    static_row(id).map(|row| match row {
        StaticRow::Stored(spec) => write_stored(db, key, spec, value, v, now),
        StaticRow::MimicKey => crate::mimic::config::write_key(env, value),
        StaticRow::VigieToken => crate::vigie::config::write_token(env, value),
        StaticRow::VigieWebhookKey => crate::vigie::config::write_webhook_key(env, value),
        StaticRow::Daemon(spec) => write_daemon_row(env, spec, value),
        StaticRow::Vocab => write_vocab(db, key, id, value, now),
    })
}

/// Whether `id` is one of Overlord's own settings in the workspace `key`: written by its kind ([`static_write`]) or a
/// row [`settings`] builds. Every other id is Vigie's to write while Vigie is on (`GET /v1/settings` lists them).
pub fn overlord_writes(db: &Db, env: &Env, key: &str, id: &str) -> Result<bool, Error> {
    Ok(static_row(id).is_some() || setting(db, env, key, id)?.is_some())
}

/// A write as far as it goes under the db's guard: done, or a row's own verb for the caller to run before it reads the
/// row back ([`reread`]). Planned only for a writer with an own-verb runner. A caller sharing its db runs the verb with
/// the guard dropped: a verb can take minutes (a session's model restarts the session).
#[derive(Debug, Clone, PartialEq)]
pub enum Planned {
    Written(Box<Setting>),
    OwnVerb(VerbPlan),
}

/// A row's own verb, and the row that answers the write when the verb's success removes the row itself: a role part's
/// prompt row is listed only while it carries an override the parser refuses, which its fix or revert drops.
#[derive(Debug, Clone, PartialEq)]
pub struct VerbPlan {
    pub argv: Vec<String>,
    pub gone: Option<Box<Setting>>,
}

/// The answer of a write to prompt row `row` that its own verb may remove (see [`VerbPlan`]): the row with `value`
/// running; `overridden` whether that is an override.
fn prompt_gone(row: &Setting, value: String, overridden: bool) -> Option<Box<Setting>> {
    let prompt = row.prompt.clone()?;
    Some(Box::new(Setting {
        value: Some(value),
        warning: None,
        prompt: Some(PromptInfo {
            overridden,
            default_changed: false,
            ..prompt
        }),
        ..row.clone()
    }))
}

/// A row read back once its own verb ran: the row, else `gone` when the verb's success removed it; `reset` names an
/// `unset` in the refusal.
pub fn reread(
    db: &Db,
    env: &Env,
    key: &str,
    id: &str,
    reset: bool,
    gone: Option<Box<Setting>>,
) -> Result<Setting, Error> {
    let what = if reset { "reset" } else { "write" };
    match (setting(db, env, key, id)?, gone) {
        (Some(row), _) => Ok(row),
        (None, Some(gone)) => Ok(*gone),
        (None, None) => Err(Error::refused(format!("{id} vanished after its {what}"))),
    }
}

/// Run a planned own verb through the writer's runner, then read its row back.
fn finish(
    db: &Db,
    env: &Env,
    key: &str,
    id: &str,
    planned: Planned,
    opts: &Writer<'_>,
    reset: bool,
) -> Result<Setting, Error> {
    match planned {
        Planned::Written(row) => Ok(*row),
        Planned::OwnVerb(verb) => {
            if let Some(own) = opts.own_verb {
                own.run(&verb.argv)?;
            }
            reread(db, env, key, id, reset, verb.gone)
        }
    }
}

/// `overlord config set`: write one setting no other verb covers (or run a row's own verb through `opts.own_verb`),
/// then answer its row as `get` would.
pub fn set_setting(
    db: &Db,
    env: &Env,
    key: &str,
    id: &str,
    value: &str,
    now: f64,
    opts: &Writer<'_>,
) -> Result<Setting, Error> {
    let planned = plan_set(db, env, key, id, value, now, opts)?;
    finish(db, env, key, id, planned, opts, false)
}

/// [`set_setting`] up to a row's own verb, which it leaves to the caller.
pub fn plan_set(
    db: &Db,
    env: &Env,
    key: &str,
    id: &str,
    value: &str,
    now: f64,
    opts: &Writer<'_>,
) -> Result<Planned, Error> {
    let mut dynamic: Option<SlotWrite> = None;
    for source in slots() {
        if let Some(write) = source.writer(db, env, key, id, value)? {
            dynamic = Some(write);
            break;
        }
    }
    if let Some(write) = dynamic {
        assert_workspace(db, key)?;
        let before = setting(db, env, key, id)?;
        write(db, now)?;
        return match (setting(db, env, key, id)?, before) {
            (Some(written), _) => Ok(Planned::Written(Box::new(written))),
            // An emptied role is gone, as asked: its last row, emptied, says so.
            (None, Some(before)) if js_trim(value).is_empty() => {
                Ok(Planned::Written(Box::new(Setting {
                    value: Some(String::new()),
                    ..before
                })))
            }
            (None, _) => Err(Error::refused(format!("{id} vanished after its write"))),
        };
    }
    let v = vocabulary(db, key)?;
    if let Some(written) = static_write(db, env, key, id, value, &v, now) {
        written?;
        announce_section(db, env, key, id, now)?;
    } else {
        let row = setting(db, env, key, id)?.ok_or_else(|| no_setting(id))?;
        let Some(argv) = own_argv(&row, value)? else {
            return Err(Error::refused(format!(
                "{id} is read-only here ({})",
                row.source
            )));
        };
        if opts.own_verb.is_none() {
            return Err(Error::refused(format!(
                "{id} has its own verb: overlord {}",
                argv.join(" ")
            )));
        }
        let overridden = row.default.as_deref() != Some(value);
        return Ok(Planned::OwnVerb(VerbPlan {
            argv,
            gone: prompt_gone(&row, value.to_owned(), overridden),
        }));
    }
    reread(db, env, key, id, false, None).map(|row| Planned::Written(Box::new(row)))
}

/// `overlord config unset`: give a setting its default back, then answer its row as `get` would. No main gate of its
/// own, like [`set_setting`]: the CLI's `MAIN_ONLY` gate guards it.
pub fn unset_setting(
    db: &Db,
    env: &Env,
    key: &str,
    id: &str,
    now: f64,
    opts: &Writer<'_>,
) -> Result<Setting, Error> {
    let planned = plan_unset(db, env, key, id, now, opts)?;
    finish(db, env, key, id, planned, opts, true)
}

/// [`unset_setting`] up to a row's own verb, which it leaves to the caller.
pub fn plan_unset(
    db: &Db,
    env: &Env,
    key: &str,
    id: &str,
    now: f64,
    opts: &Writer<'_>,
) -> Result<Planned, Error> {
    let row = setting(db, env, key, id)?.ok_or_else(|| no_setting(id))?;
    if row.default.is_none() {
        return Err(Error::refused(format!(
            "{id} has no default: overlord config set --id {id} --value …"
        )));
    }
    let mut handled = false;
    for source in slots() {
        if source.unset(db, env, key, &row)? {
            handled = true;
            break;
        }
    }
    if !handled {
        if stored_spec(id).is_some() {
            forget_stored(db, key, id)?;
        } else if vocab_term(id).is_some() {
            // Empty drops the stored word: the default's reads again.
            write_vocab(db, key, id, "", now)?;
        } else if let Some(spec) = daemon_spec(id) {
            DaemonFile::of(env).write(spec.name, "")?;
        } else {
            let gone = row
                .default
                .clone()
                .and_then(|default| prompt_gone(&row, default, false));
            return match (opts.own_verb, row.unset) {
                (Some(_), Some(argv)) => Ok(Planned::OwnVerb(VerbPlan { argv, gone })),
                (_, unset) => Err(Error::refused(format!(
                    "{id} resets through its own verb: overlord {}",
                    unset.unwrap_or_default().join(" ")
                ))),
            };
        }
    }
    announce_section(db, env, key, id, now)?;
    reread(db, env, key, id, true, None).map(|row| Planned::Written(Box::new(row)))
}
