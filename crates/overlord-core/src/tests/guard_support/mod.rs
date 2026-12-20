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
    Defs, FileKind, ForcePush, Forced, Probe, ProbeError, ProtectedPush, RepoForm, RowRef, Rule,
    ScanHit, ScanKind, Standing, Who, check_bash, collect_defs,
};

/// The directory every command runs in.
pub const CWD: &str = "/w";

/// overlord's state directory on this test host.
pub const STATE: &str = "/home/ann/.local/state/overlord";

/// A world's facts as a table row can hold them: `(field, key, value)`, field one of `branch`, `defaults`, `config`,
/// `git_aliases`, `gh_aliases`, `files`, `owners`, `push`, `env`, `links`, `forms`, `known_remotes` (see
/// `World::with`).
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
    /// The pushes the workspace's `guard.push` ladder lets through, by `<repo>@<branch>`.
    pub push: std::collections::BTreeSet<String>,
    /// What a force push may do, by `<repo>@<branch>` (`force` field, value `pinned-lease` or `any`); absent: refused.
    pub force: BTreeMap<String, ForcePush>,
    /// The branches a land asked the orchestrator to renumber and push, by `<repo>@<branch>`.
    pub renumber: std::collections::BTreeSet<String>,
    /// The pushes the guard let through and recorded, by `<repo>@<branch>`, a force push followed by ` force` (no
    /// lease) or ` lease:<sha>`: `record_protected_push`'s writes.
    pub pushed: std::cell::RefCell<Vec<String>>,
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
    /// What overlordd's secret scan answers for every commit and push.
    pub scan_hits: Vec<ScanHit>,
    /// The scans asked, as `<kind> <cwd>`.
    pub scanned: std::cell::RefCell<Vec<String>>,
    /// Paths with nothing at them (`file_kind` `Missing`); a path in no table is a binary.
    pub missing: std::collections::BTreeSet<String>,
    /// Text files past the probe's cap (`file_kind` `Large`).
    pub large: std::collections::BTreeSet<String>,
    /// Where `PATH` finds a program, by its name.
    pub programs: BTreeMap<String, String>,
    /// GitHub's protected branches of a repository, by `owner/name`, one per line.
    pub protected: BTreeMap<String, String>,
    /// The rules switched off: `rule_applies` answers false for them.
    pub off: std::cell::RefCell<std::collections::BTreeSet<Rule>>,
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
            push: std::collections::BTreeSet::new(),
            force: BTreeMap::new(),
            renumber: std::collections::BTreeSet::new(),
            pushed: std::cell::RefCell::new(Vec::new()),
            env: BTreeMap::new(),
            links: BTreeMap::new(),
            forms: BTreeMap::new(),
            known_remotes: Vec::new(),
            repo_root: |_| None,
            state_dir: STATE.to_owned(),
            scan_hits: Vec::new(),
            scanned: std::cell::RefCell::new(Vec::new()),
            missing: std::collections::BTreeSet::new(),
            large: std::collections::BTreeSet::new(),
            programs: BTreeMap::new(),
            protected: BTreeMap::new(),
            off: std::cell::RefCell::new(std::collections::BTreeSet::new()),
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
                "push" => {
                    w.push.insert(key.clone());
                }
                "renumber" => {
                    w.renumber.insert(key.clone());
                }
                "force" => {
                    let may = match value.as_str() {
                        "pinned-lease" => ForcePush::PinnedLease,
                        "any" => ForcePush::Any,
                        other => panic!("force: `{other}` is no ForcePush (pinned-lease, any)"),
                    };
                    w.force.insert(key, may);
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
                "missing" => {
                    w.missing.insert(key);
                }
                "large" => {
                    w.large.insert(key);
                }
                "programs" => {
                    w.programs.insert(key, value);
                }
                "protected" => {
                    w.protected.insert(key, value);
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

    /// The last line of the `config` entry: a multi-valued key holds its values one per line, as `config_all` reads it.
    fn config(&self, _dir: &str, key: &str) -> Result<Option<String>, ProbeError> {
        Ok(self
            .config
            .get(key)
            .and_then(|values| values.lines().last())
            .map(str::to_owned))
    }

    fn config_all(&self, _dir: &str, key: &str) -> Result<Vec<String>, ProbeError> {
        Ok(self
            .config
            .get(key)
            .map_or_default(|values| values.lines().map(str::to_owned).collect()))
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

    fn file_kind(&self, path: &str) -> Result<FileKind, ProbeError> {
        Ok(if let Some(text) = self.files.get(path) {
            FileKind::Text(text.clone())
        } else if self.missing.contains(path) {
            FileKind::Missing
        } else if self.large.contains(path) {
            FileKind::Large
        } else {
            FileKind::Binary
        })
    }

    fn program_path(&self, name: &str) -> Result<Option<String>, ProbeError> {
        Ok(self.programs.get(name).cloned())
    }

    fn protected_branches(&self, _dir: &str, repo: &str) -> Result<Vec<String>, ProbeError> {
        Ok(self
            .protected
            .get(repo)
            .map_or_else(Vec::new, |lines| lines.lines().map(str::to_owned).collect()))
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

    fn protected_push(&self, repo: &str, branch: &str) -> Result<bool, ProbeError> {
        Ok(self.push.contains(&format!("{repo}@{branch}")))
    }

    fn force_push(&self, repo: &str, branch: &str) -> Result<ForcePush, ProbeError> {
        Ok(self
            .force
            .get(&format!("{repo}@{branch}"))
            .copied()
            .unwrap_or_default())
    }

    fn record_protected_push(&self, push: &ProtectedPush) -> Result<(), ProbeError> {
        let how = match &push.forced {
            None => String::new(),
            Some(Forced::Unpinned) => " force".to_owned(),
            Some(Forced::Lease(sha)) => format!(" lease:{sha}"),
        };
        self.pushed
            .borrow_mut()
            .push(format!("{}@{}{how}", push.repo, push.branch));
        Ok(())
    }

    fn renumber_push(&self, repo: &str, branch: &str) -> Result<bool, ProbeError> {
        Ok(self.renumber.contains(&format!("{repo}@{branch}")))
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

    fn rule_applies(&self, rule: Rule) -> bool {
        !self.off.borrow().contains(&rule)
    }

    fn vault_scan(&self, cwd: &str, kind: ScanKind) -> Result<Vec<ScanHit>, ProbeError> {
        self.scanned
            .borrow_mut()
            .push(format!("{} {cwd}", kind.as_str()));
        Ok(self.scan_hits.clone())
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

    fn config_all(&self, dir: &str, key: &str) -> Result<Vec<String>, ProbeError> {
        self.read("config")?;
        self.inner.config_all(dir, key)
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

    fn file_kind(&self, path: &str) -> Result<FileKind, ProbeError> {
        self.read("read_file")?;
        self.inner.file_kind(path)
    }

    fn program_path(&self, name: &str) -> Result<Option<String>, ProbeError> {
        self.read("program_path")?;
        self.inner.program_path(name)
    }

    fn protected_branches(&self, dir: &str, repo: &str) -> Result<Vec<String>, ProbeError> {
        self.read("protected_branches")?;
        self.inner.protected_branches(dir, repo)
    }

    fn env(&self, name: &str) -> Result<Option<String>, ProbeError> {
        self.read("env")?;
        self.inner.env(name)
    }

    fn owner(&self, row: &RowRef) -> Result<Option<String>, ProbeError> {
        self.read("owner")?;
        self.inner.owner(row)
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

    fn rule_applies(&self, rule: Rule) -> bool {
        self.inner.rule_applies(rule)
    }

    fn vault_scan(&self, cwd: &str, kind: ScanKind) -> Result<Vec<ScanHit>, ProbeError> {
        self.read("vault_scan")?;
        self.inner.vault_scan(cwd, kind)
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
