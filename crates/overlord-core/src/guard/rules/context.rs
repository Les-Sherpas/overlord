//! What every rule reads: the interpreter's context, its frames and definitions, and
//! the verdict helpers.
//!
//! A `Clone` of `Ctx` shares every `Rc` cell and copies the plain values (`cwd`, `depth`, `expanding`). What a derived
//! context shares is chosen per cell: what outlives the shell that made it (`written`, `protected_pushes`,
//! `remotes_written`, the trace) is shared by every context of the command line; a context of the same shell
//! ([`deeper`]) shares the rest too (`defs`, `positional`, `branches`, `aliases_written`), and a child process
//! ([`isolated`]) gets its own copy of those, so nothing it does leaks back. The working definitions (`ShellDefs`) keep
//! a function body behind an `Rc`, so a copy never deep-clones a body; `Defs` is their plain form at the API edge. A
//! probe read may fail: every rule returns a `Check`, whose `Stop` carries either a parse past its bounds or the
//! probe's error.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::rc::Rc;
use std::sync::LazyLock;

use regex::Regex;

use crate::guard::path::resolve;
use crate::guard::shell::{Command, LimitKind, ParseError, ParseLimit};
use crate::guard::{Defs, Hit, Policy, Probe, ProbeError, Rule, Run, Trace, Who};
use crate::json::SPACE;

/// `words` as one shell line: each quoted by `shlex` where the shell would split or expand it, joined by spaces. A NUL
/// byte no shell word holds is quoted too (`allow_nul`), so the guard's own parser reads back what it was given.
pub(crate) fn shell_words<'w>(words: impl IntoIterator<Item = &'w str>) -> String {
    // `allow_nul` turns off the one thing `Quoter` refuses: no error is left to handle.
    shlex::Quoter::new()
        .allow_nul(true)
        .join(words)
        .unwrap_or_default()
}

/// `head`, a shell text kept as written, then `args` quoted ([`shell_words`]).
pub(crate) fn shell_line(head: &str, args: &[String]) -> String {
    if args.is_empty() {
        return head.to_owned();
    }
    format!("{head} {}", shell_words(args.iter().map(String::as_str)))
}

/// `head` then `rest`, as one command line's words.
pub(crate) fn prefixed(head: &str, rest: &[String]) -> Vec<String> {
    std::iter::once(head.to_owned())
        .chain(rest.iter().cloned())
        .collect()
}

/// A rule's answer: a refusal, none, or a `Stop` that ends the whole check.
pub type Check = Result<Option<Hit>, Stop>;

/// What one reading of a command answers: `Skipped` when the command is not the reading's (a name that is no alias,
/// no function, no wrapper), so the next reading takes it; else the verdict of what it runs, none when that passes.
#[derive(Debug)]
pub(crate) enum Reading {
    Skipped,
    Verdict(Option<Hit>),
}

/// What ends a check before any rule answers: a text the guard could not read, past its parse bounds or not parsing
/// (the `parse-limit` verdict), or a probe read that failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    Parse(ParseError),
    Probe(ProbeError),
}

impl From<ParseError> for Stop {
    fn from(error: ParseError) -> Stop {
        Stop::Parse(error)
    }
}

impl From<ProbeError> for Stop {
    fn from(error: ProbeError) -> Stop {
        Stop::Probe(error)
    }
}

pub(crate) const PROTECTED: [&str; 2] = ["main", "master"];
/// What a session is, as overlord's start gave it (`agentEnv`): setting or unsetting one of these for a command is
/// how it would pass for another session or workspace (the main session's `requireMain`, the key a verb
/// acts on).
pub(crate) const IDENTITY: [&str; 4] = [
    "OVERLORD_SESSION",
    "OVERLORD_PROFILE",
    "OVERLORD_MAIN",
    "OVERLORD_KEY",
];

/// The variables that hand git config the guard never reads: a push run under one may send other refs, or to
/// another remote, than the repository's config on disk says. Setting one for any command, or exporting it, is
/// refused; a push is refused while the session's environment holds one. `GIT_CONFIG_KEY_<n>`/`GIT_CONFIG_VALUE_<n>`
/// count too ([`GIT_CONFIG_ENV_PREFIXES`], [`injects_git_config`]); git reads them only under `GIT_CONFIG_COUNT`, so a
/// push checks that one.
pub(crate) const GIT_CONFIG_ENV: [&str; 8] = [
    "GIT_CONFIG_COUNT",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_GLOBAL",
    "GIT_CONFIG_SYSTEM",
    "GIT_CONFIG_NOSYSTEM",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
];

