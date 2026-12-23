//! git: the directory and branch a command line leaves, a push to a protected branch, and the orchestrator's one push:
//! the renumber a land asked of it ([`orchestrator_push`]).
//!
//! A relative `TMPDIR`/`TMP` resolves against the command's directory, not the process's.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::guard::argv::{ValueOption, option_at, positionals};
use crate::guard::path::{basename, resolve, tilde};
use crate::guard::target::in_scratch_area;
use crate::guard::{Forced, ProtectedPush, RepoForm, Rule, Run, ScanKind};

use super::channels::launch_store_paths;
use super::context::{
    Check, Ctx, DefKey, HEADS_PREFIX, OPAQUE, SHORT_FLAGS, Stop, current_branch, deeper,
    documentalist, hit, holds_git_config, is_protected, orchestrator, prefixed, record, scratch,
    shell_line,
};
use super::dispatch::launch_path_args;
use super::expand::split_words;
use super::search::Search;
use super::writes::outside_main;

/// git's own commands: an alias by one of these names is never used.
const GIT_BUILTINS: &[&str] = &[
    "push",
    "send-pack",
    "checkout",
    "switch",
    "worktree",
    "merge",
    "pull",
    "rebase",
    "commit",
    "fetch",
    "status",
    "log",
    "diff",
    "grep",
    "add",
    "reset",
    "branch",
    "remote",
    "config",
    "show",
    "tag",
    "clone",
    "init",
    "stash",
    "cherry-pick",
    "revert",
    "restore",
];
const PUSH_REPO: ValueOption = ValueOption {
    long: &["--repo"],
    short: &[],
};
const GIT_CONFIG: ValueOption = ValueOption {
    long: &[],
    short: &["-c"],
};
const GIT_WORK_TREE: ValueOption = ValueOption {
    long: &["--work-tree"],
    short: &[],
};
/// git's global options that hand it config the guard does not read: `--config-env <key>=<var>`, and `--git-dir`,
/// whose repository's config replaces the checkout's.
const GIT_CONFIG_OPTIONS: ValueOption = ValueOption {
    long: &["--config-env", "--git-dir"],
    short: &[],
};
const GIT_GLOBAL_VALUES: &[&str] = &["--namespace", "--super-prefix", "--exec-path"];

/// `INLINE_ALIAS`, `^alias\.([^=]+)=(.*)$` (`s`): a `-c alias.<name>=<value>` setting, as `(name, value)`.
fn inline_alias(kv: &str) -> Option<(&str, &str)> {
    let rest = kv.strip_prefix("alias.")?;
    let eq = rest.find('=').filter(|&eq| eq > 0)?;
    Some((rest.get(..eq)?, rest.get(eq + 1..)?))
}

/// A git config key as git matches it: its section and variable name case-folded, the subsection between them kept
/// (`Remote.Origin.PushURL` is `remote.Origin.pushurl`).
fn config_key(key: &str) -> String {
    let (Some(first), Some(last)) = (key.find('.'), key.rfind('.')) else {
        return key.to_ascii_lowercase();
    };
    format!(
        "{}{}{}",
        key.get(..first).unwrap_or_default().to_ascii_lowercase(),
        key.get(first..last).unwrap_or_default(),
        key.get(last..).unwrap_or_default().to_ascii_lowercase()
    )
}

/// Every value git reads for `key` at `ctx.cwd`, the config files' in git's order. A push never reads more: one with
/// config handed in on its command line or through the environment is refused before ([`Rule::GitConfigInjected`]).
fn config_values(key: &str, ctx: &Ctx<'_>) -> Result<Vec<String>, Stop> {
    Ok(ctx.probe.config_all(&ctx.cwd, key)?)
}

/// Whether git reads `key` at `ctx.cwd` as true: it is set, and its last value is not false ([`git_false`]).
fn config_true(key: &str, ctx: &Ctx<'_>) -> Result<bool, Stop> {
    Ok(config_values(key, ctx)?
        .last()
        .is_some_and(|v| !git_false(v)))
}

/// Whether git reads a config value as false. Anything else reads as true here, an empty value too: `[push]
/// followTags` with no `=` is true, and the guard cannot tell it from `followTags =`.
fn git_false(value: &str) -> bool {
    matches!(
        value.to_ascii_lowercase().as_str(),
        "false" | "no" | "off" | "0"
    )
}

/// Whether the pager value `value` is a boolean (`pager.log = false`) rather than a command.
fn is_boolean_word(value: &str) -> bool {
    matches!(
        value.to_ascii_lowercase().as_str(),
        "true" | "false" | "yes" | "no" | "on" | "off" | "0" | "1"
    )
}

/// Whether setting the config key `key` to `value` makes git run a command or read config from a file it names: hooks,
/// fsmonitor, ssh, pager, editor and askpass programs, diff/merge/filter drivers, credential helpers, `gpg.program`,
/// `!` aliases, includes, templates, `uploadpack`/`receivepack` programs, `protocol.*.allow`, browsers and man viewers,
/// `sendemail` commands. `value` is `None` when the key is given without one.
fn key_runs_command(key: &str, value: Option<&str>) -> bool {
    let key = config_key(key);
    let Some((section, tail)) = key.split_once('.') else {
        return false;
    };
    let (sub, name) = match tail.rsplit_once('.') {
        Some((sub, name)) => (Some(sub), name),
        None => (None, tail),
    };
    let plain = |names: &[&str]| sub.is_none() && names.contains(&name);
    let sub_named = |names: &[&str]| sub.is_some() && names.contains(&name);
    match section {
        "core" => plain(&[
            "hookspath",
            "fsmonitor",
            "sshcommand",
            "pager",
            "editor",
            "askpass",
            "gitproxy",
            "alternaterefscommand",
        ]),
        "sequence" => plain(&["editor"]),
        "diff" => plain(&["external"]) || sub_named(&["textconv", "command"]),
        "merge" => sub_named(&["driver"]),
        "filter" => sub_named(&["clean", "smudge", "process"]),
        // Clearing the helpers, or gh's own (`!gh auth git-credential`), is how a session scopes a token to one call.
        "credential" => {
            (plain(&["helper"]) || sub_named(&["helper"]))
                && !value.is_some_and(|v| matches!(v.trim(), "" | "!gh auth git-credential"))
        }
        "gpg" => plain(&["program"]) || sub_named(&["program"]),
        "pager" => !value.is_some_and(is_boolean_word),
        "alias" => value.is_some_and(|v| v.starts_with('!')),
        "include" => plain(&["path"]),
        "includeif" => sub_named(&["path"]),
        "init" => plain(&["templatedir"]),
        "uploadpack" => plain(&["packobjectshook"]),
        "remote" => sub_named(&["uploadpack", "receivepack"]),
        "protocol" => name == "allow",
        "web" => plain(&["browser"]),
        "browser" | "man" | "difftool" | "mergetool" => sub_named(&["cmd", "path"]),
        "sendemail" => plain(&["tocmd", "cccmd", "smtpserver"]),
        "submodule" => sub_named(&["update"]) && value.is_some_and(|v| v.starts_with('!')),
        _ => false,
    }
}

