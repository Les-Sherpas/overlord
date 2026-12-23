//! The host as the checker
//! reads it. git and gh through their own CLIs, files capped, merge slots from overlordd. Nothing
//! about git or gh is cached: a session switches branches and defines aliases between two calls. The rc snapshot is
//! kept in the session state, until one of the rc files changes, as the agent's own bash tool keeps it.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use super::check::RcSnapshot;
use super::session::{role_of, state_dir};
use super::{DEFS_MARKER, PROBE_TIMEOUT, RC_FILES, RC_TIMEOUT};
use overlord_core::Env;
use overlord_core::clock::to_ms;
use overlord_core::exec::{Call, Exec, Ran};
use overlord_core::guard::{
    Defs, FileKind, ForcePush, Forced, Probe, ProbeError, ProtectedPush, RepoForm, RowRef, Rule,
    ScanHit, ScanKind, Standing, collect_defs,
};
use overlord_core::physical_path::physical_path;
use overlord_core::state::StateDir;
use serde_json::{Value, json};

use crate::cli::is_success;
use crate::cli::tools::{tool_for, tool_name};

/// The largest file the checker reads.
const FILE_MAX: u64 = 64 * 1024;

/// How long overlordd's secret scan may take: it reads the change of a whole commit or push.
const SCAN_TIMEOUT: Duration = Duration::from_secs(15);

/// Runs a probe's child with the session's environment (`Exec`'s base), stdin closed, within `timeout`: its stdout when
/// it exits 0, `None` when it answers no (a key not set, a detached HEAD). A run the timeout stopped answered nothing,
/// which is an error, never "absent".
fn run_within(
    exec: &dyn Exec,
    argv: &[&str],
    timeout: Duration,
) -> Result<Option<String>, ProbeError> {
    let ran = exec.run(&Call::new(argv.iter().copied()).timeout(timeout));
    if ran.timed_out {
        return Err(ProbeError(format!(
            "`{}` timed out after {}s",
            argv.join(" "),
            timeout.as_secs()
        )));
    }
    Ok((ran.code == 0).then_some(ran.out))
}

/// [`run_within`] the host probes' own bound.
fn run(exec: &dyn Exec, argv: &[&str]) -> Result<Option<String>, ProbeError> {
    run_within(exec, argv, PROBE_TIMEOUT)
}

/// `git -C dir <args>`, trimmed; `None` when empty or failing.
fn git(exec: &dyn Exec, dir: &str, rest: &[&str]) -> Result<Option<String>, ProbeError> {
    let mut argv = vec!["git", "-C", dir];
    argv.extend_from_slice(rest);
    Ok(run(exec, &argv)?
        .map(|out| out.trim().to_owned())
        .filter(|s| !s.is_empty()))
}

/// The git aliases of `dir`: `alias.<name>` config lines, the name without its prefix.
pub fn git_aliases(exec: &dyn Exec, dir: &str) -> Result<BTreeMap<String, String>, ProbeError> {
    let mut out = BTreeMap::new();
    let text = run(
        exec,
        &["git", "-C", dir, "config", "--get-regexp", "^alias\\."],
    )?;
    for line in lines(text.as_deref()) {
        if let Some((head, value)) = line.split_once(' ')
            && !head.is_empty()
        {
            let name = head.strip_prefix("alias.").unwrap_or(head);
            out.insert(name.to_owned(), value.to_owned());
        }
    }
    Ok(out)
}

/// The non-blank lines of a command's output.
fn lines(text: Option<&str>) -> impl Iterator<Item = &str> {
    text.unwrap_or("")
        .split('\n')
        .filter(|l| !l.trim().is_empty())
}

