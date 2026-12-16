//! The personal plugin workspace (README section 13): a git repository at `<state dir>/plugins/personal/` where an
//! agent writes the user's own plugins, one folder per plugin at its root. Each such folder is a dev folder
//! ([`super::dev::dev_dirs`]) with no setting to write, so it is listed as `<name>@dev`, reloads its tab on a save, and
//! needs the web user's review like any dev plugin.
//!
//! overlordd seeds the workspace at every start ([`seed`]): `git init` and a first commit when it is not a repository
//! yet, then the template files of `templates/personal-plugins/` exactly as shipped. The template holds the workspace's
//! `AGENTS.md` and `.overlord-authoring/`, an omp plugin with no Overlord block that carries the `overlord-plugin`
//! skill. It is a dot folder so the dock never lists it; [`session_plugin_dirs`] hands it to omp.

use std::path::{Path, PathBuf};
use std::time::Duration;

use overlord_core::exec::{Call, Exec};
use overlord_core::{Env, Error, StateDir};
use overlord_db::Db;

use super::check::check_folder;
use super::dev::{configured_dev_dirs, dev_id};
use super::grants::{self, Components, GrantState};
use super::loader::PluginState;

/// Overlord's own folder in the workspace: the `overlord-plugin` skill as an omp plugin.
pub const AUTHORING_DIR: &str = ".overlord-authoring";

/// What the seeded skill says in place of the workspace's absolute path: a session has no variable naming the state dir.
const ROOT_PLACEHOLDER: &str = "{{personal_root}}";

/// The files [`seed`] writes, relative to the workspace root.
const TEMPLATE: [(&str, &str); 3] = [
    (
        "AGENTS.md",
        include_str!("../../templates/personal-plugins/AGENTS.md"),
    ),
    (
        ".overlord-authoring/plugin.json",
        include_str!("../../templates/personal-plugins/.overlord-authoring/plugin.json"),
    ),
    (
        ".overlord-authoring/skills/overlord-plugin/SKILL.md",
        include_str!(
            "../../templates/personal-plugins/.overlord-authoring/skills/overlord-plugin/SKILL.md"
        ),
    ),
];

/// The author of the workspace's first commit, unsigned: later commits are the session's.
const SEED_AUTHOR: [&str; 6] = [
    "-c",
    "user.name=Overlord",
    "-c",
    "user.email=overlord@localhost",
    "-c",
    "commit.gpgsign=false",
];

const GIT_TIMEOUT: Duration = Duration::from_secs(30);

/// The workspace's root; `None` where the state dir cannot be resolved (overlordd's client).
pub fn personal_root(env: &Env) -> Option<PathBuf> {
    StateDir::resolve(env)
        .ok()
        .map(|state| state.path().join("plugins").join("personal"))
}

/// The plugin folders of the workspace at `root`: each immediate subfolder holding a `plugin.json`, a dot folder aside,
/// sorted.
pub fn plugin_folders(root: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .map(|entry| entry.path())
        .filter(|dir| dir.is_dir() && dir.join("plugin.json").is_file())
        .collect();
    found.sort();
    found
}

/// The template's files as [`seed`] writes them in the workspace at `root`: path relative to it, and contents.
pub fn rendered_template(root: &Path) -> impl Iterator<Item = (&'static str, String)> + '_ {
    let at = root.to_string_lossy();
    TEMPLATE
        .into_iter()
        .map(move |(relative, text)| (relative, text.replace(ROOT_PLACEHOLDER, &at)))
}

fn io(path: &Path, e: &std::io::Error) -> Error {
    Error::refused(format!("{}: {e}", path.display()))
}

fn git(exec: &dyn Exec, root: &Path, args: &[&str]) -> Result<(), Error> {
    let dir = root.to_string_lossy();
    let mut words = vec!["git", "-C", &dir];
    words.extend_from_slice(args);
    let ran = exec.run(&Call::new(words).timeout(GIT_TIMEOUT));
    if ran.code == 0 && !ran.timed_out {
        Ok(())
    } else {
        Err(Error::refused(format!(
            "`git {}` in {} exited {}: {}",
            args.join(" "),
            root.display(),
            ran.code,
            ran.err.trim()
        )))
    }
}

/// Every file under `dir`, relative to `root`.
fn files_under(dir: &Path, root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_owned()];
    while let Some(at) = pending.pop() {
        for entry in std::fs::read_dir(&at).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if let Ok(relative) = path.strip_prefix(root) {
                found.push(relative.to_string_lossy().into_owned());
            }
        }
    }
    found
}

