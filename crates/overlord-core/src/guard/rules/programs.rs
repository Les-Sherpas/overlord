//! What the programs a command line names do with their arguments: interpreters,
//! wrappers, runners, kills.
//!
//! One change: `env --split-string` without `=` takes the next word as its text, as `-S` does (env's own syntax); TS
//! read the flag itself as the text and spliced it back in place, looping forever.

use std::sync::LazyLock;

use regex::Regex;

use super::context::{FOUND, IDENTITY, SPACES, assignment, compile, injects_git_config};

pub(crate) const SHELLS: &[&str] = &["bash", "sh", "zsh", "dash", "ksh", "mksh", "ash", "fish"];
pub(crate) static PYTHON: LazyLock<Regex> =
    LazyLock::new(|| compile(r"^python(?:[0-9]+(?:\.[0-9]+)?)?$"));
pub const JS: &[&str] = &["node", "bun", "deno", "nodejs", "tsx", "ts-node"];
pub(crate) const OTHER_CODE: &[&str] = &["perl", "ruby", "php"];
pub const HTTP: &[&str] = &["curl", "wget", "http", "https", "xh", "xhs"];
/// Whether `name` is an interpreter of code: Python, a JS runtime, perl, ruby or php.
pub(crate) fn runs_code(name: &str) -> bool {
    PYTHON.is_match(name) || JS.contains(&name) || OTHER_CODE.contains(&name)
}

/// Commands that run their arguments as a command line of their own.
pub(crate) const AS_TEXT: &[&str] = &["watch", "su", "script", "ssh"];

/// Programs that kill by name or pattern on their own.
const PATTERN_KILLERS: &[&str] = &["pkill", "killall", "killall5"];
/// What they do without killing anything.
const KILLER_INFO: &[&str] = &["-h", "--help", "-V", "--version", "-l", "--list"];
/// Programs that find PIDs by name, pattern, file or port: a `kill` fed their output is a kill by pattern.
pub(crate) const PID_FINDERS: &[&str] = &["pgrep", "pidof", "ps", "lsof", "fuser"];

/// `kill`'s PID operands: past its signal option (`-9`, `-s KILL`, `-n 9`) and a `--`. None for signal 0, which
/// only asks whether a process exists.
fn kill_operands(args: &[String]) -> &[String] {
    let first = args.first().map_or("", String::as_str);
    let mut i = 0;
    if first == "-s" || first == "-n" {
        i = 2;
    } else if first.starts_with('-') && first != "--" {
        i = 1;
    }
    if first == "-0" || (i == 2 && args.get(1).is_some_and(|a| a == "0")) {
        return &[];
    }
    let start = if args.get(i).is_some_and(|a| a == "--") {
        i + 1
    } else {
        i
    };
    args.get(start..).unwrap_or_default()
}

/// A kill that does not name the process it stops: `pkill`/`killall`, `fuser -k`, `kill -1` (every process the
/// user may signal), or `kill` of PIDs a finder produced, by whatever route they reached it (`FOUND`). A kill of PIDs
/// the session recorded (`$!`, `%1`, a number, a pid file) names them.
pub(crate) fn kills_by_pattern(name: &str, args: &[String]) -> bool {
    if PATTERN_KILLERS.contains(&name) {
        return !args.iter().all(|a| KILLER_INFO.contains(&a.as_str()));
    }
    if name == "fuser" {
        return args
            .iter()
            .any(|a| a == "-k" || a == "--kill" || fuser_kill_cluster(a));
    }
    name == "kill"
        && kill_operands(args)
            .iter()
            .any(|a| a == "-1" || a.contains(FOUND))
}

/// `^-[a-z]*k`: a short cluster holding `-k`.
fn fuser_kill_cluster(a: &str) -> bool {
    a.strip_prefix('-').is_some_and(|rest| {
        rest.chars()
            .take_while(char::is_ascii_lowercase)
            .any(|c| c == 'k')
    })
}

/// `env`, `sudo` or `doas` setting an identity variable for the command it runs.
pub(crate) fn forges_identity(name: &str, args: &[String]) -> bool {
    if name != "env" && name != "sudo" && name != "doas" {
        return false;
    }
    args.iter()
        .any(|a| assignment(a).is_some_and(|(n, _)| IDENTITY.contains(&n.as_str())))
}

