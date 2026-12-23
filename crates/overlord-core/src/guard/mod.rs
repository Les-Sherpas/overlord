//! The guard's checker: whether a command line, or code an eval cell runs, would merge a pull request (only
//! overlordd's land does), push to a protected branch, or (for anyone but the main session) touch another session's
//! merge slot; and the rule families `rules/` holds beside them: password-manager reads (`vault`), GitHub API and HTTP
//! writes (`gh`, `http`), session tools (`tools`), eval code (`code`), overlordd's own channels (`channels`), writes to
//! files that run later (`writes`), launchers outside the session (`launchers`) and overlord's CLI (`overlord`).
//!
//! Every fact about the host — the checkout's branch, git and gh aliases, the shell's rc definitions, a script's text
//! — comes through `Probe`. The checker has one effect, also through `Probe`: [`check_bash`] and [`check_code`]
//! record the pushes to a protected branch a passing line makes ([`Probe::record_protected_push`], which spends an
//! `ask-every-time` or force yes); only `classify_bash` checks without recording.
//!
//! A command is interpreted, not grepped: assignments, parameters and `$(echo …)` are expanded; wrappers (`env`,
//! `sudo`, `xargs`, `timeout`…) and shells (`bash -c`, `eval`, `source`, a script file, text piped into a shell) are
//! unwrapped; aliases and functions are expanded where they are invoked; `cd` and `git checkout` move the directory
//! and branch later commands see. Then the program and its arguments meet the rule tables in `rules/`. Text that only
//! mentions a command (`echo`, `grep`, a commit message, a heredoc fed to `cat`) is never a match.
//!
//! Left out (removed with the pipeline and the coordinator): the rules `pipeline-push`, `pipeline-pr`,
//! `overlord-coordinator`, `overlord-coordinator-unproven`; `GuardGate`, `PipelineRef`; the probe methods `pipeline`,
//! `sessionRole`, `coordinator`, `heldCoordinators`; `Verdict.detail`; `Who.key`. A probe read may fail: it is a
//! `ProbeError`, never a panic.

pub mod argv;
pub mod builds;
pub mod path;
pub mod rules;
pub mod shell;
pub mod target;
pub mod told;

use crate::json::slice_utf16;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::rc::Rc;

use serde::{Deserialize, Serialize};

use self::rules::code::code_verdict;
use self::rules::context::{
    Check, Ctx, Positional, Seen, ShellDefs, Stop, positional_of, replace_defs,
};
use self::rules::dispatch::{run_script, run_text};
use self::shell::{ParseLimits, Script, Segment, parse};

/// A guard rule's id, the one a refusal is made under. Of note: `OverlordMainVerb` is
/// `overlord dispatch`, `spawn`, `retire`, `subject reassign` or `session restart|set-model` from any session but the
/// main one; `SessionHostReach` is a session other than the main one naming the session host's socket or overlordd's
/// API token, or calling overlordd's API with a bearer token; it also refuses supported diagnostic inputs targeting
/// any private session restore store. `KillPattern` is a kill by name or pattern;
/// `ParseLimit` a command the parser could not read: past its bounds, or not parsing at all; `UnparsedMerge` the session's fallback when this checker fails: a raw-text match of the plainest merge
/// forms; `OverlordTool` an `overlord` verb the session has as one of its MCP tools; `GhPrMerge` any `gh pr merge`,
/// `--admin` included, from any session: only overlordd's land merges a pull request. `ProcessQueue` is no refusal:
/// it is the queue's reading of a command that starts a build (`builds::launches`). `GitConfigInjected` is a push with
/// git config the guard does not read (`-c`, `--config-env`, `--git-dir`, or a variable of
/// `rules::context::GIT_CONFIG_ENV` in the session's environment), or any command line or eval code setting such a
/// variable. `VaultHabit` is a password manager read outside the vault tools (`rules::vault`); `SecretScan` a `git
/// commit` or `git push` whose change holds a value the vault handed out ([`Probe::vault_scan`]). For any session but the
/// main one: `McpAction` an MCP tool that merges, deploys, syncs, executes, sends or deletes (`rules::tools`);
/// `GhAdmin` a `gh` subcommand or GitHub API write outside the worker's allowlist (`rules::gh`, `rules::http`);
/// `GitControlWrite` a write to git hooks or git, gh or ssh config, or a git config key that runs a command;
/// `OpaqueScript` a script, process substitution or wrapper the guard cannot read; `GuardUnavailable` the session's
/// fallback when this checker fails on a call that names a guarded program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    GhPrMerge,
    GhApiMerge,
    GhApiRef,
    GhApiGraphql,
    HttpMerge,
    HubMerge,
    GitPushProtected,
    GitPushAll,
    OverlordMergeForeign,
    OverlordSettings,
    OverlordMainVerb,
    IdentityForge,
    SessionHostReach,
    KillPattern,
    ParseLimit,
    UnparsedMerge,
    OverlordTool,
    ProcessQueue,
    DocumentalistDelivery,
    OrchestratorPush,
    GitConfigInjected,
    VaultHabit,
    SecretScan,
    McpAction,
    GhAdmin,
    GitControlWrite,
    OpaqueScript,
    GuardUnavailable,
}

