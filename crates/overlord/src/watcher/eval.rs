//! The progress instruction's eval (`docs/reports/progress-calibration.md`, `just progress-eval`): replay a candidate
//! `watcher-state` template against the committed fixtures and score how honest its answers are.
//!
//! A fixture is a closed ticket's context at one tick — the stored state, the turns window, the instant — with what the
//! ticket's truth turned out to be: the share of its wall clock still ahead and the minutes left. The eval fills the
//! candidate template with those blocks and asks the model through Mimic, in this process, exactly as the watcher does
//! (`watcher::call`), and parses the answer with the same `state::parse`. It then measures the two things the plateau
//! showed:
//!
//! - **calibration**: the mean of `|(1 − progress) − actual_remaining|`, the claimed remainder against the real one.
//!   Lower is better; the instruction measured on 2026-12-08 scored 0.287 on this workspace's closed tickets.
//! - **plateau**: the mean of `1 − actual_remaining` over the answers claiming 90% or more: the share of a ticket's wall
//!   clock those claims put behind "almost done", 0 for an instruction that never claims that early.
//!
//! No live session is involved: the fixtures are recorded context, and the only network call is one model call per
//! fixture through Mimic. `--offline` scores the answers stored in the fixtures' `baseline` block instead, so a CI run
//! needs no model.

use std::collections::BTreeMap;
use std::sync::Arc;

use overlord_core::Error;
use overlord_core::http::HttpClient;
use serde::Serialize;
use serde_json::Value;

use super::calibration::{Fixture, count_f64};
use super::call;

/// One fixture's score.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Scored {
    pub id: String,
    /// What the answer claimed (0–1).
    pub progress: f64,
    /// What was really left (0–1).
    pub actual_remaining: f64,
    /// The minutes really left.
    pub actual_minutes_left: f64,
    /// `|(1 − progress) − actual_remaining|`.
    pub error: f64,
    /// `1 − actual_remaining` when the answer claims ≥ 90%, else 0.
    pub plateau: f64,
    /// The minutes left the answer claimed, when the instruction asks for them.
    pub remaining_minutes: Option<f64>,
}

/// One candidate instruction's whole score.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// The candidate's first line, so the table says which instruction it scored.
    pub candidate: String,
    /// The model the answers came from (`mimic/…`), or `recorded` for `--offline`.
    pub model: String,
    pub n: usize,
    /// Mean [`Scored::error`].
    pub calibration: f64,
    /// Mean [`Scored::plateau`].
    pub plateau: f64,
    /// The mean error of the claimed minutes against the truth, over the answers that carried one.
    pub minutes_error: Option<f64>,
    pub per_fixture: Vec<Scored>,
}

impl Report {
    /// The score card: one line per fixture, then the means. What `just progress-eval` prints.
    pub fn table(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        let _ = writeln!(
            out,
            "candidate: {}\nmodel: {} · {} fixtures",
            self.candidate, self.model, self.n
        );
        let _ = writeln!(
            out,
            "{:<44} {:>7} {:>7} {:>7} {:>7} {:>8}",
            "fixture", "claim", "truth", "error", "90+", "min left"
        );
        for f in &self.per_fixture {
            let _ = writeln!(
                out,
                "{:<44} {:>6.0}% {:>6.0}% {:>7.2} {:>7.2} {:>8}",
                f.id,
                f.progress * 100.0,
                (1.0 - f.actual_remaining) * 100.0,
                f.error,
                f.plateau,
                f.remaining_minutes
                    .map_or_else(|| "—".to_owned(), |m| format!("{m:.0}m")),
            );
        }
        let _ = writeln!(
            out,
            "{:<44} {:>7} {:>7} {:>7.2} {:>7.2} {:>8}",
            "mean",
            "",
            "",
            self.calibration,
            self.plateau,
            self.minutes_error
                .map_or_else(|| "—".to_owned(), |m| format!("±{m:.0}m")),
        );
        out
    }
}

/// How many model calls one run keeps in flight: Mimic's per-key limits are far above it.
pub const CONCURRENCY: usize = 8;