/// `env`, `sudo` or `doas` setting a variable that hands git config ([`injects_git_config`]) for the command it runs.
pub(crate) fn sets_git_config(name: &str, args: &[String]) -> bool {
    if name != "env" && name != "sudo" && name != "doas" {
        return false;
    }
    args.iter()
        .any(|a| assignment(a).is_some_and(|(n, _)| injects_git_config(&n)))
}

/// Session harnesses: one started without overlord's identity variables runs with no merge guard loaded (omp's guard
/// extension loads from those same variables).
const HARNESSES: &[&str] = &["omp", "claude", "codex", "pi"];

/// Whether `name` starts a session harness: one of `HARNESSES`.
pub(crate) fn starts_harness(name: &str) -> bool {
    HARNESSES.contains(&name)
}

/// The identity variables `env` removes for the command it runs: `-u`/`--unset` names, all of them for `-i`.
pub(crate) fn env_strips(args: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while let Some(a) = args.get(i) {
        if a == "-i" || a == "--ignore-environment" || a == "-" {
            return IDENTITY.iter().map(|n| (*n).to_owned()).collect();
        }
        if a == "-u" || a == "--unset" {
            out.push(args.get(i + 1).cloned().unwrap_or_default());
        } else if let Some(name) = a.strip_prefix("--unset=") {
            out.push(name.to_owned());
        } else if a == "--" || (!a.starts_with('-') && assignment(a).is_none()) {
            break;
        }
        if wrapper_values("env").contains(&a.as_str()) {
            i += 1;
        }
        i += 1;
    }
    out.retain(|n| IDENTITY.contains(&n.as_str()));
    out
}

/// The string `xargs` replaces in its command with each line it reads: `-I STR`, `-ISTR`, `--replace[=STR]` or `-i[STR]`
/// (`{}` by default). `None` when it appends what it reads instead.
pub(crate) fn xargs_placeholder(args: &[String]) -> Option<String> {
    let values = wrapper_values("xargs");
    let mut i = 0;
    while let Some(a) = args.get(i) {
        if a == "--" || !a.starts_with('-') {
            return None;
        }
        if a == "-I" {
            return args.get(i + 1).cloned();
        }
        if a == "-i" || a == "--replace" {
            return Some("{}".to_owned());
        }
        if let Some(glued) = a
            .strip_prefix("-I")
            .or_else(|| a.strip_prefix("--replace="))
            .or_else(|| a.strip_prefix("-i"))
        {
            return Some(glued.to_owned());
        }
        i += if values.contains(&a.as_str()) { 2 } else { 1 };
    }
    None
}

/// Options a wrapper takes that consume the next word.
fn wrapper_values(name: &str) -> &'static [&'static str] {
    match name {
        "doas" => &["-u", "-C"],
        "env" => &["-u", "--unset", "-C", "--chdir"],
        "exec" => &["-a"],
        "ionice" => &["-c", "-n", "-p", "-P", "-u"],
        "nice" => &["-n", "--adjustment"],
        "stdbuf" => &["-i", "-o", "-e"],
        "sudo" => &[
            "-u", "-g", "-C", "-D", "-h", "-p", "-r", "-t", "-U", "-T", "--user", "--group",
        ],
        "timeout" => &["-s", "-k", "--signal", "--kill-after"],
        "sshpass" => &["-p", "-f", "-d", "-P"],
        "xargs" => &[
            "-I",
            "-n",
            "-P",
            "-L",
            "-l",
            "-s",
            "-d",
            "-E",
            "-e",
            "-a",
            "--max-args",
            "--max-procs",
        ],
        "flock" => &["-w", "--timeout", "-E", "--conflict-exit-code"],
        _ => &[],
    }
}

const PLAIN_WRAPPERS: &[&str] = &[
    "builtin",
    "nohup",
    "setsid",
    "time",
    "chronic",
    "unbuffer",
    "caffeinate",
    "command",
    "exec",
    "env",
    "nice",
    "ionice",
    "stdbuf",
    "sudo",
    "doas",
    "timeout",
    "xargs",
    "flock",
    "sshpass",
];

/// Package runners: the program after their options runs as a command; each with the first word it needs, if any.
fn runner(name: &str) -> Option<&'static [&'static str]> {
    match name {
        "bunx" | "npx" | "uvx" => Some(&[]),
        "pnpm" => Some(&["exec", "dlx"]),
        "npm" => Some(&["exec"]),
        "yarn" => Some(&["dlx", "exec"]),
        "uv" | "pipx" => Some(&["run"]),
        _ => None,
    }
}

