//! The change stream's topics ([`super::stream`]): each one a read a page polled before, and how often the tick takes
//! it. A topic's fingerprint is its answer's ([`fingerprint`]); `status:<session>` and `titles:<session>` exist for
//! every session of a workspace, `artifact:<id>` for each open artifact a viewer framed lately.

use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use futures_util::future::join_all;
use overlord_core::clock::to_ms;
use serde_json::{Value, json};

use super::reads::{agent_counts_json, roster, session_summaries, status_of};
use super::routes::mcp_auth::login_files;
use super::routes::panel::{Processes, processes_view};
use super::routes::reads::{mimic_state, snapshot, usage_json};
use super::routes::upgrade::upgrade_json;
use super::stream::{files_fingerprint, fingerprint};
use super::{ApiDeps, ApiError, Shared};
use crate::catalog::CATALOG_ENV;
use crate::config::daemon::DaemonFile;
use crate::config::row::PANEL_INTERVAL_DEFAULT;
use crate::config::stored::PANEL_INTERVAL;
use crate::lavish::store::{self, ArtifactState};
use crate::mimic::config::key_file;
use crate::models_file::models_file;
use crate::plugins::dev::{change_print, dev_dirs, topic_of};
use crate::plugins::loader::{PluginState, dev_manifest_name, select_dev_folders};
use crate::plugins::permission::Permission;
use crate::plugins::{files, settings, storage};
use crate::store::stored::{stored_int, stored_with_prefix};
use crate::vigie::merge::generation;

pub const SNAPSHOT: &str = "snapshot";
pub const SESSIONS: &str = "sessions";
pub const TODOS: &str = "todos";
pub const PROCESSES: &str = "processes";
pub const USAGE: &str = "usage";
pub const AGENT_COUNTS: &str = "agent-counts";
pub const UPGRADE: &str = "upgrade";
pub const PREFLIGHT: &str = "preflight";
pub const MCP_AUTH: &str = "mcp-auth";
pub const SKILLS: &str = "skills";
pub const MIMIC: &str = "mimic";
pub const ARTIFACTS: &str = "artifacts";
pub const CHANTIERS: &str = "chantiers";
pub const LENSES: &str = "lenses";
pub const MESSAGE_PINS: &str = "message-pins";
pub const NODE_APPROVALS: &str = "node-approvals";
pub const APPROVALS: &str = "approvals";

/// The topic prefix of a plugin's own storage and settings (`plugin:<id>`), and of the files its `files.read` declares
/// (`plugin-files:<id>`).
const PLUGIN_PREFIX: &str = "plugin:";
const PLUGIN_FILES_PREFIX: &str = "plugin-files:";

/// The topic prefixes a workspace has one of per session.
const STATUS_PREFIX: &str = "status:";
const TITLES_PREFIX: &str = "titles:";
/// The topic prefix of an artifact's file (`artifact:<id>`).
const ARTIFACT_PREFIX: &str = "artifact:";

/// Whether `topic` is an artifact's (`artifact:<id>`).
pub(crate) fn is_artifact_topic(topic: &str) -> bool {
    topic.starts_with(ARTIFACT_PREFIX)
}

/// Whether `topic` is one of a session's (`status:<session>`, `titles:<session>`).
pub(crate) fn is_session_topic(topic: &str) -> bool {
    topic.starts_with(STATUS_PREFIX) || topic.starts_with(TITLES_PREFIX)
}

/// The `artifacts` topic's print: each artifact of the workspace with its state and times, which a publish, an end or an
/// archive moves, and Overlord's lavish state file's modification time and size, which an answer moves (an artifact's
/// `waiting_on_user`). Cheap: the state file is not parsed at a tick.
fn artifacts_print(deps: &ApiDeps, project: &str) -> u64 {
    let lavish =
        crate::lavish::waiting::state_file(&deps.env).map_or(Value::Null, |f| file_print(&f));
    let rows = store::list(&deps.db(), project, None, None, None).map(|artifacts| {
        let rows = artifacts
            .into_iter()
            .map(|a| json!([a.id, a.state.as_str(), a.updated_ts, a.ended_ts]))
            .collect::<Vec<_>>();
        json!([rows, lavish])
    });
    fingerprint(&rows.map_err(ApiError::from))
}

