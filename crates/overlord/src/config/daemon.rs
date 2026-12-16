//! The host's own settings, every workspace's at once,
//! in `overlordd.json` (`$OVERLORD_DAEMON_CONFIG`, else `~/.config/overlord/overlordd.json`), one string per environment
//! variable it stands for. The file is TS's, adopted in place: the same path, the same JSON, every key it holds kept.
//!
//! For the [`DAEMON_SETTINGS`] names a non-empty file value beats the environment, which beats the code default. The
//! file is read at each call; a malformed one is refused, naming it, and never rewritten.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use overlord_core::json::{dumps, repr};
use overlord_core::{Env, Error};
use overlord_node_proto::ExecMode;
use serde_json::{Map, Value};

use super::row::{
    Applies, Control, EnvMode, EnvNote, Section, Setting, Toggle, config_set, config_unset,
};
use crate::secrets::age;
use crate::telemetry::config as otel;

/// The environment variables the file may set.
pub const DAEMON_SETTINGS: [&str; 55] = [
    crate::github_broker::TOKEN_SOURCE_SETTING,
    "OVERLORD_JOB_CONSUMERS",
    "OVERLORD_BACKUP_TARGET",
    BACKUP_WORKSPACE,
    "OVERLORD_BACKUP_RECIPIENT",
    "SOPS_AGE_KEY_FILE",
    "OVERLORD_OTEL_ENABLED",
    "OVERLORD_OTEL_LOGS",
    "OTEL_EXPORTER_OTLP_ENDPOINT",
    "OTEL_EXPORTER_OTLP_PROTOCOL",
    "OTEL_SERVICE_NAME",
    "OTEL_TRACES_SAMPLER_ARG",
    "OVERLORD_API_HOST",
    "OVERLORD_WEB_ORIGINS",
    "OVERLORD_AUTH_ALLOW",
    crate::api::auth::google::CLIENT_ID_SETTING,
    crate::api::auth::google::CLIENT_SECRET_SETTING,
    crate::api::auth::google::CLIENT_TYPE_SETTING,
    "OVERLORD_WEB_DIST",
    "OVERLORD_PROCESSES",
    "OVERLORD_PROCESSES_CAPACITY",
    "OVERLORD_WORKTREE_COMMAND",
    "OVERLORD_WORKTREES",
    "OVERLORD_MIMIC_URL",
    crate::browser::SOCKET_SETTING,
    crate::browser::PORT_SETTING,
    "OVERLORD_MIMIC_NODE_URL",
    "OVERLORD_VIGIE_ENABLED",
    "OVERLORD_VIGIE_URL",
    "OVERLORD_VIGIE_HOME",
    "OVERLORD_PLUGIN_DEV_DIRS",
    "OVERLORD_PLUGIN_MARKETPLACE",
    crate::plugins::screenshot::CHROME_ENV,
    MCP_CHECK_EVERY,
    MCP_RELOAD_LIMIT,
    VERB_TIMEOUT,
    APPROVAL_REQUEST_TTL,
    APPROVAL_RUN,
    NODE_EXEC,
    DOCTOR_STEP_TIMEOUT,
    UPGRADE_STEP_TIMEOUT,
    UPGRADE_DOWNLOAD_TIMEOUT,
    RELEASE_POLL,
    UPGRADE_COUNTDOWN,
    UPGRADE_NO_RESULT,
    QUEUE_WAIT,
    RUN,
    RUN_MAX,
    SECRET_COOLDOWN,
    SECRET_AUTHORIZATION_TTL,
    INBOX_KEEP,
    BACKUP_KEEP,
    CAPABILITY_TTL,
    COMPACT_TIMEOUT,
    HIBERNATE_AFTER,
];

// ── The timeout policy's host-wide rows ─────────────────────────────────────────────────────────────
//
// The timeouts page's rows whose reader holds neither the workspace's `Db` nor its key: the node daemon, the bare
// CLI client, `doctor`, the guard's `run_process` runner, the secrets self-service, the Vigie inbox, the backup
// pruner, a lavish capability and the RPC compaction. They are host-wide (one `overlordd.json` for every workspace
// on this Mac), which is what [`DaemonFile`] is for; a reader takes one with [`daemon_number`].
/// `mcp-auth.check-every-seconds`: How often every MCP server's auth is checked.
pub const MCP_CHECK_EVERY: &str = "mcp-auth.check-every-seconds";
pub const MCP_CHECK_EVERY_DEFAULT: i64 = 900;
/// `mcp-auth.reload-limit-seconds`: Longest an MCP reload waits on one busy session's turn.
pub const MCP_RELOAD_LIMIT: &str = "mcp-auth.reload-limit-seconds";
pub const MCP_RELOAD_LIMIT_DEFAULT: i64 = 900;
/// `client.verb-timeout-seconds`: A CLI verb may run this long on overlordd (dispatch, wait-joined hold the request).
pub const VERB_TIMEOUT: &str = "client.verb-timeout-seconds";
pub const VERB_TIMEOUT_DEFAULT: i64 = 600;
/// `nodes.approval-request-ttl-seconds`: A node keeps an unanswered approval request this long, then forgets it.
pub const APPROVAL_REQUEST_TTL: &str = "nodes.approval-request-ttl-seconds";
pub const APPROVAL_REQUEST_TTL_DEFAULT: i64 = 3600;
/// `nodes.approval-run-seconds`: An approved command may run on a node this long.
pub const APPROVAL_RUN: &str = "nodes.approval-run-seconds";
pub const APPROVAL_RUN_DEFAULT: i64 = 3600;
/// `nodes.exec`: what a node does with the central's commands ([`ExecMode`]), set in the node's own `overlordd.json`:
/// `approve` (the default) runs `node exec`'s read-only allowlist unattended and asks the node's own confirm for any
/// other `node exec` and for an approved machine change; `unattended` asks it for none of them; `off` refuses every
/// `node exec`. The central's panel shows it per node (`nodes.exec.<node>`) and asks for a change with an `exec_mode`
/// frame, which the node applies only once its user approved it there when it lets more run unattended.
pub const NODE_EXEC: &str = "nodes.exec";

/// This node's [`NODE_EXEC`], read at each call so a change holds at once; unset is [`ExecMode::Approve`]. Any other
/// value, or an `overlordd.json` that cannot be read, is refused naming the rule and the fix: a mode that cannot be
/// read is taken as `off`.
pub fn node_exec_mode(env: &Env) -> Result<ExecMode, Error> {
    let file = DaemonFile::of(env);
    let set = daemon_setting(env, NODE_EXEC).map_err(|e| {
        Error::refused(format!(
            "this node's {NODE_EXEC} cannot be read ({}), so it runs no `node exec`: fix {}",
            e.message(),
            file.shown()
        ))
    })?;
    match set.as_deref() {
        None => Ok(ExecMode::Approve),
        Some(text) => ExecMode::parse(text).ok_or_else(|| {
            Error::refused(format!(
                "this node's {NODE_EXEC} is {}, which is not one of {}, so it runs no `node exec`: set it to one of \
                 them in {}",
                repr(text),
                exec_modes(),
                file.shown()
            ))
        }),
    }
}

/// Write this node's [`NODE_EXEC`].
pub fn write_node_exec_mode(env: &Env, mode: ExecMode) -> Result<(), Error> {
    DaemonFile::of(env).write(NODE_EXEC, mode.as_str())
}

/// Every [`ExecMode`]'s value, comma separated.
pub fn exec_modes() -> String {
    ExecMode::ALL.map(ExecMode::as_str).join(", ")
}

