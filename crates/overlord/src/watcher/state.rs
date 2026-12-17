//! The user's ticket state (`TicketState`): the JSON a watcher writes after reading the turns since its last run. The text
//! in `state.schema.json` is the user's: a test pins its digest, so an edit lands only with its re-pinned digest, and every
//! model output is validated against its rules here (the `allOf`/`$data` branch the user dropped in mail 899 is gone from
//! the text). Both statuses are status tags (`is_tag`): one or two lowercase words, never a sentence; a state stored
//! before the tags may still hold a sentence, carried as it is. `waiting` and `blocked` carry `waiting_on`, what they wait
//! on, and overlord's own facts settle them (`settle`): `blocked` is reserved for a session that cannot progress without
//! someone else. The wire copy strips the keywords a provider's forced-tool schema may reject (`$schema`, `format`,
//! `minLength`, `maxLength`, `pattern`, `minimum`, `maximum`).

use overlord_core::Error;
use overlord_core::call_markup;
use overlord_core::state::iso;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The user's schema, byte for byte (`state.schema.json` next to this file); never edited in code.
pub const STATE_SCHEMA: &str = include_str!("state.schema.json");

/// The status a ticket's first state carries as its previous one (no state came before it).
pub const INITIAL_STATUS: &str = "not started";

/// A status tag's longest text: the schema's `maxLength` on both statuses.
const TAG_MAX: usize = 24;

/// The longest `waiting_on` kept (the schema's `maxLength`, in chars); a longer one is cut, never refused.
const WAITING_ON_MAX: usize = 48;

/// The two statuses that must name what they wait on.
pub const WAITING: &str = "waiting";
pub const BLOCKED: &str = "blocked";

/// A status tag, as the schema's `pattern` says it: one or two lowercase ASCII words joined by a space, a word letters
/// with inner hyphens (`follow-up`), at most `TAG_MAX` bytes.
fn is_tag(text: &str) -> bool {
    let word = |w: &str| {
        w.split('-')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase()))
    };
    text.len() <= TAG_MAX && text.split(' ').count() <= 2 && text.split(' ').all(word)
}

/// One ticket's JSON state, as stored and as `subject show` prints it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TicketState {
    /// Stamped by overlordd (`now`), never taken from the model.
    pub updated_at: String,
    pub current_status: String,
    /// What a `waiting` or `blocked` ticket waits on (`CI on #7`, `the user's answer`); empty for any other status, and in a
    /// state stored before the field.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub waiting_on: String,
    /// The stored state's `current_status`, stamped by overlordd; `not started` for a first state.
    pub previous_status: String,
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

