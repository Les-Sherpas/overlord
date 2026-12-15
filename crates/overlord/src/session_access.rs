//! Which MCP servers and skills a session of each profile starts with. `<agent dir>/mcp.json` lists every server the user
//! has; each tool of each server costs the session's prompt its description, and again at every inventory change, and
//! each skill costs its listing. Each profile has two stored settings (`sessions.mcp.<profile>`,
//! `sessions.skills.<profile>`) naming what it starts with; unset, a profile starts with its default ([`mcp_default`],
//! [`skills_default`]), and [`overlay_for`] turns them
//! into omp's `mcp.allowedServers`, `skills.includeSkills` and `skills.ignoredSkills` in an extra `--config` overlay.
//! omp filters MCP at server granularity: a server's tools come and go with it.
//!
//! A setting is a comma-separated list. Names allow: only those (for MCP, plus `overlord`, the managed entry that
//! carries the verbs). Names with a leading `-` deny: everything but those. Both together: the allowed ones, less the
//! denied. Empty: no filter. An entry may be a glob (`git-*`, `-slack*`): a trailing `*` matches every name it
//! prefixes, among the skills or among the servers of `mcp.json`. `overlord` is never denied.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use overlord_core::json::js_trim;
use overlord_core::{Env, Error};
use serde_json::Value;

use crate::atomic_file::write_if_changed;
use crate::config::row::AccessKind;
use crate::config::stored::stored_value;
use crate::digest::sha256_hex;
use crate::omp::{OVERLORD_SERVER, omp_dir};
use crate::profile::Profile;
use crate::swarm::panes::key_slug;
use overlord_db::Db;

/// The stored setting that names the servers a session of `profile` starts with.
pub const fn mcp_setting_id(profile: Profile) -> &'static str {
    match profile {
        Profile::Lead => "sessions.mcp.lead",
        Profile::Worker => "sessions.mcp.worker",
        Profile::Documentalist => "sessions.mcp.documentalist",
        Profile::Reviewer => "sessions.mcp.reviewer",
        Profile::Orchestrator => "sessions.mcp.orchestrator",
        Profile::Sweeper => "sessions.mcp.sweeper",
    }
}

/// The stored setting that names the skills a session of `profile` starts with.
pub const fn skills_setting_id(profile: Profile) -> &'static str {
    match profile {
        Profile::Lead => "sessions.skills.lead",
        Profile::Worker => "sessions.skills.worker",
        Profile::Documentalist => "sessions.skills.documentalist",
        Profile::Reviewer => "sessions.skills.reviewer",
        Profile::Orchestrator => "sessions.skills.orchestrator",
        Profile::Sweeper => "sessions.skills.sweeper",
    }
}

/// What `sessions.skills.<profile>` holds while nothing is stored: the Lead and the documentalist start with every skill;
/// every other profile starts with every skill but `research` and `cite-or-refuse`, which the documentalist's
/// truth-first work runs on (`templates/documentalist.toml`).
pub const fn skills_default(profile: Profile) -> &'static str {
    match profile {
        Profile::Lead | Profile::Documentalist => "",
        Profile::Worker | Profile::Reviewer | Profile::Orchestrator | Profile::Sweeper => {
            "-research,-cite-or-refuse"
        }
    }
}

/// The servers a worker and a documentalist do not start with by default: those that act in the user's name or on what
/// they own, which a ticket session working in a repository never needs and a prompt injection read off the web or a
/// repository could turn against the user. Messaging that sends as the user (`slack`, `whatsapp`, `imessage`, `gmail`,
/// `google-perso`, `google-workspace` mail, `agent-mail`); money (`stripe`, `splitwise`); infrastructure (`argocd`,
/// `dagu`); physical things (`tesla`); personal data (`medicap`'s health records, `nidi`'s inventory). Globs, so each
/// account variant (`stripe-remote`, `argocd-perso`) is covered.
pub const MCP_DENIED_TO_TICKET_SESSIONS: &str = "-slack*,-whatsapp*,-imessage*,-google-perso*,-google-workspace*,-gmail*,-stripe*,-tesla*,-argocd*,-splitwise*,-agent-mail*,-dagu*,-medicap*,-nidi*";