impl Rule {
    /// Every rule, in declaration order.
    pub const ALL: [Rule; 28] = [
        Rule::GhPrMerge,
        Rule::GhApiMerge,
        Rule::GhApiRef,
        Rule::GhApiGraphql,
        Rule::HttpMerge,
        Rule::HubMerge,
        Rule::GitPushProtected,
        Rule::GitPushAll,
        Rule::OverlordMergeForeign,
        Rule::OverlordSettings,
        Rule::OverlordMainVerb,
        Rule::IdentityForge,
        Rule::SessionHostReach,
        Rule::KillPattern,
        Rule::ParseLimit,
        Rule::UnparsedMerge,
        Rule::OverlordTool,
        Rule::ProcessQueue,
        Rule::DocumentalistDelivery,
        Rule::OrchestratorPush,
        Rule::GitConfigInjected,
        Rule::VaultHabit,
        Rule::SecretScan,
        Rule::McpAction,
        Rule::GhAdmin,
        Rule::GitControlWrite,
        Rule::OpaqueScript,
        Rule::GuardUnavailable,
    ];

    /// The rules a refusal can name, each with its own on/off switch: every rule but `ProcessQueue`, which is the
    /// processing queue's reading of a build and never refuses.
    pub fn refusing() -> impl Iterator<Item = Rule> {
        Rule::ALL.into_iter().filter(|r| *r != Rule::ProcessQueue)
    }

    /// The rule spelled `id` ([`Rule::as_str`]).
    pub fn parse(id: &str) -> Option<Rule> {
        Rule::ALL.into_iter().find(|r| r.as_str() == id)
    }

    /// A short name for the Settings row.
    pub const fn label(self) -> &'static str {
        match self {
            Rule::GhPrMerge => "gh pr merge",
            Rule::GhApiMerge => "GitHub API merge",
            Rule::GhApiRef => "GitHub API ref write",
            Rule::GhApiGraphql => "GitHub GraphQL write",
            Rule::HttpMerge => "HTTP merge",
            Rule::HubMerge => "hub merge",
            Rule::GitPushProtected => "Push to a protected branch",
            Rule::GitPushAll => "Push of every branch",
            Rule::OverlordMergeForeign => "Another session's merge slot",
            Rule::OverlordSettings => "Overlord settings",
            Rule::OverlordMainVerb => "Main-only overlord verbs",
            Rule::IdentityForge => "Identity forge",
            Rule::SessionHostReach => "Session host reach",
            Rule::KillPattern => "Kill by name or pattern",
            Rule::ParseLimit => "Unreadable command",
            Rule::UnparsedMerge => "Merge seen by the fallback",
            Rule::OverlordTool => "Overlord verb that is a tool",
            Rule::ProcessQueue => "Processing queue",
            Rule::DocumentalistDelivery => "Documentalist delivery",
            Rule::OrchestratorPush => "Orchestrator push",
            Rule::GitConfigInjected => "Injected git config",
            Rule::VaultHabit => "Password manager read",
            Rule::SecretScan => "Secret in a commit or push",
            Rule::McpAction => "MCP action",
            Rule::GhAdmin => "GitHub admin write",
            Rule::GitControlWrite => "Git hooks and config write",
            Rule::OpaqueScript => "Unreadable script",
            Rule::GuardUnavailable => "Guard unavailable",
        }
    }

    /// One line: what the rule refuses.
    pub const fn refuses(self) -> &'static str {
        match self {
            Rule::GhPrMerge => {
                "Any `gh pr merge`, `--admin` included: only overlord's land merges."
            }
            Rule::GhApiMerge => "A merge through `gh api` (`…/pulls/<n>/merge`, `…/merges`).",
            Rule::GhApiRef => "A `gh api` write that moves a protected branch's ref.",
            Rule::GhApiGraphql => "A GraphQL mutation that merges or moves a protected branch.",
            Rule::HttpMerge => "A merge sent over HTTP by curl, wget or code.",
            Rule::HubMerge => "`hub merge` and its kin.",
            Rule::GitPushProtected => {
                "A plain `git push` to main, master or a protected branch (the push ladder decides)."
            }
            Rule::GitPushAll => "`git push --all` or `--mirror`.",
            Rule::OverlordMergeForeign => "A merge verb on another session's merge slot.",
            Rule::OverlordSettings => "`overlord config set` from a session other than main.",
            Rule::OverlordMainVerb => {
                "dispatch, spawn, retire, reassign or a session restart from a session other than main."
            }
            Rule::IdentityForge => "Setting or stripping the session's identity variables.",
            Rule::SessionHostReach => {
                "Direct diagnostics of the private restore store, or access to the host socket or API token."
            }
            Rule::KillPattern => "`pkill`, `killall` or a kill by name or pattern.",
            Rule::ParseLimit => "A command the guard cannot parse or that passes its bounds.",
            Rule::UnparsedMerge => "A plain merge form when the checker failed.",
            Rule::OverlordTool => "An `overlord` verb the session has as an MCP tool.",
            Rule::ProcessQueue => "Nothing: the processing queue's reading of a build.",
            Rule::DocumentalistDelivery => "A documentalist opening a pull request or pushing.",
            Rule::OrchestratorPush => {
                "An orchestrator push other than a renumber its land asked for."
            }
            Rule::GitConfigInjected => {
                "A push with git config the guard does not read (`-c`, `GIT_CONFIG_*`)."
            }
            Rule::VaultHabit => "A password manager read outside the vault tools.",
            Rule::SecretScan => "A commit or push holding a credential value the vault handed out.",
            Rule::McpAction => {
                "An MCP tool that merges, deploys, syncs, executes, sends or deletes."
            }
            Rule::GhAdmin => {
                "A `gh` subcommand or GitHub API write outside the worker's allowlist."
            }
            Rule::GitControlWrite => "A write to git hooks or git, gh or ssh config.",
            Rule::OpaqueScript => {
                "A script, process substitution or wrapper the guard cannot read."
            }
            Rule::GuardUnavailable => "A guarded command while the checker cannot answer.",
        }
    }

    /// The id as the hook's replies spell it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Rule::GhPrMerge => "gh-pr-merge",
            Rule::GhApiMerge => "gh-api-merge",
            Rule::GhApiRef => "gh-api-ref",
            Rule::GhApiGraphql => "gh-api-graphql",
            Rule::HttpMerge => "http-merge",
            Rule::HubMerge => "hub-merge",
            Rule::GitPushProtected => "git-push-protected",
            Rule::GitPushAll => "git-push-all",
            Rule::OverlordMergeForeign => "overlord-merge-foreign",
            Rule::OverlordSettings => "overlord-settings",
            Rule::OverlordMainVerb => "overlord-main-verb",
            Rule::IdentityForge => "identity-forge",
            Rule::SessionHostReach => "session-host-reach",
            Rule::KillPattern => "kill-pattern",
            Rule::ParseLimit => "parse-limit",
            Rule::UnparsedMerge => "unparsed-merge",
            Rule::OverlordTool => "overlord-tool",
            Rule::ProcessQueue => "process-queue",
            Rule::DocumentalistDelivery => "documentalist-delivery",
            Rule::OrchestratorPush => "orchestrator-push",
            Rule::GitConfigInjected => "git-config-injected",
            Rule::VaultHabit => "vault-habit",
            Rule::SecretScan => "secret-scan",
            Rule::McpAction => "mcp-action",
            Rule::GhAdmin => "gh-admin",
            Rule::GitControlWrite => "git-control-write",
            Rule::OpaqueScript => "opaque-script",
            Rule::GuardUnavailable => "guard-unavailable",
        }
    }
}

