//! gh and hub: a pull request merged, and a GitHub API call that merges or moves a protected
//! ref. `gh pr merge` never passes, `--admin` included, whoever runs it: only overlordd's land merges a pull request.
//!
//! Left out (removed with the pipeline): `ghCommand`'s `pr create` branch and `api`'s pull-request `POST` branch,
//! which only led to `pipelineHit("pr", …)` (and the branch read it needed); `PULLS_PATH`, `OWNER_PREFIX`.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::{Captures, Regex};

use crate::guard::argv::{
    GH_API_FIELD, GH_API_INPUT, GH_API_METHOD, GH_VALUES, gh_command_args, option_at, positionals,
    stands_alone,
};
use crate::guard::path::resolve;
use crate::guard::{Rule, Run};

use super::context::{
    Check, Ctx, DefKey, OPAQUE, Reading, Stop, compile, deeper, documentalist, hit, prefixed,
    record, scratch, shell_line, shell_words,
};
use super::expand::split_words;
use super::git::git;
use super::http::{ApiScope, blind_write, classify};
use super::writes::outside_main;

/// `POSITIONAL_REF`, `\$\d`.
static POSITIONAL_REF: LazyLock<Regex> = LazyLock::new(|| compile(r"\$[0-9]"));
/// The placeholders of a gh alias, `\$(\d|@|\*)` (`g`).
static PLACEHOLDER: LazyLock<Regex> = LazyLock::new(|| compile(r"\$([0-9]|@|\*)"));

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
    let typed = if let Reading::Verdict(typed) = aliased(&sub, after, ctx)? {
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
        gh_command(args, ctx, &words, leading.is_none())?
    };
    let Some(leading) = leading else {
        return Ok(typed);
    };
    if typed.is_some() {
        return Ok(typed);
    }
    // An alias is a cobra command: the path cobra finds can name one the typed reading skipped as a flag's value.
    if let Reading::Verdict(Some(verdict)) = aliased(
        leading.first().map_or("", String::as_str),
        leading.get(1..).unwrap_or_default(),
        ctx,
    )? {
        return Ok(Some(verdict));
    }
    gh_command(&leading, ctx, &words, true)
}

/// What gh does when `sub`, then `after`, names one of its aliases; `Skipped` when it names none.
fn aliased(sub: &str, after: &[String], ctx: &Ctx<'_>) -> Result<Reading, Stop> {
    let key = DefKey::GhAlias(sub.to_owned());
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
        return Ok(Reading::Skipped);
    };
    expand_alias(&alias, after, &deeper(ctx, Some(key), None)).map(Reading::Verdict)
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
    let verdict = expand_alias(&alias, &[], &scratch(ctx))?;
    if verdict.is_none() {
        ctx.aliases_written
            .borrow_mut()
            .insert(DefKey::GhAlias(name.clone()), alias);
    }
    Ok(verdict)
}

/// The `gh pr` verbs that only read: every other one writes a pull request, which a documentalist never does.
const READ_PR_VERBS: &[&str] = &["view", "list", "diff", "checks", "status"];