/// `doctor.step-timeout-seconds`: One doctor fix step (download/unpack) may take this long.
pub const DOCTOR_STEP_TIMEOUT: &str = "doctor.step-timeout-seconds";
pub const DOCTOR_STEP_TIMEOUT_DEFAULT: i64 = 900;
/// `upgrade.step-timeout-seconds`: One runtime step (a bun download on a cold cache) may take this long.
pub const UPGRADE_STEP_TIMEOUT: &str = "upgrade.step-timeout-seconds";
pub const UPGRADE_STEP_TIMEOUT_DEFAULT: i64 = 1800;
/// `upgrade.download-timeout-seconds`: A release download may take this long.
pub const UPGRADE_DOWNLOAD_TIMEOUT: &str = "upgrade.download-timeout-seconds";
pub const UPGRADE_DOWNLOAD_TIMEOUT_DEFAULT: i64 = 900;
/// `upgrade.release-poll-seconds`: The cached newest release is re-read from GitHub only when older than this: a new release can go unnoticed this long.
pub const RELEASE_POLL: &str = "upgrade.release-poll-seconds";
pub const RELEASE_POLL_DEFAULT: i64 = 900;
/// `upgrade.countdown-seconds`: How long an automatic upgrade is announced before it fires.
pub const UPGRADE_COUNTDOWN: &str = "upgrade.countdown-seconds";
pub const UPGRADE_COUNTDOWN_DEFAULT: i64 = 600;
/// `upgrade.no-result-seconds`: An upgrade handoff with no install and no result by then is reported failed.
pub const UPGRADE_NO_RESULT: &str = "upgrade.no-result-seconds";
pub const UPGRADE_NO_RESULT_DEFAULT: i64 = 5400;
/// `processes.queue-wait-seconds`: Default wait of a `run_process` request for its admit.
pub const QUEUE_WAIT: &str = "processes.queue-wait-seconds";
pub const QUEUE_WAIT_DEFAULT: i64 = 900;
/// `processes.run-seconds`: Default run time of a `run_process` command.
pub const RUN: &str = "processes.run-seconds";
pub const RUN_DEFAULT: i64 = 1800;
/// `processes.run-max-seconds`: Ceiling on either of the two above.
pub const RUN_MAX: &str = "processes.run-max-seconds";
pub const RUN_MAX_DEFAULT: i64 = 7200;
/// `secrets.cooldown-seconds`: After an applied secret change, the next one is refused for this long.
pub const SECRET_COOLDOWN: &str = "secrets.cooldown-seconds";
pub const SECRET_COOLDOWN_DEFAULT: i64 = 900;
/// `secrets.authorization-ttl-seconds`: A secret-change grant stays good this long if no change spends it.
pub const SECRET_AUTHORIZATION_TTL: &str = "secrets.authorization-ttl-seconds";
pub const SECRET_AUTHORIZATION_TTL_DEFAULT: i64 = 1800;
/// `vigie.inbox-keep-days`: Vigie inbox rows are kept this long.
pub const INBOX_KEEP: &str = "vigie.inbox-keep-days";
pub const INBOX_KEEP_DEFAULT: i64 = 30;
/// `backup.keep`: Backups kept: 48 hourly, 30 daily.
pub const BACKUP_KEEP: &str = "backup.keep";
pub const BACKUP_KEEP_DEFAULT: i64 = 2_592_000;
/// `lavish.capability-ttl-seconds`: A lavish page capability link opens this long.
pub const CAPABILITY_TTL: &str = "lavish.capability-ttl-seconds";
pub const CAPABILITY_TTL_DEFAULT: i64 = 43200;
/// `rpc.compact-timeout-seconds`: A summarizing (compaction) command may take this long.
pub const COMPACT_TIMEOUT: &str = "rpc.compact-timeout-seconds";
pub const COMPACT_TIMEOUT_DEFAULT: i64 = 600;
/// `rpc.hibernate-after-minutes`: A session's agent idle this long is stopped, its session kept to resume on first use;
/// 0 never. The main session never is.
pub const HIBERNATE_AFTER: &str = "rpc.hibernate-after-minutes";
pub const HIBERNATE_AFTER_DEFAULT: i64 = 10;
/// `capacity.job-consumers`: overlordd's job consumers.
pub const JOB_CONSUMERS: &str = "capacity.job-consumers";
/// `processes.enabled`: whether the processing queue runs.
pub const PROCESSES_ENABLED: &str = "processes.enabled";
/// `backup.target`: where a backup goes.
pub const BACKUP_TARGET: &str = "backup.target";
/// `backup.workspace`: the workspace holding the `backup` cron row; file-only, so it is its own file key too.
pub const BACKUP_WORKSPACE: &str = "backup.workspace";
/// `backup.recipient`: the age recipient a backup is encrypted to.
pub const BACKUP_RECIPIENT: &str = "backup.recipient";
/// `backup.identity`: the age identity file a restore decrypts with.
pub const BACKUP_IDENTITY: &str = "backup.identity";

/// overlordd's job consumers when neither the file nor `$OVERLORD_JOB_CONSUMERS` names a count.
pub const JOB_CONSUMERS_DEFAULT: i64 = 2;

/// `overlordd.json`, at the path the environment names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaemonFile {
    path: PathBuf,
}

impl DaemonFile {
    /// `$OVERLORD_DAEMON_CONFIG`, else `~/.config/overlord/overlordd.json`.
    pub fn of(env: &Env) -> DaemonFile {
        DaemonFile {
            path: env.get("OVERLORD_DAEMON_CONFIG").map_or_else(
                || env.home().join(".config/overlord/overlordd.json"),
                PathBuf::from,
            ),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn shown(&self) -> String {
        self.path.to_string_lossy().into_owned()
    }

    /// The file's settings, `{}` when it does not exist; one that is no JSON object of strings is refused, naming it.
    pub fn read(&self) -> Result<Map<String, Value>, Error> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
            Err(e) => return Err(Error::internal(format!("{}: {e}", self.shown()))),
        };
        let malformed =
            |why: String| Error::refused(format!("{} is malformed: {why}", self.shown()));
        let map = match serde_json::from_str::<Value>(&text) {
            Ok(Value::Object(map)) => map,
            Ok(other) => return Err(malformed(format!("expected an object, not {other}"))),
            Err(e) => return Err(malformed(e.to_string())),
        };
        if let Some((key, _)) = map.iter().find(|(_, v)| !v.is_string()) {
            return Err(malformed(format!("{} is not a string", repr(key))));
        }
        Ok(map)
    }

    /// The file's value for `name`, empty counting as unset.
    pub fn value(&self, name: &str) -> Result<Option<String>, Error> {
        Ok(self
            .read()?
            .get(name)
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
            .map(str::to_owned))
    }

    /// Store `value` under `key`, or drop the key when empty; every other key is kept as it was, and the file lands as
    /// `JSON.stringify(obj, null, 2)` and a newline, through a `0600` temp file renamed in place.
    fn write_key(&self, key: &str, value: &str) -> Result<(), Error> {
        static WRITING: Mutex<()> = Mutex::new(());
        let _writing = crate::locks::lock(&WRITING);
        let mut map = self.read()?;
        if value.is_empty() {
            map.shift_remove(key);
        } else {
            map.insert(key.to_owned(), Value::from(value));
        }
        write_private(
            &self.path,
            format!("{}\n", dumps(&Value::Object(map))).as_bytes(),
        )
    }

    /// Store `value` for the daemon setting `name`, or drop it when empty so the environment or the default reads
    /// again.
    pub fn write(&self, name: &str, value: &str) -> Result<(), Error> {
        if !DAEMON_SETTINGS.contains(&name) {
            return Err(Error::refused(format!("{name} is not a daemon setting")));
        }
        self.write_key(name, value)
    }
}

/// `bytes` become the file at `path`, through a synced `0600` temporary file of its own beside it renamed in place: no
/// reader sees half of it, no other user reads any, and no concurrent writer shares the temporary. The directory is
/// created.
pub fn write_private(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::atomic_file::write_synced(path, bytes, Some(0o600))?;
    Ok(())
}