/// A refusal: the rule's id, and the command as the rule saw it once unwrapped and expanded.
/// `in_text`: it was found in a command substitution inside a double-quoted text argument (`--note "… $(cmd) …"`):
/// bash runs it, so it is refused, but it reads as text the session quoted, never a command it meant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub rule: Rule,
    pub matched: String,
    pub in_text: bool,
}

/// A probe read that failed: the checker cannot decide, and its caller falls back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbeError(pub String);

impl fmt::Display for ProbeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ProbeError {}

/// A merge slot as `overlord merge` names it: by its number (`--slot`), by its work ticket (`--slug`/`--id`), or by its
/// PR (`--repo`, `--pr`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowRef {
    pub slot: Option<i64>,
    pub slug: Option<String>,
    pub id: Option<String>,
    pub repo: Option<String>,
    pub pr: Option<i64>,
    /// With `repo`: a branch, for the push ladder's question (`Probe::protected_push`).
    pub branch: Option<String>,
}

/// What a force push to one protected branch may do for the calling session, as overlordd answers it from
/// `guard.push-force` (and `guard.push`, which every push to a protected branch must pass too). An overlordd that
/// predates the setting sends none: [`ForcePush::Refused`], the default setting's answer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ForcePush {
    /// `refuse` (the default), `guard.push` at `on`, or `ask` with no live force yes for this session and branch.
    #[default]
    Refused,
    /// `with-lease`: only a lease that pins the branch's expected sha (`--force-with-lease=<branch>:<sha>`).
    PinnedLease,
    /// `ask` with a live force yes that names the old tip: only a lease pinning that tip ([`same_tip`]).
    LeaseOn(String),
    /// `allow`, or `ask` with a live force yes that names no old tip: any force push.
    Any,
}

impl ForcePush {
    /// Whether this answer lets a push that forces as `forced` through.
    pub fn lets(&self, forced: &Forced) -> bool {
        match (self, forced) {
            (ForcePush::Any, _) | (ForcePush::PinnedLease, Forced::Lease(_)) => true,
            (ForcePush::LeaseOn(want), Forced::Lease(sha)) => same_tip(want, sha),
            _ => false,
        }
    }
}

/// Whether two spellings of a commit sha, each at least 7 hex digits, name the same commit: case aside, one starts with
/// the other.
pub fn same_tip(a: &str, b: &str) -> bool {
    let (a, b) = (a.to_ascii_lowercase(), b.to_ascii_lowercase());
    a.len() >= 7 && b.len() >= 7 && (a.starts_with(&b) || b.starts_with(&a))
}

/// How one push forces a protected branch, as the guard reads its command line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Forced {
    /// `--force-with-lease=<branch>:<sha>`: git replaces the branch only while the remote still holds `sha`, the old
    /// tip the push expects.
    Lease(String),
    /// `--force`, `-f`, a `+` refspec, or a lease that pins no sha (`--force-with-lease`, `--force-with-lease=<branch>`).
    Unpinned,
}

/// One push to a protected branch a passing command line makes: what [`Probe::record_protected_push`] records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtectedPush {
    /// `owner/name` on GitHub.
    pub repo: String,
    /// The branch's short name.
    pub branch: String,
    /// `None` for a plain (fast-forward) push.
    pub forced: Option<Forced>,
}

/// The change a secret scan reads: what `git commit` is about to record, or what `git push` is about to send that no
/// remote already holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanKind {
    Commit,
    Push,
}

impl ScanKind {
    /// The `kind` of `POST /api/vault/scan`.
    pub const fn as_str(self) -> &'static str {
        match self {
            ScanKind::Commit => "commit",
            ScanKind::Push => "push",
        }
    }
}