/// Score `candidate` (a `watcher-state` template's text) on every fixture: one model call each through Mimic, at most
/// [`CONCURRENCY`] in flight. A fixture whose call or answer fails is an error naming it, never a silent gap in the mean.
///
/// `schema` is the state schema the candidate answers against: the shipped one (`state::wire_schema`), or the one the
/// candidate shipped with, so an old instruction is not graded through field descriptions written for the new one.
pub async fn score(
    candidate: &str,
    schema: &Value,
    fixtures: &[Fixture],
    model: &str,
    env: &overlord_core::Env,
) -> Result<Report, Error> {
    let target = call::target(model)?;
    let http: Arc<dyn call::Transport> = Arc::new(HttpClient::new(env)?);
    let mut scored = Vec::with_capacity(fixtures.len());
    for chunk in fixtures.chunks(CONCURRENCY) {
        let mut calls = Vec::with_capacity(chunk.len());
        for fixture in chunk {
            let prompt =
                super::run::prompt_text(candidate, &fixture.previous, &fixture.turns, fixture.now)
                    .ok_or_else(|| Error::internal("the candidate template does not render"))?;
            calls.push((target.clone(), prompt));
        }
        let answers = futures_util::future::join_all(calls.iter().map(|(target, prompt)| {
            call::call(
                target,
                prompt,
                schema,
                &http,
                env,
                super::run::MODEL_TIMEOUT,
            )
        }))
        .await;
        for (fixture, answer) in chunk.iter().zip(answers) {
            let value = answer
                .map_err(|err| Error::refused(format!("{}: {}", fixture.id, err.message())))?;
            let (progress, minutes) = answer_of(&fixture.id, &value)?;
            scored.push(scored_row(fixture, progress, minutes));
        }
    }
    Ok(summarize(candidate, model, scored))
}

/// The two numbers a score reads from an answer: `progress` (a number in 0..=1, required) and `remaining_minutes` (a
/// number at least 0, absent from an old instruction's answer). The rest of the state is the watcher's to validate
/// (`state::parse`), not the eval's.
fn answer_of(id: &str, value: &Value) -> Result<(f64, Option<f64>), Error> {
    let progress = value
        .get("progress")
        .and_then(Value::as_f64)
        .filter(|p| (0.0..=1.0).contains(p))
        .ok_or_else(|| Error::refused(format!("{id}: the answer has no progress in 0..=1")))?;
    let minutes = value
        .get("remaining_minutes")
        .and_then(Value::as_f64)
        .filter(|m| m.is_finite() && *m >= 0.0);
    Ok((progress, minutes))
}

/// Score answers recorded in a fixture set's `baseline` block, no model call: what CI runs.
pub fn score_recorded(
    candidate: &str,
    fixtures: &[Fixture],
    answers: &BTreeMap<String, Recorded>,
) -> Report {
    let scored = fixtures
        .iter()
        .filter_map(|f| {
            let recorded = answers.get(&f.id)?;
            Some(scored_row(f, recorded.progress, recorded.remaining_minutes))
        })
        .collect();
    summarize(candidate, "recorded", scored)
}

/// The `progress` and `remaining_minutes` a baseline answer holds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, serde::Deserialize)]
pub struct Recorded {
    pub progress: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining_minutes: Option<f64>,
}

/// The fixtures' `baseline` block (`{"id": {"progress", "remaining_minutes"}}`), parsed.
pub fn recorded_from(value: &Value) -> Result<BTreeMap<String, Recorded>, Error> {
    serde_json::from_value(value.clone())
        .map_err(|err| Error::refused(format!("the fixtures' baseline block: {err}")))
}

fn scored_row(fixture: &Fixture, progress: f64, remaining_minutes: Option<f64>) -> Scored {
    Scored {
        id: fixture.id.clone(),
        progress,
        actual_remaining: fixture.actual_remaining,
        actual_minutes_left: fixture.actual_minutes_left,
        error: ((1.0 - progress) - fixture.actual_remaining).abs(),
        plateau: if progress >= 0.9 {
            1.0 - fixture.actual_remaining
        } else {
            0.0
        },
        remaining_minutes,
    }
}

/// The means over `per_fixture`; every scored fixture counts, none is withheld to make a mean look better.
fn summarize(candidate: &str, model: &str, per_fixture: Vec<Scored>) -> Report {
    let n = per_fixture.len();
    let mean = |pick: &dyn Fn(&Scored) -> f64| {
        if n == 0 {
            return 0.0;
        }
        let count = count_f64(n);
        per_fixture.iter().map(pick).sum::<f64>() / count
    };
    let minutes: Vec<f64> = per_fixture
        .iter()
        .filter_map(|f| Some((f.remaining_minutes? - f.actual_minutes_left).abs()))
        .collect();
    let minutes_error = if minutes.is_empty() {
        None
    } else {
        let count = count_f64(minutes.len());
        Some(minutes.iter().sum::<f64>() / count)
    };
    Report {
        candidate: first_line(candidate),
        model: model.to_owned(),
        n,
        calibration: mean(&|f| f.error),
        plateau: mean(&|f| f.plateau),
        minutes_error,
        per_fixture,
    }
}

/// A candidate's first non-empty line, cut to 72 characters.
fn first_line(candidate: &str) -> String {
    let first = candidate
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("");
    first.trim().chars().take(72).collect()
}
