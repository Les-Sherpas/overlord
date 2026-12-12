//! What the guard tests share: `World` and `probe` (minus `gates`, `roles`, `coordinators` and `held`, which only
//! the removed pipeline and coordinator rules read), the `ANN` and `MAIN` sessions, `check`, and `Broken`, a probe
//! whose chosen reads fail (the TS suite's `BROKEN`). A scratch repository's links live in `World::links` (plan
//! Decision 11): no test touches the filesystem.
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;
use std::fmt;

use crate::guard::{
    Defs, Probe, ProbeError, RepoForm, RowRef, Standing, Who, check_bash, collect_defs,
};

/// The directory every command runs in.
pub const CWD: &str = "/w";

/// overlord's state directory on this test host.
pub const STATE: &str = "/home/ann/.local/state/overlord";

/// A world's facts as a table row can hold them: `(field, key, value)`, field one of `branch`, `defaults`, `config`,
/// `git_aliases`, `gh_aliases`, `files`, `owners`, `calls`, `emptied`, `env`, `links`, `forms` (see `World::with`).
pub type Spec = &'static [(&'static str, &'static str, &'static str)];

/// A host where every checkout is on `feat` unless `branch` says otherwise.
pub struct World {
    /// A checkout's branch, by directory; an absent directory is on `feat`, a `None` is detached.
    pub branch: BTreeMap<String, Option<String>>,
    /// A remote's default branch, by remote name.
    pub defaults: BTreeMap<String, String>,
    pub config: BTreeMap<String, String>,
    pub git_aliases: BTreeMap<String, String>,
    pub gh_aliases: BTreeMap<String, String>,
    pub files: BTreeMap<String, String>,
    /// The shell rc snapshot `shell_defs` reads; `None` is no rc.
    pub rc: Option<String>,
    /// Merge slots' owners: by `slot:<n>`, by slug, by id, and by `<repo>#<pr>`.
    pub owners: BTreeMap<String, String>,
    /// The session holding a called, unexpired merge slot, by `<repo>#<pr>`.
    pub calls: BTreeMap<String, String>,
    /// The pull requests the workspace's `merge.admin` level lets through with `--admin`, by `<repo>#<pr>`.
    pub admin: std::collections::BTreeSet<String>,
    /// The `--admin` merges the guard let through and recorded, by `<repo>#<pr>`: `record_admin_merge`'s writes.
    pub recorded: std::cell::RefCell<Vec<String>>,
    /// The pushes the workspace's `guard.push` ladder lets through, by `<repo>@<branch>`.
    pub push: std::collections::BTreeSet<String>,
    /// The pushes the guard let through and recorded, by `<repo>@<branch>`: `record_protected_push`'s writes.
    pub pushed: std::cell::RefCell<Vec<String>>,
    /// The heads overlordd refuses to merge as mass deletions, by `<repo>#<pr>@<head>` (`-` for no pinned head).
    pub emptied: std::collections::BTreeSet<String>,
    /// The owners whose squash subjects must be Conventional Commits (`conventional` in a spec); `None` while the
    /// setting is unset (`conventional_unset`).
    pub conventional_owners: Option<Vec<String>>,
    /// The session the probe answers for: `ann()`'s.
    pub caller: String,
    /// The session's own environment.
    pub env: BTreeMap<String, String>,
    /// Symbolic links, by the link's path: `physical_path` replaces the longest one prefixing a path by its target.
    pub links: BTreeMap<String, String>,
    /// What git finds at a directory, by its path (`bare`, `clone` or `worktree` in a spec); an absent one is none.
    pub forms: BTreeMap<String, RepoForm>,
    /// The physical paths the repositories overlord knows have as remotes.
    pub known_remotes: Vec<String>,
    pub repo_root: fn(&str) -> Option<String>,
    pub state_dir: String,
}

impl Default for World {
    fn default() -> World {
        World {
            branch: BTreeMap::new(),
            defaults: BTreeMap::new(),
            config: BTreeMap::new(),
            git_aliases: BTreeMap::new(),
            gh_aliases: BTreeMap::new(),
            files: BTreeMap::new(),
            rc: None,
            owners: BTreeMap::new(),
            calls: BTreeMap::new(),
            admin: std::collections::BTreeSet::new(),
            recorded: std::cell::RefCell::new(Vec::new()),
            push: std::collections::BTreeSet::new(),
            pushed: std::cell::RefCell::new(Vec::new()),
            emptied: std::collections::BTreeSet::new(),
            conventional_owners: Some(Vec::new()),
            caller: "Ann".to_owned(),
            env: BTreeMap::new(),
            links: BTreeMap::new(),
            forms: BTreeMap::new(),
            known_remotes: Vec::new(),
            repo_root: |_| None,
            state_dir: STATE.to_owned(),
        }
    }
}

