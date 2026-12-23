//! The merge guard as one session runs it: who the session is, the verdict on one tool call,
//! and the text the session reads in its place.
//!
//! Who: the session's own environment, which a tool call cannot change: `OVERLORD_SESSION`, `OVERLORD_PROFILE`,
//! `OVERLORD_MAIN` and `OVERLORD_KEY` from overlord's start. A name or a profile makes the session guarded; neither
//! (the user's own sessions, overlordd) and nothing is checked.
//!
//! Not ported: the coordinator and pipeline probes (layer 09 Deviation 2), `reason`'s pipeline and coordinator texts
//! (Deviation 3).

use std::cell::RefCell;
use std::fmt;
use std::path::PathBuf;
use std::sync::LazyLock;

use overlord_core::Env;
use overlord_core::exec::{Call, Exec};
use overlord_core::guard::rules::overlord::verb_words;
use overlord_core::guard::rules::tools::tool_verdict;
use overlord_core::guard::told::main_verb_told;
use overlord_core::guard::{
    Defs, Hit, Probe, ProbeError, Rule, Standing, Who, check_bash, check_code,
};
use overlord_core::json::SPACE;
use overlord_core::redact::redact;
use overlord_core::state::live_state_dir;
use regex::Regex;
use serde_json::Value;

use super::check::StandingMemo;
use crate::cli::tools::{tool_for, tool_name};
use crate::profile::Profile;
use crate::profile::Role;

/// The session's identity: its name, its standing and its workspace key, each as its environment names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub session: Option<String>,
    /// `OVERLORD_PROFILE` (empty for a bare session) and `OVERLORD_MAIN`; none when `OVERLORD_PROFILE` is unset.
    pub standing: Option<Standing>,
    pub key: Option<String>,
}

/// The session's identity, or none when nothing names it a session overlord started.
pub fn identity(env: &Env) -> Option<Identity> {
    let session = env.get("OVERLORD_SESSION").map(str::to_owned);
    let standing = env.raw("OVERLORD_PROFILE").map(|profile| {
        Standing::new(
            Some(profile).filter(|p| !p.is_empty()),
            env.get("OVERLORD_MAIN") == Some("1"),
        )
    });
    if session.is_none()
        && standing
            .as_ref()
            .is_none_or(|s| s.profile.is_none() && !s.main)
    {
        return None;
    }
    Some(Identity {
        session,
        standing,
        key: env.get("OVERLORD_KEY").map(str::to_owned),
    })
}

/// The tool set of a session of `standing`: the main session's, a standing profile's, else a worker's.
pub fn role_of(standing: Option<&Standing>) -> Role {
    Role::of(standing.map(|s| {
        let profile = s.profile.as_deref().and_then(Profile::parse);
        (profile.unwrap_or(Profile::Worker), s.main)
    }))
}

/// The state dir: `OVERLORD_STATE_DIR` as set (an empty value stays), else `~/.local/state/overlord`.
pub fn state_dir(env: &Env) -> PathBuf {
    match env.raw("OVERLORD_STATE_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => live_state_dir(env),
    }
}

/// The workspace's main session, as overlordd answers ([`super::facts`]); `None` when unreachable or the workspace is unknown.
fn main_of(env: &Env, key: &str) -> Option<String> {
    super::facts::fetch(env, key, None).and_then(|facts| facts.main)
}

/// The supported read for host diagnostics in every workspace role.
pub(crate) const LAUNCH_STORE_TOLD: &str = "The session host's restore store is private launch state. Use `overlord api get /sessions/<name>/status` for one session, or `overlord_status` for the workspace when your role has it. Neither exposes the launch environment.";

/// A direct `jq` diagnostic remains blocked when its input operands cannot be checked.
pub(crate) const LAUNCH_STORE_CHECKER_UNAVAILABLE: &str = "overlord guard: refused before it ran (rule `session-host-reach`)\nThe checker is unavailable and cannot verify this jq diagnostic's input paths. Retry once the checker answers. For host metadata, use `overlord api get /sessions/<name>/status`.";

