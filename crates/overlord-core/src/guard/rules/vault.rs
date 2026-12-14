//! The vault habits: reading a password manager the way an agent would without a grant. Credentials come only from
//! `credential_grant`, `search_credential` and `with_credentials`, whose node holds the vault session and whose values
//! reach a child's environment, never a tool result. `docs/specs/2026-12-06-privileged-access.md` section 9 is the
//! table; a refusal names what was caught, never a value.

use crate::guard::shell::{Command, Segment, Word};
use crate::guard::{Hit, Rule};

use super::context::hit;

/// The keychain service name the node stores its vault session under.
const KEYCHAIN_SERVICE: &str = "io.spare-cycles.overlord.vault";
/// `op`'s options that take the next word, which must not read as its subcommand.
const OP_VALUES: &[&str] = &["--account", "--config", "--format", "--session", "--vault"];
/// `bw`'s options that take the next word.
const BW_VALUES: &[&str] = &["--session", "--search", "--response", "--url"];

/// A refusal of `what`, as the user reads it after "refused before it ran".
fn caught(what: &str) -> Hit {
    hit(Rule::VaultHabit, &[what.to_owned()])
}

/// Whether `args` hand a session token: `--session TOKEN` or `--session=TOKEN`.
fn gives_session(args: &[String]) -> bool {
    args.iter()
        .any(|a| a == "--session" || a.starts_with("--session="))
}

/// Whether `args` carry the flag `name`, spelled alone or as `name=value`.
fn has_flag(args: &[String], name: &str) -> bool {
    args.iter()
        .any(|a| a == name || a.strip_prefix(name).is_some_and(|r| r.starts_with('=')))
}

/// The words of `args` past its options, an option in `values` taking the next word with it, up to `--`.
fn subcommands<'a>(args: &'a [String], values: &[&str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(a) = args.get(i) {
        if a == "--" {
            break;
        }
        if values.contains(&a.as_str()) {
            i += 1;
        } else if !a.starts_with('-') {
            out.push(a.as_str());
        }
        i += 1;
    }
    out
}

fn op_habit(args: &[String]) -> Option<Hit> {
    if gives_session(args) {
        return Some(caught("op --session"));
    }
    let words = subcommands(args, OP_VALUES);
    let first = words.first().copied()?;
    let second = words.get(1).copied().unwrap_or_default();
    match first {
        "read" | "inject" | "run" | "signin" | "get" => Some(caught(&format!("op {first}"))),
        "document" | "documents" if second == "get" => Some(caught("op document get")),
        "item" | "items" if second == "get" => ["--reveal", "--fields"]
            .into_iter()
            .find(|flag| has_flag(args, flag))
            .map(|flag| caught(&format!("op item get {flag}"))),
        _ => None,
    }
}

fn bw_habit(args: &[String]) -> Option<Hit> {
    if gives_session(args) {
        return Some(caught("bw --session"));
    }
    let words = subcommands(args, BW_VALUES);
    let first = words.first().copied()?;
    match first {
        "get" | "unlock" | "login" | "export" | "serve" => Some(caught(&format!("bw {first}"))),
        "list" if words.get(1) == Some(&"items") => Some(caught("bw list items")),
        _ => None,
    }
}

fn security_habit(args: &[String]) -> Option<Hit> {
    let reads = args
        .iter()
        .any(|a| a == "find-generic-password" || a == "find-internet-password");
    (reads && args.iter().any(|a| a.contains(KEYCHAIN_SERVICE))).then(|| {
        caught(&format!(
            "security find-generic-password {KEYCHAIN_SERVICE}"
        ))
    })
}

/// The refusal for the program `name` run with `args`, once wrappers and shells are unwrapped; `None` for any other
/// program and for `op --version`, `op account list`, `op whoami`, `bw status`.
pub fn vault_habit(name: &str, args: &[String]) -> Option<Hit> {
    match name {
        "op" => op_habit(args),
        "bw" => bw_habit(args),
        "security" => security_habit(args),
        "overlord-vault-helper" => Some(caught("overlord-vault-helper")),
        _ => None,
    }
}

/// Whether `name` is a variable that carries a vault session: `OP_SESSION_<account>` or `BW_SESSION`.
fn is_vault_session(name: &str) -> bool {
    name == "BW_SESSION" || name.starts_with("OP_SESSION_")
}

/// The vault session variable `word` expands, in a parameter or in the word of a parameter's operator.
fn expanded_in(word: &[Segment]) -> Option<&str> {
    word.iter().find_map(|segment| match segment {
        Segment::Param { name, arg, .. } => {
            is_vault_session(name).then_some(name.as_str()).or_else(|| {
                arg.as_ref().and_then(|script| {
                    script
                        .commands
                        .iter()
                        .flat_map(|c| &c.words)
                        .find_map(|w| expanded_in(w))
                })
            })
        }
        Segment::Lit { .. } | Segment::Sub { .. } => None,
    })
}

/// The refusal for a command whose words or redirections expand a vault session variable: any program, `echo` included.
/// A substitution inside is its own command, read when it runs.
pub(crate) fn expands_vault_session(cmd: &Command) -> Option<Hit> {
    let words: Vec<&Word> = cmd
        .words
        .iter()
        .chain(&cmd.herestring)
        .chain(&cmd.reads)
        .chain(&cmd.writes)
        .collect();
    words
        .into_iter()
        .find_map(|word| expanded_in(word))
        .map(|name| caught(&format!("${name}")))
}
