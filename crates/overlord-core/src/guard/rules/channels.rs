//! overlordd's own channels: the session host's socket and the API token, no way for one
//! session to reach another.

use std::sync::LazyLock;

use regex::Regex;

use crate::guard::path::{basename, resolve, tilde};
use crate::guard::shell::Command;
use crate::guard::{Hit, Probe, ProbeError, Rule, Who};
use crate::json::SPACE;
use crate::state::{
    API_PORT, API_PORT_ENV, CLIENT_FILE_TAIL, SECRET_FILES, SESSION_HOST_STORE, STATE_TAIL,
};

use super::context::{Check, Ctx, compile, guard_path, hit};
use super::expand::stdin_text;
use super::programs::{HTTP, runs_code};

/// A session other than the main session: overlordd's session host and API are no way for it to reach another.
pub(crate) fn host_barred(who: &Who<'_>) -> bool {
    who.is_session() && !who.main()
}

/// Refuse paths to this host's private restore file or its atomic-write sibling, for every role.
pub fn launch_store_paths<'a>(
    paths: impl IntoIterator<Item = &'a str>,
    cwd: &str,
    probe: &dyn Probe,
) -> Result<Option<Hit>, ProbeError> {
    for path in paths {
        let name = path.rsplit('/').next().unwrap_or(path);
        if name != SESSION_HOST_STORE && name.strip_suffix(".tmp") != Some(SESSION_HOST_STORE) {
            continue;
        }
        let Some(state) = probe.execution_state_dir()? else {
            return Ok(None);
        };
        let home = if path.starts_with("~/") {
            probe.env("HOME")?
        } else {
            None
        };
        let path = resolve(cwd, &tilde(path, home.as_deref()));
        if path == resolve(&resolve(cwd, &state), name) {
            return Ok(Some(Hit {
                rule: Rule::SessionHostReach,
                matched: SESSION_HOST_STORE.to_owned(),
                in_text: false,
            }));
        }
    }
    Ok(None)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HostFiles {
    /// The session host's socket, the API token, the state dir's other secrets and the user's client file, absolute.
    pub paths: Vec<String>,
    /// Text that names one of them: each absolute path, and its tail under the home directory (`~/…`, `$HOME/…`).
    pub names: Vec<String>,
    /// Text that names the state directory, which code may join with a file's own name.
    pub dirs: Vec<String>,
}

/// node's `join(dir, name)` for the state directory: normalized when `dir` is absolute (as `OVERLORD_STATE_DIR` is
/// required to be), else plainly joined.
fn state_file(dir: &str, name: &str) -> String {
    if dir.starts_with('/') {
        resolve(dir, name)
    } else if dir.is_empty() {
        name.to_owned()
    } else {
        format!("{}/{name}", dir.trim_end_matches('/'))
    }
}

pub(crate) fn host_files(probe: &dyn Probe) -> Result<HostFiles, ProbeError> {
    let dir = probe.state_dir()?;
    // The read-token key too: with it a session could compute another session's token. `overlord api get` reads it.
    let paths: Vec<String> = SECRET_FILES
        .iter()
        .map(|name| state_file(&dir, name))
        .collect();
    let home = probe.env("HOME")?;
    let tail = match home
        .as_deref()
        .and_then(|home| dir.strip_prefix(home))
        .and_then(|rest| rest.strip_prefix('/'))
    {
        Some(tail) => Some(tail.to_owned()),
        None => dir
            .ends_with(&format!("/{STATE_TAIL}"))
            .then(|| STATE_TAIL.to_owned()),
    };
    let mut dirs = vec![dir.clone()];
    dirs.extend(tail.clone());
    dirs.push("OVERLORD_STATE_DIR".to_owned());
    let mut paths = paths;
    let mut names = paths.clone();
    if let Some(tail) = &tail {
        names.extend(paths.iter().map(|p| format!("{tail}/{}", basename(p))));
    }
    // The user's client file: its token runs every verb as the user.
    if let Some(home) = &home {
        let client = format!("{}/{CLIENT_FILE_TAIL}", home.trim_end_matches('/'));
        names.push(client.clone());
        paths.push(client);
    }
    names.push(CLIENT_FILE_TAIL.to_owned());
    Ok(HostFiles { paths, names, dirs })
}

/// Whether `word`, run at `cwd`, names one of `files`: holds a name's text, or resolves to a path that does (`./`,
/// `..` and `//` spellings, a relative path in the directory a `cd` went to).
pub(crate) fn names_host_file(word: &str, cwd: &str, files: &HostFiles) -> bool {
    let resolved = guard_path(cwd, word);
    files
        .names
        .iter()
        .any(|n| word.contains(n.as_str()) || resolved.contains(n.as_str()))
}

static BEARER: LazyLock<Regex> = LazyLock::new(|| {
    compile(&format!(
        r#"(?i)authorization["'`]?[{SPACE}]*[:=,][{SPACE}]*[^\n]{{0,8}}?bearer(?-u:\b)"#
    ))
});
static LOOPBACK: LazyLock<Regex> = LazyLock::new(|| {
    compile(r"(?:^|[^A-Za-z0-9_.-])(?:127\.0\.0\.1|localhost|\[::1\]|0\.0\.0\.0):([0-9]+)")
});
/// overlord's own helpers that read the token or open the socket's path.
static HOST_HELPERS: LazyLock<Regex> = LazyLock::new(|| {
    compile(&format!(
        r"(?-u:\b)(?:readApiToken|apiTokenFile|agentHostSocket)[{SPACE}]*\("
    ))
});

/// Text carrying a bearer token to overlordd's API on this host: the port `OVERLORD_API_PORT` names, else overlord's
/// own.
fn calls_api(text: &str, probe: &dyn Probe) -> Result<bool, ProbeError> {
    let port = probe
        .env(API_PORT_ENV)?
        .unwrap_or_else(|| API_PORT.to_string());
    Ok(BEARER.is_match(text)
        && LOOPBACK
            .captures_iter(text)
            .any(|m| m.get(1).is_some_and(|p| p.as_str() == port)))
}

/// Code that reaches for the session host or the API: a file's path or workspace's helper for it, the state directory
/// joined with a file's own name, or a bearer call to overlordd's API.
pub(crate) fn code_reaches_host(code: &str, probe: &dyn Probe) -> Result<bool, ProbeError> {
    let files = host_files(probe)?;
    Ok(files.names.iter().any(|n| code.contains(n.as_str()))
        || HOST_HELPERS.is_match(code)
        || (files.dirs.iter().any(|d| code.contains(d.as_str()))
            && files.paths.iter().any(|p| code.contains(&basename(p))))
        || calls_api(code, probe)?)
}

/// The supported shell diagnostic shape is `jq [switches] filter [file…]`. The filter is program text, never a path.
/// Calls with value-taking flags and positional-data modes are not inferred to have this shape.
fn jq_diagnostic_files(args: &[String]) -> &[String] {
    let switch_count = args
        .iter()
        .take_while(|arg| arg.starts_with('-') && *arg != "-" && *arg != "--")
        .count();
    let (flags, rest) = args.split_at(switch_count);
    let switches = flags.iter().all(|arg| match arg.as_str() {
        "--raw-output"
        | "--raw-output0"
        | "--compact-output"
        | "--slurp"
        | "--raw-input"
        | "--exit-status"
        | "--sort-keys"
        | "--monochrome-output"
        | "--color-output"
        | "--join-output"
        | "--ascii-output"
        | "--tab"
        | "--unbuffered"
        | "--stream"
        | "--stream-errors"
        | "--seq" => true,
        short => short
            .strip_prefix('-')
            .is_some_and(|s| !s.is_empty() && s.bytes().all(|c| b"cRrseSaCMj".contains(&c))),
    });
    let rest = match rest {
        [separator, rest @ ..] if separator == "--" => rest,
        _ => rest,
    };
    match rest {
        [_, files @ ..]
            if switches
                && files
                    .iter()
                    .all(|file| file == "-" || !file.starts_with('-')) =>
        {
            files
        }
        _ => &[],
    }
}

/// `session-host-reach` on one program and its arguments: one that names the session host's socket or the API token,
/// code fed to an interpreter that does, or an HTTP client carrying a bearer token to overlordd's API. `echo` and
/// `printf` only print what they name.
pub(crate) fn host_reach(
    name: &str,
    args: &[String],
    words: &[String],
    cmd: &Command,
    ctx: &Ctx<'_>,
) -> Check {
    if name == "echo" || name == "printf" {
        return Ok(None);
    }
    if name == "jq"
        && let Some(refused) = launch_store_paths(
            jq_diagnostic_files(args).iter().map(String::as_str),
            &ctx.cwd,
            ctx.probe,
        )?
    {
        return Ok(Some(refused));
    }
    let fed = if runs_code(name) {
        stdin_text(cmd, ctx)?
    } else {
        None
    };
    let files = host_files(ctx.probe)?;
    let reaches = args.iter().any(|a| names_host_file(a, &ctx.cwd, &files))
        || match &fed {
            Some(fed) => code_reaches_host(fed, ctx.probe)?,
            None => false,
        }
        || (HTTP.contains(&name) && calls_api(&args.join("\n"), ctx.probe)?);
    Ok(
        (reaches && host_barred(ctx.who) && ctx.applies(Rule::SessionHostReach))
            .then(|| hit(Rule::SessionHostReach, words)),
    )
}

#[cfg(test)]
mod tests {
    use super::jq_diagnostic_files;

    #[test]
    fn jq_input_files_preserve_stdin_and_a_named_input_after_the_filter() {
        let args = ["-r", "keys", "-", "source-notes.json"].map(str::to_owned);
        assert_eq!(jq_diagnostic_files(&args), ["-", "source-notes.json"]);
    }

    #[test]
    fn jq_formatting_and_streaming_switches_preserve_named_inputs() {
        let args = [
            "--tab",
            "--unbuffered",
            "--stream-errors",
            "--seq",
            ".",
            "source-notes.json",
        ]
        .map(str::to_owned);
        assert_eq!(jq_diagnostic_files(&args), ["source-notes.json"]);
    }
}
