//! Code an eval cell or a script runs: the shell commands it hands a process, and a merge it
//! sends over HTTP itself.
//!
//! Offsets are bytes, and every slice falls on a character boundary. A pattern with
//! a lookahead (`IDENTITY_WRITE`, `IDENTITY_KEY`, `GIT_CONFIG_WRITE`, `VAULT_SESSION_WRITE`) runs on `fancy_regex`,
//! whose match can fail at run time (its backtrack limit): that is a `Stop::Probe`, so the caller falls back as it
//! does for any failed read, never a pass.

use std::sync::LazyLock;

use regex::Regex;

use crate::guard::{Hit, ProbeError, Rule};
use crate::json::SPACE;
use crate::json::{is_js_space, js_trim};

use super::channels::{code_reaches_host, host_barred, launch_store_paths};
use super::context::{
    Check, ChildPositional, Ctx, GIT_CONFIG_ENV, GIT_CONFIG_ENV_PREFIXES, GIT_RELOCATE_ENV,
    IDENTITY, OPAQUE, Stop, compile, isolated, shell_words,
};
use super::http::MERGE_MUTATION;
use super::vault::code_sets_vault_session;
use super::writes::outside_main;

/// A `fancy_regex` pattern, compiled once.
#[expect(
    clippy::expect_used,
    reason = "constant patterns: the guard's unit and rules tests compile every one, so a bad edit fails them, never a user"
)]
fn compile_fancy(pattern: &str) -> fancy_regex::Regex {
    fancy_regex::Regex::new(pattern).expect("a guard pattern compiles")
}

/// `\w` outside a class, for a `\b` that is `(?<!\w)` before a word character.
const NOT_AFTER_WORD: &str = "(?<![A-Za-z0-9_])";
/// `\b` after a word character.
const NOT_BEFORE_WORD: &str = "(?![A-Za-z0-9_])";

/// `IDENTITY_NAME`, `(?:OVERLORD_SESSION|OVERLORD_PROFILE|OVERLORD_MAIN|OVERLORD_KEY)`.
fn identity_name() -> String {
    format!("(?:{})", IDENTITY.join("|"))
}

/// A variable of `rules::context::GIT_CONFIG_ENV`, or one starting with a `GIT_CONFIG_ENV_PREFIXES`, its suffix
/// read up to the end of the name, a literal (`f"GIT_CONFIG_KEY_{i}"`, `` `GIT_CONFIG_KEY_${i}` ``) included.
fn git_config_name() -> String {
    let prefixes = GIT_CONFIG_ENV_PREFIXES.join("|");
    format!(
        r#"(?:{}|(?:{prefixes})[^"'`{SPACE}:=,)\]]*)"#,
        GIT_CONFIG_ENV.join("|")
    )
}

