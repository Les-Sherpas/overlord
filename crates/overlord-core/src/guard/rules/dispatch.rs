//! The interpreter's walk: a script's commands, their substitutions and assignments,
//! then the program each one starts.
//!
//! A context a command changes in place (`cd`'s directory, a remote write) is a `&mut Ctx`; `run_text`, which is only
//! ever handed a fresh context, reads a copy of the one it is given. The shell builtins are the `builtin` match.

use std::cell::RefCell;
use std::rc::Rc;

use crate::guard::path::{basename, resolve, tilde};
use crate::guard::shell::{Command, ParseLimits, Script, Segment, Word, literal, parse};
use crate::guard::{FileKind, Hit, Rule, Run};
use crate::json::js_integer;

use super::channels::{host_barred, host_files, host_reach, launch_store_paths, names_host_file};
use super::code::code_verdict;
use super::context::{
    COMMAND_ENV, Check, ChildPositional, Ctx, DefKey, FOUND, IDENTITY, OPAQUE, Reading, Stop,
    assignment, deeper, guard_path, hit, injects_git_config, isolated, prefixed, record,
    relocates_git, shell_line, within_depth,
};
use super::expand::{fed_found, fields, output_found, process_texts, stdin_text, stdout_text};
use super::gh::{gh, hub};
use super::git::git;
use super::http::http;
use super::launchers::launches_unseen;
use super::overlord::overlord;
use super::programs::{
    AS_TEXT, HTTP, JS, PYTHON, SHELLS, Wrapped, as_text, env_strips, find_exec_bodies,
    forges_identity, is_text_only, is_wrapper, kills_by_pattern, runs_code, sets_git_config,
    starts_harness, unwrap, written_operands, xargs_placeholder,
};
use super::tools::{TOOL_COMMANDS, tool_input, tool_verdict};
use super::vault::{assigns_vault_session, expands_vault_session, sets_vault_session, vault_habit};
use super::writes::{controls_git, outside_main};

/// The flags whose value is prose: a note, a body, a title, a reason, a status line.
const TEXT_FLAGS: &[&str] = &[
    "--note",
    "--body",
    "--title",
    "--reason",
    "--status",
    "--message",
    "--subject",
];

/// A text the reader shows for what this checker could not evaluate.
fn shown(word: &str) -> String {
    word.replace(FOUND, "$(…)").replace(OPAQUE, "$(…)")
}

/// Whether `words[at]` is the value of a text flag: after `--note`, or `--note=…` itself.
fn is_text_value(words: &[Word], at: usize) -> bool {
    let before = at
        .checked_sub(1)
        .and_then(|b| literal(words.get(b).map_or(&[][..], Vec::as_slice)));
    if before.is_some_and(|b| TEXT_FLAGS.contains(&b.as_str())) {
        return true;
    }
    match words.get(at).and_then(|w| w.first()) {
        Some(Segment::Lit { text, .. }) => TEXT_FLAGS
            .iter()
            .any(|flag| text.starts_with(&format!("{flag}="))),
        _ => false,
    }
}

pub(crate) fn run_script(script: &Script, ctx: &mut Ctx<'_>) -> Check {
    within_depth(ctx)?;
    {
        let mut defs = ctx.defs.borrow_mut();
        for (name, body) in &script.functions {
            defs.functions.insert(name.clone(), Rc::new(body.clone()));
        }
    }
    for cmd in &script.commands {
        // A function body is checked where it is defined too, in a scratch context: its `cd` and assignments only
        // happen when it is called, the arguments it will get are unknown, and its git calls are made only then.
        let verdict = if cmd.in_function.is_none() {
            run_command(cmd, ctx)?
        } else {
            run_command(
                cmd,
                &mut Ctx {
                    seen: None,
                    ..isolated(ctx, ChildPositional::Unknown)
                },
            )?
        };
        if verdict.is_some() {
            return Ok(verdict);
        }
    }
    Ok(None)
}

pub(crate) fn run_text(text: &str, ctx: &Ctx<'_>) -> Check {
    let script = parse(text, ParseLimits::default())?;
    run_script(&script, &mut ctx.clone())
}

fn run_command(cmd: &Command, ctx: &mut Ctx<'_>) -> Check {
    if let Some(refused) = ctx.applied(expands_vault_session(cmd)) {
        return Ok(Some(refused));
    }
    // Substitutions run before the command that holds them, process substitutions in redirections too.
    let holders = cmd
        .words
        .iter()
        .enumerate()
        .map(|(at, word)| (Some(at), word))
        .chain(cmd.herestring.iter().map(|word| (None, word)))
        .chain(cmd.reads.iter().map(|word| (None, word)))
        .chain(cmd.writes.iter().map(|word| (None, word)));
    // A refusal found in quoted text is only text the session quoted, so the command that holds it is still checked: its own
    // refusal, the one that really runs, outranks it.
    let mut in_text: Option<Hit> = None;
    for (text, word) in holders {
        let mut subs = Vec::new();
        substitutions(word, false, &mut subs);
        for (script, quoted) in subs {
            let Some(verdict) = run_script(script, &mut isolated(ctx, ChildPositional::Inherit))?
            else {
                continue;
            };
            if !(quoted && text.is_some_and(|at| is_text_value(&cmd.words, at))) {
                return Ok(Some(verdict));
            }
            if in_text.is_none() {
                in_text = Some(Hit {
                    in_text: true,
                    ..verdict
                });
            }
        }
    }
    Ok(run_outer(cmd, ctx)?.or(in_text))
}

/// The command substitutions bash runs to expand `word`, in order, with whether each is quoted: its own, and those
/// in a parameter's operator word (`${X:-$(…)}`, `${X/a/$(…)}`, `$(( $(…) ))`), however deep.
fn substitutions<'a>(word: &'a [Segment], quoted: bool, out: &mut Vec<(&'a Script, bool)>) {
    for seg in word {
        match seg {
            Segment::Sub {
                script, quoted: q, ..
            } => out.push((script, quoted || *q)),
            Segment::Param {
                arg: Some(arg),
                quoted: q,
                ..
            } => {
                for c in &arg.commands {
                    let words = c
                        .words
                        .iter()
                        .chain(&c.herestring)
                        .chain(&c.reads)
                        .chain(&c.writes);
                    for w in words {
                        substitutions(w, quoted || *q, out);
                    }
                }
            }
            Segment::Param { .. } | Segment::Lit { .. } => {}
        }
    }
}