/// An added line that holds a value the vault handed out. `what` names the value's origin, never the value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanHit {
    pub file: String,
    pub line: u64,
    pub what: String,
}

/// What is at a path a command runs as a script or program, as far as the guard reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileKind {
    /// A text file of at most the probe's cap: its text.
    Text(String),
    /// Nothing there yet: a command line that runs it must create it first, unread.
    Missing,
    /// A file holding a NUL (a compiled program), or one the probe cannot open.
    Binary,
    /// A text file past the probe's cap.
    Large,
}

/// What git finds at a directory: no repository, a bare one, a clone's own checkout, or a linked worktree (which shares
/// its branches and its stash with the checkout it was added from).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepoForm {
    None,
    Bare,
    Clone,
    Worktree,
}

/// Every fact about the host the checker reads.
pub trait Probe {
    /// The checkout's current branch at `dir`; `None` when detached or not a repository.
    fn branch(&self, dir: &str) -> Result<Option<String>, ProbeError>;
    /// The default branch of `remote` (from `refs/remotes/<remote>/HEAD`), or `None`.
    fn default_branch(&self, dir: &str, remote: &str) -> Result<Option<String>, ProbeError>;
    /// One git config value at `dir`, or `None`.
    fn config(&self, dir: &str, key: &str) -> Result<Option<String>, ProbeError>;
    /// Every value of a multi-valued git config key at `dir`, in git's order (`git config --get-all`); empty when
    /// unset. `config` gives only the last one, while a push follows every `remote.<name>.push`.
    fn config_all(&self, dir: &str, key: &str) -> Result<Vec<String>, ProbeError>;
    /// The URL prefixes git rewrites at `dir`: the value of every `url.<base>.insteadOf` and `url.<base>.pushInsteadOf`.
    fn url_rewrites(&self, dir: &str) -> Result<Vec<String>, ProbeError>;
    fn git_aliases(&self, dir: &str) -> Result<BTreeMap<String, String>, ProbeError>;
    fn gh_aliases(&self) -> Result<BTreeMap<String, String>, ProbeError>;
    /// The aliases and functions the bash tool's rc snapshot gives every command.
    fn shell_defs(&self) -> Result<Defs, ProbeError>;
    /// A file's text, or `None` when it is unreadable, binary or too large.
    fn read_file(&self, path: &str) -> Result<Option<String>, ProbeError>;
    /// What is at `path`: its text, nothing, a binary or a text past the cap. The default reads [`Probe::read_file`]
    /// and calls anything it cannot read a binary.
    fn file_kind(&self, path: &str) -> Result<FileKind, ProbeError> {
        Ok(match self.read_file(path)? {
            Some(text) => FileKind::Text(text),
            None => FileKind::Binary,
        })
    }
    /// Where the session's `PATH` finds the program `name` (no `/` in it), or `None`. The default: nowhere.
    fn program_path(&self, _name: &str) -> Result<Option<String>, ProbeError> {
        Ok(None)
    }
    /// The branches of `repo` (`owner/name`) a direct write must not move: GitHub's protected branches and its default
    /// branch, as GitHub answers. `dir` is where the command runs. The default: none past `main`, `master` and the
    /// checkout's own default branch, which every caller adds.
    fn protected_branches(&self, _dir: &str, _repo: &str) -> Result<Vec<String>, ProbeError> {
        Ok(Vec::new())
    }
    /// The session's own environment variable.
    fn env(&self, name: &str) -> Result<Option<String>, ProbeError>;
    /// The session that owns a merge slot (by slot number, slug, id, or repo and PR): the slot's own session for a
    /// slot number or a repo and PR, the work ticket's session for a slug or an id; `None` when it is not known.
    fn owner(&self, row: &RowRef) -> Result<Option<String>, ProbeError>;
    /// The work tree `path` is in, from the nearest existing directory: git's toplevel, `None` when git says it is
    /// not a repository. Any other failure is an `Err`, which the main session policy reads as a checkout.
    fn repo_root(&self, path: &str) -> Result<Option<String>, ProbeError>;
    /// overlord's state directory as the session's environment names it (`OVERLORD_STATE_DIR`, else
    /// `~/.local/state/overlord`).
    fn state_dir(&self) -> Result<String, ProbeError>;
    /// The state directory on the filesystem where the command will run, if the probe can identify it.
    fn execution_state_dir(&self) -> Result<Option<String>, ProbeError> {
        self.state_dir().map(Some)
    }
    /// Whether a plain `git push` to `branch` (its short name) of `repo` (`owner/name`) may run: the workspace's
    /// `guard.push` level, and the authorisation an ask stored for that branch and the calling session, read at each
    /// check. The default (`on`) refuses it.
    fn protected_push(&self, _repo: &str, _branch: &str) -> Result<bool, ProbeError> {
        Ok(false)
    }
    /// What a force push to `branch` (its short name) of `repo` (`owner/name`) may do for the calling session: the
    /// workspace's `guard.push-force` mode, `guard.push`, and the force yes an ask stored for that branch and session,
    /// read at each check. The default (`refuse`) refuses it.
    fn force_push(&self, _repo: &str, _branch: &str) -> Result<ForcePush, ProbeError> {
        Ok(ForcePush::Refused)
    }
    /// Record a push to a protected branch this check let through, before it runs: the session, repository, branch,
    /// whether and how it forces, and the time go on the ticket's history and the ladder's event log, and it spends the
    /// `ask-every-time` or force yes that let it through. A check that cannot record refuses nothing (the push was
    /// authorised); the default records nowhere.
    fn record_protected_push(&self, _push: &ProtectedPush) -> Result<(), ProbeError> {
        Ok(())
    }
    /// Whether the orchestrator may push to `branch` of `repo` (`owner/name`): overlord's land asked it, during the
    /// current call of the slot whose pull request has that head branch, to renumber that head's sequenced entries.
    /// The orchestrator pushes nowhere else. The default refuses it.
    fn renumber_push(&self, _repo: &str, _branch: &str) -> Result<bool, ProbeError> {
        Ok(false)
    }
    /// `path` with its links resolved (`overlord_core::physical_path`).
    fn physical_path(&self, path: &str) -> Result<String, ProbeError>;
    /// What git finds at the directory `dir`, or the repository it is a subdirectory of: `None` when `dir` is no
    /// directory, or in no repository.
    fn repo_form(&self, dir: &str) -> Result<RepoForm, ProbeError>;
    /// The local directories that a repository overlord knows (a workspace's repository, a ticket's clone or
    /// worktree) has as a remote, each with its links resolved ([`Probe::physical_path`]): a bare repository among
    /// them is shared, whoever pushes into it.
    fn known_remote_paths(&self) -> Result<Vec<String>, ProbeError>;
    /// The added lines of the change `kind` names at `cwd` that hold a credential value the vault handed out, as
    /// overlordd's `POST /api/vault/scan` answers. Empty when none does, when no value was handed out, and when
    /// overlordd cannot be reached: a scan that cannot run lets the command through. The default: none.
    fn vault_scan(&self, _cwd: &str, _kind: ScanKind) -> Result<Vec<ScanHit>, ProbeError> {
        Ok(Vec::new())
    }
    /// Whether `rule` refuses anything for the calling session now: its Settings switch (`guard.rule.<id>`) is on and no
    /// grant of the user's lets the session past it. The default: every rule applies.
    fn rule_applies(&self, _rule: Rule) -> bool {
        true
    }
    /// The MCP tool a session of `standing` calls in place of `overlord <words…>` (`words` its verb words): `None` when
    /// none of its tools is that verb. The default: none.
    fn overlord_tool(&self, standing: Option<&Standing>, words: &[String]) -> Option<String> {
        let _ = (standing, words);
        None
    }
}

