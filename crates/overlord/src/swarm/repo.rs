//! The directory a workspace's main session and special roles start in ([`workspace_cwd`]), the
//! repository it works on ([`workspace_repo`]), and the local clone a `--repo` names ([`clone_of`]).

use std::path::{Path, PathBuf};
use std::time::Duration;

use overlord_core::exec::{Call, Exec, RUN_TIMEOUT, Ran};
use overlord_core::github::{origin_repo_of, repo_name};
use overlord_core::json::js_trim;
use overlord_core::{Env, Error};

use super::panes::workspace_dir;

/// Ceiling on a `git` call over a ticket's worktree or clone, a fetch included: an unreachable remote costs its caller
/// this, never a hang.
pub(super) const GIT_TIMEOUT: Duration = Duration::from_secs(30);

/// `git -C <dir> <args>`, bounded by `timeout`: what git answered, untrimmed.
pub(super) fn run_git(exec: &dyn Exec, dir: &str, args: &[&str], timeout: Duration) -> Ran {
    let mut call = vec!["git", "-C", dir];
    call.extend_from_slice(args);
    exec.run(&Call::new(call).timeout(timeout))
}

/// What a successful `git -C <dir> <args>` printed, trimmed; `None` when it failed.
fn git(exec: &dyn Exec, dir: &str, args: &[&str]) -> Option<String> {
    let ran = run_git(exec, dir, args, RUN_TIMEOUT);
    (ran.code == 0).then(|| js_trim(&ran.out).to_owned())
}

fn is_dir(path: &Path) -> bool {
    path.is_dir()
}

/// `realpath`, else the path as given.
fn real(path: &Path) -> String {
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

/// The directory a workspace's main session and special roles start in: `recorded` (its row's `cwd`), else its own directory
/// under the state dir (`workspace_dir`), created on demand. A recorded directory that is gone is refused, unless it
/// is that own directory, which is created again.
pub fn workspace_cwd(key: &str, recorded: Option<&str>, state_dir: &Path) -> Result<String, Error> {
    let own = workspace_dir(key, state_dir);
    let dir = recorded.map_or_else(|| own.clone(), PathBuf::from);
    if dir == own {
        std::fs::create_dir_all(&own)?;
        return Ok(own.to_string_lossy().into_owned());
    }
    if !is_dir(&dir) {
        return Err(Error::refused(format!(
            "workspace {key}'s directory {} is gone",
            dir.display()
        )));
    }
    Ok(real(&dir))
}

/// The repository a workspace works on: its `cwd` when that is a git work tree root, else none.
pub fn workspace_repo(exec: &dyn Exec, cwd: Option<&str>) -> Option<String> {
    let cwd = cwd?;
    if !is_dir(Path::new(cwd)) {
        return None;
    }
    let top = git(exec, cwd, &["rev-parse", "--show-toplevel"])?;
    let resolved = real(Path::new(cwd));
    (real(Path::new(&top)) == resolved).then_some(resolved)
}

/// Where local clones live: `OVERLORD_CODE_ROOTS` (a `:` path list) when a test or a host says otherwise.
pub fn code_roots(env: &Env) -> Vec<PathBuf> {
    if let Some(given) = env.get("OVERLORD_CODE_ROOTS") {
        given.split(':').map(PathBuf::from).collect()
    } else {
        let home = env.home();
        vec![home.join("code/perso"), home.join("code/work")]
    }
}

/// Every clone directly under the code roots: a directory holding `.git`.
fn clones(env: &Env) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for root in code_roots(env) {
        let mut names: Vec<String> = std::fs::read_dir(&root).map_or_default(|entries| {
            entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        });
        names.sort();
        for name in names {
            let dir = root.join(name);
            if dir.join(".git").exists() {
                found.push(dir);
            }
        }
    }
    found
}

fn base_lower(dir: &Path) -> String {
    dir.file_name()
        .map_or_default(|n| n.to_string_lossy().to_lowercase())
}

