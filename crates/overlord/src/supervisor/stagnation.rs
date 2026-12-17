//! Stagnation: a ticket whose session reads *working* while nothing moves. The idle nudges never see it (the session is
//! not idle: a tool call is in flight), so the supervisor pass weighs, once a minute, every working session's head
//! ticket on three facts and keeps one `stagnant` alert row per episode (`swarm::alerts`): the panel shows it as a
//! stalled ticket with its reason, and the main session is told once when it opens and once more past
//! `supervisor.stall.escalate-minutes`, never again. The stuck session itself is never nudged: it is mid tool call,
//! and a nudge costs it a model turn; the main session decides.
//!
//! The facts, strongest first:
//! - **hung run**: its in-flight `run_process` (omp's session file names the call; overlordd's processing queue holds
//!   its request, pid and output reports) has had its whole process tree under [`IDLE_CPU_SHARE`] of a core and its
//!   output silent for `supervisor.stall.hung-minutes`. A compile or a test that works keeps a CPU busy or prints.
//! - **retry loop**: its newest `run_process` repeats a command (same text, same cwd) that already ended on its
//!   deadline (exit 124) or a kill (137): retried rather than diagnosed.
//! - **no progress**: working for `supervisor.stall.progress-minutes` with no commit on its branch, no file change in
//!   its worktree, no note on the ticket, no watcher progress and no merge slot move since, while no run of it is in
//!   flight (a run is weighed by the hung fact alone).
//!
//! A standing session that holds a request is weighed the same way (`check_held_reviews`): a reviewer *working* on one
//! review past `reviewers.working-held-minutes` is told to the main session once, and once more past the escalation.
//!
//! Each run's CPU readings live beside its request (`<id>.sample`, `processes::files`), so they go with it.

use crate::swarm::said::said;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use overlord_core::Error;
use overlord_core::exec::{Call, Exec};
use overlord_core::json::js_trim;
use overlord_core::state::{hhmm, iso};
use overlord_db::Db;
use rusqlite::OptionalExtension as _;

use super::tickets::{LiveState, Observed, js_round};
use crate::clip::clip_chars;
use crate::config::stored::{
    STALL_ESCALATE_MINUTES, STALL_ESCALATE_SETTING, STALL_HUNG_MINUTES, STALL_HUNG_SETTING,
    STALL_PROGRESS_MINUTES, STALL_PROGRESS_SETTING, WORKING_HELD_MINUTES, WORKING_HELD_SETTING,
};
use crate::locks::lock;
use crate::notice::{Notice, Notify, OVERLORD, tell};
use crate::processes::files::{
    Admit, Listed, Output, Sample, list_requests, read_output, read_sample, write_sample,
};
use crate::processes::runner::DEADLINE_CODE;
use crate::processes::tree::{Leaf, ProcessTrees, TreeReading};
use crate::reviewer::requests::{
    RequestState, ReviewRequest, describe_request, first_held, open_requests,
};
use crate::session_files::tools::{ToolCall, tool_calls, working_since};
use crate::store::sessions::{live_session_file_of, main_name};
use crate::store::stored::stored_minutes;
use crate::swarm::alerts::{Fact, SubjectAlertKind, open_since, record_alert, set_open_detail};

/// A process tree using less than this share of one core between two readings reads idle.
pub const IDLE_CPU_SHARE: f64 = 0.02;
/// The exit code of a run its runner's group was killed by (`SIGKILL`): a kill, like a deadline, ends a run unfinished.
pub const KILLED_CODE: i32 = 137;
/// The longest command a chip or a notice quotes.
const COMMAND_MAX: usize = 160;
/// The most worktree changes whose mtimes are read for "a file changed".
const CHANGES_MAX: usize = 500;

/// The workspace's thresholds, in seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thresholds {
    pub hung: f64,
    pub progress: f64,
    pub escalate: f64,
    /// How long a reviewer may keep working on one review before the main session is told.
    pub working_held: f64,
}

/// [`stored_minutes`], at least a minute.
fn minutes_setting(db: &Db, key: &str, id: &str, fallback: i64) -> Result<f64, Error> {
    Ok(stored_minutes(db, key, id, fallback)?.max(60.0))
}

impl Thresholds {
    pub fn of(db: &Db, key: &str) -> Result<Thresholds, Error> {
        Ok(Thresholds {
            hung: minutes_setting(db, key, STALL_HUNG_SETTING, STALL_HUNG_MINUTES)?,
            progress: minutes_setting(db, key, STALL_PROGRESS_SETTING, STALL_PROGRESS_MINUTES)?,
            escalate: minutes_setting(db, key, STALL_ESCALATE_SETTING, STALL_ESCALATE_MINUTES)?,
            working_held: minutes_setting(db, key, WORKING_HELD_SETTING, WORKING_HELD_MINUTES)?,
        })
    }
}

