//! Files whose content runs later with the session's credentials and never meets the guard: git hooks, and the git,
//! gh and ssh config that names commands (`core.hooksPath`, `core.fsmonitor`, `alias.*`, `ProxyCommand`…). Writing one
//! is refused to every session but the main one (`git-control-write`), whatever writes it: a redirection, a writing
//! program, the `write` or `edit` tool, or eval code.

use crate::guard::path::{resolve, tilde};
use crate::guard::{Probe, ProbeError, Who};

/// Whether `who` is held to the rules kept for any session but the main one: a session overlord started whose
/// standing is not main (a standing that could not be resolved counts as not main).
pub(crate) fn outside_main(who: &Who<'_>) -> bool {
    who.is_session() && !who.main()
}

/// The file names of a git directory whose content git runs or reads as config.
const GIT_DIR_CONFIG: [&str; 2] = ["config", "config.worktree"];

/// Whether `path` (absolute, or relative to `cwd`; `~` is the session's home) is git hooks, or git, gh or ssh config:
/// under a `.git` (or `<name>.git`) directory, a `hooks` directory or a `config` file at any depth (worktrees, modules);
/// the repository's `core.hooksPath`; `~/.gitconfig`, `~/.config/git`, `~/.config/gh`, `$XDG_CONFIG_HOME/{git,gh}`,
/// `$GH_CONFIG_DIR`, `~/.ssh`, `/etc/gitconfig`, `/etc/ssh`. Links are resolved first.
pub(crate) fn controls_git(path: &str, cwd: &str, probe: &dyn Probe) -> Result<bool, ProbeError> {
    let home = probe.env("HOME")?;
    let absolute = resolve(cwd, &tilde(path, home.as_deref()));
    let physical = probe.physical_path(&absolute)?;
    for candidate in [&absolute, &physical] {
        if in_git_dir(candidate) || under_any(candidate, &config_roots(probe, home.as_deref())?) {
            return Ok(true);
        }
    }
    if let Some(hooks) = probe.config(cwd, "core.hooksPath")? {
        let base = probe
            .repo_root(cwd)
            .ok()
            .flatten()
            .unwrap_or_else(|| cwd.to_owned());
        let hooks = resolve(&base, &tilde(&hooks, home.as_deref()));
        if under(&absolute, &hooks) || under(&physical, &hooks) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A `hooks` directory or a config file inside a git directory (`.git`, `<name>.git`).
fn in_git_dir(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let Some(git_at) = parts
        .iter()
        .position(|p| p.to_ascii_lowercase().ends_with(".git"))
    else {
        return false;
    };
    let tail = parts.get(git_at + 1..).unwrap_or_default();
    tail.contains(&"hooks")
        || tail
            .last()
            .is_some_and(|last| GIT_DIR_CONFIG.contains(last))
}

/// The config files and directories outside a repository that git, gh or ssh read.
fn config_roots(probe: &dyn Probe, home: Option<&str>) -> Result<Vec<String>, ProbeError> {
    let mut roots = vec!["/etc/gitconfig".to_owned(), "/etc/ssh".to_owned()];
    if let Some(home) = home {
        for at in [".gitconfig", ".config/git", ".config/gh", ".ssh"] {
            roots.push(resolve(home, at));
        }
    }
    if let Some(xdg) = probe.env("XDG_CONFIG_HOME")?.filter(|x| x.starts_with('/')) {
        roots.push(resolve(&xdg, "git"));
        roots.push(resolve(&xdg, "gh"));
    }
    if let Some(gh) = probe.env("GH_CONFIG_DIR")?.filter(|x| x.starts_with('/')) {
        roots.push(resolve("/", &gh));
    }
    Ok(roots)
}

fn under_any(path: &str, roots: &[String]) -> bool {
    roots.iter().any(|root| under(path, root))
}

/// `path` is `root` or inside it.
fn under(path: &str, root: &str) -> bool {
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with('/') || root.ends_with('/'))
}

#[cfg(test)]
mod tests {
    use super::in_git_dir;

    #[test]
    fn a_git_directory_s_hooks_and_config_run_later() {
        for path in [
            "/w/.git/hooks/pre-push",
            "/w/.git/hooks",
            "/w/.git/config",
            "/r/.git/worktrees/feat/config.worktree",
            "/r/.git/modules/sub/hooks/post-checkout",
            "/srv/scratch.git/hooks/update",
            "/srv/scratch.git/config",
        ] {
            assert!(in_git_dir(path), "{path} is git control");
        }
        for path in [
            "/w/src/config",
            "/w/.git/info/exclude",
            "/w/.github/workflows/ci.yml",
            "/w/.gitignore",
            "/w/hooks/pre-push",
        ] {
            assert!(!in_git_dir(path), "{path} is not git control");
        }
    }
}