/// The options of `git config` that take the next word as their value.
const CONFIG_VALUE_OPTIONS: &[&str] = &[
    "-f",
    "--file",
    "--blob",
    "-t",
    "--type",
    "--default",
    "--comment",
];

/// Whether `git config <args>` writes a key that runs a command ([`key_runs_command`], any scope: local, `--global`,
/// `--system`, `--file`, `--worktree`; the old syntax and `git config set`), or opens the config in an editor.
fn config_write_runs_command(args: &[String]) -> bool {
    if args.iter().any(|a| a == "-e" || a == "--edit") {
        return true;
    }
    let no_write = |a: &String| {
        CONFIG_READS.contains(&a.as_str())
            || matches!(
                a.as_str(),
                "--unset" | "--unset-all" | "--remove-section" | "--rename-section"
            )
    };
    if args.iter().any(no_write) {
        return false;
    }
    let pos = positionals(args, CONFIG_VALUE_OPTIONS);
    let (key, value) = match pos.first().map(String::as_str) {
        Some("edit") => return true,
        Some("set") => (pos.get(1), pos.get(2)),
        Some("get" | "list" | "unset" | "remove-section" | "rename-section") => return false,
        _ => (pos.first(), pos.get(1)),
    };
    match (key, value) {
        (Some(key), Some(value)) => key_runs_command(key, Some(value)),
        _ => false,
    }
}

/// Whether the git call `git <sub> <rest>` hands what it runs a command through its own options: `--template` on
/// `clone` and `init`, a `-c`/`--config` setting on `clone`.
fn option_runs_command(sub: &str, rest: &[String]) -> bool {
    if !matches!(sub, "clone" | "init") {
        return false;
    }
    let mut i = 0;
    while let Some(a) = rest.get(i) {
        i += 1;
        if a == "--" {
            break;
        }
        if a == "--template" || a.starts_with("--template=") {
            return true;
        }
        let setting = if a == "-c" || a == "--config" {
            i += 1;
            rest.get(i - 1).map(String::as_str)
        } else if let Some(kv) = a.strip_prefix("--config=") {
            Some(kv)
        } else {
            a.strip_prefix("-c")
                .filter(|kv| !kv.is_empty() && !a.starts_with("--"))
        };
        if let Some(kv) = setting {
            let (key, value) = kv.split_once('=').map_or((kv, None), |(k, v)| (k, Some(v)));
            if sub == "clone" && key_runs_command(key, value) {
                return true;
            }
        }
    }
    false
}

/// Whether a config key steers what a push sends or where: `push.*`, `remote.pushDefault`, `remote.<name>.push` and
/// `.mirror`, `branch.<name>.merge`, `.remote` and `.pushRemote`, `submodule.recurse`.
fn steers_push(key: &str) -> bool {
    let key = config_key(key);
    let in_section = |section: &str, names: &[&str]| {
        key.strip_prefix(section).is_some_and(|rest| {
            rest.rsplit_once('.')
                .is_some_and(|(sub, name)| !sub.is_empty() && names.contains(&name))
        })
    };
    key.starts_with("push.")
        || key == "remote.pushdefault"
        || key == "submodule.recurse"
        || in_section("remote.", &["push", "mirror"])
        || in_section("branch.", &["merge", "remote", "pushremote"])
}

/// git's global options as read: the directory they leave, the `-c` aliases, the words that hand git config, and where
/// the subcommand is.
struct GitGlobals {
    cwd: String,
    inline: BTreeMap<String, String>,
    /// Every global option that hands git config the guard does not read, as spelled: a `-c` of any key but an
    /// `alias.*` one, `--config-env`, `--git-dir`, `--work-tree`. A push run with one is refused; git hands them to an
    /// alias too.
    injected: Vec<String>,
    /// Whether one of them sets a key that runs a command ([`key_runs_command`]) or moves git's programs
    /// (`--exec-path=`): refused for a session outside main on any subcommand.
    runs_command: bool,
    at: usize,
}

fn git_globals(args: &[String], cwd: &str) -> GitGlobals {
    let mut g = GitGlobals {
        at: 0,
        cwd: cwd.to_owned(),
        inline: BTreeMap::new(),
        injected: Vec::new(),
        runs_command: false,
    };
    while g.at < args.len() {
        let a = args.get(g.at).map_or("", String::as_str);
        let config = option_at(args, g.at, &GIT_CONFIG);
        let tree = if config.is_none() {
            option_at(args, g.at, &GIT_WORK_TREE)
        } else {
            None
        };
        let injecting = option_at(args, g.at, &GIT_CONFIG_OPTIONS);
        if a == "-C" {
            g.at += 1;
            g.cwd = resolve(&g.cwd, args.get(g.at).map_or(".", String::as_str));
        } else if let Some(config) = config {
            let kv = config.value.unwrap_or_default();
            if let Some((name, value)) = inline_alias(&kv) {
                g.inline.insert(name.to_owned(), value.to_owned());
            } else {
                let (key, value) = kv
                    .split_once('=')
                    .map_or((kv.as_str(), None), |(k, v)| (k, Some(v)));
                g.runs_command |= key_runs_command(key, value);
                g.injected
                    .extend_from_slice(args.get(g.at..=config.end).unwrap_or_default());
            }
            g.at = config.end;
        } else if let Some(injecting) = injecting {
            if a.starts_with("--config-env") {
                let value = injecting.value.as_deref().unwrap_or_default();
                let key = value.split_once('=').map_or(value, |(key, _)| key);
                g.runs_command |= key_runs_command(key, Some("x"));
            }
            g.injected
                .extend_from_slice(args.get(g.at..=injecting.end).unwrap_or_default());
            g.at = injecting.end;
        } else if let Some(tree) = tree {
            // git still finds its repository, and so its config, from the directory it runs in: a push with another
            // work tree is judged on config the guard does not read.
            g.injected
                .extend_from_slice(args.get(g.at..=tree.end).unwrap_or_default());
            g.cwd = resolve(&g.cwd, tree.value.as_deref().unwrap_or("."));
            g.at = tree.end;
        } else if a.starts_with("--exec-path=") {
            g.runs_command = true;
        } else if GIT_GLOBAL_VALUES.contains(&a) {
            g.at += 1;
        } else if !a.starts_with('-') {
            break;
        }
        g.at += 1;
    }
    g
}

/// Whether a documentalist's git command belongs to the delivery cycle: a push always, a commit or a stage anywhere but
/// in a scratch area (a throwaway repository nobody else works in).
fn refused_to_documentalist(sub: &str, cwd: &str, ctx: &Ctx<'_>) -> Result<bool, Stop> {
    Ok(match sub {
        "push" | "send-pack" => true,
        "commit" | "add" => !in_scratch_area(cwd, ctx.probe, cwd)?,
        _ => false,
    })
}