/// The file's value for `name`, else the environment's; empty counts as unset, as `Env::get` has it.
pub fn daemon_setting(env: &Env, name: &str) -> Result<Option<String>, Error> {
    Ok(DaemonFile::of(env)
        .value(name)?
        .or_else(|| env.get(name).map(str::to_owned)))
}

/// Where a daemon setting's value comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DaemonSource {
    File,
    Env,
    Default,
}

pub fn daemon_source(env: &Env, name: &str) -> Result<DaemonSource, Error> {
    if DaemonFile::of(env).value(name)?.is_some() {
        return Ok(DaemonSource::File);
    }
    Ok(if env.get(name).is_some() {
        DaemonSource::Env
    } else {
        DaemonSource::Default
    })
}

/// The address overlordd listens on: `OVERLORD_API_HOST`, else loopback.
pub fn api_host(env: &Env) -> Result<String, Error> {
    Ok(daemon_setting(env, "OVERLORD_API_HOST")?.unwrap_or_else(|| "127.0.0.1".to_owned()))
}

/// `backup.target` (`overlordd.json`, else `$OVERLORD_BACKUP_TARGET`): where the next backup goes; none when unset.
pub fn configured_backup_target(env: &Env) -> Result<Option<String>, Error> {
    daemon_setting(env, "OVERLORD_BACKUP_TARGET")
}

/// `backup.workspace`: the workspace that holds the hourly `backup` cron row; none when unset. A file-only setting: no
/// environment variable stands for it.
pub fn backup_workspace(env: &Env) -> Result<Option<String>, Error> {
    daemon_setting(env, BACKUP_WORKSPACE)
}

/// [`configured_backup_target`], refused when unset: a backup has nowhere to go.
pub fn backup_target(env: &Env) -> Result<String, Error> {
    configured_backup_target(env)?.ok_or_else(|| {
        Error::refused(
            "no backup target: set backup.target (`overlord config set backup.target host:path`)"
                .to_owned(),
        )
    })
}

// ── The rows ────────────────────────────────────────────────────────────────────────────────────────────────────────

/// One host-wide row: the variable it stands for, how it reads and what it refuses.
#[derive(Debug, Clone, Copy)]
pub struct DaemonRow {
    pub id: &'static str,
    pub name: &'static str,
    pub section: Section,
    pub label: &'static str,
    pub note: fn() -> String,
    pub applies: Applies,
    pub current: fn(&Env) -> Result<String, Error>,
    pub check: fn(&Env, &str) -> Result<(), Error>,
    /// The row's [`Setting::warning`](super::row::Setting::warning): only a callout-level fact, never what a bad value
    /// obviously breaks.
    pub warning: Option<&'static str>,
    pub control: fn() -> Control,
    /// The value with neither the file nor the environment set; none where the code holds none worth naming.
    pub fallback: Option<fn() -> String>,
}

/// A timeout-policy daemon row's value, in seconds: the number the file or the environment holds, else `default`. A
/// value that is no whole number of 1 or more reads as unset, as [`job_consumers`] has it, so a hand-edited file
/// cannot make a timeout zero or negative.
pub fn daemon_number(env: &Env, id: &str, default: i64) -> Result<i64, Error> {
    let stored = daemon_setting(env, id)?;
    Ok(js_parse_int(stored.as_deref().unwrap_or(""))
        .filter(|n| *n >= 1)
        .unwrap_or(default))
}

/// What [`write_daemon_row`] refuses for a timeout-policy row: anything but a whole number of 1 or more. The floor is
/// 1 s: a timeout of 0 makes every wait endless, and a negative one makes it immediate.
fn check_number(id: &str, v: &str) -> Result<(), Error> {
    if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) || v.bytes().all(|b| b == b'0') {
        return Err(Error::refused(format!(
            "{id} takes a whole number of at least 1; not {}",
            repr(v)
        )));
    }
    Ok(())
}

fn otel_protocol(env: &Env) -> Result<String, Error> {
    Ok(daemon_setting(env, "OTEL_EXPORTER_OTLP_PROTOCOL")?
        .unwrap_or_else(|| otel::OTEL_PROTOCOLS[0].to_owned()))
}

fn switch(id: &str, v: &str) -> Result<(), Error> {
    otel::check_switch(id, v)
}

fn text_mono() -> Control {
    Control::Text {
        secret: false,
        mono: true,
    }
}

