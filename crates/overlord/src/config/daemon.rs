//! The host's own settings, every workspace's at once,
//! in `overlordd.json` (`$OVERLORD_DAEMON_CONFIG`, else `~/.config/overlord/overlordd.json`), one string per environment
//! variable it stands for. The file is TS's, adopted in place: the same path, the same JSON, every key it holds kept.
//!
//! For the [`DAEMON_SETTINGS`] names a non-empty file value beats the environment, which beats the code default. The
//! file is read at each call; a malformed one is refused, naming it, and never rewritten.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use overlord_core::json::{dumps, repr};
use overlord_core::{Env, Error};
use serde_json::{Map, Value};

use super::row::{
    Applies, Control, EnvMode, EnvNote, Section, Setting, Toggle, config_set, config_unset,
};
use crate::secrets::age;
use crate::telemetry::config as otel;

/// The environment variables the file may set.
pub const DAEMON_SETTINGS: [&str; 26] = [
    "OVERLORD_JOB_CONSUMERS",
    "OVERLORD_BACKUP_TARGET",
    "backup.workspace",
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
    "OVERLORD_WEB_RP_ID",
    "OVERLORD_WEB_DIST",
    "OVERLORD_PROCESSES",
    "OVERLORD_PROCESSES_CAPACITY",
    "OVERLORD_WORKTREE_COMMAND",
    "OVERLORD_WORKTREES",
    "OVERLORD_MIMIC_URL",
    "OVERLORD_MIMIC_NODE_URL",
    "OVERLORD_VIGIE_ENABLED",
    "OVERLORD_VIGIE_URL",
    "OVERLORD_VIGIE_HOME",
    "OVERLORD_PLUGIN_DEV_DIRS",
    "OVERLORD_PLUGIN_MARKETPLACE",
];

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
        let _writing = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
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

trait Mode0600 {
    fn mode_0600(&mut self) -> &mut Self;
}

impl Mode0600 for std::fs::OpenOptions {
    fn mode_0600(&mut self) -> &mut Self {
        std::os::unix::fs::OpenOptionsExt::mode(self, 0o600)
    }
}

/// `bytes` become the file at `path`, through a synced `0600` temporary file of its own beside it renamed in place: no
/// reader sees half of it, no other user reads any, and no concurrent writer shares the temporary. The directory is
/// created.
pub fn write_private(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = PathBuf::from(format!(
        "{}.{}.{}.tmp",
        path.display(),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let written = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode_0600()
            .open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        rustix::fs::chmod(&tmp, rustix::fs::Mode::from_raw_mode(0o600))?;
        std::fs::rename(&tmp, path)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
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
    daemon_setting(env, "backup.workspace")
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
        id: "capacity.job-consumers",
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
        id: "processes.enabled",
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
        check: |_, v| switch("processes.enabled", v),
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
        id: "backup.target",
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
        id: "backup.workspace",
        name: "backup.workspace",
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
        id: "backup.recipient",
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
        id: "backup.identity",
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
];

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
        note: (spec.note)(),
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