/// The command itself, once its substitutions ran: its redirections, its assignments, then the program it runs.
fn run_outer(cmd: &Command, ctx: &mut Ctx<'_>) -> Check {
    let words = fields(&cmd.words, ctx)?;
    let assigned: Vec<(String, String)> = words.iter().map_while(|w| assignment(w)).collect();
    let start = assigned.len();
    if let Some(refused) = redirect_writes(cmd, &words, start, ctx)? {
        return Ok(Some(refused));
    }
    if let Some(refused) = redirect_reads(cmd, &words, ctx)? {
        return Ok(Some(refused));
    }
    if ctx.applies(Rule::IdentityForge)
        && assigned
            .iter()
            .any(|(name, _)| IDENTITY.contains(&name.as_str()))
    {
        return Ok(Some(hit(Rule::IdentityForge, &words)));
    }
    // A variable that hands git config, set for one command or for the shell (which keeps it for the session's
    // later calls, exported or not): the guard never reads the config it gives a push.
    if ctx.applies(Rule::GitConfigInjected)
        && assigned.iter().any(|(name, _)| injects_git_config(name))
    {
        return Ok(Some(hit(Rule::GitConfigInjected, &words)));
    }
    if let Some(refused) = assigned_verdict(&assigned, &words, ctx)? {
        return Ok(Some(refused));
    }
    if let Some(refused) = ctx.applied(assigns_vault_session(&assigned)) {
        return Ok(Some(refused));
    }
    if start == words.len() {
        ctx.defs.borrow_mut().vars.extend(assigned);
        return Ok(None);
    }
    dispatch(words.get(start..).unwrap_or_default(), cmd, ctx)
}

/// The command's output redirections, each recorded as a write and checked ([`redirected_write`]); `leading` counts
/// the assignments before its program, whose output is what a redirection writes.
fn redirect_writes(cmd: &Command, words: &[String], leading: usize, ctx: &Ctx<'_>) -> Check {
    for word in &cmd.writes {
        // `> >(cmd)` writes into a process, not a file.
        if word
            .iter()
            .all(|seg| matches!(seg, Segment::Sub { proc_: true, .. }))
        {
            continue;
        }
        let printed = match words.get(leading..) {
            Some(head) if !head.is_empty() => stdout_text(head, cmd, ctx)?,
            _ => None,
        };
        for path in fields(std::slice::from_ref(word), ctx)? {
            let refused = record(
                ctx,
                Run::Write {
                    path: guard_path(&ctx.cwd, &path),
                },
            );
            if refused.is_some() {
                return Ok(refused);
            }
            if let Some(refused) = redirected_write(&path, printed.clone(), words, ctx)? {
                return Ok(Some(refused));
            }
        }
    }
    Ok(None)
}

/// The command's input redirections: one reading a host file is refused to a session barred from them.
fn redirect_reads(cmd: &Command, words: &[String], ctx: &Ctx<'_>) -> Check {
    let read = fields(&cmd.reads, ctx)?;
    if read.is_empty() {
        return Ok(None);
    }
    if let Some(refused) = launch_store_paths(read.iter().map(String::as_str), &ctx.cwd, ctx.probe)?
    {
        return Ok(Some(refused));
    }
    let files = host_files(ctx.probe)?;
    if ctx.applies(Rule::SessionHostReach)
        && read
            .iter()
            .any(|path| names_host_file(path, &ctx.cwd, &files))
        && host_barred(ctx.who)
    {
        let shown: Vec<String> = words
            .iter()
            .cloned()
            .chain(std::iter::once("<".to_owned()))
            .chain(read.iter().cloned())
            .collect();
        return Ok(Some(hit(Rule::SessionHostReach, &shown)));
    }
    Ok(None)
}

/// A redirection into `path` for a session outside main: refused when it writes git hooks or git, gh or ssh config;
/// otherwise remembered as written on this line, with `printed` as its text when it is known.
fn redirected_write(path: &str, printed: Option<String>, words: &[String], ctx: &Ctx<'_>) -> Check {
    if ctx.applies(Rule::GitControlWrite)
        && outside_main(ctx.who)
        && controls_git(path, &ctx.cwd, ctx.probe)?
    {
        let shown: Vec<String> = words
            .iter()
            .cloned()
            .chain(["> ".to_owned() + path])
            .collect();
        return Ok(Some(hit(Rule::GitControlWrite, &shown)));
    }
    note_write(path, printed, ctx)?;
    Ok(None)
}

/// Remembers that this command line writes `path`: its text when `printed` is known and nothing else wrote or holds
/// the file (an append to a file already there would not be that text), unknown otherwise.
fn note_write(path: &str, printed: Option<String>, ctx: &Ctx<'_>) -> Result<(), Stop> {
    let home = ctx.probe.env("HOME")?;
    let absolute = resolve(&ctx.cwd, &tilde(path, home.as_deref()));
    // A host that cannot tell what is there (a node read from the central) leaves the text unknown, never the write refused.
    let fresh = |ctx: &Ctx<'_>| {
        !ctx.written.borrow().contains_key(&absolute)
            && matches!(
                ctx.probe.file_kind(&absolute),
                Ok(FileKind::Missing | FileKind::Binary)
            )
    };
    let known = printed.filter(|_| fresh(ctx));
    ctx.written.borrow_mut().insert(absolute, known);
    Ok(())
}

/// A program that writes the files its arguments name (`tee`, `cp`, `curl -o`, `sed -i`…): refused for a session outside
/// main when one is git hooks or git, gh or ssh config; each is remembered as written on this line, its text unknown.
fn writing_program(name: &str, rest: &[String], words: &[String], ctx: &Ctx<'_>) -> Check {
    for target in written_operands(name, rest) {
        if target == "-" {
            continue;
        }
        if ctx.applies(Rule::GitControlWrite)
            && outside_main(ctx.who)
            && controls_git(&target, &ctx.cwd, ctx.probe)?
        {
            return Ok(Some(hit(Rule::GitControlWrite, words)));
        }
        if !matches!(name, "chmod" | "touch") {
            note_write(&target, None, ctx)?;
        }
    }
    Ok(None)
}

/// The variables a command line assigns (`X=v cmd`, `export X=v`, `env X=v cmd`): refused when one moves git's or gh's
/// config to a value other than the session's own, or holds a command line (`GIT_PAGER`, `GIT_SSH_COMMAND`…) that is
/// itself refused.
fn assigned_verdict(pairs: &[(String, String)], words: &[String], ctx: &Ctx<'_>) -> Check {
    for (name, value) in pairs {
        if ctx.applies(Rule::GitConfigInjected)
            && relocates_git(name)
            && ctx.probe.env(name)?.as_deref() != Some(value.as_str())
        {
            return Ok(Some(hit(Rule::GitConfigInjected, words)));
        }
    }
    for (name, value) in pairs {
        if !COMMAND_ENV.contains(&name.as_str()) || value.is_empty() {
            continue;
        }
        let scratch = Ctx {
            seen: None,
            ..isolated(ctx, ChildPositional::Inherit)
        };
        if let Some(verdict) = run_text(value, &scratch)? {
            return Ok(Some(Hit {
                matched: words.join(" "),
                ..verdict
            }));
        }
    }
    Ok(None)
}