/// The config a git command line hands what it runs, kept through its alias expansions: git reads every `-c` of the
/// outer call in a git alias's expansion as its own (an `alias.*` one that names a further alias too), and hands them
/// to a shell alias through `GIT_CONFIG_PARAMETERS`.
#[derive(Default)]
struct HandedConfig {
    /// `-c alias.<name>=<value>` settings, by name.
    aliases: BTreeMap<String, String>,
    /// [`GitGlobals::injected`]'s spellings.
    injected: Vec<String>,
}

pub fn git(args: &[String], ctx: &mut Ctx<'_>) -> Check {
    git_handed(args, ctx, HandedConfig::default())
}

fn git_handed(args: &[String], ctx: &mut Ctx<'_>, mut handed: HandedConfig) -> Check {
    let GitGlobals {
        at,
        cwd,
        inline,
        injected,
        runs_command,
    } = git_globals(args, &ctx.cwd);
    handed.aliases.extend(inline);
    handed.injected.extend(injected);
    let Some(sub) = args.get(at) else {
        return Ok(None);
    };
    let rest = args.get(at + 1..).unwrap_or_default();
    // `git grep -h` with a search disables filename output rather than asking for help.
    let first = rest.first().map(String::as_str);
    if sub == "help"
        || first == Some("--help")
        || (first == Some("-h") && (sub != "grep" || rest.len() == 1))
    {
        return Ok(None);
    }
    if ctx.applies(Rule::DocumentalistDelivery)
        && documentalist(ctx.who)
        && refused_to_documentalist(sub, &cwd, ctx)?
    {
        return Ok(Some(hit(Rule::DocumentalistDelivery, &git_words(args))));
    }
    if ctx.applies(Rule::GitControlWrite)
        && outside_main(ctx.who)
        && (runs_command
            || option_runs_command(sub, rest)
            || (sub == "config" && config_write_runs_command(rest)))
    {
        return Ok(Some(hit(Rule::GitControlWrite, &git_words(args))));
    }
    // git's own context, in its `-C` directory; `ctx` stays the shell's, whose line state the call writes.
    let git_ctx = Ctx {
        cwd: cwd.clone(),
        ..ctx.clone()
    };
    if writes_remotes(sub, rest) {
        // The probe answers with the URLs this command is about to replace.
        ctx.remotes_written.set(true);
    }
    let key = DefKey::GitAlias(sub.clone());
    if let Some(alias) = alias_of(sub, &key, &handed.aliases, &cwd, ctx)? {
        let mut inner = deeper(&git_ctx, Some(key), None);
        if let Some(text) = alias.strip_prefix('!') {
            if handed.aliases.is_empty() && handed.injected.is_empty() {
                return (git_ctx.run_text)(&shell_line(text, rest), &mut inner);
            }
            let mut child = shell_alias_child(&inner, &handed);
            return (git_ctx.run_text)(&shell_line(text, rest), &mut child);
        }
        let mut words = split_words(&alias, &git_ctx)?;
        words.extend_from_slice(rest);
        return git_handed(&words, &mut inner, handed);
    }
    let private = if sub == "grep" {
        Search::GitGrep.launch_store(rest, &cwd, ctx.probe)?
    } else {
        launch_store_paths(launch_path_args(rest), &cwd, ctx.probe)?
    };
    if private.is_some() {
        return Ok(private);
    }
    let refused_git = record(
        ctx,
        Run::Git {
            sub: sub.clone(),
            args: rest.to_vec(),
            cwd,
        },
    );
    if refused_git.is_some() {
        return Ok(refused_git);
    }
    subcommand(sub, args, rest, &git_ctx, !handed.injected.is_empty())
}

/// What a shell alias runs in when its git call was handed config: `GIT_CONFIG_PARAMETERS` set, which refuses a push
/// in it ([`holds_git_config`]), and the handed `alias.*` settings, which a `git` it runs still expands. Both are the
/// child's own: they never reach the commands after it, nor the session's next call.
fn shell_alias_child<'a>(inner: &Ctx<'a>, handed: &HandedConfig) -> Ctx<'a> {
    let mut defs = inner.defs.borrow().clone();
    defs.vars
        .insert("GIT_CONFIG_PARAMETERS".to_owned(), OPAQUE.to_owned());
    let mut aliases = inner.aliases_written.borrow().clone();
    for (name, value) in &handed.aliases {
        aliases.insert(DefKey::GitAlias(name.clone()), value.clone());
    }
    Ctx {
        defs: Rc::new(RefCell::new(defs)),
        aliases_written: Rc::new(RefCell::new(aliases)),
        ..inner.clone()
    }
}

/// `git <args>`, as a refusal shows it.
fn git_words(args: &[String]) -> Vec<String> {
    prefixed("git", args)
}

/// What `git <sub> <rest>` does to the line's state, and a push's verdict. `args` are git's own words, the global
/// options included; `injected` whether they hand git config ([`GitGlobals::injected`]).
fn subcommand(
    sub: &str,
    args: &[String],
    rest: &[String],
    git_ctx: &Ctx<'_>,
    injected: bool,
) -> Check {
    match sub {
        "checkout" | "switch" => {
            checkout(rest, git_ctx);
            Ok(None)
        }
        "worktree" => {
            worktree(rest, git_ctx);
            Ok(None)
        }
        "config" => {
            if git_ctx.applies(Rule::OrchestratorPush)
                && orchestrator(git_ctx.who)
                && orchestrator_config_write(rest, git_ctx)?
            {
                return Ok(Some(hit(Rule::OrchestratorPush, &git_words(args))));
            }
            define_alias(rest, git_ctx)
        }
        "push" | "send-pack" => {
            let words = git_words(args);
            if git_ctx.applies(Rule::GitConfigInjected) && (injected || holds_git_config(git_ctx)?)
            {
                return Ok(Some(hit(Rule::GitConfigInjected, &words)));
            }
            match push(rest, git_ctx, &words)? {
                Some(refused) => Ok(Some(refused)),
                None => secret_scan(ScanKind::Push, git_ctx),
            }
        }
        "commit" => secret_scan(ScanKind::Commit, git_ctx),
        _ => Ok(None),
    }
}

/// A session's `git commit` or `git push` whose change holds a credential value the vault handed out: refused under
/// `secret-scan`, naming each `file:line` and what the value is, never the value. A command that is not a session's
/// is not scanned.
fn secret_scan(kind: ScanKind, git_ctx: &Ctx<'_>) -> Check {
    if !git_ctx.who.is_session() || !git_ctx.applies(Rule::SecretScan) {
        return Ok(None);
    }
    let found = git_ctx.probe.vault_scan(&git_ctx.cwd, kind)?;
    if found.is_empty() {
        return Ok(None);
    }
    let shown: Vec<String> = found
        .iter()
        .take(SCAN_SHOWN)
        .map(|h| format!("{}:{} ({})", h.file, h.line, h.what))
        .collect();
    let more = found.len().saturating_sub(SCAN_SHOWN);
    let tail = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    Ok(Some(hit(
        Rule::SecretScan,
        &[format!("git {}: {}{tail}", kind.as_str(), shown.join(", "))],
    )))
}

