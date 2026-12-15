//! The vault habits: reading a password manager the way an agent would without a grant. Credentials come only from
//! `credential_grant`, `search_credential` and `with_credentials`, whose node holds the vault session and whose values
//! reach a child's environment, never a tool result. `docs/specs/2026-12-06-privileged-access.md` section 9 is the
//! table; a refusal names what was caught, never a value. Setting a vault session variable is refused as much as
//! expanding one: a raw session key handed to `op` or `bw` reads the vault without a grant.

use crate::guard::shell::{Command, Segment, Word};
use crate::guard::{Hit, Rule};

use super::context::{assignment, hit};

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

/// The refusal for setting the vault session variable `text` starts with, shown `NAME=…`, never its value; an account
/// the checker could not expand (`OP_SESSION_$account`) shows as `OP_SESSION_*`.
fn session_set(text: &str) -> Hit {
    let name = text
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .next()
        .unwrap_or_default();
    let shown = if name == "OP_SESSION_" {
        "OP_SESSION_*"
    } else {
        name
    };
    caught(&format!("{shown}=…"))
}

/// Whether the argument `word` names a vault session variable, alone (`export BW_SESSION`) or assigned
/// (`BW_SESSION=…`, `BW_SESSION+=…`). The name is read up to the first `=`, so one the checker could not expand
/// (`OP_SESSION_$account`) still counts.
fn names_vault_session(word: &str) -> bool {
    let name = word.split_once('=').map_or(word, |(name, _)| name);
    is_vault_session(name.strip_suffix('+').unwrap_or(name))
}

/// The refusal for a command's prefix assignments (`OP_SESSION_x=… op …`, `BW_SESSION=…` alone) that set a vault
/// session variable: handing `op` or `bw` a raw session key, whatever the value (a literal, `$(cat file)`).
pub(crate) fn assigns_vault_session(assigned: &[(String, String)]) -> Option<Hit> {
    assigned
        .iter()
        .find(|(name, _)| is_vault_session(name))
        .map(|(name, _)| session_set(name))
}

/// The refusal for `program` run with `args` setting a vault session variable: `export`, `declare`, `typeset`,
/// `local`, `readonly`, `set` naming one; `env`, `sudo`, `doas` assigning one for the command they run; `read`,
/// `mapfile`, `readarray` reading a file into one; `printf -v` writing one. `unset` and `env -u` only remove one
/// and pass.
pub(crate) fn sets_vault_session(program: &str, args: &[String]) -> Option<Hit> {
    let set: &str = match program {
        "export" | "declare" | "typeset" | "local" | "readonly" | "set" | "read" | "mapfile"
        | "readarray" => args.iter().find(|a| names_vault_session(a))?,
        "env" | "sudo" | "doas" => args
            .iter()
            .find(|a| assignment(a).is_some() && names_vault_session(a))?,
        "printf" => args.iter().enumerate().find_map(|(at, a)| {
            let target = if a == "-v" {
                args.get(at + 1)?.as_str()
            } else {
                a.strip_prefix("-v")?
            };
            names_vault_session(target).then_some(target)
        })?,
        _ => return None,
    };
    Some(session_set(set))
}

/// The refusal for code writing a vault session variable into an environment, from the text of the write.
pub(crate) fn code_sets_vault_session(write: &str) -> Hit {
    let at = ["BW_SESSION", "OP_SESSION_"]
        .iter()
        .filter_map(|name| write.find(name))
        .min()
        .unwrap_or_default();
    session_set(write.get(at..).unwrap_or(write))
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
