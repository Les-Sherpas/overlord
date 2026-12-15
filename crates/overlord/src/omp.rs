//! Overlord's omp: the harness every session runs on. It is the Mac's own omp (`omp` on PATH, installed and upgraded by
//! omp itself: `omp update`), sharing omp's per-user root (`~/.omp`: the browser relay's registration and endpoints, the
//! native addons, caches, logs) with every other omp of the user, since the Chrome extension's native host and the
//! addon extraction are per user. What is Overlord's own is kept apart through omp's own knobs: its agent dir
//! (`PI_CODING_AGENT_DIR`: models.yml, mcp.json, AGENTS.md, skills, sessions, blobs) and its daemon (`OMP_DAEMON_DIR`,
//! [`daemon_dir`]), which holds the agent mesh its sessions share and no other omp joins. Its settings Overlord relies on
//! come from an overlay under `<overlord root>/omp` (`--config`), never from the agent dir's `config.yml`, which is
//! omp's; Overlord's extensions are compiled into this binary and written there at each launch. Skills are omp's too:
//! it loads `~/.agents/skills`, its marketplaces' plugins and the agent dir's `skills/` (`crate::skill_sources` keeps only
//! which are turned off).
//! MCP OAuth logins are omp's own (its credential store, refresh and login flow): `mcp.json` carries no token for them, and
//! the `Authorization` header Overlord's earlier token store wrote is taken out at each launch
//! (`crate::mcp_auth::strip_legacy_token_headers`). omp encrypts them under the key in [`credential_key_file`], never
//! the Keychain: a Keychain key opens only to the omp build that stored it, so a session on another build (an omp
//! upgrade, the fork) would lose every login.
//! [`readiness`] says whether this Mac's omp can run sessions; overlordd keeps its last answer ([`ready`]) for
//! `/healthz`.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use overlord_core::exec::{Call, Exec};
use overlord_core::state::open_lock_file;
use overlord_core::version::{agent_dir, overlord_root};
use overlord_core::{Env, Error, RealExec};
use serde_json::{Map, Value, json};

use crate::atomic_file::write_if_changed;
use crate::locks::lock;
use crate::mcp_auth::strip_legacy_token_headers;

/// The extensions, as shipped in `extension/`: `(relative path, source)`. Top-level files load with `-e`; `lib/` is
/// what they import.
const EXTENSIONS: [(&str, &str); 8] = [
    (
        "lib/overlord.ts",
        include_str!("../../../extension/lib/overlord.ts"),
    ),
    (
        "overlord-ask.ts",
        include_str!("../../../extension/overlord-ask.ts"),
    ),
    (
        "overlord-card.ts",
        include_str!("../../../extension/overlord-card.ts"),
    ),
    (
        "overlord-clean.ts",
        include_str!("../../../extension/overlord-clean.ts"),
    ),
    (
        "overlord-merge-guard.ts",
        include_str!("../../../extension/overlord-merge-guard.ts"),
    ),
    (
        "overlord-peers.ts",
        include_str!("../../../extension/overlord-peers.ts"),
    ),
    (
        "overlord-processes.ts",
        include_str!("../../../extension/overlord-processes.ts"),
    ),
    (
        "overlord-ticket-card.ts",
        include_str!("../../../extension/overlord-ticket-card.ts"),
    ),
];

/// The overlay every omp Overlord starts loads last: compaction on (a session that never stops must compact by itself,
/// mid-turn included), discoverable tools (MCP included) as bash commands rather than schemas on every request, and MCP
/// servers inside the session rather than in omp's per-user daemon, which nothing would stop. Skills are omp's own
/// loading, `~/.agents/skills` (where `npx skills add` installs) included; omp lists a name given twice once.
///
/// A subagent is bounded too (`task`), and a `reviewer` child ends within its parent's review hold
/// (`reviewers.working-held-minutes`, 30 min by default):
/// - Its request budget is the binding limit: omp sends the wrap-up notice at 24 requests and force-stops it at 1.5×
///   (36) with one forced final report, so the parent gets its findings. Review children ran 25 to 33 s a request on
///   Opus `high` and ignored the wrap-up notice, so only the force-stop ends them: 36 requests is about 20 min.
/// - The wall clock (`maxRuntimeMs`, 25 min, every subagent) stays below the hold and above the budget's stop: it ends
///   a hang, but omp hard-aborts there with no report (`Subagent runtime limit exceeded`), so it must never fire first.
/// - It runs omp's `slow` role at `medium` thinking (`@slow:medium`, the level overriding the role's own), not the
///   role's `high`: thinking was 97 to 99 % of those children's output.
pub const OVERLAY: &str = "compaction:\n  enabled: true\n  autoContinue: true\n  midTurnEnabled: true\ntools:\n  commands: true\nmcp:\n  shared: false\ntask:\n  maxRuntimeMs: 1500000\n  agentSoftRequestBudget:\n    reviewer: 24\n  agentModelOverrides:\n    reviewer: \"@slow:medium\"\n";

/// Variables a named omp profile reads; a profile ignores `PI_CODING_AGENT_DIR`.
const PROFILE_VARS: [&str; 3] = ["OMPCODE", "OMP_PROFILE", "PI_PROFILE"];