/// How many hits a `secret-scan` refusal lists.
const SCAN_SHOWN: usize = 8;

/// `git config` reads that never write: the old-style read flags and the `get`/`list` subcommands.
const CONFIG_READS: &[&str] = &[
    "--get",
    "--get-all",
    "--get-regexp",
    "--get-urlmatch",
    "--get-color",
    "--get-colorbool",
    "--list",
    "-l",
];

/// Whether the orchestrator's `git config` writes a setting that steers a push ([`steers_push`]), or edits or renames
/// whole sections that may hold one, outside a scratch area: it would make a later push the guard allows send
/// something else.
fn orchestrator_config_write(args: &[String], ctx: &Ctx<'_>) -> Result<bool, Stop> {
    let pos: Vec<&str> = args
        .iter()
        .map(String::as_str)
        .filter(|a| !a.starts_with('-'))
        .collect();
    let first = pos.first().copied().unwrap_or_default();
    if matches!(first, "get" | "list") || args.iter().any(|a| CONFIG_READS.contains(&a.as_str())) {
        return Ok(false);
    }
    let edits = matches!(first, "edit") || args.iter().any(|a| a == "-e" || a == "--edit");
    let sections = matches!(first, "rename-section" | "remove-section")
        || args
            .iter()
            .any(|a| a == "--rename-section" || a == "--remove-section");
    let steering_section = |word: &str| {
        let section = word.to_ascii_lowercase();
        let section = section.split('.').next().unwrap_or_default();
        matches!(section, "push" | "remote" | "branch" | "submodule")
    };
    let writes = edits
        || (sections && pos.iter().any(|p| steering_section(p)))
        || pos.iter().any(|p| steers_push(p));
    Ok(writes && !in_scratch_area(&ctx.cwd, ctx.probe, &ctx.cwd)?)
}

/// The alias `git <sub>` runs: one a `-c` gives, one written earlier on this command line, or the repository's. A git
/// command is never an alias, nor is an alias inside its own expansion.
fn alias_of(
    sub: &str,
    key: &DefKey,
    inline: &BTreeMap<String, String>,
    cwd: &str,
    ctx: &Ctx<'_>,
) -> Result<Option<String>, Stop> {
    if GIT_BUILTINS.contains(&sub) || ctx.expanding.contains(key) {
        return Ok(None);
    }
    if let Some(alias) = inline.get(sub) {
        return Ok(Some(alias.clone()));
    }
    if let Some(alias) = ctx.aliases_written.borrow().get(key) {
        return Ok(Some(alias.clone()));
    }
    Ok(ctx.probe.git_aliases(cwd)?.remove(sub))
}

/// What git runs for an alias: a `!` alias is a shell line, any other the git command its words name.
fn expand_alias(alias: &str, rest: &[String], ctx: &Ctx<'_>, inner: &mut Ctx<'_>) -> Check {
    if let Some(text) = alias.strip_prefix('!') {
        return (ctx.run_text)(&shell_line(text, rest), inner);
    }
    let mut words = split_words(alias, ctx)?;
    words.extend_from_slice(rest);
    git(&words, inner)
}

/// `git config alias.<name> <value>`: an alias a later git call of this command line expands. One that would push to a
/// protected branch is refused where it is defined, however it is called later; it runs nothing here. `--unset` takes
/// the line's own alias back.
fn define_alias(args: &[String], ctx: &Ctx<'_>) -> Check {
    let Some((at, name)) = args
        .iter()
        .enumerate()
        .find_map(|(at, a)| a.strip_prefix("alias.").map(|name| (at, name)))
    else {
        return Ok(None);
    };
    let key = DefKey::GitAlias(name.to_owned());
    if args.iter().any(|a| a == "--unset" || a == "--unset-all") {
        ctx.aliases_written.borrow_mut().remove(&key);
        return Ok(None);
    }
    let Some(value) = args.get(at + 1) else {
        return Ok(None);
    };
    let verdict = expand_alias(value, &[], ctx, &mut scratch(ctx))?;
    if verdict.is_none() {
        ctx.aliases_written.borrow_mut().insert(key, value.clone());
    }
    Ok(verdict)
}

/// The branch a `git checkout`/`git switch` leaves `ctx.cwd` on, for the commands after it.
fn checkout(args: &[String], ctx: &Ctx<'_>) {
    if args.iter().any(|a| a == "--") {
        return;
    }
    let set = |branch: Option<String>| {
        ctx.branches.borrow_mut().insert(ctx.cwd.clone(), branch);
    };
    for (i, a) in args.iter().enumerate() {
        if ["-b", "-B", "-c", "-C", "--orphan"].contains(&a.as_str()) {
            set(args.get(i + 1).cloned());
            return;
        }
        if a == "--detach" || a == "-d" {
            set(None);
            return;
        }
        if a == "-t" || a == "--track" {
            let remote = args.get(i + 1).map_or("", String::as_str);
            let after = remote.find('/').map_or(0, |at| at + 1);
            set(Some(remote.get(after..).unwrap_or_default().to_owned()));
            return;
        }
        if !a.starts_with('-') {
            set(Some(a.clone()));
            return;
        }
    }
}

/// `git worktree add <path> [<branch>]`: the new checkout's branch, should a later `cd` go there.
fn worktree(args: &[String], ctx: &Ctx<'_>) {
    if args.first().map(String::as_str) != Some("add") {
        return;
    }
    let mut branch: Option<String> = None;
    let mut pos: Vec<&String> = Vec::new();
    let mut i = 1;
    while i < args.len() {
        let a = args.get(i).map_or("", String::as_str);
        if a == "-b" || a == "-B" {
            i += 1;
            branch = args.get(i).cloned();
        } else if a == "--reason" {
            i += 1;
        } else if a == "--detach" {
            branch = None;
        } else if !a.starts_with('-') {
            pos.extend(args.get(i));
        }
        i += 1;
    }
    if let Some(path) = pos.first() {
        let branch = branch
            .or_else(|| pos.get(1).map(|b| (*b).clone()))
            .unwrap_or_else(|| basename(path));
        ctx.branches
            .borrow_mut()
            .insert(resolve(&ctx.cwd, path), Some(branch));
    }
}

/// The local path a remote names, or `None` for a remote name or a network URL.
fn remote_path(remote: &str, ctx: &Ctx<'_>) -> Result<Option<String>, Stop> {
    if remote.contains("://") && !remote.starts_with("file://") {
        return Ok(None);
    }
    let bare = remote.strip_prefix("file://").unwrap_or(remote);
    let expanded = tilde(bare, ctx.probe.env("HOME")?.as_deref());
    Ok((expanded.starts_with('/') || expanded.starts_with('.'))
        .then(|| resolve(&ctx.cwd, &expanded)))
}

