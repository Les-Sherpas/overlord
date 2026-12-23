//! Every runtime setting the workspace has, in one read, and the writes no other verb
//! covers.
//!
//! Each row says where the value lives, whether a change applies at once or waits for a restart, and the exact
//! `overlord` argv that changes it. The web settings page draws these rows and writes through [`set_setting`] /
//! [`unset_setting`], never a setting's file or row itself. A secret is a row with a null value, so no read here ever
//! carries one.
//!
//! [`settings`] lists the rows group by group, in the order [`super::layout`] gives them.

use overlord_core::json::{js_trim, repr};
use overlord_core::main_only::main_only;
use overlord_core::{Env, Error};
use overlord_db::Db;

use super::daemon::{DaemonFile, DaemonRow, daemon_row, daemon_spec, write_daemon_row};
use super::guard_rule_rows::{guard_rule_rows, is_guard_rule, write_guard_rule};
use super::own_verb::OwnVerb;
use super::panel::announce_section;
use super::prompt_rows::prompt_rows;
use super::row::{Applies, Control, PanelFlag, PromptInfo, Section, Setting, Toggle, VALUE};
use super::secret_rows::secret_rows;
use super::stored::{
    AUTO_CLOSE_SETTING, CALLABLE_NUDGE_SETTING, CAPACITY_SCALE_IN, CHAT_NOTICES, CI_RED_SETTING,
    CI_STALE_AFTER_SETTING, DOCUMENTALIST_CLOSE_AFTER_IDLE_SETTING, FALLBACK_SETTING,
    FOOTPRINT_MODEL, INCIDENT_WINDOW_SETTING, LAVISH_KEEP_SETTING, MEMORY_API_MODEL,
    MEMORY_BACKEND, MEMORY_EMBEDDER, MEMORY_RERANK, MEMORY_SESSIONS, MODEL_CHOICE_SETTINGS,
    NO_TURN_RED_SETTING, NO_TURN_SETTING, PANEL_INTERVAL, PLACEMENT_LONG_TASK_SETTING,
    PLACEMENT_MIN_DISK_SETTING, RESUME_SETTLE_POLL_SETTING, RESUME_SETTLE_SETTING,
    SPAWN_BACKOFF_SETTING, STALL_ESCALATE_SETTING, STALL_HUNG_SESSION_SETTING, STALL_HUNG_SETTING,
    STALL_PROGRESS_SETTING, STUCK_SETTING, StoredSpec, TICKET_TTL_SETTING, TITLES_ENABLED,
    TITLES_MODEL, TOOL_CALL_GRACE_SETTING, USAGE_RESET, WATCHER_HISTORY_SETTING, WATCHERS_ENABLED,
    WATCHERS_INTERVAL, WATCHERS_MODEL, forget_stored, stored_row, stored_spec,
    write_stored_with_choice,
};
use super::vocab_rows::{vocab_rows, vocab_term, write_vocab};
use crate::cron::settings::cron_rows;
use crate::profile::Profile;
use crate::session_files::session::SessionModel;
use crate::store::workspaces::read_workspace;
use crate::vocab::{Say, TermId, Vocabulary, WordCase, vocabulary, word};

/// The settings a main-only id falls under: the page writes those itself.
fn is_direct_id(id: &str) -> bool {
    main_only(id).is_some()
}