/// The `chantiers` topic's print: where the two files are set, each file's modification time and size, which
/// any writer moves (the owner's editor, a session, a tick in the card).
fn chantiers_print(deps: &ApiDeps, project: &str) -> u64 {
    // Bound first: the db guard of the statement below lives until its end, and `week_start` locks it again.
    let week_start = crate::chantiers::week_start(&deps.db(), project);
    let files = crate::chantiers::files(&deps.db(), project, &deps.env.home()).map(|files| {
        files.map(|files| {
            json!([
                files.chantiers,
                file_print(&files.chantiers),
                files.done,
                file_print(&files.done),
                week_start,
            ])
        })
    });
    fingerprint(&files.map_err(ApiError::from))
}

/// The `lenses` topic's print: the lenses as `/api/lenses` answers them, which a set, a removal, a
/// script's run or its review moves.
fn lenses_print(deps: &ApiDeps, project: &str) -> u64 {
    let shown =
        crate::lenses::store::lenses(&deps.db(), project, crate::lenses::store::Filter::default())
            .map_err(ApiError::from)
            .and_then(|v| serde_json::to_value(v).map_err(ApiError::from));
    fingerprint(&shown)
}

/// The topics of each plugin the last `/api/plugins` or `/api/plugin/v1` read listed: `plugin:<id>` over what it stores
/// and its settings in `project`, and `plugin-files:<id>` over the files its `files.read` declares. The list is the one
/// those reads cached: a tick never runs omp.
fn plugin_prints(deps: &ApiDeps, project: &str) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let home = deps.env.home();
    for plugin in deps.plugins.listed.last() {
        let id = &plugin.id;
        let db = deps.db();
        let stored = storage::list(&db, project, id, "").map(|keys| {
            keys.into_iter()
                .map(|k| json!([k.key, k.bytes, k.updated_ts]))
                .collect::<Vec<_>>()
        });
        let set = stored_with_prefix(&db, project, &settings::setting_id(id, ""));
        let print = match (stored, set) {
            (Ok(stored), Ok(set)) => fingerprint(&Ok(json!([stored, set]))),
            (Err(e), _) | (_, Err(e)) => fingerprint::<Value>(&Err(ApiError::from(e))),
        };
        out.push((format!("{PLUGIN_PREFIX}{id}"), print));
        if let PluginState::Ok(manifest) = &plugin.state {
            for permission in &manifest.permissions {
                if let Permission::FilesRead { paths } = permission {
                    let files = files::expand(&home, paths);
                    out.push((
                        format!("{PLUGIN_FILES_PREFIX}{id}"),
                        fingerprint(&Ok(files::fingerprint(&files))),
                    ));
                }
            }
        }
    }
    out
}

/// Ticks between two reads of `processes`: its host load moves at every pass; the page polled it every 2 s.
const PROCESSES_EVERY: u64 = 2;
/// Ticks between two preflight prints. The print is local (see [`preflight_print`]): no Mimic call, no omp.
const PREFLIGHT_EVERY: u64 = 5;
/// Ticks between two usage reads: overlordd holds one answer of Mimic's as long.
const USAGE_EVERY: u64 = 15;
/// Ticks between two reads of Vigie's change counter, the backstop for a webhook that never came (design spec §4.6):
/// 15 s at the stream's tick.
pub const BACKSTOP_EVERY: u64 = 15;
/// How long a tick waits for the backstop's read: Vigie hanging holds back no other topic for longer.
const BACKSTOP_WAIT: Duration = Duration::from_secs(2);
/// Ticks between two Mimic states: each one asks Mimic afresh; the Mimic card polled every 15 s.
const MIMIC_EVERY: u64 = 15;

/// Whether a topic read every `every` ticks is due at `tick` (the first tick, 0, reads every topic).
fn due(tick: u64, every: u64) -> bool {
    tick.is_multiple_of(every.max(1))
}

/// The snapshot's period in ticks: the workspace's `panel.interval` (ms) in whole seconds, rounded up, at least one.
fn snapshot_every(deps: &ApiDeps, project: &str) -> u64 {
    let ms = stored_int(&deps.db(), project, PANEL_INTERVAL, PANEL_INTERVAL_DEFAULT)
        .unwrap_or(PANEL_INTERVAL_DEFAULT);
    u64::try_from(ms).unwrap_or(1).div_ceil(1000).max(1)
}

/// `value` without `key`: a read time that moves at every read and says nothing changed.
fn without(mut value: Value, key: &str) -> Value {
    if let Some(map) = value.as_object_mut() {
        map.remove(key);
    }
    value
}

