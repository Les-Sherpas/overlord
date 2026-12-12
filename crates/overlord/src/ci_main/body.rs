//! The fix ticket of a red main: its slug, title and body. Pure text over what the pass collected, so the
//! excerpt and the lists are tested without GitHub or Woodpecker.

use super::github::{Commit, Run};
use super::state::FlakyRun;
use crate::sha::short;
use crate::watch429::ticket::plain;

/// Log lines kept per failing workflow: its failed step's cause, else the end of its log.
pub const EXCERPT_LINES: usize = 60;
/// Workflows whose log is excerpted.
pub const MAX_JOBS: usize = 3;
/// Merges listed; a longer span names how many older ones are left out.
pub const MAX_COMMITS: usize = 30;
const LINE_CHARS: usize = 300;
/// Lines an excerpt keeps above the first line that says something failed.
const CONTEXT_LINES: usize = 3;
/// The log's last lines an excerpt that stops before the end closes with.
const END_LINES: usize = 3;
/// How the user gives overlordd its Woodpecker token: one line, said wherever a missing token cost the ticket something.
pub const SET_TOKEN: &str = "Set it in Settings → Security as the perso secret `WOODPECKER_TOKEN` (a Woodpecker \
     personal token, from Woodpecker's user settings → CLI & API), or `overlord config set --id \
     secret.perso.WOODPECKER_TOKEN --stdin`.";

/// One failing workflow and the end of its failed step's log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedJob {
    /// The workflow (`linux-rust`).
    pub name: String,
    /// The workflow's page.
    pub url: String,
    /// Its first failed step, when Woodpecker could be asked.
    pub step: Option<String>,
    pub excerpt: String,
}

/// What main had before it went red.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Since {
    /// The newest older commit green on Woodpecker, and the commits after it up to the red head, oldest first.
    Green { run: Run, merged: Vec<Commit> },
    /// No green commit among main's history read.
    NoGreen,
}

/// Everything a ticket says about one red head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub run: Run,
    /// Its first red pipeline was restarted, and this is the restart's verdict.
    pub restarted: bool,
    pub jobs: Vec<FailedJob>,
    pub since: Since,
    pub flaky: Vec<FlakyRun>,
}

pub fn slug(run: &Run) -> String {
    format!("ci-main-{}", short(&run.sha))
}

pub fn title(f: &Failure) -> String {
    let names = f
        .jobs
        .iter()
        .map(|j| j.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let names = if names.is_empty() {
        "the pipeline"
    } else {
        &names
    };
    format!("main is red at {}: {names} failed", short(&f.run.sha))
}

/// ANSI colour sequences out.
fn strip_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        if chars.next() == Some('[') {
            for end in chars.by_ref() {
                if end.is_ascii_alphabetic() {
                    break;
                }
            }
        }
    }
    out
}

/// Whether a log line says a command failed: a test runner's failure line (bun's `(fail)`, jest's and vitest's `FAIL`,
/// cargo's `... FAILED` and `test result: FAILED`), a compiler's, a tool's or a recipe's error (`error:`, `error[E…]`,
/// `Error:`, `ERROR`, npm's `ERR!`), a panic, or a non-zero exit. `line` is already without colours.
fn says_failure(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("(fail)")
        || t.starts_with("FAIL ")
        || t == "FAIL"
        || t.starts_with("error:")
        || t.starts_with("error[")
        || t.starts_with("Error:")
        || t.starts_with("ERROR")
        || t.contains("ERR!")
        || t.contains(" panicked at ")
        || t.ends_with("... FAILED")
        || t.starts_with("test result: FAILED")
        || nonzero_exit(t)
}

/// `exit code 2`, `exit status 1`, `exited with code 127`: an exit that is not 0.
fn nonzero_exit(line: &str) -> bool {
    ["exit code", "exit status", "exited with code"]
        .iter()
        .any(|marker| {
            line.match_indices(marker).any(|(at, found)| {
                let rest = line[at + found.len()..].trim_start_matches([':', ' ']);
                let code: String = rest.chars().take_while(char::is_ascii_digit).collect();
                !code.is_empty() && code.chars().any(|c| c != '0')
            })
        })
}