/// The prefixes of the numbered variables `GIT_CONFIG_COUNT` makes git read: `GIT_CONFIG_KEY_<n>`, `GIT_CONFIG_VALUE_<n>`.
pub(crate) const GIT_CONFIG_ENV_PREFIXES: [&str; 2] = ["GIT_CONFIG_KEY_", "GIT_CONFIG_VALUE_"];

/// Whether the variable `name` hands git config: one of [`GIT_CONFIG_ENV`], or one starting with a
/// [`GIT_CONFIG_ENV_PREFIXES`].
pub(crate) fn injects_git_config(name: &str) -> bool {
    GIT_CONFIG_ENV.contains(&name)
        || GIT_CONFIG_ENV_PREFIXES
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

/// The variables that move where git or gh read their config, hooks, templates or programs: set to anything but the
/// session's own value, git's and gh's config is no longer the one the guard reads. Refused like [`GIT_CONFIG_ENV`]
/// (`git-config-injected`), but only for a value that differs from the session's own (`HOME="$HOME"` stays).
pub(crate) const GIT_RELOCATE_ENV: [&str; 6] = [
    "HOME",
    "XDG_CONFIG_HOME",
    "GIT_EXEC_PATH",
    "GIT_TEMPLATE_DIR",
    "GH_CONFIG_DIR",
    "GH_HOST",
];

/// Whether the variable `name` relocates git's or gh's config ([`GIT_RELOCATE_ENV`]).
pub(crate) fn relocates_git(name: &str) -> bool {
    GIT_RELOCATE_ENV.contains(&name)
}

/// The variables whose value is a command line git, gh or ssh runs (`sh -c VALUE`, or a program path): the value is
/// checked as a command the same line runs (`GIT_PAGER='sh -c "gh pr merge 1"' git log` is `gh-pr-merge`).
pub(crate) const COMMAND_ENV: [&str; 16] = [
    "GIT_SSH_COMMAND",
    "GIT_SSH",
    "GIT_PROXY_COMMAND",
    "GIT_ASKPASS",
    "SSH_ASKPASS",
    "GIT_EXTERNAL_DIFF",
    "GIT_PAGER",
    "PAGER",
    "GH_PAGER",
    "GIT_EDITOR",
    "GIT_SEQUENCE_EDITOR",
    "EDITOR",
    "VISUAL",
    "GH_EDITOR",
    "GH_BROWSER",
    "BROWSER",
];

pub(crate) const MAX_DEPTH: usize = 8;
/// What a command substitution this checker cannot evaluate expands to.
pub(crate) const OPAQUE: &str = "\u{0}";
/// What output a PID finder produced expands to, through substitutions, assignments, loops, `read` and pipes: still
/// opaque (it holds `OPAQUE`), and a `kill` of it is a kill by pattern.
pub(crate) const FOUND: &str = "\u{0}found\u{0}";

/// A frame's positional parameters: `None` when unknown. Shared by the contexts of one frame, so a `set` in it is
/// seen by all of them. The list is an `Rc`: `source` tells a list its file's `set` or `shift` replaced from the one
/// it gave by identity (`Rc::ptr_eq`).
pub type Positional = Rc<RefCell<Option<Rc<[String]>>>>;

/// The definitions a shell keeps as the interpreter runs: `Defs` with each function body shared. The positional
/// parameters are not here: they belong to a frame ([`Ctx::positional`]).
#[derive(Clone, Debug, Default)]
pub struct ShellDefs {
    pub aliases: BTreeMap<String, String>,
    pub functions: BTreeMap<String, Rc<Vec<Command>>>,
    pub vars: BTreeMap<String, String>,
    pub stripped: BTreeSet<String>,
    /// The rc's definitions that do not parse, with why (`Defs::unreadable`).
    pub unreadable: BTreeMap<String, String>,
}

impl From<&Defs> for ShellDefs {
    /// A working copy of a plain `Defs`: the session's, or the rc's.
    fn from(d: &Defs) -> ShellDefs {
        ShellDefs {
            aliases: d.aliases.clone(),
            functions: d
                .functions
                .iter()
                .map(|(name, body)| (name.clone(), Rc::new(body.clone())))
                .collect(),
            vars: d.vars.clone(),
            stripped: d.stripped.clone(),
            unreadable: d.unreadable.clone(),
        }
    }
}

/// A definition by its kind and name: one name may be a shell alias, a function, a git alias and a gh alias at once,
/// each its own definition.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DefKey {
    ShellAlias(String),
    Function(String),
    GitAlias(String),
    GhAlias(String),
}