/// The programs an unresolved command word is checked as: each guarded one.
const GUARDED_PROGRAMS: [&str; 8] = ["gh", "hub", "git", "curl", "wget", "http", "xh", "overlord"];

/// A command word this checker cannot resolve (`$(which gh)`, `${X#y}`): its arguments are checked as each guarded
/// program would read them, and the first refusal stands. Not every unresolved word is refused — ordinary commands
/// start with one (`$(git rev-parse --show-toplevel)/scripts/x.sh`), and a refusal stops the command.
fn unresolved(head: &str, rest: &[String], cmd: &Command, ctx: &Ctx<'_>) -> Check {
    for program in GUARDED_PROGRAMS {
        // A guess at what the word runs: refused if any reading merges, never recorded as a git call it made.
        let mut guess = Ctx {
            seen: None,
            ..isolated(ctx, ChildPositional::Inherit)
        };
        if let Some(verdict) = dispatch(&prefixed(program, rest), cmd, &mut guess)?
            .filter(|verdict| verdict.rule != Rule::GhAdmin)
        {
            return Ok(Some(Hit {
                rule: verdict.rule,
                matched: prefixed(&shown(head), rest).join(" "),
                in_text: false,
            }));
        }
    }
    Ok(None)
}

fn declare_builtin(rest: &[String], words: &[String], ctx: &Ctx<'_>) -> Check {
    let pairs: Vec<Option<(String, String)>> = rest.iter().map(|a| assignment(a)).collect();
    if ctx.applies(Rule::IdentityForge)
        && pairs
            .iter()
            .flatten()
            .any(|(name, _)| IDENTITY.contains(&name.as_str()))
    {
        return Ok(Some(hit(Rule::IdentityForge, words)));
    }
    // `export GIT_DIR` exports a value set before as much as `export GIT_DIR=x` does.
    if ctx.applies(Rule::GitConfigInjected)
        && rest.iter().zip(&pairs).any(|(word, pair)| match pair {
            Some((name, _)) => injects_git_config(name),
            None => injects_git_config(word),
        })
    {
        return Ok(Some(hit(Rule::GitConfigInjected, words)));
    }
    let assigned: Vec<(String, String)> = pairs.into_iter().flatten().collect();
    if let Some(refused) = assigned_verdict(&assigned, words, ctx)? {
        return Ok(Some(refused));
    }
    ctx.defs.borrow_mut().vars.extend(assigned);
    Ok(None)
}

fn shift_builtin(rest: &[String], ctx: &Ctx<'_>) {
    let n = match rest.first() {
        None => Some(1),
        Some(count) => js_integer(count),
    };
    let mut positional = ctx.positional.borrow_mut();
    // A count this checker cannot read, or a shift past the end (bash refuses it), leaves them unknown.
    let next = match (
        positional.as_deref(),
        n.and_then(|n| usize::try_from(n).ok()),
    ) {
        (Some(list), Some(n)) => list.get(n..).map(Rc::from),
        _ => None,
    };
    *positional = next;
}

fn cd_builtin(rest: &[String], ctx: &mut Ctx<'_>) -> Result<(), Stop> {
    let home = ctx.probe.env("HOME")?;
    let dir = match rest.iter().find(|a| !a.starts_with('-')) {
        Some(dir) => tilde(dir, home.as_deref()),
        None => home.unwrap_or_else(|| ctx.cwd.clone()),
    };
    ctx.cwd = resolve(&ctx.cwd, &dir);
    Ok(())
}

/// A shell builtin or a guarded program, read by name: its own effect on the checker, or its
/// verdict; `None` when `name` is none of them.
fn builtin(
    name: &str,
    rest: &[String],
    words: &[String],
    cmd: &Command,
    ctx: &mut Ctx<'_>,
) -> Option<Check> {
    Some(match name {
        "alias" => define_aliases(rest, ctx),
        "unalias" => {
            let mut defs = ctx.defs.borrow_mut();
            for n in rest {
                defs.aliases.remove(n);
            }
            Ok(None)
        }
        "export" | "declare" | "typeset" | "local" | "readonly" => {
            declare_builtin(rest, words, ctx)
                .map(|verdict| verdict.or_else(|| ctx.applied(sets_vault_session(name, rest))))
        }
        // A variable read from found PIDs, or looping over them, holds them.
        "read" => read_builtin(rest, cmd, ctx)
            .map(|verdict| verdict.or_else(|| ctx.applied(sets_vault_session(name, rest)))),
        "for" => {
            bind_loop_variable(rest, ctx);
            Ok(None)
        }
        "unset" => {
            if rest.first().is_none_or(|a| a != "-f") {
                let mut defs = ctx.defs.borrow_mut();
                for n in rest.iter().filter(|a| IDENTITY.contains(&a.as_str())) {
                    defs.stripped.insert(n.clone());
                }
            }
            Ok(None)
        }
        "set" => {
            let refused = ctx.applied(sets_vault_session(name, rest));
            if refused.is_none() {
                set_positional(rest, ctx);
            }
            Ok(refused)
        }
        "shift" => {
            shift_builtin(rest, ctx);
            Ok(None)
        }
        "cd" | "pushd" => cd_builtin(rest, ctx).map(|()| None),
        "eval" => run_text(&rest.join(" "), &deeper(ctx, None, None)),
        "source" | "." => source(rest, cmd, ctx),
        // `-delete` writes where it starts from, so the run is read before the `-exec` bodies it may hold.
        "find" => match record(
            ctx,
            Run::Exec {
                name: "find".to_owned(),
                args: rest.to_vec(),
                cwd: ctx.cwd.clone(),
            },
        ) {
            Some(refused) => Ok(Some(refused)),
            None => find_exec(rest, cmd, ctx),
        },
        "gh" => gh(rest, ctx),
        "hub" => hub(rest, ctx),
        "git" => git(rest, ctx),
        "overlord" => overlord(rest, ctx),
        _ => return None,
    })
}

/// `for NAME in WORDS`, and `for NAME` over the positional parameters: what NAME holds in the body. The parser reads a
/// body once for each of a list of plain words, setting NAME before each turn, so what is left here is a list it did
/// not unroll: one word is NAME's value, found PIDs are found PIDs, anything else (a glob, a command's output) is
/// unknown. `for ((…))` has no variable.
fn bind_loop_variable(rest: &[String], ctx: &Ctx<'_>) {
    let Some((name, list)) = rest.split_first() else {
        return;
    };
    if assignment(&format!("{name}=")).is_none() {
        return;
    }
    let words: Vec<String> = if list.first().is_some_and(|a| a == "in") {
        list.get(1..).unwrap_or_default().to_vec()
    } else {
        ctx.positional
            .borrow()
            .as_deref()
            .map_or_else(|| vec![OPAQUE.to_owned()], <[String]>::to_vec)
    };
    let value = if words.iter().any(|w| w.contains(FOUND)) {
        FOUND.to_owned()
    } else if let [only] = words.as_slice() {
        only.clone()
    } else {
        OPAQUE.to_owned()
    };
    ctx.defs.borrow_mut().vars.insert(name.clone(), value);
}