fn joined(dirs: &[PathBuf]) -> String {
    dirs.iter()
        .map(|d| d.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The local clone a ticket works in. `given` is a path (its work tree root), `owner/name` (the clone of that GitHub
/// repository under the code roots), or a name matched against the clones' directory names: exact, then prefix, then
/// substring, case-insensitive. A tier with one hit wins; several hits, or none at all, refuse with the candidates.
pub fn clone_of(exec: &dyn Exec, env: &Env, given: &str) -> Result<String, Error> {
    let path = if given == "~" {
        env.home()
    } else if let Some(rest) = given.strip_prefix("~/") {
        env.home().join(rest)
    } else {
        PathBuf::from(given)
    };
    if is_dir(&path) {
        let Some(top) = git(
            exec,
            &path.to_string_lossy(),
            &["rev-parse", "--show-toplevel"],
        ) else {
            return Err(Error::refused(format!("{given} is not a git work tree")));
        };
        return Ok(real(Path::new(&top)));
    }
    if given.starts_with(['~', '.', '/']) {
        return Err(Error::refused(format!("--repo {given}: no such directory")));
    }
    let all = clones(env);
    let roots: Vec<PathBuf> = code_roots(env);
    let where_ = joined(&roots);
    let pick = |hits: Vec<PathBuf>, what: &str| -> Result<Option<PathBuf>, Error> {
        if hits.len() > 1 {
            return Err(Error::refused(format!(
                "--repo {given} is ambiguous, {what}: {}",
                joined(&hits)
            )));
        }
        Ok(hits.into_iter().next())
    };
    let slash: Vec<&str> = given.split('/').collect();
    if let [_, name] = slash.as_slice() {
        let wanted = given.to_lowercase();
        let name = name.to_lowercase();
        let hits: Vec<PathBuf> = all
            .iter()
            .filter(|d| base_lower(d) == name)
            .filter(|d| {
                origin_repo_of(exec, d).is_some_and(|o| repo_name(&o).to_lowercase() == wanted)
            })
            .cloned()
            .collect();
        return match pick(hits, "several clones have that origin")? {
            Some(hit) => Ok(real(&hit)),
            None => Err(Error::refused(format!(
                "--repo {given}: no clone under {where_} has that origin"
            ))),
        };
    }
    let n = given.to_lowercase();
    let tiers: [&dyn Fn(&str) -> bool; 3] = [&|k| k == n, &|k| k.starts_with(n.as_str()), &|k| {
        k.contains(n.as_str())
    }];
    for matches in tiers {
        let hits: Vec<PathBuf> = all
            .iter()
            .filter(|d| matches(&base_lower(d)))
            .cloned()
            .collect();
        if let Some(hit) = pick(hits, "it matches")? {
            return Ok(real(&hit));
        }
    }
    let names: Vec<String> = all
        .iter()
        .filter_map(|d| d.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect();
    Err(Error::refused(format!(
        "--repo {given}: no clone matches under {where_}; the clones are {}",
        if names.is_empty() {
            "none".to_owned()
        } else {
            names.join(", ")
        }
    )))
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use overlord_core::RealExec;

    use super::*;

    fn git_init(dir: &Path, origin: Option<&str>) {
        std::fs::create_dir_all(dir).unwrap();
        let exec = RealExec::new(Env::for_tests());
        let d = dir.to_string_lossy().into_owned();
        assert_eq!(
            exec.run(&Call::new(["git", "-C", &d, "init", "-q"])).code,
            0
        );
        if let Some(url) = origin {
            exec.run(&Call::new([
                "git", "-C", &d, "remote", "add", "origin", url,
            ]));
        }
    }

    #[test]
    fn the_workspace_directory_is_its_own_unless_recorded_and_a_gone_one_refuses() {
        let tmp = tempfile::tempdir().unwrap();
        let own = workspace_cwd("/perso/x", None, tmp.path()).unwrap();
        assert!(Path::new(&own).is_dir());
        assert!(own.ends_with("workspaces/perso-x"));
        let gone = tmp.path().join("gone");
        let err = workspace_cwd("/perso/x", Some(&gone.to_string_lossy()), tmp.path()).unwrap_err();
        assert!(err.message().contains("is gone"), "{}", err.message());
        // Its own directory, recorded and removed, is made again.
        std::fs::remove_dir_all(&own).unwrap();
        assert_eq!(
            workspace_cwd("/perso/x", Some(&own), tmp.path()).unwrap(),
            own
        );
    }

    #[test]
    fn clone_of_reads_a_path_an_origin_and_names_by_tier() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("code");
        git_init(
            &root.join("overlord"),
            Some("git@github.com-perso:Les-Sherpas/overlord.git"),
        );
        git_init(&root.join("overlord-web"), None);
        git_init(&root.join("sherpas"), None);
        let env = Env::for_tests().with("OVERLORD_CODE_ROOTS", root.to_string_lossy());
        let exec = RealExec::new(env.clone());
        let real_of = |name: &str| real(&root.join(name));
        assert_eq!(
            clone_of(&exec, &env, "overlord").unwrap(),
            real_of("overlord")
        );
        assert_eq!(clone_of(&exec, &env, "sher").unwrap(), real_of("sherpas"));
        assert_eq!(
            clone_of(&exec, &env, "web").unwrap(),
            real_of("overlord-web")
        );
        assert_eq!(
            clone_of(&exec, &env, "Les-Sherpas/overlord").unwrap(),
            real_of("overlord")
        );
        assert_eq!(
            clone_of(&exec, &env, &root.join("sherpas").to_string_lossy()).unwrap(),
            real_of("sherpas")
        );
        let err = clone_of(&exec, &env, "over").unwrap_err();
        assert!(
            err.message().contains("is ambiguous, it matches"),
            "{}",
            err.message()
        );
        let err = clone_of(&exec, &env, "nothing").unwrap_err();
        assert!(
            err.message()
                .ends_with("the clones are overlord, overlord-web, sherpas"),
            "{}",
            err.message()
        );
        let err = clone_of(&exec, &env, "./nope").unwrap_err();
        assert_eq!(err.message(), "--repo ./nope: no such directory");
        let err = clone_of(&exec, &env, "acme/sherpas").unwrap_err();
        assert!(
            err.message().contains("has that origin"),
            "{}",
            err.message()
        );
    }

    #[test]
    fn the_workspace_repository_is_its_cwd_only_at_a_work_tree_root() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("r");
        git_init(&repo, None);
        std::fs::create_dir_all(repo.join("sub")).unwrap();
        let exec = RealExec::new(Env::for_tests());
        assert_eq!(
            workspace_repo(&exec, Some(&repo.to_string_lossy())),
            Some(real(&repo))
        );
        assert_eq!(
            workspace_repo(&exec, Some(&repo.join("sub").to_string_lossy())),
            None
        );
        assert_eq!(workspace_repo(&exec, None), None);
    }
}