/// First simple shell command, stopping at an unquoted pipeline or list separator. Mirrored by the extension fallback.
static FIRST_DIAGNOSTIC_COMMAND: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#"^(?:[^'"\\|;&\n]|\\[\s\S]|'[^']*'|"(?:[^"\\]|\\[\s\S])*")*"#));

/// The tool input field that holds the text the fallback reads.
fn fallback_field(tool: &str) -> Option<&'static str> {
    match tool {
        "bash" | "run_process" => Some("command"),
        "eval" => Some("code"),
        _ => None,
    }
}

/// The plainest merge forms, one line at a time: what the fallback refuses when the checker cannot read a command.
static PLAIN_MERGE: LazyLock<Regex> = LazyLock::new(|| {
    // JS `\s` and `\S` as `core::redact` spells them: the `SPACE` class and its complement.
    let (space, not_space) = (format!("[{SPACE}]"), format!("[^{SPACE}]"));
    pattern(&format!(
        r"(?-u:\b)gh{space}+pr{space}+merge(?-u:\b)|(?-u:\b)pulls/{not_space}*/merge(?-u:\b)|(?-u:\b)git(?-u:\b).*(?-u:\b)push(?-u:\b).*(?-u:\b)(?:main|master)(?-u:\b)"
    ))
});

/// A word naming a program the guard reads (git, gh, hub, the HTTP clients, overlord), anywhere in a line: what a
/// non-main session's call waits on while the checker cannot answer.
static GUARDED_WORD: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?-u:\b)(?:git|gh|hub|curl|wget|http|https|xh|xhs|overlord)(?-u:\b)")
});

/// A constant pattern, compiled once; its test in this module proves it compiles.
fn pattern(source: &str) -> Regex {
    #[expect(
        clippy::expect_used,
        reason = "constant patterns, each compiled by this module's tests"
    )]
    Regex::new(source).expect("a constant pattern compiles")
}

/// The session's guard for one run: its identity, the environment, the host probe, the shell's definitions and the
/// resolved standing, which live in the session state the caller chains between calls.
pub struct Guard<'a> {
    id: &'a Identity,
    env: &'a Env,
    exec: &'a dyn Exec,
    probe: &'a dyn Probe,
    defs: &'a RefCell<Defs>,
    standing: &'a RefCell<Option<StandingMemo>>,
}