const RUNNER_VALUES: &[&str] = &[
    "--with",
    "--python",
    "-p",
    "--project",
    "--directory",
    "--package",
    "--extra",
    "--group",
    "--env-file",
    "--index",
    "--from",
    "-c",
    "--call",
];

/// The command a wrapper runs: its arguments past its own options. `None` (TS `undefined`) when `name` is not a
/// wrapper; `Some(None)` (TS `null`) when this use runs nothing (`command -v`).
pub fn unwrap(name: &str, args: &[String]) -> Option<Option<Vec<String>>> {
    if let Some(first) = runner(name) {
        return runner_args(first, args).map(Some);
    }
    PLAIN_WRAPPERS
        .contains(&name)
        .then(|| plain_wrapper(name, args))
}

/// A runner's own arguments skipped: its first, when the table names one, then every option it takes a value for.
fn runner_args(first: &[&str], args: &[String]) -> Option<Vec<String>> {
    let mut i = 0;
    if !first.is_empty() {
        if !first.contains(&args.first().map_or("", String::as_str)) {
            return None;
        }
        i = 1;
    }
    while let Some(a) = args.get(i).filter(|a| a.starts_with('-')) {
        i += if RUNNER_VALUES.contains(&a.as_str()) {
            2
        } else {
            1
        };
    }
    Some(args.get(i..).unwrap_or_default().to_vec())
}

/// A plain wrapper's own arguments skipped; `env -S` and `flock -c` are rewritten into the command they run.
fn plain_wrapper(name: &str, args: &[String]) -> Option<Vec<String>> {
    if name == "command" && args.first().is_some_and(|a| a == "-v" || a == "-V") {
        return None;
    }
    let values = wrapper_values(name);
    let mut out = args.to_vec();
    let mut i = 0;
    while let Some(a) = out.get(i).cloned() {
        if a == "--" {
            i += 1;
            break;
        }
        if name == "env" && (a == "-S" || a.starts_with("--split-string")) {
            split_string(&mut out, i);
            continue;
        }
        if (name == "env" || name == "sudo") && assignment(&a).is_some() {
            i += 1;
            continue;
        }
        if !a.starts_with('-') || a == "-" {
            if name == "env" && a == "-" {
                i += 1;
                continue;
            }
            break;
        }
        i += if values.contains(&a.as_str()) { 2 } else { 1 };
    }
    if name == "timeout" {
        i += 1; // the duration
    }
    if name == "flock" && out.get(i + 1).is_some_and(|a| a == "-c") {
        let mut command = vec!["sh".to_owned(), "-c".to_owned()];
        command.extend(out.get(i + 2..).unwrap_or_default().iter().cloned());
        return Some(command);
    }
    if name == "flock" {
        i += 1; // the lock file
    }
    Some(out.get(i..).unwrap_or_default().to_vec())
}

/// `env -S TEXT` (`--split-string[=TEXT]`) at `at` in `args`: replaced by TEXT's words, as env splits it.
fn split_string(args: &mut Vec<String>, at: usize) {
    let a = args.get(at).cloned().unwrap_or_default();
    let (text, taken) = match a.split_once('=') {
        Some((_, text)) if a != "-S" => (text.to_owned(), 1),
        _ => (args.get(at + 1).cloned().unwrap_or_default(), 2),
    };
    let words = SPACES
        .split(&text)
        .filter(|w| !w.is_empty())
        .map(str::to_owned);
    let end = (at + taken).min(args.len());
    args.splice(at..end, words);
}

/// The command line `watch`, `su -c`, `script -c` or `ssh host …` runs.
pub(crate) fn as_text(name: &str, args: &[String]) -> Option<String> {
    if name == "su" || name == "script" {
        let c = args.iter().position(|a| a == "-c" || a == "--command")?;
        return args.get(c + 1).cloned();
    }
    if name == "watch" {
        // `-d`/`--differences` takes its value only glued (`--differences=permanent`), never the next word.
        let i = past_options(args, &["-n", "--interval", "-q", "--equexit"]);
        return Some(args.get(i..).unwrap_or_default().join(" "));
    }
    // ssh: options, the host, then the remote command.
    let i = past_options(
        args,
        &[
            "-p", "-i", "-l", "-o", "-F", "-J", "-L", "-R", "-D", "-E", "-b", "-c", "-e", "-m",
            "-O",
        ],
    );
    let remote = args.get(i + 1..).unwrap_or_default();
    (!remote.is_empty()).then(|| remote.join(" "))
}

