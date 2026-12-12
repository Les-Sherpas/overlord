//! gh and hub: a pull request merged, and a GitHub API call that merges or moves a protected
//! ref. `gh pr merge` passes only for a pull request whose merge slot its session holds called, and a squash only with
//! a Conventional Commit `--subject` (`crate::conventional`): the line release-please reads.
//!
//! Left out (removed with the pipeline): `ghCommand`'s `pr create` branch and `api`'s pull-request `POST` branch,
//! which only led to `pipelineHit("pr", …)` (and the branch read it needed); `PULLS_PATH`, `OWNER_PREFIX`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::LazyLock;

use regex::{Captures, Regex};

use crate::guard::argv::{
    GH_API_FIELD, GH_API_INPUT, GH_API_METHOD, GH_VALUES, ValueOption, gh_command_args, option_at,
    positionals, stands_alone,
};
use crate::guard::path::resolve;
use crate::guard::{Hit, ProbeError, Rule, Run};

use super::context::{
    Check, Ctx, Stop, compile, deeper, documentalist, hit, isolated, record, shell_line,
    shell_words,
};
use super::expand::split_words;
use super::git::git;
use super::http::{blind_write, classify};
use crate::conventional;

/// `POSITIONAL_REF`, `\$\d`.
static POSITIONAL_REF: LazyLock<Regex> = LazyLock::new(|| compile(r"\$[0-9]"));
/// `owner/name`: how `--repo` names the repository of a pull request.
static REPO_NAME: LazyLock<Regex> = LazyLock::new(|| compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$"));
/// A pull request's URL on github.com: its repository and number.
static PR_URL: LazyLock<Regex> = LazyLock::new(|| {
    compile(r"^https://github\.com/([A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+)/pull/([0-9]+)(?:[/?#].*)?$")
});
/// The placeholders of a gh alias, `\$(\d|@|\*)` (`g`).
static PLACEHOLDER: LazyLock<Regex> = LazyLock::new(|| compile(r"\$([0-9]|@|\*)"));

fn prefixed(head: &str, args: &[String]) -> Vec<String> {
    std::iter::once(head.to_owned())
        .chain(args.iter().cloned())
        .collect()
}

pub fn gh(args: &[String], ctx: &Ctx<'_>) -> Check {
    if stands_alone(args, &["--help", "-h"]) {
        return Ok(None);
    }
    let Some(sub) = positionals(args, &GH_VALUES).into_iter().next() else {
        return Ok(None);
    };
    if sub == "help" {
        return Ok(None);
    }
    let leading = gh_command_args(args);
    let words = prefixed("gh", args);
    let after = args
        .iter()
        .position(|a| *a == sub)
        .and_then(|at| args.get(at + 1..))
        .unwrap_or_default();
    let aliased_typed = aliased(&sub, after, ctx)?;
    let typed = if let Some(typed) = aliased_typed {
        typed
    } else {
        let refused_gh = record(
            ctx,
            Run::Gh {
                args: args.to_vec(),
                cwd: ctx.cwd.clone(),
            },
        );
        if refused_gh.is_some() {
            return Ok(refused_gh);
        }
        gh_command(args, ctx, &words)?
    };
    let Some(leading) = leading else {
        return Ok(typed);
    };
    if typed.is_some() {
        return Ok(typed);
    }
    // An alias is a cobra command: the path cobra finds can name one the typed reading skipped as a flag's value.
    if let Some(Some(verdict)) = aliased(
        leading.first().map_or("", String::as_str),
        leading.get(1..).unwrap_or_default(),
        ctx,
    )? {
        return Ok(Some(verdict));
    }
    gh_command(&leading, ctx, &words)
}

/// What gh does when `sub`, then `after`, names one of its aliases; `None` (TS `undefined`) when it names none.
#[expect(
    clippy::option_option,
    reason = "TS's three answers: no alias (`undefined`), an alias that passes (`null`), its verdict"
)]
fn aliased(sub: &str, after: &[String], ctx: &Ctx<'_>) -> Result<Option<Option<Hit>>, Stop> {
    let key = format!("gh:{sub}");
    let alias = if ctx.expanding.contains(&key) {
        None
    } else {
        let written = ctx.aliases_written.borrow().get(&key).cloned();
        match written {
            Some(alias) => Some(alias),
            None => ctx.probe.gh_aliases()?.remove(sub),
        }
    };
    let Some(alias) = alias else {
        return Ok(None);
    };
    expand_alias(&alias, after, &deeper(ctx, Some(&key), None)).map(Some)
}