/// Definitions a shell keeps: what earlier commands of the session (or its rc) defined.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Defs {
    pub aliases: BTreeMap<String, String>,
    pub functions: BTreeMap<String, Vec<shell::Command>>,
    pub vars: BTreeMap<String, String>,
    /// The shell's positional parameters (`$1`, `"$@"`): `None` until a `set` this checker read gives them, since the
    /// session's shell keeps whatever was set before.
    pub positional: Option<Vec<String>>,
    /// The identity variables this shell's environment no longer has (`unset`, or a child's `env -u`/`env -i`).
    pub stripped: BTreeSet<String>,
    /// The rc's functions and aliases that do not parse, by name, with why: a call to one is refused, never let
    /// through unread.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unreadable: BTreeMap<String, String>,
}

impl Defs {
    /// No definitions: a shell with nothing defined yet.
    pub fn empty() -> Defs {
        Defs::default()
    }
}

/// Something a command line, or an eval cell, is about to do, as the interpreter resolved it.
#[derive(Clone, Debug, PartialEq)]
pub enum Run {
    /// A program and its arguments, once wrappers, aliases and substitutions resolved them.
    Exec {
        name: String,
        args: Vec<String>,
        cwd: String,
    },
    /// A git subcommand, its global options read and its aliases expanded.
    Git {
        sub: String,
        args: Vec<String>,
        cwd: String,
    },
    Gh {
        args: Vec<String>,
        cwd: String,
    },
    /// A file a redirection writes, resolved against the command's directory.
    Write {
        path: String,
    },
    /// A session tool typed as a bash command, with the input its flags and operands give it.
    Tool {
        tool: String,
        input: serde_json::Map<String, serde_json::Value>,
        cwd: String,
    },
}

/// A set of rules that reads each run as the interpreter resolves it; `None` lets it run.
pub type Policy<'a> = dyn Fn(&Run) -> Option<Hit> + 'a;

/// What a call ran, and the policy that reads it as it goes; the policy is `None` when the call is only read, not judged.
#[derive(Default)]
pub struct Trace<'a> {
    pub runs: Vec<Run>,
    pub policy: Option<&'a Policy<'a>>,
}

impl fmt::Debug for Trace<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Trace")
            .field("runs", &self.runs)
            .finish_non_exhaustive()
    }
}

/// What a session is, past its name: its profile (`lead`, `worker`, a standing profile; none for a bare session) and
/// whether it is its workspace's main session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Standing {
    pub profile: Option<String>,
    pub main: bool,
}

impl Standing {
    pub fn new(profile: Option<&str>, main: bool) -> Standing {
        Standing {
            profile: profile.map(str::to_owned),
            main,
        }
    }
}

/// Who runs the command: its session's name and standing, each `None` when unknown. The standing may be resolved on
/// its first read (a db read or a `whoami` spawn the session makes only if asked).
pub struct Who<'a> {
    pub session: Option<String>,
    standing: OnceCell<Option<Standing>>,
    resolve: Option<&'a dyn Fn() -> Option<Standing>>,
}

impl Who<'static> {
    /// A caller whose standing is known.
    pub fn new(session: Option<&str>, standing: Option<Standing>) -> Who<'static> {
        Who {
            session: session.map(str::to_owned),
            standing: OnceCell::from(standing),
            resolve: None,
        }
    }
}