impl fmt::Debug for World {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("World")
            .field("branch", &self.branch)
            .field("defaults", &self.defaults)
            .field("config", &self.config)
            .field("git_aliases", &self.git_aliases)
            .field("gh_aliases", &self.gh_aliases)
            .field("files", &self.files)
            .field("rc", &self.rc)
            .field("owners", &self.owners)
            .field("calls", &self.calls)
            .field("conventional_owners", &self.conventional_owners)
            .field("caller", &self.caller)
            .field("env", &self.env)
            .field("links", &self.links)
            .field("forms", &self.forms)
            .field("known_remotes", &self.known_remotes)
            .field("state_dir", &self.state_dir)
            .finish_non_exhaustive()
    }
}

/// A map of owned strings from literal pairs.
pub fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

impl World {
    /// The default world with `spec`'s facts set.
    pub fn with(spec: &[(&str, &str, &str)]) -> World {
        let mut w = World::default();
        for (field, key, value) in spec {
            let (key, value) = ((*key).to_owned(), (*value).to_owned());
            match *field {
                "branch" => {
                    w.branch.insert(key, Some(value));
                }
                "defaults" => {
                    w.defaults.insert(key, value);
                }
                "config" => {
                    w.config.insert(key, value);
                }
                "git_aliases" => {
                    w.git_aliases.insert(key, value);
                }
                "gh_aliases" => {
                    w.gh_aliases.insert(key, value);
                }
                "files" => {
                    w.files.insert(key, value);
                }
                "owners" => {
                    w.owners.insert(key, value);
                }
                "calls" => {
                    w.calls.insert(key, value);
                }
                "admin" => {
                    w.admin.insert(key.clone());
                }
                "emptied" => {
                    w.emptied.insert(key.clone());
                }
                "push" => {
                    w.push.insert(key.clone());
                }
                "conventional" => {
                    w.conventional_owners.get_or_insert_with(Vec::new).push(key);
                }
                "conventional_unset" => {
                    w.conventional_owners = None;
                }
                "env" => {
                    w.env.insert(key, value);
                }
                "links" => {
                    w.links.insert(key, value);
                }
                "forms" => {
                    let form = match value.as_str() {
                        "bare" => RepoForm::Bare,
                        "clone" => RepoForm::Clone,
                        "worktree" => RepoForm::Worktree,
                        other => panic!("no repository form {other}"),
                    };
                    w.forms.insert(key, form);
                }
                "known_remotes" => {
                    w.known_remotes.push(key);
                }
                other => panic!("no World field {other}"),
            }
        }
        w
    }
}

impl Probe for World {
    fn branch(&self, dir: &str) -> Result<Option<String>, ProbeError> {
        Ok(match self.branch.get(dir) {
            Some(branch) => branch.clone(),
            None => Some("feat".to_owned()),
        })
    }

    fn default_branch(&self, _dir: &str, remote: &str) -> Result<Option<String>, ProbeError> {
        Ok(self.defaults.get(remote).cloned())
    }

    fn config(&self, _dir: &str, key: &str) -> Result<Option<String>, ProbeError> {
        Ok(self.config.get(key).cloned())
    }

    /// The `config` entries named `url.<base>.insteadof` or `url.<base>.pushinsteadof`.
    fn url_rewrites(&self, _dir: &str) -> Result<Vec<String>, ProbeError> {
        Ok(self
            .config
            .iter()
            .filter(|(key, _)| {
                key.starts_with("url.")
                    && (key.ends_with(".insteadof") || key.ends_with(".pushinsteadof"))
            })
            .map(|(_, value)| value.clone())
            .collect())
    }

    fn git_aliases(&self, _dir: &str) -> Result<BTreeMap<String, String>, ProbeError> {
        Ok(self.git_aliases.clone())
    }

    fn gh_aliases(&self) -> Result<BTreeMap<String, String>, ProbeError> {
        Ok(self.gh_aliases.clone())
    }

    fn shell_defs(&self) -> Result<Defs, ProbeError> {
        Ok(match &self.rc {
            None => Defs::empty(),
            Some(rc) => collect_defs(rc),
        })
    }