/// What gh does for an alias's expansion called with `after`: a `!` alias is a shell line, any other the gh command its
/// words name.
fn expand_alias(alias: &str, after: &[String], inner: &Ctx<'_>) -> Check {
    if let Some(text) = alias.strip_prefix('!') {
        return (inner.run_text)(&placeholders(text, after), inner);
    }
    let expanded = if POSITIONAL_REF.is_match(alias) {
        split_words(&placeholders(alias, after), inner)?
    } else {
        let mut words = split_words(alias, inner)?;
        words.extend_from_slice(after);
        words
    };
    gh(&expanded, inner)
}

/// `gh alias set <name> <expansion>`: an alias a later gh call of this command line expands. One that would merge is
/// refused where it is defined, however it is called later; it runs nothing here.
fn define_alias(args: &[String], pos: &[String], ctx: &Ctx<'_>) -> Check {
    let (Some(name), Some(expansion)) = (pos.get(2), pos.get(3)) else {
        return Ok(None);
    };
    let shell = args.iter().any(|a| a == "--shell" || a == "-s");
    let alias = if shell && !expansion.starts_with('!') {
        format!("!{expansion}")
    } else {
        expansion.clone()
    };
    // A definition runs nothing: its scratch context owns an `--admin` queue nobody reads, so evaluating an alias that
    // would merge records no merge and spends no yes.
    let scratch = Ctx {
        seen: None,
        admin_merges: Rc::new(RefCell::new(Vec::new())),
        protected_pushes: Rc::new(RefCell::new(Vec::new())),
        ..isolated(ctx, Some(None))
    };
    let verdict = expand_alias(&alias, &[], &scratch)?;
    if verdict.is_none() {
        ctx.aliases_written
            .borrow_mut()
            .insert(format!("gh:{name}"), alias);
    }
    Ok(verdict)
}

/// The `gh pr` verbs that only read: every other one writes a pull request, which a documentalist never does.
const READ_PR_VERBS: &[&str] = &["view", "list", "diff", "checks", "status"];

/// What the gh command `args` name does, its verb read past gh's value flags; `words` is the command as typed.
fn gh_command(args: &[String], ctx: &Ctx<'_>, words: &[String]) -> Check {
    let pos = positionals(args, &GH_VALUES);
    let sub = pos.first().map(String::as_str);
    let verb = pos.get(1).map(String::as_str);
    if documentalist(ctx.who)
        && sub == Some("pr")
        && verb.is_some_and(|v| !READ_PR_VERBS.contains(&v))
    {
        return Ok(Some(hit(Rule::DocumentalistDelivery, words)));
    }
    if sub == Some("pr") && verb == Some("merge") {
        let target = merge_target(args).filter(|_| ctx.who.session.is_some());
        let Some((repo, pr)) = target else {
            return Ok(Some(hit(Rule::GhPrMerge, words)));
        };
        if !ctx.probe.holds_call(&repo, pr)? {
            return Ok(Some(hit(Rule::GhPrMerge, words)));
        }
        // `--admin` skips the code-owner review a merge waits for: the workspace's `merge.admin` level decides whether
        // the guard reads it as a normal merge target, read per check, the authorisation an ask stored included.
        let admin = names_admin(args);
        if admin && !ctx.probe.admin_merge(&repo, Some(pr))? {
            return Ok(Some(hit(Rule::GhPrMerge, words)));
        }
        let conventional = match squash_subject(args) {
            None => true,
            Some(subject) => {
                let Some(owners) = ctx.probe.conventional_owners()? else {
                    return Err(ProbeError(conventional::OWNERS_UNSET.to_owned()).into());
                };
                !conventional::required_for(&repo, &owners)
                    || subject.is_some_and(|s| conventional::parse(&s).is_ok())
            }
        };
        if !conventional {
            return Ok(Some(hit(Rule::GhPrMergeSubject, words)));
        }
        if let Some(refusal) =
            ctx.probe
                .merge_head_refusal(&repo, pr, match_head(args).as_deref())?
        {
            return Ok(Some(Hit {
                detail: Some(refusal),
                ..hit(Rule::GhPrMergeMassDeletion, words)
            }));
        }
        // The merge is let through: an `--admin` one is queued for the record, written only once the whole command line
        // has passed (`guard::record_admin_merges`).
        if admin {
            ctx.admin_merges.borrow_mut().push((repo, pr));
        }
        return Ok(None);
    }
    if sub == Some("alias") && verb == Some("set") {
        return define_alias(args, &pos, ctx);
    }
    if let Some(sub) = sub
        && sub == "api"
    {
        let at = args.iter().position(|a| a == sub).map_or(0, |at| at + 1);
        return api(args.get(at..).unwrap_or_default(), ctx, words);
    }
    Ok(None)
}