impl<'a> Who<'a> {
    /// A caller whose standing `resolve` gives, called once, on the first read.
    pub fn lazy(session: Option<&str>, resolve: &'a dyn Fn() -> Option<Standing>) -> Who<'a> {
        Who {
            session: session.map(str::to_owned),
            standing: OnceCell::new(),
            resolve: Some(resolve),
        }
    }

    pub fn standing(&self) -> Option<&Standing> {
        self.standing
            .get_or_init(|| self.resolve.and_then(|resolve| resolve()))
            .as_ref()
    }

    /// Whether the caller is its workspace's main session.
    pub fn main(&self) -> bool {
        self.standing().is_some_and(|s| s.main)
    }

    /// Whether the caller is a session overlord started: named, or with a standing.
    pub fn is_session(&self) -> bool {
        self.session.is_some() || self.standing().is_some()
    }
}

impl fmt::Debug for Who<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Who")
            .field("session", &self.session)
            .field("standing", &self.standing.get())
            .finish_non_exhaustive()
    }
}

/// The verdict on one `bash` tool command run at `cwd`. `session` holds what earlier commands of the session
/// defined; a command that passes adds its own definitions to it, one that is refused adds nothing (it never ran).
/// `trace` collects the runs it makes, up to a refusal, and the policy that may refuse each of them. A probe read
/// that fails is the `Err`.
pub fn check_bash(
    command: &str,
    cwd: &str,
    probe: &dyn Probe,
    session: &mut Defs,
    who: &Who<'_>,
    trace: Option<&mut Trace<'_>>,
) -> Result<Option<Hit>, ProbeError> {
    let call = BashCall {
        command,
        cwd,
        probe,
        who,
    };
    traced_bash(&call, session, trace, Spend::Record)
}

/// `check_bash`'s verdict for a caller that only classifies the command and lets nothing run on it (`builds::launches`):
/// a passing line records nothing, so it never spends an `ask-every-time` yes nor records a push twice.
pub(crate) fn classify_bash(
    command: &str,
    cwd: &str,
    probe: &dyn Probe,
    session: &mut Defs,
    who: &Who<'_>,
    trace: Option<&mut Trace<'_>>,
) -> Result<Option<Hit>, ProbeError> {
    let call = BashCall {
        command,
        cwd,
        probe,
        who,
    };
    traced_bash(&call, session, trace, Spend::Classify)
}

/// One `bash` tool command to check: its text, where it runs, the host's facts and the caller.
struct BashCall<'a> {
    command: &'a str,
    cwd: &'a str,
    probe: &'a dyn Probe,
    who: &'a Who<'a>,
}

/// Whether a passing verdict authorises the command to run now ([`record_protected_pushes`]) or only classifies it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spend {
    Record,
    Classify,
}

fn traced_bash(
    call: &BashCall<'_>,
    session: &mut Defs,
    trace: Option<&mut Trace<'_>>,
    spend: Spend,
) -> Result<Option<Hit>, ProbeError> {
    let mut trace = trace;
    let seen = trace.as_deref_mut().map(Seen::from_trace);
    let check = bash_verdict(call, session, seen.as_ref(), spend);
    if let (Some(seen), Some(trace)) = (seen, trace) {
        seen.into_trace(trace);
    }
    bounded(call.command, check, call.probe)
}

/// `check_bash`'s check, inside its bounds.
fn bash_verdict(
    call: &BashCall<'_>,
    session: &mut Defs,
    seen: Option<&Seen<'_>>,
    spend: Spend,
) -> Check {
    let defs = Rc::new(RefCell::new(ShellDefs::from(&*session)));
    let positional = positional_of(session);
    let mut ctx = root_ctx(
        call.cwd,
        call.probe,
        Rc::clone(&defs),
        Rc::clone(&positional),
        call.who,
        seen,
    )?;
    let verdict = run_script(&parse(call.command, ParseLimits::default())?, &mut ctx)?;
    if verdict.is_none() {
        replace_defs(session, &defs.borrow(), &positional);
        if spend == Spend::Record {
            record_protected_pushes(&ctx)?;
        }
    }
    Ok(verdict)
}

/// The verdict on code an `eval` cell runs, Python or JavaScript: a shell command handed to a process call
/// (`subprocess.run([...])`, `execSync("…")`, `` $`…` ``) goes through `check_bash`; a GitHub merge sent over HTTP
/// from the code itself (a `PUT` to `…/pulls/<n>/merge`, Octokit's `pulls.merge`, a GraphQL merge mutation) is
/// `http-merge`. Code that merely contains such text in a string it never runs is not a match.
pub fn check_code(
    code: &str,
    cwd: &str,
    probe: &dyn Probe,
    session: &Defs,
    who: &Who<'_>,
    trace: Option<&mut Trace<'_>>,
) -> Result<Option<Hit>, ProbeError> {
    let mut trace = trace;
    let seen = trace.as_deref_mut().map(Seen::from_trace);
    let defs = Rc::new(RefCell::new(ShellDefs::from(session)));
    let check = root_ctx(cwd, probe, defs, positional_of(session), who, seen.as_ref())
        .map_err(Stop::from)
        .and_then(|ctx| {
            let verdict = code_verdict(code, &ctx)?;
            if verdict.is_none() {
                record_protected_pushes(&ctx)?;
            }
            Ok(verdict)
        });
    if let (Some(seen), Some(trace)) = (seen, trace) {
        seen.into_trace(trace);
    }
    bounded(code, check, probe)
}