/// The interpreter's context.
#[derive(Clone)]
pub struct Ctx<'a> {
    pub cwd: String,
    pub probe: &'a dyn Probe,
    pub who: &'a Who<'a>,
    pub defs: Rc<RefCell<ShellDefs>>,
    pub rc: Rc<ShellDefs>,
    /// The current frame's positional parameters: the session's at top level, a function call's or a script's own.
    pub positional: Positional,
    /// The branch each directory is on once this command's own `git checkout`s ran.
    pub branches: Rc<RefCell<BTreeMap<String, Option<String>>>>,
    /// The git and gh aliases this command line wrote before the call that reads them, by [`DefKey::GitAlias`] and
    /// [`DefKey::GhAlias`]: the host's own config does not hold them yet.
    pub aliases_written: Rc<RefCell<BTreeMap<DefKey, String>>>,
    /// The files this command line wrote, by absolute path: `Some(text)` when the writer is an `echo`, `printf` or
    /// `cat` of known text, `None` for any other writer (an append, `cp`, `curl -o`, `tee`…). Files outlive the shell
    /// that wrote them, so every context of the line, a child process's included, shares one map.
    pub written: Rc<RefCell<BTreeMap<String, Option<String>>>>,
    /// The pushes to a protected branch (`repo`, branch) this command line would make, in the order it makes them:
    /// recorded once the whole line passes, never before a later segment could still refuse it. A child process shares
    /// the line's queue; a scratch evaluation (an alias being defined) owns one nobody reads.
    pub protected_pushes: Rc<RefCell<Vec<(String, String)>>>,
    /// What `$0` is: `bash` at top level, a shell's script path or the name `bash -c TEXT NAME` gives.
    pub zero: Rc<str>,
    pub depth: usize,
    /// Aliases and functions being expanded: one never expands inside itself.
    pub expanding: BTreeSet<DefKey>,
    /// Where each run is recorded and the policy that reads it; `None` when nothing records, as in the Guard.
    pub seen: Option<&'a Seen<'a>>,
    /// A `git config` or `git remote` write already ran on this command line, so the URLs `Probe` reads may be the
    /// ones it is about to replace: a scratch-repository push cannot be told from a real one after that. The write
    /// lands in a config file, which outlives the shell that made it, so every context of the line shares the flag:
    /// an `eval`, a `bash -c` child and a `!` alias's shell included.
    pub remotes_written: Rc<Cell<bool>>,
    /// The interpreter's own reading of shell text, for a rule that finds a command line inside another (an alias, a
    /// `!` alias, a process call in code): through the context, so no rule module names the interpreter.
    pub run_text: fn(&str, &Ctx<'_>) -> Check,
}

impl Ctx<'_> {
    /// Whether `rule` refuses anything for this caller now ([`Probe::rule_applies`]): off, its check is skipped as if
    /// the rule did not exist.
    pub fn applies(&self, rule: Rule) -> bool {
        self.probe.rule_applies(rule)
    }

    /// `verdict`, unless its rule does not apply ([`Ctx::applies`]).
    pub fn applied(&self, verdict: Option<Hit>) -> Option<Hit> {
        verdict.filter(|hit| self.applies(hit.rule))
    }
}

impl fmt::Debug for Ctx<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ctx")
            .field("cwd", &self.cwd)
            .field("who", &self.who)
            .field("defs", &self.defs)
            .field("positional", &self.positional)
            .field("branches", &self.branches)
            .field("aliases_written", &self.aliases_written)
            .field("zero", &self.zero)
            .field("depth", &self.depth)
            .field("expanding", &self.expanding)
            .field("seen", &self.seen)
            .field("remotes_written", &self.remotes_written)
            .finish_non_exhaustive()
    }
}

/// A `Trace` as the contexts of one check share it: the runs so far, and the policy that
/// reads each.
pub struct Seen<'a> {
    pub runs: RefCell<Vec<Run>>,
    pub policy: Option<&'a Policy<'a>>,
}