/// What `sessions.mcp.<profile>` holds while nothing is stored. The Lead starts with every server: the main session
/// speaks for the user under rule voice. A reviewer, an orchestrator and a sweeper start with `lsp` alone (and
/// `overlord`, which [`allowed_servers`] always adds): they read code and call verbs, nothing else. A worker and a
/// documentalist start with every server but [`MCP_DENIED_TO_TICKET_SESSIONS`].
pub const fn mcp_default(profile: Profile) -> &'static str {
    match profile {
        Profile::Lead => "",
        Profile::Reviewer | Profile::Orchestrator | Profile::Sweeper => "lsp",
        Profile::Worker | Profile::Documentalist => MCP_DENIED_TO_TICKET_SESSIONS,
    }
}

/// Whether `entry` of a setting (without its `-`) names `name`: equal, or a glob (`git-*`) prefixing it.
fn entry_matches(entry: &str, name: &str) -> bool {
    match entry.strip_suffix('*') {
        Some(prefix) => name.starts_with(prefix),
        None => entry == name,
    }
}

/// What a `sessions.*` setting id lists: servers for `sessions.mcp.<profile>`, skills for `sessions.skills.<profile>`,
/// else none.
pub fn access_kind(id: &str) -> Option<AccessKind> {
    if id.starts_with("sessions.mcp.") {
        Some(AccessKind::Mcp)
    } else if id.starts_with("sessions.skills.") {
        Some(AccessKind::Skills)
    } else {
        None
    }
}

fn entries(spec: &str) -> impl Iterator<Item = &str> {
    spec.split(',').map(js_trim).filter(|e| !e.is_empty())
}

/// `config set` on a `sessions.mcp.*` or `sessions.skills.*` row: every entry is a name (spaceless), optionally denied
/// with `-`.
pub fn check(spec: &str) -> Result<(), Error> {
    for entry in entries(spec) {
        let name = entry.strip_prefix('-').unwrap_or(entry);
        if name.is_empty() || name.contains(char::is_whitespace) {
            return Err(Error::refused(format!(
                "{entry:?} is not a name: list names separated by commas, a leading - denies one"
            )));
        }
        if name.starts_with('@') {
            return Err(Error::refused(format!(
                "{entry:?} names a skill source, which Overlord no longer keeps: list the skills' names or a glob (git-*)"
            )));
        }
    }
    Ok(())
}