/// The index past the leading options of `args`, an option in `values` taking the next word.
fn past_options(args: &[String], values: &[&str]) -> usize {
    let mut i = 0;
    while let Some(a) = args.get(i).filter(|a| a.starts_with('-')) {
        i += if values.contains(&a.as_str()) { 2 } else { 1 };
    }
    i
}

#[cfg(test)]
mod tests {
    use super::{
        IDENTITY, as_text, env_strips, forges_identity, kills_by_pattern, unwrap, xargs_placeholder,
    };

    fn v(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    // Expected values computed from the TS functions this module was ported from.
    #[test]
    fn unwraps_wrappers_and_runners() {
        // unwrap("env", ["FOO=1", "-u", "X", "git", "push"]) → ["git", "push"]
        assert_eq!(
            unwrap("env", &v(&["FOO=1", "-u", "X", "git", "push"])),
            Some(Some(v(&["git", "push"])))
        );
        // unwrap("timeout", ["-k", "5", "30", "bun", "test"]) → ["bun", "test"]
        assert_eq!(
            unwrap("timeout", &v(&["-k", "5", "30", "bun", "test"])),
            Some(Some(v(&["bun", "test"])))
        );
        // unwrap("command", ["-v", "git"]) → null; unwrap("ls", []) → undefined
        assert_eq!(unwrap("command", &v(&["-v", "git"])), Some(None));
        assert_eq!(unwrap("ls", &[]), None);
        // unwrap("env", ["-S", "git  push -f"]) → ["git", "push", "-f"]
        assert_eq!(
            unwrap("env", &v(&["-S", "git  push -f"])),
            Some(Some(v(&["git", "push", "-f"])))
        );
        // unwrap("env", ["--split-string=gh pr merge"]) → ["gh", "pr", "merge"]
        assert_eq!(
            unwrap("env", &v(&["--split-string=gh pr merge"])),
            Some(Some(v(&["gh", "pr", "merge"])))
        );
        // Deviation 6: TS looped forever on a bare `--split-string`; it takes the next word, as `-S` does.
        assert_eq!(
            unwrap("env", &v(&["--split-string", "gh pr merge"])),
            Some(Some(v(&["gh", "pr", "merge"])))
        );
        // unwrap("flock", ["-w", "3", "/tmp/l", "-c", "git push"]) → ["sh", "-c", "git push"]
        assert_eq!(
            unwrap("flock", &v(&["-w", "3", "/tmp/l", "-c", "git push"])),
            Some(Some(v(&["sh", "-c", "git push"])))
        );
        // unwrap("flock", ["/tmp/l", "git", "push"]) → ["git", "push"]
        assert_eq!(
            unwrap("flock", &v(&["/tmp/l", "git", "push"])),
            Some(Some(v(&["git", "push"])))
        );
        // unwrap("pnpm", ["exec", "--filter", "x"]) → ["x"] (`--filter` takes no value in RUNNER_VALUES)
        assert_eq!(
            unwrap("pnpm", &v(&["exec", "--filter", "x"])),
            Some(Some(v(&["x"])))
        );
        // unwrap("pnpm", ["install"]) → undefined; unwrap("uvx", ["--from", "p", "tool", "-x"]) → ["tool", "-x"]
        assert_eq!(unwrap("pnpm", &v(&["install"])), None);
        assert_eq!(
            unwrap("uvx", &v(&["--from", "p", "tool", "-x"])),
            Some(Some(v(&["tool", "-x"])))
        );
        // unwrap("env", ["-", "git"]) → ["git"]; unwrap("sudo", ["--", "rm"]) → ["rm"]
        assert_eq!(unwrap("env", &v(&["-", "git"])), Some(Some(v(&["git"]))));
        assert_eq!(unwrap("sudo", &v(&["--", "rm"])), Some(Some(v(&["rm"]))));
    }

    #[test]
    fn kills_by_pattern_as_ts_does() {
        // pkill node → true; pkill --help → false
        assert!(kills_by_pattern("pkill", &v(&["node"])));
        assert!(!kills_by_pattern("pkill", &v(&["--help"])));
        // killall with no arguments: `![].every(…)` → false
        assert!(!kills_by_pattern("killall", &[]));
        assert!(kills_by_pattern("fuser", &v(&["-vk", "3000/tcp"])));
        assert!(!kills_by_pattern("fuser", &v(&["-v", "3000/tcp"])));
        assert!(kills_by_pattern("kill", &v(&["-9", "-1"])));
        assert!(kills_by_pattern("kill", &v(&["\u{0}found\u{0}"])));
        assert!(!kills_by_pattern("kill", &v(&["-0", "\u{0}found\u{0}"])));
        assert!(!kills_by_pattern("kill", &v(&["-s", "0", "-1"])));
        assert!(kills_by_pattern("kill", &v(&["-s", "KILL", "--", "-1"])));
        assert!(!kills_by_pattern("kill", &v(&["123"])));
    }

    #[test]
    fn forges_and_strips_identity() {
        assert!(forges_identity("env", &v(&["OVERLORD_SESSION=Bob", "git"])));
        assert!(forges_identity("sudo", &v(&["OVERLORD_MAIN+=1", "x"])));
        assert!(!forges_identity(
            "nice",
            &v(&["OVERLORD_SESSION=Bob", "git"])
        ));
        assert!(!forges_identity("env", &v(&["FOO=1", "git"])));
        // envStrips(["-u", "OVERLORD_SESSION", "--unset=OVERLORD_KEY", "-u", "FOO", "claude"]) → ["OVERLORD_SESSION", "OVERLORD_KEY"]
        assert_eq!(
            env_strips(&v(&[
                "-u",
                "OVERLORD_SESSION",
                "--unset=OVERLORD_KEY",
                "-u",
                "FOO",
                "claude"
            ])),
            v(&["OVERLORD_SESSION", "OVERLORD_KEY"])
        );
        // envStrips(["-i", "claude"]) → all four; envStrips(["claude", "-u", "OVERLORD_SESSION"]) → []
        assert_eq!(
            env_strips(&v(&["-i", "claude"])),
            v(&[
                "OVERLORD_SESSION",
                "OVERLORD_PROFILE",
                "OVERLORD_MAIN",
                "OVERLORD_KEY"
            ])
        );
        assert_eq!(
            env_strips(&v(&["claude", "-u", "OVERLORD_SESSION"])),
            Vec::<String>::new()
        );
    }

    #[test]
    fn kills_by_a_long_option_and_spares_a_named_pid() {
        assert!(kills_by_pattern("fuser", &v(&["--kill", "3000/tcp"])));
        assert!(!kills_by_pattern("kill", &v(&["-1", "1234"])));
    }

    #[test]
    fn strips_every_identity_for_an_empty_environment() {
        let all: Vec<String> = IDENTITY.iter().map(|n| (*n).to_owned()).collect();
        assert_eq!(env_strips(&v(&["--ignore-environment", "claude"])), all);
        assert_eq!(env_strips(&v(&["-", "claude"])), all);
    }

    #[test]
    fn a_wrapper_runs_the_command_after_its_own_words() {
        assert_eq!(
            unwrap("command", &v(&["gh", "pr", "merge"])),
            Some(Some(v(&["gh", "pr", "merge"])))
        );
        assert_eq!(
            unwrap("sudo", &v(&["FOO=1", "gh", "pr", "merge"])),
            Some(Some(v(&["gh", "pr", "merge"])))
        );
    }

    #[test]
    fn reads_xargs_placeholder() {
        assert_eq!(
            xargs_placeholder(&v(&["-I", "X", "echo", "X"])),
            Some("X".to_owned())
        );
        assert_eq!(
            xargs_placeholder(&v(&["-n", "1", "-I{}", "echo"])),
            Some("{}".to_owned())
        );
        assert_eq!(
            xargs_placeholder(&v(&["-i", "echo"])),
            Some("{}".to_owned())
        );
        assert_eq!(
            xargs_placeholder(&v(&["--replace=@", "echo"])),
            Some("@".to_owned())
        );
        assert_eq!(xargs_placeholder(&v(&["-n", "1", "echo", "-I"])), None);
    }

    #[test]
    fn reads_the_text_a_command_runs() {
        assert_eq!(
            as_text("su", &v(&["-", "root", "-c", "gh pr merge 1"])),
            Some("gh pr merge 1".to_owned())
        );
        assert_eq!(as_text("su", &v(&["root"])), None);
        assert_eq!(
            as_text("watch", &v(&["-n", "5", "-d", "git", "status"])),
            // `-d` takes no word: `git` is the program watch runs.
            Some("git status".to_owned())
        );
        assert_eq!(
            as_text("ssh", &v(&["-p", "22", "-v", "host", "git", "push"])),
            Some("git push".to_owned())
        );
        assert_eq!(as_text("ssh", &v(&["-i", "k", "host"])), None);
    }
}