/// What a check runs on.
#[derive(Clone, Copy, Debug)]
pub struct StagnationDeps<'a> {
    pub db: &'a std::sync::Mutex<Db>,
    pub key: &'a str,
    pub now: f64,
    pub notify: &'a dyn Notify,
    pub observed: &'a Observed,
    /// overlordd's processing queue directory; `None` when it has none (no request, so no run is ever read hung).
    pub processes: Option<&'a Path>,
    pub trees: &'a dyn ProcessTrees,
    pub exec: &'a dyn Exec,
}

/// A working session's head ticket.
#[derive(Debug, Clone)]
struct Row {
    slug: String,
    id: Option<String>,
    session: String,
    worktree: Option<String>,
    created_ts: f64,
    waiting: bool,
    wait_released_ts: Option<f64>,
}

/// Each session's head ticket (its oldest open one, the one it runs).
fn rows(db: &Db, key: &str) -> Result<Vec<Row>, Error> {
    let mut stmt = db.conn().prepare(concat!(
        "SELECT s.slug, s.id, s.session, s.worktree, s.created_ts,
                EXISTS (SELECT 1 FROM waits w WHERE w.workspace=s.workspace AND w.slug=s.slug AND w.session=s.session
                        AND w.released_ts IS NULL),
                (SELECT MAX(w.released_ts) FROM waits w WHERE w.workspace=s.workspace AND w.slug=s.slug
                        AND w.session=s.session)
           FROM subjects s
          WHERE s.workspace=?1 AND ",
        crate::store::tickets::held_open_ticket_sql!(),
        "
            AND ",
        crate::store::tickets::head_ticket_sql!(),
        "
          ORDER BY s.created_ts, s.slug"
    ))?;
    let rows = stmt
        .query_map([key], |r| {
            Ok(Row {
                slug: r.get(0)?,
                id: r.get(1)?,
                session: r.get(2)?,
                worktree: r.get(3)?,
                created_ts: r.get(4)?,
                waiting: r.get(5)?,
                wait_released_ts: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// A `run_process` call's command and cwd, the key two runs of "the same command" share; `None` for any other call.
fn run_key(call: &ToolCall) -> Option<(String, String)> {
    if call.name != "run_process" {
        return None;
    }
    let command = call
        .arg("command")?
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    Some((command, call.arg("cwd").unwrap_or_default().to_owned()))
}

/// The exit code a finished `run_process` answered with (its result's last line, `exit code: N`).
fn exit_code(call: &ToolCall) -> Option<i32> {
    let text = &call.result.as_ref()?.text;
    text.lines()
        .next_back()?
        .strip_prefix("exit code: ")?
        .trim()
        .parse()
        .ok()
}

fn timeout_of(call: &ToolCall) -> Option<f64> {
    call.args
        .get("timeout_s")
        .and_then(serde_json::Value::as_f64)
}

/// One earlier run of the command a retry loop repeats.
#[derive(Debug, Clone, PartialEq)]
pub struct EarlierRun {
    pub started: f64,
    pub ended: Option<f64>,
    pub code: Option<i32>,
    pub timeout_s: Option<f64>,
}

/// The session's newest call repeats a command that already ended on its deadline or a kill.
#[derive(Debug, Clone, PartialEq)]
pub struct RetryLoop {
    pub command: String,
    pub started: f64,
    pub timeout_s: Option<f64>,
    /// Every earlier run of that command in the tail, oldest first.
    pub earlier: Vec<EarlierRun>,
}

/// The retry loop the tail ends on, if any.
pub fn retry_loop(calls: &[ToolCall]) -> Option<RetryLoop> {
    let (newest, before) = calls.split_last()?;
    let key = run_key(newest)?;
    let earlier: Vec<EarlierRun> = before
        .iter()
        .filter(|c| run_key(c).as_ref() == Some(&key))
        .map(|c| EarlierRun {
            started: c.started,
            ended: c.result.as_ref().map(|r| r.ts),
            code: exit_code(c),
            timeout_s: timeout_of(c),
        })
        .collect();
    earlier
        .iter()
        .any(|r| matches!(r.code, Some(DEADLINE_CODE | KILLED_CODE)))
        .then(|| RetryLoop {
            command: key.0,
            started: newest.started,
            timeout_s: timeout_of(newest),
            earlier,
        })
}

/// An in-flight `run_process` as overlordd's queue and the process table show it.
#[derive(Debug, Clone, PartialEq)]
pub struct RunReading {
    pub command: String,
    pub timeout_s: Option<f64>,
    /// When the call was made.
    pub called: f64,
    /// When the run was admitted (or queued, before its admit), epoch seconds.
    pub started: f64,
    pub pid: u32,
    /// When its tree last used more than [`IDLE_CPU_SHARE`] of a core, epoch seconds; `None` when its tree could not be
    /// read.
    pub busy_at_s: Option<f64>,
    /// When its output last grew (its start when it never printed), epoch seconds.
    pub output_at_s: f64,
    pub tail: Vec<String>,
    pub leaf: Option<Leaf>,
}

impl RunReading {
    /// Since when it has been idle and silent both; `None` when its CPU could not be read (never hung on output alone).
    pub fn quiet_since(&self) -> Option<f64> {
        Some(self.busy_at_s?.max(self.output_at_s).max(self.started))
    }
}

/// A run's new sample from its last one and the tree's reading now: busy when its CPU grew by more than an idle share
/// of the wall time between them. A first reading has no history: it counts as busy now.
pub fn next_sample(last: Option<&Sample>, cpu_ms: f64, now: f64) -> Sample {
    let busy =
        last.is_none_or(|s| cpu_ms - s.cpu_ms > IDLE_CPU_SHARE * (now - s.at_s).max(0.0) * 1000.0);
    Sample {
        cpu_ms,
        at_s: now,
        busy_at_s: if busy {
            now
        } else {
            last.map_or(now, |s| s.busy_at_s)
        },
    }
}

/// No progress artifact since `since`, the newest one named `by`.
#[derive(Debug, Clone, PartialEq)]
pub struct NoProgress {
    pub since: f64,
    pub by: &'static str,
}

/// Why a ticket reads stalled, strongest first.
#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    pub hung: Option<RunReading>,
    pub retry: Option<RetryLoop>,
    pub stale: Option<NoProgress>,
    /// The in-flight run when it is not hung (shown with a retry or no progress).
    pub run: Option<RunReading>,
}

impl Verdict {
    fn any(&self) -> bool {
        self.hung.is_some() || self.retry.is_some() || self.stale.is_some()
    }

    /// When the episode starts, by its strongest fact.
    fn since(&self) -> Option<f64> {
        if let Some(run) = &self.hung {
            return run.quiet_since();
        }
        if let Some(retry) = &self.retry {
            return Some(retry.started);
        }
        self.stale.as_ref().map(|s| s.since)
    }
}

fn short(command: &str) -> String {
    clip_chars(command, COMMAND_MAX)
}

#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "ages in seconds, far below f64's exact range"
)]
fn mins(seconds: f64) -> String {
    let m = js_round(seconds.max(0.0) / 60.0);
    if m >= 60 {
        format!("{}h{:02}m", m / 60, m % 60)
    } else {
        format!("{m}m")
    }
}

/// The chip's line: the strongest fact, in a few words.
pub fn detail(verdict: &Verdict, now: f64) -> String {
    if let Some(run) = &verdict.hung {
        let quiet = run.quiet_since().unwrap_or(run.started);
        return said!(
            "run_process `{command}` idle and silent for {age}",
            command = short(&run.command),
            age = mins(now - quiet)
        )
        .en();
    }
    if let Some(retry) = &verdict.retry {
        let command = short(&retry.command);
        let n = retry.earlier.len();
        return if n == 1 {
            said!(
                "re-ran `{command}` after it ended unfinished ({n} earlier run)",
                command = command,
                n = n
            )
        } else {
            said!(
                "re-ran `{command}` after it ended unfinished ({n} earlier runs)",
                command = command,
                n = n
            )
        }
        .en();
    }
    verdict.stale.as_ref().map_or_else(String::new, |s| {
        said!(
            "working {age} with nothing to show",
            age = mins(now - s.since)
        )
        .en()
    })
}

fn is_test_run(command: &str) -> bool {
    [
        "cargo test",
        "cargo nextest",
        "nextest run",
        "cargo t ",
        "bun test",
        "vitest",
        "pytest",
        "go test",
    ]
    .iter()
    .any(|w| command.contains(w))
}

/// The main session's first step, from the strongest fact.
pub fn diagnostic(verdict: &Verdict, session: &str) -> String {
    if let Some(run) = &verdict.hung {
        let (pid, name) = run
            .leaf
            .as_ref()
            .map_or((run.pid, "the run".to_owned()), |l| {
                (l.pid, format!("`{}`", l.name))
            });
        return if is_test_run(&run.command) {
            format!(
                "`sample {pid} 5` shows where {name} is parked (a test waiting on a lock, a channel or a `block_on` sits \
                 at 0% CPU); then have {session} rerun that one test by name with a timeout_s of a few minutes."
            )
        } else {
            format!(
                "`sample {pid} 5` (or `ps -o pid,stat,%cpu,command -p {pid}`) shows what {name} waits on."
            )
        };
    }
    if verdict.retry.is_some() {
        return format!(
            "Ask {session} why the first run ended unfinished (its last lines are in that result) instead of running it \
             again with a longer timeout."
        );
    }
    format!("Ask {session} what it is waiting on, or read its session.")
}

/// A code fence longer than any backtick run in `lines`: the run's output is data, and a line of it containing
/// backticks must not close the fence and pose as the supervisor's own words.
fn fence_for(lines: &[String]) -> String {
    let longest = lines
        .iter()
        .flat_map(|l| l.split(|c| c != '`').map(str::len))
        .max()
        .unwrap_or(0);
    "`".repeat(longest.max(2) + 1)
}

fn when(ts: f64) -> String {
    iso(Some(ts)).unwrap_or_default()
}

/// ` (timeout_s <t>)` when the run was given one, else nothing.
fn timeout_note(timeout_s: Option<f64>) -> String {
    timeout_s.map_or_else(String::new, |t| format!(" (timeout_s {t})"))
}

/// The body's lines on the run in flight: the call, its processes' CPU, its output and last lines.
fn in_flight_lines(run: &RunReading, now: f64) -> Vec<String> {
    let mut lines = vec![format!(
        "- in flight: `run_process` `{}`{}, called {} ({} ago)",
        short(&run.command),
        timeout_note(run.timeout_s),
        when(run.called),
        mins(now - run.called)
    )];
    lines.push(match run.busy_at_s {
        Some(busy) => format!(
            "- its processes (pid {}{}): under {}% of a core since {} ({})",
            run.pid,
            run.leaf.as_ref().map_or_else(String::new, |l| format!(
                ", deepest `{}` pid {}",
                l.name, l.pid
            )),
            js_round(IDLE_CPU_SHARE * 100.0),
            when(busy.max(run.started)),
            mins(now - busy.max(run.started))
        ),
        None => format!("- its processes (pid {}): not readable", run.pid),
    });
    if run.tail.is_empty() {
        lines.push(format!(
            "- output: none since it started ({})",
            mins(now - run.output_at_s)
        ));
    } else {
        lines.push(format!(
            "- output: none since {} ({}); its last lines:",
            when(run.output_at_s),
            mins(now - run.output_at_s)
        ));
        let fence = fence_for(&run.tail);
        lines.push(format!("{fence}text"));
        lines.extend(run.tail.iter().cloned());
        lines.push(fence);
    }
    lines
}

/// The body's line on a retry: when, and how each earlier run of the same command ended.
fn retry_line(retry: &RetryLoop) -> String {
    let runs: Vec<String> = retry
        .earlier
        .iter()
        .map(|r| {
            format!(
                "{} {}{}",
                hhmm(r.started),
                r.code
                    .map_or_else(|| "no exit code".to_owned(), |c| format!("exit {c}")),
                timeout_note(r.timeout_s)
            )
        })
        .collect();
    format!(
        "- retried at {}{}; earlier runs of the same command: {}",
        hhmm(retry.started),
        retry
            .timeout_s
            .map_or_else(String::new, |t| format!(" with timeout_s {t}")),
        runs.join("; ")
    )
}

/// The body's line on no progress: since when, and the newest sign of progress.
fn stale_line(stale: &NoProgress, now: f64) -> String {
    format!(
        "- no commit, note, file change, watcher progress or merge move since {} ({}; the newest: {})",
        when(stale.since),
        mins(now - stale.since),
        stale.by
    )
}

/// The notice's body: every fact found, then the first diagnostic.
pub fn body(verdict: &Verdict, session: &str, name: &str, now: f64) -> String {
    let mut lines = vec![
        format!(
            "**{session}** looks stalled on {name}: {}.",
            detail(verdict, now)
        ),
        String::new(),
    ];
    if let Some(run) = verdict.hung.as_ref().or(verdict.run.as_ref()) {
        lines.extend(in_flight_lines(run, now));
    }
    if let Some(retry) = &verdict.retry {
        lines.push(retry_line(retry));
    }
    if let Some(stale) = &verdict.stale {
        lines.push(stale_line(stale, now));
    }
    lines.push(String::new());
    lines.push(format!(
        "First diagnostic: {}",
        diagnostic(verdict, session)
    ));
    lines.push(String::new());
    lines.push(format!(
        "The supervisor does not nudge {session}: it is mid tool call, and a nudge costs it a turn. You decide: message \
         it, have it stop the run, or leave it."
    ));
    lines.join("\n")
}

/// What one ticket's check reads before its trees are sampled.
struct Pending {
    row: Row,
    calls: Vec<ToolCall>,
    session_file: String,
    run: Option<(Listed, ToolCall)>,
}

/// The request of the in-flight call: the session's own, same command, newest.
fn request_of<'a>(requests: &'a [Listed], session: &str, call: &ToolCall) -> Option<&'a Listed> {
    let command = call.arg("command")?;
    requests
        .iter()
        .filter(|l| {
            !l.request.service
                && !l.done
                && l.request.session.as_deref() == Some(session)
                && l.request.command == command
        })
        .max_by(|a, b| a.request.at.total_cmp(&b.request.at))
}