/// Record what a command line that passed will run under the user's push ladder: its pushes to a protected branch,
/// each branch of each repository once, in the order the line reaches them. A line a later segment refuses, or a
/// scratch evaluation, never gets here: nothing ran, so nothing is recorded and no yes is spent.
fn record_protected_pushes(ctx: &Ctx<'_>) -> Result<(), Stop> {
    let mut seen: Vec<&ProtectedPush> = Vec::new();
    let queue = ctx.protected_pushes.borrow();
    for push in queue.iter() {
        if !seen.iter().any(|s| {
            s.repo.eq_ignore_ascii_case(&push.repo)
                && s.branch == push.branch
                && s.forced == push.forced
        }) {
            ctx.probe.record_protected_push(push)?;
            seen.push(push);
        }
    }
    Ok(())
}

/// The longest first line a `parse-limit` verdict shows, in UTF-16 units.
const LIMIT_HEAD: usize = 200;

/// `check`'s verdict, or `parse-limit` when a parse in it passed its bounds or did not parse, with the reason; a probe
/// read that failed is the `Err`.
fn bounded(text: &str, check: Check, probe: &dyn Probe) -> Result<Option<Hit>, ProbeError> {
    if !probe.rule_applies(Rule::ParseLimit) {
        return match check {
            Ok(verdict) => Ok(verdict),
            Err(Stop::Probe(error)) => Err(error),
            Err(Stop::Parse(_)) => Ok(None),
        };
    }
    let error = match check {
        Ok(verdict) => return Ok(verdict),
        Err(Stop::Probe(error)) => return Err(error),
        Err(Stop::Parse(error)) => error,
    };
    let head = text.split('\n').next().unwrap_or_default();
    let shown = if head.encode_utf16().count() > LIMIT_HEAD {
        format!("{}…", slice_utf16(head, LIMIT_HEAD))
    } else {
        head.to_owned()
    };
    Ok(Some(Hit {
        rule: Rule::ParseLimit,
        matched: format!("{error}: {shown}"),
        in_text: false,
    }))
}

/// The context a check starts in: the session's definitions and positional parameters, the rc's definitions, nothing
/// expanded or checked out yet.
fn root_ctx<'a>(
    cwd: &str,
    probe: &'a dyn Probe,
    defs: Rc<RefCell<ShellDefs>>,
    positional: Positional,
    who: &'a Who<'a>,
    seen: Option<&'a Seen<'a>>,
) -> Result<Ctx<'a>, ProbeError> {
    Ok(Ctx {
        protected_pushes: Rc::new(RefCell::new(Vec::new())),
        aliases_written: Rc::new(RefCell::new(BTreeMap::new())),
        branches: Rc::new(RefCell::new(BTreeMap::new())),
        cwd: cwd.to_owned(),
        defs,
        depth: 0,
        expanding: BTreeSet::new(),
        positional,
        probe,
        rc: Rc::new(ShellDefs::from(&probe.shell_defs()?)),
        remotes_written: Rc::new(Cell::new(false)),
        written: Rc::new(RefCell::new(BTreeMap::new())),
        run_text,
        seen,
        who,
        zero: Rc::from("bash"),
    })
}