/// `read NAME…`: the names hold what the command is fed. Found PIDs stay found; any other input is not known.
fn read_builtin(rest: &[String], cmd: &Command, ctx: &Ctx<'_>) -> Check {
    let value = if output_found(cmd.piped_from.as_deref(), ctx)? || fed_found(cmd, ctx)? {
        FOUND
    } else {
        OPAQUE
    };
    let mut defs = ctx.defs.borrow_mut();
    for name in read_builtin_targets(rest) {
        defs.vars.insert(name, value.to_owned());
    }
    Ok(None)
}

/// An alias or a function by that name, not already being expanded: its expansion's verdict. `Skipped` when the name
/// is neither, so the caller reads it as a command.
fn expand_definition(head: &str, rest: &[String], ctx: &Ctx<'_>) -> Result<Reading, Stop> {
    let alias_key = DefKey::ShellAlias(head.to_owned());
    let alias = if ctx.expanding.contains(&alias_key) {
        None
    } else {
        let defs = ctx.defs.borrow();
        defs.aliases
            .get(head)
            .or_else(|| ctx.rc.aliases.get(head))
            .cloned()
    };
    if let Some(alias) = alias {
        let line = shell_line(&alias, rest);
        return run_text(&line, &deeper(ctx, Some(alias_key), None)).map(Reading::Verdict);
    }
    // An rc definition that does not parse: what it runs is unknown, so a call to it is refused, unless the session
    // defined the name again since.
    if ctx.applies(Rule::ParseLimit)
        && !ctx.defs.borrow().functions.contains_key(head)
        && let Some(why) = ctx.rc.unreadable.get(head)
    {
        return Ok(Reading::Verdict(Some(Hit {
            rule: Rule::ParseLimit,
            matched: format!("`{head}`, a definition of the shell's rc: {why}"),
            in_text: false,
        })));
    }
    let fn_key = DefKey::Function(head.to_owned());
    let body = if ctx.expanding.contains(&fn_key) {
        None
    } else {
        let defs = ctx.defs.borrow();
        defs.functions
            .get(head)
            .or_else(|| ctx.rc.functions.get(head))
            .cloned()
    };
    let Some(body) = body else {
        return Ok(Reading::Skipped);
    };
    let mut call = deeper(ctx, Some(fn_key), Some(rest.to_vec()));
    for c in body.iter() {
        let verdict = run_command(c, &mut call)?;
        if verdict.is_some() {
            return Ok(Reading::Verdict(verdict));
        }
    }
    Ok(Reading::Verdict(None))
}

/// A wrapper (`env`, `sudo`, `nohup`, …) around another command: that command's verdict. `Skipped` when `name` wraps
/// nothing. An `env` that strips variables runs its command as a child without them; its own shell keeps them.
fn dispatch_unwrapped(
    name: &str,
    rest: &[String],
    cmd: &Command,
    ctx: &Ctx<'_>,
) -> Result<Reading, Stop> {
    let unwrapped = match unwrap(name, rest) {
        Wrapped::NotAWrapper => return Ok(Reading::Skipped),
        Wrapped::RunsNothing => return Ok(Reading::Verdict(None)),
        Wrapped::Runs(command) => command,
    };
    let gone = if name == "env" {
        env_strips(rest)
    } else {
        Vec::new()
    };
    if gone.is_empty() {
        return dispatch(&unwrapped, cmd, &mut deeper(ctx, None, None)).map(Reading::Verdict);
    }
    let mut child = isolated(ctx, ChildPositional::Inherit);
    child.defs.borrow_mut().stripped.extend(gone);
    dispatch(&unwrapped, cmd, &mut child).map(Reading::Verdict)
}

/// Expanded arguments that can designate a file. Known prose and search-pattern operands are text.
fn launch_path_args<'a>(name: &str, rest: &'a [String]) -> impl Iterator<Item = &'a str> {
    let args = match rest {
        [sub, args @ ..] if name == "git" && sub == "grep" => args,
        _ => rest,
    };
    let searching = args.len() < rest.len() || matches!(name, "grep" | "rg" | "egrep" | "fgrep");
    let mut implicit_pattern = searching
        && !args.iter().any(|arg| {
            matches!(arg.as_str(), "-e" | "-f" | "--regexp" | "--file")
                || arg.starts_with("--regexp=")
                || arg.starts_with("--file=")
        });
    let text_flag = move |flag: &str| {
        TEXT_FLAGS.contains(&flag) || (searching && matches!(flag, "-e" | "--regexp"))
    };
    args.iter().enumerate().filter_map(move |(i, word)| {
        let previous = i.checked_sub(1).and_then(|i| args.get(i));
        if previous.is_some_and(|p| text_flag(p)) {
            return None;
        }
        if let Some((flag, path)) = word.split_once('=')
            && (flag.starts_with("--") || flag == "if")
        {
            return (!text_flag(flag)).then_some(path);
        }
        if implicit_pattern && !word.starts_with('-') {
            implicit_pattern = false;
            return None;
        }
        Some(word.as_str())
    })
}

