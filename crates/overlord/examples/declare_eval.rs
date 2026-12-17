//! `declare_eval <fixtures.json> [--offline] [--model mimic/…] [--sample N] [--json] [--max-drop D]`: score the builder
//! brief and the declaration tools against the declaration eval's fixtures and print the confusion matrix
//! (`just declare-eval`, docs/reports/declare-eval/README.md).
//!
//! With `--offline`, the answers recorded in the fixture set's `baseline` block are scored instead: no model call, which
//! is what CI runs. An empty baseline prints "no baseline" and exits 0 once the fixtures themselves are valid.
//!
//! `--max-drop` is the regression gate: a group whose share of right answers fell below the baseline's by more than D
//! (default 0) exits 1. Exit 2 is a usage error, like `progress_eval`.

use std::process::ExitCode;

use overlord::idleness::eval::{self, Baseline};
use overlord_core::Env;
use serde_json::Value;

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    match run(&argv) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("declare-eval: {err}");
            ExitCode::FAILURE
        }
    }
}

fn flag(argv: &[String], name: &str) -> Option<String> {
    let at = argv.iter().position(|a| a == name)?;
    argv.get(at + 1).cloned()
}

/// A flag's number; absent is `default`, and anything but a number is refused naming the flag.
fn number<T: std::str::FromStr>(
    argv: &[String],
    name: &str,
    default: T,
) -> Result<T, overlord_core::Error> {
    flag(argv, name)
        .map(|n| n.parse())
        .transpose()
        .map_err(|_| overlord_core::Error::refused(format!("{name} takes a number")))
        .map(|n| n.unwrap_or(default))
}

/// The options the example takes, each written `--flag value` (a switch alone).
const FLAGS: [&str; 5] = ["--offline", "--json", "--model", "--sample", "--max-drop"];

fn run(argv: &[String]) -> Result<ExitCode, overlord_core::Error> {
    // A positional is an argument that is not a flag or a flag's value.
    let values: Vec<&String> = ["--model", "--sample", "--max-drop"]
        .iter()
        .filter_map(|name| {
            argv.iter()
                .position(|a| a == name)
                .and_then(|at| argv.get(at + 1))
        })
        .collect();
    let positional: Vec<&String> = argv
        .iter()
        .filter(|a| !a.starts_with("--") && !values.contains(a))
        .collect();
    let unknown = argv
        .iter()
        .find(|a| a.starts_with("--") && !FLAGS.contains(&a.as_str()));
    let Some(fixtures_path) = positional.first().filter(|_| unknown.is_none()) else {
        if let Some(unknown) = unknown {
            eprintln!("declare_eval: unknown option {unknown} (write `--flag value`)");
        }
        eprintln!(
            "usage: declare_eval <fixtures.json> [--offline] [--model mimic/…] [--sample N] [--json] [--max-drop D]"
        );
        return Ok(ExitCode::from(2));
    };
    let document: Value = serde_json::from_str(
        &std::fs::read_to_string(fixtures_path)
            .map_err(|err| overlord_core::Error::io(std::path::Path::new(fixtures_path), &err))?,
    )
    .map_err(|err| overlord_core::Error::refused(format!("{fixtures_path}: {err}")))?;
    let fixtures = eval::load_fixtures(&document)?;
    let baseline = Baseline::from_document(&document)?;
    let sample: usize = number(argv, "--sample", 1)?;
    let max_drop: f64 = number(argv, "--max-drop", 0.0)?;
    let fixtures: Vec<_> = fixtures.into_iter().step_by(sample.max(1)).collect();
    let offline = argv.iter().any(|a| a == "--offline");
    let report = if offline {
        if baseline.is_empty() {
            println!(
                "declare-eval: {} fixtures valid; no baseline",
                fixtures.len()
            );
            return Ok(ExitCode::SUCCESS);
        }
        let missing = eval::unanswered(&fixtures, &baseline.answers);
        if !missing.is_empty() {
            return Err(overlord_core::Error::refused(format!(
                "the baseline holds no answer for {}: record a baseline over the whole set",
                missing.join(", ")
            )));
        }
        eval::score_recorded(&fixtures, &baseline.answers)
    } else {
        let model = flag(argv, "--model").unwrap_or_else(|| eval::DEFAULT_MODEL.to_owned());
        let env = Env::process();
        let system = eval::builder_prompt()?;
        let tools = eval::builder_tools(&env)?;
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|err| overlord_core::Error::internal(format!("declare-eval: {err}")))?
            .block_on(eval::score(&fixtures, &model, &system, &tools, &env))?
    };
    if argv.iter().any(|a| a == "--json") {
        println!(
            "{}",
            serde_json::to_string_pretty(&report)
                .map_err(|err| overlord_core::Error::internal(format!("declare-eval: {err}")))?
        );
    } else {
        print!("{}", report.table());
    }
    let dropped = eval::drops(&report, &baseline, max_drop);
    for drop in &dropped {
        eprintln!(
            "declare-eval: group {} fell from {:.0}% to {:.0}% (allowed drop {:.0}%)",
            drop.group,
            drop.was * 100.0,
            drop.now * 100.0,
            max_drop * 100.0
        );
    }
    Ok(if dropped.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
