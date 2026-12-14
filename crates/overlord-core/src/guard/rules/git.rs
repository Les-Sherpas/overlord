//! git: the directory and branch a command line leaves, a push to a protected branch, and the orchestrator's one push:
//! the renumber a land asked of it ([`orchestrator_push`]).
//!
//! Left out (removed with the pipeline): `judgePush`'s `pipelineHit("push", …)` calls; the protected-branch checks
//! around them stay, and so do the probe reads before them. `physicalPath` is `Probe::physical_path`. A relative
//! `TMPDIR`/`TMP` resolves against the command's directory, where node's `resolve(value)` took the process's.

use std::collections::BTreeMap;

use crate::guard::argv::{ValueOption, option_at};
use crate::guard::path::{basename, resolve, tilde};
use crate::guard::target::in_scratch_area;
use crate::guard::{RepoForm, Rule, Run};

use super::context::{
    Check, Ctx, HEADS_PREFIX, SHORT_FLAGS, Stop, current_branch, deeper, documentalist, hit,
    is_protected, isolated, orchestrator, record, shell_line,
};
use super::expand::split_words;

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
const GIT_GLOBAL_VALUES: &[&str] = &[
    "--git-dir",
    "--namespace",
    "--super-prefix",
    "--config-env",
    "--exec-path",
];

/// `INLINE_ALIAS`, `^alias\.([^=]+)=(.*)$` (`s`): a `-c alias.<name>=<value>` setting, as `(name, value)`.
fn inline_alias(kv: &str) -> Option<(&str, &str)> {
    let rest = kv.strip_prefix("alias.")?;
    let eq = rest.find('=').filter(|&eq| eq > 0)?;
    Some((rest.get(..eq)?, rest.get(eq + 1..)?))
}

/// git's global options as read: the directory they leave, the `-c` settings and aliases, and where the subcommand
/// is.
struct GitGlobals {
    cwd: String,
    inline: BTreeMap<String, String>,
    settings: BTreeMap<String, String>,
    at: usize,
}