/// What the gh command `args` name does, its verb read past gh's value flags; `words` is the command as typed.
/// `command_path` says `args` lead with the command cobra runs (`gh_command_args`), which alone the worker allowlist
/// judges: a word the typed reading takes for the command may be a flag's value.
fn gh_command(args: &[String], ctx: &Ctx<'_>, words: &[String], command_path: bool) -> Check {
    let pos = positionals(args, &GH_VALUES);
    let sub = pos.first().map(String::as_str);
    let verb = pos.get(1).map(String::as_str);
    if ctx.applies(Rule::DocumentalistDelivery)
        && documentalist(ctx.who)
        && sub == Some("pr")
        && verb.is_some_and(|v| !READ_PR_VERBS.contains(&v))
    {
        return Ok(Some(hit(Rule::DocumentalistDelivery, words)));
    }
    if ctx.applies(Rule::GhPrMerge) && sub == Some("pr") && verb == Some("merge") {
        return Ok(Some(hit(Rule::GhPrMerge, words)));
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
    if let Some(sub) = sub
        && command_path
        && !sub.contains(OPAQUE)
        && !verb.is_some_and(|v| v.contains(OPAQUE))
        && ctx.applies(Rule::GhAdmin)
        && outside_main(ctx.who)
        && !worker_may_run(sub, verb)
        && !names_gh_alias(sub, ctx)?
    {
        return Ok(Some(hit(Rule::GhAdmin, words)));
    }
    Ok(None)
}

/// Whether `sub` is a gh alias, of the host's config or written earlier on this line: gh runs its expansion, which
/// `aliased` already checked.
fn names_gh_alias(sub: &str, ctx: &Ctx<'_>) -> Result<bool, Stop> {
    if ctx
        .aliases_written
        .borrow()
        .contains_key(&DefKey::GhAlias(sub.to_owned()))
    {
        return Ok(true);
    }
    Ok(ctx.probe.gh_aliases()?.contains_key(sub))
}

/// The verbs that only read, wherever a built-in gh command has them.
const READ_VERBS: &[&str] = &[
    "view", "list", "diff", "checks", "status", "watch", "download",
];

/// Whether a worker may run the built-in gh command `sub` `verb` (`verb` `None`: the command's help). Any command not
/// named here (`codespace` included), an extension's above all (an executable nobody read), is the main session's.
/// `api` and `alias set` are read by their own rules first.
fn worker_may_run(sub: &str, verb: Option<&str>) -> bool {
    let only = |verbs: &[&str]| verb.is_none_or(|v| READ_VERBS.contains(&v) || verbs.contains(&v));
    match sub {
        "help" | "version" | "status" | "search" | "browse" | "completion" | "accessibility"
        | "a11y" => true,
        "pr" => only(&[
            "create", "new", "comment", "edit", "ready", "close", "reopen", "checkout", "co",
        ]),
        "issue" => verb.is_none_or(|v| !matches!(v, "delete" | "transfer" | "lock" | "unlock")),
        "run" => only(&["rerun", "cancel"]),
        "workflow" | "gist" | "cache" | "secret" | "ssh-key" | "gpg-key" | "org" | "alias" => {
            only(&[])
        }
        "repo" => only(&["clone", "fork", "set-default"]),
        "release" => only(&["verify", "verify-asset"]),
        "ruleset" | "rs" => only(&["check"]),
        "variable" | "config" => only(&["get"]),
        "label" => only(&["create", "edit", "clone"]),
        "project" => only(&[
            "field-list",
            "field-create",
            "item-list",
            "item-add",
            "item-archive",
            "item-create",
            "item-delete",
            "item-edit",
        ]),
        "auth" => only(&["token", "git-credential"]),
        "extension" | "extensions" | "ext" => only(&["search", "browse"]),
        "attestation" | "at" => only(&["verify", "trusted-root"]),
        _ => false,
    }
}

/// hub: its own `merge` and `api`, and for a worker the repository, release and gist writes of its own; everything
/// else it hands to git.
pub fn hub(args: &[String], ctx: &mut Ctx<'_>) -> Check {
    let sub = args
        .iter()
        .find(|a| !a.starts_with('-'))
        .map(String::as_str);
    if ctx.applies(Rule::HubMerge) && sub == Some("merge") && !args.iter().any(|a| a == "--help") {
        return Ok(Some(hit(Rule::HubMerge, &prefixed("hub", args))));
    }
    if ctx.applies(Rule::GhAdmin) && outside_main(ctx.who) && hub_admin(args) {
        return Ok(Some(hit(Rule::GhAdmin, &prefixed("hub", args))));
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

/// Whether hub `args` create or delete a repository, write a release or a gist, or transfer an issue.
fn hub_admin(args: &[String]) -> bool {
    let pos: Vec<&str> = args
        .iter()
        .filter(|a| !a.starts_with('-'))
        .map(String::as_str)
        .collect();
    let verb = pos.get(1).copied();
    match pos.first().copied() {
        Some("create" | "delete") => true,
        Some("release") => verb.is_some_and(|v| v != "show"),
        Some("gist") => verb.is_some_and(|v| v != "show"),
        Some("issue") => verb == Some("transfer"),
        _ => false,
    }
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

/// `gh api`'s arguments: the method, the `-f`/`-F` fields as spelled (`key=value`, `key=@file`), the `--input` and
/// the operands (the endpoint first).
struct ApiArgv<'a> {
    method: Option<String>,
    fields: Vec<String>,
    input: Option<String>,
    pos: Vec<&'a str>,
}

fn parse_api_argv(args: &[String]) -> ApiArgv<'_> {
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
    ApiArgv {
        method,
        fields: field_args,
        input,
        pos,
    }
}

/// What a `gh api` call sends: each field by its key, every body (the fields' values, then the `--input`'s text) and
/// whether one is `unknown`: read from stdin or a file this checker cannot read.
struct ApiBodies {
    field_map: BTreeMap<String, String>,
    bodies: Vec<String>,
    unknown: bool,
}

/// The bodies `call` sends, a `@file` field's and `--input`'s read through the probe, in argument order.
fn read_api_bodies(call: &ApiArgv<'_>, ctx: &Ctx<'_>) -> Result<ApiBodies, Stop> {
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
    for f in &call.fields {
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
    if let Some(input) = &call.input {
        bodies.push(read_body(input)?);
    }
    Ok(ApiBodies {
        field_map,
        bodies,
        unknown,
    })
}

fn api(args: &[String], ctx: &Ctx<'_>, words: &[String]) -> Check {
    let call = parse_api_argv(args);
    let ApiBodies {
        field_map,
        bodies,
        unknown,
    } = read_api_bodies(&call, ctx)?;
    let verb = call
        .method
        .unwrap_or_else(|| {
            if call.fields.is_empty() && call.input.is_none() {
                "GET".to_owned()
            } else {
                "POST".to_owned()
            }
        })
        .to_uppercase();
    let endpoint = call.pos.first().copied().unwrap_or("");
    let graphql_read = endpoint == "graphql"
        && !unknown
        && !bodies.iter().any(|b| b.to_lowercase().contains("mutation"));
    if ctx.applies(Rule::DocumentalistDelivery)
        && documentalist(ctx.who)
        && verb != "GET"
        && !graphql_read
    {
        return Ok(Some(hit(Rule::DocumentalistDelivery, words)));
    }
    let scope = ApiScope::of(ctx);
    let rule = match classify(&verb, endpoint, &bodies.join("\n"), &field_map, &scope)? {
        Some(rule) => Some(rule),
        None if unknown => blind_write(endpoint).filter(|rule| ctx.applies(*rule)),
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