/// Where omp's daemon listens instead of its socket under [`OMP_DAEMON_DIR`]: inherited, it would put the sessions on
/// another daemon's mesh.
const OMP_DAEMON_TCP: &str = "OMP_DAEMON_TCP";

/// omp's variable naming its daemon's directory ([`daemon_dir`]).
const OMP_DAEMON_DIR: &str = "OMP_DAEMON_DIR";

/// omp's variable naming the file that holds its credential master key instead of the OS vault
/// ([`credential_key_file`]).
const OMP_CREDENTIAL_KEY_FILE: &str = "OMP_CREDENTIAL_KEY_FILE";

/// omp's variable forcing credentials in `agent.db` to be encrypted (`1`), even in a store that holds only plaintext.
const OMP_AUTH_ENCRYPT: &str = "OMP_AUTH_ENCRYPT";

/// omp's variable (`1`) keeping group access on its agent dir and `agent.db` (setgid `2770`, `0660`) where it would
/// otherwise reset them to owner-only `0700`/`0600` on every open.
const OMP_AGENT_DIR_SHARED_GROUP: &str = "OMP_AGENT_DIR_SHARED_GROUP";

/// The variable an omp child gets naming Overlord's executable: an absolute path an `mcp.json` entry can run as
/// `${OVERLORD_EXE}`.
pub const OVERLORD_EXE_VAR: &str = "OVERLORD_EXE";

/// What [`OVERLORD_EXE_VAR`] holds: `$OVERLORD_EXE_BIN` when set (tests point it at whatever `OVERLORD_EXE` must be),
/// else this executable, else `""` with a warning.
pub fn overlord_exe(env: &Env) -> String {
    if let Some(bin) = env.get("OVERLORD_EXE_BIN") {
        return bin.to_owned();
    }
    match std::env::current_exe() {
        Ok(exe) => exe.to_string_lossy().into_owned(),
        Err(e) => {
            tracing::warn!("overlord's own executable: {e}; OVERLORD_EXE is empty");
            String::new()
        }
    }
}

/// Overlord's omp: the program and flags before Overlord's own (`--mode …`), the variables that give it Overlord's agent
/// dir and daemon, and the inherited variables it must not see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OmpLaunch {
    /// `[<omp>, "--config", <overlay>, "-e", <ext>, …]`.
    pub argv: Vec<String>,
    /// `PI_CODING_AGENT_DIR`, `OMP_DAEMON_DIR`, `OMP_CREDENTIAL_KEY_FILE`, `OMP_AUTH_ENCRYPT`, `OVERLORD_EXE`, and
    /// `OMP_AGENT_DIR_SHARED_GROUP` under session isolation.
    pub env: BTreeMap<String, String>,
    /// Removed from the child's environment: `OMPCODE`, `OMP_PROFILE`, `PI_PROFILE`, `OMP_DAEMON_TCP`.
    pub unset: Vec<String>,
}

/// `$OVERLORD_OMP`, else `omp` from PATH.
pub fn omp_program(env: &Env) -> String {
    env.get("OVERLORD_OMP").unwrap_or("omp").to_owned()
}

/// The oldest omp sessions run on: the `min=` of omp's row in `packaging/pins.lock`.
pub fn omp_min() -> &'static str {
    crate::tool_pins::get(crate::tool_pins::Kind::Binary, "omp").map_or("0", |omp| omp.min())
}

/// The Les-Sherpas omp Settings → Marketplaces and Settings → Plugins name when omp has no typed plugin answers: the
/// `plugins=` of omp's row in `packaging/pins.lock`, the first release of the fork whose `omp plugin … --json` answers
/// `plugin-marketplace.schema.json` v1. Shown only: what is checked is omp's answer itself.
pub fn omp_plugins_min() -> &'static str {
    crate::tool_pins::get(crate::tool_pins::Kind::Binary, "omp")
        .and_then(|omp| omp.plugins())
        .unwrap_or("0.0.0")
}

/// How omp gets onto this Mac and stays current: omp installs and upgrades itself, Overlord never does
/// (`managed=user` in `packaging/pins.lock`).
pub const OMP_INSTALL: &str =
    "install omp (https://github.com/can1357/oh-my-pi), or upgrade it with `omp update`";

/// What a run that found no omp at `program` says.
pub fn omp_not_found(program: &str) -> String {
    format!(
        "omp not found ({program}): omp ≥ {} is required: {OMP_INSTALL}",
        omp_min()
    )
}

/// How long `omp --version` may take.
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
/// How often overlordd checks omp again ([`refresh_readiness`]): installing omp heals it without a restart.
pub const READINESS_EVERY: Duration = Duration::from_mins(1);

/// Whether this Mac's omp can run sessions: `<omp> --version`, contained, answers within 5 s with at least
/// [`omp_min`]. `Ok` is the version; `Err` says what to install and what was found.
pub async fn readiness(env: &Env) -> Result<String, String> {
    readiness_with(env, &RealExec::new(env.clone())).await
}