/// Validate one model output against the user's rules and stamp what overlordd owns: `updated_at` is `now`, and
/// `previous_status` is `previous.current_status` (equal is valid; `not started` when there is no previous state; a
/// sentence a state stored before the tags holds is carried as it is). The model's values for those two fields are
/// discarded. Call markup a model leaked into `waiting_on`, `summary`, `remaining` or `confidence.reason` is cut off at
/// its first marker for ticket `slug`; a text that was only markup is empty, so refused like an empty one. Its
/// `current_status` is lowercased with its spaces collapsed, then must be a status tag. Its `waiting_on` is collapsed
/// and cut to `WAITING_ON_MAX`: `waiting` and `blocked` must carry one, any other status drops it. Every skip and
/// rejection returns `Err`; nothing is written.
pub fn parse(
    slug: &str,
    value: Value,
    previous: Option<&TicketState>,
    now: f64,
) -> Result<TicketState, Error> {
    let mut state: TicketState = serde_json::from_value(value)
        .map_err(|err| Error::refused(format!("watcher output: {err}")))?;
    state.waiting_on = scrub(slug, "waiting_on", state.waiting_on);
    state.remaining = scrub(slug, "remaining", state.remaining);
    state.summary = scrub(slug, "summary", state.summary);
    state.confidence.reason = scrub(slug, "confidence.reason", state.confidence.reason);
    state.current_status = state
        .current_status
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if !is_tag(&state.current_status) {
        return Err(Error::refused(format!(
            "watcher output: current_status {:?} is not a status tag of one or two lowercase words",
            state.current_status
        )));
    }
    state.waiting_on = state
        .waiting_on
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(WAITING_ON_MAX)
        .collect();
    if matches!(state.current_status.as_str(), WAITING | BLOCKED) {
        if state.waiting_on.is_empty() {
            return Err(Error::refused(format!(
                "watcher output: current_status {:?} needs waiting_on, what it waits on",
                state.current_status
            )));
        }
    } else {
        state.waiting_on.clear();
    }
    if state.previous_status.is_empty() {
        return Err(Error::refused("watcher output: empty previous_status"));
    }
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
    state.previous_status = previous.map_or_else(
        || INITIAL_STATUS.to_owned(),
        |prev| prev.current_status.clone(),
    );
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

/// What overlord's own stores say a ticket waits on (`swarm::waiting_on`), as a state status and its object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    /// `waiting` or `blocked`.
    pub status: &'static str,
    pub object: String,
    /// A strong fact means the session stopped for it (a declared wait, a requested merge, an ask): it beats whatever
    /// the model read. A weak one (checks running, a pin) only names the object of a wait the model already saw.
    pub strong: bool,
}