/// The run's reading: its sample moved on by its tree now (written back), its output report.
fn read_run(
    dir: &Path,
    listed: &Listed,
    call: &ToolCall,
    tree: Option<&TreeReading>,
    now: f64,
) -> RunReading {
    let started = listed
        .admit
        .as_ref()
        .map_or_else(|| listed.request.at_s(), Admit::at_s);
    let output = read_output(dir, &listed.id);
    let busy_at_s = tree.map(|t| {
        let sample = next_sample(read_sample(dir, &listed.id).as_ref(), t.cpu_ms, now);
        if let Err(e) = write_sample(dir, &listed.id, &sample) {
            tracing::info!("stagnation: sample of {} not written: {e}", listed.id);
        }
        sample.busy_at_s
    });
    RunReading {
        command: listed.request.command.clone(),
        timeout_s: timeout_of(call),
        called: call.started,
        started,
        pid: listed.request.pid,
        busy_at_s,
        output_at_s: output.as_ref().map_or(started, Output::at_s),
        tail: output.map_or_default(|o| o.tail),
        leaf: tree.and_then(|t| t.leaf.clone()),
    }
}

/// The newest commit on the worktree's branch.
async fn commit_ts(exec: &dyn Exec, worktree: &str) -> Option<f64> {
    let out = exec
        .run_async(&Call::new([
            "git",
            "-C",
            worktree,
            "log",
            "-1",
            "--format=%ct",
        ]))
        .await;
    let ts: f64 = js_trim(&out.out).parse().ok()?;
    (out.code == 0 && ts.is_finite() && ts > 0.0).then_some(ts)
}

