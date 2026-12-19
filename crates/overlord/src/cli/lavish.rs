//! `overlord lavish design | playbook | export | libraries | --help`: lavish's own helper commands, with Overlord's design
//! block in front of its guidance. Publishing and ending an HTML artifact are `artifact_publish` and `artifact_end`.
//! A plain command (`client::main` runs it before the verb registry looks at argv), not a verb of the tree: it is no MCP
//! tool, and the guard, which refuses in the shell the verbs a session has as tools, does not know it.

use std::io::Write;
use std::time::Duration;

use overlord_core::exec::{Call, Exec, RealExec};
use overlord_core::{Env, Error};

use crate::lavish::tools::Tools;
use crate::lavish::wrapper::{COMMANDS, HELP_PREAMBLE, Refusal, with_block};

const USAGE: &str = "usage: overlord lavish design | playbook [id] | export <html-file> [--out <path>] | libraries [--search <text>]\n       overlord lavish --help";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Invocation {
    /// `design`, `playbook [id]`: Overlord's design block, then lavish's guidance.
    Guidance { args: Vec<String> },
    /// `export …`, `libraries …`: lavish's own output, unchanged.
    Pass { args: Vec<String> },
    /// `--help`, `<command> --help`.
    Help { command: Option<String> },
    /// What Overlord replaces.
    Refused(Refusal),
}

/// The words after `lavish`.
pub fn parse(args: &[String]) -> Result<Invocation, String> {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        let command = args
            .iter()
            .find(|a| COMMANDS.contains(&a.as_str()))
            .cloned();
        return Ok(Invocation::Help { command });
    }
    match args.first().map(String::as_str) {
        Some("design" | "playbook") => {
            return Ok(Invocation::Guidance {
                args: args.to_vec(),
            });
        }
        Some("export" | "libraries") => {
            return Ok(Invocation::Pass {
                args: args.to_vec(),
            });
        }
        Some("poll" | "reply") => return Ok(Invocation::Refused(Refusal::Feedback)),
        Some("share") => return Ok(Invocation::Refused(Refusal::Share)),
        Some("stop" | "setup" | "server") => return Ok(Invocation::Refused(Refusal::Server)),
        Some(_) => return Ok(Invocation::Refused(Refusal::Publish)),
        None => {}
    }
    Err("no command".to_owned())
}

/// What a command printed and the code it exits with.
struct Done {
    out: String,
    err: String,
    code: i32,
}

/// lavish's own command (`node cli.mjs <args>`), its stdout, stderr and code as they came. `keep_state` says whether
/// lavish's state dir is Overlord's (`<state>/lavish`, where `libraries` keeps its folder) or a throwaway one: nothing
/// else of these commands is state, and the client never opens the server's. The call adds `Tools::env()` and nothing
/// else; `run`'s `RealExec` has an empty base, so that is the child's whole environment.
fn lavish(
    env: &Env,
    exec: &dyn Exec,
    args: &[String],
    keep_state: bool,
) -> Result<overlord_core::exec::Ran, Error> {
    let scratch = if keep_state {
        None
    } else {
        Some(
            tempfile::tempdir()
                .map_err(|e| Error::internal(format!("a scratch state dir: {e}")))?,
        )
    };
    let tools = match &scratch {
        Some(dir) => Tools::of_in(env, exec, dir.path().to_path_buf())?,
        None => Tools::of(env, exec)?,
    };
    let mut call = Call::new(tools.argv(args)).timeout(Duration::from_secs(120));
    for (name, value) in tools.env() {
        call = call.env_add(&name, value);
    }
    Ok(exec.run(&call))
}

fn guidance(env: &Env, exec: &dyn Exec, args: &[String]) -> Result<Done, Error> {
    let ran = lavish(env, exec, args, false)?;
    if ran.code != 0 {
        return Ok(Done {
            out: ran.out,
            err: ran.err,
            code: ran.code,
        });
    }
    Ok(Done {
        out: with_block(&ran.out),
        err: ran.err,
        code: 0,
    })
}

fn pass(env: &Env, exec: &dyn Exec, args: &[String]) -> Result<Done, Error> {
    let keep = args.first().map(String::as_str) == Some("libraries");
    let ran = lavish(env, exec, args, keep)?;
    Ok(Done {
        out: ran.out,
        err: ran.err,
        code: ran.code,
    })
}

fn help(env: &Env, exec: &dyn Exec, command: Option<&str>) -> Result<Done, Error> {
    let args: Vec<String> = command
        .into_iter()
        .map(str::to_owned)
        .chain(["--help".to_owned()])
        .collect();
    let ran = lavish(env, exec, &args, false)?;
    Ok(Done {
        out: format!("{HELP_PREAMBLE}{}", ran.out),
        err: ran.err,
        code: ran.code,
    })
}

/// `overlord lavish <args>`: its exit code (0 done, 1 refused or failed, 2 usage or a word Overlord replaces).
pub fn run(env: &Env, args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    // An empty base: lavish's processes get `Tools::env()` alone, never the client's token or anything else it holds.
    run_with(env, &RealExec::new(Env::empty()), args, out, err)
}

/// [`run`] over `exec` (a test's fake node).
pub fn run_with(
    env: &Env,
    exec: &dyn Exec,
    args: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let invocation = match parse(args) {
        Ok(invocation) => invocation,
        Err(why) => {
            let _ = writeln!(err, "overlord lavish: {why}\n{USAGE}");
            return 2;
        }
    };
    let ran = match invocation {
        Invocation::Guidance { args } => guidance(env, exec, &args),
        Invocation::Pass { args } => pass(env, exec, &args),
        Invocation::Help { command } => help(env, exec, command.as_deref()),
        Invocation::Refused(refusal) => {
            let _ = writeln!(err, "overlord lavish: {}", refusal.text());
            return 2;
        }
    };
    match ran {
        Ok(done) => {
            let _ = out.write_all(done.out.as_bytes());
            let _ = out.flush();
            let _ = err.write_all(done.err.as_bytes());
            let _ = err.flush();
            done.code
        }
        Err(e) => {
            let _ = writeln!(err, "overlord lavish: {}", e.message());
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Invocation, parse};
    use crate::lavish::wrapper::Refusal;

    fn words(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| (*a).to_owned()).collect()
    }

    #[test]
    fn the_subcommands_are_read_and_publishing_is_pointed_to_artifact_publish() {
        assert_eq!(
            parse(&words(&["design"])),
            Ok(Invocation::Guidance {
                args: words(&["design"])
            })
        );
        assert_eq!(
            parse(&words(&["playbook", "input"])),
            Ok(Invocation::Guidance {
                args: words(&["playbook", "input"])
            })
        );
        assert_eq!(
            parse(&words(&["export", "a.html", "--out", "b.html"])),
            Ok(Invocation::Pass {
                args: words(&["export", "a.html", "--out", "b.html"])
            })
        );
        assert_eq!(
            parse(&words(&["libraries", "--search", "aws"])),
            Ok(Invocation::Pass {
                args: words(&["libraries", "--search", "aws"])
            })
        );
        for old in [&["a.html"][..], &["open", "a.html"], &["end", "a.html"]] {
            assert_eq!(
                parse(&words(old)),
                Ok(Invocation::Refused(Refusal::Publish)),
                "{old:?}"
            );
        }
        assert!(parse(&[]).is_err());
    }
}
