//! `cargo run --example progress-fixtures -- <db copy> <workspace key> <out dir>`: the progress eval's fixture set
//! (`target/progress-calibration/fixtures.json` through `just progress-extract`; the committed set is synthetic).
//!
//! Read-only on a copy of the db. One fixture per sampled watcher tick of every closed ticket whose session file is still
//! readable, each carrying the exact blocks the watcher had (the stored state, the turns window, the instant) and the
//! ticket's truth (the share of its wall clock still ahead, the minutes left). The candidate instruction is filled in at
//! score time (`progress-eval`), so the file stays valid as the instruction changes.
//!
//! Anonymised before it is written: the slug becomes its index, the session name and model id are dropped, and every
//! absolute path in the turns (a worktree, a home) is cut to its last component. Nothing else is touched: the turns are
//! what the model read.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::process::ExitCode;

use overlord::watcher::calibration::{self, Fixture};
use overlord_core::Env;
use overlord_db::Db;
use serde_json::json;

/// Fixtures per ticket: enough to see the curve, few enough that a full run stays a few minutes of model calls.
const PER_TICKET: usize = 3;
/// The newest lines a fixture keeps: the instruction's judgement rests on where the work stands, not on a transcript.
const KEEP_LINES: usize = 60;
/// The longest a kept line is, by role: a tool's output is the bulk, and the verdict never reads its tail.
const LINE_MAX: usize = 240;

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let [path, key, out] = argv.as_slice() else {
        eprintln!("usage: progress-fixtures <db copy> <workspace key> <out dir>");
        return ExitCode::from(2);
    };
    match run(path, key, out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("progress-fixtures: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(path: &str, key: &str, out: &str) -> Result<(), overlord_core::Error> {
    let env = Env::for_tests();
    let db = Db::open(std::path::Path::new(path), &env)?;
    let tickets = calibration::tickets(&db, key)?;
    let mut fixtures: Vec<Fixture> = Vec::new();
    let mut baseline = BTreeMap::new();
    let mut no_session = 0_usize;
    for (n, ticket) in tickets.iter().enumerate() {
        let Some(file) = session_file(&db, key, &ticket.slug)? else {
            no_session += 1;
            continue;
        };
        let started = ticket.milestones.start.unwrap_or(ticket.created);
        let Some(turns) = calibration::fixture_lines(&file, started) else {
            no_session += 1;
            continue;
        };
        for mut fixture in calibration::fixtures(ticket, &turns, PER_TICKET) {
            let index = format!("t{n}");
            fixture.id = fixture.id.replacen(&ticket.slug, &index, 1);
            fixture.turns = shrink(&anonymise(&fixture.turns));
            baseline.insert(
                fixture.id.clone(),
                json!({
                    "progress": claimed_at(ticket, fixture.now),
                    "remaining_minutes": null,
                }),
            );
            fixtures.push(fixture);
        }
    }
    let document = json!({
        "workspace": "anonymised",
        "fixtures": fixtures,
        "baseline": baseline,
    });
    std::fs::create_dir_all(out)
        .map_err(|err| overlord_core::Error::io(std::path::Path::new(out), &err))?;
    let file = std::path::Path::new(out).join("fixtures.json");
    std::fs::write(
        &file,
        serde_json::to_string_pretty(&document)
            .map_err(|err| overlord_core::Error::internal(format!("progress-fixtures: {err}")))?,
    )
    .map_err(|err| overlord_core::Error::io(&file, &err))?;
    eprintln!(
        "progress-fixtures: {} fixtures from {} tickets ({no_session} without a readable session file) → {}",
        fixtures.len(),
        tickets.len(),
        file.display()
    );
    Ok(())
}

/// The session file the ticket's session ran in, when the db still names one.
fn session_file(db: &Db, key: &str, slug: &str) -> Result<Option<String>, overlord_core::Error> {
    use rusqlite::OptionalExtension as _;
    Ok(db
        .conn()
        .query_row(
            "SELECT ss.session_file FROM subjects s
               JOIN sessions ss ON ss.workspace=s.workspace AND ss.name=s.session
              WHERE s.workspace=?1 AND s.slug=?2",
            [key, slug],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten())
}

/// The progress the watcher actually claimed at `t`: the last point at or before it.
fn claimed_at(ticket: &calibration::Ticket, t: f64) -> f64 {
    ticket
        .points
        .iter()
        .rfind(|p| p.t <= t)
        .map_or(0.0, |p| p.progress)
}

/// The newest [`KEEP_LINES`] lines, each cut to [`LINE_MAX`] characters, with a marker for what was left out.
fn shrink(turns: &str) -> String {
    let lines: Vec<&str> = turns.lines().collect();
    let start = lines.len().saturating_sub(KEEP_LINES);
    let mut out = String::new();
    if start > 0 {
        let _ = writeln!(out, "[… {start} earlier entries omitted]");
    }
    for line in lines.iter().skip(start) {
        let cut: String = line.chars().take(LINE_MAX).collect();
        out.push_str(&cut);
        out.push('\n');
    }
    out
}

/// A worktree or home path in the turns, cut to its last component so no owner, machine or branch name lands in git.
fn anonymise(turns: &str) -> String {
    let mut out = String::with_capacity(turns.len());
    for word in turns.split_inclusive([' ', '\n']) {
        let (path, tail) = word
            .find("/Users/")
            .map_or((word, ""), |at| word.split_at(at));
        out.push_str(path);
        if tail.is_empty() {
            continue;
        }
        let end = tail.find([' ', '\n', '"', '\'']).unwrap_or(tail.len());
        let (path, rest) = tail.split_at(end);
        let last = path.rsplit('/').next().unwrap_or(path);
        out.push_str("/home/user/");
        out.push_str(last);
        out.push_str(rest);
    }
    out
}