fn mtime_of(path: &Path) -> Option<f64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(
        modified
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs_f64(),
    )
}

/// The newest mtime among the worktree's uncommitted changes (`git status`), at most [`CHANGES_MAX`] of them.
async fn change_ts(exec: &dyn Exec, worktree: &str) -> Option<f64> {
    let out = exec
        .run_async(&Call::new([
            "git",
            "-C",
            worktree,
            "status",
            "--porcelain=v1",
            "-z",
        ]))
        .await;
    if out.code != 0 {
        return None;
    }
    let mut entries = out.out.split('\0').filter(|e| !e.is_empty());
    let mut newest: Option<f64> = None;
    let mut seen = 0;
    while let Some(entry) = entries.next() {
        // A rename's entry is followed by its source path, which changed nothing in the tree.
        if entry.starts_with('R') || entry.starts_with('C') {
            entries.next();
        }
        let Some(path) = entry.get(3..) else {
            continue;
        };
        if let Some(ts) = mtime_of(&Path::new(worktree).join(path)) {
            newest = Some(newest.map_or(ts, |n: f64| n.max(ts)));
        }
        seen += 1;
        if seen >= CHANGES_MAX {
            break;
        }
    }
    newest
}

fn db_ts(db: &Db, sql: &str, key: &str, slug: &str) -> Result<Option<f64>, Error> {
    Ok(db
        .conn()
        .query_row(sql, [key, slug], |r| r.get::<_, Option<f64>>(0))
        .optional()?
        .flatten())
}