/// The remote a push with no remote operand goes to: git's own chain, ending at `origin`.
fn push_remote_name(remote: Option<&str>, ctx: &Ctx<'_>) -> Result<String, Stop> {
    if let Some(remote) = remote {
        return Ok(remote.to_owned());
    }
    let branch = current_branch(ctx)?;
    let config = |name: &str| ctx.probe.config(&ctx.cwd, name);
    if let Some(branch) = &branch
        && let Some(found) = config(&format!("branch.{branch}.pushRemote"))?
    {
        return Ok(found);
    }
    if let Some(found) = config("remote.pushDefault")? {
        return Ok(found);
    }
    if let Some(branch) = &branch
        && let Some(found) = config(&format!("branch.{branch}.remote"))?
    {
        return Ok(found);
    }
    Ok("origin".to_owned())
}

/// The `git config` flags and `git remote` subcommands that may repoint a remote.
const CONFIG_REWRITES: &[&str] = &[
    "--add",
    "--edit",
    "-e",
    "--remove-section",
    "--rename-section",
    "--replace-all",
    "--unset",
    "--unset-all",
];
const REMOTE_REWRITES: &[&str] = &[
    "add",
    "prune",
    "remove",
    "rename",
    "rm",
    "set-branches",
    "set-head",
    "set-url",
    "update",
];

/// Whether this git call may repoint a remote, so the URLs the probe reads are the ones it replaces.
fn writes_remotes(sub: &str, args: &[String]) -> bool {
    let pos: Vec<&String> = args.iter().filter(|a| !a.starts_with('-')).collect();
    if sub == "config" {
        return args.iter().any(|a| CONFIG_REWRITES.contains(&a.as_str())) || pos.len() >= 2;
    }
    if sub == "remote" {
        return REMOTE_REWRITES.contains(&pos.first().map_or("", |p| p.as_str()));
    }
    false
}

/// Whether this push stays on the machine, in a repository nobody shares: one in a scratch area
/// ([`crate::guard::target`]), where `main` is nobody's branch, or a local bare repository anywhere that no repository
/// overlord knows has as a remote ([`crate::guard::Probe::known_remote_paths`]): one a session made to push into. A
/// bare repository such a remote points to is shared, and judged as that remote is. A local checkout outside every scratch area (the shared clone, a session's worktree) is judged
/// as any remote is.
///
/// Only a target that really is one counts: a link in a temp directory that points into a checkout does not,
/// neither does a URL git rewrites (`url.<base>.insteadOf`, `pushInsteadOf`), and nothing does once this same
/// command line may have repointed a remote or added a rewrite.
fn pushes_to_scratch(remote: Option<&str>, ctx: &Ctx<'_>) -> Result<bool, Stop> {
    if ctx.remotes_written.get() {
        return Ok(false);
    }
    // A remote spelled as a path is read as one; anything else is a remote name to look up (a network URL never
    // resolves, so it never matches).
    let literal = match remote {
        Some(remote) => remote_path(remote, ctx)?.map(|_| remote.to_owned()),
        None => None,
    };
    let url = match literal {
        Some(literal) => literal,
        None => match configured_url(remote, ctx)? {
            Some(url) => url,
            None => return Ok(false),
        },
    };
    if rewritten(&url, ctx)? {
        return Ok(false);
    }
    let Some(target) = remote_path(&url, ctx)? else {
        return Ok(false);
    };
    if in_scratch_area(&target, ctx.probe, &ctx.cwd)? {
        return Ok(true);
    }
    let path = ctx.probe.physical_path(&target)?;
    if ctx.probe.repo_form(&path)? != RepoForm::Bare {
        return Ok(false);
    }
    Ok(!ctx.probe.known_remote_paths()?.contains(&path))
}

/// The URL a push to a remote name goes to, as git picks it: any `pushurl` before any `url`.
fn configured_url(remote: Option<&str>, ctx: &Ctx<'_>) -> Result<Option<String>, Stop> {
    let key = format!("remote.{}", push_remote_name(remote, ctx)?);
    for name in [format!("{key}.pushurl"), format!("{key}.url")] {
        if let Some(url) = ctx.probe.config(&ctx.cwd, &name)? {
            return Ok(Some(url));
        }
    }
    Ok(None)
}

/// Whether git rewrites `url` before pushing: a configured `url.<base>.insteadOf`/`pushInsteadOf` whose value starts
/// it.
fn rewritten(url: &str, ctx: &Ctx<'_>) -> Result<bool, Stop> {
    Ok(ctx
        .probe
        .url_rewrites(&ctx.cwd)?
        .iter()
        .any(|prefix| url.starts_with(prefix.as_str())))
}

/// A `git push`'s arguments, as far as the rule reads them.
struct PushArgs {
    all: bool,
    del: bool,
    /// `--prune`: deletes every remote branch the local side lacks.
    prune: bool,
    force: PushForce,
    tags: PushTags,
    /// `--recurse-submodules=<mode>` (`no` for `--no-recurse-submodules`), the last one spelled; `None` leaves
    /// `push.recurseSubmodules`.
    recurse_submodules: Option<String>,
    pos: Vec<String>,
    repo: Option<String>,
}

/// The force a push's flags spell, as git applies it to each ref it updates ([`PushForce::of`]). `--force-if-includes`
/// is no part of it: git ignores it without a lease, and with one it only adds a check.
#[derive(Default)]
struct PushForce {
    /// `--force` or `-f`: every ref, no lease.
    every: bool,
    /// A bare `--force-with-lease`: every ref, leased on its remote-tracking ref, so no sha is pinned.
    lease_every: bool,
    /// `--force-with-lease=<ref>[:<expect>]`, in the order spelled: the ref and the sha it pins, `None` when it pins
    /// none (no `:<expect>`, an empty one, or one that is no hex object name).
    leases: Vec<(String, Option<String>)>,
}

impl PushForce {
    /// Read one `--[no-]force-with-lease[=…]` word; false when `a` is none.
    fn lease_word(&mut self, a: &str) -> bool {
        if a == "--no-force-with-lease" {
            self.lease_every = false;
            self.leases.clear();
        } else if a == "--force-with-lease" {
            self.lease_every = true;
        } else if let Some(value) = a.strip_prefix("--force-with-lease=") {
            let (refname, expect) = match value.split_once(':') {
                Some((refname, expect)) => (refname, pinned_sha(expect)),
                None => (value, None),
            };
            self.leases.push((refname.to_owned(), expect));
        } else {
            return false;
        }
        true
    }

    /// How the push forces the ref `dst` it updates from the refspec `spec` (`+` forces it): unpinned under `--force`,
    /// `-f`, a `+`, a bare lease or a lease on `dst` that pins no sha; a lease when the last lease naming `dst` pins one;
    /// `None` when nothing forces it.
    fn of(&self, spec: &str, dst: &str) -> Option<Forced> {
        if self.every || self.lease_every || spec.starts_with('+') {
            return Some(Forced::Unpinned);
        }
        let branch = branch_name(dst);
        let mut naming = self
            .leases
            .iter()
            .filter(|(refname, _)| branch_name(refname) == branch)
            .map(|(_, expect)| expect);
        // git applies the first lease naming the ref; any lease on it that pins no sha makes it unpinned, so a reading
        // that differs from git's in order can never pass for pinned.
        let first = naming.next()?;
        Some(match first {
            Some(sha) if naming.all(Option::is_some) => Forced::Lease(sha.clone()),
            _ => Forced::Unpinned,
        })
    }
}

