//! Launchers that start a command outside the session, where its identity variables
//! do not reach.

use std::sync::LazyLock;

use regex::Regex;

use crate::guard::path::resolve;
use crate::guard::shell::Command;
use crate::redact::SPACE;

use super::context::{Ctx, SCHEME, SHORT_FLAGS, Stop, compile};
use super::expand::stdin_text;

/// `launchctl` subcommands that start a job: launchd runs it in its own environment, never the session's.
const LAUNCHCTL_STARTS: &[&str] = &[
    "submit",
    "bootstrap",
    "asuser",
    "start",
    "kickstart",
    "load",
];
static TERMINAL_APP: LazyLock<Regex> =
    LazyLock::new(|| compile("(?i)terminal|iterm|warp|ghostty|alacritty|kitty|wezterm"));
static SCRIPT_FILE: LazyLock<Regex> = LazyLock::new(|| compile(r"\.(?:command|sh|tool|bash|zsh)$"));
static OSA_SHELL: LazyLock<Regex> = LazyLock::new(|| {
    let s = format!("[{SPACE}]");
    compile(&format!(
        r#"(?i)do{s}+shell{s}+script|doShellScript|(?-u:\b)tell{s}+application{s}+(?:id{s}+)?["'][^"']*(?:terminal|iterm)[^"']*["']|Application\({s}*["'][^"']*(?:terminal|iterm)"#
    ))
});
/// `at` options that list, show or remove jobs: they start none.
const AT_QUERIES: &[&str] = &["-l", "-r", "-d", "-c", "-V"];
const TMUX_VALUES: &[&str] = &["-L", "-S", "-f", "-T"];
/// tmux commands that run a command in the server's environment, each by its name and its alias.
const TMUX_LAUNCHES: &[&str] = &[
    "new",
    "new-session",
    "neww",
    "new-window",
    "splitw",
    "split-window",
    "send",
    "send-keys",
    "run",
    "run-shell",
    "respawnp",
    "respawn-pane",
    "respawnw",
    "respawn-window",
];

/// A launcher that runs a command where the session's environment does not reach: launchd (`launchctl`), Launch
/// Services (`open` of a script or a terminal), `AppleScript`'s shell or a terminal it drives, `at`/`batch`, cron, a
/// detached `screen`, a tmux server. Without `OVERLORD_SESSION` overlord takes that command for the user's own, so a session's
/// session starts none, whatever it runs. An `AppleScript` file this checker cannot read counts as one.
pub(crate) fn launches_unseen(
    name: &str,
    args: &[String],
    cmd: &Command,
    ctx: &Ctx<'_>,
) -> Result<bool, Stop> {
    Ok(match name {
        "launchctl" => LAUNCHCTL_STARTS.contains(
            &args
                .iter()
                .find(|a| !a.starts_with('-'))
                .map_or("", String::as_str),
        ),
        "open" => open_launches(args),
        "osascript" => osascript_launches(args, cmd, ctx)?,
        "at" => !args.iter().any(|a| AT_QUERIES.contains(&a.as_str())),
        "batch" => true,
        "crontab" => !args.iter().any(|a| a == "-l" || a == "-r"),
        "screen" => {
            let flags: String = args
                .iter()
                .filter(|a| SHORT_FLAGS.is_match(a))
                .map(String::as_str)
                .collect();
            flags.contains(['d', 'D']) && flags.contains('m')
        }
        "tmux" => tmux_launches(args),
        _ => false,
    })
}

/// The word before `args[i]`.
fn before(args: &[String], i: usize) -> Option<&str> {
    i.checked_sub(1)
        .and_then(|p| args.get(p))
        .map(String::as_str)
}

/// `open` of a terminal app (`-a`, `-b`, a `.app`) or of a script file; a URL is neither.
fn open_launches(args: &[String]) -> bool {
    args.iter().enumerate().any(|(i, a)| {
        ((before(args, i) == Some("-a")
            || before(args, i) == Some("-b")
            || a.strip_suffix(".app").is_some())
            && TERMINAL_APP.is_match(a))
            || (!(a.starts_with('-') || SCHEME.is_match(a)) && SCRIPT_FILE.is_match(a))
    })
}

/// `osascript` whose script runs a shell or drives a terminal: its `-e` lines, else its file (past `-l`'s language), else
/// its stdin. A file this checker cannot read counts as one.
fn osascript_launches(args: &[String], cmd: &Command, ctx: &Ctx<'_>) -> Result<bool, Stop> {
    let inline: Vec<&str> = args
        .iter()
        .enumerate()
        .filter(|(i, _)| before(args, *i) == Some("-e"))
        .map(|(_, a)| a.as_str())
        .collect();
    let text = if inline.is_empty() {
        let file = args.iter().enumerate().find(|(i, a)| {
            !a.starts_with('-') && before(args, *i) != Some("-e") && before(args, *i) != Some("-l")
        });
        match file {
            None => stdin_text(cmd, ctx)?.unwrap_or_default(),
            Some((_, file)) => ctx
                .probe
                .read_file(&resolve(&ctx.cwd, file))?
                .unwrap_or_else(|| "do shell script".to_owned()),
        }
    } else {
        inline.join("\n")
    };
    Ok(OSA_SHELL.is_match(&text))
}

/// `tmux` with `-c` (a shell command), or a subcommand past its options that starts a server or a window.
fn tmux_launches(args: &[String]) -> bool {
    let mut i = 0;
    while let Some(a) = args.get(i).filter(|a| a.starts_with('-')) {
        if a == "-c" {
            return true;
        }
        i += if TMUX_VALUES.contains(&a.as_str()) {
            2
        } else {
            1
        };
    }
    TMUX_LAUNCHES.contains(&args.get(i).map_or("", String::as_str))
}