/// The newest progress artifact of a ticket: a commit, a file change, a note, a watcher point, a merge slot move, its
/// opening or its wait's release.
async fn newest_artifact(
    deps: &StagnationDeps<'_>,
    row: &Row,
) -> Result<(f64, &'static str), Error> {
    let (note, watcher, merge) = {
        let db = lock(deps.db);
        (
            db_ts(
                &db,
                "SELECT MAX(ts) FROM subject_notes WHERE workspace=? AND slug=?",
                deps.key,
                &row.slug,
            )?,
            db_ts(
                &db,
                "SELECT MAX(ts) FROM watcher_history WHERE workspace=? AND slug=?",
                deps.key,
                &row.slug,
            )?,
            crate::merge::slots::ticket_slot_moved_ts(&db, deps.key, &row.slug)?,
        )
    };
    let (commit, change) = match row.worktree.as_deref() {
        Some(wt) => (
            commit_ts(deps.exec, wt).await,
            change_ts(deps.exec, wt).await,
        ),
        None => (None, None),
    };
    let facts = [
        (Some(row.created_ts), "its opening"),
        (row.wait_released_ts, "its wait's release"),
        (commit, "a commit"),
        (change, "a file change"),
        (note, "a note"),
        (watcher, "watcher progress"),
        (merge, "a merge slot move"),
    ];
    Ok(facts
        .into_iter()
        .filter_map(|(ts, by)| ts.map(|ts| (ts, by)))
        .fold((row.created_ts, "its opening"), |best, f| {
            if f.0 > best.0 { f } else { best }
        }))
}

