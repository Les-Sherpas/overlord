//! `cargo run --example progress-extract -- <db copy> <workspace key>`: the progress calibration's table, as JSON on
//! stdout (`docs/reports/progress-calibration/`, `just progress-extract`).
//!
//! Read-only: `Db::open_read_only`, no write path at all. Every ticket's row is `watcher::calibration::Ticket`: its
//! (t, progress) series, the timestamps of the facts that end its work, and its phases. The summary the report quotes is
//! the same code's (`calibration`), so the document and the tool cannot disagree.

use std::process::ExitCode;

use overlord::watcher::calibration::{calibration, mae_remaining, spread, tickets};
use overlord_core::Env;
use overlord_db::Db;
use serde_json::json;

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let [path, key] = argv.as_slice() else {
        eprintln!("usage: progress-extract <db copy> <workspace key>");
        return ExitCode::from(2);
    };
    match run(path, key) {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("progress-extract: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(path: &str, key: &str) -> Result<String, overlord_core::Error> {
    let env = Env::for_tests();
    // A copy, never the live db: `Db::open` refuses the live state dir and migrates the copy to this tree's schema, so
    // an extraction run after a migration still reads.
    let db = Db::open(std::path::Path::new(path), &env)?;
    let tickets = tickets(&db, key)?;
    let after90: Vec<f64> = tickets.iter().map(|t| t.share_after(0.9)).collect();
    let elapsed90: Vec<f64> = tickets.iter().filter_map(|t| t.elapsed_at(0.9)).collect();
    let at_pr: Vec<f64> = tickets
        .iter()
        .filter_map(|t| t.elapsed_at_milestone(t.milestones.pr))
        .collect();
    let at_review: Vec<f64> = tickets
        .iter()
        .filter_map(|t| t.elapsed_at_milestone(t.milestones.reviewed))
        .collect();
    let at_call: Vec<f64> = tickets
        .iter()
        .filter_map(|t| t.elapsed_at_milestone(t.milestones.called))
        .collect();
    let at_merge: Vec<f64> = tickets
        .iter()
        .filter_map(|t| t.elapsed_at_milestone(t.milestones.merged))
        .collect();
    let durations: Vec<f64> = tickets.iter().map(|t| t.duration).collect();
    let buckets = calibration(&tickets);
    let text = json!({
        "workspace": key,
        "tickets": tickets,
        "summary": {
            "tickets": tickets.len(),
            "durations": spread(&durations),
            "share_of_duration_at_or_above_90": spread(&after90),
            "elapsed_share_at_first_90_claim": spread(&elapsed90),
            "elapsed_share_at_pull_request": spread(&at_pr),
            "elapsed_share_at_review_approved": spread(&at_review),
            "elapsed_share_at_merge_called": spread(&at_call),
            "elapsed_share_at_merged": spread(&at_merge),
            "calibration": buckets,
            "mae_remaining": mae_remaining(&tickets),
        },
    });
    serde_json::to_string_pretty(&text)
        .map_err(|err| overlord_core::Error::internal(format!("progress-extract: {err}")))
}