/// Code writing an identity variable into its own environment: `os.environ[…] =`, `process.env.X =`, `putenv`,
/// `delete`.
static IDENTITY_WRITE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
    let n = identity_name();
    let s = format!("[{SPACE}]");
    let (pre, post) = (NOT_AFTER_WORD, NOT_BEFORE_WORD);
    compile_fancy(&format!(
        r#"(?:(?:os\.environ|process\.env|Bun\.env){s}*(?:\.{s}*{n}{post}|\[{s}*["'`]{n}["'`]{s}*\]){s}*=(?!=)|{pre}(?:putenv|setenv|unsetenv){s}*\({s}*["'`]{n}|{pre}delete{s}+(?:process\.env|Bun\.env){s}*(?:\.{s}*{n}{post}|\[{s}*["'`]{n})|os\.environ\.(?:update|pop|setdefault){s}*\([^)]*{n})"#
    ))
});
/// An identity key in the arguments of a process call: the `env` it hands the child.
static IDENTITY_KEY: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
    let n = identity_name();
    let s = format!("[{SPACE}]");
    compile_fancy(&format!(r#"{NOT_AFTER_WORD}{n}["'`]?{s}*[:=](?!=)"#))
});
/// `OP_SESSION_<account>` or `BW_SESSION`, an account read up to the end of the name, a literal
/// (`f"OP_SESSION_{account}"`) included.
fn vault_session_name() -> String {
    format!(r#"(?:BW_SESSION{NOT_BEFORE_WORD}|OP_SESSION_[^"'`{SPACE}:=,)\]]*)"#)
}

/// Code setting a git config variable anywhere a git it spawns reads it from (`env_write`). Reading or removing one
/// passes: removal only takes git back to the config on disk.
static GIT_CONFIG_WRITE: LazyLock<fancy_regex::Regex> =
    LazyLock::new(|| env_write(&git_config_name()));
/// Code setting a variable that moves git's or gh's config, hooks or programs ([`GIT_RELOCATE_ENV`]) anywhere a git or
/// gh it spawns reads it from (`env_write`).
static GIT_RELOCATE_WRITE: LazyLock<fancy_regex::Regex> =
    LazyLock::new(|| env_write(&format!("(?:{})", GIT_RELOCATE_ENV.join("|"))));
/// `git` or `gh` as a word of its own (`github`, `ghost` do not match).
static GIT_OR_GH_WORD: LazyLock<Regex> = LazyLock::new(|| compile(r"(?-u:\b)(?:git|gh)(?-u:\b)"));
/// A path of git hooks, git, gh or ssh config named in a string.
static CONTROL_PATH: LazyLock<Regex> = LazyLock::new(|| {
    compile(r"\.git/(?:hooks|config)|\.gitconfig|\.config/(?:git|gh)|\.ssh/|/etc/(?:gitconfig|ssh)")
});
/// A call that writes, copies, links or renames a file: Python `open(…, 'w'|'a'|'x')`, `write_text`, `shutil`, `os`;
/// JS `writeFile*`, `Bun.write`, `appendFile*`, `fs.cp*`, `copyFile*`, `symlink*`, `rename*`.
static FILE_WRITE: LazyLock<Regex> = LazyLock::new(|| {
    compile(
        r#"\bopen\s*\([^)]*,\s*(?:mode\s*=\s*)?[rRbBuU]*["'][^"']*[wax+][^"']*["']|\b(?:write_text|write_bytes|copyfile|copy2|copytree|symlink_to|hardlink_to|rename|os\.replace|symlink|link|copy|move)\s*\(|\bBun\.write\s*\(|\.(?:cp|rename)[A-Za-z]*\s*\(|\b(?:writeFile|appendFile|copyFile|cpSync|symlink|createWriteStream|rename)[A-Za-z]*\s*\("#,
    )
});
/// Code setting a vault session variable anywhere an `op` or `bw` it spawns reads it from (`env_write`): a raw session
/// key handed to the vault. Reading or removing one passes.
static VAULT_SESSION_WRITE: LazyLock<fancy_regex::Regex> =
    LazyLock::new(|| env_write(&vault_session_name()));

/// Code setting a variable of the name pattern `n` for a process it spawns: assigned on any mapping
/// (`os.environ["GIT_DIR"] =`, `env["GIT_DIR"] =`, `process.env.GIT_DIR =`), a key of a dict or object literal
/// (`{"GIT_CONFIG_COUNT": "1"}`, `{...process.env, GIT_DIR: …}`), a keyword or entry handed to `dict`, `update`,
/// `setdefault`, `Object.assign`, or `putenv`/`setenv`.
fn env_write(n: &str) -> fancy_regex::Regex {
    let s = format!("[{SPACE}]");
    let (pre, post) = (NOT_AFTER_WORD, NOT_BEFORE_WORD);
    let quote = r#"[rRbBuUfF]{0,2}["'`]"#;
    let subscript = format!(r#"\[{s}*{quote}{n}["'`][^\]\n]*\]"#);
    let assigned = format!(r"(?:\.{s}*{n}{post}|{subscript}){s}*=(?!=)");
    let literal_key = format!(r#"[{{,]{s}*(?:{subscript}|(?:{quote})?{n}["'`]?){s}*:"#);
    let handed = format!(
        r#"{pre}(?:dict|update|setdefault|assign){s}*\([^)]*?{pre}(?:{quote})?{n}["'`]?{s}*[:=,](?!=)"#
    );
    let set_call = format!(r"{pre}(?:putenv|setenv){s}*\({s}*{quote}{n}");
    compile_fancy(&format!("(?:{assigned}|{literal_key}|{handed}|{set_call})"))
}

/// A process call whose first argument is a command line or an argv array.
static PROCESS_CALL: LazyLock<Regex> = LazyLock::new(|| {
    let s = format!("[{SPACE}]");
    compile(&format!(
        r"(?:^|[^A-Za-z0-9_$])((?:[A-Za-z0-9_$]+\.)*(?:sh|run|exec|execSync|execFile|execFileSync|spawn|spawnSync|system|popen|Popen|call|check_call|check_output|getoutput|getstatusoutput|execa|execaSync|execCommand|shell)){s}*\({s}*"
    ))
});
/// A template-literal shell: Bun's `$`, zx's `$`, execa's tagged form.
static TAGGED: LazyLock<Regex> = LazyLock::new(|| {
    compile(&format!(
        r"(?:^|[^A-Za-z0-9_])(?:Bun\.)?(?:\$|sh|execa)[{SPACE}]*`"
    ))
});
static HTTP_MERGE_URL: LazyLock<Regex> =
    LazyLock::new(|| compile(&format!(r#"pulls/[^{SPACE}"'`]*/merge(?-u:\b)"#)));
static HTTP_PUT: LazyLock<Regex> = LazyLock::new(|| {
    compile(&format!(
        r#"(?i)["'`]PUT["'`]|\.put[{SPACE}]*\(|method[{SPACE}]*[:=][{SPACE}]*["'`]?put(?-u:\b)"#
    ))
});
static OCTOKIT_MERGE: LazyLock<Regex> = LazyLock::new(|| {
    compile(&format!(
        r"(?-u:\b)pulls\.merge[{SPACE}]*\(|(?-u:\b)git\.updateRef[{SPACE}]*\("
    ))
});

/// A fancy match, a failed run read as a failed probe.
fn fancy_find<'t>(
    re: &fancy_regex::Regex,
    text: &'t str,
) -> Result<Option<fancy_regex::Match<'t>>, Stop> {
    re.find(text)
        .map_err(|e| Stop::Probe(ProbeError(format!("pattern: {e}"))))
}

fn hit(rule: Rule, matched: String) -> Hit {
    Hit {
        rule,
        matched,
        in_text: false,
    }
}

/// A direct file lookup whose first argument is a literal path; shell calls are checked by `process_call_verdict`.
static FILE_READ: LazyLock<Regex> =
    LazyLock::new(|| compile(r"\b(?:open|read|readFile|readFileSync|Bun\.file|Path)\(\s*"));

pub(crate) fn code_verdict(code: &str, ctx: &Ctx<'_>) -> Check {
    for call in FILE_READ.find_iter(code) {
        if let Some(path) = read_literal(code, call.end())
            && let Some(refused) = launch_store_paths([path.value.as_str()], &ctx.cwd, ctx.probe)?
        {
            return Ok(Some(refused));
        }
    }
    if ctx.applies(Rule::SessionHostReach)
        && code_reaches_host(code, ctx.probe)?
        && host_barred(ctx.who)
    {
        return Ok(Some(hit(Rule::SessionHostReach, js_trim(code).to_owned())));
    }
    if ctx.applies(Rule::IdentityForge)
        && let Some(write) = fancy_find(&IDENTITY_WRITE, code)?
    {
        return Ok(Some(hit(
            Rule::IdentityForge,
            line_at(code, write.start()).to_owned(),
        )));
    }
    let relocation_matters = can_run_git_or_gh(code, ctx);
    for (pattern, applies) in [
        (&GIT_CONFIG_WRITE, true),
        (&GIT_RELOCATE_WRITE, relocation_matters),
    ] {
        if !applies || !ctx.applies(Rule::GitConfigInjected) {
            continue;
        }
        if let Some(write) = fancy_find(pattern, code)? {
            return Ok(Some(hit(
                Rule::GitConfigInjected,
                line_at(code, write.start()).to_owned(),
            )));
        }
    }
    if ctx.applies(Rule::GitControlWrite)
        && outside_main(ctx.who)
        && let Some(path) = CONTROL_PATH.find(code)
        && FILE_WRITE.is_match(code)
    {
        return Ok(Some(hit(
            Rule::GitControlWrite,
            line_at(code, path.start()).to_owned(),
        )));
    }
    // The write, never its line: the line may hold the key.
    if ctx.applies(Rule::VaultHabit)
        && let Some(write) = fancy_find(&VAULT_SESSION_WRITE, code)?
    {
        return Ok(Some(code_sets_vault_session(write.as_str())));
    }
    if let Some(verdict) = process_call_verdict(code, ctx)? {
        return Ok(Some(verdict));
    }
    if let Some(verdict) = tagged_verdict(code, ctx)? {
        return Ok(Some(verdict));
    }
    Ok(ctx.applied(http_merge_hit(code)))
}

/// Whether the code, or the arguments it is run with, names git or gh: only then does moving HOME (or another
/// [`GIT_RELOCATE_ENV`] variable) for a child relocate config a git or gh push reads. Unknown arguments count as
/// naming them.
fn can_run_git_or_gh(code: &str, ctx: &Ctx<'_>) -> bool {
    if GIT_OR_GH_WORD.is_match(code) {
        return true;
    }
    match ctx.positional.borrow().as_deref() {
        None => true,
        Some(args) => args.iter().any(|a| GIT_OR_GH_WORD.is_match(a)),
    }
}

/// The first process call (`subprocess.run([...])`, `execSync("…")`) whose environment names an identity variable,
/// or whose command line is refused; a call that passes leaves the scan going.
fn process_call_verdict(code: &str, ctx: &Ctx<'_>) -> Check {
    for m in PROCESS_CALL.find_iter(code) {
        let at = m.end();
        let args = call_args(code, at);
        if ctx.applies(Rule::IdentityForge) && fancy_find(&IDENTITY_KEY, args)?.is_some() {
            return Ok(Some(hit(Rule::IdentityForge, line_at(code, at).to_owned())));
        }
        if let Some(command) = call_command(code, at) {
            let verdict = (ctx.run_text)(&command, &isolated(ctx, ChildPositional::Inherit))?;
            if verdict.is_some() {
                return Ok(verdict);
            }
        }
    }
    Ok(None)
}

/// The first tagged template (`` $`…` ``) whose command line is refused.
fn tagged_verdict(code: &str, ctx: &Ctx<'_>) -> Check {
    for m in TAGGED.find_iter(code) {
        let tick = m.end().saturating_sub(1);
        if let Some(lit) = read_literal(code, tick) {
            let verdict = (ctx.run_text)(&lit.value, &isolated(ctx, ChildPositional::Inherit))?;
            if verdict.is_some() {
                return Ok(verdict);
            }
        }
    }
    Ok(None)
}

/// A merge the code sends over HTTP itself, shown as the line that names it.
fn http_merge_hit(code: &str) -> Option<Hit> {
    let names_merge = |l: &str| {
        HTTP_MERGE_URL.is_match(l) || OCTOKIT_MERGE.is_match(l) || MERGE_MUTATION.is_match(l)
    };
    let merges = HTTP_MERGE_URL.is_match(code) && HTTP_PUT.is_match(code)
        || OCTOKIT_MERGE.is_match(code)
        || MERGE_MUTATION.is_match(code);
    merges.then(|| {
        let line = code.split('\n').find(|l| names_merge(l));
        hit(Rule::HttpMerge, js_trim(line.unwrap_or(code)).to_owned())
    })
}

/// The character of `code` at byte offset `i`, if `i` is on a boundary inside it.
fn char_at(code: &str, i: usize) -> Option<char> {
    code.get(i..)?.chars().next()
}

/// The trimmed line of `code` holding offset `at`.
fn line_at(code: &str, at: usize) -> &str {
    let start = code
        .get(..at)
        .and_then(|head| head.rfind('\n'))
        .map_or(0, |p| p + 1);
    let end = code
        .get(at..)
        .and_then(|tail| tail.find('\n'))
        .map_or(code.len(), |p| at + p);
    js_trim(code.get(start..end).unwrap_or_default())
}

/// A call's argument text from `at` (just past its `(`) to its closing `)`, quoted text skipped over.
fn call_args(code: &str, at: usize) -> &str {
    let mut depth = 1_u32;
    let mut i = at;
    while i < code.len() {
        if let Some(lit) = read_literal(code, i) {
            i = lit.end;
            continue;
        }
        let Some(c) = char_at(code, i) else {
            break;
        };
        if matches!(c, '(' | '[' | '{') {
            depth += 1;
        } else if matches!(c, ')' | ']' | '}') {
            depth -= 1;
            if depth == 0 {
                break;
            }
        }
        i += c.len_utf8();
    }
    code.get(at..i.min(code.len())).unwrap_or_default()
}

/// The command a process call at `at` runs: `"cmd"`, `["argv", …]`, or `"prog", ["args", …]`.
fn call_command(code: &str, at: usize) -> Option<String> {
    let first = if char_at(code, at) == Some('[') {
        read_array(code, at)
    } else {
        None
    };
    if let Some(first) = first {
        return Some(quoted(&first.items));
    }
    let lit = read_literal(code, at)?;
    let mut j = skip_whitespace(code, lit.end);
    if char_at(code, j) == Some(',') {
        j = skip_whitespace(code, j + 1);
        let argv = if char_at(code, j) == Some('[') {
            read_array(code, j)
        } else {
            None
        };
        if let Some(argv) = argv {
            let mut all = vec![lit.value];
            all.extend(argv.items);
            return Some(quoted(&all));
        }
    }
    Some(lit.value)
}

/// `items` shell-quoted and joined.
fn quoted(items: &[String]) -> String {
    shell_words(items.iter().map(String::as_str))
}

/// `i` past the whitespace at it.
fn skip_whitespace(code: &str, mut i: usize) -> usize {
    while let Some(c) = char_at(code, i).filter(|c| is_js_space(*c)) {
        i += c.len_utf8();
    }
    i
}

/// A string literal's value and the offset just past its closing quote.
#[derive(Debug, PartialEq, Eq)]
struct Literal {
    value: String,
    end: usize,
}

/// `STRING_PREFIX`, `^[rRbBuUfF]{1,2}(?=["'])`, on `code` at `at`: its length.
fn string_prefix(code: &str, at: usize) -> usize {
    let is_prefix = |c: char| "rRbBuUfF".contains(c);
    let is_quote = |c: char| c == '"' || c == '\'';
    let mut chars = code.get(at..).unwrap_or_default().chars();
    let (a, b, c) = (chars.next(), chars.next(), chars.next());
    match (a, b, c) {
        (Some(a), Some(b), Some(c)) if is_prefix(a) && is_prefix(b) && is_quote(c) => 2,
        (Some(a), Some(b), _) if is_prefix(a) && is_quote(b) => 1,
        _ => 0,
    }
}

/// A string literal at `at` (Python prefixes and triple quotes, JS template literals), or `None`.
fn read_literal(code: &str, at: usize) -> Option<Literal> {
    let mut i = at + string_prefix(code, at);
    let q = char_at(code, i).filter(|q| matches!(q, '"' | '\'' | '`'))?;
    let triple = q != '`'
        && code
            .get(i..)
            .is_some_and(|t| t.starts_with(&q.to_string().repeat(3)));
    let close = if triple {
        q.to_string().repeat(3)
    } else {
        q.to_string()
    };
    i += close.len();
    let mut value = String::new();
    while i < code.len() && !code.get(i..).is_some_and(|t| t.starts_with(&close)) {
        let Some(c) = char_at(code, i) else {
            break;
        };
        if c == '\\' {
            let next = char_at(code, i + 1);
            match next {
                Some('n') => value.push('\n'),
                Some('t') => value.push('\t'),
                Some(n) => value.push(n),
                None => {}
            }
            i += 1 + next.map_or(1, char::len_utf8);
        } else {
            value.push(c);
            i += c.len_utf8();
        }
    }
    Some(Literal {
        value,
        end: i + close.len(),
    })
}

/// An array literal of strings: its items and the offset past its `]`.
#[derive(Debug, PartialEq, Eq)]
struct Array {
    items: Vec<String>,
    end: usize,
}

/// An array literal of strings at `at`; a non-literal item becomes `OPAQUE`.
fn read_array(code: &str, at: usize) -> Option<Array> {
    let mut items = Vec::new();
    let mut i = at + 1;
    loop {
        i = skip_whitespace(code, i);
        if i >= code.len() {
            return None;
        }
        if char_at(code, i) == Some(']') {
            return Some(Array { items, end: i + 1 });
        }
        if let Some(lit) = read_literal(code, i) {
            items.push(lit.value);
            i = lit.end;
        } else {
            items.push(OPAQUE.to_owned());
            while let Some(c) = char_at(code, i).filter(|c| *c != ',' && *c != ']') {
                i += c.len_utf8();
            }
        }
        i = skip_whitespace(code, i);
        if char_at(code, i) == Some(',') {
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Array, Literal, call_args, call_command, code_verdict, line_at, read_array, read_literal,
    };
    use crate::guard::rules::context::testing::{Host, ctx_for};
    use crate::guard::rules::context::{Check, Ctx};
    use crate::guard::{Rule, Standing, Who};

    // Expected values computed from the TS helpers this module was ported from.
    #[test]
    fn reads_string_literals() {
        // readLiteral('r"a\\nb" x', 0) → { value: "a\nb", end: 7 } (a raw prefix still unescapes, as TS does)
        assert_eq!(
            read_literal(r#"r"a\nb" x"#, 0),
            Some(Literal {
                value: "a\nb".to_owned(),
                end: 7
            })
        );
        // readLiteral("'''a'b''' z", 0) → { value: "a'b", end: 9 }
        assert_eq!(
            read_literal("'''a'b''' z", 0),
            Some(Literal {
                value: "a'b".to_owned(),
                end: 9
            })
        );
        // readLiteral("`a\\`b`", 0) → { value: "a`b", end: 6 }; readLiteral("x", 0) → null
        assert_eq!(
            read_literal("`a\\`b`", 0),
            Some(Literal {
                value: "a`b".to_owned(),
                end: 6
            })
        );
        assert_eq!(read_literal("x", 0), None);
        // readLiteral("rb'x'", 0) → { value: "x", end: 5 }; readLiteral("ra'x'", 0) → null
        assert_eq!(read_literal("rb'x'", 0).map(|l| l.end), Some(5));
        assert_eq!(read_literal("ra'x'", 0), None);
        // unterminated: readLiteral('"ab', 0) → { value: "ab", end: 4 }
        assert_eq!(
            read_literal("\"ab", 0),
            Some(Literal {
                value: "ab".to_owned(),
                end: 4
            })
        );
    }

    #[test]
    fn reads_arrays() {
        // readArray('["git", x, \'push\' ,]', 0) → { items: ["git", OPAQUE, "push"], end: 20 }
        assert_eq!(
            read_array("[\"git\", x, 'push' ,]", 0),
            Some(Array {
                items: vec!["git".to_owned(), "\u{0}".to_owned(), "push".to_owned()],
                end: 20
            })
        );
        // readArray('["a"', 0) → null
        assert_eq!(read_array("[\"a\"", 0), None);
    }

    #[test]
    fn reads_a_process_calls_command() {
        // callCommand('["gh", "pr", "merge 5"])', 0) → "gh pr 'merge 5'"
        assert_eq!(
            call_command("[\"gh\", \"pr\", \"merge 5\"])", 0).as_deref(),
            Some("gh pr 'merge 5'")
        );
        // callCommand('"git", ["push", "-f"])', 0) → "git push -f"
        assert_eq!(
            call_command("\"git\", [\"push\", \"-f\"])", 0).as_deref(),
            Some("git push -f")
        );
        // callCommand('"git push")', 0) → "git push"; callCommand("cmd)", 0) → null
        assert_eq!(
            call_command("\"git push\")", 0).as_deref(),
            Some("git push")
        );
        assert_eq!(call_command("cmd)", 0), None);
        // callArgs('f(")", [1, (2)], x) y', 2) → '")", [1, (2)], x'
        assert_eq!(
            call_args("f(\")\", [1, (2)], x) y", 2),
            "\")\", [1, (2)], x"
        );
        // lineAt("a\n  b = 1 \nc", 6) → "b = 1"
        assert_eq!(line_at("a\n  b = 1 \nc", 6), "b = 1");
    }

    #[expect(clippy::unnecessary_wraps, reason = "the `run_text` signature")]
    fn quiet(_text: &str, _ctx: &Ctx<'_>) -> Check {
        Ok(None)
    }

    #[expect(clippy::unnecessary_wraps, reason = "the `run_text` signature")]
    fn refuse_merge(text: &str, _ctx: &Ctx<'_>) -> Check {
        Ok(text.starts_with("gh pr merge").then(|| crate::guard::Hit {
            rule: Rule::GhPrMerge,
            matched: text.to_owned(),
            in_text: false,
        }))
    }

    fn verdict(
        code: &str,
        who: &Who<'_>,
        run_text: fn(&str, &Ctx<'_>) -> Check,
    ) -> Option<(Rule, String)> {
        let ctx = ctx_for(&Host, who, run_text);
        code_verdict(code, &ctx)
            .ok()
            .flatten()
            .map(|hit| (hit.rule, hit.matched))
    }

    /// A refusal of code the cell runs itself is a command it meant: it is refused as a command, never as text.
    #[test]
    fn a_code_refusal_is_never_text() {
        let ann = Who::new(Some("Ann"), Some(Standing::new(Some("worker"), false)));
        let ctx = ctx_for(&Host, &ann, quiet);
        for code in [
            "open('/home/ann/.local/state/overlord/api-token')",
            "process.env.OVERLORD_KEY = 1",
            "octokit.pulls.merge({ pull_number: 5 })",
        ] {
            let hit = code_verdict(code, &ctx).ok().flatten();
            assert_eq!(hit.map(|h| h.in_text), Some(false), "{code}");
        }
    }

    #[test]
    fn judges_code() {
        let ann = Who::new(Some("Ann"), Some(Standing::new(Some("worker"), false)));
        assert_eq!(
            verdict(
                "import os\nos.environ['OVERLORD_SESSION'] = 'x'\n",
                &ann,
                quiet
            ),
            Some((
                Rule::IdentityForge,
                "os.environ['OVERLORD_SESSION'] = 'x'".to_owned()
            ))
        );
        assert_eq!(
            verdict("os.environ['OVERLORD_SESSION'] == 'x'", &ann, quiet),
            None
        );
        assert_eq!(
            verdict("process.env.OVERLORD_KEY = 1", &ann, quiet),
            Some((
                Rule::IdentityForge,
                "process.env.OVERLORD_KEY = 1".to_owned()
            ))
        );
        assert_eq!(
            verdict(
                "subprocess.run(['env'], env={'OVERLORD_SESSION': 'x'})",
                &ann,
                quiet
            ),
            Some((
                Rule::IdentityForge,
                "subprocess.run(['env'], env={'OVERLORD_SESSION': 'x'})".to_owned()
            ))
        );
        assert_eq!(
            verdict(
                "subprocess.run(['gh', 'pr', 'merge', '5'])",
                &ann,
                refuse_merge
            ),
            Some((Rule::GhPrMerge, "gh pr merge 5".to_owned()))
        );
        assert_eq!(
            verdict("execSync(\"gh pr merge 5\")", &ann, refuse_merge),
            Some((Rule::GhPrMerge, "gh pr merge 5".to_owned()))
        );
        assert_eq!(
            verdict("await $`gh pr merge 5`", &ann, refuse_merge),
            Some((Rule::GhPrMerge, "gh pr merge 5".to_owned()))
        );
        assert_eq!(verdict("print('gh pr merge 5')", &ann, refuse_merge), None);
        assert_eq!(
            verdict(
                "const r = await octokit.pulls.merge({ pull_number: 5 })",
                &ann,
                quiet
            ),
            Some((
                Rule::HttpMerge,
                "const r = await octokit.pulls.merge({ pull_number: 5 })".to_owned()
            ))
        );
        assert_eq!(
            verdict(
                "fetch('https://api.github.com/repos/o/r/pulls/5/merge', {method: 'PUT'})",
                &ann,
                quiet
            ),
            Some((
                Rule::HttpMerge,
                "fetch('https://api.github.com/repos/o/r/pulls/5/merge', {method: 'PUT'})"
                    .to_owned()
            ))
        );
        assert_eq!(
            verdict(
                "requests.get('https://api.github.com/repos/o/r/pulls/5/merge')",
                &ann,
                quiet
            ),
            None
        );
        assert_eq!(
            verdict(
                "open('/home/ann/.local/state/overlord/api-token')",
                &ann,
                quiet
            )
            .map(|v| v.0),
            Some(Rule::SessionHostReach)
        );
        // A process call or template that passes leaves the scan going to the next.
        assert_eq!(
            verdict(
                "subprocess.run('ls')\nsubprocess.run(['gh', 'pr', 'merge', '5'])",
                &ann,
                refuse_merge
            ),
            Some((Rule::GhPrMerge, "gh pr merge 5".to_owned()))
        );
        assert_eq!(
            verdict("await $`ls`; await $`gh pr merge 5`", &ann, refuse_merge),
            Some((Rule::GhPrMerge, "gh pr merge 5".to_owned()))
        );
        // The line shown is the one that sends the merge.
        assert_eq!(
            verdict(
                "x = 1\nfetch('https://api.github.com/repos/o/r/pulls/5/merge', {method: 'PUT'})",
                &ann,
                quiet
            ),
            Some((
                Rule::HttpMerge,
                "fetch('https://api.github.com/repos/o/r/pulls/5/merge', {method: 'PUT'})"
                    .to_owned()
            ))
        );
        let main_session = Who::new(Some("Lea"), Some(Standing::new(Some("lead"), true)));
        assert_eq!(
            verdict(
                "open('/home/ann/.local/state/overlord/api-token')",
                &main_session,
                quiet
            ),
            None
        );
    }
}