impl fmt::Debug for Guard<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Guard")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl<'a> Guard<'a> {
    pub fn new(
        id: &'a Identity,
        env: &'a Env,
        exec: &'a dyn Exec,
        probe: &'a dyn Probe,
        defs: &'a RefCell<Defs>,
        standing: &'a RefCell<Option<StandingMemo>>,
    ) -> Guard<'a> {
        Guard {
            id,
            env,
            exec,
            probe,
            defs,
            standing,
        }
    }

    /// The caller's standing, resolved once per session (`resolve_profile`): the workspace's own main session row
    /// wins, else `OVERLORD_PROFILE`/`OVERLORD_MAIN`, else `overlord whoami`'s `profile` and `main`.
    pub fn standing(&self) -> Option<Standing> {
        if let Some(memo) = self.standing.borrow().as_ref() {
            return memo.standing.clone();
        }
        let standing = self.resolve_profile();
        *self.standing.borrow_mut() = Some(StandingMemo {
            standing: standing.clone(),
        });
        standing
    }

    fn resolve_profile(&self) -> Option<Standing> {
        if let (Some(session), Some(key)) = (&self.id.session, &self.id.key)
            && main_of(self.env, key).as_deref() == Some(session.as_str())
        {
            return Some(Standing::new(Some(Profile::Lead.name()), true));
        }
        if let Some(standing) = &self.id.standing {
            return Some(standing.clone());
        }
        let mut argv = vec!["overlord".to_owned(), "whoami".to_owned()];
        if let Some(key) = &self.id.key {
            argv.extend(["--project".to_owned(), key.clone()]);
        }
        let ran = self
            .exec
            .run(&Call::new(argv).timeout(super::PROBE_TIMEOUT));
        if ran.code != 0 {
            return None;
        }
        let answer = serde_json::from_str::<Value>(&ran.out).ok()?;
        Some(Standing::new(
            answer.get("profile").and_then(Value::as_str),
            answer.get("main").and_then(Value::as_bool) == Some(true),
        ))
    }

    /// The verdict on one tool call at `cwd`: `None` lets it run. A probe read that fails is the
    /// `Err`, which the caller answers with [`Guard::fallback`].
    pub fn check(&self, tool: &str, input: &Value, cwd: &str) -> Result<Option<Hit>, ProbeError> {
        let resolve = || self.standing();
        let who = Who::lazy(self.id.session.as_deref(), &resolve);
        let field = |name: &str| input.as_object().and_then(|o| o.get(name));
        let unread = |what: &str| {
            Ok(
                (!who.main() && self.probe.rule_applies(Rule::ParseLimit)).then(|| Hit {
                    rule: Rule::ParseLimit,
                    matched: format!("{tool} with no {what} the guard can read"),
                    in_text: false,
                }),
            )
        };
        match tool {
            "bash" | "run_process" => {
                let Some(command) = field("command").and_then(Value::as_str) else {
                    return unread("command");
                };
                let dir = field("cwd").and_then(Value::as_str).map_or_else(
                    || cwd.to_owned(),
                    |d| overlord_core::guard::path::resolve(cwd, d),
                );
                let mut defs = self.defs.borrow_mut();
                check_bash(command, &dir, self.probe, &mut defs, &who, None)
            }
            "eval" => {
                let Some(code) = field("code").and_then(Value::as_str) else {
                    return unread("code");
                };
                let defs = self.defs.borrow();
                check_code(code, cwd, self.probe, &defs, &who, None)
            }
            _ => {
                let Some(object) = input.as_object() else {
                    return Ok(None);
                };
                if let Some(hit) = tool_verdict(tool, object, cwd, self.probe, &who)? {
                    return Ok(Some(hit));
                }
                Ok(None)
            }
        }
    }

    /// On probe failure, keep structured path denials and conservatively block direct `jq` diagnostics that name the store.
    pub(crate) fn fallback_launch_store(
        &self,
        tool: &str,
        input: &Value,
        cwd: &str,
    ) -> Option<Hit> {
        if tool.starts_with("mcp__") {
            return None;
        }
        let fields = input.as_object()?;
        let diagnostic = matches!(tool, "bash" | "run_process");
        if tool == "eval" {
            return None;
        }
        let text = fields
            .get(if diagnostic { "command" } else { "path" })?
            .as_str()?;
        if diagnostic
            && text
                .split_ascii_whitespace()
                .next()
                .is_none_or(|program| overlord_core::guard::path::basename(program) != "jq")
        {
            return None;
        }
        let dir = fields
            .get("cwd")
            .and_then(Value::as_str)
            .map(|d| overlord_core::guard::path::resolve(cwd, d));
        let operands = if diagnostic {
            FIRST_DIAGNOSTIC_COMMAND.find(text.trim_start())?.as_str()
        } else {
            text
        };
        let paths = operands.split(|c: char| {
            if diagnostic {
                c.is_whitespace() || "'\"`()<>;|&,".contains(c)
            } else {
                c == ';'
            }
        });
        let paths = paths.map(|word| word.trim().split(':').next().unwrap_or(word));
        overlord_core::guard::rules::channels::launch_store_paths(
            paths,
            dir.as_deref().unwrap_or(cwd),
            self.probe,
        )
        .ok()
        .flatten()
    }

    /// The verdict when [`Guard::check`] failed: a raw-text match of the plainest merge forms, one line at a time, for
    /// every session; for any session but the main one (`standing` not main, or unknown), also any call whose text
    /// names a guarded program ([`GUARDED_WORD`]): the checker could not read it, so it does not run.
    pub fn fallback(tool: &str, input: &Value, standing: Option<&Standing>) -> Option<Hit> {
        let text = input.as_object()?.get(fallback_field(tool)?)?.as_str()?;
        if let Some(line) = text.split('\n').find(|l| PLAIN_MERGE.is_match(l)) {
            return Some(Hit {
                rule: Rule::UnparsedMerge,
                matched: line.trim().to_owned(),
                in_text: false,
            });
        }
        if standing.is_some_and(|s| s.main) {
            return None;
        }
        let line = text.split('\n').find(|l| GUARDED_WORD.is_match(l))?;
        Some(Hit {
            rule: Rule::GuardUnavailable,
            matched: line.trim().to_owned(),
            in_text: false,
        })
    }
}