/// `spec` with each stored `-@<source>` entry read as `-*`, as the skill sources' removal leaves it: a role that denied a
/// source's skills denies every skill rather than none. An allowed `@<source>` stays, and matches no skill. Each is
/// logged with the setting, so the person can list the skills' names instead.
fn without_source_entries(spec: &str, workspace: &str, setting: &str) -> String {
    entries(spec)
        .map(|entry| {
            if entry.starts_with('@') || entry.starts_with("-@") {
                tracing::warn!(
                    "{setting} of {workspace} holds the skill source entry {entry:?}, which Overlord no longer expands: list the skills' names or a glob (git-*)"
                );
            }
            if entry.starts_with("-@") { "-*" } else { entry }
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// The names `spec` allows and the names it denies (without their `-`).
pub fn split(spec: &str) -> (Vec<&str>, Vec<&str>) {
    let (mut allow, mut deny) = (Vec::new(), Vec::new());
    for entry in entries(spec) {
        match entry.strip_prefix('-') {
            Some(name) => deny.push(name),
            None => allow.push(entry),
        }
    }
    (allow, deny)
}

/// The servers `spec` lets a session start, out of the `configured` ones of `mcp.json`: none for an empty `spec`
/// (no filter). An allowed name stands even when not configured; an allowed glob stands for the configured names it
/// matches; a denied name or glob removes every match. `overlord` is always among them.
pub fn allowed_servers(spec: &str, configured: &[String]) -> Option<Vec<String>> {
    let (allow, deny) = split(spec);
    if allow.is_empty() && deny.is_empty() {
        return None;
    }
    let mut out: Vec<String> = if allow.is_empty() {
        configured.to_vec()
    } else {
        allow
            .iter()
            .flat_map(|entry| {
                if entry.ends_with('*') {
                    configured
                        .iter()
                        .filter(|name| entry_matches(entry, name))
                        .cloned()
                        .collect()
                } else {
                    vec![(*entry).to_owned()]
                }
            })
            .collect()
    };
    out.retain(|n| !deny.iter().any(|entry| entry_matches(entry, n)));
    if !out.iter().any(|n| n == OVERLORD_SERVER) {
        out.push(OVERLORD_SERVER.to_owned());
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|n| seen.insert(n.clone()));
    Some(out)
}

/// The servers some profile of `workspace` starts with, out of the `configured` ones: a profile whose setting (stored,
/// else its [`mcp_default`]) filters nothing starts with every one.
pub fn role_used_servers(
    db: &Db,
    workspace: &str,
    configured: &[String],
) -> Result<BTreeSet<String>, Error> {
    let mut used = BTreeSet::new();
    for profile in Profile::ALL {
        let spec = stored_value(db, workspace, mcp_setting_id(profile))?;
        used.extend(allowed_servers(&spec, configured).unwrap_or_else(|| configured.to_vec()));
    }
    Ok(used)
}

/// The server names of the config at `path`: `mcpServers` unless it is empty, then `servers`, as omp reads it; none
/// when there is no such file.
pub fn configured_servers(path: &Path) -> Result<Vec<String>, Error> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(Error::refused(format!("{}: {e}", path.display()))),
    };
    let root: Value = serde_json::from_str(&text)
        .map_err(|e| Error::refused(format!("{}: {e}", path.display())))?;
    let listed = |key: &str| {
        root.get(key)
            .and_then(Value::as_object)
            .filter(|m| !m.is_empty())
    };
    Ok(listed("mcpServers")
        .or_else(|| listed("servers"))
        .map_or_default(|m| m.keys().cloned().collect()))
}

/// The profile whose access a session starts with: the main session's is the Lead's, one with no profile (a bare
/// session) a worker's.
pub const fn access_profile(main: bool, profile: Option<Profile>) -> Profile {
    if main {
        return Profile::Lead;
    }
    match profile {
        Some(profile) => profile,
        None => Profile::Worker,
    }
}

/// Where an overlay holding `text` is written for `profile` of `workspace`. The name carries the text's digest, so a
/// file never changes once written: what a running session was started with stays readable at the path its `--config`
/// names ([`runs_saved_access`]), and two workspaces on one host never share a file.
pub fn overlay_path(env: &Env, workspace: &str, profile: Profile, text: &str) -> PathBuf {
    let digest = sha256_hex(text.as_bytes());
    omp_dir(env).join(format!(
        "{OVERLAY_PREFIX}{}-{}-{}.yml",
        key_slug(workspace),
        profile.name(),
        digest.get(..12).unwrap_or(&digest)
    ))
}

/// The file name every access overlay starts with; `config-mcp-` is the name an older overlord wrote them under.
const OVERLAY_PREFIX: &str = "config-access-";
const LEGACY_OVERLAY_PREFIX: &str = "config-mcp-";

/// The overlay's text for the two settings: none when both let everything through.
fn overlay_text(mcp: Option<Vec<String>>, skills_spec: &str) -> Result<Option<String>, Error> {
    let list = |names: &[&str]| serde_json::to_string(names).map_err(Error::internal);
    let mut lines = Vec::new();
    if let Some(servers) = mcp {
        let servers: Vec<&str> = servers.iter().map(String::as_str).collect();
        lines.push(format!("mcp:\n  allowedServers: {}\n", list(&servers)?));
    }
    let (include, ignore) = split(skills_spec);
    if !include.is_empty() || !ignore.is_empty() {
        lines.push("skills:\n".to_owned());
        if !include.is_empty() {
            lines.push(format!("  includeSkills: {}\n", list(&include)?));
        }
        if !ignore.is_empty() {
            lines.push(format!("  ignoredSkills: {}\n", list(&ignore)?));
        }
    }
    Ok((!lines.is_empty()).then(|| lines.concat()))
}

/// The overlay text `workspace`'s stored settings give a session of `profile` now: none when they let everything
/// through.
pub fn saved_overlay_text(
    db: &Db,
    env: &Env,
    workspace: &str,
    profile: Profile,
) -> Result<Option<String>, Error> {
    let mcp_spec = stored_value(db, workspace, mcp_setting_id(profile))?;
    let skills_spec = without_source_entries(
        &stored_value(db, workspace, skills_setting_id(profile))?,
        workspace,
        skills_setting_id(profile),
    );
    let configured = if entries(&mcp_spec).any(|e| e.starts_with('-') || e.ends_with('*')) {
        configured_servers(&crate::mcp::mcp_config_path(env))?
    } else {
        Vec::new()
    };
    overlay_text(allowed_servers(&mcp_spec, &configured), &skills_spec)
}

/// The overlay a session of `profile` starts with, written for `workspace`'s settings as they are now; none when they
/// let everything through.
pub fn overlay_for(
    db: &Db,
    env: &Env,
    workspace: &str,
    profile: Profile,
) -> Result<Option<PathBuf>, Error> {
    let Some(text) = saved_overlay_text(db, env, workspace, profile)? else {
        return Ok(None);
    };
    let path = overlay_path(env, workspace, profile, &text);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    write_if_changed(&path, text.as_bytes(), None)?;
    Ok(Some(path))
}

/// The `--config` overlays a session the supervisor starts again (overlordd's resume, a restart after an exit) gets,
/// rebuilt from the settings as they are now, read off its stored spawn environment: its workspace (`OVERLORD_KEY`),
/// whether it is the main session (`OVERLORD_MAIN`) and its profile (`OVERLORD_PROFILE`, empty for a bare session).
/// `None` for an environment that names no workspace: its stored overlays stand.
pub fn overlays_for_spawn(
    db: &Db,
    env: &Env,
    spawn_env: &BTreeMap<String, String>,
) -> Result<Option<Vec<String>>, Error> {
    let Some(workspace) = spawn_env.get("OVERLORD_KEY").filter(|k| !k.is_empty()) else {
        return Ok(None);
    };
    let main = spawn_env.get("OVERLORD_MAIN").is_some_and(|m| m == "1");
    let profile = match spawn_env.get("OVERLORD_PROFILE").map(String::as_str) {
        None | Some("") => None,
        Some(name) => Some(Profile::parse(name).ok_or_else(|| {
            Error::refused(format!(
                "OVERLORD_PROFILE {name:?} is no profile: lead, worker, reviewer or orchestrator"
            ))
        })?),
    };
    let overlays = overlay_for(db, env, workspace, access_profile(main, profile))?.into_iter();
    let browser = match spawn_env.get("OVERLORD_SESSION").filter(|s| !s.is_empty()) {
        Some(session) => {
            crate::browser::overlay_for_session(db, env, workspace, session, main, profile)?
        }
        None => None,
    };
    Ok(Some(
        overlays
            .chain(browser)
            .map(|p| p.to_string_lossy().into_owned())
            .collect(),
    ))
}

/// The access overlay a child's `argv` was started with: the `--config` file named like one, current or legacy.
fn running_overlay(argv: &[String]) -> Option<&str> {
    argv.windows(2).find_map(|pair| match pair {
        [flag, path] if flag == "--config" => {
            let name = Path::new(path).file_name()?.to_str()?;
            (name.starts_with(OVERLAY_PREFIX) || name.starts_with(LEGACY_OVERLAY_PREFIX))
                .then_some(path.as_str())
        }
        _ => None,
    })
}

/// Whether a running child (its `argv`) runs the access `saved` gives (the overlay text, none for everything): it was
/// started with no access overlay and none is saved, or with one holding the same text. An overlay file gone since
/// reads as another access.
pub fn runs_saved_access(argv: &[String], saved: Option<&str>) -> bool {
    match (running_overlay(argv), saved) {
        (None, None) => true,
        (Some(path), Some(saved)) => std::fs::read_to_string(path).is_ok_and(|text| text == saved),
        _ => false,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    /// The skills [`skills_default`] keeps from every profile but the Lead and the documentalist.
    const DOCUMENTALIST_SKILLS: [&str; 2] = ["research", "cite-or-refuse"];

    /// Whether a session starts with the skill `name`, by the setting as `spec` holds it: an allow list names it (or a
    /// glob does), and no deny entry does.
    fn lets_skill_through(spec: &str, name: &str) -> bool {
        let (allow, deny) = split(spec);
        let matches = |entry: &&str| entry_matches(entry, name);
        !deny.iter().any(matches) && (allow.is_empty() || allow.iter().any(matches))
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|n| (*n).to_owned()).collect()
    }

    #[test]
    fn allowed_names_are_the_only_servers_besides_overlord() {
        assert_eq!(
            allowed_servers("hindsight, exa", &names(&["slack", "exa"])),
            Some(names(&["hindsight", "exa", "overlord"]))
        );
    }

    #[test]
    fn denied_names_leave_every_other_configured_server() {
        assert_eq!(
            allowed_servers("-slack", &names(&["slack", "exa", "overlord"])),
            Some(names(&["exa", "overlord"]))
        );
        assert_eq!(
            allowed_servers("exa,slack,-slack", &names(&["x"])),
            Some(names(&["exa", "overlord"]))
        );
    }

    #[test]
    fn a_glob_allows_the_configured_servers_it_prefixes_and_a_glob_denial_removes_every_match() {
        let configured = names(&["google-perso", "google-workspace", "exa", "overlord"]);
        assert_eq!(
            allowed_servers("google-*,lsp", &configured),
            Some(names(&[
                "google-perso",
                "google-workspace",
                "lsp",
                "overlord"
            ]))
        );
        assert_eq!(
            allowed_servers("-google*", &configured),
            Some(names(&["exa", "overlord"]))
        );
        assert_eq!(
            allowed_servers("google-*,-google-w*", &configured),
            Some(names(&["google-perso", "overlord"]))
        );
    }

    #[test]
    fn a_denial_of_every_server_by_glob_keeps_the_verbs() {
        assert_eq!(
            allowed_servers("-*", &names(&["exa", "overlord", "slack"])),
            Some(names(&["overlord"]))
        );
    }

    const CONFIGURED: [&str; 10] = [
        "exa",
        "linear",
        "lsp",
        "slack",
        "whatsapp",
        "google-perso",
        "stripe-remote",
        "tesla",
        "argocd-perso",
        "overlord",
    ];

    #[test]
    fn an_unset_worker_or_documentalist_starts_without_the_servers_acting_in_the_users_name() {
        let db = workspace_db();
        for profile in [Profile::Worker, Profile::Documentalist] {
            let spec = stored_value(&db, WS, mcp_setting_id(profile)).unwrap();
            let allowed = allowed_servers(&spec, &names(&CONFIGURED)).unwrap();
            assert_eq!(
                allowed,
                names(&["exa", "linear", "lsp", "overlord"]),
                "{profile}, as {spec:?}"
            );
        }
    }

    #[test]
    fn an_unset_reviewer_orchestrator_or_sweeper_starts_with_lsp_and_the_verbs_alone() {
        let db = workspace_db();
        for profile in [Profile::Reviewer, Profile::Orchestrator, Profile::Sweeper] {
            let spec = stored_value(&db, WS, mcp_setting_id(profile)).unwrap();
            assert_eq!(
                allowed_servers(&spec, &names(&CONFIGURED)),
                Some(names(&["lsp", "overlord"])),
                "{profile}, as {spec:?}"
            );
        }
    }

    #[test]
    fn an_unset_lead_starts_with_every_server() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let db = workspace_db();
        let spec = stored_value(&db, WS, mcp_setting_id(Profile::Lead)).unwrap();
        assert_eq!(allowed_servers(&spec, &names(&CONFIGURED)), None);
        assert_eq!(
            saved_overlay_text(&db, &env, WS, Profile::Lead).unwrap(),
            None
        );
        assert_eq!(
            role_used_servers(&db, WS, &names(&CONFIGURED)).unwrap(),
            names(&CONFIGURED).into_iter().collect::<BTreeSet<_>>(),
            "the Lead starts with every server, so some role uses each"
        );
    }

    #[test]
    fn an_unset_workers_overlay_lists_the_configured_servers_but_those_acting_in_the_users_name() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let agent = dir.path().join("agent");
        std::fs::create_dir_all(&agent).unwrap();
        std::fs::write(
            agent.join("mcp.json"),
            r#"{"mcpServers":{"exa":{"command":"x"},"slack":{"command":"x"},"stripe-remote":{"command":"x"}}}"#,
        )
        .unwrap();
        let db = workspace_db();
        let worker = saved_overlay_text(&db, &env, WS, Profile::Worker)
            .unwrap()
            .unwrap();
        assert!(
            worker.starts_with("mcp:\n  allowedServers: [\"exa\",\"overlord\"]\n"),
            "{worker}"
        );
    }

    #[test]
    fn an_empty_setting_filters_nothing_and_a_denial_of_everything_keeps_the_verbs() {
        assert_eq!(allowed_servers(" , ", &names(&["a"])), None);
        assert_eq!(
            allowed_servers("-a", &names(&["a"])),
            Some(names(&["overlord"]))
        );
    }

    #[test]
    fn the_overlay_names_servers_and_skills_and_is_none_when_nothing_is_filtered() {
        assert_eq!(overlay_text(None, " ").unwrap(), None);
        assert_eq!(
            overlay_text(Some(names(&["exa", "overlord"])), "git-*,-impeccable").unwrap(),
            Some(
                "mcp:\n  allowedServers: [\"exa\",\"overlord\"]\nskills:\n  includeSkills: [\"git-*\"]\n  ignoredSkills: [\"impeccable\"]\n"
                    .to_owned()
            )
        );
        assert_eq!(
            overlay_text(None, "-lavish").unwrap(),
            Some("skills:\n  ignoredSkills: [\"lavish\"]\n".to_owned())
        );
    }

    #[test]
    fn a_stored_source_entry_denies_every_skill_when_denied_and_matches_none_when_allowed() {
        assert_eq!(
            without_source_entries("-@agent-skills, mine", "/w", "sessions.skills.worker"),
            "-*,mine"
        );
        assert_eq!(
            without_source_entries("@agent-skills,git-*", "/w", "sessions.skills.worker"),
            "@agent-skills,git-*"
        );
        assert_eq!(
            overlay_text(None, &without_source_entries("-@agent-skills", "/w", "x")).unwrap(),
            Some("skills:\n  ignoredSkills: [\"*\"]\n".to_owned())
        );
    }

    #[test]
    fn the_check_refuses_a_skill_source_entry() {
        assert!(check("@overlord-skills").is_err());
        assert!(check("a,-@x").is_err());
    }

    #[test]
    fn the_check_refuses_a_name_with_a_space_or_a_bare_dash() {
        assert!(check("a,-b").is_ok());
        assert!(check("a b").is_err());
        assert!(check("-").is_err());
    }

    const WS: &str = "/perso/scratch";

    fn env_in(dir: &Path) -> Env {
        Env::empty()
            .with("HOME", dir.join("home").to_string_lossy())
            .with("OVERLORD_AGENT_DIR", dir.join("agent").to_string_lossy())
            .with("OVERLORD_ROOT", dir.join("root").to_string_lossy())
    }

    fn spawn_env(profile: &str, main: bool) -> BTreeMap<String, String> {
        let mut env = BTreeMap::from([
            ("OVERLORD_KEY".to_owned(), WS.to_owned()),
            ("OVERLORD_PROFILE".to_owned(), profile.to_owned()),
        ]);
        if main {
            env.insert("OVERLORD_MAIN".to_owned(), "1".to_owned());
        }
        env
    }

    fn workspace_db() -> Db {
        let db = overlord_db::testdb();
        crate::store::workspaces::init_workspace(
            &db,
            WS,
            "Main",
            1.0,
            &crate::store::workspaces::WorkspaceFields::default(),
        )
        .unwrap();
        db
    }

    fn overlay_text_at(paths: &[String]) -> String {
        std::fs::read_to_string(&paths[0]).unwrap()
    }

    #[test]
    fn a_restarted_session_gets_the_overlay_of_the_settings_as_they_are_now() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let db = workspace_db();
        crate::store::stored::store_value(&db, WS, "sessions.mcp.lead", "hindsight,exa", 1.0)
            .unwrap();
        let before = overlays_for_spawn(&db, &env, &spawn_env("lead", true))
            .unwrap()
            .unwrap();
        assert_eq!(
            overlay_text_at(&before),
            "mcp:\n  allowedServers: [\"hindsight\",\"exa\",\"overlord\"]\n"
        );
        crate::store::stored::store_value(&db, WS, "sessions.mcp.lead", "exa,lsp", 1.0).unwrap();
        let after = overlays_for_spawn(&db, &env, &spawn_env("lead", true))
            .unwrap()
            .unwrap();
        assert_ne!(after, before, "a new text is a new file");
        assert_eq!(
            overlay_text_at(&after),
            "mcp:\n  allowedServers: [\"exa\",\"lsp\",\"overlord\"]\n"
        );
        assert_eq!(
            overlay_text_at(&before),
            "mcp:\n  allowedServers: [\"hindsight\",\"exa\",\"overlord\"]\n",
            "the file a running session started with is never rewritten"
        );
    }

    #[test]
    fn a_stored_empty_setting_lets_every_server_through_and_keeps_only_the_default_skill_denials() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let db = workspace_db();
        crate::store::stored::store_value(&db, WS, "sessions.mcp.orchestrator", "", 1.0).unwrap();
        let paths = overlays_for_spawn(&db, &env, &spawn_env("orchestrator", false))
            .unwrap()
            .unwrap();
        assert_eq!(
            overlay_text_at(&paths),
            "skills:\n  ignoredSkills: [\"research\",\"cite-or-refuse\"]\n"
        );
    }

    #[test]
    fn only_the_lead_and_the_documentalist_start_with_research_and_cite_or_refuse() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let db = workspace_db();
        for profile in Profile::ALL {
            let spec = stored_value(&db, WS, skills_setting_id(profile)).unwrap();
            for skill in DOCUMENTALIST_SKILLS {
                assert_eq!(
                    lets_skill_through(&spec, skill),
                    matches!(profile, Profile::Lead | Profile::Documentalist),
                    "{profile} and {skill}, as {spec:?}"
                );
            }
            assert!(
                lets_skill_through(&spec, "feature"),
                "{profile} keeps every other skill, as {spec:?}"
            );
        }
        let documentalist = saved_overlay_text(&db, &env, WS, Profile::Documentalist)
            .unwrap()
            .unwrap();
        assert!(
            !documentalist.contains("skills:"),
            "the documentalist starts with every skill: no skills overlay\n{documentalist}"
        );
        let worker = saved_overlay_text(&db, &env, WS, Profile::Worker)
            .unwrap()
            .unwrap();
        assert!(
            worker.contains("ignoredSkills: [\"research\",\"cite-or-refuse\"]"),
            "{worker}"
        );
    }

    #[test]
    fn a_bare_session_starts_with_a_workers_access_and_the_main_session_with_the_leads() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let db = workspace_db();
        crate::store::stored::store_value(&db, WS, "sessions.mcp.worker", "exa", 1.0).unwrap();
        let bare = overlays_for_spawn(&db, &env, &spawn_env("", false))
            .unwrap()
            .unwrap();
        assert_eq!(
            overlay_text_at(&bare),
            "mcp:\n  allowedServers: [\"exa\",\"overlord\"]\nskills:\n  ignoredSkills: [\"research\",\"cite-or-refuse\"]\n"
        );
        crate::store::stored::store_value(&db, WS, "sessions.mcp.lead", "hindsight", 1.0).unwrap();
        let main = overlays_for_spawn(&db, &env, &spawn_env("worker", true))
            .unwrap()
            .unwrap();
        assert!(
            overlay_text_at(&main).contains("hindsight"),
            "the lead's setting"
        );
    }

    #[test]
    fn a_spawn_environment_with_no_workspace_keeps_its_overlays_and_a_bad_profile_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let db = workspace_db();
        assert_eq!(
            overlays_for_spawn(&db, &env, &BTreeMap::new()).unwrap(),
            None
        );
        let err = overlays_for_spawn(&db, &env, &spawn_env("captain", false)).unwrap_err();
        assert!(err.message().contains("captain"), "{err}");
    }

    #[test]
    fn a_running_child_runs_the_saved_access_only_when_its_overlay_holds_the_saved_text() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("config-mcp-perso-overlord-lead.yml");
        std::fs::write(&legacy, "mcp:\n  allowedServers: [\"exa\",\"overlord\"]\n").unwrap();
        let argv = |overlay: Option<&Path>| {
            let mut argv = names(&["omp", "--config", "/r/omp/config.yml"]);
            if let Some(path) = overlay {
                argv.extend(["--config".to_owned(), path.to_string_lossy().into_owned()]);
            }
            argv
        };
        let same = "mcp:\n  allowedServers: [\"exa\",\"overlord\"]\n";
        assert!(runs_saved_access(&argv(Some(&legacy)), Some(same)));
        assert!(!runs_saved_access(&argv(Some(&legacy)), Some("skills:\n")));
        assert!(!runs_saved_access(&argv(Some(&legacy)), None));
        assert!(!runs_saved_access(&argv(None), Some(same)));
        assert!(runs_saved_access(&argv(None), None));
        let gone = dir.path().join("config-access-x-lead-0.yml");
        assert!(!runs_saved_access(&argv(Some(&gone)), Some(same)));
    }
}