/// Settle a parsed state against overlord's facts, which beat the model's guess. A strong fact sets the status and its
/// object; a weak one does so only when the model said `waiting` or `blocked`. Otherwise `blocked` is reserved: the
/// model's stands only when the records or the turns show it (`blocked_marked`: an open ask, task link or parked card, a
/// `BLOCKED:` or `QUESTION:` line, a merge refused for want of a call) or
/// the previous state was already blocked; else it is reworded `waiting`, its object kept.
pub fn settle(
    state: &mut TicketState,
    fact: Option<&Fact>,
    blocked_marked: bool,
    previous: Option<&TicketState>,
) {
    let said_wait = matches!(state.current_status.as_str(), WAITING | BLOCKED);
    if let Some(fact) = fact.filter(|f| f.strong || said_wait) {
        fact.status.clone_into(&mut state.current_status);
        state.waiting_on.clone_from(&fact.object);
        return;
    }
    let was_blocked = previous.is_some_and(|p| p.current_status == BLOCKED);
    if state.current_status == BLOCKED && !blocked_marked && !was_blocked {
        WAITING.clone_into(&mut state.current_status);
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
        "c9988d6efc302c59cc29c5451d5b47be2f3aec440d2aafabbfa915f382f641d0";

    /// A valid model output; tests override the fields they exercise.
    fn output(status: &str, previous: &str) -> Value {
        json!({
            "updated_at": "1999-01-01T00:00:00Z",
            "current_status": status,
            "waiting_on": "",
            "previous_status": previous,
            "summary": "Built the watchers.",
            "progress": 0.5,
            "remaining": "the review and the merge",
            "remaining_minutes": 25,
            "confidence": {"value": 0.8, "reason": "The turn read cleanly."},
        })
    }

    fn state(status: &str) -> TicketState {
        TicketState {
            updated_at: "2026-12-01T00:00:00Z".to_owned(),
            current_status: status.to_owned(),
            waiting_on: String::new(),
            previous_status: "not started".to_owned(),
            summary: "Built the watchers.".to_owned(),
            progress: 0.5,
            remaining: "the review and the merge".to_owned(),
            remaining_minutes: Some(25.0),
            confidence: Confidence {
                value: 0.8,
                reason: "The turn read cleanly.".to_owned(),
            },
        }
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
        assert_eq!(
            wire["properties"]["current_status"]["type"],
            json!("string")
        );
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
        let parsed = parse("t", output("in progress", "opened"), None, 1_764_601_442.0).unwrap();
        assert_eq!(parsed.updated_at, "2025-12-01T15:04:02Z");
        assert_eq!(parsed.current_status, "in progress");
        assert_eq!(parsed.progress, 0.5);
        assert_eq!(parsed.confidence.value, 0.8);
    }

    #[test]
    fn previous_status_is_the_previous_states_status_not_the_models() {
        let previous = state("opened");
        let parsed = parse("t", output("in progress", "anything"), Some(&previous), 0.0).unwrap();
        assert_eq!(parsed.previous_status, "opened");
        let same = parse("t", output("opened", "not started"), Some(&previous), 0.0).unwrap();
        assert_eq!(same.previous_status, "opened");
        assert_eq!(same.current_status, "opened");
    }

    #[test]
    fn the_first_state_starts_from_not_started() {
        let parsed = parse("t", output("opened", "opened"), None, 0.0).unwrap();
        assert_eq!(parsed.previous_status, INITIAL_STATUS);
    }

    #[test]
    fn the_models_updated_at_is_discarded() {
        let parsed = parse("t", output("opened", "not started"), None, 1_764_601_442.0).unwrap();
        assert_ne!(parsed.updated_at, "1999-01-01T00:00:00Z");
    }

    #[test]
    fn unknown_fields_extra_confidence_keys_and_bad_ranges_are_refused() {
        let mut extra = output("opened", "not started");
        extra["extra"] = json!(1);
        assert!(parse("t", extra, None, 0.0).is_err());

        let mut nested = output("opened", "not started");
        nested["confidence"]["extra"] = json!(1);
        assert!(parse("t", nested, None, 0.0).is_err());

        let mut high = output("opened", "not started");
        high["progress"] = json!(1.5);
        assert!(parse("t", high, None, 0.0).is_err());

        let mut low = output("opened", "not started");
        low["confidence"]["value"] = json!(-0.1);
        assert!(parse("t", low, None, 0.0).is_err());

        let mut empty = output("opened", "not started");
        empty["summary"] = json!("");
        assert!(parse("t", empty, None, 0.0).is_err());

        let mut missing = output("opened", "not started");
        missing.as_object_mut().unwrap().remove("progress");
        assert!(parse("t", missing, None, 0.0).is_err());
    }

    #[test]
    fn the_status_is_a_tag_of_one_or_two_words_never_a_sentence() {
        for tag in ["implementing", "in progress", "not started", "follow-up"] {
            assert!(parse("t", output(tag, "x"), None, 0.0).is_ok(), "{tag}");
        }
        for tag in ["waiting", "blocked"] {
            let mut out = output(tag, "x");
            out["waiting_on"] = json!("CI on #7");
            assert!(parse("t", out, None, 0.0).is_ok(), "{tag}");
        }
        // Case and stray spaces are the model's slips, not a sentence: normalised, not refused.
        let slip = parse("t", output("  In   Progress ", "x"), None, 0.0).unwrap();
        assert_eq!(slip.current_status, "in progress");
        for not_a_tag in [
            "",
            "Working on the redirect",
            "waiting on review now",
            "in progress.",
            "step 2",
            "-blocked",
            "réécriture",
            "aaaaaaaaaaaa bbbbbbbbbbbbb",
        ] {
            assert!(
                parse("t", output(not_a_tag, "x"), None, 0.0).is_err(),
                "{not_a_tag:?}"
            );
        }
    }

    #[test]
    fn a_stored_sentence_is_carried_as_the_previous_status() {
        let old = state("Working on the redirect");
        let parsed = parse("t", output("testing", "x"), Some(&old), 0.0).unwrap();
        assert_eq!(parsed.previous_status, "Working on the redirect");
        assert_eq!(parsed.current_status, "testing");
    }

    #[test]
    fn the_schema_pattern_and_length_match_is_tag() {
        let schema = schema().unwrap();
        for field in ["current_status", "previous_status"] {
            let property = &schema["properties"][field];
            assert_eq!(property["maxLength"], json!(TAG_MAX), "{field}");
            let pattern = regex::Regex::new(property["pattern"].as_str().unwrap()).unwrap();
            for text in [
                "in progress",
                "follow-up",
                "not started",
                "Working on it",
                "a b c",
                "-x",
                "x-",
                "",
            ] {
                assert_eq!(pattern.is_match(text), is_tag(text), "{field}: {text:?}");
            }
        }
    }

    #[test]
    fn the_schema_requires_waiting_on_and_caps_it() {
        let schema = schema().unwrap();
        assert!(
            schema["required"]
                .as_array()
                .unwrap()
                .contains(&json!("waiting_on"))
        );
        assert_eq!(
            schema["properties"]["waiting_on"]["maxLength"],
            json!(WAITING_ON_MAX)
        );
    }

    /// A model output with `status` and what it waits on.
    fn waiting(status: &str, on: &str) -> Value {
        let mut out = output(status, "x");
        out["waiting_on"] = json!(on);
        out
    }

    #[test]
    fn waiting_and_blocked_carry_what_they_wait_on_collapsed_and_cut() {
        let parsed = parse("t", waiting("waiting", "  CI on   vigie#2 "), None, 0.0).unwrap();
        assert_eq!(
            (parsed.current_status.as_str(), parsed.waiting_on.as_str()),
            ("waiting", "CI on vigie#2")
        );
        let long = parse("t", waiting("waiting", &"é".repeat(60)), None, 0.0).unwrap();
        assert_eq!(long.waiting_on.chars().count(), WAITING_ON_MAX);
    }

    #[test]
    fn waiting_or_blocked_without_what_they_wait_on_is_refused() {
        for status in ["waiting", "blocked"] {
            for on in ["", "   "] {
                let err = parse("t", waiting(status, on), None, 0.0).unwrap_err();
                assert!(err.to_string().contains("needs waiting_on"), "{err}");
            }
        }
        // A state from before the field: no waiting_on at all.
        let mut bare = output("blocked", "x");
        bare.as_object_mut().unwrap().remove("waiting_on");
        assert!(parse("t", bare, None, 0.0).is_err());
    }

    #[test]
    fn any_other_status_drops_waiting_on_and_stores_none() {
        let parsed = parse("t", waiting("implementing", "CI on #7"), None, 0.0).unwrap();
        assert_eq!(parsed.waiting_on, "");
        let stored = serde_json::to_value(&parsed).unwrap();
        assert!(stored.get("waiting_on").is_none(), "{stored}");
        let old: TicketState = serde_json::from_value(json!({
            "updated_at": "2026-12-01T00:00:00Z", "current_status": "blocked",
            "previous_status": "x", "summary": "s", "progress": 0.1,
            "confidence": {"value": 0.5, "reason": "r"},
        }))
        .unwrap();
        assert_eq!(
            old.waiting_on, "",
            "a state stored before the field still reads"
        );
    }

    fn fact(status: &'static str, object: &str, strong: bool) -> Fact {
        Fact {
            status,
            object: object.to_owned(),
            strong,
        }
    }

    fn settled(
        out: Value,
        fact: Option<&Fact>,
        marked: bool,
        previous: Option<&TicketState>,
    ) -> (String, String) {
        let mut s = parse("t", out, previous, 0.0).unwrap();
        settle(&mut s, fact, marked, previous);
        (s.current_status, s.waiting_on)
    }

    fn pair(status: &str, on: &str) -> (String, String) {
        (status.to_owned(), on.to_owned())
    }

    #[test]
    fn the_vigie_case_waiting_on_its_own_ci_reads_waiting_not_blocked() {
        // The model read "waiting on queued CI runs and merges" and said blocked; nothing in the turns says BLOCKED:.
        let out = waiting("blocked", "CI on vigie PRs");
        assert_eq!(
            settled(out.clone(), None, false, None),
            pair("waiting", "CI on vigie PRs")
        );
        // Checks running on its pull request name the object exactly.
        let ci = fact(WAITING, "CI on #7", false);
        assert_eq!(
            settled(out, Some(&ci), false, None),
            pair("waiting", "CI on #7")
        );
    }

    #[test]
    fn a_strong_fact_beats_the_models_status() {
        let wait = fact(WAITING, "o/r#7 to merge", true);
        assert_eq!(
            settled(output("implementing", "x"), Some(&wait), false, None),
            pair("waiting", "o/r#7 to merge")
        );
        let ask = fact(BLOCKED, "the user's answer", true);
        assert_eq!(
            settled(waiting("waiting", "an answer"), Some(&ask), false, None),
            pair("blocked", "the user's answer")
        );
    }

    #[test]
    fn a_weak_fact_only_names_a_wait_the_model_saw() {
        let ci = fact(WAITING, "CI on #7", false);
        assert_eq!(
            settled(output("implementing", "x"), Some(&ci), false, None),
            pair("implementing", "")
        );
        assert_eq!(
            settled(waiting("waiting", "the tests"), Some(&ci), false, None),
            pair("waiting", "CI on #7")
        );
    }

    #[test]
    fn blocked_stands_when_the_turns_show_it_or_it_already_was() {
        let out = waiting("blocked", "the user's answer");
        assert_eq!(
            settled(out.clone(), None, true, None),
            pair("blocked", "the user's answer")
        );
        let before = state("blocked");
        assert_eq!(
            settled(out, None, false, Some(&before)),
            pair("blocked", "the user's answer")
        );
    }

    const LEAK: &str = "</parameter> <parameter name=\"progress\">0.93";

    #[test]
    fn leaked_call_markup_is_cut_from_the_summary() {
        let mut out = output("in progress", "opened");
        out["summary"] = json!(format!("Final stack merge still remains.{LEAK}"));
        let parsed = parse("t", out, None, 0.0).unwrap();
        assert_eq!(parsed.summary, "Final stack merge still remains.");
        assert_eq!(parsed.progress, 0.5);
    }

    #[test]
    fn leaked_call_markup_is_cut_from_the_confidence_reason() {
        let mut out = output("in progress", "opened");
        out["confidence"]["reason"] = json!(format!("The turn read cleanly.{LEAK}"));
        let parsed = parse("t", out, None, 0.0).unwrap();
        assert_eq!(parsed.confidence.reason, "The turn read cleanly.");
    }

    #[test]
    fn leaked_call_markup_is_cut_from_waiting_on() {
        let mut out = waiting("waiting", &format!("CI on #7{LEAK}"));
        out["summary"] = json!("Waiting.");
        let parsed = parse("t", out, None, 0.0).unwrap();
        assert_eq!(parsed.waiting_on, "CI on #7");
    }

    #[test]
    fn angle_brackets_in_prose_are_untouched() {
        let mut out = output("in progress", "opened");
        out["summary"] = json!("Changed Vec<T> to Option<Vec<T>> when a < b.");
        let parsed = parse("t", out, None, 0.0).unwrap();
        assert_eq!(
            parsed.summary,
            "Changed Vec<T> to Option<Vec<T>> when a < b."
        );
    }

    #[test]
    fn a_field_that_is_only_call_markup_is_refused() {
        let mut summary = output("in progress", "opened");
        summary["summary"] = json!(format!("  {LEAK}"));
        assert!(parse("t", summary, None, 0.0).is_err());
        let mut reason = output("in progress", "opened");
        reason["confidence"]["reason"] = json!(LEAK);
        assert!(parse("t", reason, None, 0.0).is_err());
        assert!(parse("t", waiting("waiting", LEAK), None, 0.0).is_err());
    }
}