/// Whether `args` pass `gh pr merge --admin`, read as gh's own flag parser does: a bare `--admin` is true, and
/// `--admin=<v>` is false for `0`, `f`, `F`, `false`, `False` and `FALSE` and true for every other value, `1`, `t`, `T`,
/// `true`, `True`, `TRUE` included. A value gh would reject (`--admin=bogus`) stops it before it merges anything, and
/// reads as true here: a guard that cannot tell refuses. The last `--admin` wins, as pflag's does. A word after `--`
/// is a target, not a flag.
fn names_admin(args: &[String]) -> bool {
    names_admin_words(args.iter().map(String::as_str))
}

/// [`names_admin`] over any words of a `gh pr merge` command line: the refusal's reason reads its text the same way.
pub fn names_admin_words<'a>(words: impl IntoIterator<Item = &'a str>) -> bool {
    let mut admin = false;
    for word in words.into_iter().take_while(|w| *w != "--") {
        if word == "--admin" {
            admin = true;
        } else if let Some(value) = word.strip_prefix("--admin=") {
            admin = !matches!(value, "0" | "f" | "F" | "false" | "False" | "FALSE");
        }
    }
    admin
}

/// The options of `gh pr merge` that take a value, besides gh's own ([`GH_VALUES`]): their value is never a target.
const MERGE_VALUES: &[&str] = &[
    "-b",
    "--body",
    "-F",
    "--body-file",
    "-A",
    "--author-email",
    "--match-head-commit",
    "-t",
    "--subject",
];

/// `gh pr merge`'s commit subject: `-t x`, `-tx`, `--subject x`, `--subject=x`.
const SUBJECT_OPTION: ValueOption = ValueOption {
    short: &["-t"],
    long: &["--subject"],
};

/// A squash `gh pr merge`'s `--subject`: `Some(None)` when it squashes with none, `None` when it does not squash
/// (`--merge`, `--rebase`, `--squash=false`). The last `--subject` given is the one gh sends.
#[expect(
    clippy::option_option,
    reason = "three answers: no squash, a squash without a subject, a squash with one"
)]
fn squash_subject(args: &[String]) -> Option<Option<String>> {
    let mut squash = false;
    let mut subject = None;
    let mut i = 0;
    while let Some(a) = args.get(i) {
        if a == "--" {
            break;
        }
        if let Some(given) = option_at(args, i, &SUBJECT_OPTION) {
            subject = given.value;
            i = given.end;
        } else if a == "-s" || a == "--squash" {
            squash = true;
        } else if let Some(value) = a.strip_prefix("--squash=") {
            squash = value != "false";
        } else if is_merge_value_flag(a) {
            i += 1;
        }
        i += 1;
    }
    squash.then_some(subject)
}

/// `gh pr merge`'s pinned head: `--match-head-commit x`, `--match-head-commit=x`.
const MATCH_HEAD_OPTION: ValueOption = ValueOption {
    short: &[],
    long: &["--match-head-commit"],
};

/// The head a `gh pr merge` pins with `--match-head-commit`, the last one given; `None` when it pins none.
fn match_head(args: &[String]) -> Option<String> {
    let mut head = None;
    let mut i = 0;
    while let Some(a) = args.get(i) {
        if a == "--" {
            break;
        }
        if let Some(given) = option_at(args, i, &MATCH_HEAD_OPTION) {
            head = given.value;
            i = given.end;
        } else if is_merge_value_flag(a) {
            i += 1;
        }
        i += 1;
    }
    head
}