/// One ticket's verdict.
async fn assess(
    deps: &StagnationDeps<'_>,
    t: &Thresholds,
    p: &Pending,
    run: Option<RunReading>,
) -> Result<Verdict, Error> {
    let now = deps.now;
    let hung = run
        .as_ref()
        .filter(|r| r.quiet_since().is_some_and(|q| now - q >= t.hung))
        .cloned();
    let retry = retry_loop(&p.calls);
    // A run in flight that is not hung (busy, printing, or its tree unreadable) is work, however long: never "nothing
    // to show". Its own deadline bounds it.
    let mut stale = None;
    if hung.is_none() && run.is_none() {
        let stretch = working_since(Path::new(&p.session_file));
        if stretch.is_some_and(|s| now - s >= t.progress) {
            let (artifact, by) = newest_artifact(deps, &p.row).await?;
            let since = artifact.max(stretch.unwrap_or(artifact));
            if now - since >= t.progress {
                stale = Some(NoProgress {
                    since,
                    by: if artifact >= since {
                        by
                    } else {
                        "its turn's start"
                    },
                });
            }
        }
    }
    Ok(Verdict {
        run: if hung.is_some() { None } else { run },
        hung,
        retry,
        stale,
    })
}

/// When `kind` was pushed for `mark`, if it was.
fn pushed_at(db: &Db, key: &str, kind: &str, mark: &str) -> Result<Option<f64>, Error> {
    Ok(db.conn().query_row(
        "SELECT MAX(ts) FROM supervisor_pushes WHERE workspace=? AND kind=? AND mark=?",
        [key, kind, mark],
        |r| r.get::<_, Option<f64>>(0),
    )?)
}

/// The stalled episode a push is about: what stalled (a ticket's slug, or a held review), the session it stalled in,
/// and the episode's `mark` (`<what>@<since>`), which a push is recorded under so it is told once.
struct Episode<'a> {
    slug: &'a str,
    session: &'a str,
    mark: &'a str,
}

/// What a push tells the main session: its kind (`stalled`, `stalled-again`), the notice's subject and body, and the
/// one line `supervisor_pushes` keeps of it.
struct Tell<'a> {
    kind: &'static str,
    subject: &'a str,
    body: &'a str,
    line: &'a str,
}

/// The push an episode is due, from when it was first pushed (`first`) and pushed again (`again`): `stalled` until
/// told, `stalled-again` once past `escalate` seconds after that, then none.
fn due_push(
    first: Option<f64>,
    again: Option<f64>,
    now: f64,
    escalate: f64,
) -> Option<&'static str> {
    match (first, again) {
        (None, _) => Some("stalled"),
        (Some(at), None) if now - at >= escalate => Some("stalled-again"),
        _ => None,
    }
}

/// When `mark` was pushed `stalled` and `stalled-again`, if it was.
fn pushes_of(deps: &StagnationDeps<'_>, mark: &str) -> Result<(Option<f64>, Option<f64>), Error> {
    let db = lock(deps.db);
    Ok((
        pushed_at(&db, deps.key, "stalled", mark)?,
        pushed_at(&db, deps.key, "stalled-again", mark)?,
    ))
}

/// Tell the main session, and record it so it is never told twice; a send that fails records nothing (next pass).
async fn notify_main(
    deps: &StagnationDeps<'_>,
    episode: &Episode<'_>,
    push: &Tell<'_>,
) -> Result<bool, Error> {
    let Episode {
        slug,
        session,
        mark,
    } = *episode;
    let Tell {
        kind,
        subject,
        body,
        line,
    } = *push;
    let main = main_name(&lock(deps.db), deps.key)?;
    let notice = Notice {
        tag: "supervisor",
        subject,
        from: OVERLORD,
        body,
    };
    if let Err(e) = tell(deps.notify, &main, &notice).await {
        tracing::info!(
            "stagnation {}: {slug} {kind} not told: {}",
            deps.key,
            e.message()
        );
        return Ok(false);
    }
    lock(deps.db).conn().execute(
        "INSERT INTO supervisor_pushes (workspace, kind, slug, session, mark, text, ts) VALUES (?, ?, ?, ?, ?, ?, ?)",
        rusqlite::params![deps.key, kind, slug, session, mark, line, deps.now],
    )?;
    Ok(true)
}