fn dispatch(words: &[String], cmd: &Command, ctx: &mut Ctx<'_>) -> Check {
    within_depth(ctx)?;
    let Some((head, rest)) = words.split_first() else {
        return Ok(None);
    };
    if head.contains(OPAQUE) {
        return unresolved(head, rest, cmd, ctx);
    }
    let name = basename(head);
    if !matches!(name.as_str(), "echo" | "printf")
        && !is_wrapper(&name)
        && let Some(refused) = launch_store_paths(
            std::iter::once(head.as_str()).chain(launch_path_args(&name, rest)),
            &ctx.cwd,
            ctx.probe,
        )?
    {
        return Ok(Some(refused));
    }
    if let Reading::Verdict(expanded) = expand_definition(head, rest, ctx)? {
        return Ok(expanded);
    }
    // Unsetting an identity variable grants nothing overlord checks, but a session harness started without one starts
    // with no guard: it reads those same variables.
    if ctx.applies(Rule::IdentityForge)
        && starts_harness(&name)
        && !ctx.defs.borrow().stripped.is_empty()
    {
        return Ok(Some(hit(Rule::IdentityForge, words)));
    }
    if let Reading::Verdict(verdict) = tool_command(head, &name, rest, ctx)? {
        return Ok(verdict);
    }
    if let Some(verdict) = builtin(&name, rest, words, cmd, ctx) {
        return verdict;
    }
    if let Some(refused) = writing_program(&name, rest, words, ctx)? {
        return Ok(Some(refused));
    }
    if matches!(name.as_str(), "env" | "sudo" | "doas") {
        let pairs: Vec<(String, String)> = rest.iter().filter_map(|a| assignment(a)).collect();
        if let Some(refused) = assigned_verdict(&pairs, words, ctx)? {
            return Ok(Some(refused));
        }
    }
    if HTTP.contains(&name.as_str()) {
        if let Some(reached) = host_reach(&name, rest, words, cmd, ctx)? {
            return Ok(Some(reached));
        }
        return http(&name, rest, ctx);
    }
    if ctx.applies(Rule::IdentityForge)
        && (forges_identity(&name, rest)
            || (ctx.who.is_session() && launches_unseen(&name, rest, cmd, ctx)?))
    {
        return Ok(Some(hit(Rule::IdentityForge, words)));
    }
    if ctx.applies(Rule::GitConfigInjected) && sets_git_config(&name, rest) {
        return Ok(Some(hit(Rule::GitConfigInjected, words)));
    }
    if let Some(refused) = ctx.applied(sets_vault_session(&name, rest)) {
        return Ok(Some(refused));
    }
    if name == "xargs" {
        return xargs(rest, cmd, ctx);
    }
    if let Reading::Verdict(wrapped) = dispatch_unwrapped(&name, rest, cmd, ctx)? {
        return Ok(wrapped);
    }
    run_program(head, &name, rest, words, cmd, ctx)
}

/// A session tool typed as a command in bash (`head` its bare name): the same rules as the agent's own call of that
/// tool, then the call recorded. `Skipped` for any other command.
fn tool_command(head: &str, name: &str, rest: &[String], ctx: &Ctx<'_>) -> Result<Reading, Stop> {
    let tool_fields = if head == name {
        TOOL_COMMANDS
            .iter()
            .find(|(tool, _)| *tool == name)
            .map(|(_, fields)| *fields)
            .or_else(|| name.starts_with("mcp__").then_some(&[][..]))
    } else {
        None
    };
    let Some(tool_fields) = tool_fields else {
        return Ok(Reading::Skipped);
    };
    let input = tool_input(rest, tool_fields);
    if let Some(verdict) = tool_verdict(name, &input, &ctx.cwd, ctx.probe, ctx.who)? {
        return Ok(Reading::Verdict(Some(verdict)));
    }
    let cwd = ctx.cwd.clone();
    Ok(Reading::Verdict(record(
        ctx,
        Run::Tool {
            tool: name.to_owned(),
            input,
            cwd,
        },
    )))
}

/// The program a command runs once no definition, builtin or wrapper took it (`name` the basename of `head`): the
/// habits and reaches refused by name, the run recorded, then what it starts (a shell's, a `-c`'s or a script's own
/// commands).
fn run_program(
    head: &str,
    name: &str,
    rest: &[String],
    words: &[String],
    cmd: &Command,
    ctx: &mut Ctx<'_>,
) -> Check {
    if let Some(refused) = ctx.applied(vault_habit(name, rest)) {
        return Ok(Some(refused));
    }
    if ctx.applies(Rule::KillPattern) && kills_by_pattern(name, rest) {
        let shown: Vec<String> = words.iter().map(|w| shown(w)).collect();
        return Ok(Some(hit(Rule::KillPattern, &shown)));
    }
    // The program that runs: wrappers and aliases are behind, a shell's, a `-c`'s or a script's own commands follow.
    if let Some(reached) = host_reach(name, rest, words, cmd, ctx)? {
        return Ok(Some(reached));
    }
    let refused_run = record(
        ctx,
        Run::Exec {
            name: name.to_owned(),
            args: rest.to_vec(),
            cwd: ctx.cwd.clone(),
        },
    );
    if refused_run.is_some() {
        return Ok(refused_run);
    }
    if AS_TEXT.contains(&name) {
        return match as_text(name, rest) {
            Some(text) => run_text(&text, &isolated(ctx, ChildPositional::Inherit)),
            None => Ok(None),
        };
    }
    if SHELLS.contains(&name) {
        return shell(rest, cmd, ctx);
    }
    if runs_code(name) {
        return interpreter(name, rest, cmd, ctx);
    }
    let started = if head.contains('/') {
        run_path_head(head, rest, cmd, ctx)?
    } else if is_text_only(name) {
        None
    } else {
        run_named_program(head, rest, cmd, ctx)?
    };
    if started.is_some() {
        return Ok(started);
    }
    unknown_wrapper(name, rest, cmd, ctx)
}

/// Whether the checker reads `name` as a program it knows: a guarded one, a shell, an interpreter, a wrapper.
fn knows_program(name: &str) -> bool {
    GUARDED_PROGRAMS.contains(&name)
        || SHELLS.contains(&name)
        || HTTP.contains(&name)
        || AS_TEXT.contains(&name)
        || is_wrapper(name)
        || runs_code(name)
        || matches!(name, "busybox" | "xargs" | "eval" | "source")
}

/// A program whose file is really another one (a link or a copy named otherwise: `/tmp/hg` to `/usr/bin/gh`): the
/// command as that program reads it. `shown` is the name the command used.
fn real_program(path: &str, shown: &str, rest: &[String], cmd: &Command, ctx: &Ctx<'_>) -> Check {
    let physical = ctx.probe.physical_path(path)?;
    let real = basename(&physical);
    if real == shown || !knows_program(&real) {
        return Ok(None);
    }
    let mut argv = prefixed(&real, rest);
    if real == "busybox" {
        argv.insert(1, shown.to_owned());
    }
    dispatch(&argv, cmd, &mut isolated(ctx, ChildPositional::Inherit))
}

/// A bare program name the checker does not know: where `PATH` finds it, read as the program that file really is.
fn run_named_program(name: &str, rest: &[String], cmd: &Command, ctx: &Ctx<'_>) -> Check {
    match ctx.probe.program_path(name)? {
        Some(path) => real_program(&path, name, rest, cmd, ctx),
        None => Ok(None),
    }
}

/// A program run by its path: a script is read, a binary is the program it really is; one a command of this line wrote
/// or one too big to read is a script nobody read.
fn run_path_head(head: &str, rest: &[String], cmd: &Command, ctx: &Ctx<'_>) -> Check {
    let child = isolated(ctx, ChildPositional::Set(rest.to_vec()));
    match load_script(head, ctx)? {
        Loaded::Text(text) => run_script_text(&text, &child),
        Loaded::Unread => Ok(opaque_script(head, ctx)),
        Loaded::Missing => Ok(None),
        Loaded::Binary => real_program(&resolve(&ctx.cwd, head), &basename(head), rest, cmd, ctx),
    }
}