/// A lease's `<expect>` when it pins a sha: 7 to 64 hex digits (an abbreviated or full SHA-1 or SHA-256). Anything else
/// (empty, a ref name such as `origin/main`) is resolved on the pusher's side and pins nothing the guard can show.
fn pinned_sha(expect: &str) -> Option<String> {
    ((7..=64).contains(&expect.len()) && expect.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| expect.to_ascii_lowercase())
}

/// The tags a push spells.
struct PushTags {
    /// `--tags`: every tag too.
    every: bool,
    /// `--follow-tags` (`Some(true)`) or `--no-follow-tags`, the last one spelled; `None` leaves `push.followTags`.
    follow: Option<bool>,
}

/// `args` read as a push; `None` for a dry run, which ships nothing.
fn parse_push_args(args: &[String]) -> Option<PushArgs> {
    let mut dry = false;
    let mut del = false;
    let mut prune = false;
    let mut force = PushForce::default();
    let mut all = false;
    let mut tags = PushTags {
        every: false,
        follow: None,
    };
    let mut recurse_submodules = None;
    let mut repo: Option<String> = None;
    let mut pos: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args.get(i).map_or("", String::as_str);
        if a == "--" {
            pos.extend_from_slice(args.get(i + 1..).unwrap_or_default());
            break;
        }
        let repo_option = option_at(args, i, &PUSH_REPO);
        if a == "--all" || a == "--branches" || a == "--mirror" {
            all = true;
        } else if a == "--tags" {
            tags.every = true;
        } else if a == "--follow-tags" || a == "--no-follow-tags" {
            tags.follow = Some(a == "--follow-tags");
        } else if a == "--no-recurse-submodules" {
            recurse_submodules = Some("no".to_owned());
        } else if let Some(mode) = a.strip_prefix("--recurse-submodules=") {
            recurse_submodules = Some(mode.to_owned());
        } else if a == "--recurse-submodules" {
            i += 1;
            recurse_submodules = Some(args.get(i).cloned().unwrap_or_default());
        } else if a == "-n" || a == "--dry-run" {
            dry = true;
        } else if a == "-d" || a == "--delete" {
            del = true;
        } else if a == "--force" {
            force.every = true;
        } else if a == "--prune" {
            prune = true;
        } else if force.lease_word(a) || a == "--force-if-includes" {
        } else if let Some(repo_option) = repo_option {
            repo = repo_option.value;
            i = repo_option.end;
        } else if ["--push-option", "--receive-pack", "--exec"].contains(&a) {
            i += 1;
        } else if SHORT_FLAGS.is_match(a) {
            // `-o` takes the rest of its cluster, or the next word: `-onone` pushes, it is no dry run.
            let o = a.find('o');
            let flags = o.map_or(a, |o| a.get(..o).unwrap_or_default());
            dry = dry || flags.contains('n');
            del = del || flags.contains('d');
            force.every = force.every || flags.contains('f');
            if o.is_some_and(|o| o + 1 == a.len()) {
                i += 1;
            }
        } else if !a.starts_with('-') {
            pos.push(a.to_owned());
        }
        i += 1;
    }
    (!dry).then_some(PushArgs {
        all,
        del,
        prune,
        force,
        tags,
        recurse_submodules,
        pos,
        repo,
    })
}

fn push(args: &[String], ctx: &Ctx<'_>, words: &[String]) -> Check {
    match parse_push_args(args) {
        Some(parsed) => {
            if ctx.applies(Rule::OrchestratorPush)
                && orchestrator(ctx.who)
                && orchestrator_push(args, &parsed, ctx, words)?.is_some()
            {
                return Ok(Some(hit(Rule::OrchestratorPush, words)));
            }
            judge_push(&parsed, ctx, words)
        }
        None => Ok(None),
    }
}

/// The refs a push updates, as git picks its refspecs.
enum PushRefs {
    /// Every branch both sides hold, or every ref: `push.default=matching`, a configured `:` refspec,
    /// `remote.<name>.mirror`.
    Every,
    /// These refspecs, each as git reads it (`[+]<src>[:<dst>]`; with `--delete`, a destination).
    Specs(Vec<String>),
}

/// What a push to `remote_name` with the refspecs `spelled` updates, as git maps it. Spelled refspecs go through
/// [`mapped`]. With none: every ref under `remote.<name>.mirror`, else every `remote.<name>.push` refspec (all its
/// values, a `-c` one too), else what `push.default` names: every matching branch for `matching`, the checkout's branch
/// otherwise, and its upstream (`branch.<b>.merge`) too for `upstream`/`tracking`.
fn push_refs(
    spelled: &[String],
    del: bool,
    remote_name: &str,
    ctx: &Ctx<'_>,
) -> Result<PushRefs, Stop> {
    if del {
        return Ok(PushRefs::Specs(spelled.to_vec()));
    }
    let configured = config_values(&format!("remote.{remote_name}.push"), ctx)?;
    let mode = config_values("push.default", ctx)?.pop();
    let upstream_mode = matches!(mode.as_deref(), Some("upstream" | "tracking"));
    if !spelled.is_empty() {
        let mut specs = Vec::new();
        for spec in spelled {
            specs.extend(mapped(spec, &configured, upstream_mode, ctx)?);
        }
        return Ok(PushRefs::Specs(specs));
    }
    if config_true(&format!("remote.{remote_name}.mirror"), ctx)? {
        return Ok(PushRefs::Every);
    }
    if !configured.is_empty() {
        if configured
            .iter()
            .any(|s| s.strip_prefix('+').unwrap_or(s) == ":")
        {
            return Ok(PushRefs::Every);
        }
        return Ok(PushRefs::Specs(configured));
    }
    if mode.as_deref() == Some("matching") {
        return Ok(PushRefs::Every);
    }
    let Some(branch) = current_branch(ctx)? else {
        return Ok(PushRefs::Specs(Vec::new()));
    };
    let mut specs = vec![branch.clone()];
    if upstream_mode
        && let Some(upstream) = config_values(&format!("branch.{branch}.merge"), ctx)?.pop()
    {
        specs.push(format!("{branch}:{upstream}"));
    }
    Ok(PushRefs::Specs(specs))
}

