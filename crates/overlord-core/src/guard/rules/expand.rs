//! Expansion: the words a command's parameters, substitutions and stdin come to, as far
//! as the checker can know them.

use std::rc::Rc;
use std::sync::LazyLock;

use regex::Regex;

use crate::guard::path::{basename, resolve};
use crate::guard::shell::{Command, ParamOp, ParseLimits, Script, Segment, Word, parse};
use crate::json::js_trim;

use super::context::{Ctx, FOUND, MAX_DEPTH, OPAQUE, Stop, compile, deeper};
use super::programs::{PID_FINDERS, unwrap};

/// `BLANKS`, `[ \t\n]+`.
static BLANKS: LazyLock<Regex> = LazyLock::new(|| compile("[ \t\n]+"));

/// `DIGITS`, `^\d+$`.
fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// `ECHO_FLAGS`, `^-[neE]+$`.
fn is_echo_flags(text: &str) -> bool {
    text.strip_prefix('-')
        .is_some_and(|r| !r.is_empty() && r.chars().all(|c| matches!(c, 'n' | 'e' | 'E')))
}

pub fn fields(words: &[Word], ctx: &Ctx<'_>) -> Result<Vec<String>, Stop> {
    let mut out = Vec::new();
    for word in words {
        out.extend(expand_word(word, ctx)?);
    }
    Ok(out)
}

fn expand_word(word: &[Segment], ctx: &Ctx<'_>) -> Result<Vec<String>, Stop> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut has = false;
    for seg in word {
        let (value, quoted) = match seg {
            Segment::Lit { text, .. } => {
                cur.push_str(text);
                has = true;
                continue;
            }
            Segment::Param {
                name,
                quoted: true,
                op: None,
                ..
            } if name == "@" => {
                let list = ctx.positional.borrow().clone();
                let Some(list) = list else {
                    cur.push_str(OPAQUE);
                    has = true;
                    continue;
                };
                let mut values = list.iter().cloned();
                if let Some(first) = values.next() {
                    cur.push_str(&first);
                    has = true;
                }
                for v in values {
                    out.push(std::mem::replace(&mut cur, v));
                }
                continue;
            }
            Segment::Param {
                name,
                quoted,
                op,
                arg,
            } => (param_value(name, *op, arg.as_deref(), ctx)?, *quoted),
            Segment::Sub {
                script,
                quoted,
                proc_,
            } => (substitution(script, *proc_, ctx)?, *quoted),
        };
        if quoted {
            cur.push_str(&value);
            has = true;
            continue;
        }
        let mut parts = BLANKS.split(&value);
        cur.push_str(parts.next().unwrap_or_default());
        for part in parts {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            part.clone_into(&mut cur);
        }
        has = has || !js_trim(&value).is_empty();
    }
    if has || !cur.is_empty() {
        out.push(cur);
    }
    Ok(out)
}

/// A parameter segment's value, its operator applied: the `=` forms also assign; an operator not evaluated is opaque.
fn param_value(
    name: &str,
    op: Option<ParamOp>,
    arg: Option<&Script>,
    ctx: &Ctx<'_>,
) -> Result<String, Stop> {
    if ctx.positional.borrow().is_none() && is_positional_name(name) {
        return Ok(OPAQUE.to_owned());
    }
    let value = param(name, ctx)?;
    let set = is_set(name, ctx)?;
    let word = || -> Result<String, Stop> {
        let mut words = Vec::new();
        for c in arg.map_or(&[][..], |a| a.commands.as_slice()) {
            words.extend(fields(&c.words, ctx)?);
        }
        Ok(words.join(" "))
    };
    Ok(match op {
        None | Some(ParamOp::ColonQuestion | ParamOp::Question) => value,
        Some(ParamOp::ColonDash) => {
            if set && !value.is_empty() {
                value
            } else {
                word()?
            }
        }
        Some(ParamOp::Dash) => {
            if set {
                value
            } else {
                word()?
            }
        }
        Some(op @ (ParamOp::ColonEq | ParamOp::Eq)) => {
            if set && (op == ParamOp::Eq || !value.is_empty()) {
                return Ok(value);
            }
            let assigned = word()?;
            ctx.defs
                .borrow_mut()
                .vars
                .insert(name.to_owned(), assigned.clone());
            assigned
        }
        // Whether a variable is unset is never known for sure (the bash session exports what this checker does not
        // see: rc files, direnv), so the alternate word is taken unless the variable is known empty, or is a
        // positional parameter, whose count is known.
        Some(ParamOp::ColonPlus) => {
            if (set || !is_digits(name)) && !(set && value.is_empty()) {
                word()?
            } else {
                String::new()
            }
        }
        Some(ParamOp::Plus) => {
            if set || !is_digits(name) {
                word()?
            } else {
                String::new()
            }
        }
        Some(ParamOp::Other) => OPAQUE.to_owned(),
    })
}