/// A program this checker does not know that takes another program on its command line (`unknownwrap --flag gh pr
/// merge 1`): the line from each guarded program's name on, read as that program, in a context that records nothing.
fn unknown_wrapper(name: &str, rest: &[String], cmd: &Command, ctx: &Ctx<'_>) -> Check {
    if is_text_only(name) {
        return Ok(None);
    }
    for (at, word) in rest.iter().enumerate() {
        if !GUARDED_PROGRAMS.contains(&basename(word).as_str()) {
            continue;
        }
        let mut tail = Ctx {
            seen: None,
            ..isolated(ctx, ChildPositional::Inherit)
        };
        let tail_words = rest.get(at..).unwrap_or_default();
        if let Some(verdict) = dispatch(tail_words, cmd, &mut tail)? {
            return Ok(Some(Hit {
                matched: prefixed(name, rest).join(" "),
                in_text: false,
                ..verdict
            }));
        }
    }
    Ok(None)
}

/// A script nobody can read, refused for a session outside main (`opaque-script`).
fn opaque_script(shown_path: &str, ctx: &Ctx<'_>) -> Option<Hit> {
    (ctx.applies(Rule::OpaqueScript) && outside_main(ctx.who))
        .then(|| hit(Rule::OpaqueScript, &[shown(shown_path)]))
}

/// What a script path holds, as this command line sees it.
enum Loaded {
    Text(String),
    /// Nothing at the path yet, and no command of this line wrote it.
    Missing,
    /// Text the checker cannot read: past the probe's cap, or written by a command of this line whose text is unknown.
    Unread,
    Binary,
}

/// The file at `path`: the text this line wrote there first, else what the host has.
fn load_script(path: &str, ctx: &Ctx<'_>) -> Result<Loaded, Stop> {
    let absolute = resolve(&ctx.cwd, path);
    let written = ctx.written.borrow().get(&absolute).cloned();
    if let Some(known) = written {
        return Ok(known.map_or(Loaded::Unread, Loaded::Text));
    }
    Ok(match ctx.probe.file_kind(&absolute)? {
        FileKind::Text(text) => Loaded::Text(text),
        FileKind::Missing => Loaded::Missing,
        FileKind::Large => Loaded::Unread,
        FileKind::Binary => Loaded::Binary,
    })
}

/// `xargs COMMAND…`: the command, run with what xargs reads appended to it, or, under `-I`, in place of its placeholder
/// once for each line read. What is read is the text an `echo`, `printf` or here-string feeds it, found PIDs as they are,
/// and anything else unknown.
fn xargs(rest: &[String], cmd: &Command, ctx: &Ctx<'_>) -> Check {
    let command = unwrap("xargs", rest).command().unwrap_or_default();
    if command.is_empty() {
        return Ok(None);
    }
    let lines = xargs_lines(rest, cmd, ctx)?;
    let Some(placeholder) = xargs_placeholder(rest) else {
        let mut argv = command;
        argv.extend(
            lines
                .iter()
                .flat_map(|line| line.split_whitespace())
                .map(str::to_owned),
        );
        return dispatch(&argv, cmd, &mut deeper(ctx, None, None));
    };
    for line in &lines {
        let argv: Vec<String> = command
            .iter()
            .map(|word| word.replace(&placeholder, line))
            .collect();
        let verdict = dispatch(&argv, cmd, &mut deeper(ctx, None, None))?;
        if verdict.is_some() {
            return Ok(verdict);
        }
    }
    Ok(None)
}

/// The lines xargs reads: found PIDs as one line, the lines of the text it is fed, or one line it cannot read.
fn xargs_lines(rest: &[String], cmd: &Command, ctx: &Ctx<'_>) -> Result<Vec<String>, Stop> {
    let found = output_found(cmd.piped_from.as_deref(), ctx)?
        || fed_found(cmd, ctx)?
        || rest.iter().any(|a| a.contains(FOUND));
    if found {
        return Ok(vec![FOUND.to_owned()]);
    }
    Ok(match stdin_text(cmd, ctx)? {
        Some(text) => text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect(),
        None => vec![OPAQUE.to_owned()],
    })
}

/// `READ_VALUE`, `^-[ers]*[adinNptu]$`: a `read` option that takes the next word.
fn read_takes_value(a: &str) -> bool {
    let Some(flags) = a.strip_prefix('-') else {
        return false;
    };
    let mut chars = flags.chars();
    chars
        .next_back()
        .is_some_and(|last| "adinNptu".contains(last))
        && chars.all(|c| matches!(c, 'e' | 'r' | 's'))
}

/// `read`'s variable names: its arguments past its options and their values.
fn read_builtin_targets(args: &[String]) -> Vec<String> {
    let mut names = Vec::new();
    let mut i = 0;
    while let Some(a) = args.get(i) {
        if read_takes_value(a) {
            i += 1;
        } else if !a.starts_with('-') {
            names.push(a.clone());
        }
        i += 1;
    }
    names
}

/// `source file args`: the args are the file's positional parameters while it runs. Bash puts the caller's back
/// afterwards unless the file's own `set` or `shift` changed them, which then stand.
fn source(rest: &[String], cmd: &Command, ctx: &Ctx<'_>) -> Check {
    let file = rest.first();
    let args = rest.get(1..).unwrap_or_default();
    if args.is_empty() {
        return run_operand(file, cmd, &deeper(ctx, None, None));
    }
    let given: Rc<[String]> = Rc::from(args);
    let inner = Ctx {
        positional: Rc::new(RefCell::new(Some(Rc::clone(&given)))),
        ..deeper(ctx, None, None)
    };
    let verdict = run_operand(file, cmd, &inner)?;
    let after = inner.positional.borrow().clone();
    if !after.as_ref().is_some_and(|list| Rc::ptr_eq(list, &given)) {
        *ctx.positional.borrow_mut() = after;
    }
    Ok(verdict)
}

/// `SET_OPTION`, `^[-+][A-Za-z]+$`.
fn is_set_option(a: &str) -> bool {
    a.strip_prefix(['-', '+'])
        .is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_alphabetic()))
}

/// `set`'s effect on the positional parameters: `set -- a b` and `set a b` replace them (`set --` empties them);
/// options alone (`set -euo pipefail`, `set -x`) and a bare `set -` leave them be.
fn set_positional(args: &[String], ctx: &Ctx<'_>) {
    let mut i = 0;
    while let Some(a) = args.get(i) {
        if a == "--" || a == "-" {
            if a == "--" || i + 1 < args.len() {
                *ctx.positional.borrow_mut() =
                    Some(Rc::from(args.get(i + 1..).unwrap_or_default()));
            }
            return;
        }
        if !is_set_option(a) {
            *ctx.positional.borrow_mut() = Some(Rc::from(args.get(i..).unwrap_or_default()));
            return;
        }
        // `-o name` / `+o name`, alone or ending a cluster (`-euo pipefail`), takes the next word.
        i += if a.ends_with('o') { 2 } else { 1 };
    }
}