/// A spelled refspec as git maps it: one with no `:<dst>` that names a branch (not `HEAD`) goes where each configured
/// `remote.<name>.push` refspec whose source matches its full name (`refs/heads/<b>`, a `*` pattern too) sends it,
/// that refspec's `+` with it; with none, under `push.default=upstream` to the branch's upstream. Any other stays as
/// spelled.
fn mapped(
    spec: &str,
    configured: &[String],
    upstream_mode: bool,
    ctx: &Ctx<'_>,
) -> Result<Vec<String>, Stop> {
    let plus = spec.starts_with('+');
    let bare = spec.strip_prefix('+').unwrap_or(spec);
    if bare.contains(':') || bare.contains('*') || bare == "HEAD" || bare == "@" {
        return Ok(vec![spec.to_owned()]);
    }
    let full = if bare.starts_with("refs/") {
        bare.to_owned()
    } else {
        format!("refs/heads/{bare}")
    };
    let mut found = Vec::new();
    for item in configured {
        let forced = plus || item.starts_with('+');
        let item = item.strip_prefix('+').unwrap_or(item);
        let Some((src, dst)) = item.split_once(':') else {
            continue;
        };
        if dst.is_empty() {
            continue;
        }
        let dst = match src.split_once('*') {
            Some((head, tail)) => full
                .strip_prefix(head)
                .and_then(|rest| rest.strip_suffix(tail))
                .map(|middle| dst.replacen('*', middle, 1)),
            None => (src == full).then(|| dst.to_owned()),
        };
        if let Some(dst) = dst {
            found.push(format!("{}{full}:{dst}", if forced { "+" } else { "" }));
        }
    }
    if !found.is_empty() {
        return Ok(found);
    }
    if upstream_mode
        && let Some(branch) = full.strip_prefix("refs/heads/")
        && let Some(upstream) = config_values(&format!("branch.{branch}.merge"), ctx)?.pop()
    {
        return Ok(vec![format!("{spec}:{upstream}")]);
    }
    Ok(vec![spec.to_owned()])
}

/// Whether a push also pushes submodules' commits to their own remotes: `--recurse-submodules`, else
/// `push.recurseSubmodules`, else `submodule.recurse` (true is `on-demand`), set to anything but `no` or `check`.
fn pushes_submodules(spelled: Option<&str>, ctx: &Ctx<'_>) -> Result<bool, Stop> {
    let pushes = |mode: &str| !(git_false(mode) || mode.eq_ignore_ascii_case("check"));
    if let Some(mode) = spelled {
        return Ok(pushes(mode));
    }
    if let Some(mode) = config_values("push.recurseSubmodules", ctx)?.pop() {
        return Ok(pushes(&mode));
    }
    config_true("submodule.recurse", ctx)
}

/// A plain force in a push's arguments, which the orchestrator's push never makes: `--force`, `--prune`, or `f` in a
/// short-flag cluster before any `o` (whose value the rest of the cluster is). Unlike [`PushArgs`]' `force`, a lease
/// (`--force-with-lease`) is no plain force: it may replace the history a renumber rebased.
fn plain_force(args: &[String]) -> bool {
    args.iter().any(|a| {
        a == "--force"
            || a == "--prune"
            || (SHORT_FLAGS.is_match(a) && {
                let flags = a
                    .find('o')
                    .map_or(a.as_str(), |o| a.get(..o).unwrap_or_default());
                flags.contains('f')
            })
    })
}

/// The orchestrator's push: refused unless it stays on the machine (a scratch area) or it is the renumber a land asked
/// of it ([`Probe::renumber_push`](crate::guard::Probe::renumber_push)): every branch it updates is one the land asked
/// it to renumber, of the GitHub repository the remote names; a lease (`--force-with-lease`) may replace the rebased
/// history, never a plain force (`--force`, `-f`, a `+` refspec, spelled or configured), a deletion, a prune, every
/// branch at once, a tag or a submodule. What it updates is read as git reads it ([`push_refs`]): a configured
/// `remote.<name>.push` and `push.default` count.
fn orchestrator_push(
    args: &[String],
    PushArgs {
        all,
        del,
        tags,
        recurse_submodules,
        pos,
        repo,
        ..
    }: &PushArgs,
    ctx: &Ctx<'_>,
    words: &[String],
) -> Check {
    let refused = || Ok(Some(hit(Rule::OrchestratorPush, words)));
    let remote = repo.as_deref().or(pos.first().map(String::as_str));
    if pushes_to_scratch(remote, ctx)? {
        return Ok(None);
    }
    if *all || *del || plain_force(args) || tags.every || tags.follow == Some(true) {
        return refused();
    }
    let remote_name = push_remote_name(remote, ctx)?;
    if tags.follow.is_none() && config_true("push.followTags", ctx)? {
        return refused();
    }
    if pushes_submodules(recurse_submodules.as_deref(), ctx)? {
        return refused();
    }
    if config_true(&format!("remote.{remote_name}.mirror"), ctx)? {
        return refused();
    }
    let spelled: Vec<String> = if repo.is_none() {
        pos.get(1..).unwrap_or_default().to_vec()
    } else {
        pos.clone()
    };
    let PushRefs::Specs(specs) = push_refs(&spelled, false, &remote_name, ctx)? else {
        return refused();
    };
    if specs.is_empty() {
        return refused();
    }
    let mut branches = Vec::new();
    for spec in &specs {
        if spec.starts_with('+') || spec.contains('*') || spec.starts_with(':') {
            return refused();
        }
        let Some(dst) = push_destination(spec, ctx)? else {
            return refused();
        };
        branches.push(dst);
    }
    let Some(slug) = github_repo_of(remote, ctx)? else {
        return refused();
    };
    for branch in &branches {
        if !ctx.probe.renumber_push(&slug, &branch_name(branch))? {
            return refused();
        }
    }
    Ok(None)
}

/// What a parsed push ships, and whether the guard refuses it. A plain push to a protected branch is the user's
/// `guard.push` ladder's to allow ([`Probe::protected_push`](crate::guard::Probe::protected_push), asked per
/// repository and branch); a force push to one is `guard.push-force`'s ([`Probe::force_push`](crate::guard::Probe::force_push),
/// whose answer includes `guard.push`'s). A branch deletion (`--delete`, `:branch`, `--prune`), a pattern, and a remote
/// the guard cannot read as a GitHub repository are refused whatever either says. What it updates is read as git reads
/// it ([`push_refs`]); one that updates every matching branch or every ref is refused as `--all` is.
fn judge_push(
    PushArgs {
        all,
        del,
        prune,
        force,
        pos,
        repo,
        ..
    }: &PushArgs,
    ctx: &Ctx<'_>,
    words: &[String],
) -> Check {
    let remote = repo.as_deref().or(pos.first().map(String::as_str));
    if pushes_to_scratch(remote, ctx)? {
        return Ok(None);
    }
    if *all {
        return Ok(ctx.applied(Some(hit(Rule::GitPushAll, words))));
    }
    let spelled: Vec<String> = if repo.is_none() {
        pos.get(1..).unwrap_or_default().to_vec()
    } else {
        pos.clone()
    };
    let remote_name = push_remote_name(remote, ctx)?;
    let PushRefs::Specs(specs) = push_refs(&spelled, *del, &remote_name, ctx)? else {
        return Ok(ctx.applied(Some(hit(Rule::GitPushAll, words))));
    };
    if !ctx.applies(Rule::GitPushProtected) {
        return Ok(None);
    }
    // The protected branches this push updates, each with whether it deletes the branch (`:branch`, an empty source)
    // and how it forces it.
    let mut aims: Vec<Aim> = Vec::new();
    for spec in &specs {
        let dst = if *del {
            Some(spec.clone())
        } else {
            push_destination(spec, ctx)?
        };
        if let Some(dst) = dst {
            if dst.contains('*') {
                return Ok(Some(hit(Rule::GitPushProtected, words)));
            }
            if is_protected(&dst, ctx, Some(remote_name.as_str()))? {
                let bare = spec.strip_prefix('+').unwrap_or(spec);
                aims.push(Aim {
                    branch: branch_name(&dst),
                    deletes: *del || bare.starts_with(':'),
                    forced: force.of(spec, &dst),
                });
            }
        }
    }
    settle_push(&aims, *prune, (remote, ctx), words)
}

