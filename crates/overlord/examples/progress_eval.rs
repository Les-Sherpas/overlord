//! `cargo run --example progress-eval -- <fixtures.json> <candidate template | --shipped> [--model mimic/…] [--offline]
//! [--max-calibration 0.15]`: score a `watcher-state` instruction against the progress eval's fixtures and print its
//! table (`just progress-eval`).
//!
//! The candidate is a template's text (a file, or `--shipped` for the compiled default). With `--offline`, the answers
//! recorded in the fixture set's `baseline` block are scored instead: no model call, which is what CI runs.
//!
//! `--max-calibration` is the regression threshold: a score above it exits 1, so a change that makes the instruction
//! more optimistic than the last recorded one fails. `--json` writes the whole [`Report`] instead of the table.

use std::process::ExitCode;

use overlord::watcher::eval;
use overlord_core::Env;
use serde_json::Value;

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    match run(&argv) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("progress-eval: {err}");
            ExitCode::FAILURE
        }
    }
}

fn flag(argv: &[String], name: &str) -> Option<String> {
    let at = argv.iter().position(|a| a == name)?;
    argv.get(at + 1).cloned()
}

fn run(argv: &[String]) -> Result<ExitCode, overlord_core::Error> {
    let positional: Vec<&String> = argv.iter().filter(|a| !a.starts_with("--")).collect();
    let Some(fixtures_path) = positional.first() else {
        eprintln!(
            "usage: progress-eval <fixtures.json> <candidate template | --shipped> [--model mimic/…] [--offline] \
             [--schema <file>] [--sample N] [--max-calibration 0.15] [--json]"
        );
        return Ok(ExitCode::from(2));
    };
    let document: Value = serde_json::from_str(
        &std::fs::read_to_string(fixtures_path)
            .map_err(|err| overlord_core::Error::io(std::path::Path::new(fixtures_path), &err))?,
    )
    .map_err(|err| overlord_core::Error::refused(format!("{fixtures_path}: {err}")))?;
    let fixtures: Vec<overlord::watcher::calibration::Fixture> = serde_json::from_value(
        document.get("fixtures").cloned().unwrap_or(Value::Null),
    )
    .map_err(|err| overlord_core::Error::refused(format!("{fixtures_path} fixtures: {err}")))?;
    let sample: usize = flag(argv, "--sample")
        .map(|n| n.parse())
        .transpose()
        .map_err(|_| overlord_core::Error::refused("--sample takes a whole number"))?
        .unwrap_or(1)
        .max(1);
    let fixtures: Vec<_> = fixtures.into_iter().step_by(sample).collect();
    let offline = argv.iter().any(|a| a == "--offline");
    let candidate = if argv.iter().any(|a| a == "--shipped") {
        overlord::prompts::def("watcher-state")?.default.to_owned()
    } else {
        let Some(path) = positional.get(1) else {
            return Err(overlord_core::Error::refused(
                "name a candidate template, or --shipped for the compiled default",
            ));
        };
        std::fs::read_to_string(path.as_str())
            .map_err(|err| overlord_core::Error::io(std::path::Path::new(path.as_str()), &err))?
    };
    let report = if offline {
        let recorded = eval::recorded_from(document.get("baseline").ok_or_else(|| {
            overlord_core::Error::refused("the fixture set has no baseline block")
        })?)?;
        eval::score_recorded(&candidate, &fixtures, &recorded)
    } else {
        let model =
            flag(argv, "--model").unwrap_or_else(|| "mimic/claude-sonnet-5-5:low".to_owned());
        let env = Env::process();
        let schema = match flag(argv, "--schema") {
            Some(path) => {
                let text = std::fs::read_to_string(&path)
                    .map_err(|err| overlord_core::Error::io(std::path::Path::new(&path), &err))?;
                let value: Value = serde_json::from_str(&text)
                    .map_err(|err| overlord_core::Error::refused(format!("{path}: {err}")))?;
                overlord::watcher::state::strip_for_wire(&value)
            }
            None => overlord::watcher::state::wire_schema()?,
        };
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|err| overlord_core::Error::internal(format!("progress-eval: {err}")))?
            .block_on(eval::score(&candidate, &schema, &fixtures, &model, &env))?
    };
    if argv.iter().any(|a| a == "--json") {
        println!(
            "{}",
            serde_json::to_string_pretty(&report)
                .map_err(|err| overlord_core::Error::internal(format!("progress-eval: {err}")))?
        );
    } else {
        print!("{}", report.table());
    }
    if let Some(limit) = flag(argv, "--max-calibration") {
        let limit: f64 = limit
            .parse()
            .map_err(|_| overlord_core::Error::refused("--max-calibration takes a number"))?;
        if report.calibration > limit {
            eprintln!(
                "progress-eval: calibration {} is over the {limit} threshold",
                report.calibration
            );
            return Ok(ExitCode::FAILURE);
        }
    }
    Ok(ExitCode::SUCCESS)
}