fn git_globals(args: &[String], cwd: &str) -> GitGlobals {
    let mut g = GitGlobals {
        at: 0,
        cwd: cwd.to_owned(),
        inline: BTreeMap::new(),
        settings: BTreeMap::new(),
    };
    while g.at < args.len() {
        let a = args.get(g.at).map_or("", String::as_str);
        let config = option_at(args, g.at, &GIT_CONFIG);
        let tree = if config.is_none() {
            option_at(args, g.at, &GIT_WORK_TREE)
        } else {
            None
        };
        if a == "-C" {
            g.at += 1;
            g.cwd = resolve(&g.cwd, args.get(g.at).map_or(".", String::as_str));
        } else if let Some(config) = config {
            let kv = config.value.unwrap_or_default();
            if let Some(eq) = kv.find('=').filter(|&eq| eq > 0) {
                g.settings.insert(
                    kv.get(..eq).unwrap_or_default().to_owned(),
                    kv.get(eq + 1..).unwrap_or_default().to_owned(),
                );
            }
            if let Some((name, value)) = inline_alias(&kv) {
                g.inline.insert(name.to_owned(), value.to_owned());
            }
            g.at = config.end;
        } else if let Some(tree) = tree {
            g.cwd = resolve(&g.cwd, tree.value.as_deref().unwrap_or("."));
            g.at = tree.end;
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

pub fn git(args: &[String], ctx: &mut Ctx<'_>) -> Check {
    let GitGlobals {
        at,
        cwd,
        inline,
        settings,
    } = git_globals(args, &ctx.cwd);
    let Some(sub) = args.get(at) else {
        return Ok(None);
    };
    let rest = args.get(at + 1..).unwrap_or_default();
    // git turns only `git <sub> --help` into `git help <sub>`; a `-h` elsewhere may be an option's value.
    if sub == "help" || matches!(rest.first().map(String::as_str), Some("--help" | "-h")) {
        return Ok(None);
    }
    if documentalist(ctx.who) && refused_to_documentalist(sub, &cwd, ctx)? {
        let words: Vec<String> = std::iter::once("git".to_owned())
            .chain(args.iter().cloned())
            .collect();
        return Ok(Some(hit(Rule::DocumentalistDelivery, &words)));
    }
    let mut c = Ctx {
        cwd: cwd.clone(),
        ..ctx.clone()
    };
    if writes_remotes(sub, rest) {
        // The probe answers with the URLs this command is about to replace.
        ctx.remotes_written = true;
        c.remotes_written = true;
    }
    let key = format!("git:{sub}");
    if let Some(alias) = alias_of(sub, &key, &inline, &cwd, ctx)? {
        let mut inner = deeper(&c, Some(key.as_str()), None);
        return expand_alias(&alias, rest, &c, &mut inner);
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
    subcommand(sub, args, rest, &c, &settings)
}

/// What `git <sub> <rest>` does to the line's state, and a push's verdict. `args` are git's own words, the global
/// options included; `settings` the `-c` ones.
fn subcommand(
    sub: &str,
    args: &[String],
    rest: &[String],
    c: &Ctx<'_>,
    settings: &BTreeMap<String, String>,
) -> Check {
    match sub {
        "checkout" | "switch" => {
            checkout(rest, c);
            Ok(None)
        }
        "worktree" => {
            worktree(rest, c);
            Ok(None)
        }
        "config" => define_alias(rest, c),
        "push" | "send-pack" => {
            let words: Vec<String> = std::iter::once("git".to_owned())
                .chain(args.iter().cloned())
                .collect();
            push(rest, c, &words, settings)
        }
        _ => Ok(None),
    }
}

/// The alias `git <sub>` runs: one a `-c` gives, one written earlier on this command line, or the repository's. A git
/// command is never an alias, nor is an alias inside its own expansion.
fn alias_of(
    sub: &str,
    key: &str,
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
    let key = format!("git:{name}");
    if args.iter().any(|a| a == "--unset" || a == "--unset-all") {
        ctx.aliases_written.borrow_mut().remove(&key);
        return Ok(None);
    }
    let Some(value) = args.get(at + 1) else {
        return Ok(None);
    };
    let mut scratch = Ctx {
        seen: None,
        ..isolated(ctx, Some(None))
    };
    let verdict = expand_alias(value, &[], ctx, &mut scratch)?;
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
fn pushes_to_scratch(
    remote: Option<&str>,
    ctx: &Ctx<'_>,
    inline: &BTreeMap<String, String>,
) -> Result<bool, Stop> {
    if ctx.remotes_written {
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
        None => match configured_url(remote, ctx, inline)? {
            Some(url) => url,
            None => return Ok(false),
        },
    };
    if rewritten(&url, ctx, inline)? {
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

/// The URL a push to a remote name goes to, as git picks it: any `pushurl` before any `url`, a `-c` setting before
/// the configured one of the same key (they are one config, the command line's read last).
fn configured_url(
    remote: Option<&str>,
    ctx: &Ctx<'_>,
    inline: &BTreeMap<String, String>,
) -> Result<Option<String>, Stop> {
    let key = format!("remote.{}", push_remote_name(remote, ctx)?);
    for name in [format!("{key}.pushurl"), format!("{key}.url")] {
        if let Some(url) = inline.get(&name) {
            return Ok(Some(url.clone()));
        }
        if let Some(url) = ctx.probe.config(&ctx.cwd, &name)? {
            return Ok(Some(url));
        }
    }
    Ok(None)
}

/// Whether git rewrites `url` before pushing: a `-c` or configured `url.<base>.insteadOf`/`pushInsteadOf` whose value
/// starts it.
fn rewritten(url: &str, ctx: &Ctx<'_>, inline: &BTreeMap<String, String>) -> Result<bool, Stop> {
    let mut inline_rewrites = inline.iter().filter_map(|(key, value)| {
        let key = key.to_ascii_lowercase();
        (key.starts_with("url.")
            && (key.ends_with(".insteadof") || key.ends_with(".pushinsteadof")))
        .then_some(value)
    });
    if inline_rewrites.any(|prefix| url.starts_with(prefix.as_str())) {
        return Ok(true);
    }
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
    /// `--force`, `-f`, `--force-with-lease`, `--force-if-includes`, or `--prune` (which deletes remote branches): a
    /// push that may rewrite or remove what the remote holds.
    force: bool,
    pos: Vec<String>,
    repo: Option<String>,
}

/// `args` read as a push; `None` for a dry run, which ships nothing.
fn parse_push_args(args: &[String]) -> Option<PushArgs> {
    let mut dry = false;
    let mut del = false;
    let mut force = false;
    let mut all = false;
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
        } else if a == "-n" || a == "--dry-run" {
            dry = true;
        } else if a == "-d" || a == "--delete" {
            del = true;
        } else if a == "--force"
            || a == "--force-if-includes"
            || a == "--prune"
            || a.starts_with("--force-with-lease")
        {
            force = true;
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
            force = force || flags.contains('f');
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
        force,
        pos,
        repo,
    })
}

fn push(
    args: &[String],
    ctx: &Ctx<'_>,
    words: &[String],
    inline: &BTreeMap<String, String>,
) -> Check {
    match parse_push_args(args) {
        Some(parsed) => {
            if orchestrator(ctx.who)
                && orchestrator_push(args, &parsed, ctx, words, inline)?.is_some()
            {
                return Ok(Some(hit(Rule::OrchestratorPush, words)));
            }
            judge_push(&parsed, ctx, words, inline)
        }
        None => Ok(None),
    }
}

/// The orchestrator's push: refused unless it stays on the machine (a scratch area) or it is the renumber a land asked
/// of it ([`Probe::renumber_push`](crate::guard::Probe::renumber_push)): every branch it updates is one the land asked
/// it to renumber, of the GitHub repository the remote names; a lease (`--force-with-lease`) may replace the rebased
/// history, never a plain force (`--force`, `-f`, a `+` refspec), a deletion, a prune or every branch at once.
fn orchestrator_push(
    args: &[String],
    PushArgs {
        all,
        del,
        pos,
        repo,
        ..
    }: &PushArgs,
    ctx: &Ctx<'_>,
    words: &[String],
    inline: &BTreeMap<String, String>,
) -> Check {
    let refused = || Ok(Some(hit(Rule::OrchestratorPush, words)));
    let remote = repo.as_deref().or(pos.first().map(String::as_str));
    if pushes_to_scratch(remote, ctx, inline)? {
        return Ok(None);
    }
    let plain_force = args.iter().any(|a| {
        a == "--force"
            || a == "--prune"
            || (SHORT_FLAGS.is_match(a) && {
                let flags = a
                    .find('o')
                    .map_or(a.as_str(), |o| a.get(..o).unwrap_or_default());
                flags.contains('f')
            })
    });
    if *all || *del || plain_force {
        return refused();
    }
    let specs: Vec<String> = if repo.is_none() {
        pos.get(1..).unwrap_or_default().to_vec()
    } else {
        pos.clone()
    };
    let mut branches = Vec::new();
    if specs.is_empty() {
        let Some(branch) = current_branch(ctx)? else {
            return refused();
        };
        branches.push(branch);
    }
    for spec in &specs {
        if spec.starts_with('+') || spec.contains('*') || spec.starts_with(':') {
            return refused();
        }
        let Some(dst) = push_destination(spec, ctx)? else {
            return refused();
        };
        branches.push(dst);
    }
    let Some(slug) = github_repo_of(remote, ctx, inline)? else {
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
/// repository and branch); a force push, a branch deletion, a pattern, and a remote the guard cannot read as a GitHub
/// repository are refused whatever the ladder says.
fn judge_push(
    PushArgs {
        all,
        del,
        force,
        pos,
        repo,
    }: &PushArgs,
    ctx: &Ctx<'_>,
    words: &[String],
    inline: &BTreeMap<String, String>,
) -> Check {
    let remote = repo.as_deref().or(pos.first().map(String::as_str));
    if pushes_to_scratch(remote, ctx, inline)? {
        return Ok(None);
    }
    if *all {
        return Ok(Some(hit(Rule::GitPushAll, words)));
    }
    let mut specs: Vec<String> = if repo.is_none() {
        pos.get(1..).unwrap_or_default().to_vec()
    } else {
        pos.clone()
    };
    let remote_name = remote.unwrap_or("origin");
    // The protected branches this push updates, each with whether its refspec is no plain push: forced (`+`) or a
    // deletion (`:branch`, an empty source).
    let mut aims: Vec<(String, bool)> = Vec::new();
    if specs.is_empty() && !del {
        let configured = ctx
            .probe
            .config(&ctx.cwd, &format!("remote.{remote_name}.push"))?;
        let Some(configured) = configured else {
            let Some(branch) = current_branch(ctx)? else {
                return Ok(None);
            };
            if is_protected(&branch, ctx, Some(remote_name))? {
                aims.push((branch_name(&branch), false));
            }
            let mode = ctx.probe.config(&ctx.cwd, "push.default")?;
            let upstream = ctx
                .probe
                .config(&ctx.cwd, &format!("branch.{branch}.merge"))?;
            if let Some(upstream) = upstream
                && matches!(mode.as_deref(), Some("upstream" | "tracking"))
                && is_protected(&upstream, ctx, Some(remote_name))?
            {
                aims.push((branch_name(&upstream), false));
            }
            return settle_push(&aims, (*del, *force), (remote, ctx, inline), words);
        };
        specs.push(configured);
    }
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
            if is_protected(&dst, ctx, Some(remote_name))? {
                let bare = spec.strip_prefix('+').unwrap_or(spec);
                aims.push((
                    branch_name(&dst),
                    spec.starts_with('+') || bare.starts_with(':'),
                ));
            }
        }
    }
    settle_push(&aims, (*del, *force), (remote, ctx, inline), words)
}

/// A destination as the ladder names a branch: its short name.
fn branch_name(dst: &str) -> String {
    HEADS_PREFIX.replace(dst, "").into_owned()
}

/// The verdict on a push that updates the protected branches `aims`: none, it is no push to a protected branch; else
/// refused when it deletes or forces, or the remote is no GitHub repository, or the ladder allows a branch to none
/// (the push is then queued for the record, written once the whole command line passes).
fn settle_push(
    aims: &[(String, bool)],
    (del, force): (bool, bool),
    (remote, ctx, inline): (Option<&str>, &Ctx<'_>, &BTreeMap<String, String>),
    words: &[String],
) -> Check {
    if aims.is_empty() {
        return Ok(None);
    }
    let refused = || Ok(Some(hit(Rule::GitPushProtected, words)));
    if del || force || aims.iter().any(|(_, plus)| *plus) {
        return refused();
    }
    let Some(slug) = github_repo_of(remote, ctx, inline)? else {
        return refused();
    };
    for (branch, _) in aims {
        if !ctx.probe.protected_push(&slug, branch)? {
            return refused();
        }
    }
    let mut queue = ctx.protected_pushes.borrow_mut();
    for (branch, _) in aims {
        queue.push((slug.clone(), branch.clone()));
    }
    Ok(None)
}

/// The GitHub repository (`owner/name`) a push to `remote` goes to: a remote spelled as a URL names itself, a remote
/// name its configured URL. `None` when the URL is rewritten (`insteadOf`), is no github.com URL, or cannot be read.
fn github_repo_of(
    remote: Option<&str>,
    ctx: &Ctx<'_>,
    inline: &BTreeMap<String, String>,
) -> Result<Option<String>, Stop> {
    let url = match remote {
        Some(spelled) if spelled.contains(':') => spelled.to_owned(),
        _ => match configured_url(remote, ctx, inline)? {
            Some(url) => url,
            None => return Ok(None),
        },
    };
    if rewritten(&url, ctx, inline)? {
        return Ok(None);
    }
    Ok(github_slug(&url))
}

/// `owner/name` of a github.com URL: `https://[user[:token]@]github.com/o/n[.git]`, `ssh://git@github.com[:port]/o/n`,
/// `git@github.com:o/n[.git]`. Any other host, and any other path shape, is `None`.
fn github_slug(url: &str) -> Option<String> {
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
    use super::{github_slug, inline_alias, parse_push_args, writes_remotes};

    fn v(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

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

    // TS parsePushArgs: "-onone origin main" pushes; "-no x origin" is a dry run; "-fd origin x" deletes.
    #[test]
    fn reads_a_push() {
        assert_eq!(
            parse_push_args(&v(&["-onone", "origin", "main"])).map(|p| p.pos),
            Some(v(&["origin", "main"]))
        );
        assert!(parse_push_args(&v(&["-no", "x", "origin"])).is_none());
        assert_eq!(
            parse_push_args(&v(&["-fd", "origin", "x"])).map(|p| p.del),
            Some(true)
        );
        assert_eq!(
            parse_push_args(&v(&["--repo=r", "main"])).and_then(|p| p.repo),
            Some("r".to_owned())
        );
    }

    #[test]
    fn reads_force_and_prune_as_a_force() {
        let force = |words: &[&str]| parse_push_args(&v(words)).map(|p| p.force);
        for forced in [
            &["--force", "origin", "main"][..],
            &["-f", "origin", "main"],
            &["-uf", "origin", "main"],
            &["--force-with-lease", "origin", "main"],
            &["--force-with-lease=main:abc", "origin", "main"],
            &["--force-if-includes", "origin", "main"],
            &["--prune", "origin", "main"],
        ] {
            assert_eq!(force(forced), Some(true), "{forced:?}");
        }
        assert_eq!(force(&["origin", "main"]), Some(false));
        assert_eq!(force(&["-u", "origin", "main"]), Some(false));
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

    // TS writesRemotes: `config user.name x` (two operands) and `remote set-url` write; `config --get x` does not.
    #[test]
    fn tells_a_remote_write() {
        assert!(writes_remotes("config", &v(&["user.name", "x"])));
        assert!(writes_remotes("remote", &v(&["set-url", "origin", "/x"])));
        assert!(!writes_remotes("config", &v(&["--get", "x"])));
        assert!(!writes_remotes("remote", &v(&["-v"])));
    }
}