/// Why no session merges a pull request (`gh pr merge`, `--admin` included, and the merge API), for every session.
pub(crate) const MERGE_TOLD: &str = "No session merges a pull request: overlord lands it. A worker pushes until its head is green and ends its turn: overlord reviews each head itself and marks its merge slot ready once the newest review on the head left no finding open and the head is green, and once the orchestrator calls the slot, overlord lands it itself: it brings it up to date with its base, waits for its checks and merges it through the GitHub API. The orchestrator calls a ready slot with `merge_call` and never merges by hand.";

/// What a session other than the main one reads after a refusal whose text does not already route it to the main
/// session.
pub(crate) const ROUTE_TO_MAIN: &str = "Never work around a refusal: when the step must happen, `write` the main session your ticket slug, the rule, the refused call and the step it must take. Its reply wakes you, but your message is not a stop record: if the ticket must wait, get confirmation of a linked `question` (`for_ticket`) or an approved watched condition before ending your turn.";

/// What the session reads in place of the command's output.
pub fn reason(hit: &Hit, standing: Option<&Standing>) -> String {
    let verb_told = if hit.rule == Rule::OverlordMainVerb {
        main_verb_told(&hit.matched)
    } else {
        None
    };
    let guard = rule_guard(hit.rule, verb_told.is_some());
    let own = rule_text(hit, standing, verb_told);
    let quoted = hit.in_text.then(|| "It sits in backticks or `$( )` inside double quotes, and bash runs those before the command: this was text, not a command. Put the text in single quotes, or pass it through a file.".to_owned());
    // A merge is overlord's own step. Main-only action rules describe their boundary, not the handoff itself.
    let route = !hit.in_text
        && !standing.is_some_and(|s| s.main)
        && own != MERGE_TOLD
        && own != LAUNCH_STORE_TOLD
        && (matches!(hit.rule, Rule::McpAction | Rule::GhAdmin) || !own.contains("main session"));
    let heading = format!(
        "{guard}: refused before it ran (rule `{}`): {}",
        hit.rule.as_str(),
        redact(&hit.matched)
    );
    let body = quoted.unwrap_or(own);
    if route {
        [heading, body, ROUTE_TO_MAIN.to_owned()].join("\n")
    } else {
        [heading, body].join("\n")
    }
}

/// The guard a refusal of `rule` is signed with. `told`: a main-only verb refused with its own text
/// ([`main_verb_told`]), which keeps the merge guard's name.
fn rule_guard(rule: Rule, told: bool) -> &'static str {
    match rule {
        Rule::KillPattern => "process guard",
        Rule::DocumentalistDelivery => "documentalist guard",
        Rule::ParseLimit => "guard",
        Rule::SessionHostReach
        | Rule::IdentityForge
        | Rule::VaultHabit
        | Rule::SecretScan
        | Rule::OverlordTool
        | Rule::McpAction
        | Rule::GhAdmin
        | Rule::GitControlWrite
        | Rule::OpaqueScript
        | Rule::GuardUnavailable => "overlord guard",
        Rule::OverlordMainVerb if !told => "overlord guard",
        _ => "merge guard",
    }
}