/// What `GET /setup/preflight` depends on, without running it (the preflight lists the catalog through
/// `omp models --json` and probes Mimic's `/v1/models`, which a tick must not do): `models.yml`, `overlordd.json`
/// (`mimic.url`), Mimic's key file and the catalog override file as bytes, and how many homes `Backend::homes` reports.
/// Mimic coming up or going is the `mimic` topic's, which the web maps to the preflight's query too.
async fn preflight_print(deps: &ApiDeps) -> u64 {
    let mut files = vec![
        models_file(&deps.env),
        DaemonFile::of(&deps.env).path().to_owned(),
    ];
    files.extend(key_file(&deps.env).ok());
    files.extend(deps.env.get(CATALOG_ENV).map(PathBuf::from));
    let homes = deps
        .rpc
        .homes()
        .await
        .map(|h| json!(h.len()))
        .map_err(ApiError::from);
    fingerprint(&Ok(json!([files_fingerprint(&files), fingerprint(&homes)])))
}

/// While Vigie is on, every [`BACKSTOP_EVERY`] ticks (the first included), Vigie's change counter read and
/// kept ([`crate::vigie::events::Generation`]): a `todos.changed` webhook that was lost still moves the `todos` topic.
/// Vigie not answering leaves the counter where it was. The tick runs it only while a stream is open.
pub(crate) async fn backstop(deps: &ApiDeps, tick: u64) {
    if !due(tick, BACKSTOP_EVERY) || !crate::vigie::config::enabled(&deps.env).unwrap_or(false) {
        return;
    }
    if let Ok(Some(counter)) = tokio::time::timeout(BACKSTOP_WAIT, generation(&deps.env)).await {
        deps.generation.observe(counter);
    }
}

/// The `todos` topic's print: Vigie's change counter, which every write bumps, a title, note, level or follow-up change
/// that moves no count included (§9 bug 3). It never moves while Vigie is off.
fn todos_print(deps: &ApiDeps) -> u64 {
    fingerprint(&Ok(json!(deps.generation.get())))
}

/// The `skills` topic's print: the skill folders of `~/.agents/skills` and of the agent dir, which `npx skills add`
/// or a removal changes. A marketplace plugin installed through omp is not seen until the next listing.
fn skills_names(env: &overlord_core::Env) -> Value {
    let mut names =
        crate::skill_sources::skill_folder_names(&crate::skill_sources::agents_skills_dir(env));
    names.extend(crate::skill_sources::skill_folder_names(
        &crate::skill_sources::skills_dir(env),
    ));
    names.sort();
    json!(names)
}

/// One `plugin-dev:<id>` print for each selected dev folder: its root, `plugin.json` and `web/`. Installed collisions
/// use the last listing, so a tick does not run omp.
fn dev_plugin_prints(deps: &ApiDeps) -> impl Iterator<Item = (String, u64)> {
    let selected = dev_dirs(&deps.env)
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .map_or_default(|dirs| {
            select_dev_folders(dirs, &deps.plugins.listed.last(), |root| {
                (dev_manifest_name(root), ())
            })
        });
    selected.into_iter().map(|(id, folder)| {
        let root = &folder.root;
        let print = (root.to_string_lossy(), change_print(root));
        (topic_of(&id), fingerprint(&Ok(print)))
    })
}

/// The host's topics due at `tick`, each with its fingerprint.
pub async fn host_prints(deps: &Shared, tick: u64) -> Vec<(String, u64)> {
    let mut out = vec![
        (UPGRADE.to_owned(), fingerprint(&upgrade_json(deps).await)),
        (
            MCP_AUTH.to_owned(),
            fingerprint(&Ok(json!([
                files_fingerprint(&login_files(&deps.env)),
                deps.mcp_probes.generation(),
                deps.mcp_logins.generation()
            ]))),
        ),
        (SKILLS.to_owned(), fingerprint(&Ok(skills_names(&deps.env)))),
        (
            NODE_APPROVALS.to_owned(),
            fingerprint(&Ok(super::routes::node_approvals::approvals_view(deps))),
        ),
        (
            APPROVALS.to_owned(),
            fingerprint(&super::routes::approvals::approvals_view(deps)),
        ),
    ];
    out.extend(dev_plugin_prints(deps));
    if due(tick, PREFLIGHT_EVERY) {
        out.push((PREFLIGHT.to_owned(), preflight_print(deps).await));
    }
    if due(tick, USAGE_EVERY) {
        let usage = usage_json(deps)
            .await
            .and_then(|usage| Ok(without(serde_json::to_value(usage)?, "at")));
        out.push((USAGE.to_owned(), fingerprint(&usage)));
    }
    out.push((
        AGENT_COUNTS.to_owned(),
        fingerprint(&agent_counts_json(deps).await),
    ));
    if due(tick, MIMIC_EVERY) {
        let state = match mimic_state(deps, to_ms(deps.now())).await {
            Ok(state) => serde_json::to_value(state).map_err(ApiError::from),
            Err(e) => Err(ApiError::from(e)),
        };
        out.push((
            MIMIC.to_owned(),
            fingerprint(&state.map(|v| without(v, "checkedAt"))),
        ));
    }
    out
}

