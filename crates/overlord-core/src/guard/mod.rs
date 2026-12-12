//! The merge guard's checker: whether a command line, or code an eval cell runs, would merge a
//! pull request without a call, push to a protected branch, or (for anyone but the main session) touch another
//! session's merge slot. Pure: every fact
//! about the host — the checkout's branch, git and gh aliases, the shell's rc definitions, a script's text — comes
//! through `Probe`.
//!
//! A command is interpreted, not grepped: assignments, parameters and `$(echo …)` are expanded; wrappers (`env`,
//! `sudo`, `xargs`, `timeout`…) and shells (`bash -c`, `eval`, `source`, a script file, text piped into a shell) are
//! unwrapped; aliases and functions are expanded where they are invoked; `cd` and `git checkout` move the directory
//! and branch later commands see. Then the program and its arguments meet the rule tables in `rules/`. Text that only
//! mentions a command (`echo`, `grep`, a commit message, a heredoc fed to `cat`) is never a match.
//!
//! Left out (removed with the pipeline and the coordinator): the rules `pipeline-push`, `pipeline-pr`,
//! `overlord-coordinator`, `overlord-coordinator-unproven`; `GuardGate`, `PipelineRef`; the probe methods `pipeline`,
//! `sessionRole`, `coordinator`, `heldCoordinators`; `Verdict.detail`; `Who.key`. A probe read may fail
//! (`ProbeError`), where TS let it throw.

pub mod argv;
pub mod builds;
pub mod path;
pub mod rules;
pub mod shell;
pub mod target;
pub mod told;

use crate::json::slice_utf16;
use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::rc::Rc;

use serde::{Deserialize, Serialize};

use self::rules::code::code_verdict;
use self::rules::context::{Check, Ctx, Seen, ShellDefs, Stop, replace_defs};
use self::rules::dispatch::{run_script, run_text};
use self::shell::{ParseLimits, Script, Segment, parse};

/// A guard rule's id, the one a refusal is made under. Of note: `OverlordMainVerb` is
/// `overlord dispatch`, `spawn`, `retire`, `subject reassign` or `session restart|set-model` from any session but the
/// main one; `SessionHostReach` is a session other than the main one naming the session host's socket or overlordd's
/// API token, or calling overlordd's API with a bearer token; `KillPattern` a kill by name or pattern;
/// `ParseLimit` a command the parser could not read: past its bounds, or not parsing at all; `UnparsedMerge` the session's fallback when this checker fails: a raw-text match of the plainest merge
/// forms; `OverlordTool` an `overlord` verb the session has as one of its MCP tools; `GhPrMergeSubject` a called
/// session's squash merge whose `--subject` is missing or no Conventional Commit header; `GhPrMergeMassDeletion` a called
/// session's merge of a head overlordd refuses because its tree deletes the repository, or most of it. `ProcessQueue` is
/// no refusal: it is the queue's reading of a command that starts a build (`builds::launches`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    GhPrMerge,
    GhPrMergeSubject,
    GhPrMergeMassDeletion,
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
}

impl Rule {
    /// The id as the hook's replies spell it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Rule::GhPrMerge => "gh-pr-merge",
            Rule::GhPrMergeSubject => "gh-pr-merge-subject",
            Rule::GhPrMergeMassDeletion => "gh-pr-merge-mass-deletion",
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
        }
    }
}

/// A refusal (TS `Verdict`): the rule's id, and the command as the rule saw it once unwrapped and expanded.
/// `in_text`: it was found in a command substitution inside a double-quoted text argument (`--note "… $(cmd) …"`):
/// bash runs it, so it is refused, but it reads as text the session quoted, never a command it meant. `detail`: what
/// the probe said of this one command, for a rule whose refusal names facts only overlordd knows (the counts of a
/// mass deletion); `None` for every other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub rule: Rule,
    pub matched: String,
    pub in_text: bool,
    pub detail: Option<String>,
}