/// [`readiness`] with `exec` running `<omp> --version`.
pub async fn readiness_with(env: &Env, exec: &dyn Exec) -> Result<String, String> {
    let program = omp_program(env);
    let found = match version_said(env, exec, &program).await {
        Ok(said) => match crate::doctor::host::version_in(&said) {
            Some(version) if crate::doctor::host::at_least(&version, omp_min()) => {
                return Ok(version);
            }
            Some(version) => format!("omp {version} ({program})"),
            None => format!("an omp whose version is unreadable ({program})"),
        },
        Err(why) => why,
    };
    Err(format!(
        "omp ≥ {} is required: {OMP_INSTALL}; found {found}",
        omp_min()
    ))
}

/// What `<program> --version` printed (stdout, then stderr), or what kept it from answering.
async fn version_said(env: &Env, exec: &dyn Exec, program: &str) -> Result<String, String> {
    let Contained { env: vars, unset } = contained(env);
    let mut call = Call::new([program, "--version"]).timeout(VERSION_TIMEOUT);
    for (name, value) in vars {
        call = call.env_add(&name, value);
    }
    for name in unset {
        call = call.env_remove(name);
    }
    let ran = exec.run_async(&call).await;
    if ran.timed_out {
        return Err(format!(
            "no answer from {program} --version within {}s",
            VERSION_TIMEOUT.as_secs()
        ));
    }
    if ran.program_missing() {
        return Err(format!("no omp ({program})"));
    }
    if ran.code != 0 {
        return Err(format!("{program} --version failed (exit {})", ran.code));
    }
    Ok(format!("{}\n{}", ran.out, ran.err))
}

/// overlordd's last [`readiness`] answer; not checked yet until [`refresh_readiness`] first runs.
static READY: LazyLock<Mutex<Result<(), String>>> =
    LazyLock::new(|| Mutex::new(Err("omp not checked yet".to_owned())));

/// The last [`refresh_readiness`] answer: what `/healthz` reports; never runs omp.
pub fn ready() -> Result<(), String> {
    lock(&READY).clone()
}

/// Check omp again ([`readiness`]) and keep the answer for [`ready`]: a `warn` when it becomes unusable or the reason
/// changes, an `info` when it becomes usable.
pub async fn refresh_readiness(env: &Env) {
    let now = readiness(env).await;
    let mut kept = lock(&READY);
    match (&*kept, &now) {
        (Ok(()), Ok(_)) => {}
        (_, Ok(version)) => tracing::info!("omp {version}: sessions can run"),
        (Err(was), Err(why)) if was == why => {}
        (_, Err(why)) => tracing::warn!("{why}"),
    }
    *kept = now.map(|_| ());
}

/// Remove `<overlord root>/bin/omp` when it links to a copy of omp `overlord doctor --host --fix` once downloaded
/// (`../tools/omp-<version>/omp`) and another omp is on `PATH`: that link comes first on overlordd's `PATH` and would
/// shadow the user's own omp. Any other `bin/omp`, or the only omp there is, is left alone. Run once at overlordd's
/// start; whether a link was removed.
pub fn unlink_downloaded_omp(env: &Env) -> Result<bool, Error> {
    let bin = overlord_root(env).join("bin");
    let link = bin.join("omp");
    let Ok(target) = std::fs::read_link(&link) else {
        return Ok(false);
    };
    let downloaded = target
        .strip_prefix("../tools")
        .or_else(|_| target.strip_prefix(overlord_root(env).join("tools")))
        .is_ok_and(|rest| rest.to_string_lossy().starts_with("omp-"));
    let users_omp = env.get("PATH").unwrap_or_default().split(':').any(|dir| {
        !dir.is_empty()
            && Path::new(dir) != bin
            && std::fs::metadata(Path::new(dir).join("omp"))
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    });
    if !downloaded || !users_omp {
        return Ok(false);
    }
    std::fs::remove_file(&link).map_err(|e| Error::io(&link, &e))?;
    Ok(true)
}

/// `<overlord root>/omp`: the overlay, the per-session access overlays, the extensions, the daemon ([`daemon_dir`]).
pub fn omp_dir(env: &Env) -> PathBuf {
    overlord_root(env).join("omp")
}

/// Overlord's omp daemon ([`OMP_DAEMON_DIR`]), and with it the agent mesh its sessions share and no omp outside
/// Overlord joins. The path is the one the daemon had under Overlord's former omp root, so sessions started before and
/// after a restart of overlordd meet on one mesh.
pub fn daemon_dir(env: &Env) -> PathBuf {
    omp_dir(env).join("root/run/daemon")
}

/// `<overlord root>/omp/credential.key`: the key every omp Overlord starts encrypts and reads `agent.db`'s credentials
/// with, whatever its build's signature, created by omp on first use. Beside the agent dir, not in it: backups carry
/// the agent dir off this Mac, and a copy holding its own key would be no longer encrypted.
pub fn credential_key_file(env: &Env) -> PathBuf {
    omp_dir(env).join("credential.key")
}

/// The name of overlord's MCP server in every agent's `mcp.json`: its tools are `mcp__overlord_<verb>`.
pub const OVERLORD_SERVER: &str = "overlord";

/// Where overlordd serves it. omp replaces each `${…}` from the environment a session starts with
/// (`bind::session_env`); `overlord omp` gives an omp of the user's the same two variables (`cli::omp`).
pub const MCP_URL: &str = "${OVERLORD_URL}/api/mcp";

