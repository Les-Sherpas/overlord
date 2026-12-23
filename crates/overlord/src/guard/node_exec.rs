//! The guard on `node exec` (`node_exec`): the command a session runs on a node goes through the checker a session's
//! own `bash` goes through (`overlord_core::guard::check_bash`), on the central, before anything is sent to the node.
//! Same rules, same refusal text ([`super::session::reason`]), the session's standing from the db and the workspace's
//! `guard.push` ladder from the db ([`super::facts::facts_of`]). `argv` is checked as the command line that runs it,
//! each word quoted, its `stdin` fed to it as a quoted heredoc: `--cmd`'s `/bin/sh -c <cmd>` is unwrapped as any
//! `sh -c` is, a script on the stdin of `sh -s` or `python3 -` is read as any text piped into a shell or interpreter.
//!
//! The central reads nothing of the node's machine, so [`NodeExecProbe`] answers for it:
//! - none: the node's git config (git's defaults: a push to a protected branch through a remote name has no GitHub
//!   remote to ask the ladder about, so it is refused), its gh aliases (read on every gh call), its environment and
//!   its rc (`/bin/sh -c` reads none);
//! - unreadable, which refuses the command: the branch checked out, a remote's default branch, git aliases, links,
//!   repositories and files on the node's disk: what decides where a push lands or what a git word, a script
//!   (`sh x.sh`, `python3 x.py`) or a `cat` reads. A node session's own
//!   guard reads them on the node.
//!
//! A secret scan of a `git commit` or `git push` reads the change on the node's disk, which the central cannot: it lets
//! the command through, as a session's scan does when overlordd cannot be reached (`Probe::vault_scan`'s default).

use overlord_core::guard::{
    Defs, ForcePush, Probe, ProbeError, ProtectedPush, RepoForm, RowRef, Standing, Who, check_bash,
};
use overlord_core::{Env, Error};
use overlord_db::Db;
use overlord_node_proto::ExecBody;

use super::facts::{Facts, facts_of};
use super::session::{reason, role_of, state_dir};
use crate::caller::profile_in;
use crate::cli::tools::{tool_for, tool_name};
use crate::shell::quote;

/// The directory a command with no `cwd` is judged in: the node user's home, which the central does not know. Only
/// relative paths meet it, and only in facts the central cannot read anyway.
const UNKNOWN_HOME: &str = "/";

/// The guard's verdict on `exec`, which `session` of workspace `key` asks to run on a node: `None` lets it run; else the
/// text it reads in place of the command's output, as a session's own refused command reads.
pub fn refusal(
    db: &Db,
    env: &Env,
    key: &str,
    session: &str,
    exec: &ExecBody,
    now: f64,
) -> Result<Option<String>, Error> {
    let standing = profile_in(db, key, session)?
        .map(|(profile, main)| Standing::new(Some(profile.name()), main));
    let who = Who::new(Some(session), standing.clone());
    let probe = NodeExecProbe {
        db,
        env,
        key,
        session,
        now,
    };
    let line = command_line(&exec.argv, exec.stdin.as_deref());
    let cwd = exec.cwd.as_deref().unwrap_or(UNKNOWN_HOME);
    Ok(
        match check_bash(&line, cwd, &probe, &mut Defs::empty(), &who, None) {
            Ok(None) => None,
            Ok(Some(hit)) => Some(reason(&hit, standing.as_ref())),
            Err(ProbeError(why)) => Some(format!(
                "merge guard: refused before it ran: {why}.\nnode exec is judged on the central, which reads none of \
                 the node's git state: name the push's remote by its github.com URL and its branch, or run it from a \
                 session on that node, whose guard reads them there."
            )),
        },
    )
}

/// `argv` as one shell command line, each word single-quoted, with `stdin` as its quoted heredoc: a delimiter no line
/// of it is, so the text is fed whole and literal.
fn command_line(argv: &[String], stdin: Option<&str>) -> String {
    let words = argv
        .iter()
        .map(|word| quote(word))
        .collect::<Vec<_>>()
        .join(" ");
    let Some(stdin) = stdin else {
        return words;
    };
    let mut delimiter = "OVERLORD_NODE_EXEC_STDIN".to_owned();
    while stdin.lines().any(|line| line == delimiter) {
        delimiter.push('_');
    }
    format!("{words} <<'{delimiter}'\n{stdin}\n{delimiter}")
}

/// What the checker reads of the host, for a command that runs on a node: the db's facts as a session's guard asks
/// overlordd for them, and none or unreadable for the node's machine (the module's doc).
struct NodeExecProbe<'a> {
    db: &'a Db,
    env: &'a Env,
    key: &'a str,
    session: &'a str,
    now: f64,
}

