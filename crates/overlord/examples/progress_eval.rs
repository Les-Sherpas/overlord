//! `cargo run --example progress_eval -- <fixtures.json> <candidate template | --shipped> [--model mimic/…] [--offline]
//! [--max-calibration 0.15]`: score a `watcher-state` instruction against the progress eval's fixtures and print its
//! table (`just progress-eval`).
//!
//! The candidate is a template's text (a file, or `--shipped` for the compiled default). With `--offline`, the answers
//! recorded in the fixture set's `baseline` block are scored instead: no model call, which is what CI runs.
//!
//! `--max-calibration` is the regression threshold: a score above it exits 1, so a change that makes the instruction
//! more optimistic than the last recorded one fails. `--json` writes the whole report instead of the table.

use std::path::Path;
use std::process::ExitCode;

use overlord::watcher::eval;
use overlord_core::{Env, Error};
use serde_json::Value;

const USAGE: &str = "usage: progress-eval <fixtures.json> <candidate template | --shipped> \
                    [--model mimic/…] [--offline] [--schema <file>] [--sample N] \
                    [--max-calibration 0.15] [--json]";

enum Candidate<'a> {
    Shipped,
    File(&'a str),
}

struct Options<'a> {
    fixtures: &'a str,
    candidate: Candidate<'a>,
    offline: bool,
    json: bool,
    schema: Option<&'a str>,
    model: &'a str,
    sample: usize,
    max_calibration: Option<f64>,
}

fn parse(argv: &[String]) -> Result<Options<'_>, Error> {
    let mut tokens = argv.iter().map(String::as_str);
    let mut fixtures = None;
    let mut file = None;
    let mut shipped = false;
    let mut offline = false;
    let mut json = false;
    let mut schema = None;
    let mut model = "mimic/claude-sonnet-5-5:low";
    let mut sample = 1;
    let mut max_calibration = None;
    while let Some(arg) = tokens.next() {
        let mut value = || {
            tokens
                .next()
                .filter(|value| !value.is_empty() && !value.starts_with("--"))
                .ok_or_else(|| Error::refused(format!("{arg} requires a value")))
        };
        match arg {
            "--offline" => offline = true,
            "--json" => json = true,
            "--shipped" if !shipped => shipped = true,
            "--shipped" => return Err(Error::refused("--shipped can only be used once")),
            "--model" => model = value()?,
            "--schema" => schema = Some(value()?),
            "--sample" => {
                sample = value()?
                    .parse::<usize>()
                    .map_err(|_| Error::refused("--sample takes a whole number"))?
                    .max(1);
            }
            "--max-calibration" => {
                max_calibration = Some(
                    value()?
                        .parse::<f64>()
                        .ok()
                        .filter(|limit| limit.is_finite())
                        .ok_or_else(|| Error::refused("--max-calibration takes a finite number"))?,
                );
            }
            flag if flag.starts_with("--") => {
                return Err(Error::refused(format!("unknown option {flag}")));
            }
            path if fixtures.is_none() => fixtures = Some(path),
            path if file.is_none() => file = Some(path),
            path => return Err(Error::refused(format!("unexpected argument {path}"))),
        }
    }
    let fixtures = fixtures.ok_or_else(|| Error::refused("name a fixture set"))?;
    let candidate = match (shipped, file) {
        (true, None) => Candidate::Shipped,
        (false, Some(path)) => Candidate::File(path),
        _ => {
            return Err(Error::refused(
                "name exactly one candidate template or --shipped",
            ));
        }
    };
    Ok(Options {
        fixtures,
        candidate,
        offline,
        json,
        schema,
        model,
        sample,
        max_calibration,
    })
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let options = match parse(&argv) {
        Ok(options) => options,
        Err(err) => {
            eprintln!("progress-eval: {err}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(&options) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("progress-eval: {err}");
            ExitCode::FAILURE
        }
    }
}

fn read(path: &str) -> Result<String, Error> {
    std::fs::read_to_string(path).map_err(|err| Error::io(Path::new(path), &err))
}

fn run(options: &Options<'_>) -> Result<ExitCode, Error> {
    let fixtures_path = options.fixtures;
    let document: Value = serde_json::from_str(&read(fixtures_path)?)
        .map_err(|err| Error::refused(format!("{fixtures_path}: {err}")))?;
    let fixtures: Vec<overlord::watcher::calibration::Fixture> =
        serde_json::from_value(document.get("fixtures").cloned().unwrap_or(Value::Null))
            .map_err(|err| Error::refused(format!("{fixtures_path} fixtures: {err}")))?;
    let fixtures: Vec<_> = fixtures.into_iter().step_by(options.sample).collect();
    let candidate = match options.candidate {
        Candidate::Shipped => overlord::prompts::def("watcher-state")?.default.to_owned(),
        Candidate::File(path) => read(path)?,
    };
    let report = if options.offline {
        let recorded = eval::recorded_from(
            document
                .get("baseline")
                .ok_or_else(|| Error::refused("the fixture set has no baseline block"))?,
        )?;
        eval::score_recorded(&candidate, &fixtures, &recorded)
    } else {
        let env = Env::process();
        let schema = match options.schema {
            Some(path) => {
                let value: Value = serde_json::from_str(&read(path)?)
                    .map_err(|err| Error::refused(format!("{path}: {err}")))?;
                overlord::watcher::state::strip_for_wire(&value)
            }
            None => overlord::watcher::state::wire_schema()?,
        };
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|err| Error::internal(format!("progress-eval: {err}")))?
            .block_on(eval::score(
                &candidate,
                &schema,
                &fixtures,
                options.model,
                &env,
            ))?
    };
    if options.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report)
                .map_err(|err| Error::internal(format!("progress-eval: {err}")))?
        );
    } else {
        print!("{}", report.table());
    }
    if let Some(limit) = options.max_calibration
        && report.calibration > limit
    {
        eprintln!(
            "progress-eval: calibration {} is over the {limit} threshold",
            report.calibration
        );
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::{Candidate, parse};

    #[test]
    fn flags_without_values_never_disable_the_threshold() {
        for args in [
            &["fixture.json", "--shipped", "--max-calibration"][..],
            &[
                "fixture.json",
                "--shipped",
                "--max-calibration",
                "--offline",
            ][..],
        ] {
            let args = args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
            assert!(
                matches!(parse(&args), Err(err) if err.to_string().contains("--max-calibration requires a value"))
            );
        }
    }

    #[test]
    fn flag_values_cannot_be_fixtures_or_candidates() {
        let args = ["--model", "mimic/fake", "fixture.json", "--offline"].map(str::to_owned);
        assert!(
            matches!(parse(&args), Err(err) if err.to_string().contains("exactly one candidate"))
        );
    }

    #[test]
    fn accepts_the_threshold_with_interleaved_options() {
        let args = [
            "--max-calibration",
            "0.15",
            "fixture.json",
            "--sample",
            "2",
            "candidate.toml",
            "--offline",
        ]
        .map(str::to_owned);
        let options = parse(&args).unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(options.fixtures, "fixture.json");
        assert!(matches!(
            options.candidate,
            Candidate::File("candidate.toml")
        ));
        assert_eq!(options.max_calibration, Some(0.15));
        assert_eq!(options.sample, 2);
        assert!(options.offline);
    }
}