/// The aliases and functions a shell's own definitions text (`alias -p; declare -f`) declares, none of them run.
/// When the whole text does not parse, it is read one definition at a time: a function or an alias that does not
/// parse is `unreadable`, and the others keep working. Text that is no definition (what an rc's `EXIT` trap or a
/// background job printed into the dump) declares nothing and is skipped.
pub fn collect_defs(text: &str) -> Defs {
    let mut defs = Defs::empty();
    if let Ok(script) = parse(text, ParseLimits::default()) {
        add_defs(&mut defs, script);
        return defs;
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let starts = |from: usize| {
        (from..lines.len())
            .find(|&at| {
                lines
                    .get(at)
                    .is_some_and(|l| alias_name(l).is_some() || function_name(l).is_some())
            })
            .unwrap_or(lines.len())
    };
    let chunk = |range: std::ops::Range<usize>| lines.get(range).unwrap_or_default().join("\n");
    let mut at = 0;
    while let Some(line) = lines.get(at) {
        let next = starts(at + 1);
        let function = function_name(line);
        let Some(name) = function.or_else(|| alias_name(line)) else {
            at = next;
            continue;
        };
        // A definition ends on one of the lines before the next one starts, and what follows it is no definition, so
        // each possible end is tried in turn. `declare -f` closes a body with `}` alone on a line, but one inside a
        // heredoc ends it too soon; an alias's quoted value may span lines.
        let mut failed = None;
        let mut read = None;
        let ends =
            (at + 1..=next).filter(|&end| function.is_none() || lines.get(end - 1) == Some(&"}"));
        for end in ends {
            match parse(&chunk(at..end), ParseLimits::default()) {
                Ok(script) => {
                    read = Some((script, end));
                    break;
                }
                Err(error) => {
                    failed.get_or_insert(error);
                }
            }
        }
        if let Some((script, end)) = read {
            add_defs(&mut defs, script);
            at = end;
        } else {
            let why = failed.map_or_else(|| "its body has no end".to_owned(), |e| e.to_string());
            defs.unreadable.insert(name.to_owned(), why);
            at = next;
        }
    }
    defs
}

/// `alias -p`'s `alias NAME=…` line: the name.
fn alias_name(line: &str) -> Option<&str> {
    let (name, _) = line.strip_prefix("alias ")?.split_once('=')?;
    (!name.is_empty()).then_some(name)
}

/// `declare -f`'s `NAME () ` header line: the name.
fn function_name(line: &str) -> Option<&str> {
    let name = line.trim_end().strip_suffix(" ()")?;
    (!name.is_empty() && !name.contains(char::is_whitespace)).then_some(name)
}

/// The functions and aliases a parsed definitions text declares, into `defs`.
fn add_defs(defs: &mut Defs, script: Script) {
    for (name, body) in script.functions {
        defs.functions.insert(name, body);
    }
    for cmd in &script.commands {
        let words: Vec<String> = cmd
            .words
            .iter()
            .map(|word| {
                word.iter()
                    .map(|segment| match segment {
                        Segment::Lit { text, .. } => text.as_str(),
                        _ => "",
                    })
                    .collect()
            })
            .collect();
        if cmd.in_function.is_none() && words.first().is_some_and(|w| w == "alias") {
            for arg in words.iter().skip(1) {
                if let Some((name, value)) = arg.split_once('=')
                    && !name.is_empty()
                {
                    defs.aliases.insert(name.to_owned(), value.to_owned());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::rules::context::testing::Host;
    use super::{Defs, LIMIT_HEAD, Rule, Standing, Who, check_bash, collect_defs};

    /// A `parse-limit` verdict shows the first line whole up to `LIMIT_HEAD` UTF-16 units, cut with `…` past it.
    #[test]
    fn a_parse_limit_shows_its_first_line_up_to_the_bound() {
        let who = Who::new(Some("Ann"), Some(Standing::new(Some("worker"), false)));
        let matched = |len: usize| {
            let head = format!("echo \"{}", "a".repeat(len - 6));
            let hit = check_bash(&head, "/w", &Host, &mut Defs::empty(), &who, None);
            (head, hit.ok().flatten().map(|hit| (hit.rule, hit.matched)))
        };
        let shown = |hit: Option<(Rule, String)>, tail: &str| {
            hit.is_some_and(|(rule, matched)| rule == Rule::ParseLimit && matched.ends_with(tail))
        };
        let (head, hit) = matched(LIMIT_HEAD);
        assert!(shown(hit.clone(), &format!(": {head}")), "{hit:?}");
        let (head, hit) = matched(LIMIT_HEAD + 1);
        let cut = head.get(..LIMIT_HEAD).unwrap_or_default();
        assert!(shown(hit.clone(), &format!(": {cut}…")), "{hit:?}");
    }

    /// Read one definition at a time, a body line ending in ` ()` is no function header.
    #[test]
    fn a_body_line_ending_in_parentheses_starts_no_definition() {
        let defs = collect_defs("f () \n{ \n    cat <<EOF\n  y ()\nEOF\n\n}\nalias x='\n");
        assert!(defs.functions.contains_key("f"), "{defs:?}");
        assert!(!defs.unreadable.contains_key("f"), "{defs:?}");
    }

    #[test]
    fn collects_aliases_and_functions() {
        let defs = collect_defs("alias gp='git push' ll=ls =x\nf() {\n  alias no=1\n}\n");
        assert_eq!(defs.aliases.get("gp").map(String::as_str), Some("git push"));
        assert_eq!(defs.aliases.get("ll").map(String::as_str), Some("ls"));
        assert_eq!(defs.aliases.len(), 2);
        assert!(defs.functions.contains_key("f"));
    }

    /// An rc's `EXIT` trap prints after `declare -f`; its line is no definition and does not parse, and the dump's
    /// definitions are still read.
    #[test]
    fn skips_what_a_trap_printed_after_the_definitions() {
        let dump = "alias ll='ls -l'\ngp () \n{ \n    git push \"$@\"\n}\nbye, it's late\n";
        let defs = collect_defs(dump);
        assert_eq!(defs.aliases.get("ll").map(String::as_str), Some("ls -l"));
        assert!(defs.functions.contains_key("gp"));
        assert!(defs.unreadable.is_empty(), "{:?}", defs.unreadable);
        let only_aliases = collect_defs("alias ll='ls -l'\nbye, it's late\n");
        assert_eq!(
            only_aliases.aliases.get("ll").map(String::as_str),
            Some("ls -l")
        );
        assert!(only_aliases.unreadable.is_empty());
    }

    /// A heredoc line holding `}` alone does not end the function, even read one definition at a time (the
    /// `select` function, which does not parse, forces that).
    #[test]
    fn reads_a_function_whose_heredoc_holds_a_closing_brace() {
        let dump = "note () \n{ \n    cat <<EOF\na\n}\nEOF\n\n    gh pr merge\n}\npick () \n{ \n    select x in a b;\n    do\n        echo \"$x\";\n    done\n}\n";
        let defs = collect_defs(dump);
        assert_eq!(
            defs.functions.get("note").map(Vec::len),
            Some(2),
            "{:?}",
            defs.functions
        );
        assert!(!defs.unreadable.contains_key("note"));
        assert!(defs.unreadable.contains_key("pick"));
    }

    #[test]
    fn a_lazy_standing_resolves_once() {
        let calls = std::cell::Cell::new(0);
        let resolve = || {
            calls.set(calls.get() + 1);
            Some(Standing::new(Some("lead"), true))
        };
        let who = Who::lazy(Some("Ann"), &resolve);
        assert!(who.main());
        assert!(who.main());
        assert_eq!(calls.get(), 1);
        let worker = Who::new(None, Some(Standing::new(Some("worker"), false)));
        assert!(!worker.main() && worker.is_session());
    }
}