/// `POSITIONAL_NAME`, `^(?:[1-9]\d*|[@*#])$`: a parameter that reads the positional parameters (`$0` aside, which is
/// the shell's own name).
fn is_positional_name(name: &str) -> bool {
    matches!(name, "@" | "*" | "#") || (is_digits(name) && !name.starts_with('0'))
}

fn is_set(name: &str, ctx: &Ctx<'_>) -> Result<bool, Stop> {
    if is_digits(name) {
        let count = ctx
            .positional
            .borrow()
            .as_ref()
            .map_or(0, |list| list.len());
        // JS `Number(name)`: a count past `usize` is never within the list.
        return Ok(name.parse::<usize>().is_ok_and(|n| n <= count));
    }
    if ctx.defs.borrow().vars.contains_key(name) {
        return Ok(true);
    }
    Ok(ctx.probe.env(name)?.is_some())
}

fn param(name: &str, ctx: &Ctx<'_>) -> Result<String, Stop> {
    let positional = ctx.positional.borrow().clone().unwrap_or_default();
    if name == "@" || name == "*" {
        return Ok(positional.join(" "));
    }
    if name == "#" {
        return Ok(positional.len().to_string());
    }
    if is_digits(name) {
        // JS `Number(name)`: leading zeros read as nothing; a number past `usize` names no parameter.
        return Ok(match name.parse::<usize>() {
            Ok(0) => ctx.zero.to_string(),
            Ok(n) => positional.get(n - 1).cloned().unwrap_or_default(),
            Err(_) => String::new(),
        });
    }
    let var = ctx.defs.borrow().vars.get(name).cloned();
    if let Some(var) = var {
        return Ok(var);
    }
    Ok(ctx.probe.env(name)?.unwrap_or_default())
}

/// `$(echo …)` and `$(printf …)` yield their arguments; one whose commands output found PIDs yields `FOUND`; a call of
/// the session's own function that does no more than print yields what it prints; anything else is opaque. A process
/// substitution stands for a file, never its output.
fn substitution(script: &Script, proc_: bool, ctx: &Ctx<'_>) -> Result<String, Stop> {
    for c in &script.commands {
        if output_found(Some(c), ctx)? {
            return Ok(FOUND.to_owned());
        }
    }
    let only = match script.commands.as_slice() {
        [only] if !proc_ => only,
        _ => return Ok(OPAQUE.to_owned()),
    };
    let words = fields(&only.words, ctx)?;
    Ok(command_output(&words, ctx)?.unwrap_or_else(|| OPAQUE.to_owned()))
}

/// What a command prints, when the checker knows: an `echo` or `printf`, or a session function that does no more.
/// An alias prints what it runs, never what its name says.
fn command_output(words: &[String], ctx: &Ctx<'_>) -> Result<Option<String>, Stop> {
    let head = words.first().map_or("", String::as_str);
    if let Some(body) = function_body(head, ctx) {
        return function_output(&body, words.get(1..).unwrap_or_default(), ctx);
    }
    if is_alias(head, ctx) {
        return Ok(None);
    }
    Ok(printed_text(words))
}

/// The body of the function `name`, the session's or the shell's rc.
fn function_body(name: &str, ctx: &Ctx<'_>) -> Option<Rc<Vec<Command>>> {
    let defs = ctx.defs.borrow();
    defs.functions
        .get(name)
        .or_else(|| ctx.rc.functions.get(name))
        .cloned()
}

/// Whether `name` is an alias, or an rc definition that does not parse: what it runs is not what its name says.
fn is_alias(name: &str, ctx: &Ctx<'_>) -> bool {
    ctx.defs.borrow().aliases.contains_key(name)
        || ctx.rc.aliases.contains_key(name)
        || ctx.rc.unreadable.contains_key(name)
}

/// What a function prints when its body is one `echo` or `printf`, called with `args`; `None` for any other body.
fn function_output(
    body: &[Command],
    args: &[String],
    ctx: &Ctx<'_>,
) -> Result<Option<String>, Stop> {
    let [only] = body else {
        return Ok(None);
    };
    let call = deeper(ctx, None, Some(args.to_vec()));
    Ok(printed_text(&fields(&only.words, &call)?))
}

/// Whether a command's output holds PIDs a finder produced: a pipeline stage runs `pgrep`/`ps`/`lsof`/… (behind any
/// wrapper), or prints, reads or is fed something found.
pub(crate) fn output_found(c: Option<&Command>, ctx: &Ctx<'_>) -> Result<bool, Stop> {
    let mut at = c;
    while let Some(cmd) = at {
        let mut words = Some(fields(&cmd.words, ctx)?);
        if words.iter().flatten().any(|w| w.contains(FOUND)) {
            return Ok(true);
        }
        let mut n = 0;
        while let Some(list) = words.take()
            && n < MAX_DEPTH
        {
            let name = basename(list.first().map_or("", String::as_str));
            if PID_FINDERS.contains(&name.as_str()) {
                return Ok(true);
            }
            words = unwrap(&name, list.get(1..).unwrap_or_default()).flatten();
            n += 1;
        }
        if fed_found(cmd, ctx)? {
            return Ok(true);
        }
        at = cmd.piped_from.as_deref();
    }
    Ok(false)
}