/// A probe read that failed: the checker cannot decide, and its caller falls back (TS: the probe threw).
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
    /// The URL prefixes git rewrites at `dir`: the value of every `url.<base>.insteadOf` and `url.<base>.pushInsteadOf`.
    fn url_rewrites(&self, dir: &str) -> Result<Vec<String>, ProbeError>;
    fn git_aliases(&self, dir: &str) -> Result<BTreeMap<String, String>, ProbeError>;
    fn gh_aliases(&self) -> Result<BTreeMap<String, String>, ProbeError>;
    /// The aliases and functions the bash tool's rc snapshot gives every command.
    fn shell_defs(&self) -> Result<Defs, ProbeError>;
    /// A file's text, or `None` when it is unreadable, binary or too large.
    fn read_file(&self, path: &str) -> Result<Option<String>, ProbeError>;
    /// The session's own environment variable.
    fn env(&self, name: &str) -> Result<Option<String>, ProbeError>;
    /// The session that owns a merge slot (by slot number, slug, id, or repo and PR): the slot's own session for a
    /// slot number or a repo and PR, the work ticket's session for a slug or an id; `None` when it is not known.
    fn owner(&self, row: &RowRef) -> Result<Option<String>, ProbeError>;
    /// Whether the calling session's merge slot for pull request `pr` of `repo` (`owner/name`) is called and its call
    /// has not expired: the one thing that opens `gh pr merge` to it. Another session's slot, another pull request's,
    /// a slot not called yet or whose call expired answer false.
    fn holds_call(&self, repo: &str, pr: i64) -> Result<bool, ProbeError>;
    /// The GitHub owners whose pull requests land as a squash under a Conventional Commit subject
    /// (`merge.conventional-owners`): `Some` of none when the setting is stored empty, `None` while it is unset.
    fn conventional_owners(&self) -> Result<Option<Vec<String>>, ProbeError>;
    /// The work tree `path` is in, from the nearest existing directory: git's toplevel, `None` when git says it is
    /// not a repository. Any other failure is an `Err`, which the main session policy reads as a checkout.
    fn repo_root(&self, path: &str) -> Result<Option<String>, ProbeError>;
    /// overlord's state directory as the session's environment names it (`OVERLORD_STATE_DIR`, else
    /// `~/.local/state/overlord`).
    fn state_dir(&self) -> Result<String, ProbeError>;
    /// Whether `gh pr merge --admin` may run for pull request `pr` of `repo` (`owner/name`): the workspace's
    /// `merge.admin` level, and the authorisation an ask stored for that pull request or its repository, read at
    /// each check so a grant or a revocation takes effect without a restart. `None` (the default: `on`) refuses it.
    fn admin_merge(&self, _repo: &str, _pr: Option<i64>) -> Result<bool, ProbeError> {
        Ok(false)
    }
    /// Record a `gh pr merge --admin` this check let through, before it runs: the session, repository, pull request and
    /// time go on the ticket's history and the ladder's event log. A check that cannot record refuses nothing (the merge
    /// was authorised); the default records nowhere, as a host with no workspace does.
    fn record_admin_merge(&self, _repo: &str, _pr: i64) -> Result<(), ProbeError> {
        Ok(())
    }
    /// Whether a plain `git push` to `branch` (its short name) of `repo` (`owner/name`) may run: the workspace's
    /// `guard.push` level, and the authorisation an ask stored for that branch and the calling session, read at each
    /// check. The default (`on`) refuses it.
    fn protected_push(&self, _repo: &str, _branch: &str) -> Result<bool, ProbeError> {
        Ok(false)
    }
    /// Record a push to a protected branch this check let through, before it runs, as
    /// [`Probe::record_admin_merge`] does for a merge: it spends an `ask-every-time` yes and lands on the ticket.
    fn record_protected_push(&self, _repo: &str, _branch: &str) -> Result<(), ProbeError> {
        Ok(())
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
    /// The MCP tool a session of `standing` calls in place of `overlord <words…>` (`words` its verb words): `None` when
    /// none of its tools is that verb. The default: none.
    fn overlord_tool(&self, standing: Option<&Standing>, words: &[String]) -> Option<String> {
        let _ = (standing, words);
        None
    }
    /// Why overlordd refuses the called merge of pull request `pr` of `repo` on `head` (its `--match-head-commit`;
    /// `None`: the pull request's head on GitHub now): the head's tree deletes the repository, or most of it, and the
    /// main session did not allow it. `None` when it may merge. A probe that cannot ask refuses with its reason. The
    /// default: none, as a host with no workspace has no call to merge under.
    fn merge_head_refusal(
        &self,
        _repo: &str,
        _pr: i64,
        _head: Option<&str>,
    ) -> Result<Option<String>, ProbeError> {
        Ok(None)
    }
}

/// Definitions a shell keeps: what earlier commands of the session (or its rc) defined.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Defs {
    pub aliases: BTreeMap<String, String>,
    pub functions: BTreeMap<String, Vec<shell::Command>>,
    pub vars: BTreeMap<String, String>,
    /// The shell's positional parameters (`$1`, `"$@"`): `None` until a `set` this checker read gives them, since the
    /// session's shell keeps whatever was set before (TS `Positional.list`).
    pub positional: Option<Vec<String>>,
    /// The identity variables this shell's environment no longer has (`unset`, or a child's `env -u`/`env -i`).
    pub stripped: BTreeSet<String>,
    /// The rc's functions and aliases that do not parse, by name, with why: a call to one is refused, never let
    /// through unread.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unreadable: BTreeMap<String, String>,
}