/// Writes the template into `root`: each file rewritten when it differs, and `.overlord-authoring/` emptied first when it
/// holds a file the template has not, since omp loads everything in it into sessions unreviewed.
fn write_template(root: &Path) -> Result<(), Error> {
    let authoring = root.join(AUTHORING_DIR);
    let foreign = files_under(&authoring, root)
        .iter()
        .any(|file| !TEMPLATE.iter().any(|(relative, _)| relative == file));
    if foreign {
        std::fs::remove_dir_all(&authoring).map_err(|e| io(&authoring, &e))?;
    }
    for (relative, want) in rendered_template(root) {
        let path = root.join(relative);
        if std::fs::read_to_string(&path).is_ok_and(|have| have == want) {
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| io(parent, &e))?;
        }
        std::fs::write(&path, want).map_err(|e| io(&path, &e))?;
    }
    Ok(())
}

/// Seeds the workspace at `root`: a repository with a first commit of the template when it is none, then the template
/// files as shipped. Nothing else in it is touched: no other folder, no commit after the first.
pub fn seed_at(root: &Path, exec: &dyn Exec) -> Result<(), Error> {
    use std::os::unix::fs::PermissionsExt as _;
    let parent = root.parent().unwrap_or(root);
    std::fs::create_dir_all(root).map_err(|e| io(root, &e))?;
    // Under session isolation the state dir is 0711 and sessions run as other users: they reach the workspace by path
    // through `plugins/`, and through the host-given group of the workspace itself (decisions D25).
    std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o711))
        .map_err(|e| io(parent, &e))?;
    std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o2770))
        .map_err(|e| io(root, &e))?;
    if !root.join(".git").exists() {
        git(
            exec,
            root,
            &[
                "-c",
                "init.defaultBranch=main",
                "init",
                "-q",
                "--shared=group",
            ],
        )?;
    }
    write_template(root)?;
    // Not at init: a start that stopped between init and the first commit commits at the next one.
    if git(exec, root, &["rev-parse", "--verify", "-q", "HEAD"]).is_err() {
        let mut add = vec!["add", "--"];
        add.extend(TEMPLATE.iter().map(|(relative, _)| *relative));
        git(exec, root, &add)?;
        let mut commit = SEED_AUTHOR.to_vec();
        commit.extend([
            "commit",
            "-q",
            "--no-verify",
            "-m",
            "Personal Overlord plugins",
        ]);
        git(exec, root, &commit)?;
    }
    Ok(())
}

/// [`seed_at`] the workspace of `env`, logging what fails: a workspace that cannot be written never stops overlordd.
pub fn seed(env: &Env, exec: &dyn Exec) {
    let Some(root) = personal_root(env) else {
        return;
    };
    if let Err(e) = seed_at(&root, exec) {
        tracing::warn!(
            "overlordd: the personal plugin workspace {} is not seeded: {e}",
            root.display()
        );
    }
}

/// Whether the personal plugin at `dir` may reach omp's sessions: what it gives them, with its permissions, is what
/// the web user allowed, or it gives nothing to review. The same key the dock shows (`GET /api/plugins`).
fn allowed_in_sessions(db: &Db, dir: &Path) -> bool {
    let report = check_folder(dir);
    let name = report.name.unwrap_or_else(|| {
        dir.file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
    });
    let permissions = match report.state {
        PluginState::Ok(manifest) => manifest.permissions,
        _ => Vec::new(),
    };
    let components = Components::read(dir);
    let key = grants::grant_key(&permissions, &components);
    let nothing = grants::nothing_to_review(&permissions, &components);
    grants::stored(db, &dev_id(&name))
        .is_ok_and(|stored| grants::state_of(&key, nothing, stored.as_ref()) == GrantState::Granted)
}

/// The plugin folders omp's sessions load (`--plugin-dir`): the configured dev folders, which their author named, the
/// workspace's `.overlord-authoring/`, and each personal plugin the web user allowed. A personal plugin waiting for its
/// review stays out: an agent wrote it, and its skills and MCP servers would run unsandboxed in every session.
pub fn session_plugin_dirs(env: &Env, db: &Db) -> Vec<PathBuf> {
    // A setting that cannot be read starts the session without dev folders; `GET /api/plugins` says why.
    let mut dirs = configured_dev_dirs(env).unwrap_or_default();
    if let Some(root) = personal_root(env) {
        let personal = std::iter::once(root.join(AUTHORING_DIR)).chain(
            plugin_folders(&root)
                .into_iter()
                .filter(|dir| allowed_in_sessions(db, dir)),
        );
        for dir in personal {
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
    }
    dirs.retain(|dir| dir.is_dir());
    dirs
}
