//! Overlord's routes that forward to Vigie against Vigie's own `OpenAPI` document (design spec §10.2 item 2).
//!
//! `fixtures/vigie-openapi.json` is Vigie's `GET /v1/openapi.json` as pinned by `just vigie-contract`; the document
//! overlordd serves is the root `openapi.json`. For each forwarded route:
//! - the schema of every answer both documents declare is the same, but for `tickets` (Vigie's to-dos carry them,
//!   overlordd removes them before it answers);
//! - every status Vigie declares is one overlordd declares, since it passes status and body through;
//! - the answers in `fixtures/vigie-answers.json`, one per route with a body, fit Vigie's schema, and fit overlordd's
//!   once `tickets` is removed: they are the same answers `packages/api/scripts/vigie-client-check.ts` parses with the web's
//!   zod schemas;
//! - what overlordd sends (`assert_sent_fits`, used by `vigie_forward`) fits the request schema Vigie declares.

use std::collections::BTreeSet;

use crate::api::openapi::document;
use crate::config::row::LEGACY_SECTIONS;
use crate::tests::vigie_verbs::with_user_access;
use crate::vigie::forward::strip_tickets;
use serde_json::{Map, Value, json};

const VIGIE: &str = include_str!("../../tests/fixtures/vigie-openapi.json");
const PINS: &str = include_str!("../../../../packaging/pins.lock");
const ANSWERS: &str = include_str!("../../tests/fixtures/vigie-answers.json");
const VERBS: &str = include_str!("../../tests/fixtures/vigie-verbs.json");

/// Every forwarded route: its method, overlordd's path, and the Vigie path it goes to.
const ROUTES: [(&str, &str, &str); 24] = [
    ("get", "/api/todos", "/v1/todos"),
    ("get", "/api/todos/ids", "/v1/todos/ids"),
    ("get", "/api/todos/{id}", "/v1/todos/{id}"),
    ("post", "/api/todos/send", "/v1/todos"),
    ("post", "/api/todos/{id}/state", "/v1/todos/{id}/state"),
    ("post", "/api/todos/{id}/level", "/v1/todos/{id}/level"),
    (
        "post",
        "/api/todos/{id}/postpone",
        "/v1/todos/{id}/postpone",
    ),
    ("post", "/api/todos/{id}/undo", "/v1/todos/{id}/undo"),
    ("post", "/api/todos/seen", "/v1/todos/seen"),
    (
        "post",
        "/api/followups/{id}/draft",
        "/v1/followups/{id}/draft",
    ),
    (
        "post",
        "/api/followups/{id}/send",
        "/v1/followups/{id}/send",
    ),
    (
        "post",
        "/api/followups/{id}/accept",
        "/v1/followups/{id}/accept",
    ),
    (
        "post",
        "/api/followups/{id}/lookup",
        "/v1/followups/{id}/lookup",
    ),
    (
        "post",
        "/api/followups/{id}/apply",
        "/v1/followups/{id}/apply",
    ),
    (
        "post",
        "/api/followups/{id}/dismiss",
        "/v1/followups/{id}/dismiss",
    ),
    ("get", "/api/sources/icons", "/v1/sources/icons"),
    (
        "get",
        "/api/sources/{source}/icon",
        "/v1/sources/{source}/icon",
    ),
    (
        "put",
        "/api/sources/{source}/icon",
        "/v1/sources/{source}/icon",
    ),
    (
        "delete",
        "/api/sources/{source}/icon",
        "/v1/sources/{source}/icon",
    ),
    ("put", "/api/settings/{id}", "/v1/settings/{id}"),
    ("delete", "/api/settings/{id}", "/v1/settings/{id}"),
    (
        "post",
        "/api/settings/{id}/remove",
        "/v1/settings/{id}/remove",
    ),
    (
        "get",
        "/api/settings/allowlists/{source}",
        "/v1/allowlists/{source}",
    ),
    ("get", "/api/settings", "/v1/settings"),
];

/// The routes that carry a to-do, whose Vigie shape has `tickets`.
const TODOS: [&str; 7] = [
    "/api/todos",
    "/api/todos/{id}",
    "/api/todos/send",
    "/api/todos/{id}/state",
    "/api/todos/{id}/level",
    "/api/todos/{id}/postpone",
    "/api/todos/{id}/undo",
];