/// The session's own token, which `/api/mcp` takes for the session whose tools it lists.
pub const MCP_AUTHORIZATION: &str = "Bearer ${OVERLORD_TOKEN}";

/// The managed `overlord` entry of `mcp.json`: overlordd's `POST /api/mcp`, over HTTP.
pub fn managed_entry() -> Value {
    json!({
        "type": "http",
        "url": MCP_URL,
        "headers": {"Authorization": MCP_AUTHORIZATION},
    })
}

/// Where a write to `path` lands: the end of its chain of symlinks, which may not exist yet (a dangling link is created
/// at its target, so the link stays a link).
fn through_symlinks(path: &Path) -> Result<PathBuf, Error> {
    // The kernel's own bound on a chain (`MAXSYMLINKS`).
    const MAX_HOPS: usize = 40;
    let mut at = path.to_path_buf();
    for _ in 0..MAX_HOPS {
        match std::fs::symlink_metadata(&at) {
            Ok(meta) if meta.file_type().is_symlink() => {
                let target = std::fs::read_link(&at).map_err(|e| Error::io(&at, &e))?;
                // A relative target is relative to the directory holding the link; an absolute one replaces the join.
                at = at.parent().unwrap_or_else(|| Path::new(".")).join(target);
            }
            _ => return Ok(at),
        }
    }
    Err(Error::refused(format!(
        "{}: too many levels of symbolic links",
        path.display()
    )))
}

/// The lock every rewrite of `mcp.json` holds, until the returned file drops: launches, logins and logouts each rewrite
/// it from the logins they read, so the last to run has read the last change.
fn lock_rewrites(agent: &Path) -> Result<std::fs::File, Error> {
    let path = agent.join("mcp.json.lock");
    let file = open_lock_file(&path)?;
    file.lock().map_err(|e| Error::io(&path, &e))?;
    Ok(file)
}

/// `<agent dir>/mcp.json` with the managed `overlord` entry under `mcpServers`, where omp reads (entries a file lists
/// under `servers` while `mcpServers` is empty move to `mcpServers`). A symlink is written through. The managed token
/// header of Overlord's earlier token store is taken out ([`strip_legacy_token_headers`]). Run at each omp launch, one
/// at a time (`lock_rewrites`).
pub fn ensure_mcp_json(env: &Env) -> Result<(), Error> {
    edit_mcp_json(env, |_| Ok(()))
}

/// [`ensure_mcp_json`] with `edit` run on the file's root first (`mcpServers` there, an object), under the same lock:
/// Settings' add, remove and enable of a server (`crate::mcp_servers`). Nothing is written when `edit` refuses.
pub fn edit_mcp_json<T>(
    env: &Env,
    edit: impl FnOnce(&mut Map<String, Value>) -> Result<T, Error>,
) -> Result<T, Error> {
    let agent = agent_dir(env);
    let _alone = lock_rewrites(&agent)?;
    let link = agent.join("mcp.json");
    let path = through_symlinks(&link)?;
    let refused = || {
        Error::refused(format!(
            "{}: not a JSON object; Overlord adds its `overlord` MCP entry there: fix the file",
            path.display()
        ))
    };
    let (mut root, mode) = match std::fs::read_to_string(&path) {
        Ok(text) => {
            let mode = std::fs::metadata(&path)
                .map_err(|e| Error::io(&path, &e))?
                .permissions()
                .mode();
            match serde_json::from_str::<Value>(&text) {
                Ok(Value::Object(root)) => (root, Some(mode)),
                _ => return Err(refused()),
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| Error::io(dir, &e))?;
            }
            (Map::new(), None)
        }
        Err(e) => return Err(Error::io(&path, &e)),
    };
    let mcp_servers_empty = root
        .get("mcpServers")
        .and_then(Value::as_object)
        .is_none_or(Map::is_empty);
    let servers_listed = root
        .get("servers")
        .and_then(Value::as_object)
        .is_some_and(|s| !s.is_empty());
    if mcp_servers_empty
        && servers_listed
        && let Some(servers) = root.remove("servers")
    {
        root.insert("mcpServers".to_owned(), servers);
    }
    if !root
        .entry("mcpServers")
        .or_insert_with(|| Value::Object(Map::new()))
        .is_object()
    {
        return Err(refused());
    }
    let edited = edit(&mut root)?;
    let servers = root
        .get_mut("mcpServers")
        .and_then(Value::as_object_mut)
        .ok_or_else(refused)?;
    servers.insert(OVERLORD_SERVER.to_owned(), managed_entry());
    strip_legacy_token_headers(servers);
    let mut text = serde_json::to_string_pretty(&Value::Object(root)).map_err(Error::internal)?;
    text.push('\n');
    // A new file may come to hold a bearer token: owner-only, as an existing one stays as it was.
    let mode = mode.or(Some(0o600));
    write_if_changed(&path, text.as_bytes(), mode)?;
    Ok(edited)
}

