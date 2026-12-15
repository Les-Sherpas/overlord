//! What the programs a command line names do with their arguments: interpreters,
//! wrappers, runners, kills.
//!
//! `env --split-string` without `=` takes the next word as its text, as `-S` does (env's own syntax).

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

/// Programs that only print or look at their arguments: a guarded program's name among them is text.
const TEXT_ONLY: &[&str] = &[
    "echo",
    "printf",
    "grep",
    "egrep",
    "fgrep",
    "rg",
    "ag",
    "ack",
    "man",
    "info",
    "which",
    "whereis",
    "type",
    "apropos",
    "whatis",
    "apt",
    "apt-get",
    "apt-cache",
    "aptitude",
    "brew",
    "dpkg",
    "yum",
    "dnf",
    "pacman",
    "apk",
    "snap",
    "zypper",
    "pip",
    "pip3",
    "cargo",
    "go",
    "npm",
    "gem",
    "tldr",
    "help",
    "test",
    "[",
    "true",
    "false",
    "sleep",
];

/// Whether `name` only prints or looks at its arguments ([`TEXT_ONLY`]).
pub(crate) fn is_text_only(name: &str) -> bool {
    TEXT_ONLY.contains(&name)
}

/// The words of `args` a write-capable program writes, deleted or links to: its destinations, as `name` reads them.
/// Empty for a program that writes nothing a command line names.
pub(crate) fn written_operands(name: &str, args: &[String]) -> Vec<String> {
    let operands = |values: &[&str]| crate::guard::argv::positionals(args, values);
    match name {
        "tee" | "sponge" => operands(&[]),
        "cp" | "install" | "rsync" | "ln" => copy_destinations(name, args),
        "mv" => {
            let mut out = every_option_value(args, &["-t"], &["--target-directory"]);
            out.extend(crate::guard::argv::positionals(
                args,
                &["-t", "--target-directory", "-S", "--suffix"],
            ));
            out
        }
        "dd" => args
            .iter()
            .filter_map(|a| a.strip_prefix("of="))
            .map(str::to_owned)
            .collect(),
        "sed" | "perl" => in_place_operands(name, args),
        "truncate" => operands(&["-s", "--size", "-r", "--reference"]),
        "touch" => operands(&["-t", "-d", "--date", "-r", "--reference", "--time"]),
        "chmod" => {
            let mut ops = operands(&["--reference"]);
            if !ops.is_empty() && !args.iter().any(|a| a.starts_with("--reference")) {
                ops.remove(0);
            }
            ops
        }
        "curl" => {
            let mut out = cluster_values(args, "AbcCdDeEFHKmoPQrtTuUwxXyYz", "oDc");
            out.extend(every_option_value(
                args,
                &[],
                &[
                    "--output",
                    "--output-dir",
                    "--dump-header",
                    "--cookie-jar",
                    "--trace",
                    "--trace-ascii",
                    "--libcurl",
                ],
            ));
            out
        }
        "wget" => {
            let mut out = cluster_values(args, "OPoaetTwiBUQlARDIXn", "OPoa");
            out.extend(every_option_value(
                args,
                &[],
                &[
                    "--output-document",
                    "--directory-prefix",
                    "--output-file",
                    "--append-output",
                ],
            ));
            out.retain(|v| v != "-");
            out
        }
        _ => Vec::new(),
    }
}

/// The value after each `short` or `long` option of `args`, and the value of each `long=value`, in order.
fn every_option_value(args: &[String], short: &[&str], long: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for (at, a) in args.iter().enumerate() {
        if short.contains(&a.as_str()) || long.contains(&a.as_str()) {
            found.extend(args.get(at + 1).cloned());
        } else if let Some(v) = long.iter().find_map(|l| a.strip_prefix(&format!("{l}="))) {
            found.push(v.to_owned());
        }
    }
    found
}

/// The value-taking options of `rsync` a copy's destination is read past.
const RSYNC_VALUES: &[&str] = &[
    "-e",
    "--rsh",
    "--exclude",
    "--include",
    "--exclude-from",
    "--include-from",
    "-f",
    "--filter",
    "--port",
    "--bwlimit",
    "--timeout",
    "--rsync-path",
    "--chmod",
    "--chown",
    "-T",
    "--temp-dir",
    "--backup-dir",
    "--suffix",
    "--files-from",
    "-M",
];