/// `file`'s modification time (nanoseconds) and size, an artifact topic's answer: null while it cannot be read.
fn file_print(file: &Path) -> Value {
    let Ok(meta) = std::fs::metadata(file) else {
        return Value::Null;
    };
    let mtime = meta
        .modified()
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos().to_string());
    json!([mtime, meta.len()])
}

/// One `artifact:<id>` print per open artifact of `project` a viewer framed within `WATCH_FOR` of `now`.
fn artifact_prints(deps: &Shared, project: &str, now: f64) -> Vec<(String, u64)> {
    let ids = deps.artifact_watch.live(project, now);
    if ids.is_empty() {
        return Vec::new();
    }
    let open: Vec<_> = {
        let db = deps.db();
        ids.iter()
            .filter_map(|id| store::get(&db, project, id).ok().flatten())
            .filter(|artifact| matches!(artifact.state, ArtifactState::Open))
            .collect()
    };
    open.iter()
        .map(|artifact| {
            (
                format!("{ARTIFACT_PREFIX}{}", artifact.id),
                fingerprint(&Ok(file_print(&artifact.file))),
            )
        })
        .collect()
}

/// Workspace `project`'s topics due at `tick`: its reads, then each session's status and titles.
pub(crate) async fn workspace_prints(
    deps: &Shared,
    processes: &Processes,
    project: &str,
    tick: u64,
) -> Vec<(String, u64)> {
    let now = deps.now();
    let mut out = Vec::new();
    if due(tick, snapshot_every(deps, project)) {
        out.push((
            SNAPSHOT.to_owned(),
            fingerprint(&snapshot(deps, project).await),
        ));
    }
    let sessions = session_summaries(deps, project, now)
        .await
        .and_then(|sessions| serde_json::to_value(sessions).map_err(ApiError::from));
    out.push((SESSIONS.to_owned(), fingerprint(&sessions)));
    out.push((TODOS.to_owned(), todos_print(deps)));
    out.extend(artifact_prints(deps, project, now));
    out.push((ARTIFACTS.to_owned(), artifacts_print(deps, project)));
    out.push((CHANTIERS.to_owned(), chantiers_print(deps, project)));
    out.push((LENSES.to_owned(), lenses_print(deps, project)));
    out.push((
        MESSAGE_PINS.to_owned(),
        fingerprint(&crate::store::message_pins::all(&deps.db(), project).map_err(ApiError::from)),
    ));
    out.extend(plugin_prints(deps, project));
    if due(tick, PROCESSES_EVERY) {
        let read = processes_view(deps, processes, project)
            .and_then(|view| serde_json::to_value(view).map_err(ApiError::from));
        out.push((PROCESSES.to_owned(), fingerprint(&read)));
    }
    let roster = roster(&deps.db(), project, now);
    let Ok(roster) = roster else {
        return out;
    };
    let titler = deps.seams.titles.titler.get();
    if let Some(titler) = titler {
        titler.retain_sessions(project, roster.iter().map(|(s, _)| s.name.as_str()));
    }
    // All the statuses at once; `join_all` answers in the roster's order.
    let statuses = join_all(roster.iter().map(|(session, _)| status_of(deps, session))).await;
    for ((session, _), status) in roster.iter().zip(statuses) {
        out.push((
            format!("{STATUS_PREFIX}{}", session.name),
            fingerprint(&status),
        ));
        let ended = titler.map_or(0, |t| t.generation(&session.workspace, &session.name));
        out.push((
            format!("{TITLES_PREFIX}{}", session.name),
            fingerprint(&Ok(json!(ended))),
        ));
    }
    out
}