/// A file's text, capped and text-only: `None` when it is not a regular file of at most 64 KiB, holds a NUL, or
/// cannot be read.
pub fn read_file(path: &str) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > FILE_MAX {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.contains(&0) {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// What is at `path` for the guard ([`FileKind`]): nothing, a text of at most [`FILE_MAX`], a text past it, or a file
/// holding a NUL or that cannot be opened (a binary).
pub fn file_kind(path: &str) -> FileKind {
    use std::io::Read as _;
    let Ok(meta) = std::fs::metadata(path) else {
        return if Path::new(path).symlink_metadata().is_ok() {
            FileKind::Binary
        } else {
            FileKind::Missing
        };
    };
    if !meta.is_file() {
        return FileKind::Binary;
    }
    let mut bytes = Vec::new();
    let read =
        std::fs::File::open(path).and_then(|file| file.take(FILE_MAX + 1).read_to_end(&mut bytes));
    if read.is_err() || bytes.contains(&0) {
        return FileKind::Binary;
    }
    if meta.len() > FILE_MAX {
        return FileKind::Large;
    }
    FileKind::Text(String::from_utf8_lossy(&bytes).into_owned())
}

/// The first `PATH` directory (of `path_var`) that holds an executable file `name`.
fn find_program(path_var: &str, name: &str) -> Option<String> {
    use std::os::unix::fs::PermissionsExt as _;
    path_var
        .split(':')
        .filter(|dir| !dir.is_empty())
        .map(|dir| Path::new(dir).join(name))
        .find(|candidate| {
            std::fs::metadata(candidate)
                .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        })
        .map(|found| found.to_string_lossy().into_owned())
}

/// The deepest directory at or above `path` that exists: where git must be asked about a file not written yet
/// (git refuses a missing `-C` directory).
fn nearest_directory(path: &str) -> PathBuf {
    let mut dir = PathBuf::from(path);
    loop {
        if dir.is_dir() {
            return dir;
        }
        match dir.parent() {
            Some(up) if up.as_os_str().is_empty() => return PathBuf::from("."),
            Some(up) => dir = up.to_path_buf(),
            None => return dir,
        }
    }
}

/// The work tree at the nearest existing directory of `path`, from `git rev-parse --show-toplevel`: `None` when git
/// answers that this is not a repository; an error for any other refusal, the main session policy reads as a
/// checkout. `LC_ALL=C`: the refusal is matched by its text.
fn git_toplevel(exec: &dyn Exec, path: &str) -> Result<Option<String>, ProbeError> {
    let dir = nearest_directory(path).to_string_lossy().into_owned();
    let ran: Ran = exec.run(
        &Call::new(["git", "-C", dir.as_str(), "rev-parse", "--show-toplevel"])
            .env_add("LC_ALL", "C")
            .timeout(PROBE_TIMEOUT),
    );
    if ran.code == 0 {
        let top = ran.out.trim();
        return Ok((!top.is_empty()).then(|| top.to_owned()));
    }
    if ran.err.contains("not a git repository") {
        return Ok(None);
    }
    let code = if ran.timed_out {
        "null".to_owned()
    } else {
        ran.code.to_string()
    };
    Err(ProbeError(format!(
        "git rev-parse in {dir} failed ({code}): {}",
        ran.err.trim()
    )))
}

/// What git finds at the directory `dir`, or the repository it is a subdirectory of: `rev-parse` answers whether it is
/// bare, its git directory and the common one (they differ in a linked worktree). A path that is no directory, or in no
/// repository, is `None`.
pub fn repo_form(exec: &dyn Exec, dir: &str) -> Result<RepoForm, ProbeError> {
    if !Path::new(dir).is_dir() {
        return Ok(RepoForm::None);
    }
    let Some(out) = git(
        exec,
        dir,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--is-bare-repository",
            "--git-dir",
            "--git-common-dir",
        ],
    )?
    else {
        return Ok(RepoForm::None);
    };
    let mut lines = out.lines();
    Ok(match (lines.next(), lines.next(), lines.next()) {
        (Some("true"), _, _) => RepoForm::Bare,
        (Some("false"), Some(git_dir), Some(common)) if git_dir == common => RepoForm::Clone,
        (Some("false"), Some(_), Some(_)) => RepoForm::Worktree,
        _ => {
            return Err(ProbeError(format!(
                "git rev-parse in {dir} answered {out:?}, not bare/git-dir/common-dir"
            )));
        }
    })
}

/// The physical paths of the local directories the git config of `repo` has as remote URLs (`remote.<name>.url`,
/// `pushurl`): a URL spelled as a path or `file://`, a relative one read from `repo`. A directory that is no
/// repository, or no longer exists, has none.
fn local_remotes_of(exec: &dyn Exec, repo: &str) -> Result<Vec<String>, ProbeError> {
    let text = run(
        exec,
        &[
            "git",
            "-C",
            repo,
            "config",
            "--get-regexp",
            r"^remote\..*\.(push)?url$",
        ],
    )?;
    Ok(lines(text.as_deref())
        .filter_map(|line| line.split_once(' ').map(|(_, url)| url.trim()))
        .filter(|url| !url.contains("://") || url.starts_with("file://"))
        .map(|url| url.strip_prefix("file://").unwrap_or(url))
        .filter(|path| path.starts_with('/') || path.starts_with('.'))
        .map(|path| {
            physical_path(&Path::new(repo).join(path))
                .to_string_lossy()
                .into_owned()
        })
        .collect())
}

/// The modification time of a rc file, in milliseconds, or `-` when it is absent.
fn rc_stamp(home: &Path) -> String {
    RC_FILES
        .iter()
        .map(|f| {
            std::fs::metadata(home.join(f))
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or_else(|| "-".to_owned(), |d| format!("{}", to_ms(d.as_secs_f64())))
        })
        .collect::<Vec<_>>()
        .join(":")
}

/// The host probe of one session: its environment, its child processes, its workspace key and its rc snapshot cell.
#[derive(Debug)]
pub struct HostProbe<'a> {
    env: &'a Env,
    exec: &'a dyn Exec,
    key: Option<&'a str>,
    rc: &'a RefCell<Option<RcSnapshot>>,
    /// Why the last secret scan could not run, until [`HostProbe::take_scan_warning`] reads it.
    scan_warning: RefCell<Option<String>>,
    /// The rules this check lets past by a `once` pass ([`HostProbe::pass_once`]).
    passed_once: RefCell<BTreeSet<Rule>>,
}