/// Write the embedded extensions under `dir` and delete any other `*.ts`/`*.js` there or in `lib/`, so a removed
/// extension stops loading.
fn ensure_extensions(dir: &Path) -> Result<(), Error> {
    for (rel, source) in EXTENSIONS {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| Error::io(parent, &e))?;
        }
        write_if_changed(&path, source.as_bytes(), None)?;
    }
    for sub in [dir.to_path_buf(), dir.join("lib")] {
        for entry in std::fs::read_dir(&sub).map_err(|e| Error::io(&sub, &e))? {
            let path = entry.map_err(|e| Error::io(&sub, &e))?.path();
            let script = path
                .extension()
                .is_some_and(|ext| ext == "ts" || ext == "js");
            let shipped = path
                .strip_prefix(dir)
                .is_ok_and(|rel| EXTENSIONS.iter().any(|(r, _)| rel == Path::new(r)));
            if script && !shipped && path.is_file() {
                std::fs::remove_file(&path).map_err(|e| Error::io(&path, &e))?;
            }
        }
    }
    Ok(())
}

/// The variables that give an omp process Overlord's agent dir and daemon, and the inherited ones it must not see; no
/// file is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contained {
    /// `PI_CODING_AGENT_DIR`, `OMP_DAEMON_DIR`, `OMP_CREDENTIAL_KEY_FILE`, `OMP_AUTH_ENCRYPT`, and
    /// `OMP_AGENT_DIR_SHARED_GROUP` under session isolation.
    pub env: BTreeMap<String, String>,
    /// `OMPCODE`, `OMP_PROFILE`, `PI_PROFILE`, `OMP_DAEMON_TCP`, and the vault's variables
    /// ([`overlord_core::env::vault_names`]): no agent opens a password manager on its own.
    pub unset: Vec<String>,
}

/// The env half of [`ensure`], with no IO. omp's per-user root (`PI_CONFIG_DIR`, `PI_NATIVES_DIR` and the `XDG_*_HOME`
/// bases, as the user's environment sets them) is left as it is: the browser relay's endpoints are where Chrome's native
/// host writes them, and one native addon per omp version serves every omp of the user.
pub fn contained(env: &Env) -> Contained {
    let mut vars = BTreeMap::from([
        (
            "PI_CODING_AGENT_DIR".to_owned(),
            agent_dir(env).to_string_lossy().into_owned(),
        ),
        (
            OMP_DAEMON_DIR.to_owned(),
            daemon_dir(env).to_string_lossy().into_owned(),
        ),
        (
            OMP_CREDENTIAL_KEY_FILE.to_owned(),
            credential_key_file(env).to_string_lossy().into_owned(),
        ),
        (OMP_AUTH_ENCRYPT.to_owned(), "1".to_owned()),
    ]);
    // Under isolation every agent dir omp opens is a `2770` group dir: the shared one (`overlord:<main user>`), which
    // overlordd and the main sessions both open, and a non-main session's own. Owner-only hardening by any of them
    // locks the others out.
    if crate::isolation::IsolationConfig::from_env(env).is_some() {
        vars.insert(OMP_AGENT_DIR_SHARED_GROUP.to_owned(), "1".to_owned());
    }
    let unset = PROFILE_VARS
        .iter()
        .chain([OMP_DAEMON_TCP].iter())
        .map(|v| (*v).to_owned())
        .chain(overlord_core::env::vault_names(env))
        .collect();
    Contained { env: vars, unset }
}