impl Defs {
    /// TS `emptyDefs`.
    pub fn empty() -> Defs {
        Defs::default()
    }
}

/// A git subcommand a command line runs, as the checker resolved it: global options read, aliases expanded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitCall {
    pub sub: String,
    pub args: Vec<String>,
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
    let mut trace = trace;
    let seen = trace.as_deref_mut().map(Seen::from_trace);
    let check = bash_verdict(command, cwd, probe, session, who, seen.as_ref());
    if let (Some(seen), Some(trace)) = (seen, trace) {
        seen.into_trace(trace);
    }
    bounded(command, check)
}

/// `check_bash`'s check, inside its bounds.
fn bash_verdict(
    command: &str,
    cwd: &str,
    probe: &dyn Probe,
    session: &mut Defs,
    who: &Who<'_>,
    seen: Option<&Seen<'_>>,
) -> Check {
    let defs = Rc::new(RefCell::new(ShellDefs::from(&*session)));
    let mut ctx = root_ctx(cwd, probe, Rc::clone(&defs), who, seen)?;
    let verdict = run_script(&parse(command, ParseLimits::default())?, &mut ctx)?;
    if verdict.is_none() {
        replace_defs(session, &defs.borrow());
        record_spent(&ctx)?;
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
    let check = root_ctx(cwd, probe, defs, who, seen.as_ref())
        .map_err(Stop::from)
        .and_then(|ctx| {
            let verdict = code_verdict(code, &ctx)?;
            if verdict.is_none() {
                record_spent(&ctx)?;
            }
            Ok(verdict)
        });
    if let (Some(seen), Some(trace)) = (seen, trace) {
        seen.into_trace(trace);
    }
    bounded(code, check)
}

/// Record what a command line that passed will run under the user's ladders: its `--admin` merges, then its pushes to a
/// protected branch. A line a later segment refuses, or a scratch evaluation, never gets here: nothing ran, so nothing
/// is recorded and no yes is spent.
fn record_spent(ctx: &Ctx<'_>) -> Result<(), Stop> {
    record_admin_merges(ctx)?;
    record_protected_pushes(ctx)
}

/// Record the `--admin` merges, each pull request once, in the order the line reaches them.
fn record_admin_merges(ctx: &Ctx<'_>) -> Result<(), Stop> {
    let mut seen: Vec<(String, i64)> = Vec::new();
    for (repo, pr) in ctx.admin_merges.borrow().iter() {
        if !seen
            .iter()
            .any(|(r, p)| r.eq_ignore_ascii_case(repo) && p == pr)
        {
            ctx.probe.record_admin_merge(repo, *pr)?;
            seen.push((repo.clone(), *pr));
        }
    }
    Ok(())
}

/// Record the pushes to a protected branch, each branch of each repository once, in the order the line reaches them.
fn record_protected_pushes(ctx: &Ctx<'_>) -> Result<(), Stop> {
    let mut seen: Vec<(String, String)> = Vec::new();
    for (repo, branch) in ctx.protected_pushes.borrow().iter() {
        if !seen
            .iter()
            .any(|(r, b)| r.eq_ignore_ascii_case(repo) && b == branch)
        {
            ctx.probe.record_protected_push(repo, branch)?;
            seen.push((repo.clone(), branch.clone()));
        }
    }
    Ok(())
}

/// The longest first line a `parse-limit` verdict shows, in UTF-16 units.
const LIMIT_HEAD: usize = 200;

/// `check`'s verdict, or `parse-limit` when a parse in it passed its bounds or did not parse, with the reason; a probe
/// read that failed is the `Err`.
fn bounded(text: &str, check: Check) -> Result<Option<Hit>, ProbeError> {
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
        detail: None,
    }))
}

/// The context a check starts in: the session's definitions, the rc's, nothing expanded or checked out yet.
fn root_ctx<'a>(
    cwd: &str,
    probe: &'a dyn Probe,
    defs: Rc<RefCell<ShellDefs>>,
    who: &'a Who<'a>,
    seen: Option<&'a Seen<'a>>,
) -> Result<Ctx<'a>, ProbeError> {
    let positional = Rc::clone(&defs.borrow().positional);
    Ok(Ctx {
        admin_merges: Rc::new(RefCell::new(Vec::new())),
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
        remotes_written: false,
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