/// Open or rewrite `slug`'s `stagnant` alert with `line`, as of `since`; answers when its open episode began (`since`
/// for a new one).
fn open_stagnant_alert(
    deps: &StagnationDeps<'_>,
    slug: &str,
    since: f64,
    line: &str,
) -> Result<f64, Error> {
    let db = lock(deps.db);
    let fact = Fact {
        since,
        detail: line.to_owned(),
    };
    record_alert(
        &db,
        deps.key,
        slug,
        SubjectAlertKind::Stagnant,
        Some(&fact),
        deps.now,
        "",
    )?;
    set_open_detail(&db, deps.key, slug, SubjectAlertKind::Stagnant, line)?;
    Ok(open_since(&db, deps.key, slug, SubjectAlertKind::Stagnant)?.unwrap_or(since))
}

/// One working session's head ticket weighed: when it reads stalled, its `stagnant` alert opened or rewritten, its
/// slug added to `stalled`, and the main session told when a push is due. Answers `<kind> <slug>` when it told.
async fn weigh_one(
    deps: &StagnationDeps<'_>,
    thresholds: &Thresholds,
    p: &Pending,
    trees: &BTreeMap<u32, TreeReading>,
    stalled: &mut BTreeSet<String>,
) -> Result<Option<String>, Error> {
    let run = match (&p.run, deps.processes) {
        (Some((listed, call)), Some(dir)) => Some(read_run(
            dir,
            listed,
            call,
            trees.get(&listed.request.pid),
            deps.now,
        )),
        _ => None,
    };
    let verdict = assess(deps, thresholds, p, run).await?;
    if !verdict.any() {
        return Ok(None);
    }
    stalled.insert(p.row.slug.clone());
    let line = detail(&verdict, deps.now);
    let since = open_stagnant_alert(
        deps,
        &p.row.slug,
        verdict.since().unwrap_or(deps.now),
        &line,
    )?;
    let mark = format!("{}@{}", p.row.slug, when(since));
    let name = format!("{} {}", p.row.id.as_deref().unwrap_or("null"), p.row.slug);
    let (first, again) = pushes_of(deps, &mark)?;
    let text = body(&verdict, &p.row.session, &name, deps.now);
    let Some(kind) = due_push(first, again, deps.now, thresholds.escalate) else {
        return Ok(None);
    };
    let subject = if kind == "stalled" {
        format!("stalled: {name}")
    } else {
        format!("still stalled: {name}")
    };
    let episode = Episode {
        slug: &p.row.slug,
        session: &p.row.session,
        mark: &mark,
    };
    let push = Tell {
        kind,
        subject: &subject,
        body: &text,
        line: &line,
    };
    Ok(notify_main(deps, &episode, &push)
        .await?
        .then(|| format!("{kind} {}", p.row.slug)))
}

/// One pass: every working session's head ticket weighed, its `stagnant` alert opened, rewritten or cleared, and the
/// main session told of a new episode once and of one still open past the escalation once. Answers what it told, as
/// `<kind> <slug>`.
pub async fn check(deps: &StagnationDeps<'_>) -> Result<Vec<String>, Error> {
    let (thresholds, rows) = {
        let db = lock(deps.db);
        (Thresholds::of(&db, deps.key)?, rows(&db, deps.key)?)
    };
    let requests: Vec<Listed> = deps
        .processes
        .map_or_default(|dir| list_requests(dir).requests);
    let mut pending = Vec::new();
    for row in rows {
        if row.waiting || deps.observed.states.get(&row.session) != Some(&LiveState::Working) {
            continue;
        }
        let Some(session_file) = live_session_file_of(
            &lock(deps.db),
            deps.key,
            &row.session,
            &deps.observed.sessions,
        )?
        else {
            continue;
        };
        let calls = tool_calls(Path::new(&session_file));
        let run = calls
            .last()
            .filter(|c| c.result.is_none() && c.name == "run_process")
            .and_then(|c| request_of(&requests, &row.session, c).map(|l| (l.clone(), c.clone())));
        pending.push(Pending {
            row,
            calls,
            session_file,
            run,
        });
    }
    let roots: Vec<u32> = pending
        .iter()
        .filter_map(|p| p.run.as_ref().map(|(l, _)| l.request.pid))
        .collect();
    let trees = deps.trees.read(&roots);
    let mut stalled: BTreeSet<String> = BTreeSet::new();
    let mut told = Vec::new();
    for p in &pending {
        if let Some(said) = weigh_one(deps, &thresholds, p, &trees, &mut stalled).await? {
            told.push(said);
        }
    }
    clear_recovered(deps, &stalled)?;
    told.extend(check_held_reviews(deps, &thresholds).await?);
    Ok(told)
}