/// The value-taking options of `install` a copy's destination is read past.
const INSTALL_VALUES: &[&str] = &[
    "-m",
    "--mode",
    "-o",
    "--owner",
    "-g",
    "--group",
    "-S",
    "--suffix",
    "--strip-program",
];

/// The value-taking options of `cp` and `ln` a copy's destination is read past.
const COPY_VALUES: &[&str] = &["-S", "--suffix", "--backup"];

/// Where `cp`, `install`, `rsync` or `ln` (`name`) writes: its `-t`/`--target-directory`, and its last operand.
fn copy_destinations(name: &str, args: &[String]) -> Vec<String> {
    let values = match name {
        "rsync" => RSYNC_VALUES,
        "install" => INSTALL_VALUES,
        _ => COPY_VALUES,
    };
    let mut out = every_option_value(args, &["-t"], &["--target-directory"]);
    if let Some(last) =
        crate::guard::argv::positionals(args, &[&["-t", "--target-directory"][..], values].concat())
            .pop()
    {
        out.push(last);
    }
    out
}

/// The values the short options `wanted` take in `args`, reading a cluster as the program does: its first option in
/// `taking` ends it, the rest of the cluster (or, at its end, the next word) being that option's value.
fn cluster_values(args: &[String], taking: &str, wanted: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(a) = args.get(i) {
        i += 1;
        let Some(cluster) = a
            .strip_prefix('-')
            .filter(|c| !c.is_empty() && !c.starts_with('-'))
        else {
            continue;
        };
        for (at, flag) in cluster.char_indices() {
            if !taking.contains(flag) {
                continue;
            }
            let rest = cluster.get(at + flag.len_utf8()..).unwrap_or_default();
            let value = if rest.is_empty() {
                i += 1;
                args.get(i - 1).cloned()
            } else {
                Some(rest.to_owned())
            };
            if wanted.contains(flag) {
                out.extend(value);
            }
            break;
        }
    }
    out
}

/// The files `sed -i`, `perl -i` (clusters and `--in-place` too) edit; empty when the call edits nothing in place.
fn in_place_operands(name: &str, args: &[String]) -> Vec<String> {
    let in_place = args.iter().any(|a| {
        a.starts_with("--in-place")
            || (a.starts_with('-')
                && !a.starts_with("--")
                && a.chars()
                    .skip(1)
                    .take_while(char::is_ascii_alphabetic)
                    .any(|c| c == 'i')
                && !a.starts_with("-e"))
    });
    if !in_place {
        return Vec::new();
    }
    let mut script_given = false;
    let mut files = Vec::new();
    let mut i = 0;
    while let Some(a) = args.get(i) {
        i += 1;
        if a == "--" {
            files.extend(args.get(i..).unwrap_or_default().iter().cloned());
            break;
        }
        if a.starts_with("--expression") || a.starts_with("--file") {
            script_given = true;
            if !a.contains('=') {
                i += 1;
            }
        } else if let Some(cluster) = a
            .strip_prefix('-')
            .filter(|c| !c.starts_with('-') && !c.is_empty())
        {
            let takes = if name == "sed" {
                ['e', 'f']
            } else {
                ['e', 'E']
            };
            if let Some(at) = cluster.find(takes) {
                script_given = true;
                if at + 1 == cluster.len() {
                    i += 1;
                }
            }
        } else if !a.starts_with('-') {
            files.push(a.clone());
        }
    }
    if !script_given && !files.is_empty() {
        files.remove(0);
    }
    files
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
        "uv" | "pipx" | "poetry" | "pipenv" => Some(&["run"]),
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

/// What a command name does as a wrapper ([`unwrap`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wrapped {
    /// `name` runs no other command of its own: read it as a program.
    NotAWrapper,
    /// A wrapper whose use here runs nothing (`command -v`).
    RunsNothing,
    /// A wrapper whose use runs this command.
    Runs(Vec<String>),
}