    fn read_file(&self, path: &str) -> Result<Option<String>, ProbeError> {
        Ok(self.files.get(path).cloned())
    }

    fn env(&self, name: &str) -> Result<Option<String>, ProbeError> {
        Ok(self.env.get(name).cloned())
    }

    fn owner(&self, row: &RowRef) -> Result<Option<String>, ProbeError> {
        if let Some(slot) = row.slot {
            return Ok(self.owners.get(&format!("slot:{slot}")).cloned());
        }
        let key = match (&row.slug, &row.id) {
            (Some(slug), _) => slug.clone(),
            (None, Some(id)) => id.clone(),
            (None, None) => {
                let pr = match row.pr {
                    Some(pr) => pr.to_string(),
                    None => "undefined".to_owned(),
                };
                format!("{}#{pr}", row.repo.as_deref().unwrap_or("undefined"))
            }
        };
        Ok(self.owners.get(&key).cloned())
    }

    fn holds_call(&self, repo: &str, pr: i64) -> Result<bool, ProbeError> {
        Ok(self.calls.get(&format!("{repo}#{pr}")) == Some(&self.caller))
    }

    /// The pull requests the workspace's ladder lets through with `--admin`, by `<repo>#<pr>`: the level's answer for a
    /// pull request, as `guard facts` reads it; an absent one is refused.
    fn admin_merge(&self, repo: &str, pr: Option<i64>) -> Result<bool, ProbeError> {
        Ok(pr.is_some_and(|pr| self.admin.contains(&format!("{repo}#{pr}"))))
    }

    /// The merges `record_admin_merge` recorded, so a test reads what the guard let through.
    fn record_admin_merge(&self, repo: &str, pr: i64) -> Result<(), ProbeError> {
        self.recorded.borrow_mut().push(format!("{repo}#{pr}"));
        Ok(())
    }

    /// overlordd's refusal of a mass deletion: the heads `emptied` names.
    fn merge_head_refusal(
        &self,
        repo: &str,
        pr: i64,
        head: Option<&str>,
    ) -> Result<Option<String>, ProbeError> {
        let key = format!("{repo}#{pr}@{}", head.unwrap_or("-"));
        Ok(self
            .emptied
            .contains(&key)
            .then(|| format!("{key} deletes the repository")))
    }

    fn protected_push(&self, repo: &str, branch: &str) -> Result<bool, ProbeError> {
        Ok(self.push.contains(&format!("{repo}@{branch}")))
    }

    fn record_protected_push(&self, repo: &str, branch: &str) -> Result<(), ProbeError> {
        self.pushed.borrow_mut().push(format!("{repo}@{branch}"));
        Ok(())
    }

    fn conventional_owners(&self) -> Result<Option<Vec<String>>, ProbeError> {
        Ok(self.conventional_owners.clone())
    }

    fn repo_root(&self, path: &str) -> Result<Option<String>, ProbeError> {
        Ok((self.repo_root)(path))
    }

    fn state_dir(&self) -> Result<String, ProbeError> {
        Ok(self.state_dir.clone())
    }

    fn physical_path(&self, path: &str) -> Result<String, ProbeError> {
        let link = self
            .links
            .iter()
            .filter(|(link, _)| {
                path == link.as_str()
                    || path
                        .strip_prefix(link.as_str())
                        .is_some_and(|rest| rest.starts_with('/'))
            })
            .max_by_key(|(link, _)| link.len());
        Ok(match link {
            Some((link, target)) => format!("{target}{}", &path[link.len()..]),
            None => path.to_owned(),
        })
    }

    fn repo_form(&self, dir: &str) -> Result<RepoForm, ProbeError> {
        Ok(self.forms.get(dir).copied().unwrap_or(RepoForm::None))
    }

    fn known_remote_paths(&self) -> Result<Vec<String>, ProbeError> {
        Ok(self.known_remotes.clone())
    }
}

/// A probe that answers as `inner`, except that the reads named in `fails` (`branch`, `repo_root`, `shell_defs`, …:
/// the `Probe` method names) return `Err(ProbeError("probe down"))`, where TS's probe threw.
pub struct Broken<'a> {
    pub inner: &'a dyn Probe,
    pub fails: &'static [&'static str],
}

impl fmt::Debug for Broken<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Broken")
            .field("fails", &self.fails)
            .finish_non_exhaustive()
    }
}