/// One protected branch a push updates.
struct Aim {
    /// Its short name.
    branch: String,
    /// The push deletes it (`--delete`, `:branch`).
    deletes: bool,
    /// How the push forces it; `None` for a plain push.
    forced: Option<Forced>,
}

/// A destination as the ladder names a branch: its short name.
fn branch_name(dst: &str) -> String {
    HEADS_PREFIX.replace(dst, "").into_owned()
}

/// The verdict on a push that updates the protected branches `aims`: none, it is no push to a protected branch; else
/// refused when it deletes one (or prunes), or the remote is no GitHub repository, or a branch's plain push is one
/// `guard.push` refuses, or its force push one `guard.push-force` refuses (under `with-lease`, any but a pinned lease).
/// A push let through is queued for the record, written once the whole command line passes.
fn settle_push(
    aims: &[Aim],
    prune: bool,
    (remote, ctx): (Option<&str>, &Ctx<'_>),
    words: &[String],
) -> Check {
    if aims.is_empty() {
        return Ok(None);
    }
    let refused = || Ok(Some(hit(Rule::GitPushProtected, words)));
    if prune || aims.iter().any(|aim| aim.deletes) {
        return refused();
    }
    let Some(slug) = github_repo_of(remote, ctx)? else {
        return refused();
    };
    // One force push of a branch per command line: a force yes covers one, and a second one queued behind the first
    // would run on the same answer before either is recorded.
    let forced_before =
        |branch: &str, upto: usize| {
            ctx.protected_pushes.borrow().iter().any(|p| {
                p.forced.is_some() && p.repo.eq_ignore_ascii_case(&slug) && p.branch == branch
            }) || aims
                .get(..upto)
                .unwrap_or_default()
                .iter()
                .any(|a| a.forced.is_some() && a.branch == branch)
        };
    for (i, aim) in aims.iter().enumerate() {
        if aim.forced.is_some() && forced_before(&aim.branch, i) {
            return refused();
        }
        let allowed = match &aim.forced {
            None => ctx.probe.protected_push(&slug, &aim.branch)?,
            Some(forced) => ctx.probe.force_push(&slug, &aim.branch)?.lets(forced),
        };
        if !allowed {
            return refused();
        }
    }
    let mut queue = ctx.protected_pushes.borrow_mut();
    for aim in aims {
        queue.push(ProtectedPush {
            repo: slug.clone(),
            branch: aim.branch.clone(),
            forced: aim.forced.clone(),
        });
    }
    Ok(None)
}

/// The GitHub repository (`owner/name`) a push to `remote` goes to: a remote spelled as a URL names itself, a remote
/// name its configured URL. `None` when the URL is rewritten (`insteadOf`), is no github.com URL, or cannot be read.
fn github_repo_of(remote: Option<&str>, ctx: &Ctx<'_>) -> Result<Option<String>, Stop> {
    let url = match remote {
        Some(spelled) if spelled.contains(':') => spelled.to_owned(),
        _ => match configured_url(remote, ctx)? {
            Some(url) => url,
            None => return Ok(None),
        },
    };
    if rewritten(&url, ctx)? {
        return Ok(None);
    }
    Ok(github_slug(&url))
}

/// `owner/name` of a github.com URL: `https://[user[:token]@]github.com/o/n[.git]`, `ssh://git@github.com[:port]/o/n`,
/// `git@github.com:o/n[.git]`. Any other host, and any other path shape, is `None`.
pub(crate) fn github_slug(url: &str) -> Option<String> {
    let (authority, path) = if let Some((_, rest)) = url.split_once("://") {
        rest.split_once('/')?
    } else {
        url.split_once(':')?
    };
    let host = authority.rsplit('@').next()?;
    let host = host.split(':').next()?;
    if !host.eq_ignore_ascii_case("github.com") {
        return None;
    }
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, name) = path.split_once('/')?;
    let part = |p: &str| {
        !p.is_empty()
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
    };
    (part(owner) && part(name)).then(|| format!("{owner}/{name}"))
}

/// The branch a refspec pushes to: after its `:` (before it when nothing follows), the checkout's for `HEAD`/`@`, else
/// the spec itself; a leading `+` (force) dropped. `None` for a detached `HEAD`.
fn push_destination(spec: &str, ctx: &Ctx<'_>) -> Result<Option<String>, Stop> {
    let s = spec.strip_prefix('+').unwrap_or(spec);
    Ok(match s.find(':') {
        Some(colon) => {
            let after = s.get(colon + 1..).unwrap_or_default();
            Some(if after.is_empty() {
                s.get(..colon).unwrap_or_default().to_owned()
            } else {
                after.to_owned()
            })
        }
        None if s == "HEAD" || s == "@" => current_branch(ctx)?,
        None => Some(s.to_owned()),
    })
}

#[cfg(test)]
mod tests {
    use super::{github_slug, inline_alias};

    // TS INLINE_ALIAS.exec: "alias.p=push origin main" → ["p", "push origin main"]; "alias.=x", "user.name=x" → null.
    #[test]
    fn reads_an_inline_alias() {
        assert_eq!(
            inline_alias("alias.p=push origin main"),
            Some(("p", "push origin main"))
        );
        assert_eq!(inline_alias("alias.=x"), None);
        assert_eq!(inline_alias("user.name=x"), None);
    }

    #[test]
    fn reads_a_github_repository_off_its_urls_and_nothing_else() {
        for (url, slug) in [
            (
                "https://github.com/Les-Sherpas/skills.git",
                Some("Les-Sherpas/skills"),
            ),
            (
                "https://github.com/Les-Sherpas/skills",
                Some("Les-Sherpas/skills"),
            ),
            ("https://ann:tok@github.com/o/r.git/", Some("o/r")),
            ("ssh://git@github.com/o/r.git", Some("o/r")),
            ("ssh://git@github.com:22/o/r.git", Some("o/r")),
            ("git@github.com:o/r.git", Some("o/r")),
            ("git@GitHub.com:o/r", Some("o/r")),
            ("https://gitlab.com/o/r.git", None),
            ("https://github.com.evil.io/o/r.git", None),
            ("https://evil.io/github.com/o/r.git", None),
            ("git@github.com:o/r/extra.git", None),
            ("git@github.com:o", None),
            ("origin", None),
            ("/srv/git/r.git", None),
        ] {
            assert_eq!(github_slug(url).as_deref(), slug, "{url}");
        }
    }
}
