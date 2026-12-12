//! The one-shot import of the session map a human writes before the first start: what it fills, what it ignores and why,
//! and when the file is left in place.

use crate::store::sessions::{NewSession, add_worker, session_file_of};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::swarm::restore::seed;
use crate::tests::api_support::{Fixture, KEY, T0};
use serde_json::{Value, json};

fn write(f: &Fixture, body: &str) -> std::path::PathBuf {
    let path = f.world.root().join("seed.json");
    std::fs::write(&path, body).unwrap();
    path
}

#[test]
fn an_absent_seed_file_is_nothing_to_do() {
    let f = Fixture::new();
    assert_eq!(
        seed(&f.swarm(T0), &f.world.root().join("absent.json")).unwrap(),
        None
    );
}

#[test]
fn a_seed_fills_the_empty_session_columns_once_and_retires_its_file() {
    let f = Fixture::new();
    let swarm = f.swarm(T0);
    let path = write(
        &f,
        &json!({
            "sessions": {"Ann": "/s/ann.jsonl", "Bob": "", "Nobody": "/s/x.jsonl", "Cy": ["a", null, 3, {"k": 1}]},
            "main": {KEY: "/s/lead.jsonl", "/test/other": "/s/o.jsonl"},
            "ignored-group": {"x": 1},
        })
        .to_string(),
    );
    add_worker(
        &f.open_db(),
        KEY,
        NewSession {
            name: "Cy",
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    let out = seed(&swarm, &path).unwrap().unwrap();
    let imported: Vec<(&str, &str, &str)> = out
        .imported
        .iter()
        .map(|e| {
            (
                e.kind.as_deref().unwrap(),
                e.name.as_deref().unwrap(),
                e.session.as_deref().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        imported,
        [
            ("session", "Ann", "/s/ann.jsonl"),
            ("main", "Lead", "/s/lead.jsonl")
        ]
    );
    let ignored: Vec<(&str, &str, &str)> = out
        .ignored
        .iter()
        .map(|e| {
            (
                e.kind.as_deref().unwrap(),
                e.name.as_deref().unwrap(),
                e.why.as_deref().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        ignored,
        [
            ("session", "Bob", "not a session path: ''"),
            ("session", "Nobody", "no empty row of that name"),
            ("session", "Cy", "not a session path: a,,3,[object Object]"),
            (
                "main",
                "/test/other",
                "no such workspace with an empty session"
            ),
        ]
    );
    let done = format!("{}.done", path.display());
    assert_eq!(out.retired, Value::String(done.clone()));
    assert!(!path.exists() && std::path::Path::new(&done).exists());
    let db = f.open_db();
    assert_eq!(
        session_file_of(&db, KEY, "Ann").unwrap().as_deref(),
        Some("/s/ann.jsonl")
    );
    assert_eq!(session_file_of(&db, KEY, "Bob").unwrap(), None);
    assert_eq!(
        session_file_of(&db, KEY, "Lead").unwrap().as_deref(),
        Some("/s/lead.jsonl")
    );
}

#[test]
fn a_row_already_holding_a_session_is_never_overwritten() {
    let f = Fixture::new();
    crate::store::sessions::set_session_file(&f.open_db(), KEY, "Ann", Some("/s/kept.jsonl"))
        .unwrap();
    let path = write(
        &f,
        &json!({"sessions": {"Ann": "/s/new.jsonl"}}).to_string(),
    );
    let out = seed(&f.swarm(T0), &path).unwrap().unwrap();
    assert_eq!(out.imported, []);
    assert_eq!(
        out.ignored[0].why.as_deref(),
        Some("no empty row of that name")
    );
    assert_eq!(
        session_file_of(&f.open_db(), KEY, "Ann")
            .unwrap()
            .as_deref(),
        Some("/s/kept.jsonl")
    );
}

#[test]
fn a_name_two_workspaces_hold_is_ignored_rather_than_guessed() {
    let f = Fixture::new();
    let db = f.open_db();
    init_workspace(&db, "/test/other", "Boss", T0, &WorkspaceFields::default()).unwrap();
    add_worker(
        &db,
        "/test/other",
        NewSession {
            name: "Ann",
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    let path = write(
        &f,
        &json!({"sessions": {"Ann": "/s/ann.jsonl"}}).to_string(),
    );
    let out = seed(&f.swarm(T0), &path).unwrap().unwrap();
    assert_eq!(
        out.ignored[0].why.as_deref(),
        Some("several workspaces hold that name")
    );
    assert_eq!(session_file_of(&db, KEY, "Ann").unwrap(), None);
}

#[test]
fn an_unreadable_seed_is_reported_and_left_in_place_for_the_next_start() {
    let f = Fixture::new();
    for (body, why) in [
        ("[1]", "expected an object of session maps"),
        (
            r#"{"sessions": "x"}"#,
            "sessions: expected an object of session paths",
        ),
    ] {
        let path = write(&f, body);
        let out = seed(&f.swarm(T0), &path).unwrap().unwrap();
        assert_eq!(out.retired, Value::Bool(false));
        assert_eq!(out.imported, []);
        assert_eq!(out.ignored[0].why.as_deref(), Some(why));
        assert!(path.exists(), "{body}");
    }
    let path = write(&f, "{not json");
    let out = seed(&f.swarm(T0), &path).unwrap().unwrap();
    assert!(out.ignored[0].why.is_some());
    assert!(path.exists());
}