impl<'a> HostProbe<'a> {
    pub fn new(
        env: &'a Env,
        exec: &'a dyn Exec,
        key: Option<&'a str>,
        rc: &'a RefCell<Option<RcSnapshot>>,
    ) -> HostProbe<'a> {
        HostProbe {
            env,
            exec,
            key,
            rc,
            scan_warning: RefCell::new(None),
            passed_once: RefCell::new(BTreeSet::new()),
        }
    }

    /// The session's `once` passes, as overlordd answers ([`super::rule_grants`]); none when it cannot be reached.
    pub fn once_passes(&self) -> Vec<super::rule_grants::OncePass> {
        self.key
            .and_then(|key| super::facts::fetch(self.env, key, None))
            .map_or_else(Vec::new, |facts| facts.once_passes)
    }

    /// Skip `rule` for the rest of this check: a `once` pass lets the refused call past it.
    pub fn pass_once(&self, rule: Rule) {
        self.passed_once.borrow_mut().insert(rule);
    }

    /// Why a secret scan of this check could not run (overlordd unreachable, or it answered no hits), once.
    pub fn take_scan_warning(&self) -> Option<String> {
        self.scan_warning.borrow_mut().take()
    }

    /// `POST /api/vault/scan`: the hits of the change `kind` names at `cwd`, or why overlordd gave none.
    fn scan(&self, cwd: &str, kind: ScanKind) -> Result<Vec<ScanHit>, String> {
        let body = json!({"cwd": cwd, "kind": kind.as_str()});
        let (status, answer) = crate::client::api_request(
            self.env,
            "POST",
            "/api/vault/scan",
            Some(&body),
            SCAN_TIMEOUT,
        )
        .map_err(|e| e.to_string())?;
        if !is_success(status) {
            let error = answer
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("no reason given");
            return Err(format!("overlordd answered {status}: {error}"));
        }
        let hits = answer
            .get("hits")
            .and_then(Value::as_array)
            .ok_or("overlordd's answer holds no `hits`")?;
        hits.iter()
            .map(|hit| {
                Some(ScanHit {
                    file: hit.get("file")?.as_str()?.to_owned(),
                    line: hit.get("line")?.as_u64()?,
                    what: hit.get("what")?.as_str()?.to_owned(),
                })
            })
            .collect::<Option<Vec<ScanHit>>>()
            .ok_or_else(|| "overlordd's answer holds a hit this guard cannot read".to_owned())
    }

    fn home(&self) -> PathBuf {
        self.env.home()
    }

    /// The merge slot's owner, as overlordd answers ([`super::facts`]): by slot number or PR the slot's own session,
    /// by slug or id the work ticket's session. `None` when no slot matches or overlordd cannot be reached.
    fn row_owner(&self, key: &str, row: &RowRef) -> Option<String> {
        super::facts::fetch(self.env, key, Some(row)).and_then(|facts| facts.row_owner)
    }

    /// Whether a plain `git push` to `branch` of `repo` may run for this session, as overlordd answers `guard facts` for
    /// that branch: false when overlordd cannot be reached, the refusal the default level gives.
    fn fetch_push_permission(&self, key: &str, repo: &str, branch: &str) -> bool {
        let row = RowRef {
            repo: Some(repo.to_owned()),
            branch: Some(branch.to_owned()),
            ..RowRef::default()
        };
        super::facts::fetch(self.env, key, Some(&row)).is_some_and(|facts| facts.protected_push)
    }

    /// What a force push to `branch` of `repo` may do for this session, as overlordd answers `guard facts` for that
    /// branch: refused when overlordd cannot be reached, as the default `guard.push-force` is.
    fn fetch_force_permission(&self, key: &str, repo: &str, branch: &str) -> ForcePush {
        let row = RowRef {
            repo: Some(repo.to_owned()),
            branch: Some(branch.to_owned()),
            ..RowRef::default()
        };
        super::facts::fetch(self.env, key, Some(&row)).map_or(ForcePush::Refused, |f| f.force_push)
    }

    /// Whether the orchestrator may push to `branch` of `repo` for a renumber, as overlordd answers `guard facts` for
    /// that branch: false when overlordd cannot be reached.
    fn fetch_renumber_permission(&self, key: &str, repo: &str, branch: &str) -> bool {
        let row = RowRef {
            repo: Some(repo.to_owned()),
            branch: Some(branch.to_owned()),
            ..RowRef::default()
        };
        super::facts::fetch(self.env, key, Some(&row)).is_some_and(|facts| facts.renumber_push)
    }

    /// Record a push to a protected branch this check let through, through overlordd (`overlord guard push-record`),
    /// which holds the db and the caller's proven identity. A refusal leaves the push allowed: it was authorised already.
    fn send_push_record(&self, key: &str, push: &ProtectedPush) {
        let mut argv = vec![
            "guard".to_owned(),
            "push-record".to_owned(),
            "--project".to_owned(),
            key.to_owned(),
            "--repo".to_owned(),
            push.repo.clone(),
            "--branch".to_owned(),
            push.branch.clone(),
        ];
        match &push.forced {
            None => {}
            Some(Forced::Unpinned) => argv.push("--force=unpinned".to_owned()),
            Some(Forced::Lease(sha)) => argv.push(format!("--force=lease:{sha}")),
        }
        let _ = crate::client::run_remote(self.env, &argv, PROBE_TIMEOUT);
    }
}