impl<'a> Seen<'a> {
    /// A trace to record into: its runs so far and its policy.
    pub(crate) fn from_trace(trace: &mut Trace<'a>) -> Seen<'a> {
        Seen {
            runs: RefCell::new(std::mem::take(&mut trace.runs)),
            policy: trace.policy,
        }
    }

    /// The runs recorded, handed back to the trace they came from.
    pub(crate) fn into_trace(self, trace: &mut Trace<'a>) {
        trace.runs = self.runs.into_inner();
    }
}

impl fmt::Debug for Seen<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Seen")
            .field("runs", &self.runs)
            .finish_non_exhaustive()
    }
}

/// A frame's positional parameters, from the plain list `Defs` keeps.
pub(crate) fn positional_of(d: &Defs) -> Positional {
    Rc::new(RefCell::new(d.positional.as_deref().map(Rc::from)))
}

/// The session's definitions become the working copy's, and its positional parameters the root frame's
/// (`positional`), after a command passed.
pub(crate) fn replace_defs(into: &mut Defs, from: &ShellDefs, positional: &Positional) {
    into.aliases.clone_from(&from.aliases);
    into.functions = from
        .functions
        .iter()
        .map(|(name, body)| (name.clone(), body.as_ref().clone()))
        .collect();
    into.vars.clone_from(&from.vars);
    into.positional = positional.borrow().as_deref().map(<[String]>::to_vec);
    into.stripped.clone_from(&from.stripped);
}

/// A context nested past `MAX_DEPTH` stops the check as a parse past its bounds does: what lies deeper is never read,
/// so it is never let through.
pub(crate) fn within_depth(ctx: &Ctx<'_>) -> Result<(), Stop> {
    if ctx.depth > MAX_DEPTH {
        return Err(Stop::Parse(ParseError::Limit(ParseLimit {
            limit: LimitKind::Depth,
            bound: u64::try_from(MAX_DEPTH).unwrap_or(u64::MAX),
        })));
    }
    Ok(())
}

/// A context one level deeper, in the same shell (an alias, `eval`, `source`), optionally marking `name` as being
/// expanded; `positional` gives it its own positional parameters, as a function call has.
pub(crate) fn deeper<'a>(
    ctx: &Ctx<'a>,
    name: Option<DefKey>,
    positional: Option<Vec<String>>,
) -> Ctx<'a> {
    let mut expanding = ctx.expanding.clone();
    if let Some(name) = name {
        expanding.insert(name);
    }
    Ctx {
        depth: ctx.depth + 1,
        expanding,
        positional: positional.map_or_else(
            || Rc::clone(&ctx.positional),
            |list| Rc::new(RefCell::new(Some(Rc::from(list)))),
        ),
        ..ctx.clone()
    }
}

/// What a child process's positional parameters are.
#[derive(Clone, Debug)]
pub enum ChildPositional {
    /// The parent's, as they are now.
    Inherit,
    /// Not known.
    Unknown,
    /// These.
    Set(Vec<String>),
}

/// A child process's context: its own copy of the definitions and positional parameters, so nothing it does leaks
/// back.
pub fn isolated<'a>(ctx: &Ctx<'a>, positional: ChildPositional) -> Ctx<'a> {
    let positional = match positional {
        ChildPositional::Set(list) => Some(Rc::from(list)),
        ChildPositional::Unknown => None,
        ChildPositional::Inherit => ctx.positional.borrow().clone(),
    };
    Ctx {
        branches: Rc::new(RefCell::new(ctx.branches.borrow().clone())),
        aliases_written: Rc::new(RefCell::new(ctx.aliases_written.borrow().clone())),
        defs: Rc::new(RefCell::new(ctx.defs.borrow().clone())),
        depth: ctx.depth + 1,
        positional: Rc::new(RefCell::new(positional)),
        ..ctx.clone()
    }
}

/// A scratch evaluation's context (an alias being defined): isolated like a child process, recording no run, and owning
/// a protected-push queue nobody reads, so a push it would make spends no `guard.push` yes.
pub fn scratch<'a>(ctx: &Ctx<'a>) -> Ctx<'a> {
    Ctx {
        seen: None,
        protected_pushes: Rc::new(RefCell::new(Vec::new())),
        ..isolated(ctx, ChildPositional::Unknown)
    }
}

/// Record a run the interpreter is about to make; a policy's verdict on it refuses the call, and so the rest.
pub fn record(ctx: &Ctx<'_>, run: Run) -> Option<Hit> {
    let seen = ctx.seen?;
    let verdict = seen.policy.and_then(|policy| policy(&run));
    seen.runs.borrow_mut().push(run);
    verdict
}