fn vigie() -> Value {
    serde_json::from_str(VIGIE).expect("the pinned document is JSON")
}

/// The route's operation in `doc`.
fn operation<'a>(doc: &'a Value, path: &str, method: &str) -> Option<&'a Value> {
    doc.get("paths")?.get(path)?.get(method)
}

/// `schema` with every reference followed and made comparable: documentation words gone, `required` sorted, and,
/// when `without_tickets`, `tickets` gone from every object's properties.
fn resolved(doc: &Value, schema: &Value, without_tickets: bool, depth: usize) -> Value {
    if let Some(name) = schema
        .get("$ref")
        .and_then(Value::as_str)
        .and_then(|r| r.strip_prefix("#/components/schemas/"))
    {
        return match doc["components"]["schemas"].get(name) {
            Some(target) if depth < 40 => resolved(doc, target, without_tickets, depth + 1),
            _ => json!({ "$ref": name }),
        };
    }
    match schema {
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, value) in map {
                if matches!(
                    key.as_str(),
                    "description" | "summary" | "example" | "examples" | "title"
                ) {
                    continue;
                }
                let value = match (key.as_str(), value) {
                    ("properties", Value::Object(props)) => Value::Object(
                        props
                            .iter()
                            .filter(|(name, _)| !(without_tickets && *name == "tickets"))
                            .map(|(name, prop)| {
                                (name.clone(), resolved(doc, prop, without_tickets, depth))
                            })
                            .collect(),
                    ),
                    ("required", Value::Array(names)) => {
                        let mut names: Vec<Value> = names
                            .iter()
                            .filter(|n| !(without_tickets && n.as_str() == Some("tickets")))
                            .cloned()
                            .collect();
                        names.sort_by_key(|n| n.as_str().map(str::to_owned));
                        Value::Array(names)
                    }
                    _ => resolved(doc, value, without_tickets, depth),
                };
                out.insert(key.clone(), value);
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| resolved(doc, item, without_tickets, depth))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// The JSON schema `doc` declares for `status` of `method path`, as written (references unresolved).
fn answer_schema<'a>(doc: &'a Value, path: &str, method: &str, status: &str) -> Option<&'a Value> {
    operation(doc, path, method)?
        .get("responses")?
        .get(status)?
        .get("content")?
        .get("application/json")?
        .get("schema")
}

/// The JSON schema `doc` declares for the body of `method path`.
fn body_schema<'a>(doc: &'a Value, path: &str, method: &str) -> Option<&'a Value> {
    operation(doc, path, method)?
        .get("requestBody")?
        .get("content")?
        .get("application/json")?
        .get("schema")
}

/// The statuses `doc` declares for `method path`.
fn statuses(doc: &Value, path: &str, method: &str) -> BTreeSet<String> {
    operation(doc, path, method)
        .and_then(|op| op.get("responses"))
        .and_then(Value::as_object)
        .map_or_else(BTreeSet::new, |responses| {
            responses.keys().cloned().collect()
        })
}

/// A validator for `schema` of `doc`, whose `$ref`s point into `doc`'s components.
fn validator(doc: &Value, schema: &Value) -> jsonschema::Validator {
    let mut root = schema.as_object().cloned().unwrap_or_default();
    root.insert("components".to_owned(), doc["components"].clone());
    jsonschema::draft202012::new(&Value::Object(root)).expect("the schema compiles")
}

fn errors(validator: &jsonschema::Validator, value: &Value) -> Vec<String> {
    validator
        .iter_errors(value)
        .map(|e| format!("{e} at {}", e.instance_path()))
        .collect()
}

/// The template of `doc` that `path` (a concrete path) matches, the one with the most literal segments.
fn template(doc: &Value, path: &str) -> Option<String> {
    let path = path.split('?').next().unwrap_or(path);
    let parts: Vec<&str> = path.split('/').collect();
    doc["paths"]
        .as_object()?
        .keys()
        .filter(|template| {
            let segs: Vec<&str> = template.split('/').collect();
            segs.len() == parts.len()
                && segs
                    .iter()
                    .zip(&parts)
                    .all(|(s, p)| s == p || (s.starts_with('{') && !p.is_empty()))
        })
        .max_by_key(|template| template.split('/').filter(|s| !s.starts_with('{')).count())
        .cloned()
}