/// Every host-wide row, by id, in `config get`'s order within each slot.
pub const DAEMON_ROWS: &[DaemonRow] = &[
    DaemonRow {
        id: crate::github_broker::TOKEN_SOURCE_SETTING,
        name: crate::github_broker::TOKEN_SOURCE_SETTING,
        section: Section::Merge,
        label: "GitHub token source",
        note: || {
            "For every workspace on this Mac: where the GitHub tokens overlordd hands its sessions come from. `account`: the signed-in `gh` account's own token, which lasts until revoked. `app`: short-lived installation tokens of the GitHub App registered in the state dir; refused while no App is registered. Applies at once, to the next token a session asks for: no restart, no session ends.".to_owned()
        },
        applies: Applies::Live,
        current: |env| {
            Ok(
                daemon_setting(env, crate::github_broker::TOKEN_SOURCE_SETTING)?
                    .unwrap_or_else(|| "account".to_owned()),
            )
        },
        check: |env, v| crate::github_broker::check_token_source(env, v),
        warning: None,
        control: || Control::Enum {
            values: vec!["account".to_owned(), "app".to_owned()],
        },
        fallback: Some(|| "account".to_owned()),
    },
    DaemonRow {
        id: JOB_CONSUMERS,
        name: "OVERLORD_JOB_CONSUMERS",
        section: Section::Capacity,
        label: "Background job workers",
        note: || {
            "For every workspace on this Mac: how many queued jobs (scans, backups, syncs) run at once.".to_owned()
        },
        applies: Applies::Restart,
        current: |env| Ok(job_consumers(env)?.to_string()),
        check: |_, v| {
            if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
                return Err(Error::refused(format!(
                    "capacity.job-consumers takes a whole number, 0 or more; not {}",
                    repr(v)
                )));
            }
            Ok(())
        },
        warning: None,
        control: || Control::Number { min: 0 },
        fallback: Some(|| JOB_CONSUMERS_DEFAULT.to_string()),
    },
    DaemonRow {
        id: PROCESSES_ENABLED,
        name: "OVERLORD_PROCESSES",
        section: Section::Capacity,
        label: "Processing queue",
        note: || {
            "For every workspace on this Mac. On: sessions' builds, tests and linters wait for room in CPU and memory. Off: they run at once.".to_owned()
        },
        applies: Applies::Live,
        current: |env| {
            Ok(daemon_setting(env, "OVERLORD_PROCESSES")?.unwrap_or_else(|| "off".to_owned()))
        },
        check: |_, v| switch(PROCESSES_ENABLED, v),
        warning: None,
        control: || Control::Switch,
        fallback: Some(|| "off".to_owned()),
    },
    DaemonRow {
        id: crate::plugins::dev::DEV_DIRS_ID,
        name: crate::plugins::dev::DEV_DIRS_ENV,
        section: Section::Panel,
        label: "Plugin dev folders",
        note: || {
            "For every workspace on this Mac: plugin folders under development, comma separated, each an absolute path or one under ~/. Each shows its dock screens as `<name>@dev` without an install, reloads when a file under its web/ is saved, and loads its skills and MCP servers into the sessions started after the change. `overlord plugin check <folder>` says what is wrong with one.".to_owned()
        },
        applies: Applies::Live,
        current: |env| {
            Ok(daemon_setting(env, crate::plugins::dev::DEV_DIRS_ENV)?.unwrap_or_default())
        },
        check: |_, v| crate::plugins::dev::check_dev_dirs(v),
        warning: None,
        control: text_mono,
        fallback: Some(String::new),
    },
    DaemonRow {
        id: crate::plugins::screenshot::CHROME_ID,
        name: crate::plugins::screenshot::CHROME_ENV,
        section: Section::Panel,
        label: "Chrome for plugin screenshots",
        note: || {
            "For every workspace on this Mac: the Chrome or Chromium `overlord plugin screenshot` renders a plugin's screens with, an absolute path or a program on PATH. Empty: the Chrome omp downloaded (~/.omp/puppeteer), else google-chrome or chromium on PATH.".to_owned()
        },
        applies: Applies::Live,
        current: |env| {
            Ok(daemon_setting(env, crate::plugins::screenshot::CHROME_ENV)?.unwrap_or_default())
        },
        check: |_, _| Ok(()),
        warning: None,
        control: text_mono,
        fallback: Some(String::new),
    },
    DaemonRow {
        id: crate::plugins::marketplace::MARKETPLACE_ID,
        name: crate::plugins::marketplace::MARKETPLACE_ENV,
        section: Section::Panel,
        label: "Plugin marketplace",
        note: || {
            "For every workspace on this Mac: the omp marketplace Settings → Marketplaces offers to add, as owner/repo, a git URL or a local path. Overlord's own plugins are in Les-Sherpas/overlord-plugins.".to_owned()
        },
        applies: Applies::Live,
        current: |env| crate::plugins::marketplace::marketplace(env),
        check: |_, v| crate::plugins::marketplace::check_marketplace(v),
        warning: None,
        control: text_mono,
        fallback: Some(|| crate::plugins::marketplace::DEFAULT_MARKETPLACE.to_owned()),
    },
    // The timeout policy's Capacity rows: the CLI's own verb timeout, a node's approvals, doctor's steps,
    // and the processing queue's waits.
    DaemonRow {
        id: "client.verb-timeout-seconds",
        name: VERB_TIMEOUT,
        section: Section::Capacity,
        label: "CLI verb timeout: seconds a verb may run on overlordd",
        note: || {
            "A CLI verb may run this long on overlordd (dispatch, wait-joined hold the request). 10 min default; a caller that really waits passes --timeout".to_owned()
        },
        applies: Applies::Live,
        current: |env| Ok(daemon_number(env, VERB_TIMEOUT, VERB_TIMEOUT_DEFAULT)?.to_string()),
        check: |_, v| check_number("client.verb-timeout-seconds", v),
        warning: None,
        control: || Control::Number { min: 1 },
        fallback: Some(|| VERB_TIMEOUT_DEFAULT.to_string()),
    },
    DaemonRow {
        id: "nodes.approval-request-ttl-seconds",
        name: APPROVAL_REQUEST_TTL,
        section: Section::Capacity,
        label: "Approval request TTL: seconds a node keeps an unanswered request",
        note: || {
            "A node keeps an unanswered approval request this long, then forgets it. 1 h: an approval is a security grant. Read when the node daemon starts: restart it to change this".to_owned()
        },
        applies: Applies::Restart,
        current: |env| {
            Ok(daemon_number(env, APPROVAL_REQUEST_TTL, APPROVAL_REQUEST_TTL_DEFAULT)?.to_string())
        },
        check: |_, v| check_number("nodes.approval-request-ttl-seconds", v),
        warning: None,
        control: || Control::Number { min: 1 },
        fallback: Some(|| APPROVAL_REQUEST_TTL_DEFAULT.to_string()),
    },
    DaemonRow {
        id: "nodes.approval-run-seconds",
        name: APPROVAL_RUN,
        section: Section::Capacity,
        label: "Approval run: seconds an approved command may run on a node",
        note: || {
            "An approved command may run on a node this long. 1 h (keep): an approved command on a node. Read when the node daemon starts: restart it to change this".to_owned()
        },
        applies: Applies::Restart,
        current: |env| Ok(daemon_number(env, APPROVAL_RUN, APPROVAL_RUN_DEFAULT)?.to_string()),
        check: |_, v| check_number("nodes.approval-run-seconds", v),
        warning: None,
        control: || Control::Number { min: 1 },
        fallback: Some(|| APPROVAL_RUN_DEFAULT.to_string()),
    },
    DaemonRow {
        id: "doctor.step-timeout-seconds",
        name: DOCTOR_STEP_TIMEOUT,
        section: Section::Capacity,
        label: "Doctor step timeout: seconds one fix step may take",
        note: || {
            "One doctor fix step (download/unpack) may take this long. 15 min (keep): a cold-network download".to_owned()
        },
        applies: Applies::Live,
        current: |env| {
            Ok(daemon_number(env, DOCTOR_STEP_TIMEOUT, DOCTOR_STEP_TIMEOUT_DEFAULT)?.to_string())
        },
        check: |_, v| check_number("doctor.step-timeout-seconds", v),
        warning: None,
        control: || Control::Number { min: 1 },
        fallback: Some(|| DOCTOR_STEP_TIMEOUT_DEFAULT.to_string()),
    },
    DaemonRow {
        id: "processes.queue-wait-seconds",
        name: QUEUE_WAIT,
        section: Section::Capacity,
        label: "Queue wait: seconds a run waits for room before it runs at once",
        note: || {
            "Default wait of a run_process request for its admit. 15 min waiting for room"
                .to_owned()
        },
        applies: Applies::Live,
        current: |env| Ok(daemon_number(env, QUEUE_WAIT, QUEUE_WAIT_DEFAULT)?.to_string()),
        check: |_, v| check_number("processes.queue-wait-seconds", v),
        warning: None,
        control: || Control::Number { min: 1 },
        fallback: Some(|| QUEUE_WAIT_DEFAULT.to_string()),
    },
    DaemonRow {
        id: "processes.run-seconds",
        name: RUN,
        section: Section::Capacity,
        label: "Run time: seconds a run_process command may take",
        note: || {
            "Default run time of a run_process command. 30 min (keep): exempt under the rule"
                .to_owned()
        },
        applies: Applies::Live,
        current: |env| Ok(daemon_number(env, RUN, RUN_DEFAULT)?.to_string()),
        check: |_, v| check_number("processes.run-seconds", v),
        warning: None,
        control: || Control::Number { min: 1 },
        fallback: Some(|| RUN_DEFAULT.to_string()),
    },
    DaemonRow {
        id: "processes.run-max-seconds",
        name: RUN_MAX,
        section: Section::Capacity,
        label: "Run ceiling: seconds the longest run_process run may take",
        note: || "Ceiling on either of the two above. 2 h (keep): the ceiling".to_owned(),
        applies: Applies::Live,
        current: |env| Ok(daemon_number(env, RUN_MAX, RUN_MAX_DEFAULT)?.to_string()),
        check: |_, v| check_number("processes.run-max-seconds", v),
        warning: None,
        control: || Control::Number { min: 1 },
        fallback: Some(|| RUN_MAX_DEFAULT.to_string()),
    },
    // The timeout policy's MCP logins rows.
    DaemonRow {
        id: "mcp-auth.check-every-seconds",
        name: MCP_CHECK_EVERY,
        section: Section::McpLogins,
        label: "MCP auth check: seconds between two checks of every server's auth",
        note: || {
            "How often every MCP server's auth is checked. 15 min. The timeouts review recommends 5 min: cheap and notices a dead token sooner".to_owned()
        },
        applies: Applies::Live,
        current: |env| {
            Ok(daemon_number(env, MCP_CHECK_EVERY, MCP_CHECK_EVERY_DEFAULT)?.to_string())
        },
        check: |_, v| check_number("mcp-auth.check-every-seconds", v),
        warning: None,
        control: || Control::Number { min: 1 },
        fallback: Some(|| MCP_CHECK_EVERY_DEFAULT.to_string()),
    },
    DaemonRow {
        id: "mcp-auth.reload-limit-seconds",
        name: MCP_RELOAD_LIMIT,
        section: Section::McpLogins,
        label: "MCP reload limit: seconds to wait on one busy session's turn",
        note: || {
            "Longest an MCP reload waits on one busy session's turn. 15 min, then retry later"
                .to_owned()
        },
        applies: Applies::Live,
        current: |env| {
            Ok(daemon_number(env, MCP_RELOAD_LIMIT, MCP_RELOAD_LIMIT_DEFAULT)?.to_string())
        },
        check: |_, v| check_number("mcp-auth.reload-limit-seconds", v),
        warning: None,
        control: || Control::Number { min: 1 },
        fallback: Some(|| MCP_RELOAD_LIMIT_DEFAULT.to_string()),
    },
    DaemonRow {
        id: "worktree.command",
        name: "OVERLORD_WORKTREE_COMMAND",
        section: Section::Capacity,
        label: "Ticket worktree command",
        note: || {
            "For every workspace on this Mac: the command a dispatch runs in the ticket's repository to make its worktree (words split on spaces, no shell), with {branch} (required), {base}, {repo}, {slug} and {path} filled in. Its last stdout line is the worktree's path. Empty uses `git worktree add` under the worktree root; example: wt --no-cd {branch} {base}.".to_owned()
        },
        applies: Applies::Live,
        current: |env| Ok(daemon_setting(env, "OVERLORD_WORKTREE_COMMAND")?.unwrap_or_default()),
        check: |_, v| crate::swarm::worktree::parse_command(v).map(|_| ()),
        warning: None,
        control: text_mono,
        fallback: Some(String::new),
    },
    DaemonRow {
        id: "worktree.root",
        name: "OVERLORD_WORKTREES",
        section: Section::Capacity,
        label: "Ticket worktree root",
        note: || {
            "For every workspace on this Mac: where the built-in puts a ticket's worktree, as <root>/<repository>/<slug>. Unused while a worktree command is set.".to_owned()
        },
        applies: Applies::Live,
        current: |env| {
            Ok(crate::swarm::worktree::worktrees_root(env)?
                .to_string_lossy()
                .into_owned())
        },
        check: |_, v| {
            if !std::path::Path::new(v).is_absolute() {
                return Err(Error::refused(format!(
                    "worktree.root takes an absolute path, not {}",
                    repr(v)
                )));
            }
            Ok(())
        },
        warning: None,
        control: text_mono,
        fallback: None,
    },
    DaemonRow {
        id: HIBERNATE_AFTER,
        name: HIBERNATE_AFTER,
        section: Section::Sessions,
        label: "Hibernate idle sessions after (minutes)",
        note: || {
            "For every workspace on this Mac: a session's agent idle this long (no turn, no question, no tool or process running, nobody watching it) is stopped and its build output (CACHEDIR.TAG-signed directories such as target/) trimmed; its conversation is kept, and anything sent to it resumes it first. 0 never hibernates. The main session never hibernates. Read once by each daemon that runs sessions (overlordd and a node's), when it starts: restart it to change this".to_owned()
        },
        applies: Applies::Restart,
        current: |env| Ok(hibernate_after_minutes(env)?.to_string()),
        check: |_, v| {
            if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
                return Err(Error::refused(format!(
                    "{HIBERNATE_AFTER} takes a whole number of minutes, 0 or more; not {}",
                    repr(v)
                )));
            }
            Ok(())
        },
        warning: None,
        control: || Control::Number { min: 0 },
        fallback: Some(|| HIBERNATE_AFTER_DEFAULT.to_string()),
    },
    // The timeout policy's Sessions row: a summarizing (compaction) command's own timeout.
    DaemonRow {
        id: "rpc.compact-timeout-seconds",
        name: COMPACT_TIMEOUT,
        section: Section::Sessions,
        label: "Compaction timeout: seconds a summarizing command may take",
        note: || {
            "A summarizing (compaction) command may take this long. 10 min: already a slow model call. Read once by each daemon that runs sessions (overlordd and a node's), when it starts: restart it to change this".to_owned()
        },
        applies: Applies::Restart,
        current: |env| {
            Ok(daemon_number(env, COMPACT_TIMEOUT, COMPACT_TIMEOUT_DEFAULT)?.to_string())
        },
        check: |_, v| check_number("rpc.compact-timeout-seconds", v),
        warning: None,
        control: || Control::Number { min: 1 },
        fallback: Some(|| COMPACT_TIMEOUT_DEFAULT.to_string()),
    },
    DaemonRow {
        id: "mimic.url",
        name: "OVERLORD_MIMIC_URL",
        section: Section::Models,
        label: "Mimic address",
        note: || {
            "For every workspace on this Mac: where Mimic, the gateway every model call goes through, answers: http://localhost:8787 on this Mac, https://<server> for a remote one.".to_owned()
        },
        applies: Applies::Live,
        current: |env| Ok(crate::mimic::config::url(env)?.unwrap_or_default()),
        check: |_, v| crate::mimic::config::normalize_url(v).map(|_| ()),
        warning: None,
        control: text_mono,
        fallback: None,
    },
    DaemonRow {
        id: crate::mimic::config::NODE_URL_ROW,
        name: crate::mimic::config::NODE_URL_SETTING,
        section: Section::Models,
        label: "Mimic address for nodes",
        note: || {
            "Where machines enrolled as nodes of this Overlord reach the same Mimic, when it is not the Mimic address: a server's Mimic this Overlord reaches on its own host, which nodes reach by its tailnet name. Empty: the Mimic address. Each node gets its own key there when it enrolls.".to_owned()
        },
        applies: Applies::Live,
        current: |env| {
            Ok(daemon_setting(env, crate::mimic::config::NODE_URL_SETTING)?
                .map(|v| crate::mimic::config::normalize_node_url(&v))
                .transpose()?
                .unwrap_or_default())
        },
        check: |_, v| crate::mimic::config::normalize_node_url(v).map(|_| ()),
        warning: None,
        control: text_mono,
        fallback: None,
    },
    DaemonRow {
        id: crate::browser::SOCKET_ROW,
        name: crate::browser::SOCKET_SETTING,
        section: Section::Capacity,
        label: "Server browser socket",
        note: || {
            "For every workspace on this host: the Unix socket of the server's Chrome (`overlord __browser-host`), such as /run/overlord-chrome/cdp.sock. Set: the roles allowed it drive that Chrome and the Browser page shows its tabs. Empty: there is no server browser.".to_owned()
        },
        applies: Applies::Restart,
        current: |env| Ok(daemon_setting(env, crate::browser::SOCKET_SETTING)?.unwrap_or_default()),
        check: |_, v| crate::browser::check_socket(v),
        warning: None,
        control: text_mono,
        fallback: None,
    },
    DaemonRow {
        id: crate::browser::PORT_ROW,
        name: crate::browser::PORT_SETTING,
        section: Section::Capacity,
        label: "Server browser port",
        note: || {
            "The loopback port sessions' omp attaches to for the server browser; nothing outside this host reaches it.".to_owned()
        },
        applies: Applies::Restart,
        current: |env| Ok(crate::browser::port(env)?.to_string()),
        check: |_, v| crate::browser::check_port(v).map(|_| ()),
        warning: None,
        control: || Control::Number { min: 1024 },
        fallback: Some(|| crate::browser::PORT_DEFAULT.to_string()),
    },
    DaemonRow {
        id: crate::vigie::config::ENABLED_ROW,
        name: crate::vigie::config::ENABLED_SETTING,
        section: Section::Vigie,
        label: "Todos from Vigie",
        note: || {
            "For every workspace on this Mac. On: the Inbox, the todo tools and the Scouts settings appear (Panel → Show Todos must be on too). Off: they are hidden and sessions cannot use them; the todos stay in Vigie."
                .to_owned()
        },
        applies: Applies::Live,
        current: |env| {
            Ok(daemon_setting(env, crate::vigie::config::ENABLED_SETTING)?
                .unwrap_or_else(|| "off".to_owned()))
        },
        check: |_, v| crate::vigie::config::check_enabled(v),
        warning: None,
        control: || Control::Switch,
        fallback: Some(|| "off".to_owned()),
    },
    DaemonRow {
        id: crate::vigie::config::URL_ROW,
        name: crate::vigie::config::URL_SETTING,
        section: Section::Vigie,
        label: "Vigie address",
        note: || {
            "For every workspace on this Mac: where Vigie, the service that holds the todos, answers: http://localhost:7381 on this Mac, https://<server> for a remote one."
                .to_owned()
        },
        applies: Applies::Live,
        current: |env| Ok(crate::vigie::config::url(env)?.unwrap_or_default()),
        check: |_, v| crate::vigie::config::normalize_url(v).map(|_| ()),
        warning: None,
        control: text_mono,
        fallback: None,
    },
    DaemonRow {
        id: crate::vigie::config::HOME_ROW,
        name: crate::vigie::config::HOME_SETTING,
        section: Section::Vigie,
        label: "Vigie home workspace",
        note: || {
            "For every workspace on this Mac: the workspace whose main session Vigie's notices go to (a scan report), and whose stop and `panel.section.todos` pause the scouts.".to_owned()
        },
        applies: Applies::Live,
        current: |env| crate::vigie::config::home_setting(env),
        check: |_, v| crate::vigie::config::check_home(v),
        warning: None,
        control: text_mono,
        fallback: None,
    },
    DaemonRow {
        id: BACKUP_TARGET,
        name: "OVERLORD_BACKUP_TARGET",
        section: Section::Backup,
        label: "Backup target",
        note: || {
            "For every workspace on this Mac: where the next backup goes, as host:path.".to_owned()
        },
        applies: Applies::Live,
        current: |env| Ok(configured_backup_target(env)?.unwrap_or_default()),
        check: |_, v| {
            if v.chars().any(char::is_whitespace) {
                return Err(Error::refused(format!(
                    "backup.target is one rsync destination (host:path), not {}",
                    repr(v)
                )));
            }
            Ok(())
        },
        warning: None,
        control: text_mono,
        fallback: None,
    },
    DaemonRow {
        id: BACKUP_WORKSPACE,
        name: BACKUP_WORKSPACE,
        section: Section::Backup,
        label: "Backup workspace",
        note: || {
            "For every workspace on this Mac: the workspace that holds the hourly `backup` schedule row, as its key. Unset, no backup is scheduled. A second host must not name the same target and workspace: its pruning would delete the other's backups.".to_owned()
        },
        applies: Applies::Restart,
        current: |env| Ok(backup_workspace(env)?.unwrap_or_default()),
        check: |_, v| {
            if v.starts_with('/') && !v.contains(char::is_whitespace) {
                return Ok(());
            }
            Err(Error::refused(format!(
                "backup.workspace is a workspace's key, an absolute path such as /path/to/workspace, not {}",
                repr(v)
            )))
        },
        warning: None,
        control: text_mono,
        fallback: None,
    },
    DaemonRow {
        id: BACKUP_RECIPIENT,
        name: "OVERLORD_BACKUP_RECIPIENT",
        section: Section::Backup,
        label: "Backup age recipient",
        note: || {
            "For every workspace on this Mac: the next backup and the next stored secret are sealed to it. Empty: the public half of the backup identity file's key.".to_owned()
        },
        applies: Applies::Live,
        current: |env| Ok(age::recipient_or_none(env)?.unwrap_or_default()),
        check: |_, v| {
            if !age::is_recipient(v) {
                return Err(Error::refused(format!(
                    "backup.recipient takes an age public key (age1…), not {}",
                    repr(v)
                )));
            }
            Ok(())
        },
        warning: Some(
            "Every secret stored and every backup taken from now on is sealed to this key: one the backup identity can't open leaves them unreadable.",
        ),
        control: text_mono,
        fallback: None,
    },
    DaemonRow {
        id: BACKUP_IDENTITY,
        name: "SOPS_AGE_KEY_FILE",
        section: Section::Backup,
        label: "Backup age identity file",
        note: || {
            "For every workspace on this Mac: the next secret read and backup restore open with it."
                .to_owned()
        },
        applies: Applies::Live,
        current: |env| {
            Ok(age::identity_path(env, None)?
                .to_string_lossy()
                .into_owned())
        },
        // A missing or empty file is a refusal of the value, not a crash of the verb.
        check: |env, v| age::identities(env, Some(Path::new(v))).map(|_| ()),
        warning: None,
        control: text_mono,
        fallback: None,
    },
    DaemonRow {
        id: "otel.enabled",
        name: "OVERLORD_OTEL_ENABLED",
        section: Section::Telemetry,
        label: "OpenTelemetry export",
        note: || {
            "For every workspace on this Mac. On: traces and metrics are sent to your OpenTelemetry collector.".to_owned()
        },
        applies: Applies::Restart,
        current: |env| {
            Ok(daemon_setting(env, "OVERLORD_OTEL_ENABLED")?.unwrap_or_else(|| "off".to_owned()))
        },
        check: |_, v| switch("otel.enabled", v),
        warning: None,
        control: || Control::Switch,
        fallback: Some(|| "off".to_owned()),
    },
    DaemonRow {
        id: "otel.logs",
        name: "OVERLORD_OTEL_LOGS",
        section: Section::Telemetry,
        label: "Export log lines",
        note: || {
            "With OpenTelemetry export on, overlord's log lines are sent too, as they are."
                .to_owned()
        },
        applies: Applies::Restart,
        current: |env| {
            Ok(daemon_setting(env, "OVERLORD_OTEL_LOGS")?.unwrap_or_else(|| "off".to_owned()))
        },
        check: |_, v| switch("otel.logs", v),
        warning: Some(
            "Log lines are free text: error messages, paths and whatever a provider or a tool answered. On, they leave this Mac as written.",
        ),
        control: || Control::Switch,
        fallback: Some(|| "off".to_owned()),
    },
    DaemonRow {
        id: "otel.endpoint",
        name: "OTEL_EXPORTER_OTLP_ENDPOINT",
        section: Section::Telemetry,
        label: "OTLP endpoint",
        note: || {
            format!(
                "Your collector's base URL. Empty: {} over HTTP, {} over gRPC.",
                otel::default_endpoint("http/protobuf"),
                otel::default_endpoint("grpc")
            )
        },
        applies: Applies::Restart,
        current: |env| {
            Ok(match daemon_setting(env, "OTEL_EXPORTER_OTLP_ENDPOINT")? {
                Some(endpoint) => endpoint,
                None => otel::default_endpoint(&otel_protocol(env)?).to_owned(),
            })
        },
        check: |_, v| otel::check_endpoint(v),
        warning: None,
        control: text_mono,
        fallback: None,
    },
    DaemonRow {
        id: "otel.protocol",
        name: "OTEL_EXPORTER_OTLP_PROTOCOL",
        section: Section::Telemetry,
        label: "OTLP protocol",
        note: || "How workspace talks to the collector.".to_owned(),
        applies: Applies::Restart,
        current: otel_protocol,
        check: |_, v| otel::check_protocol(v),
        warning: None,
        control: || Control::Enum {
            values: otel::OTEL_PROTOCOLS
                .iter()
                .map(|p| (*p).to_owned())
                .collect(),
        },
        fallback: Some(|| otel::OTEL_PROTOCOLS[0].to_owned()),
    },
    DaemonRow {
        id: "otel.service.name",
        name: "OTEL_SERVICE_NAME",
        section: Section::Telemetry,
        label: "Service name",
        note: || "The service name on everything sent.".to_owned(),
        applies: Applies::Restart,
        current: |env| {
            Ok(daemon_setting(env, "OTEL_SERVICE_NAME")?
                .unwrap_or_else(|| otel::OTEL_SERVICE_DEFAULT.to_owned()))
        },
        check: |_, v| otel::check_service_name(v),
        warning: None,
        control: || Control::Text {
            secret: false,
            mono: false,
        },
        fallback: Some(|| otel::OTEL_SERVICE_DEFAULT.to_owned()),
    },
    DaemonRow {
        id: "otel.sample_ratio",
        name: "OTEL_TRACES_SAMPLER_ARG",
        section: Section::Telemetry,
        label: "Trace sample ratio",
        note: || "The share of traces kept, from 0 to 1.".to_owned(),
        applies: Applies::Restart,
        current: |env| {
            Ok(daemon_setting(env, "OTEL_TRACES_SAMPLER_ARG")?
                .unwrap_or_else(|| otel::OTEL_RATIO_DEFAULT.to_owned()))
        },
        check: |_, v| otel::check_ratio(v),
        warning: None,
        control: text_mono,
        fallback: Some(|| otel::OTEL_RATIO_DEFAULT.to_owned()),
    },
    // The timeout policy: the upgrade's own clocks, the Vigie inbox retention, the secrets self-service's
    // cooldown and grant, a lavish capability link's life, and the backup pruner's retention.
    DaemonRow {
        id: "upgrade.step-timeout-seconds",
        name: UPGRADE_STEP_TIMEOUT,
        section: Section::Upgrade,
        label: "Upgrade step timeout: seconds one runtime step may take",
        note: || {
            "One runtime step (a bun download on a cold cache) may take this long. 30 min (keep): a cold bun download".to_owned()
        },
        applies: Applies::Live,
        current: |env| {
            Ok(daemon_number(env, UPGRADE_STEP_TIMEOUT, UPGRADE_STEP_TIMEOUT_DEFAULT)?.to_string())
        },
        check: |_, v| check_number("upgrade.step-timeout-seconds", v),
        warning: None,
        control: || Control::Number { min: 1 },
        fallback: Some(|| UPGRADE_STEP_TIMEOUT_DEFAULT.to_string()),
    },
    DaemonRow {
        id: "upgrade.download-timeout-seconds",
        name: UPGRADE_DOWNLOAD_TIMEOUT,
        section: Section::Upgrade,
        label: "Upgrade download timeout: seconds a release download may take",
        note: || {
            "A release download may take this long. 15 min (keep): tens of megabytes".to_owned()
        },
        applies: Applies::Live,
        current: |env| {
            Ok(daemon_number(
                env,
                UPGRADE_DOWNLOAD_TIMEOUT,
                UPGRADE_DOWNLOAD_TIMEOUT_DEFAULT,
            )?
            .to_string())
        },
        check: |_, v| check_number("upgrade.download-timeout-seconds", v),
        warning: None,
        control: || Control::Number { min: 1 },
        fallback: Some(|| UPGRADE_DOWNLOAD_TIMEOUT_DEFAULT.to_string()),
    },
    DaemonRow {
        id: "upgrade.release-poll-seconds",
        name: RELEASE_POLL,
        section: Section::Upgrade,
        label: "Release poll: seconds the cached newest release may grow old",
        note: || {
            "The cached newest release is re-read from GitHub only when older than this: a new release can go unnoticed this long. 1 h: a release noticed an hour late costs nothing".to_owned()
        },
        applies: Applies::Live,
        current: |env| Ok(daemon_number(env, RELEASE_POLL, RELEASE_POLL_DEFAULT)?.to_string()),
        check: |_, v| check_number("upgrade.release-poll-seconds", v),
        warning: None,
        control: || Control::Number { min: 1 },
        fallback: Some(|| RELEASE_POLL_DEFAULT.to_string()),
    },
    DaemonRow {
        id: "upgrade.countdown-seconds",
        name: UPGRADE_COUNTDOWN,
        section: Section::Upgrade,
        label: "Upgrade countdown: seconds an automatic upgrade is announced",
        note: || {
            "How long an automatic upgrade is announced before it fires. 10 min. The timeouts review recommends 5 min before an automatic upgrade fires".to_owned()
        },
        applies: Applies::Live,
        current: |env| {
            Ok(daemon_number(env, UPGRADE_COUNTDOWN, UPGRADE_COUNTDOWN_DEFAULT)?.to_string())
        },
        check: |_, v| check_number("upgrade.countdown-seconds", v),
        warning: None,
        control: || Control::Number { min: 1 },
        fallback: Some(|| UPGRADE_COUNTDOWN_DEFAULT.to_string()),
    },
    DaemonRow {
        id: "upgrade.no-result-seconds",
        name: UPGRADE_NO_RESULT,
        section: Section::Upgrade,
        label: "Upgrade no result: seconds before a silent handoff reads failed",
        note: || {
            "An upgrade handoff with no install and no result by then is reported failed. 1.5 h. The timeouts review recommends 30 min: past that the upgrade has failed".to_owned()
        },
        applies: Applies::Live,
        current: |env| {
            Ok(daemon_number(env, UPGRADE_NO_RESULT, UPGRADE_NO_RESULT_DEFAULT)?.to_string())
        },
        check: |_, v| check_number("upgrade.no-result-seconds", v),
        warning: None,
        control: || Control::Number { min: 1 },
        fallback: Some(|| UPGRADE_NO_RESULT_DEFAULT.to_string()),
    },
    DaemonRow {
        id: crate::api::auth::google::CLIENT_ID_ROW,
        name: crate::api::auth::google::CLIENT_ID_SETTING,
        section: Section::Secrets,
        label: "Google sign-in client id",
        note: || {
            "For every workspace on this Mac: the client id of this install's own Google OAuth client, which the web app's \"Sign in with Google\" uses. Create it in Google Cloud Console → APIs & Services → Clients, of type Desktop app (no redirect URI to register: Google accepts http://localhost and http://127.0.0.1 on any port for it), and set its client secret as the perso secret GOOGLE_CLIENT_SECRET. Unset: Google sign-in is off, and everything else works.".to_owned()
        },
        applies: Applies::Live,
        current: |env| Ok(crate::api::auth::google::client_id(env)?.unwrap_or_default()),
        check: |_, v| crate::api::auth::google::check_client_id(v),
        warning: None,
        control: text_mono,
        fallback: Some(String::new),
    },
    DaemonRow {
        id: "secrets.cooldown-seconds",
        name: SECRET_COOLDOWN,
        section: Section::Secrets,
        label: "Secret cooldown: seconds between two applied secret changes",
        note: || {
            "After an applied secret change, the next one is refused for this long.".to_owned()
        },
        applies: Applies::Live,
        current: |env| {
            Ok(daemon_number(env, SECRET_COOLDOWN, SECRET_COOLDOWN_DEFAULT)?.to_string())
        },
        check: |_, v| check_number("secrets.cooldown-seconds", v),
        warning: None,
        control: || Control::Number { min: 1 },
        fallback: Some(|| SECRET_COOLDOWN_DEFAULT.to_string()),
    },
    DaemonRow {
        id: "secrets.authorization-ttl-seconds",
        name: SECRET_AUTHORIZATION_TTL,
        section: Section::Secrets,
        label: "Authorization TTL: seconds a secret-change grant stays good",
        note: || "A secret-change grant stays good this long if no change spends it.".to_owned(),
        applies: Applies::Live,
        current: |env| {
            Ok(daemon_number(
                env,
                SECRET_AUTHORIZATION_TTL,
                SECRET_AUTHORIZATION_TTL_DEFAULT,
            )?
            .to_string())
        },
        check: |_, v| check_number("secrets.authorization-ttl-seconds", v),
        warning: None,
        control: || Control::Number { min: 1 },
        fallback: Some(|| SECRET_AUTHORIZATION_TTL_DEFAULT.to_string()),
    },
    DaemonRow {
        id: "vigie.inbox-keep-days",
        name: INBOX_KEEP,
        section: Section::Vigie,
        label: "Inbox retention: days of Vigie deliveries kept",
        note: || "Vigie inbox rows are kept this long.".to_owned(),
        applies: Applies::Live,
        current: |env| Ok(daemon_number(env, INBOX_KEEP, INBOX_KEEP_DEFAULT)?.to_string()),
        check: |_, v| check_number("vigie.inbox-keep-days", v),
        warning: None,
        control: || Control::Number { min: 1 },
        fallback: Some(|| INBOX_KEEP_DEFAULT.to_string()),
    },
    DaemonRow {
        id: "backup.keep",
        name: BACKUP_KEEP,
        section: Section::Backup,
        label: "Backup retention: seconds of backups kept",
        note: || "Backups kept: 48 hourly, 30 daily.".to_owned(),
        applies: Applies::Live,
        current: |env| Ok(daemon_number(env, BACKUP_KEEP, BACKUP_KEEP_DEFAULT)?.to_string()),
        check: |_, v| check_number("backup.keep", v),
        warning: None,
        control: || Control::Number { min: 1 },
        fallback: Some(|| BACKUP_KEEP_DEFAULT.to_string()),
    },
    DaemonRow {
        id: "lavish.capability-ttl-seconds",
        name: CAPABILITY_TTL,
        section: Section::Panel,
        label: "Capability TTL: seconds a lavish capability link opens",
        note: || {
            "A lavish page capability link opens this long. 12 h. The timeouts review recommends 1 h: a capability link opens for an hour, not 12. Holds at once, for links already handed out too".to_owned()
        },
        applies: Applies::Live,
        current: |env| Ok(daemon_number(env, CAPABILITY_TTL, CAPABILITY_TTL_DEFAULT)?.to_string()),
        check: |_, v| check_number("lavish.capability-ttl-seconds", v),
        warning: None,
        control: || Control::Number { min: 1 },
        fallback: Some(|| CAPABILITY_TTL_DEFAULT.to_string()),
    },
];