/// A standing session that holds a request and works on it past `reviewers.working-held-minutes`: the reviewer is
/// told to the main session once per held request, and once more past the escalation, like a stalled ticket. The pool
/// weighs it too, on the same setting (`reviewer::held`): a window after the report it is nudged to record its
/// verdict, and a window after that the review is taken back, so a long turn ends in a verdict either way. Answers
/// `<kind> <request>` per notice sent.
async fn check_held_reviews(
    deps: &StagnationDeps<'_>,
    thresholds: &Thresholds,
) -> Result<Vec<String>, Error> {
    // Each working reviewer's first-held request only: a request pinned to a busy reviewer is assigned at once but not
    // begun, so it is weighed from when the reviewer reached it (`first_held`), and only once it is the first.
    let held: Vec<(ReviewRequest, String, f64)> = {
        let db = lock(deps.db);
        let mut reviewers: Vec<String> = Vec::new();
        for r in open_requests(&db, deps.key)? {
            if let (RequestState::Assigned, Some(who)) = (r.state, r.reviewer)
                && !reviewers.contains(&who)
            {
                reviewers.push(who);
            }
        }
        let mut held = Vec::new();
        for who in reviewers {
            if let Some((request, since)) = first_held(&db, deps.key, &who)? {
                held.push((request, who, since));
            }
        }
        held
    };
    let mut told = Vec::new();
    for (request, reviewer, since) in held {
        if deps.observed.states.get(&reviewer) != Some(&LiveState::Working)
            || deps.now - since < thresholds.working_held
        {
            continue;
        }
        let what = describe_request(&request);
        let mark = format!("review:{}@{}", request.id, when(since));
        let (first, again) = pushes_of(deps, &mark)?;
        let Some(kind) = due_push(first, again, deps.now, thresholds.escalate) else {
            continue;
        };
        let subject = if kind == "stalled" {
            format!("stalled review: {what} held by {reviewer}")
        } else {
            format!("still stalled review: {what} held by {reviewer}")
        };
        let line = format!(
            "{reviewer} has worked on the review of {what} for {} with no verdict",
            mins(deps.now - since)
        );
        let text = format!(
            "**{reviewer}** has held the review of {what} since {} ({}) and is still working on it, past the {} \
             limit (`{WORKING_HELD_SETTING}`).\n\nThe supervisor does not nudge {reviewer}: it is mid-turn, and a \
             nudge costs it a model turn. The pool weighs the same setting and does: a reviewer still working on one \
             review past it is nudged to record its verdict, and a window later the review is taken back and handed \
             on. This notice is so you can look sooner if you want. If you message {reviewer} about a sub-agent it \
             runs, tell it to kill it (`proc://<name>/kill`) and post from what it has read; never \"abandon it\" or \
             \"stop waiting on it\", which leave it running.",
            when(since),
            mins(deps.now - since),
            mins(thresholds.working_held),
        );
        let episode = Episode {
            slug: &what,
            session: &reviewer,
            mark: &mark,
        };
        let push = Tell {
            kind,
            subject: &subject,
            body: &text,
            line: &line,
        };
        if notify_main(deps, &episode, &push).await? {
            told.push(format!("{kind} {what}"));
        }
    }
    Ok(told)
}

/// Clear every open `stagnant` row whose ticket no longer reads stalled (moved again, idle, closed): the chip goes,
/// and nobody is told.
fn clear_recovered(deps: &StagnationDeps<'_>, stalled: &BTreeSet<String>) -> Result<(), Error> {
    let db = lock(deps.db);
    let open: Vec<(String, bool)> = db
        .conn()
        .prepare(
            "SELECT a.slug, COALESCE(s.closed_ts IS NOT NULL, 1) FROM subject_alerts a
               LEFT JOIN subjects s ON s.workspace=a.workspace AND s.slug=a.slug
              WHERE a.workspace=? AND a.kind=? AND a.cleared_ts IS NULL",
        )?
        .query_map([deps.key, SubjectAlertKind::Stagnant.as_str()], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut by: BTreeMap<&str, &str> = BTreeMap::new();
    for (slug, closed) in &open {
        if !stalled.contains(slug) {
            by.insert(slug, if *closed { "closed" } else { "moving" });
        }
    }
    for (slug, why) in by {
        record_alert(
            &db,
            deps.key,
            slug,
            SubjectAlertKind::Stagnant,
            None,
            deps.now,
            why,
        )?;
        tracing::info!("stagnation {}: {slug} cleared ({why})", deps.key);
    }
    Ok(())
}