impl NodeExecProbe<'_> {
    fn facts(&self, row: &RowRef) -> Result<Facts, ProbeError> {
        facts_of(self.db, self.key, Some(row), Some(self.session), self.now).map_err(|e| {
            ProbeError(format!(
                "the guard's facts could not be read: {}",
                e.message()
            ))
        })
    }

    fn branch_facts(&self, repo: &str, branch: &str) -> Result<Facts, ProbeError> {
        self.facts(&RowRef {
            repo: Some(repo.to_owned()),
            branch: Some(branch.to_owned()),
            ..RowRef::default()
        })
    }
}

fn unreadable(what: &str) -> ProbeError {
    ProbeError(format!(
        "{what} on the node is not readable from the central"
    ))
}

impl Probe for NodeExecProbe<'_> {
    fn branch(&self, dir: &str) -> Result<Option<String>, ProbeError> {
        Err(unreadable(&format!("the branch checked out at {dir}")))
    }

    fn default_branch(&self, dir: &str, remote: &str) -> Result<Option<String>, ProbeError> {
        Err(unreadable(&format!(
            "the default branch of the remote {remote} at {dir}"
        )))
    }

    fn config(&self, _dir: &str, _key: &str) -> Result<Option<String>, ProbeError> {
        Ok(None)
    }

    fn config_all(&self, _dir: &str, _key: &str) -> Result<Vec<String>, ProbeError> {
        Ok(Vec::new())
    }

    fn url_rewrites(&self, _dir: &str) -> Result<Vec<String>, ProbeError> {
        Ok(Vec::new())
    }

    fn git_aliases(
        &self,
        dir: &str,
    ) -> Result<std::collections::BTreeMap<String, String>, ProbeError> {
        Err(unreadable(&format!("the git aliases at {dir}")))
    }

    fn gh_aliases(&self) -> Result<std::collections::BTreeMap<String, String>, ProbeError> {
        Ok(std::collections::BTreeMap::new())
    }

    fn shell_defs(&self) -> Result<Defs, ProbeError> {
        Ok(Defs::empty())
    }

    fn read_file(&self, path: &str) -> Result<Option<String>, ProbeError> {
        Err(unreadable(&format!("the file {path}")))
    }

    fn env(&self, _name: &str) -> Result<Option<String>, ProbeError> {
        Ok(None)
    }

    fn owner(&self, row: &RowRef) -> Result<Option<String>, ProbeError> {
        Ok(self.facts(row)?.row_owner)
    }

    fn repo_root(&self, path: &str) -> Result<Option<String>, ProbeError> {
        Err(unreadable(&format!("the repository holding {path}")))
    }

    fn state_dir(&self) -> Result<String, ProbeError> {
        Ok(state_dir(self.env).to_string_lossy().into_owned())
    }

    fn execution_state_dir(&self) -> Result<Option<String>, ProbeError> {
        // This probe starts on the central, but argv paths point to the selected node.
        Ok(None)
    }

    fn protected_push(&self, repo: &str, branch: &str) -> Result<bool, ProbeError> {
        Ok(self.branch_facts(repo, branch)?.protected_push)
    }

    fn force_push(&self, repo: &str, branch: &str) -> Result<ForcePush, ProbeError> {
        Ok(self.branch_facts(repo, branch)?.force_push)
    }

    fn record_protected_push(&self, push: &ProtectedPush) -> Result<(), ProbeError> {
        // The push is allowed either way: a record that could not be written never refuses it.
        if let Err(e) = crate::merge::push_grants::record_push(
            self.db,
            self.key,
            self.session,
            (&push.repo, &push.branch),
            push.forced.as_ref(),
            self.now,
        ) {
            tracing::warn!(
                repo = push.repo,
                branch = push.branch,
                session = self.session,
                "node exec: protected push not recorded: {}",
                e.message()
            );
        }
        Ok(())
    }

    fn renumber_push(&self, repo: &str, branch: &str) -> Result<bool, ProbeError> {
        Ok(self.branch_facts(repo, branch)?.renumber_push)
    }

    fn physical_path(&self, path: &str) -> Result<String, ProbeError> {
        Err(unreadable(&format!("where the links of {path} lead")))
    }

    fn repo_form(&self, dir: &str) -> Result<RepoForm, ProbeError> {
        Err(unreadable(&format!("the repository at {dir}")))
    }

    fn known_remote_paths(&self) -> Result<Vec<String>, ProbeError> {
        Err(unreadable("the remotes of the repositories"))
    }

    fn overlord_tool(&self, standing: Option<&Standing>, words: &[String]) -> Option<String> {
        tool_for(role_of(standing), words).map(tool_name)
    }
}

#[cfg(test)]
mod tests;
