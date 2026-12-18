//! The user's ticket state (`TicketState`): the JSON a watcher writes after reading the turns since its last run. The text
//! in `state.schema.json` is the user's: a test pins its digest, so an edit lands only with its re-pinned digest, and every
//! model output is validated against its rules here (the `allOf`/`$data` branch the user dropped in mail 899 is gone from
//! the text). The state carries no status: a ticket's status is derived from overlord's own facts, never from the model.
//! The wire copy strips the keywords a provider's forced-tool schema may reject (`$schema`, `format`, `minLength`,
//! `maxLength`, `pattern`, `minimum`, `maximum`).

use overlord_core::Error;
use overlord_core::call_markup;
use overlord_core::state::iso;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The user's schema, byte for byte (`state.schema.json` next to this file); never edited in code.
pub const STATE_SCHEMA: &str = include_str!("state.schema.json");

/// One ticket's JSON state, as stored and as `subject show` prints it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TicketState {
    /// Stamped by overlordd (`now`), never taken from the model.
    pub updated_at: String,
    pub summary: String,
    /// The share of the whole delivery done, the review, rebase and merge included; cut to the band overlord's
    /// milestones allow (`super::progress`).
    pub progress: f64,
    /// What is left, in a few words, review and merge named when they are still ahead. Empty in a state stored before
    /// the field.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub remaining: String,
    /// How many more minutes the whole remainder takes, review, rebase and merge included. `None` in a state stored
    /// before the field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub remaining_minutes: Option<f64>,
    pub confidence: Confidence,
}

/// How sure the model is of the state it wrote, and why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Confidence {
    pub value: f64,
    pub reason: String,
}

/// The user's schema as JSON (its text is pinned by a test, so a parse failure is a build bug surfaced here).
pub fn schema() -> Result<Value, Error> {
    serde_json::from_str(STATE_SCHEMA)
        .map_err(|err| Error::internal(format!("state.schema.json: {err}")))
}

/// The schema sent on the wire: the user's, with the keywords a provider's forced-tool schema may reject stripped, and no
/// `$data` anywhere (an ajv extension; the schema carries no `allOf`).
pub fn wire_schema() -> Result<Value, Error> {
    Ok(strip(&schema()?))
}

/// `strip` removes `$schema` and, from every object below it, the validation keywords the user's text uses; descriptions,
/// `type`s and `additionalProperties` stay.
/// [`wire_schema`] over any schema text: what the eval sends an old instruction's own schema through.
pub fn strip_for_wire(value: &Value) -> Value {
    strip(value)
}

fn strip(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (key, inner) in map {
                if matches!(
                    key.as_str(),
                    "$schema"
                        | "format"
                        | "minLength"
                        | "maxLength"
                        | "pattern"
                        | "minimum"
                        | "maximum"
                ) {
                    continue;
                }
                out.insert(key.clone(), strip(inner));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(strip).collect()),
        other => other.clone(),
    }
}

/// Validate one model output against the user's rules and stamp what overlordd owns: `updated_at` is `now`, the model's
/// value discarded. Call markup a model leaked into `summary`, `remaining` or `confidence.reason` is cut off at its first
/// marker for ticket `slug`; a text that was only markup is empty, so refused like an empty one. Every skip and rejection
/// returns `Err`; nothing is written.
pub fn parse(slug: &str, value: Value, now: f64) -> Result<TicketState, Error> {
    let mut state: TicketState = serde_json::from_value(value)
        .map_err(|err| Error::refused(format!("watcher output: {err}")))?;
    state.remaining = scrub(slug, "remaining", state.remaining);
    state.summary = scrub(slug, "summary", state.summary);
    state.confidence.reason = scrub(slug, "confidence.reason", state.confidence.reason);
    if state.summary.is_empty() {
        return Err(Error::refused("watcher output: empty summary"));
    }
    if state.remaining.is_empty() {
        return Err(Error::refused(
            "watcher output: empty remaining, what is still to do",
        ));
    }
    if !(0.0..=1.0).contains(&state.progress) {
        return Err(Error::refused("watcher output: progress outside 0..=1"));
    }
    if state
        .remaining_minutes
        .is_none_or(|m| !m.is_finite() || m < 0.0)
    {
        return Err(Error::refused(
            "watcher output: remaining_minutes must be a number of minutes, at least 0",
        ));
    }
    if !(0.0..=1.0).contains(&state.confidence.value) {
        return Err(Error::refused("watcher output: confidence outside 0..=1"));
    }
    if state.confidence.reason.is_empty() {
        return Err(Error::refused("watcher output: empty confidence reason"));
    }
    state.updated_at = iso(Some(now))
        .ok_or_else(|| Error::refused(format!("watcher: no ISO instant for {now}")))?;
    Ok(state)
}