impl Broken<'_> {
    fn read(&self, method: &str) -> Result<(), ProbeError> {
        if self.fails.contains(&method) {
            Err(ProbeError("probe down".into()))
        } else {
            Ok(())
        }
    }
}

impl Probe for Broken<'_> {
    fn branch(&self, dir: &str) -> Result<Option<String>, ProbeError> {
        self.read("branch")?;
        self.inner.branch(dir)
    }

    fn default_branch(&self, dir: &str, remote: &str) -> Result<Option<String>, ProbeError> {
        self.read("default_branch")?;
        self.inner.default_branch(dir, remote)
    }

    fn config(&self, dir: &str, key: &str) -> Result<Option<String>, ProbeError> {
        self.read("config")?;
        self.inner.config(dir, key)
    }

    fn url_rewrites(&self, dir: &str) -> Result<Vec<String>, ProbeError> {
        self.read("url_rewrites")?;
        self.inner.url_rewrites(dir)
    }

    fn git_aliases(&self, dir: &str) -> Result<BTreeMap<String, String>, ProbeError> {
        self.read("git_aliases")?;
        self.inner.git_aliases(dir)
    }

    fn gh_aliases(&self) -> Result<BTreeMap<String, String>, ProbeError> {
        self.read("gh_aliases")?;
        self.inner.gh_aliases()
    }

    fn shell_defs(&self) -> Result<Defs, ProbeError> {
        self.read("shell_defs")?;
        self.inner.shell_defs()
    }

    fn read_file(&self, path: &str) -> Result<Option<String>, ProbeError> {
        self.read("read_file")?;
        self.inner.read_file(path)
    }

    fn env(&self, name: &str) -> Result<Option<String>, ProbeError> {
        self.read("env")?;
        self.inner.env(name)
    }

    fn owner(&self, row: &RowRef) -> Result<Option<String>, ProbeError> {
        self.read("owner")?;
        self.inner.owner(row)
    }

    fn holds_call(&self, repo: &str, pr: i64) -> Result<bool, ProbeError> {
        self.read("holds_call")?;
        self.inner.holds_call(repo, pr)
    }

    fn admin_merge(&self, repo: &str, pr: Option<i64>) -> Result<bool, ProbeError> {
        self.read("admin_merge")?;
        self.inner.admin_merge(repo, pr)
    }

    fn record_admin_merge(&self, repo: &str, pr: i64) -> Result<(), ProbeError> {
        self.read("record_admin_merge")?;
        self.inner.record_admin_merge(repo, pr)
    }

    fn conventional_owners(&self) -> Result<Option<Vec<String>>, ProbeError> {
        self.read("conventional_owners")?;
        self.inner.conventional_owners()
    }

    fn repo_root(&self, path: &str) -> Result<Option<String>, ProbeError> {
        self.read("repo_root")?;
        self.inner.repo_root(path)
    }

    fn state_dir(&self) -> Result<String, ProbeError> {
        self.read("state_dir")?;
        self.inner.state_dir()
    }

    fn physical_path(&self, path: &str) -> Result<String, ProbeError> {
        self.read("physical_path")?;
        self.inner.physical_path(path)
    }

    fn repo_form(&self, dir: &str) -> Result<RepoForm, ProbeError> {
        self.read("repo_form")?;
        self.inner.repo_form(dir)
    }

    fn known_remote_paths(&self) -> Result<Vec<String>, ProbeError> {
        self.read("known_remote_paths")?;
        self.inner.known_remote_paths()
    }
}

/// A worker session.
pub fn ann() -> Who<'static> {
    Who::new(Some("Ann"), Some(Standing::new(Some("worker"), false)))
}

/// The main session.
pub fn main_session() -> Who<'static> {
    Who::new(Some("Lead"), Some(Standing::new(Some("lead"), true)))
}

/// The rule `command` is refused with at `CWD`, on a fresh session, or `None`.
pub fn check(command: &str, world: &World, who: &Who<'_>) -> Option<&'static str> {
    check_in(command, world, who, &mut Defs::empty())
}

/// The rule `command` is refused with at `CWD`, in `session` (which a passing call updates), or `None`.
pub fn check_in(
    command: &str,
    world: &World,
    who: &Who<'_>,
    session: &mut Defs,
) -> Option<&'static str> {
    check_bash(command, CWD, world, session, who, None)
        .unwrap_or_else(|e| panic!("{command}: the probe failed: {e:?}"))
        .map(|hit| hit.rule.as_str())
}