impl Wrapped {
    /// The command a wrapper runs, `None` when it runs nothing or `name` is no wrapper.
    pub fn command(self) -> Option<Vec<String>> {
        match self {
            Wrapped::Runs(words) => Some(words),
            Wrapped::NotAWrapper | Wrapped::RunsNothing => None,
        }
    }

    fn of(command: Option<Vec<String>>) -> Wrapped {
        command.map_or(Wrapped::RunsNothing, Wrapped::Runs)
    }
}

/// The command a wrapper runs: its arguments past its own options.
pub fn unwrap(name: &str, args: &[String]) -> Wrapped {
    if let Some(first) = runner(name) {
        return runner_args(first, args).map_or(Wrapped::NotAWrapper, Wrapped::Runs);
    }
    match option_wrapper(name, args) {
        Wrapped::NotAWrapper => {}
        wrapped => return wrapped,
    }
    if PLAIN_WRAPPERS.contains(&name) {
        return Wrapped::of(plain_wrapper(name, args));
    }
    Wrapped::NotAWrapper
}

/// The command each `-exec`, `-execdir`, `-ok` or `-okdir` in `find`'s `args` runs: the words after it up to the next
/// `;` or `+`, else to the end. Each such word starts one, one inside an earlier command included.
pub(crate) fn find_exec_bodies(args: &[String]) -> impl Iterator<Item = &[String]> {
    args.iter()
        .enumerate()
        .filter(|(_, a)| matches!(a.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir"))
        .map(|(at, _)| {
            let body = args.get(at + 1..).unwrap_or_default();
            let end = body
                .iter()
                .position(|a| a == ";" || a == "+")
                .unwrap_or(body.len());
            body.get(..end).unwrap_or_default()
        })
}

/// Whether `name` is a program that runs another one named in its arguments, one [`unwrap`] reads.
pub(crate) fn is_wrapper(name: &str) -> bool {
    PLAIN_WRAPPERS.contains(&name)
        || runner(name).is_some()
        || options_then_command(name).is_some()
        || SHAPED_WRAPPERS.contains(&name)
}

/// The wrappers that run the command after their own options and nothing else: each name with the options it takes a
/// value for and how many operands of its own (a CPU list, a root, a time) come before the command.
const OPTIONS_THEN_COMMAND: &[(&str, &[&str], usize)] = &[
    ("systemd-run", SYSTEMD_RUN_VALUES, 0),
    ("unshare", UNSHARE_VALUES, 0),
    ("chroot", &["--userspec", "--groups"], 1),
    ("nsenter", NSENTER_VALUES, 0),
    ("strace", STRACE_VALUES, 0),
    ("ltrace", STRACE_VALUES, 0),
    ("setpriv", SETPRIV_VALUES, 0),
    ("prlimit", &["-p", "--pid"], 0),
    ("numactl", NUMACTL_VALUES, 0),
    ("cgexec", &["-g"], 0),
    ("firejail", &[], 0),
    ("catchsegv", &[], 0),
    ("valgrind", &[], 0),
    ("faketime", &[], 1),
    ("torsocks", TORSOCKS_VALUES, 0),
    ("proxychains", &["-f"], 0),
    ("proxychains4", &["-f"], 0),
    ("rlwrap", RLWRAP_VALUES, 0),
    ("dbus-run-session", &["--config-file", "--dbus-daemon"], 0),
    ("xvfb-run", XVFB_VALUES, 0),
];

/// `name`'s entry of [`OPTIONS_THEN_COMMAND`]: its value-taking options and its operands before the command.
fn options_then_command(name: &str) -> Option<(&'static [&'static str], usize)> {
    OPTIONS_THEN_COMMAND
        .iter()
        .find(|(wrapper, _, _)| *wrapper == name)
        .map(|(_, values, operands)| (*values, *operands))
}

/// The wrappers whose arguments have a shape of their own, each read by [`option_wrapper`]: a mode that runs
/// nothing (`taskset -p`, `direnv allow`), a command given as one text (`runuser -c`, `sg`, `nix-shell --run`), a
/// subcommand before it (`mise exec`), or an end marker (`parallel :::`, `watchexec --`).
const SHAPED_WRAPPERS: &[&str] = &[
    "busybox",
    "taskset",
    "parallel",
    "runuser",
    "chrt",
    "sg",
    "watchexec",
    "direnv",
    "mise",
    "asdf",
    "nix-shell",
];

const TORSOCKS_VALUES: &[&str] = &[
    "-a",
    "--address",
    "-P",
    "--port",
    "-u",
    "--user",
    "-p",
    "--pass",
];

const RUNUSER_VALUES: &[&str] = &[
    "-u",
    "--user",
    "-g",
    "--group",
    "-G",
    "--supp-group",
    "-s",
    "--shell",
    "-w",
];

const CHRT_VALUES: &[&str] = &[
    "-T",
    "-P",
    "-D",
    "--sched-runtime",
    "--sched-period",
    "--sched-deadline",
];

const PARALLEL_VALUES: &[&str] = &[
    "-j",
    "-n",
    "-N",
    "-S",
    "-a",
    "-L",
    "-l",
    "-P",
    "-C",
    "-I",
    "--jobs",
    "--max-args",
    "--max-replace-args",
    "--sshlogin",
    "--arg-file",
    "--colsep",
    "--delay",
    "--timeout",
    "--retries",
    "--results",
    "--joblog",
    "--header",
    "--max-lines",
    "--load",
    "--memfree",
    "--workdir",
    "--wd",
    "--sshloginfile",
    "--slf",
    "--eta-sleep",
    "--tmpdir",
    "--tag-string",
    "--tagstring",
    "--shebang-wrap",
    "--plus-pattern",
    "--plus-replace",
    "-d",
    "--delimiter",
    "--rpl",
    "--cat-sep",
    "--link-sep",
    "--results-format",
    "--bg-delay",
];
const SYSTEMD_RUN_VALUES: &[&str] = &[
    "-p",
    "--property",
    "-u",
    "--unit",
    "--description",
    "--slice",
    "-E",
    "--setenv",
    "-H",
    "--host",
    "-M",
    "--machine",
    "--uid",
    "--gid",
    "--nice",
    "--working-directory",
    "--service-type",
    "--on-active",
    "--on-boot",
    "--on-startup",
    "--on-unit-active",
    "--on-unit-inactive",
    "--on-calendar",
    "--on-clock-change",
    "--on-timezone-change",
    "--timer-property",
    "--path-property",
    "--socket-property",
    "--job-mode",
    "--exec-context",
    "--same-dir-x",
];
const UNSHARE_VALUES: &[&str] = &[
    "-S",
    "-G",
    "--setuid",
    "--setgid",
    "--propagation",
    "--root",
    "-R",
    "--wd",
    "-w",
    "--map-user",
    "--map-group",
    "--map-users",
    "--map-groups",
    "--setgroups",
    "--monotonic",
    "--boottime",
];
const NSENTER_VALUES: &[&str] = &["-t", "--target", "-S", "--setuid", "-G", "--setgid", "--wd"];
const STRACE_VALUES: &[&str] = &[
    "-a",
    "-b",
    "-e",
    "-E",
    "-I",
    "-o",
    "-O",
    "-p",
    "-P",
    "-s",
    "-S",
    "-u",
    "-U",
    "-X",
    "-w",
    "--output",
    "--trace",
    "--attach",
    "--string-limit",
    "--env",
    "--signal",
    "--inject",
    "--fault",
    "--status",
    "--summary-sort-by",
    "--user",
    "--debug",
    // ltrace
    "-A",
    "-D",
    "-F",
    "-l",
    "-n",
    "-x",
];
const SETPRIV_VALUES: &[&str] = &[
    "--reuid",
    "--regid",
    "--groups",
    "--inh-caps",
    "--bounding-set",
    "--ambient-caps",
    "--securebits",
    "--pdeathsig",
    "--selinux-label",
    "--apparmor-profile",
    "--landlock-access",
    "--landlock-rule",
    "--rgid",
    "--ruid",
];
const NUMACTL_VALUES: &[&str] = &[
    "-N",
    "--cpunodebind",
    "--cpubind",
    "-m",
    "--membind",
    "-C",
    "--physcpubind",
    "-i",
    "--interleave",
    "-p",
    "--preferred",
    "-w",
    "--weighted-interleave",
    "--preferred-many",
];
const RLWRAP_VALUES: &[&str] = &[
    "-b", "-C", "-D", "-e", "-f", "-g", "-H", "-l", "-M", "-q", "-s", "-S", "-t", "-w", "-z",
];
const XVFB_VALUES: &[&str] = &[
    "-e",
    "-f",
    "-n",
    "-p",
    "-s",
    "-w",
    "--error-file",
    "--auth-file",
    "--server-num",
    "--xauth-protocol",
    "--server-args",
    "--wait",
];
const WATCHEXEC_VALUES: &[&str] = &[
    "-w",
    "--watch",
    "-W",
    "--watch-non-recursive",
    "-e",
    "--exts",
    "-f",
    "--filter",
    "-i",
    "--ignore",
    "--ignore-file",
    "-d",
    "--debounce",
    "--poll",
    "-s",
    "--signal",
    "--stop-signal",
    "--stop-timeout",
    "--shell",
    "-E",
    "--env",
    "--workdir",
    "-o",
    "--on-busy-update",
    "--wrap-process",
    "--project-origin",
    "--delay-run",
    "--socket",
    "--filter-file",
    "--fs-events",
    "--emit-events-to",
    "--filter-prog",
    "-F",
];
const MISE_VALUES: &[&str] = &["-C", "--cd", "-j", "--jobs", "-E", "--env"];

/// `args` past `name`'s leading options (those in `values` taking the next word) and then `operands` words.
fn after_options(args: &[String], values: &[&str], operands: usize) -> Vec<String> {
    let i = past_options(args, values) + operands;
    args.get(i..).unwrap_or_default().to_vec()
}

/// `sh -c TEXT`: how a wrapper that takes a command line (`runuser -c`, `sg -c`, `nix-shell --run`) is read.
fn shell_text(text: &str) -> Vec<String> {
    vec!["sh".to_owned(), "-c".to_owned(), text.to_owned()]
}

/// The value of `--long TEXT`/`--long=TEXT`, or of a short option, among `args`, read forward as getopt reads it (where
/// [`crate::guard::argv::option_value`] finds the last spelling of one long name): its last occurrence, the one `su`,
/// `runuser` and `nix-shell` run (`-c true -c X` runs `X`). A value word is the option's, never read as a name.
/// A short option is read as getopt does, glued to its value (`-cTEXT`) or ending a cluster (`-qc TEXT`); a letter
/// before it that takes a value of its own makes this read text the wrapper does not run, which refuses more, never
/// less.
fn getopt_value(args: &[String], names: &[&str]) -> Option<String> {
    let shorts: Vec<char> = names
        .iter()
        .filter(|n| !n.starts_with("--"))
        .filter_map(|n| n.strip_prefix('-')?.chars().next())
        .collect();
    let mut value = None;
    let mut at = 0;
    while let Some(a) = args.get(at) {
        if names.contains(&a.as_str()) {
            value = args.get(at + 1).cloned();
            at += 2;
            continue;
        }
        if let Some(v) = names
            .iter()
            .filter(|n| n.starts_with("--"))
            .find_map(|n| a.strip_prefix(&format!("{n}=")))
        {
            value = Some(v.to_owned());
        } else if let Some(cluster) = a.strip_prefix('-').filter(|c| !c.starts_with('-')) {
            let short = cluster
                .char_indices()
                .take_while(|(_, c)| c.is_ascii_alphabetic())
                .find(|(_, c)| shorts.contains(c));
            if let Some((i, c)) = short {
                let glued = cluster.get(i + c.len_utf8()..).unwrap_or_default();
                if glued.is_empty() {
                    value = args.get(at + 1).cloned();
                    at += 2;
                    continue;
                }
                value = Some(glued.to_owned());
            }
        }
        at += 1;
    }
    value
}

/// The command the wrappers of [`OPTIONS_THEN_COMMAND`] and [`SHAPED_WRAPPERS`] run; `NotAWrapper` when `name` is
/// neither, `RunsNothing` when this use runs nothing (`taskset -p`, `direnv allow`).
fn option_wrapper(name: &str, args: &[String]) -> Wrapped {
    let has = |flags: &[&str]| args.iter().any(|a| flags.contains(&a.as_str()));
    let command = |words: Vec<String>| Wrapped::Runs(words);
    if let Some((values, operands)) = options_then_command(name) {
        return command(after_options(args, values, operands));
    }
    match name {
        "busybox" => {
            if args.first().is_none_or(|a| a.starts_with('-')) {
                return Wrapped::RunsNothing;
            }
            command(args.to_vec())
        }
        "taskset" => {
            let pid = args.iter().any(|a| {
                a == "--pid" || (a.starts_with('-') && !a.starts_with("--") && a.contains('p'))
            });
            if pid {
                return Wrapped::RunsNothing;
            }
            command(after_options(args, &[], 1))
        }
        "parallel" => {
            let mut words = after_options(args, PARALLEL_VALUES, 0);
            if let Some(at) = words.iter().position(|w| w.starts_with(":::")) {
                words.truncate(at);
            }
            command(words)
        }
        "runuser" => {
            if let Some(text) = getopt_value(args, &["-c", "--command"]) {
                return command(shell_text(&text));
            }
            if has(&["-u", "--user"]) {
                return command(after_options(args, RUNUSER_VALUES, 0));
            }
            Wrapped::RunsNothing
        }
        "chrt" => {
            if has(&["-p", "--pid"]) {
                return Wrapped::RunsNothing;
            }
            command(after_options(args, CHRT_VALUES, 1))
        }
        "sg" => {
            let rest = after_options(args, &[], 1);
            let rest: Vec<String> = match rest.split_first() {
                Some((c, text)) if c == "-c" => text.to_vec(),
                _ => rest,
            };
            if rest.is_empty() {
                return Wrapped::RunsNothing;
            }
            command(shell_text(&rest.join(" ")))
        }
        "watchexec" => match args.iter().position(|a| a == "--") {
            Some(at) => command(args.get(at + 1..).unwrap_or_default().to_vec()),
            None => command(after_options(args, WATCHEXEC_VALUES, 0)),
        },
        "direnv" => match args.first().map(String::as_str) {
            Some("exec") => command(args.get(2..).unwrap_or_default().to_vec()),
            _ => Wrapped::RunsNothing,
        },
        "mise" => tool_manager_exec(
            matches!(args.first().map(String::as_str), Some("exec" | "x")),
            args,
        ),
        "asdf" => tool_manager_exec(args.first().is_some_and(|a| a == "exec"), args),
        "nix-shell" => match getopt_value(args, &["--run", "--command"]) {
            Some(text) => command(shell_text(&text)),
            None => Wrapped::RunsNothing,
        },
        _ => Wrapped::NotAWrapper,
    }
}

/// What `mise exec` and `asdf exec` run (`exec`: `args` start with that subcommand, else they run nothing): the words
/// after `--`, else a `-c` text, else the words past their options and their `tool@version` operands.
fn tool_manager_exec(exec: bool, args: &[String]) -> Wrapped {
    if !exec {
        return Wrapped::RunsNothing;
    }
    let rest = args.get(1..).unwrap_or_default();
    if let Some(at) = rest.iter().position(|a| a == "--") {
        return Wrapped::Runs(rest.get(at + 1..).unwrap_or_default().to_vec());
    }
    if let Some(text) = getopt_value(rest, &["-c", "--command"]) {
        return Wrapped::Runs(shell_text(&text));
    }
    let mut words = after_options(rest, MISE_VALUES, 0);
    while words.first().is_some_and(|w| w.contains('@')) {
        words.remove(0);
    }
    Wrapped::Runs(words)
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
    if name == "su" {
        return getopt_value(args, &["-c", "--command", "--session-command"]);
    }
    if name == "script" {
        return getopt_value(args, &["-c", "--command"]);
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
        IDENTITY, OPTIONS_THEN_COMMAND, SHAPED_WRAPPERS, Wrapped, as_text, env_strips,
        forges_identity, is_wrapper, kills_by_pattern, unwrap, xargs_placeholder,
    };

    fn v(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn every_listed_option_wrapper_is_read_as_one() {
        let names = OPTIONS_THEN_COMMAND
            .iter()
            .map(|(name, _, _)| *name)
            .chain(SHAPED_WRAPPERS.iter().copied());
        for name in names {
            assert!(is_wrapper(name), "{name}");
            assert_ne!(
                unwrap(name, &v(&["exec", "-c", "x", "true"])),
                Wrapped::NotAWrapper,
                "{name} is listed but not read"
            );
        }
    }

    // Expected values computed from the TS functions this module was ported from.
    #[test]
    fn unwraps_wrappers_and_runners() {
        // unwrap("env", ["FOO=1", "-u", "X", "git", "push"]) → ["git", "push"]
        assert_eq!(
            unwrap("env", &v(&["FOO=1", "-u", "X", "git", "push"])),
            Wrapped::Runs(v(&["git", "push"]))
        );
        // unwrap("timeout", ["-k", "5", "30", "bun", "test"]) → ["bun", "test"]
        assert_eq!(
            unwrap("timeout", &v(&["-k", "5", "30", "bun", "test"])),
            Wrapped::Runs(v(&["bun", "test"]))
        );
        // unwrap("command", ["-v", "git"]) → null; unwrap("ls", []) → undefined
        assert_eq!(unwrap("command", &v(&["-v", "git"])), Wrapped::RunsNothing);
        assert_eq!(unwrap("ls", &[]), Wrapped::NotAWrapper);
        // unwrap("env", ["-S", "git  push -f"]) → ["git", "push", "-f"]
        assert_eq!(
            unwrap("env", &v(&["-S", "git  push -f"])),
            Wrapped::Runs(v(&["git", "push", "-f"]))
        );
        // unwrap("env", ["--split-string=gh pr merge"]) → ["gh", "pr", "merge"]
        assert_eq!(
            unwrap("env", &v(&["--split-string=gh pr merge"])),
            Wrapped::Runs(v(&["gh", "pr", "merge"]))
        );
        // Deviation 6: TS looped forever on a bare `--split-string`; it takes the next word, as `-S` does.
        assert_eq!(
            unwrap("env", &v(&["--split-string", "gh pr merge"])),
            Wrapped::Runs(v(&["gh", "pr", "merge"]))
        );
        // unwrap("flock", ["-w", "3", "/tmp/l", "-c", "git push"]) → ["sh", "-c", "git push"]
        assert_eq!(
            unwrap("flock", &v(&["-w", "3", "/tmp/l", "-c", "git push"])),
            Wrapped::Runs(v(&["sh", "-c", "git push"]))
        );
        // unwrap("flock", ["/tmp/l", "git", "push"]) → ["git", "push"]
        assert_eq!(
            unwrap("flock", &v(&["/tmp/l", "git", "push"])),
            Wrapped::Runs(v(&["git", "push"]))
        );
        // unwrap("pnpm", ["exec", "--filter", "x"]) → ["x"] (`--filter` takes no value in RUNNER_VALUES)
        assert_eq!(
            unwrap("pnpm", &v(&["exec", "--filter", "x"])),
            Wrapped::Runs(v(&["x"]))
        );
        // unwrap("pnpm", ["install"]) → undefined; unwrap("uvx", ["--from", "p", "tool", "-x"]) → ["tool", "-x"]
        assert_eq!(unwrap("pnpm", &v(&["install"])), Wrapped::NotAWrapper);
        assert_eq!(
            unwrap("uvx", &v(&["--from", "p", "tool", "-x"])),
            Wrapped::Runs(v(&["tool", "-x"]))
        );
        // unwrap("env", ["-", "git"]) → ["git"]; unwrap("sudo", ["--", "rm"]) → ["rm"]
        assert_eq!(unwrap("env", &v(&["-", "git"])), Wrapped::Runs(v(&["git"])));
        assert_eq!(unwrap("sudo", &v(&["--", "rm"])), Wrapped::Runs(v(&["rm"])));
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
            Wrapped::Runs(v(&["gh", "pr", "merge"]))
        );
        assert_eq!(
            unwrap("sudo", &v(&["FOO=1", "gh", "pr", "merge"])),
            Wrapped::Runs(v(&["gh", "pr", "merge"]))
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