/// `text` without the call markup a model leaked into it (`call_markup::cut`): the prose before the first marker. The
/// cut is logged with the ticket's slug, so the leak rate shows up; text with no marker is returned as it is.
fn scrub(slug: &str, field: &str, text: String) -> String {
    match call_markup::cut(&text) {
        Some(head) => {
            tracing::warn!("watchers: {slug}: call markup cut from {field}");
            head.to_owned()
        }
        None => text,
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::cast_precision_loss,
        clippy::as_conversions
    )]
    use super::*;
    use crate::swarm::rules::digest;
    use serde_json::json;

    /// The digest `state.schema.json` must keep: the test refuses a text edit nobody re-pinned.
    const STATE_SCHEMA_DIGEST: &str =
        "da277e7122ef2c04627f4937ec1f42f7cabfe2c8677aa8b4f439df3d8e540e63";

    /// A valid model output; tests override the fields they exercise.
    fn output() -> Value {
        json!({
            "updated_at": "1999-01-01T00:00:00Z",
            "summary": "Built the watchers.",
            "progress": 0.5,
            "remaining": "the review and the merge",
            "remaining_minutes": 25,
            "confidence": {"value": 0.8, "reason": "The turn read cleanly."},
        })
    }

    #[test]
    fn the_schema_text_matches_the_pinned_digest() {
        assert_eq!(digest(STATE_SCHEMA), STATE_SCHEMA_DIGEST);
        assert!(!STATE_SCHEMA.contains("allOf"));
        assert!(!STATE_SCHEMA.contains("$data"));
    }

    #[test]
    fn wire_schema_drops_the_keywords_a_provider_may_reject() {
        let wire = wire_schema().unwrap();
        let text = wire.to_string();
        for keyword in [
            "$schema",
            "format",
            "minLength",
            "maxLength",
            "pattern",
            "minimum",
            "maximum",
        ] {
            assert!(!text.contains(&format!("\"{keyword}\"")), "{keyword} stays");
        }
        assert_eq!(wire["additionalProperties"], json!(false));
        assert_eq!(wire["properties"]["summary"]["type"], json!("string"));
        assert_eq!(
            wire["properties"]["confidence"]["additionalProperties"],
            json!(false)
        );
        assert_eq!(
            wire["properties"]["confidence"]["properties"]["value"]["type"],
            json!("number")
        );
    }

    #[test]
    fn valid_output_is_accepted_and_stamped() {
        let parsed = parse("t", output(), 1_764_601_442.0).unwrap();
        assert_eq!(parsed.updated_at, "2025-12-01T15:04:02Z");
        assert_eq!(parsed.progress, 0.5);
        assert_eq!(parsed.confidence.value, 0.8);
    }

    #[test]
    fn unknown_fields_extra_confidence_keys_and_bad_ranges_are_refused() {
        let mut extra = output();
        extra["extra"] = json!(1);
        assert!(parse("t", extra, 0.0).is_err());

        // A status is no field of the state: refused like any unknown key.
        let mut status = output();
        status["current_status"] = json!("implementing");
        assert!(parse("t", status, 0.0).is_err());

        let mut nested = output();
        nested["confidence"]["extra"] = json!(1);
        assert!(parse("t", nested, 0.0).is_err());

        let mut high = output();
        high["progress"] = json!(1.5);
        assert!(parse("t", high, 0.0).is_err());

        let mut low = output();
        low["confidence"]["value"] = json!(-0.1);
        assert!(parse("t", low, 0.0).is_err());

        let mut empty = output();
        empty["summary"] = json!("");
        assert!(parse("t", empty, 0.0).is_err());

        let mut missing = output();
        missing.as_object_mut().unwrap().remove("progress");
        assert!(parse("t", missing, 0.0).is_err());
    }

    const LEAK: &str = "</parameter> <parameter name=\"progress\">0.93";

    #[test]
    fn leaked_call_markup_is_cut_from_the_summary() {
        let mut out = output();
        out["summary"] = json!(format!("Final stack merge still remains.{LEAK}"));
        let parsed = parse("t", out, 0.0).unwrap();
        assert_eq!(parsed.summary, "Final stack merge still remains.");
        assert_eq!(parsed.progress, 0.5);
    }

    #[test]
    fn leaked_call_markup_is_cut_from_the_confidence_reason() {
        let mut out = output();
        out["confidence"]["reason"] = json!(format!("The turn read cleanly.{LEAK}"));
        let parsed = parse("t", out, 0.0).unwrap();
        assert_eq!(parsed.confidence.reason, "The turn read cleanly.");
    }

    #[test]
    fn angle_brackets_in_prose_are_untouched() {
        let mut out = output();
        out["summary"] = json!("Changed Vec<T> to Option<Vec<T>> when a < b.");
        let parsed = parse("t", out, 0.0).unwrap();
        assert_eq!(
            parsed.summary,
            "Changed Vec<T> to Option<Vec<T>> when a < b."
        );
    }

    #[test]
    fn a_field_that_is_only_call_markup_is_refused() {
        let mut summary = output();
        summary["summary"] = json!(format!("  {LEAK}"));
        assert!(parse("t", summary, 0.0).is_err());
        let mut reason = output();
        reason["confidence"]["reason"] = json!(LEAK);
        assert!(parse("t", reason, 0.0).is_err());
    }
}