impl Probe for HostProbe<'_> {
    fn branch(&self, dir: &str) -> Result<Option<String>, ProbeError> {
        git(self.exec, dir, &["symbolic-ref", "--short", "-q", "HEAD"])
    }

    fn default_branch(&self, dir: &str, remote: &str) -> Result<Option<String>, ProbeError> {
        let reference = format!("refs/remotes/{remote}/HEAD");
        let found = git(
            self.exec,
            dir,
            &["symbolic-ref", "--short", "-q", &reference],
        )?;
        Ok(found.map(|r| {
            r.split_once('/')
                .map_or(r.clone(), |(_, rest)| rest.to_owned())
        }))
    }

    fn config(&self, dir: &str, key: &str) -> Result<Option<String>, ProbeError> {
        git(self.exec, dir, &["config", "--get", key])
    }

    fn config_all(&self, dir: &str, key: &str) -> Result<Vec<String>, ProbeError> {
        // `-z`: each value ends in `\0`, whatever it holds; a key set with no `=` (boolean true) prints an empty one.
        let text = run(
            self.exec,
            &["git", "-C", dir, "config", "-z", "--get-all", key],
        )?;
        Ok(text
            .as_deref()
            .unwrap_or("")
            .split_terminator('\0')
            .map(str::to_owned)
            .collect())
    }

    fn url_rewrites(&self, dir: &str) -> Result<Vec<String>, ProbeError> {
        // `-z`: a record is `key\nvalue\0`, whatever a base URL holds; a key without a value has no `\n`.
        let text = run(
            self.exec,
            &[
                "git",
                "-C",
                dir,
                "config",
                "-z",
                "--get-regexp",
                r"^url\..*\.(push)?insteadof$",
            ],
        )?;
        Ok(text
            .as_deref()
            .unwrap_or("")
            .split('\0')
            .filter(|record| !record.is_empty())
            .map(|record| {
                record
                    .split_once('\n')
                    .map_or("", |(_, value)| value)
                    .to_owned()
            })
            .collect())
    }

    fn git_aliases(&self, dir: &str) -> Result<BTreeMap<String, String>, ProbeError> {
        git_aliases(self.exec, dir)
    }

    fn gh_aliases(&self) -> Result<BTreeMap<String, String>, ProbeError> {
        let mut out = BTreeMap::new();
        for line in lines(run(self.exec, &["gh", "alias", "list"])?.as_deref()) {
            if let Some(colon) = line.find(':').filter(|c| *c > 0) {
                let name = line.get(..colon).unwrap_or_default().trim();
                let value = line.get(colon + 1..).unwrap_or_default().trim();
                out.insert(name.to_owned(), value.to_owned());
            }
        }
        Ok(out)
    }

    fn shell_defs(&self) -> Result<Defs, ProbeError> {
        let stamp = rc_stamp(&self.home());
        if let Some(snapshot) = self.rc.borrow().as_ref()
            && snapshot.stamp == stamp
        {
            return Ok(snapshot.defs.clone());
        }
        // What the rc files print (a banner, a fortune) comes before the marker, so it is never read as definitions.
        let probe = format!("printf '\\n%s\\n' {DEFS_MARKER}; alias -p; declare -f");
        // A run that failed or timed out read no definitions: it is the checker's failure, and nothing is kept, so
        // the next call asks again.
        let text =
            run_within(self.exec, &["bash", "-ic", &probe], RC_TIMEOUT)?.ok_or_else(|| {
                ProbeError(
                    "the shell's rc definitions could not be read: `bash -ic` failed".to_owned(),
                )
            })?;
        let dump = text
            .split_once(&format!("\n{DEFS_MARKER}\n"))
            .map(|(_, defs)| defs);
        let defs = match dump {
            None => Defs::empty(),
            Some(text) => collect_defs(text),
        };
        *self.rc.borrow_mut() = Some(RcSnapshot {
            stamp,
            defs: defs.clone(),
        });
        Ok(defs)
    }

    fn read_file(&self, path: &str) -> Result<Option<String>, ProbeError> {
        Ok(read_file(path))
    }

    fn file_kind(&self, path: &str) -> Result<FileKind, ProbeError> {
        Ok(file_kind(path))
    }

    fn program_path(&self, name: &str) -> Result<Option<String>, ProbeError> {
        if name.contains('/') {
            return Ok(None);
        }
        Ok(self
            .env
            .raw("PATH")
            .and_then(|path_var| find_program(path_var, name)))
    }

    fn protected_branches(&self, _dir: &str, repo: &str) -> Result<Vec<String>, ProbeError> {
        let Some(key) = self.key else {
            return Err(ProbeError(format!(
                "{repo}: no workspace to ask overlordd for its protected branches"
            )));
        };
        super::facts::fetch_protected(self.env, key, repo).ok_or_else(|| {
            ProbeError(format!(
                "{repo}: overlordd could not tell its protected branches"
            ))
        })
    }

    fn env(&self, name: &str) -> Result<Option<String>, ProbeError> {
        Ok(self.env.raw(name).map(str::to_owned))
    }

    fn owner(&self, row: &RowRef) -> Result<Option<String>, ProbeError> {
        Ok(self.key.and_then(|key| self.row_owner(key, row)))
    }

    fn protected_push(&self, repo: &str, branch: &str) -> Result<bool, ProbeError> {
        Ok(self
            .key
            .is_some_and(|key| self.fetch_push_permission(key, repo, branch)))
    }

    fn renumber_push(&self, repo: &str, branch: &str) -> Result<bool, ProbeError> {
        Ok(self
            .key
            .is_some_and(|key| self.fetch_renumber_permission(key, repo, branch)))
    }

    fn force_push(&self, repo: &str, branch: &str) -> Result<ForcePush, ProbeError> {
        Ok(self.key.map_or(ForcePush::Refused, |key| {
            self.fetch_force_permission(key, repo, branch)
        }))
    }

    fn record_protected_push(&self, push: &ProtectedPush) -> Result<(), ProbeError> {
        if let Some(key) = self.key {
            // The push is allowed either way: a record overlordd could not write never refuses it.
            self.send_push_record(key, push);
        }
        Ok(())
    }

    fn repo_root(&self, path: &str) -> Result<Option<String>, ProbeError> {
        git_toplevel(self.exec, path)
    }

    fn state_dir(&self) -> Result<String, ProbeError> {
        Ok(state_dir(self.env).to_string_lossy().into_owned())
    }

    fn execution_state_dir(&self) -> Result<Option<String>, ProbeError> {
        StateDir::configured_path(self.env)
            .map(|path| Some(path.to_string_lossy().into_owned()))
            .map_err(|error| ProbeError(error.message().to_owned()))
    }

    fn physical_path(&self, path: &str) -> Result<String, ProbeError> {
        Ok(physical_path(Path::new(path))
            .to_string_lossy()
            .into_owned())
    }

    fn repo_form(&self, dir: &str) -> Result<RepoForm, ProbeError> {
        repo_form(self.exec, dir)
    }

    fn known_remote_paths(&self) -> Result<Vec<String>, ProbeError> {
        let Some(key) = self.key else {
            return Ok(Vec::new());
        };
        let facts = super::facts::fetch(self.env, key, None).ok_or_else(|| {
            ProbeError("overlordd's known repositories could not be read".to_owned())
        })?;
        let mut paths = Vec::new();
        for repo in facts.repos.iter().filter(|repo| Path::new(repo).is_dir()) {
            paths.extend(local_remotes_of(self.exec, repo)?);
        }
        paths.sort();
        paths.dedup();
        Ok(paths)
    }

    fn vault_scan(&self, cwd: &str, kind: ScanKind) -> Result<Vec<ScanHit>, ProbeError> {
        match self.scan(cwd, kind) {
            Ok(hits) => Ok(hits),
            Err(why) => {
                *self.scan_warning.borrow_mut() = Some(why);
                Ok(Vec::new())
            }
        }
    }

    /// Off when this check passed it once, or overlordd says the session skips it: its switch off, or a lasting pass.
    /// overlordd unreachable: every rule applies.
    fn rule_applies(&self, rule: Rule) -> bool {
        if self.passed_once.borrow().contains(&rule) {
            return false;
        }
        let Some(key) = self.key else {
            return true;
        };
        super::facts::fetch(self.env, key, None)
            .is_none_or(|facts| !facts.rules_skipped.iter().any(|r| r == rule.as_str()))
    }

    fn overlord_tool(&self, standing: Option<&Standing>, words: &[String]) -> Option<String> {
        let role = role_of(standing);
        tool_for(role, words).map(tool_name)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::cell::RefCell;

    use overlord_core::Env;
    use overlord_core::exec::{FakeExec, Ran};
    use overlord_core::guard::{Probe, ProbeError};

    use super::{FILE_MAX, HostProbe, git_toplevel, nearest_directory, read_file};
    use crate::guard::DEFS_MARKER;

    fn timed_out() -> Ran {
        Ran {
            code: 137,
            timed_out: true,
            ..Ran::default()
        }
    }

    #[test]
    fn reads_a_text_file_up_to_its_cap() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
        let cap = usize::try_from(FILE_MAX).unwrap();
        std::fs::write(at("full"), "a".repeat(cap)).unwrap();
        std::fs::write(at("over"), "a".repeat(cap + 1)).unwrap();
        std::fs::write(at("nul"), "a\0b").unwrap();
        assert_eq!(read_file(&at("full")).map(|t| t.len()), Some(cap));
        assert_eq!(read_file(&at("over")), None);
        assert_eq!(read_file(&at("nul")), None);
        assert_eq!(read_file(&dir.path().to_string_lossy()), None);
        assert_eq!(read_file(&at("missing")), None);
    }

    #[test]
    fn the_nearest_directory_of_a_file_not_written_yet() {
        let dir = tempfile::tempdir().unwrap();
        let new = dir.path().join("a/b/new.txt");
        assert_eq!(nearest_directory(&new.to_string_lossy()), dir.path());
        assert_eq!(
            nearest_directory("no-such-dir-here/y"),
            std::path::PathBuf::from(".")
        );
    }

    #[test]
    fn git_toplevel_tells_no_repository_from_a_failure() {
        let ok = FakeExec::new().otherwise(Ran::ok("/w\n"));
        assert_eq!(git_toplevel(&ok, "/"), Ok(Some("/w".to_owned())));
        let outside =
            FakeExec::new().otherwise(Ran::code(128).with_err("fatal: not a git repository"));
        assert_eq!(git_toplevel(&outside, "/"), Ok(None));
        let broken = FakeExec::new().otherwise(Ran::code(128).with_err("fatal: dubious ownership"));
        assert_eq!(
            git_toplevel(&broken, "/"),
            Err(ProbeError(
                "git rev-parse in / failed (128): fatal: dubious ownership".to_owned()
            ))
        );
        let slow = FakeExec::new().otherwise(timed_out());
        assert_eq!(
            git_toplevel(&slow, "/"),
            Err(ProbeError("git rev-parse in / failed (null): ".to_owned()))
        );
    }

    /// An rc probe that timed out or failed is the checker's failure, and no empty snapshot is kept for the next call.
    #[test]
    fn an_rc_probe_that_does_not_answer_is_an_error_and_is_not_kept() {
        let env = Env::empty().with("HOME", "/nonexistent-home");
        for ran in [timed_out(), Ran::code(1)] {
            let exec = FakeExec::new().on("bash -ic", ran);
            let rc = RefCell::new(None);
            let probe = HostProbe::new(&env, &exec, None, &rc);
            assert!(probe.shell_defs().is_err());
            assert!(rc.borrow().is_none());
        }
        let dump = format!("banner\n{DEFS_MARKER}\nalias m='gh pr merge'\n");
        let exec = FakeExec::new().on("bash -ic", Ran::ok(dump));
        let rc = RefCell::new(None);
        let probe = HostProbe::new(&env, &exec, None, &rc);
        let defs = probe.shell_defs().unwrap();
        assert_eq!(
            defs.aliases.get("m").map(String::as_str),
            Some("gh pr merge")
        );
        assert!(rc.borrow().is_some());
    }

    /// A git probe the timeout stopped answered nothing: an error, never "no such branch" or "no such key".
    #[test]
    fn a_git_probe_that_timed_out_is_an_error() {
        let env = Env::empty();
        let exec = FakeExec::new().otherwise(timed_out());
        let rc = RefCell::new(None);
        let probe = HostProbe::new(&env, &exec, None, &rc);
        assert!(probe.branch("/w").is_err());
        assert!(probe.config("/w", "push.default").is_err());
        assert!(probe.url_rewrites("/w").is_err());
        assert!(probe.git_aliases("/w").is_err());
        let absent = FakeExec::new().otherwise(Ran::code(1));
        let probe = HostProbe::new(&env, &absent, None, &rc);
        assert_eq!(probe.config("/w", "push.default"), Ok(None));
        assert_eq!(probe.branch("/w"), Ok(None));
    }
}