#[expect(
    clippy::expect_used,
    reason = "constant patterns: the guard's unit and rules tests compile every one, so a bad edit fails them, never a user"
)]
pub(crate) fn compile(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a guard pattern compiles")
}

/// A URL is not a path: `cwd` resolves only a path. A launcher's URL argument (`launchers.rs`) is told by it.
pub(crate) static SCHEME: LazyLock<Regex> =
    LazyLock::new(|| compile(r"^[A-Za-z][A-Za-z0-9+.-]*://"));

/// A run's absolute path: a URL stands as it is, a relative path meets the directory the command runs in.
pub(crate) fn guard_path(cwd: &str, path: &str) -> String {
    if SCHEME.is_match(path) {
        path.to_owned()
    } else {
        resolve(cwd, path)
    }
}

/// `ASSIGNMENT`, `^([A-Za-z_][A-Za-z0-9_]*)\+?=(.*)$` (`s`): a word that assigns a variable, as `(name, value)`.
pub fn assignment(word: &str) -> Option<(String, String)> {
    let mut chars = word.char_indices();
    let (_, first) = chars.next()?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    let end = word
        .char_indices()
        .find(|(_, c)| !(c.is_ascii_alphanumeric() || *c == '_'))
        .map_or(word.len(), |(at, _)| at);
    let (name, rest) = word.split_at(end);
    let value = rest.strip_prefix("+=").or_else(|| rest.strip_prefix('='))?;
    Some((name.to_owned(), value.to_owned()))
}

pub fn hit(rule: Rule, words: &[String]) -> Hit {
    Hit {
        rule,
        matched: words.join(" "),
        in_text: false,
    }
}

/// Whether the caller is a documentalist session: it produces artifacts and never opens the delivery cycle.
pub fn documentalist(who: &crate::guard::Who<'_>) -> bool {
    who.standing()
        .and_then(|s| s.profile.as_deref())
        .is_some_and(|p| p == "documentalist")
}

/// Whether the caller is the orchestrator: it calls slots, and pushes only the renumber a land asks of it.
pub fn orchestrator(who: &crate::guard::Who<'_>) -> bool {
    who.standing()
        .and_then(|s| s.profile.as_deref())
        .is_some_and(|p| p == "orchestrator")
}

/// JS `\s+`.
pub static SPACES: LazyLock<Regex> = LazyLock::new(|| compile(&format!("[{SPACE}]+")));
pub(crate) static SHORT_FLAGS: LazyLock<Regex> = LazyLock::new(|| compile("^-[A-Za-z]+$"));

pub(crate) static HEADS_PREFIX: LazyLock<Regex> = LazyLock::new(|| compile("^(?:refs/)?heads/"));
/// `REMOTE_NAME`, `^[\w.-]+$`.
static REMOTE_NAME: LazyLock<Regex> = LazyLock::new(|| compile("^[A-Za-z0-9_.-]+$"));

/// Whether `ref_` (a branch name or `refs/heads/…`) is protected on `remote`.
pub(crate) fn is_protected(ref_: &str, ctx: &Ctx<'_>, remote: Option<&str>) -> Result<bool, Stop> {
    let name = HEADS_PREFIX.replace(ref_, "");
    if PROTECTED.contains(&name.as_ref()) {
        return Ok(true);
    }
    let Some(remote) = remote.filter(|r| REMOTE_NAME.is_match(r)) else {
        return Ok(false);
    };
    Ok(ctx.probe.default_branch(&ctx.cwd, remote)?.as_deref() == Some(name.as_ref()))
}