/// `gh`'s repository option: `-R owner/name`, `--repo owner/name`.
const REPO_OPTION: ValueOption = ValueOption {
    short: &["-R"],
    long: &["--repo"],
};

/// The `(repo, number)` a `gh pr merge` names: a number with `--repo owner/name`, or a pull request URL. `None` when it
/// names no pull request this reading is sure of: a branch name or none, a repository left to the checkout's remotes or
/// not spelled `owner/name`, a second target, a URL of another repository than `--repo`, a cluster of short flags
/// (`-sb <url>` makes the URL `-b`'s value), and `--auto` (waits for checks, merges later, when the call may be gone):
/// the command is refused then, never guessed. `--admin` is no longer one of them: whether the workspace's
/// `merge.admin` level lets it through is [`gh_command`]'s question, asked of the probe.
fn merge_target(args: &[String]) -> Option<(String, i64)> {
    let mut repo: Option<String> = None;
    let mut words: Vec<&str> = Vec::new();
    let mut i = 0;
    while let Some(a) = args.get(i) {
        if a == "--" {
            words.extend(args.iter().skip(i + 1).map(String::as_str));
            break;
        }
        if let Some(given) = option_at(args, i, &REPO_OPTION) {
            repo = given.value;
            i = given.end;
        } else if let Some(long) = a.strip_prefix("--") {
            let name = long.split_once('=').map_or(long, |(name, _)| name);
            if name == "auto" {
                return None;
            }
            // `--body=x` is no value flag spelled whole: it takes no word after it.
            if is_merge_value_flag(a) {
                i += 1;
            }
        } else if a.len() > 2 && a.starts_with('-') {
            // pflag reads `-sb x` as `-s -b x`: a cluster other than a short value flag with its value glued on
            // (`-bx`) hides which word is a flag's value, so the target is not read.
            if !a.get(..2).is_some_and(is_merge_value_flag) {
                return None;
            }
        } else if a.len() == 2 && a.starts_with('-') {
            if is_merge_value_flag(a) {
                i += 1;
            }
        } else {
            words.push(a);
        }
        i += 1;
    }
    let &[pr_word, merge_word, target] = words.as_slice() else {
        return None;
    };
    if pr_word != "pr" || merge_word != "merge" {
        return None;
    }
    if !target.is_empty() && target.bytes().all(|b| b.is_ascii_digit()) {
        let repo = repo.filter(|repo| REPO_NAME.is_match(repo))?;
        return Some((repo, target.parse().ok().filter(|pr| *pr > 0)?));
    }
    let caps = PR_URL.captures(target)?;
    let url_repo = caps.get(1)?.as_str();
    if repo.is_some_and(|repo| !repo.eq_ignore_ascii_case(url_repo)) {
        return None;
    }
    Some((url_repo.to_owned(), caps.get(2)?.as_str().parse().ok()?))
}

/// Whether `flag`, spelled whole, is a value flag of `gh` or of `gh pr merge`.
fn is_merge_value_flag(flag: &str) -> bool {
    GH_VALUES.contains(&flag) || MERGE_VALUES.contains(&flag)
}

/// hub: its own `merge` and `api`; everything else it hands to git.
pub fn hub(args: &[String], ctx: &mut Ctx<'_>) -> Check {
    let sub = args
        .iter()
        .find(|a| !a.starts_with('-'))
        .map(String::as_str);
    if sub == Some("merge") && !args.iter().any(|a| a == "--help") {
        return Ok(Some(hit(Rule::HubMerge, &prefixed("hub", args))));
    }
    if sub == Some("api") {
        let at = args.iter().position(|a| a == "api").map_or(0, |at| at + 1);
        return api(
            args.get(at..).unwrap_or_default(),
            ctx,
            &prefixed("hub", args),
        );
    }
    git(args, ctx)
}