/// [`HIBERNATE_AFTER`]'s minutes: the number the file or the environment holds, 0 included, else the default. A value
/// that is no whole number of 0 or more reads as unset.
pub fn hibernate_after_minutes(env: &Env) -> Result<i64, Error> {
    let stored = daemon_setting(env, HIBERNATE_AFTER)?;
    Ok(js_parse_int(stored.as_deref().unwrap_or(""))
        .filter(|n| *n >= 0)
        .unwrap_or(HIBERNATE_AFTER_DEFAULT))
}

/// `OVERLORD_JOB_CONSUMERS` (overlordd.json, else the environment) as JS `parseInt` reads it when it is a count 0 or
/// more, else [`JOB_CONSUMERS_DEFAULT`]: what the settings row shows and how many consumers overlordd runs.
pub fn job_consumers(env: &Env) -> Result<i64, Error> {
    let stored = daemon_setting(env, "OVERLORD_JOB_CONSUMERS")?;
    Ok(js_parse_int(stored.as_deref().unwrap_or(""))
        .filter(|n| *n >= 0)
        .unwrap_or(JOB_CONSUMERS_DEFAULT))
}

/// JS `Number.parseInt(text, 10)`: leading whitespace, a sign, then the leading digits; none is NaN.
fn js_parse_int(text: &str) -> Option<i64> {
    let t = overlord_core::json::js_trim(text);
    let (negative, digits) = match t.as_bytes().first() {
        Some(b'-') => (true, t.get(1..).unwrap_or("")),
        Some(b'+') => (false, t.get(1..).unwrap_or("")),
        _ => (false, t),
    };
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    let n: i64 = digits.get(..end)?.parse().ok()?;
    Some(if negative { -n } else { n })
}