/// The fixed text a rule shows the session; `None` for a rule whose text is computed or told.
fn static_text(rule: Rule) -> Option<&'static str> {
    Some(match rule {
        Rule::SessionHostReach => {
            "The session host's socket and overlordd's API token are overlordd's and the user's: a session reaches another, the main session included, by message (`write` to its `agent://<pid>`) alone, never by prompting, steering or aborting it."
        }
        Rule::IdentityForge => {
            "A command runs under the session's own identity: no identity variable set or stripped for it, and nothing started through launchd, `open`, AppleScript, `at`, cron, a detached `screen` or tmux, which drop it and pass for the user."
        }
        Rule::KillPattern => {
            "The host is shared: a kill by name or pattern also stops other sessions' runs, and overlordd's jobs. Stop only what you started, by the PID you recorded (`cmd & pid=$!`, then `kill $pid`, or `%1`); bound a build or a suite with `run_process`'s `timeout_s`."
        }
        Rule::SecretScan => {
            "The change holds a credential value the vault handed out, at the lines named above: a secret never goes into a commit or a push. Take it out (the code reads it from its environment, which `with_credentials` fills at run time), stage that, and run the command again."
        }
        Rule::DocumentalistDelivery => {
            "This session is a documentalist, or runs a scratch role (`role_list`): it produces reports, documents, artifacts or the result of a task, and never opens the delivery cycle (no commit, push, pull request, merge slot, review or merge). Publish the output with `overlord lavish <file>`, or put it in a message or your ticket note; for a change to a repository, message the main session (`write` to its `agent://<pid>`, in plain words): it dispatches a worker ticket that follows this one, carrying its summary and files over."
        }
        Rule::GitPushProtected => {
            "A push to main, master or the default branch follows the user's `guard.push` ladder (Settings → Merge): under `on` it is always refused, under an asking level only a plain `git push` after the user's yes to that branch, which the main session gives and you ask for with `merge_push_request` (`repo` owner/name, `branch`). A force push (`--force`, `-f`, `+branch`, `--force-with-lease`) also follows `guard.push-force`: `refuse` never, `ask` after the user's yes to that force push (`merge_push_request` with `force`, `old` and `new` the tips; with `old`, push `--force-with-lease=<branch>:<old>`), `with-lease` only `--force-with-lease=<branch>:<sha>`, `allow` any. A branch deletion and a remote that is no github.com repository stay refused; open a pull request instead."
        }
        Rule::OrchestratorPush => {
            "The orchestrator pushes one thing: the renumber overlord's land asked of it, to the head branch of that called slot's pull request, while that renumber is asked, as `git push --force-with-lease=<branch>:<head> origin HEAD:<branch>`. No other branch or repository, no plain `--force`, deletion or prune, no tags (`--tags`, `--follow-tags`, `push.followTags`) or submodules, and nothing a configured `remote.<name>.push`, `push.default` or mirror adds; no `git config` of `remote.*.push`, `push.*` or `branch.*.merge` outside a scratch repository. A push to a scratch repository under $TMPDIR stays allowed."
        }
        Rule::GitConfigInjected => {
            "A push is judged on the repository's config as it is on disk: no push runs with git config handed in on git's command line (`-c`, `--config-env`, `--git-dir`) or through the environment (`GIT_CONFIG_COUNT` and `GIT_CONFIG_KEY_<n>`/`GIT_CONFIG_VALUE_<n>`, `GIT_CONFIG_PARAMETERS`, `GIT_CONFIG_GLOBAL`, `GIT_CONFIG_SYSTEM`, `GIT_CONFIG_NOSYSTEM`, `GIT_DIR`, `GIT_WORK_TREE`, `GIT_COMMON_DIR`), and no command line sets or exports one of those variables, nor one that moves where git or gh read their config or programs (`HOME`, `XDG_CONFIG_HOME`, `GIT_EXEC_PATH`, `GIT_TEMPLATE_DIR`, `GIT_SSH`, `GIT_SSH_COMMAND`, `GIT_PROXY_COMMAND`, `GIT_ASKPASS`, `GIT_EXTERNAL_DIFF`, `GH_CONFIG_DIR`, `GH_HOST`). Push from the checkout itself with its refspec spelled: `git push origin HEAD:<branch>`. The repository's credentials are already set up: push plainly, `git push -u origin <branch>`."
        }
        Rule::McpAction => {
            "This MCP tool acts outside the session's ticket (it merges, deploys, syncs, executes, sends, publishes or deletes), and only the main session calls one. Include the tool and its input in your request."
        }
        Rule::GhAdmin => {
            "Outside the main session, `gh` reads anything, and writes only what a ticket's work needs: pull requests (create, edit, comment, ready, close), issues, labels, project items, reactions and CI reruns, as subcommands or as the matching API calls. Settings, rulesets, branch protection, environments and deployment approvals, secrets and variables, workflow dispatches, releases, repository changes, `gh auth` changes (`gh auth token` and `gh auth status` stay), `gh config set`, extensions and any other API write are the main session's."
        }
        Rule::GitControlWrite => {
            "Git hooks and the git, gh and ssh config run commands later, with the session's credentials, where the guard never reads them: outside the main session nothing writes `.git/hooks`, the repository's `core.hooksPath`, `.git/config`, `~/.gitconfig`, `~/.config/git`, `~/.config/gh` or `~/.ssh`, and no `git config` or `git -c` sets a key that names a command (`core.hooksPath`, `core.fsmonitor`, `core.sshCommand`, `core.pager`, `*.editor`, `credential.helper`, `filter.*`, `diff.*`, `alias.*` with `!`, `include.path`…). Run the command itself instead."
        }
        Rule::OpaqueScript => {
            "The guard reads every script before it runs, and could not read this one: a file this same command line writes or downloads, a file not there yet or past 64 KiB, a path it cannot resolve (`$(mktemp)`, a variable a program set), a process substitution of a program's output, or a wrapper it does not know. Write the script with the `write` tool or in one call, then run it by its path in a later call; run a known command directly rather than through an unknown wrapper."
        }
        Rule::GuardUnavailable => {
            "The guard's checker could not answer, and this call names a program it guards (`git`, `gh`, `hub`, `curl`, `wget`, an HTTP client or `overlord`): outside the main session such a call waits for the checker. Retry in a moment; if it keeps failing, tell the main session."
        }
        Rule::ParseLimit => {
            "The guard could not read this command, so it did not run: it does not parse, or passes the parse limit. Fix its syntax, or split it into simpler commands: fewer nested substitutions, a long script in a file."
        }
        _ => return None,
    })
}