/// `$1`…`$9` and `$@` of a gh alias or shell alias replaced by `args`; leftover args appended for `!` aliases.
fn placeholders(text: &str, args: &[String]) -> String {
    let mut used = false;
    let out = PLACEHOLDER.replace_all(text, |caps: &Captures<'_>| {
        used = true;
        let which = caps.get(1).map_or("", |m| m.as_str());
        if which == "@" || which == "*" {
            return shell_words(args.iter().map(String::as_str));
        }
        // `$0` names `args[-1]`, which is none.
        let arg = which
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|at| args.get(at));
        shell_words([arg.map_or("", String::as_str)])
    });
    if used {
        return out.into_owned();
    }
    shell_line(&out, args)
}

const API_VALUES: &[&str] = &[
    "-H",
    "--header",
    "-q",
    "--jq",
    "-t",
    "--template",
    "--cache",
    "-p",
    "--preview",
    "--hostname",
];

fn api(args: &[String], ctx: &Ctx<'_>, words: &[String]) -> Check {
    let mut method: Option<String> = None;
    let mut field_args: Vec<String> = Vec::new();
    let mut input: Option<String> = None;
    let mut pos: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args.get(i).map_or("", String::as_str);
        if let Some(method_option) = option_at(args, i, &GH_API_METHOD) {
            method = method_option.value;
            i = method_option.end;
        } else if let Some(field_option) = option_at(args, i, &GH_API_FIELD) {
            field_args.push(field_option.value.unwrap_or_default());
            i = field_option.end;
        } else if let Some(input_option) = option_at(args, i, &GH_API_INPUT) {
            input = input_option.value;
            i = input_option.end;
        } else if API_VALUES.contains(&a) {
            i += 1;
        } else if !a.starts_with('-') {
            pos.push(a);
        }
        i += 1;
    }
    let mut field_map: BTreeMap<String, String> = BTreeMap::new();
    let mut bodies: Vec<String> = Vec::new();
    // A body read from stdin or a file this checker cannot read: unknown, so a write it would make is assumed.
    let mut unknown = false;
    let mut read_body = |path: &str| -> Result<String, Stop> {
        let text = if path == "-" {
            None
        } else {
            ctx.probe.read_file(&resolve(&ctx.cwd, path))?
        };
        unknown = unknown || text.is_none();
        Ok(text.unwrap_or_default())
    };
    for f in &field_args {
        let (key, raw) = match f.find('=') {
            Some(eq) => (
                f.get(..eq).unwrap_or_default(),
                f.get(eq + 1..).unwrap_or_default(),
            ),
            None => (f.as_str(), ""),
        };
        let value = match raw.strip_prefix('@') {
            Some(path) => read_body(path)?,
            None => raw.to_owned(),
        };
        field_map.insert(key.to_owned(), value.clone());
        bodies.push(value);
    }
    if let Some(input) = &input {
        bodies.push(read_body(input)?);
    }
    let verb = method
        .unwrap_or_else(|| {
            if field_args.is_empty() && input.is_none() {
                "GET".to_owned()
            } else {
                "POST".to_owned()
            }
        })
        .to_uppercase();
    let endpoint = pos.first().copied().unwrap_or("");
    let graphql_read = endpoint == "graphql"
        && !unknown
        && !bodies.iter().any(|b| b.to_lowercase().contains("mutation"));
    if documentalist(ctx.who) && verb != "GET" && !graphql_read {
        return Ok(Some(hit(Rule::DocumentalistDelivery, words)));
    }
    let rule = match classify(&verb, endpoint, &bodies.join("\n"), &field_map)? {
        Some(rule) => Some(rule),
        None if unknown => blind_write(endpoint),
        None => None,
    };
    Ok(rule.map(|rule| hit(rule, words)))
}

#[cfg(test)]
mod tests {
    use super::placeholders;

    fn v(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    // TS placeholders: ("pr merge $1", ["5", "x y"]) → "pr merge 5"; ("pr $@", ["a b"]) → "pr 'a b'";
    // ("echo", ["a b"]) → "echo 'a b'"; ("x $0", ["a"]) → "x ''".
    #[test]
    fn fills_an_aliass_placeholders() {
        assert_eq!(placeholders("pr merge $1", &v(&["5", "x y"])), "pr merge 5");
        assert_eq!(placeholders("pr $@", &v(&["a b"])), "pr 'a b'");
        assert_eq!(placeholders("echo", &v(&["a b"])), "echo 'a b'");
        assert_eq!(placeholders("x $0", &v(&["a"])), "x ''");
    }
}