/// Whether the session's shell holds one of [`GIT_CONFIG_ENV`]: a variable this checker saw it set, or one of its
/// environment.
pub(crate) fn holds_git_config(ctx: &Ctx<'_>) -> Result<bool, Stop> {
    for name in GIT_CONFIG_ENV {
        if ctx.defs.borrow().vars.contains_key(name) || ctx.probe.env(name)?.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn current_branch(ctx: &Ctx<'_>) -> Result<Option<String>, Stop> {
    if let Some(branch) = ctx.branches.borrow().get(&ctx.cwd) {
        return Ok(branch.clone());
    }
    Ok(ctx.probe.branch(&ctx.cwd)?)
}

/// A probe and a context for the rule modules' unit tests; the end-to-end cases are the rules test's.
#[cfg(test)]
pub(crate) mod testing {
    use std::cell::{Cell, RefCell};
    use std::collections::{BTreeMap, BTreeSet};
    use std::rc::Rc;

    use super::{Check, Ctx, ShellDefs};
    use crate::guard::{Defs, Probe, ProbeError, RepoForm, RowRef, Who};

    /// One checkout on `feat`, `origin`'s default `main`, `HOME` and the state directory under `/home/ann`.
    #[derive(Debug)]
    pub struct Host;

    impl Probe for Host {
        fn branch(&self, _dir: &str) -> Result<Option<String>, ProbeError> {
            Ok(Some("feat".to_owned()))
        }
        fn default_branch(&self, _dir: &str, _remote: &str) -> Result<Option<String>, ProbeError> {
            Ok(Some("main".to_owned()))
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
        fn git_aliases(&self, _dir: &str) -> Result<BTreeMap<String, String>, ProbeError> {
            Ok(BTreeMap::new())
        }
        fn gh_aliases(&self) -> Result<BTreeMap<String, String>, ProbeError> {
            Ok(BTreeMap::new())
        }
        fn shell_defs(&self) -> Result<Defs, ProbeError> {
            Ok(Defs::empty())
        }
        fn read_file(&self, _path: &str) -> Result<Option<String>, ProbeError> {
            Ok(None)
        }
        fn env(&self, name: &str) -> Result<Option<String>, ProbeError> {
            Ok((name == "HOME").then(|| "/home/ann".to_owned()))
        }
        fn owner(&self, _row: &RowRef) -> Result<Option<String>, ProbeError> {
            Ok(None)
        }
        fn repo_root(&self, _path: &str) -> Result<Option<String>, ProbeError> {
            Ok(None)
        }
        fn state_dir(&self) -> Result<String, ProbeError> {
            Ok("/home/ann/.local/state/overlord".to_owned())
        }
        fn physical_path(&self, path: &str) -> Result<String, ProbeError> {
            Ok(path.to_owned())
        }
        fn repo_form(&self, _dir: &str) -> Result<RepoForm, ProbeError> {
            Ok(RepoForm::None)
        }
        fn known_remote_paths(&self) -> Result<Vec<String>, ProbeError> {
            Ok(Vec::new())
        }
    }

    /// A root context at `/w` with empty definitions, recording nothing.
    pub(crate) fn ctx_for<'a>(
        probe: &'a dyn Probe,
        who: &'a Who<'a>,
        run_text: fn(&str, &Ctx<'_>) -> Check,
    ) -> Ctx<'a> {
        let defs = Rc::new(RefCell::new(ShellDefs::default()));
        let positional = Rc::new(RefCell::new(None));
        Ctx {
            cwd: "/w".to_owned(),
            probe,
            who,
            defs,
            rc: Rc::new(ShellDefs::default()),
            positional,
            branches: Rc::new(RefCell::new(BTreeMap::new())),
            aliases_written: Rc::new(RefCell::new(BTreeMap::new())),
            written: Rc::new(RefCell::new(BTreeMap::new())),
            protected_pushes: Rc::new(RefCell::new(Vec::new())),
            zero: Rc::from("bash"),
            depth: 0,
            expanding: BTreeSet::new(),
            seen: None,
            remotes_written: Rc::new(Cell::new(false)),
            run_text,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{assignment, guard_path};

    // TS ASSIGNMENT.exec: "A_1=x=y" → ["A_1", "x=y"]; "a+=b" → ["a", "b"]; "1a=b", "a-b=c", "=x" → null.
    #[test]
    fn reads_an_assignment_as_ts_does() {
        assert_eq!(
            assignment("A_1=x=y"),
            Some(("A_1".to_owned(), "x=y".to_owned()))
        );
        assert_eq!(assignment("a+=b"), Some(("a".to_owned(), "b".to_owned())));
        assert_eq!(
            assignment("a=\nb"),
            Some(("a".to_owned(), "\nb".to_owned()))
        );
        assert_eq!(assignment("1a=b"), None);
        assert_eq!(assignment("a-b=c"), None);
        assert_eq!(assignment("=x"), None);
        assert_eq!(assignment("a++=b"), None);
    }

    #[test]
    fn a_url_stays_a_url() {
        assert_eq!(guard_path("/w", "local://x.md"), "local://x.md");
        assert_eq!(guard_path("/w", "../y"), "/y");
    }
}