/// At most `max` lines of a failed step's `log`, without colours, each cut to a readable width: from a few lines above
/// the first line that says something failed ([`says_failure`]), the window filled toward the end, so a step that ran
/// on after its failure (a recipe gathering exit codes, `cmd || status=$?`) still shows the cause; the log's last `max`
/// lines when no line says so. A window that stops before the log's end closes with `…` and the log's last
/// [`END_LINES`] lines, so a line that only looked like the failure (a passing test printing `error:`) never hides how
/// the step ended.
pub fn excerpt(log: &str, max: usize) -> String {
    let lines: Vec<String> = log
        .lines()
        .map(|line| {
            strip_ansi(line)
                .trim_end()
                .chars()
                .take(LINE_CHARS)
                .collect()
        })
        .collect();
    let tail = lines.len().saturating_sub(max);
    let from = lines
        .iter()
        .position(|l| says_failure(l))
        .map_or(tail, |at| at.saturating_sub(CONTEXT_LINES).min(tail));
    let cut = from.saturating_add(max) < lines.len() && max > END_LINES + 1;
    let shown: Vec<&str> = if cut {
        lines
            .iter()
            .skip(from)
            .take(max.saturating_sub(END_LINES + 1))
            .map(String::as_str)
            .chain(std::iter::once("…"))
            .chain(
                lines
                    .iter()
                    .skip(lines.len().saturating_sub(END_LINES))
                    .map(String::as_str),
            )
            .collect()
    } else {
        lines
            .iter()
            .skip(from)
            .take(max)
            .map(String::as_str)
            .collect()
    };
    shown.join("\n").replace("```", "'''")
}