fn define_aliases(args: &[String], ctx: &Ctx<'_>) -> Check {
    for arg in args {
        let Some(eq) = arg.find('=').filter(|&eq| eq > 0) else {
            continue;
        };
        let value = arg.get(eq + 1..).unwrap_or_default();
        // An alias that would merge is refused where it is defined, however it is called later; it runs nothing here.
        let verdict = run_text(
            value,
            &Ctx {
                seen: None,
                ..isolated(ctx, ChildPositional::Unknown)
            },
        )?;
        if verdict.is_some() {
            return Ok(verdict);
        }
        ctx.defs.borrow_mut().aliases.insert(
            arg.get(..eq).unwrap_or_default().to_owned(),
            value.to_owned(),
        );
    }
    Ok(None)
}

fn find_exec(args: &[String], cmd: &Command, ctx: &Ctx<'_>) -> Check {
    for body in find_exec_bodies(args) {
        let verdict = dispatch(body, cmd, &mut deeper(ctx, None, None))?;
        if verdict.is_some() {
            return Ok(verdict);
        }
    }
    Ok(None)
}

/// A shell: `-c <text>`, a script file, or (bare) the text on its stdin; with `-n` it only parses and runs nothing.
///
/// `-n` and `-o noexec` are last-wins and `+n`/`+o noexec` clear them again (bash, dash, zsh). An `o` inside a cluster
/// (`-no noexec`, `-onoexec`) reads the next word as its name in bash and dash but the rest of the word in zsh, so such
/// a cluster makes noexec untrusted for the whole command: the script is read. Reading noexec where a shell does not
/// would let a command through unread; the reverse only refuses a syntax check.
fn shell(args: &[String], cmd: &Command, ctx: &Ctx<'_>) -> Check {
    let mut inline = false;
    let mut stdin_script = false;
    let mut noexec = false;
    let mut noexec_untrusted = false;
    let mut i = 0;
    while let Some(a) = args.get(i) {
        if ["-o", "+o", "-O", "+O", "--rcfile", "--init-file"].contains(&a.as_str()) {
            if args.get(i + 1).is_some_and(|v| v == "noexec") {
                if a == "-o" {
                    noexec = true;
                } else if a == "+o" {
                    noexec = false;
                }
            }
            i += 2;
            continue;
        }
        if a == "--" {
            i += 1;
            break;
        }
        let cluster = a
            .strip_prefix('-')
            .or_else(|| a.strip_prefix('+'))
            .filter(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphabetic()));
        let Some(cluster) = cluster else {
            if a.starts_with("--") || a.starts_with('+') {
                i += 1;
                continue;
            }
            break;
        };
        let set = a.starts_with('-');
        if set && cluster.contains('c') {
            inline = true;
        }
        if set && cluster.contains('s') && !cluster.contains('c') {
            stdin_script = true;
        }
        if cluster.contains('n') {
            noexec = set;
        }
        // bash and dash: each `o` of a cluster takes the next word as its option name.
        let names = cluster.matches('o').count();
        noexec_untrusted |= names > 0;
        i += 1 + names;
    }
    // `sh -n script` only parses the script: nothing in it runs, so a word it holds (`launchctl`, `gh pr merge`) is text.
    if noexec && !noexec_untrusted {
        return Ok(None);
    }
    let after =
        |skip: usize| ChildPositional::Set(args.get(i + skip..).unwrap_or_default().to_vec());
    // `$0` is the name `-c TEXT NAME` gives, or the script's own path.
    let named = |name: &str| Ctx {
        zero: Rc::from(name),
        ..isolated(ctx, after(if inline { 2 } else { 1 }))
    };
    match args.get(i) {
        Some(first) if inline => run_text(
            first,
            &named(args.get(i + 1).map_or("bash", String::as_str)),
        ),
        Some(_) if stdin_script => shell_stdin(cmd, ctx),
        Some(first) => run_operand(Some(first), cmd, &named(first)),
        None => shell_stdin(cmd, ctx),
    }
}

/// A shell that reads its script from stdin: the text it is fed, or the file it is redirected from. What a pipe or a
/// process feeds it that this checker cannot read is a script nobody read.
fn shell_stdin(cmd: &Command, ctx: &Ctx<'_>) -> Check {
    if let Some(text) = stdin_text(cmd, ctx)? {
        return run_text(&text, &isolated(ctx, ChildPositional::Set(Vec::new())));
    }
    if let Some(path) = fields(&cmd.reads, ctx)?.first() {
        return run_operand(
            Some(path),
            cmd,
            &isolated(ctx, ChildPositional::Set(Vec::new())),
        );
    }
    if cmd.piped_from.is_some() {
        return Ok(opaque_script("stdin", ctx));
    }
    Ok(None)
}

/// Whether a script path is the shell's own stdin.
fn is_stdin(path: &str) -> bool {
    matches!(path, "-" | "/dev/stdin" | "/dev/fd/0")
}

/// The script a shell or `source` is given: stdin, the text a process substitution prints (`bash <(echo …)`, which
/// expands to a word this checker cannot read), or a file.
fn run_operand(path: Option<&String>, cmd: &Command, ctx: &Ctx<'_>) -> Check {
    let Some(path) = path else {
        return Ok(None);
    };
    if is_stdin(path) {
        return match stdin_text(cmd, ctx)? {
            Some(text) => run_text(&text, ctx),
            None => Ok(None),
        };
    }
    if path.contains(OPAQUE) {
        return run_process_texts(path, cmd, ctx);
    }
    run_file(Some(path), ctx)
}

/// The scripts the command's process substitutions print, run in turn up to the first refusal. A script some
/// substitution or word prints that this checker cannot read is a script nobody read.
fn run_process_texts(path: &str, cmd: &Command, ctx: &Ctx<'_>) -> Check {
    let (texts, resolved) = process_texts(cmd, ctx)?;
    for text in texts {
        let verdict = run_text(&text, ctx)?;
        if verdict.is_some() {
            return Ok(verdict);
        }
    }
    if resolved {
        return Ok(None);
    }
    Ok(opaque_script(path, ctx))
}

/// `CODE_SHEBANG`, `python|node|bun|deno|perl|ruby|php`.
fn code_shebang(line: &str) -> bool {
    ["python", "node", "bun", "deno", "perl", "ruby", "php"]
        .iter()
        .any(|name| line.contains(name))
}