/// Prepare the contained omp and say how to run it (blocking file IO; never call it under the supervisor's lock).
pub fn ensure(env: &Env, overlord_exe: &str, extensions: bool) -> Result<OmpLaunch, Error> {
    let dir = omp_dir(env);
    std::fs::create_dir_all(&dir).map_err(|e| Error::io(&dir, &e))?;
    let overlay = dir.join("config.yml");
    write_if_changed(&overlay, OVERLAY.as_bytes(), None)?;
    ensure_mcp_json(env)?;
    crate::skill_sources::remove_legacy_shipped(env)?;
    let ext_dir = dir.join("extensions");
    if extensions {
        ensure_extensions(&ext_dir)?;
    }

    let mut argv = vec![
        omp_program(env),
        "--config".to_owned(),
        overlay.to_string_lossy().into_owned(),
    ];
    if extensions {
        for (rel, _) in EXTENSIONS.iter().filter(|(rel, _)| !rel.contains('/')) {
            argv.push("-e".to_owned());
            argv.push(ext_dir.join(rel).to_string_lossy().into_owned());
        }
    }

    let Contained {
        env: mut launch_env,
        unset,
    } = contained(env);
    launch_env.insert(OVERLORD_EXE_VAR.to_owned(), overlord_exe.to_owned());

    Ok(OmpLaunch {
        argv,
        env: launch_env,
        unset,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::path::Path;

    fn env_in(dir: &Path) -> Env {
        Env::empty()
            .with("HOME", dir.join("home").to_string_lossy())
            .with("OVERLORD_AGENT_DIR", dir.join("agent").to_string_lossy())
            .with("OVERLORD_ROOT", dir.join("root").to_string_lossy())
    }

    #[test]
    fn every_overlord_omp_encrypts_credentials_under_one_key_file_kept_out_of_the_agent_dir() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let key = omp_dir(&env).join("credential.key");
        let contained = contained(&env).env;
        assert_eq!(contained["OMP_CREDENTIAL_KEY_FILE"], key.to_string_lossy());
        assert_eq!(contained["OMP_AUTH_ENCRYPT"], "1");
        assert!(!key.starts_with(agent_dir(&env)), "{}", key.display());
        let session = ensure(&env, "/bin/overlord", true).unwrap().env;
        let login = ensure(&env, "/bin/overlord", false).unwrap().env;
        for name in ["OMP_CREDENTIAL_KEY_FILE", "OMP_AUTH_ENCRYPT"] {
            assert_eq!(session[name], contained[name], "{name}");
            assert_eq!(login[name], contained[name], "{name}");
        }
    }

    #[test]
    fn omp_keeps_group_access_on_its_agent_dir_only_under_session_isolation() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        assert!(
            !contained(&env)
                .env
                .contains_key("OMP_AGENT_DIR_SHARED_GROUP")
        );
        let isolated = env.with("OVERLORD_SESSION_USERS", "overlord-s1,overlord-s2");
        let expected = cfg!(target_os = "linux").then_some("1");
        assert_eq!(
            contained(&isolated)
                .env
                .get("OMP_AGENT_DIR_SHARED_GROUP")
                .map(String::as_str),
            expected
        );
        let login = ensure(&isolated, "/bin/overlord", false).unwrap().env;
        assert_eq!(
            login.get("OMP_AGENT_DIR_SHARED_GROUP").map(String::as_str),
            expected
        );
    }

    #[test]
    fn the_launch_gives_omp_overlords_agent_dir_and_daemon_and_loads_each_extension() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path()).with("OVERLORD_OMP", "/opt/omp");
        let launch = ensure(&env, "/bin/overlord", true).unwrap();
        let overlay = omp_dir(&env).join("config.yml");
        assert_eq!(
            launch.argv[..3],
            [
                "/opt/omp".to_owned(),
                "--config".to_owned(),
                overlay.to_string_lossy().into_owned()
            ]
        );
        let exts: Vec<&str> = launch.argv[3..]
            .chunks(2)
            .map(|p| {
                assert_eq!(p[0], "-e");
                p[1].as_str()
            })
            .collect();
        assert_eq!(exts.len(), 7);
        for e in &exts {
            assert!(Path::new(e).is_file(), "{e}");
            assert!(
                Path::new(e).starts_with(omp_dir(&env).join("extensions")),
                "{e}"
            );
        }
        assert!(omp_dir(&env).join("extensions/lib/overlord.ts").is_file());
        assert_eq!(
            launch.env["PI_CODING_AGENT_DIR"],
            dir.path().join("agent").to_string_lossy()
        );
        assert_eq!(
            launch.env["OMP_DAEMON_DIR"],
            omp_dir(&env).join("root/run/daemon").to_string_lossy()
        );
        assert_eq!(launch.env["OVERLORD_EXE"], "/bin/overlord");
        for v in [
            "OMPCODE",
            "OMP_PROFILE",
            "PI_PROFILE",
            "OMP_DAEMON_TCP",
            "BW_SESSION",
        ] {
            assert!(launch.unset.contains(&v.to_owned()), "{v}");
        }
    }

    #[test]
    fn omps_per_user_root_is_left_to_the_users_environment() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("data/omp")).unwrap();
        let env = env_in(dir.path())
            .with("PI_CONFIG_DIR", ".omp-work")
            .with("XDG_DATA_HOME", dir.path().join("data").to_string_lossy());
        let launch = ensure(&env, "/bin/overlord", true).unwrap();
        for v in ["PI_CONFIG_DIR", "PI_NATIVES_DIR", "XDG_DATA_HOME"] {
            assert!(!launch.env.contains_key(v), "{v} is set");
            assert!(!launch.unset.contains(&v.to_owned()), "{v} is unset");
        }
    }

    #[test]
    fn a_downloaded_omp_link_is_removed_only_when_the_user_has_an_omp_of_their_own() {
        use std::os::unix::fs::{PermissionsExt as _, symlink};
        let dir = tempfile::tempdir().unwrap();
        let users = dir.path().join("brew/bin");
        std::fs::create_dir_all(&users).unwrap();
        let bin = dir.path().join("root/bin");
        std::fs::create_dir_all(&bin).unwrap();
        symlink("../tools/omp-19.4.5/omp", bin.join("omp")).unwrap();
        let path = format!("{}:{}", bin.display(), users.display());
        let env = env_in(dir.path()).with("PATH", &path);
        assert!(!unlink_downloaded_omp(&env).unwrap(), "the only omp stays");
        assert!(bin.join("omp").symlink_metadata().is_ok());
        std::fs::write(users.join("omp"), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(users.join("omp"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
        assert!(unlink_downloaded_omp(&env).unwrap());
        assert!(bin.join("omp").symlink_metadata().is_err());
        symlink("/opt/elsewhere/omp", bin.join("omp")).unwrap();
        assert!(
            !unlink_downloaded_omp(&env).unwrap(),
            "not a downloaded copy"
        );
        assert!(bin.join("omp").symlink_metadata().is_ok());
    }

    #[test]
    fn without_extensions_nothing_is_loaded_with_e() {
        let dir = tempfile::tempdir().unwrap();
        let launch = ensure(&env_in(dir.path()), "/bin/overlord", false).unwrap();
        assert!(!launch.argv.contains(&"-e".to_owned()));
    }

    #[test]
    fn the_overlay_forces_what_sessions_rely_on_and_the_agent_dirs_config_is_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        std::fs::create_dir_all(dir.path().join("agent")).unwrap();
        std::fs::write(dir.path().join("agent/config.yml"), "theme: dark # mine\n").unwrap();
        ensure(&env, "/bin/overlord", true).unwrap();
        assert_eq!(
            std::fs::read_to_string(omp_dir(&env).join("config.yml")).unwrap(),
            OVERLAY
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("agent/config.yml")).unwrap(),
            "theme: dark # mine\n"
        );
    }

    /// A `task` block with no keys omp does not read is one omp refuses, so the whole overlay: the values, and no
    /// unknown key beside them.
    #[test]
    fn the_overlay_bounds_a_subagent_and_names_no_key_omp_does_not_read() {
        use yaml_rust2::YamlLoader;
        let docs = YamlLoader::load_from_str(OVERLAY).unwrap();
        let root = &docs[0];
        let keys = |y: &yaml_rust2::Yaml| -> Vec<String> {
            let mut keys: Vec<String> = y
                .as_hash()
                .unwrap()
                .keys()
                .map(|k| k.as_str().unwrap().to_owned())
                .collect();
            keys.sort();
            keys
        };
        assert_eq!(
            keys(root),
            ["compaction", "mcp", "task", "tools"],
            "the overlay's top-level keys"
        );
        let task = &root["task"];
        assert_eq!(
            keys(task),
            [
                "agentModelOverrides",
                "agentSoftRequestBudget",
                "maxRuntimeMs"
            ],
            "a subagent's wall clock, its request budget and the review child's model"
        );
        assert_eq!(
            task["agentModelOverrides"]["reviewer"].as_str(),
            Some("@slow:medium")
        );
    }

    /// A review child must end with a report inside its parent's review hold: omp's budget force-stop (1.5× the
    /// budget, with a forced report) at the slowest pace seen (33 s a request) lands before the wall clock, which
    /// hard-aborts with no report, and the wall clock lands before the hold.
    #[test]
    fn a_review_child_is_force_stopped_with_a_report_before_the_cap_inside_the_hold() {
        use yaml_rust2::YamlLoader;
        let docs = YamlLoader::load_from_str(OVERLAY).unwrap();
        let task = &docs[0]["task"];
        let cap_ms = task["maxRuntimeMs"].as_i64().unwrap();
        let budget = task["agentSoftRequestBudget"]["reviewer"].as_i64().unwrap();
        let hold_ms = crate::config::stored::WORKING_HELD_MINUTES * 60_000;
        assert!(
            cap_ms < hold_ms,
            "task.maxRuntimeMs {cap_ms} ms must be below reviewers.working-held-minutes ({hold_ms} ms)"
        );
        let force_stop_ms = budget * 3 / 2 * 33_000;
        assert!(
            force_stop_ms + 3 * 60_000 <= cap_ms,
            "the reviewer budget's force-stop ({budget} × 1.5 requests ≈ {force_stop_ms} ms at 33 s) plus 3 min for \
             its forced report must land before task.maxRuntimeMs ({cap_ms} ms)"
        );
    }

    #[test]
    fn mcp_json_gains_the_managed_overlord_entry_keeps_the_others_and_its_mode() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let file = dir.path().join("agent/mcp.json");
        std::fs::create_dir_all(dir.path().join("agent")).unwrap();
        std::fs::write(&file, r#"{"mcpServers":{"exa":{"url":"https://x"}}}"#).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        ensure(&env, "/bin/overlord", true).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(v["mcpServers"]["exa"]["url"], "https://x");
        assert_eq!(v["mcpServers"]["overlord"], managed_entry());
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let before = std::fs::metadata(&file).unwrap().modified().unwrap();
        ensure(&env, "/bin/overlord", true).unwrap();
        assert_eq!(
            std::fs::metadata(&file).unwrap().modified().unwrap(),
            before,
            "rewritten although unchanged"
        );
    }

    #[test]
    fn servers_listed_under_servers_move_to_mcp_servers_where_both_readers_look() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let file = dir.path().join("agent/mcp.json");
        std::fs::create_dir_all(dir.path().join("agent")).unwrap();
        std::fs::write(
            &file,
            r#"{"mcpServers":{},"servers":{"exa":{"url":"https://x"}}}"#,
        )
        .unwrap();
        ensure(&env, "/bin/overlord", true).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(v["mcpServers"]["exa"]["url"], "https://x");
        assert_eq!(v["mcpServers"]["overlord"], managed_entry());
        assert!(v.get("servers").is_none());
    }

    #[test]
    fn a_symlinked_mcp_json_is_written_through() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        std::fs::create_dir_all(dir.path().join("agent")).unwrap();
        std::fs::write(dir.path().join("real.json"), "{}").unwrap();
        std::os::unix::fs::symlink(
            dir.path().join("real.json"),
            dir.path().join("agent/mcp.json"),
        )
        .unwrap();
        ensure(&env, "/bin/overlord", true).unwrap();
        assert!(
            std::fs::symlink_metadata(dir.path().join("agent/mcp.json"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.path().join("real.json")).unwrap())
                .unwrap();
        assert_eq!(v["mcpServers"]["overlord"], managed_entry());
    }

    #[test]
    fn a_dangling_mcp_json_symlink_gets_its_target_created_and_stays_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        std::fs::create_dir_all(dir.path().join("agent")).unwrap();
        std::fs::create_dir_all(dir.path().join("shared")).unwrap();
        // A relative target, joined onto the link's directory.
        std::os::unix::fs::symlink("../shared/mcp.json", dir.path().join("agent/mcp.json"))
            .unwrap();
        ensure(&env, "/bin/overlord", true).unwrap();
        let link = dir.path().join("agent/mcp.json");
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        let v: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("shared/mcp.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(v["mcpServers"]["overlord"], managed_entry());
    }

    #[test]
    fn the_managed_entry_is_overlordds_mcp_endpoint_over_http_with_the_sessions_token() {
        assert_eq!(
            managed_entry(),
            json!({
                "type": "http",
                "url": "${OVERLORD_URL}/api/mcp",
                "headers": {"Authorization": "Bearer ${OVERLORD_TOKEN}"}
            })
        );
    }

    #[test]
    fn the_stdio_entry_an_earlier_release_wrote_is_replaced_whole_and_then_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let file = dir.path().join("agent/mcp.json");
        std::fs::create_dir_all(dir.path().join("agent")).unwrap();
        std::fs::write(
            &file,
            r#"{"mcpServers":{"overlord":{"type":"stdio","command":"${OVERLORD_EXE}","args":["mcp"],"env":{"OVERLORD_URL":"${OVERLORD_URL}","OVERLORD_TOKEN":"${OVERLORD_TOKEN}"}},"exa":{"url":"https://x"}}}"#,
        )
        .unwrap();
        ensure(&env, "/bin/overlord", true).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(v["mcpServers"]["overlord"], managed_entry());
        assert_eq!(v["mcpServers"]["overlord"]["type"], "http");
        assert!(v["mcpServers"]["overlord"].get("command").is_none());
        assert_eq!(v["mcpServers"]["exa"]["url"], "https://x");
        let before = std::fs::metadata(&file).unwrap().modified().unwrap();
        ensure(&env, "/bin/overlord", true).unwrap();
        assert_eq!(
            std::fs::metadata(&file).unwrap().modified().unwrap(),
            before,
            "rewritten although unchanged"
        );
    }

    #[test]
    fn a_missing_mcp_json_is_created_and_a_broken_one_refused_and_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let file = dir.path().join("agent/mcp.json");
        ensure(&env, "/bin/overlord", true).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(v, json!({"mcpServers": {"overlord": managed_entry()}}));
        std::fs::write(&file, "{not json").unwrap();
        assert!(
            ensure(&env, "/bin/overlord", true)
                .unwrap_err()
                .to_string()
                .contains("mcp.json")
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{not json");
    }

    fn mcp_servers(file: &Path) -> Value {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        v["mcpServers"].clone()
    }

    #[test]
    fn each_launch_takes_the_legacy_token_header_out_and_leaves_a_persons_authorization() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let agent = dir.path().join("agent");
        std::fs::create_dir_all(&agent).unwrap();
        let file = agent.join("mcp.json");
        std::fs::write(
            &file,
            json!({"mcpServers": {
                "docs": {"type": "http", "url": "https://docs.example/mcp",
                         "headers": {"Authorization": "!\"${OVERLORD_EXE}\" mcp-auth token docs"}},
                "mine": {"type": "http", "url": "https://docs.example/mcp", "headers": {"Authorization": "Bearer mine"}},
                "anon": {"type": "http", "url": "https://anon.example/mcp"},
            }})
            .to_string(),
        )
        .unwrap();

        ensure(&env, "/bin/overlord", false).unwrap();
        let s = mcp_servers(&file);
        assert_eq!(s["docs"].get("headers"), None);
        assert_eq!(
            s["mine"]["headers"],
            json!({"Authorization": "Bearer mine"})
        );
        assert_eq!(s["anon"].get("headers"), None);
        assert_eq!(s["overlord"], managed_entry());
        let before = std::fs::metadata(&file).unwrap().modified().unwrap();
        ensure(&env, "/bin/overlord", false).unwrap();
        assert_eq!(
            std::fs::metadata(&file).unwrap().modified().unwrap(),
            before,
            "rewritten although unchanged"
        );
    }

    #[test]
    fn a_rewrite_waits_for_the_one_holding_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let held =
            overlord_core::state::open_lock_file(&dir.path().join("agent/mcp.json.lock")).unwrap();
        held.lock().unwrap();
        let rewrite = std::thread::spawn(move || ensure_mcp_json(&env));
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(
            !rewrite.is_finished(),
            "rewrote mcp.json under another holder's lock"
        );
        drop(held);
        rewrite.join().unwrap().unwrap();
        assert!(dir.path().join("agent/mcp.json").is_file());
    }
}