fn jobs_section(f: &Failure) -> String {
    if f.jobs.is_empty() {
        return "No workflow of the pipeline is red any more: read the pipeline page.".to_owned();
    }
    f.jobs
        .iter()
        .map(|j| {
            let step = j
                .step
                .as_deref()
                .map_or_else(String::new, |s| format!(", step `{}`", plain(s)));
            format!(
                "### {}{step}\n{}\n\n```\n{}\n```",
                plain(&j.name),
                j.url,
                plain(&j.excerpt)
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn merges_section(since: &Since, failed: &Run) -> String {
    let (run, merged) = match since {
        Since::Green { run, merged } => (run, merged),
        Since::NoGreen => {
            return format!(
                "No green pipeline among main's last {} commits: the whole span is open.",
                super::github::HISTORY
            );
        }
    };
    let mut lines = vec![format!(
        "Last green pipeline: {} at {}. Merged since, up to {}:",
        run.url,
        short(&run.sha),
        short(&failed.sha)
    )];
    let listed = merged.len().min(MAX_COMMITS);
    let skip = merged.len() - listed;
    lines.extend(merged.iter().skip(skip).map(|c| {
        format!(
            "- {} {} ({})",
            short(&c.sha),
            plain(&c.subject),
            plain(&c.author)
        )
    }));
    if skip > 0 {
        lines.push(format!("- … {skip} older merges not listed"));
    }
    lines.join("\n")
}

fn flaky_section(flaky: &[FlakyRun]) -> String {
    if flaky.is_empty() {
        return "None noted.".to_owned();
    }
    flaky
        .iter()
        .map(|f| {
            format!(
                "- {} at {}: {} failed and passed on the restart",
                f.restarted.url,
                short(&f.sha),
                plain(&f.restarted.failed.join(", "))
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The ticket's body.
pub fn body(f: &Failure) -> String {
    let how = if f.restarted {
        "on its first pipeline and again on its restart".to_owned()
    } else {
        format!(
            "on its first pipeline, not restarted: overlordd has no Woodpecker token. {SET_TOKEN}"
        )
    };
    format!(
        "Main's full suite on Woodpecker (`just check`'s lints, `just test`, `just web-gate`) failed on `{}`, {how}: \
         {}\n\n\
         Find the root cause and fix it on a new pull request; main stays open for merges meanwhile. If the failure is \
         a flaky test, fix the flake rather than skipping it. A pipeline that fails once and passes on its restart \
         opens no ticket: it is listed below.\n\n\
         ## Failing workflows\n\n{}\n\n\
         ## Merged since the last green pipeline\n\n{}\n\n\
         ## Flaky commits (green on the restart)\n\n{}\n",
        short(&f.run.sha),
        f.run.url,
        jobs_section(f),
        merges_section(&f.since, &f.run),
        flaky_section(&f.flaky)
    )
}

#[cfg(test)]
mod tests {
    use super::super::github::{PipelineRef, Verdict};
    use super::super::state::Restarted;
    use super::*;

    fn run(number: u64, sha: &str) -> Run {
        let pipeline = PipelineRef { repo_id: 3, number };
        Run {
            sha: sha.to_owned(),
            pipeline,
            url: pipeline.url("https://ci.example"),
            verdict: Verdict::Red,
            checks: Vec::new(),
        }
    }

    fn job(name: &str, step: Option<&str>) -> FailedJob {
        FailedJob {
            name: name.to_owned(),
            url: "https://ci.example/repos/3/pipeline/7/1".to_owned(),
            step: step.map(str::to_owned),
            excerpt: "test foo ... FAILED".to_owned(),
        }
    }

    fn commit(n: usize) -> Commit {
        Commit {
            sha: format!("{n:040x}"),
            subject: format!("fix: change {n} (#{n})"),
            author: "Ada".to_owned(),
            committed_secs: None,
            checks: Vec::new(),
            tag_checks: Vec::new(),
        }
    }

    #[test]
    fn the_excerpt_is_without_colours() {
        let log =
            "ok line\n\u{1b}[31mthread 'x' panicked at src/a.rs:1\u{1b}[0m\nerror: test failed\n";
        assert_eq!(
            excerpt(log, EXCERPT_LINES),
            "ok line\nthread 'x' panicked at src/a.rs:1\nerror: test failed"
        );
    }

    #[test]
    fn a_log_that_says_no_failure_keeps_its_last_lines() {
        let log: String = (0..100)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        let lines: Vec<String> = excerpt(&log, EXCERPT_LINES)
            .lines()
            .map(str::to_owned)
            .collect();
        assert_eq!(lines.len(), EXCERPT_LINES);
        assert_eq!(lines.first().map(String::as_str), Some("line 40"));
        assert_eq!(lines.last().map(String::as_str), Some("line 99"));
    }

    /// `just test` runs every suite, gathers their exit codes (`|| status=$?`) and fails last: the cause is far above the
    /// end of the log, which holds only passing suites and the recipe's own error.
    #[test]
    fn a_recipe_that_ran_on_after_its_failure_shows_the_first_failure_with_its_context_not_the_tail()
     {
        let mut log: Vec<String> = (0..40).map(|n| format!("PASS crate test {n}")).collect();
        log.push("$ bun test scripts".to_owned());
        log.push("bun test v1.3.4".to_owned());
        log.push(
            "error: ENOENT: no such file or directory, scandir '/woodpecker/src/scripts/fixtures'"
                .to_owned(),
        );
        log.push("(fail) gh-app-token > refuses a token without repositories".to_owned());
        log.extend((0..80).map(|n| format!("  ✓ extension test {n} [0.4ms]")));
        log.push("test result: ok. 2485 passed; 0 failed; 0 ignored".to_owned());
        log.push("error: Recipe `test` failed on line 23 with exit code 1".to_owned());
        let excerpt = excerpt(&log.join("\n"), 20);
        let lines: Vec<&str> = excerpt.lines().collect();
        assert_eq!(lines.len(), 20);
        assert_eq!(
            lines.first().copied(),
            Some("PASS crate test 39"),
            "three lines of context above the cause"
        );
        assert_eq!(
            lines.get(3).copied(),
            Some(
                "error: ENOENT: no such file or directory, scandir '/woodpecker/src/scripts/fixtures'"
            )
        );
        assert_eq!(
            lines.get(16..),
            Some(
                &[
                    "…",
                    "  ✓ extension test 79 [0.4ms]",
                    "test result: ok. 2485 passed; 0 failed; 0 ignored",
                    "error: Recipe `test` failed on line 23 with exit code 1",
                ][..]
            ),
            "the window stops early: it closes with the log's last lines"
        );
    }

    #[test]
    fn a_failure_near_the_end_fills_the_window_from_above_and_a_zero_exit_is_no_failure() {
        let mut log: Vec<String> = (0..30).map(|n| format!("step {n}")).collect();
        log.insert(5, "Process completed with exit code 0".to_owned());
        log.push("thread 'main' panicked at src/lib.rs:9:5".to_owned());
        let excerpt = excerpt(&log.join("\n"), 10);
        let lines: Vec<&str> = excerpt.lines().collect();
        assert_eq!(lines.len(), 10);
        assert_eq!(
            lines.last().copied(),
            Some("thread 'main' panicked at src/lib.rs:9:5")
        );
        assert!(!excerpt.contains("exit code 0"), "{excerpt}");
    }

    #[test]
    fn a_fence_in_the_log_cannot_close_the_excerpt_block() {
        assert!(!excerpt("```\nx", EXCERPT_LINES).contains("```"));
    }

    #[test]
    fn the_body_names_the_failing_workflow_the_merges_and_the_flaky_commits() {
        let failure = Failure {
            run: run(7, "abcdef0123456789abcdef0123456789abcdef01"),
            restarted: true,
            jobs: vec![job("linux-rust", Some("test"))],
            since: Since::Green {
                run: run(5, "1111111222222233333334444444555555566666"),
                merged: vec![commit(1), commit(2)],
            },
            flaky: vec![FlakyRun {
                sha: "2222222333333344444445555555666666677777".to_owned(),
                restarted: Restarted {
                    pipeline: 6,
                    url: "https://ci.example/repos/3/pipeline/6".to_owned(),
                    failed: vec!["linux-web".to_owned()],
                },
            }],
        };
        assert_eq!(slug(&failure.run), "ci-main-abcdef0");
        assert_eq!(title(&failure), "main is red at abcdef0: linux-rust failed");
        let text = body(&failure);
        for part in [
            "on its first pipeline and again on its restart: https://ci.example/repos/3/pipeline/7",
            "### linux-rust, step `test`\nhttps://ci.example/repos/3/pipeline/7/1",
            "test foo ... FAILED",
            "Last green pipeline: https://ci.example/repos/3/pipeline/5 at 1111111",
            "- 0000000 fix: change 1 (#1) (Ada)",
            "pipeline/6 at 2222222: linux-web failed and passed on the restart",
        ] {
            assert!(text.contains(part), "{part:?} not in\n{text}");
        }
    }

    #[test]
    fn a_head_not_restarted_says_why() {
        let failure = Failure {
            run: run(7, "abcdef0123456789abcdef0123456789abcdef01"),
            restarted: false,
            jobs: vec![],
            since: Since::NoGreen,
            flaky: vec![],
        };
        assert_eq!(
            title(&failure),
            "main is red at abcdef0: the pipeline failed"
        );
        let text = body(&failure);
        for part in [
            "not restarted: overlordd has no Woodpecker token. Set it in Settings → Security as the perso \
             secret `WOODPECKER_TOKEN`",
            "`overlord config set --id secret.perso.WOODPECKER_TOKEN --stdin`",
        ] {
            assert!(text.contains(part), "{part:?} not in\n{text}");
        }
        assert!(
            text.contains("No workflow of the pipeline is red any more"),
            "{text}"
        );
    }

    #[test]
    fn a_long_span_lists_the_newest_merges_and_counts_the_rest() {
        let commits: Vec<Commit> = (1..=40).map(commit).collect();
        let text = merges_section(
            &Since::Green {
                run: run(5, "1111111222222233333334444444555555566666"),
                merged: commits,
            },
            &run(7, "abcdef0123456789abcdef0123456789abcdef01"),
        );
        assert!(text.contains("change 40"), "{text}");
        assert!(!text.contains("change 10 "), "{text}");
        assert!(text.contains("… 10 older merges not listed"), "{text}");
    }

    #[test]
    fn no_green_commit_and_no_flaky_commit_are_said_so() {
        assert!(
            merges_section(&Since::NoGreen, &run(1, "a"))
                .contains("No green pipeline among main's last 50 commits")
        );
        assert_eq!(flaky_section(&[]), "None noted.");
    }

    #[test]
    fn a_template_marker_in_a_log_line_cannot_reach_the_dispatch_body() {
        let mut failing = job("linux-rust", None);
        failing.excerpt = "expected {{ x }}".to_owned();
        let failure = Failure {
            run: run(7, "abcdef0123456789abcdef0123456789abcdef01"),
            restarted: true,
            jobs: vec![failing],
            since: Since::NoGreen,
            flaky: vec![],
        };
        assert!(!body(&failure).contains("{{"));
    }
}