/// A script file: shell text, or code for `check_code` when its shebang names an interpreter. For a session outside
/// main one that is missing, too big to read or written unread by this line is `opaque-script`.
fn run_file(path: Option<&String>, ctx: &Ctx<'_>) -> Check {
    let Some(path) = path else {
        return Ok(None);
    };
    match load_script(path, ctx)? {
        Loaded::Text(text) => run_script_text(&text, ctx),
        Loaded::Unread | Loaded::Missing => Ok(opaque_script(path, ctx)),
        Loaded::Binary => Ok(None),
    }
}

/// A script's text: code for `check_code` when its shebang names an interpreter, shell text otherwise.
fn run_script_text(text: &str, ctx: &Ctx<'_>) -> Check {
    let shebang = if text.starts_with("#!") {
        text.split('\n').next().unwrap_or_default()
    } else {
        ""
    };
    if code_shebang(shebang) {
        return code_verdict(text, ctx);
    }
    run_text(text, ctx)
}

/// Whether an interpreter's program is `cli/main.ts`, overlord's CLI entry script before the Rust port: a run of it
/// (`bun …/src/cli/main.ts merge enqueue`) is an `overlord` call, judged by the same rules.
fn overlord_main(file: &str) -> bool {
    file == "cli/main.ts" || file.ends_with("/cli/main.ts")
}

/// Where an interpreter's command line says its program is.
enum Entry<'a> {
    /// Inline code (`python -c`, `node -e`).
    Code(&'a str),
    /// A module of the interpreter's path (`python -m`): nothing on the line this checker reads.
    Elsewhere,
    /// The program is read from stdin (`python -`).
    Stdin,
    /// A script file: the word at this index, its arguments after it.
    Script(usize),
}

/// Python's options, as its getopt reads them: a cluster's `c` takes the rest of it as code, or the next word; `-m`
/// names a module; `-W` and `-X` take the rest of the cluster, or the next word.
fn python_entry(args: &[String]) -> Entry<'_> {
    let mut i = 0;
    while let Some(a) = args.get(i) {
        if a == "--check-hash-based-pycs" {
            i += 2;
            continue;
        }
        if a == "-" {
            return Entry::Stdin;
        }
        let Some(cluster) = a
            .strip_prefix('-')
            .filter(|c| !c.is_empty() && !c.starts_with('-'))
        else {
            if a.starts_with("--") {
                i += 1;
                continue;
            }
            break;
        };
        for (at, flag) in cluster.char_indices() {
            let rest = cluster.get(at + flag.len_utf8()..).unwrap_or_default();
            match flag {
                'c' if rest.is_empty() => {
                    return Entry::Code(args.get(i + 1).map_or("", String::as_str));
                }
                'c' => return Entry::Code(rest),
                'm' => return Entry::Elsewhere,
                'W' | 'X' => {
                    if rest.is_empty() {
                        i += 1;
                    }
                    break;
                }
                _ => {}
            }
        }
        i += 1;
    }
    Entry::Script(i)
}

/// A JS runtime's options: `-e`/`--eval`/`-p`/`--print` (`-pe` too) take the code, as the next word or after `=`;
/// the value options take the next word.
fn js_entry(args: &[String], start: usize) -> Entry<'_> {
    const INLINE: &[&str] = &["-e", "--eval", "-p", "--print", "-r", "-pe", "-ep"];
    const VALUES: &[&str] = &["--import", "--require", "--loader", "--config"];
    let mut i = start;
    while let Some(a) = args.get(i) {
        if INLINE.contains(&a.as_str()) {
            return Entry::Code(args.get(i + 1).map_or("", String::as_str));
        }
        if let Some(code) = a
            .strip_prefix("--eval=")
            .or_else(|| a.strip_prefix("--print="))
        {
            return Entry::Code(code);
        }
        if VALUES.contains(&a.as_str()) {
            i += 2;
            continue;
        }
        if a == "-" {
            return Entry::Stdin;
        }
        if !a.starts_with('-') {
            break;
        }
        i += 1;
    }
    Entry::Script(i)
}

fn interpreter(name: &str, args: &[String], cmd: &Command, ctx: &Ctx<'_>) -> Check {
    let entry = if PYTHON.is_match(name) {
        python_entry(args)
    } else {
        let run = JS.contains(&name)
            && matches!(args.first().map(String::as_str), Some("run" | "x" | "exec"));
        js_entry(args, usize::from(run))
    };
    let i = match entry {
        Entry::Code(code) => return code_verdict(code, &isolated(ctx, ChildPositional::Inherit)),
        Entry::Elsewhere => return Ok(None),
        Entry::Stdin => return interpreter_stdin(cmd, ctx),
        Entry::Script(i) => i,
    };
    let Some(file) = args.get(i) else {
        return if cmd.piped_from.is_some() || !cmd.reads.is_empty() {
            interpreter_stdin(cmd, ctx)
        } else {
            Ok(None)
        };
    };
    let after = args.get(i + 1..).unwrap_or_default();
    // overlord's own CLI run through bun (`bun …/src/cli/main.ts merge enqueue`) is `overlord`.
    if overlord_main(file) {
        return overlord(after, ctx);
    }
    match load_script(file, ctx)? {
        Loaded::Text(text) => {
            code_verdict(&text, &isolated(ctx, ChildPositional::Set(after.to_vec())))
        }
        Loaded::Unread => Ok(opaque_script(file, ctx)),
        Loaded::Missing | Loaded::Binary => Ok(None),
    }
}

/// An interpreter reading its program from stdin: the text it is fed, or the file it is redirected from; what a pipe
/// feeds it that this checker cannot read is a script nobody read.
fn interpreter_stdin(cmd: &Command, ctx: &Ctx<'_>) -> Check {
    if let Some(text) = stdin_text(cmd, ctx)? {
        return code_verdict(&text, &isolated(ctx, ChildPositional::Inherit));
    }
    if let Some(path) = fields(&cmd.reads, ctx)?.first() {
        return match ctx.probe.read_file(&resolve(&ctx.cwd, path))? {
            Some(text) => code_verdict(&text, &isolated(ctx, ChildPositional::Inherit)),
            None => Ok(opaque_script(path, ctx)),
        };
    }
    if cmd.piped_from.is_some() {
        return Ok(opaque_script("stdin", ctx));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::{read_builtin_targets, read_takes_value};

    // TS `/^-[ers]*[adinNptu]$/`: "-p", "-rsa", "-n" take a value; "-r", "-x", "p" do not.
    #[test]
    fn reads_reads_options() {
        assert!(read_takes_value("-p"));
        assert!(read_takes_value("-rsa"));
        assert!(read_takes_value("-n"));
        assert!(!read_takes_value("-r"));
        assert!(!read_takes_value("-x"));
        assert!(!read_takes_value("p"));
        let args: Vec<String> = ["-r", "-p", "prompt", "a", "b"]
            .iter()
            .map(|a| (*a).to_owned())
            .collect();
        assert_eq!(read_builtin_targets(&args), ["a", "b"]);
    }
}