/// What overlordd sent Vigie as `method path` with `body` fits the request Vigie declares for it: a route with a JSON
/// body takes one that validates, a route without takes none, a route with another body (an icon) takes whatever it
/// declares.
pub fn assert_sent_fits(method: &str, path: &str, body: &[u8]) {
    let doc = vigie();
    let route = format!("{method} {path}");
    let method = method.to_ascii_lowercase();
    let template = template(&doc, path)
        .unwrap_or_else(|| panic!("{route}: no such route in Vigie's document"));
    let op = operation(&doc, &template, &method)
        .unwrap_or_else(|| panic!("{route}: Vigie declares no {method} {template}"));
    match (
        body_schema(&doc, &template, &method),
        op.get("requestBody"),
        body.is_empty(),
    ) {
        (Some(schema), _, false) => {
            let value: Value = serde_json::from_slice(body)
                .unwrap_or_else(|e| panic!("{route}: {e}: {}", String::from_utf8_lossy(body)));
            let found = errors(&validator(&doc, schema), &value);
            assert!(
                found.is_empty(),
                "{route}: the body does not fit Vigie's schema: {found:?}\n{value}"
            );
        }
        (Some(_), _, true) => panic!("{route}: Vigie takes a JSON body and overlordd sent none"),
        (None, Some(_), false) | (None, None, true) => {}
        (None, Some(_), true) => panic!("{route}: Vigie takes a body and overlordd sent none"),
        (None, None, false) => panic!(
            "{route}: Vigie takes no body and overlordd sent {}",
            String::from_utf8_lossy(body)
        ),
    }
}

#[test]
fn the_pinned_document_is_vigie_s_and_has_every_forwarded_route() {
    let doc = vigie();
    assert_eq!(doc["openapi"], "3.1.0");
    assert_eq!(doc["info"]["title"], "vigied API");
    for (method, _, vigie_path) in ROUTES {
        assert!(
            operation(&doc, vigie_path, method).is_some(),
            "{method} {vigie_path} is not in the pinned document: run `just vigie-contract`"
        );
    }
}

/// A pin bump that does not refresh the fixture fails here, in the Rust gate CI runs on every pull request.
#[test]
fn the_pinned_document_is_the_one_of_the_vigie_release_pins_lock_pins() {
    let pinned = PINS
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            (words.next() == Some("binary") && words.next() == Some("vigie")).then(|| words.next())
        })
        .flatten()
        .next()
        .expect("packaging/pins.lock has a `binary vigie` row");
    assert_eq!(
        vigie()["info"]["version"],
        pinned,
        "vigie-openapi.json is not the document of the Vigie packaging/pins.lock pins: run `just vigie-contract`"
    );
}