/// The text of a refusal of `hit`: `told` is a main-only verb's own refusal ([`main_verb_told`]).
fn rule_text(hit: &Hit, standing: Option<&Standing>, told: Option<&str>) -> String {
    if hit.rule == Rule::SessionHostReach && hit.matched == overlord_core::state::SESSION_HOST_STORE
    {
        return LAUNCH_STORE_TOLD.to_owned();
    }
    if let Some(text) = static_text(hit.rule) {
        return text.to_owned();
    }
    match hit.rule {
        Rule::VaultHabit => {
            format!(
                "Credentials (passwords, tokens, keys) come only from unlock_vault, search_credential, get_credential and with_credentials. {} was refused.",
                redact(&hit.matched)
            )
        }
        Rule::OverlordTool => {
            let role = role_of(standing);
            let args: Vec<String> = hit
                .matched
                .split_whitespace()
                .skip(1)
                .map(str::to_owned)
                .collect();
            let path = tool_for(role, &verb_words(&args)).unwrap_or_default();
            format!(
                "`overlord {path}` is your tool `mcp__overlord_{}`: call it instead. In this session your overlord verbs are MCP tools, never shell commands.",
                tool_name(path)
            )
        }
        _ => {
            if let Some(told) = told {
                told.to_owned()
            } else if hit.rule == Rule::OverlordMainVerb {
                "Dispatching and staffing tickets is the main session's: message it (`write` to its `agent://<pid>`)."
                    .to_owned()
            } else {
                MERGE_TOLD.to_owned()
            }
        }
    }
}