fn argv(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

/// The Roles heading of the workspace's name and the user's.
const NAMES_PART: &str = "Names";

/// The workspace's name, then the stored settings of the models, the pool, the watchers, each role's access, the
/// navigator and the memory. A role's model and effort are no row: the Roles API sets them (`role_models`).
fn model_rows(db: &Db, key: &str, v: &Vocabulary) -> Result<Vec<Setting>, Error> {
    let workspace = read_workspace(db, key)?;
    let mut rows = vec![Setting {
        note: "The panel and notices show it at once.".to_owned(),
        part: Some(NAMES_PART.to_owned()),
        set: Some(argv(&["rename", "--project", key, "--name", VALUE])),
        source: "workspaces.name".to_owned(),
        value: Some(workspace.name.clone().unwrap_or_default()),
        ..Setting::new(
            "workspace.name",
            Section::Roles,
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
        FOOTPRINT_MODEL,
        WATCHERS_ENABLED,
        WATCHERS_INTERVAL,
        WATCHERS_MODEL,
        crate::session_access::mcp_setting_id(Profile::Lead),
        crate::session_access::skills_setting_id(Profile::Lead),
        crate::browser::setting_id(Profile::Lead),
        crate::session_access::mcp_setting_id(Profile::Orchestrator),
        crate::session_access::skills_setting_id(Profile::Orchestrator),
        crate::browser::setting_id(Profile::Orchestrator),
        crate::session_access::mcp_setting_id(Profile::Worker),
        crate::session_access::skills_setting_id(Profile::Worker),
        crate::browser::setting_id(Profile::Worker),
        crate::session_access::mcp_setting_id(Profile::Documentalist),
        crate::session_access::skills_setting_id(Profile::Documentalist),
        crate::browser::setting_id(Profile::Documentalist),
        crate::lenses::store::WORKER_SETTING,
        crate::lenses::store::DOCUMENTALIST_SETTING,
        TITLES_ENABLED,
        TITLES_MODEL,
        super::stored::SCHEDULES_MODEL,
        MEMORY_BACKEND,
        MEMORY_SESSIONS,
        MEMORY_EMBEDDER,
        MEMORY_API_MODEL,
        MEMORY_RERANK,
        // The timeout policy's Sessions rows: the orchestrator's spawn backoff and the watcher history. A
        // `run_process` run's own timeouts are host-wide (the processing queue serves every workspace) and sit under
        // Capacity below.
        SPAWN_BACKOFF_SETTING,
        WATCHER_HISTORY_SETTING,
    ] {
        rows.push(stored_row(db, key, id, v)?);
    }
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

/// A row [`settings`] reads by its id alone: a host-wide one ([`daemon_row`]) or a workspace's stored one
/// ([`stored_row`]).
#[derive(Clone, Copy)]
enum ById {
    Daemon(&'static str),
    Stored(&'static str),
}

use ById::{Daemon, Stored};

/// The timeout policy's session and MCP login rows, whose readers hold no workspace: the RPC compaction timeout, and
/// the MCP logins pass's two clocks; then the host's ticket worktree, server browser and plugin rows.
const SESSION_HOST_ROWS: &[ById] = &[
    Daemon(super::daemon::COMPACT_TIMEOUT),
    Daemon(super::daemon::HIBERNATE_AFTER),
    Daemon(super::daemon::MCP_CHECK_EVERY),
    Daemon(super::daemon::MCP_RELOAD_LIMIT),
    Daemon("worktree.command"),
    Daemon("worktree.root"),
    Daemon(crate::browser::SOCKET_ROW),
    Daemon(crate::browser::PORT_ROW),
    Daemon(crate::plugins::screenshot::CHROME_ID),
    Daemon(crate::plugins::marketplace::MARKETPLACE_ID),
];

/// A host setting overlordd reads from overlordd.json, else its environment, that no `config set` reaches: the page
/// shows it read-only, its note saying where it changes. A secret shows only whether it is set.
struct HostFileRow {
    name: &'static str,
    section: Section,
    label: &'static str,
    what: &'static str,
    applies: Applies,
    secret: bool,
}

const HOST_FILE_ROWS: &[HostFileRow] = &[
    HostFileRow {
        name: "OVERLORD_AUTH_ALLOW",
        section: Section::Security,
        label: "Google addresses allowed to sign in",
        what: "The Google addresses allowed to sign in to the panel; empty lists nobody, so sign-in stays off.",
        applies: Applies::Restart,
        secret: false,
    },
    HostFileRow {
        name: "OVERLORD_WEB_ORIGINS",
        section: Section::Security,
        label: "Web origins",
        what: "The browser origins overlordd accepts; the first is the web app (CORS and the sign-in redirect).",
        applies: Applies::Restart,
        secret: false,
    },
    HostFileRow {
        name: crate::api::auth::google::CLIENT_TYPE_SETTING,
        section: Section::Security,
        label: "Google OAuth client type",
        what: "Which kind of Google OAuth client the client id and secret belong to: web (the default) or desktop.",
        applies: Applies::Restart,
        secret: false,
    },
    HostFileRow {
        name: crate::api::auth::google::CLIENT_SECRET_SETTING,
        section: Section::Security,
        label: "Google OAuth client secret (host)",
        what: "The Google OAuth client secret, read only while the GOOGLE_CLIENT_SECRET secret is not set.",
        applies: Applies::Restart,
        secret: true,
    },
    HostFileRow {
        name: "OVERLORD_ADMIN_CONTACT",
        section: Section::Integrations,
        label: "Admin contact",
        what: "The link setup shows to whoever hands out a Mimic address and key.",
        applies: Applies::Restart,
        secret: false,
    },
    HostFileRow {
        name: "OVERLORD_API_HOST",
        section: Section::Host,
        label: "API listen address",
        what: "The address the API listens on: 127.0.0.1 unless set (the docker image sets 0.0.0.0).",
        applies: Applies::Restart,
        secret: false,
    },
    HostFileRow {
        name: "OVERLORD_PROCESSES_CAPACITY",
        section: Section::Host,
        label: "Processing queue capacity",
        what: "Replaces the CPU and RAM capacity the processing queue measures on this host.",
        applies: Applies::Live,
        secret: false,
    },
    HostFileRow {
        name: "OVERLORD_WEB_DIST",
        section: Section::Host,
        label: "Web bundle directory",
        what: "The directory of the web bundle overlordd serves; unset, the one installed beside overlord.",
        applies: Applies::Restart,
        secret: false,
    },
    HostFileRow {
        name: crate::agentation::UPSTREAM_SETTING,
        section: Section::Host,
        label: "Agentation server",
        what: "The agentation-mcp server the panel's annotations go to (panel.section.agentation): http://127.0.0.1:4747 unless set, where omp's agentation MCP server listens.",
        applies: Applies::Restart,
        secret: false,
    },
];

/// The row of `spec`; an unreadable overlordd.json shows on the row, as on every other host row, rather than failing
/// the whole read.
fn host_file_row(env: &Env, spec: &HostFileRow) -> Setting {
    let (value, warning) = match (spec.secret, super::daemon::daemon_setting(env, spec.name)) {
        (_, Err(unreadable)) => (String::new(), Some(unreadable.message().to_owned())),
        (true, Ok(Some(_))) => ("set".to_owned(), None),
        (true, Ok(None)) => ("not set".to_owned(), None),
        (false, Ok(stored)) => (stored.unwrap_or_default(), None),
    };
    let restart = match spec.applies {
        Applies::Restart => " and restart overlordd",
        Applies::Live => "",
    };
    Setting {
        note: format!(
            "{} Set {} in overlordd.json (or overlordd's environment){restart}; the page cannot change it.",
            spec.what, spec.name
        ),
        source: format!("overlordd.json {}, else the environment", spec.name),
        value: Some(value),
        warning,
        ..Setting::new(
            spec.name,
            spec.section,
            spec.label,
            spec.applies,
            Control::text_for(spec.name),
        )
    }
}

/// The ids of the rows the page shows read-only: host settings no `config set` reaches.
pub fn read_only_ids() -> impl Iterator<Item = &'static str> {
    HOST_FILE_ROWS.iter().map(|spec| spec.name)
}

/// Integrations: whether Vigie is on and where it answers; its token and webhook key follow. Its own rows (scouts,
/// models, prompts, delivery) join them when Vigie is on and answers.
const VIGIE_ROWS: &[ById] = &[
    Daemon(crate::vigie::config::ENABLED_ROW),
    Daemon(crate::vigie::config::URL_ROW),
    Daemon(crate::vigie::config::HOME_ROW),
];

/// Vigie's inbox, the stall and node clocks, the processing queue, merging and backup.
const CAPACITY_TO_BACKUP_ROWS: &[ById] = &[
    Daemon(super::daemon::INBOX_KEEP),
    Stored(CAPACITY_SCALE_IN),
    Stored(super::stored::RESCUE_MODELS_SETTING),
    Stored(super::stored::GATE_GRACE_SETTING),
    Stored(super::stored::PROBE_TIMEOUT_SETTING),
    Stored(super::stored::PROBE_BROKEN_RUNS_SETTING),
    Stored(super::stored::LOCAL_JOBS_BOUND_SETTING),
    Stored(STALL_HUNG_SETTING),
    Stored(STALL_PROGRESS_SETTING),
    Stored(STALL_ESCALATE_SETTING),
    Stored(super::stored::RELAUNCH_WINDOW_SETTING),
    Stored(super::stored::UNDELIVERED_SETTING),
    Daemon(super::daemon::JOB_CONSUMERS),
    Daemon(super::daemon::PROCESSES_ENABLED),
    // The timeout policy's Capacity rows: the supervisor's own clocks (the stall, the nudge and the resume), the
    // CLI's verb timeout, a node's approvals, doctor's steps and the processing queue's waits.
    Stored(NO_TURN_SETTING),
    Stored(NO_TURN_RED_SETTING),
    Stored(INCIDENT_WINDOW_SETTING),
    Stored(STALL_HUNG_SESSION_SETTING),
    Stored(TOOL_CALL_GRACE_SETTING),
    Stored(RESUME_SETTLE_SETTING),
    Stored(RESUME_SETTLE_POLL_SETTING),
    Daemon(super::daemon::VERB_TIMEOUT),
    Daemon(super::daemon::APPROVAL_REQUEST_TTL),
    Daemon(super::daemon::APPROVAL_RUN),
    Daemon(super::daemon::QUEUE_WAIT),
    Daemon(super::daemon::RUN),
    Daemon(super::daemon::RUN_MAX),
    Stored(PLACEMENT_LONG_TASK_SETTING),
    Stored(PLACEMENT_MIN_DISK_SETTING),
    Stored(crate::node::replica::GENERATED_SETTING),
    Stored(crate::vault::route::NODE_PREFERENCE_SETTING),
    Daemon(crate::vault::route::SSH_FALLBACK_SETTING),
    // `merge.auto-merge` leads the Merge section, then the user's ladders: `--admin`, then a push to a protected branch.
    Stored(crate::merge::policy::AUTO_MERGE),
    Stored(super::stored::ADMIN_MERGE),
    Stored(super::stored::ADMIN_MERGE_WINDOW),
    Stored(super::stored::PROTECTED_PUSH),
    Stored(super::stored::FORCE_PUSH),
    Stored(super::stored::PROTECTED_PUSH_WINDOW),
    Stored(STUCK_SETTING),
    Stored(CI_RED_SETTING),
    Stored(TICKET_TTL_SETTING),
    // The timeout policy's Merge rows: an uncalled slot's nudge, and the age at which a commit on main with
    // no status counts as no pipeline.
    Stored(CALLABLE_NUDGE_SETTING),
    Stored(CI_STALE_AFTER_SETTING),
    Stored(crate::merge::gh::IGNORED_CHECKS),
    Stored(crate::merge::policy::GITHUB_ACCOUNTS),
    Daemon(crate::github_broker::TOKEN_SOURCE_SETTING),
    Stored(crate::merge::policy::GITHUB_USER),
    Stored(crate::merge::policy::CONVENTIONAL_OWNERS),
    Stored(crate::merge::policy::DEPLOYS),
    Stored(crate::ci_main::pass::REPO_SETTING),
    Stored(crate::merge::ecluse::URL),
    Stored(AUTO_CLOSE_SETTING),
    Stored(DOCUMENTALIST_CLOSE_AFTER_IDLE_SETTING),
    Daemon(super::daemon::BACKUP_TARGET),
    Daemon(super::daemon::BACKUP_WORKSPACE),
    Daemon(super::daemon::BACKUP_RECIPIENT),
    Daemon(super::daemon::BACKUP_IDENTITY),
    Daemon(super::daemon::BACKUP_KEEP),
];

/// The secrets' clocks, after the secrets rows, then OpenTelemetry's.
const SECRET_AND_OTEL_ROWS: &[ById] = &[
    Stored(super::stored::HOST_EXEC),
    Daemon(super::daemon::SECRET_COOLDOWN),
    Daemon(super::daemon::SECRET_AUTHORIZATION_TTL),
    Daemon("otel.enabled"),
    Daemon("otel.logs"),
    Daemon("otel.endpoint"),
    Daemon("otel.protocol"),
    Daemon("otel.service.name"),
    Daemon("otel.sample_ratio"),
];

/// Upgrades, then the usage reset.
const UPGRADE_ROWS: &[ById] = &[
    Daemon(super::daemon::RELEASE_POLL),
    Daemon(super::daemon::UPGRADE_NO_RESULT),
    Stored(USAGE_RESET),
];

/// The panel's rows after its section flags.
const PANEL_ROWS: &[ById] = &[
    Stored(PANEL_INTERVAL),
    // The timeout policy's Panel rows: how long an ended lavish artifact and a capability link live.
    Stored(LAVISH_KEEP_SETTING),
    Daemon(super::daemon::CAPABILITY_TTL),
    Daemon(crate::plugins::dev::DEV_DIRS_ID),
    Stored(CHAT_NOTICES),
    Stored(super::stored::PLUGINS_ENABLED),
    Stored(super::stored::CHANTIERS_FILE),
    Stored(super::stored::CHANTIERS_DONE_FILE),
    Stored(super::stored::CHANTIERS_DEFAULT_SECTION),
    Stored(super::stored::CHANTIERS_WEEK_START),
];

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
    rows.push(Setting {
        part: Some(NAMES_PART.to_owned()),
        ..stored(crate::vocab::USER_NAME_SETTING)?
    });
    rows.push(daemon(env, key, crate::mimic::config::URL_ROW)?);
    rows.push(crate::mimic::config::key_row(env, key)?);
    rows.push(daemon(env, key, crate::mimic::config::NODE_URL_ROW)?);
    let by_id = |rows: &mut Vec<Setting>, table: &[ById]| -> Result<(), Error> {
        for row in table {
            rows.push(match *row {
                Daemon(id) => daemon(env, key, id)?,
                Stored(id) => stored(id)?,
            });
        }
        Ok(())
    };
    by_id(&mut rows, SESSION_HOST_ROWS)?;
    rows.extend(cron_rows(db, key)?);
    by_id(&mut rows, VIGIE_ROWS)?;
    rows.push(crate::vigie::config::token_row(env, key));
    rows.push(crate::vigie::config::webhook_key_row(env, key));
    by_id(&mut rows, CAPACITY_TO_BACKUP_ROWS)?;
    // The Google sign-in client id, its warning saying what keeps sign-in off.
    let mut google = daemon(env, key, crate::api::auth::google::CLIENT_ID_ROW)?;
    // An unreadable overlordd.json already shows on the row itself, which every other row must survive.
    google.warning = crate::api::auth::google::sign_in_off(env, db)
        .ok()
        .flatten()
        .map(str::to_owned);
    rows.push(google);
    rows.extend(secret_rows(db, env)?);
    rows.extend(guard_rule_rows(db, key)?);
    by_id(&mut rows, SECRET_AND_OTEL_ROWS)?;
    rows.extend(vocab_rows(db, key)?);
    by_id(&mut rows, UPGRADE_ROWS)?;
    for flag in PanelFlag::ALL {
        rows.push(flag_row(db, key, flag, &v)?);
    }
    by_id(&mut rows, PANEL_ROWS)?;
    rows.extend(prompt_rows(db, key)?);
    rows.extend(HOST_FILE_ROWS.iter().map(|spec| host_file_row(env, spec)));
    super::layout::arrange(&mut rows);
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

/// Who writes, and how. `caller`: who writes (the session, else `api`). `own_verb`: runs a row whose editor is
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
    GuardRule,
}

fn static_row(id: &str) -> Option<StaticRow> {
    if is_guard_rule(id) {
        return Some(StaticRow::GuardRule);
    }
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
    (value, choice): (&str, Option<&SessionModel>),
    v: &Vocabulary,
    now: f64,
) -> Option<Result<(), Error>> {
    static_row(id).map(|row| match row {
        StaticRow::Stored(spec) => write_stored_with_choice(db, key, spec, value, v, now, choice),
        StaticRow::MimicKey => crate::mimic::config::write_key(env, value),
        StaticRow::VigieToken => crate::vigie::config::write_token(env, value),
        StaticRow::VigieWebhookKey => crate::vigie::config::write_webhook_key(env, value),
        StaticRow::Daemon(spec) => write_daemon_row(env, spec, value),
        StaticRow::Vocab => write_vocab(db, key, id, value, now),
        StaticRow::GuardRule => write_guard_rule(db, key, id, value, now),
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
    plan_set_with_model_choice(db, env, key, id, (value, None), now, opts)
}

/// Plan a write with an exact model choice already validated against the setting's execution route.
pub(crate) fn plan_set_with_model_choice(
    db: &Db,
    env: &Env,
    key: &str,
    id: &str,
    (value, choice): (&str, Option<&SessionModel>),
    now: f64,
    opts: &Writer<'_>,
) -> Result<Planned, Error> {
    if choice.is_some() && !MODEL_CHOICE_SETTINGS.contains(&id) {
        return Err(Error::refused(format!(
            "{id} does not store an exact model choice"
        )));
    }
    let v = vocabulary(db, key)?;
    if let Some(written) = static_write(db, env, key, id, (value, choice), &v, now) {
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
    if stored_spec(id).is_some() {
        forget_stored(db, key, id)?;
    } else if vocab_term(id).is_some() {
        // Empty drops the stored word: the default's reads again.
        write_vocab(db, key, id, "", now)?;
    } else if is_guard_rule(id) {
        write_guard_rule(db, key, id, "on", now)?;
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
    announce_section(db, env, key, id, now)?;
    reread(db, env, key, id, true, None).map(|row| Planned::Written(Box::new(row)))
}