#[test]
fn every_forwarded_route_says_what_vigie_says() {
    let (vigie, overlord) = (vigie(), document());
    let mut failures = Vec::new();
    for (method, overlord_path, vigie_path) in ROUTES {
        if operation(overlord, overlord_path, method).is_none() {
            failures.push(format!(
                "{method} {overlord_path}: overlordd has no such route"
            ));
            continue;
        }
        let todo = TODOS.contains(&overlord_path);
        let ours_listed = statuses(overlord, overlord_path, method);
        for status in statuses(&vigie, vigie_path, method) {
            // overlordd passes Vigie's status and body through: what Vigie answers, its document lists.
            if !ours_listed.contains(&status) {
                failures.push(format!(
                    "{method} {overlord_path}: Vigie answers {status} and overlordd's document does not list it"
                ));
                continue;
            }
            let theirs = answer_schema(&vigie, vigie_path, method, &status);
            let ours = answer_schema(overlord, overlord_path, method, &status);
            let (Some(theirs), Some(ours)) = (theirs, ours) else {
                if theirs.is_some() != ours.is_some() {
                    failures.push(format!(
                        "{method} {overlord_path} {status}: one document has a JSON body, the other none"
                    ));
                }
                continue;
            };
            let mut theirs = resolved(&vigie, theirs, todo, 0);
            let mut ours = resolved(overlord, ours, todo, 0);
            if overlord_path.starts_with("/api/settings") {
                // `vigie::merge::place` redraws Vigie's rows: each of its section names reads as the group it went to,
                // and the `tab` it writes is dropped (overlordd has none). The page placement overlordd gives its own
                // rows (`advanced`, `part`) is optional: Vigie's rows go without it.
                rename_to_overlord_placement(&mut theirs);
                drop_properties(&mut theirs, &["tab"]);
                drop_properties(&mut ours, &["advanced", "part"]);
                // A row's schema is Setting's object allOf its page fields, and open to what Vigie's own may add; Vigie
                // writes one closed object.
                for side in [&mut theirs, &mut ours] {
                    flatten_all_of(side);
                    drop_closed(side);
                }
            }
            if status == "200" && overlord_path == "/api/settings" {
                // Vigie answers its rows; overlordd's page holds them, with its own, as `rows`.
                ours = ours["properties"]["rows"].clone();
            }
            if overlord_path == "/api/todos/ids" && status == "200" {
                // Vigie types a matched to-do's `state` as any string; its own to-do schema enumerates the states, and
                // overlordd answers that enumeration. It must name every state Vigie's to-do names; the one difference
                // is that narrowing, which the to-do schemas' own equality checks cover.
                let (Some(ours_state), Some(theirs_state)) = (
                    ours["items"]["properties"]["state"]["enum"].as_array(),
                    vigie["components"]["schemas"]["Todo"]["properties"]["state"]["enum"]
                        .as_array(),
                ) else {
                    failures.push(format!(
                        "{method} {overlord_path}: a to-do state enumeration is missing"
                    ));
                    continue;
                };
                if !theirs_state.iter().all(|state| ours_state.contains(state)) {
                    failures.push(format!(
                        "{method} {overlord_path}: overlordd's state enumeration does not name every state Vigie's to-do names"
                    ));
                }
                theirs["items"]["properties"]["state"] =
                    ours["items"]["properties"]["state"].clone();
            }
            if !answer_fits(&theirs, &ours) {
                failures.push(format!(
                    "{method} {overlord_path} {status}: the schemas differ\n  vigie:    {theirs}\n  overlord: {ours}"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Every `allOf` of plain objects as the one object holding their properties and requirements.
fn flatten_all_of(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(flatten_all_of),
        Value::Object(map) => {
            map.values_mut().for_each(flatten_all_of);
            let Some(Value::Array(parts)) = map.remove("allOf") else {
                return;
            };
            let mut properties = Map::new();
            let mut required = BTreeSet::new();
            for part in &parts {
                if let Some(Value::Object(props)) = part.get("properties") {
                    properties.extend(props.clone());
                }
                if let Some(Value::Array(names)) = part.get("required") {
                    required.extend(names.iter().filter_map(Value::as_str).map(str::to_owned));
                }
            }
            map.insert("type".to_owned(), json!("object"));
            map.insert("properties".to_owned(), Value::Object(properties));
            map.insert("required".to_owned(), json!(required));
        }
        _ => {}
    }
}

/// `additionalProperties: false` taken off every object.
fn drop_closed(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(drop_closed),
        Value::Object(map) => {
            if map.get("additionalProperties") == Some(&json!(false)) {
                map.remove("additionalProperties");
            }
            map.values_mut().for_each(drop_closed);
        }
        _ => {}
    }
}

/// `value` with each of Vigie's section names (`Scout`, `Prompts`, `Schedules`…) named as the group overlordd reads it
/// as ([`LEGACY_SECTIONS`]).
fn rename_to_overlord_placement(value: &mut Value) {
    match value {
        Value::String(name) => {
            if let Some((_, group)) = LEGACY_SECTIONS.iter().find(|(old, _)| old == name) {
                *name = group.name().to_owned();
            }
        }
        Value::Array(items) => items.iter_mut().for_each(rename_to_overlord_placement),
        Value::Object(map) => map.values_mut().for_each(rename_to_overlord_placement),
        _ => {}
    }
}

/// Every object schema's `names` properties, and their `required` entries, taken off.
fn drop_properties(value: &mut Value, names: &[&str]) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(|v| drop_properties(v, names)),
        Value::Object(map) => {
            if let Some(Value::Object(props)) = map.get_mut("properties") {
                for name in names {
                    props.remove(*name);
                }
            }
            if let Some(Value::Array(required)) = map.get_mut("required") {
                required.retain(|r| !names.iter().any(|n| r == n));
            }
            map.values_mut().for_each(|v| drop_properties(v, names));
        }
        _ => {}
    }
}

/// Vigie's answer schema `theirs` is overlordd's `ours`, but for an `enum` overlordd may list more values than Vigie:
/// a settings section only overlordd has (`Host`) is a value Vigie never answers, and every value it
/// does answer still fits. Likewise overlordd may draw a row's `control` in kinds Vigie's rows never use (`access`): each
/// of Vigie's kinds still fits one of its own.
fn answer_fits(theirs: &Value, ours: &Value) -> bool {
    match (theirs, ours) {
        (Value::Object(t), Value::Object(o)) => {
            t.len() == o.len()
                && t.iter().all(|(key, tv)| {
                    o.get(key).is_some_and(|ov| match (key.as_str(), tv, ov) {
                        ("enum", Value::Array(te), Value::Array(oe)) => {
                            te.iter().all(|v| oe.contains(v))
                        }
                        ("oneOf", Value::Array(te), Value::Array(oe)) => {
                            te.iter().all(|t| oe.iter().any(|o| answer_fits(t, o)))
                        }
                        // Every integer is a number: an integer answer fits a `number` the document declares.
                        ("type", Value::String(t), Value::String(o)) => {
                            t == o || (t == "number" && o == "integer")
                        }
                        _ => answer_fits(tv, ov),
                    })
                })
        }
        (Value::Array(t), Value::Array(o)) => {
            t.len() == o.len() && t.iter().zip(o).all(|(tv, ov)| answer_fits(tv, ov))
        }
        _ => theirs == ours,
    }
}

#[test]
fn an_enum_overlordd_widens_still_fits_vigie_s_answer() {
    let theirs = json!({"type": "string", "enum": ["Panel", "Vigie"]});
    assert!(answer_fits(
        &theirs,
        &json!({"type": "string", "enum": ["Panel", "Vigie", "Experimental"]})
    ));
    assert!(!answer_fits(
        &theirs,
        &json!({"type": "string", "enum": ["Panel"]})
    ));
    assert!(!answer_fits(&theirs, &json!({"type": "string"})));
    let kind = |k: &str| json!({"type": "object", "properties": {"k": {"enum": [k]}}});
    let theirs = json!({"oneOf": [kind("text")]});
    assert!(answer_fits(
        &theirs,
        &json!({"oneOf": [kind("text"), kind("access")]})
    ));
    assert!(!answer_fits(&theirs, &json!({"oneOf": [kind("access")]})));
}

#[test]
fn tickets_are_the_one_difference_in_a_todo_s_schema() {
    let (vigie, overlord) = (vigie(), document());
    for (method, overlord_path, vigie_path) in ROUTES {
        if !TODOS.contains(&overlord_path) {
            continue;
        }
        let theirs = answer_schema(&vigie, vigie_path, method, "200").expect("a to-do answer");
        let ours = answer_schema(overlord, overlord_path, method, "200").expect("a to-do answer");
        assert_ne!(
            resolved(&vigie, theirs, false, 0),
            resolved(overlord, ours, false, 0),
            "{method} {overlord_path}: Vigie's to-do no longer carries `tickets`: drop the exception"
        );
    }
}

#[test]
fn the_requests_overlord_passes_on_are_the_ones_vigie_declares() {
    let (vigie, overlord) = (vigie(), document());
    for (method, overlord_path, vigie_path) in ROUTES {
        if matches!(
            (method, overlord_path),
            ("post", "/api/todos/send") | ("put", "/api/sources/{source}/icon")
        ) {
            // overlordd sets a sent to-do's `source` and `recorded_by`; an icon goes as bytes, not as the web's JSON.
            continue;
        }
        // overlordd adds the user's `voice` to a draft and an accept before it forwards them: the web sends none.
        let drafts = matches!(
            overlord_path,
            "/api/followups/{id}/draft" | "/api/followups/{id}/accept"
        );
        if (method, overlord_path) == ("post", "/api/followups/{id}/accept") {
            continue;
        }
        let side = |doc: &Value, path: &str| {
            body_schema(doc, path, method).map(|schema| {
                let mut found = resolved(doc, schema, false, 0);
                if drafts
                    && let Some(properties) =
                        found.get_mut("properties").and_then(Value::as_object_mut)
                {
                    properties.remove("voice");
                }
                found
            })
        };
        assert_eq!(
            side(overlord, overlord_path),
            side(&vigie, vigie_path),
            "{method} {overlord_path}: the request bodies differ"
        );
    }
}

#[test]
fn the_answers_vigie_gives_fit_its_schema_and_overlord_s_once_tickets_are_gone() {
    let (vigie, overlord) = (vigie(), document());
    let answers: Vec<Value> = serde_json::from_str(ANSWERS).expect("the answers are JSON");
    let with_a_body = ROUTES
        .iter()
        .filter(|(method, _, path)| answer_schema(&vigie, path, method, "200").is_some())
        .count();
    assert_eq!(
        answers.len(),
        with_a_body,
        "one answer per forwarded route that has a body"
    );
    let mut failures = Vec::new();
    let mut with_tickets = 0;
    for answer in &answers {
        let field = |name: &str| answer[name].as_str().unwrap_or_default().to_owned();
        let (via_vigie, via_overlord) = (field("vigie"), field("overlord"));
        let status = answer["status"].as_u64().unwrap_or(200).to_string();
        let (vmethod, vpath) = via_vigie.split_once(' ').expect("`METHOD path`");
        let (omethod, opath) = via_overlord.split_once(' ').expect("`METHOD path`");
        let (vmethod, omethod) = (vmethod.to_ascii_lowercase(), omethod.to_ascii_lowercase());
        let mut body = answer["body"].clone();

        match answer_schema(&vigie, vpath, &vmethod, &status) {
            Some(schema) => {
                let found = errors(&validator(&vigie, schema), &body);
                if !found.is_empty() {
                    failures.push(format!("{via_vigie}: not Vigie's answer: {found:?}"));
                }
            }
            None => failures.push(format!(
                "{via_vigie}: no JSON answer {status} in Vigie's document"
            )),
        }
        if body.to_string().contains("\"tickets\"") {
            with_tickets += 1;
        }
        strip_tickets(&mut body);
        let Some(ours) = answer_schema(overlord, opath, &omethod, &status) else {
            failures.push(format!(
                "{via_overlord}: no JSON answer {status} in overlordd's document"
            ));
            continue;
        };
        let ours = match answer["within"].as_str() {
            Some(field) => ours["properties"][field].clone(),
            None => ours.clone(),
        };
        let found = errors(&validator(overlord, &ours), &body);
        if !found.is_empty() {
            failures.push(format!(
                "{via_overlord}: not an answer overlordd's document describes: {found:?}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(
        with_tickets >= TODOS.len(),
        "the to-do routes' answers carry `tickets`: {with_tickets}"
    );
}

/// Vigie's `GET /v1/verbs` answer as pinned (the user's access class `loup`) and as a Vigie carrying
/// spare-cycles/vigie#30 gives it (`user`) both fit the pinned document's answer.
#[test]
fn the_verbs_answer_fits_vigie_s_document_whether_it_names_the_user_s_class_loup_or_user() {
    let doc = vigie();
    let schema = answer_schema(&doc, "/v1/verbs", "get", "200")
        .expect("Vigie's document lists GET /v1/verbs");
    let check = validator(&doc, schema);
    let pinned: Vec<Value> = serde_json::from_str(VERBS).expect("the verbs answer is JSON");
    for shape in [pinned.clone(), with_user_access(&pinned)] {
        let found = errors(&check, &Value::Array(shape));
        assert!(found.is_empty(), "{found:?}");
    }
}