/// The host-wide row `id`.
pub fn daemon_spec(id: &str) -> Option<&'static DaemonRow> {
    DAEMON_ROWS.iter().find(|row| row.id == id)
}

/// What a [`Applies::Restart`] row's note says when its own words name no restart: the change waits for overlordd.
pub const OVERLORDD_RESTART_NOTE: &str = "Read when overlordd starts: a change holds only once overlordd restarts, which ends every session.";

/// The note a row shows: its own, and for a row that holds only after a restart, [`OVERLORDD_RESTART_NOTE`] when its
/// own words do not already say what to restart. A user sees that before they change it or approve a change.
pub fn shown_note(spec: &DaemonRow) -> String {
    let note = (spec.note)();
    if spec.applies == Applies::Live || note.contains("restart") {
        return note;
    }
    format!("{note} {OVERLORDD_RESTART_NOTE}")
}

/// What a [`Applies::Restart`] row says must restart before a change holds: its own note when it names the restart,
/// else [`OVERLORDD_RESTART_NOTE`].
pub fn restart_note(spec: &DaemonRow) -> String {
    let note = (spec.note)();
    if note.contains("restart") {
        note
    } else {
        OVERLORDD_RESTART_NOTE.to_owned()
    }
}

/// A daemon setting's row. A malformed overlordd.json leaves the row unreadable, with no editor: it is repaired by
/// hand, and every other row of `config get` still reads.
pub fn daemon_row(env: &Env, key: &str, spec: &DaemonRow) -> Result<Setting, Error> {
    let file = DaemonFile::of(env);
    let read = daemon_source(env, spec.name).and_then(|from| Ok((from, (spec.current)(env)?)));
    let (from, value) = match read {
        Ok(read) => read,
        Err(e @ Error::Refused { .. }) => {
            return Ok(Setting {
                note: format!(
                    "{} can't be read, so this needs fixing by hand: {}",
                    file.shown(),
                    e.message()
                ),
                source: "unreadable".to_owned(),
                ..Setting::new(
                    spec.id,
                    spec.section,
                    spec.label,
                    spec.applies,
                    Control::text(),
                )
            });
        }
        Err(e) => return Err(e),
    };
    let path = file.shown();
    let control = (spec.control)();
    let mut row = Setting {
        note: shown_note(spec),
        set: Some(config_set(key, spec.id)),
        source: match from {
            DaemonSource::File => path,
            DaemonSource::Env => format!("env {} ({path} unset)", spec.name),
            DaemonSource::Default => format!("{path} (unset: default)"),
        },
        value: Some(value.clone()),
        warning: spec.warning.map(str::to_owned),
        ..Setting::new(
            spec.id,
            spec.section,
            spec.label,
            spec.applies,
            control.clone(),
        )
    };
    if control == Control::Switch {
        let argv = |side: &str| {
            let mut argv = config_set(key, spec.id);
            argv.pop();
            argv.push(side.to_owned());
            argv
        };
        row.toggle = Some(Toggle {
            enabled: value == "on",
            on: argv("on"),
            off: argv("off"),
        });
    }
    if let Some(fallback) = spec.fallback {
        row.default = Some(fallback());
        row.unset = Some(config_unset(key, spec.id));
    }
    if env.get(spec.name).is_some() {
        row.env = Some(EnvNote {
            name: spec.name.to_owned(),
            mode: EnvMode::Fallback,
        });
    }
    Ok(row)
}

/// `config set` on a daemon row: its check, then the file; empty clears it.
pub fn write_daemon_row(env: &Env, spec: &DaemonRow, value: &str) -> Result<(), Error> {
    let v = overlord_core::json::js_trim(value);
    if !v.is_empty() {
        (spec.check)(env, v)?;
    }
    DaemonFile::of(env).write(spec.name, v)
}