/// Whether what a command reads on stdin (its here-string or a `<` redirection) holds found PIDs.
pub(crate) fn fed_found(cmd: &Command, ctx: &Ctx<'_>) -> Result<bool, Stop> {
    for word in cmd.herestring.iter().chain(&cmd.reads) {
        if expand_word(word, ctx)?.iter().any(|v| v.contains(FOUND)) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// What `echo …`/`printf …` writes, or `None` for any other command.
fn printed_text(words: &[String]) -> Option<String> {
    let name = basename(words.first().map_or("", String::as_str));
    let args = words.get(1..).unwrap_or_default();
    if name == "echo" {
        let skip = args.iter().take_while(|a| is_echo_flags(a)).count();
        return Some(args.get(skip..).unwrap_or_default().join(" "));
    }
    if name == "printf" {
        let args: Vec<&str> = args
            .iter()
            .enumerate()
            .filter(|(i, a)| !(*i == 0 && *a == "--"))
            .map(|(_, a)| a.as_str())
            .collect();
        let format = args.first().copied().unwrap_or("");
        let text = if format.contains('%') {
            args.get(1..).unwrap_or_default().join(" ")
        } else {
            args.join(" ")
        };
        return Some(text.replace("\\n", "\n"));
    }
    None
}

/// What a command reads on stdin, when this checker can know it.
pub fn stdin_text(cmd: &Command, ctx: &Ctx<'_>) -> Result<Option<String>, Stop> {
    if let Some(own) = own_input(cmd, ctx)? {
        return Ok(Some(own));
    }
    let Some(from) = cmd.piped_from.as_deref() else {
        return Ok(None);
    };
    let words = fields(&from.words, ctx)?;
    if let Some(printed) = printed_text(&words) {
        return Ok(Some(printed));
    }
    if basename(words.first().map_or("", String::as_str)) == "cat" {
        // TS: `stdinText({ ...from, pipedFrom: null })`, which is `cat`'s own heredoc or here-string when it has one.
        if let Some(own) = own_input(from, ctx)? {
            return Ok(Some(own));
        }
        let mut texts = Vec::new();
        for f in words.iter().skip(1).filter(|a| !a.starts_with('-')) {
            texts.push(
                ctx.probe
                    .read_file(&resolve(&ctx.cwd, f))?
                    .unwrap_or_default(),
            );
        }
        return Ok(Some(texts.join("\n")));
    }
    Ok(None)
}

/// What the process substitutions among a command's words print (`bash <(echo …)`), each one an `echo` or `printf`,
/// and whether every one of them is such a command: a `<(curl …)` is not, and what it prints is not known.
pub(crate) fn process_texts(cmd: &Command, ctx: &Ctx<'_>) -> Result<(Vec<String>, bool), Stop> {
    let mut texts = Vec::new();
    let mut substitutions = 0_usize;
    for word in &cmd.words {
        if let [
            Segment::Sub {
                script,
                proc_: true,
                ..
            },
        ] = word.as_slice()
        {
            substitutions += 1;
            if let [only] = script.commands.as_slice()
                && let Some(text) = printed_text(&fields(&only.words, ctx)?)
            {
                texts.push(text);
            }
        }
    }
    let resolved = substitutions > 0 && texts.len() == substitutions;
    Ok((texts, resolved))
}

/// What a command writes to its stdout when the checker knows it: what an `echo` or `printf` prints, or what a
/// `cat` with no file operand copies from its heredoc or here-string; `None` for any other command.
pub(crate) fn stdout_text(
    words: &[String],
    cmd: &Command,
    ctx: &Ctx<'_>,
) -> Result<Option<String>, Stop> {
    if let Some(text) = printed_text(words) {
        return Ok(Some(text));
    }
    let is_cat = basename(words.first().map_or("", String::as_str)) == "cat";
    let files = words.iter().skip(1).any(|a| !a.starts_with('-'));
    if is_cat && !files {
        return own_input(cmd, ctx);
    }
    Ok(None)
}

/// A command's own stdin: its heredoc, else its here-string expanded.
fn own_input(cmd: &Command, ctx: &Ctx<'_>) -> Result<Option<String>, Stop> {
    if let Some(stdin) = &cmd.stdin {
        return Ok(Some(stdin.clone()));
    }
    match &cmd.herestring {
        Some(word) => Ok(Some(expand_word(word, ctx)?.join(" "))),
        None => Ok(None),
    }
}

pub(crate) fn split_words(text: &str, ctx: &Ctx<'_>) -> Result<Vec<String>, Stop> {
    let script = parse(text, ParseLimits::default())?;
    let mut out = Vec::new();
    for c in &script.commands {
        out.extend(fields(&c.words, ctx)?);
    }
    Ok(out)
}
