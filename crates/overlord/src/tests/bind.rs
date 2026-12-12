//! A session's identity: the environment its start gives it, and the TS `resolveKey` cases for `--project` (its gates
//! are `caller.rs`'s; its `coordinatorCaller` case is layer 10's).

use std::collections::BTreeMap;

use crate::bind::{session_env, session_identity};
use crate::profile::Profile;
use crate::resolve::workspace_of;
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use overlord_core::Env;
use overlord_db::testdb;

const NOW: f64 = 1_800_000_000.0;

#[test]
fn session_env_names_the_session_its_profile_workspace_and_token_and_no_other_secret() {
    let bare = session_env(
        "Ann",
        Some(Profile::Worker),
        false,
        "/k",
        &Env::empty(),
        "ovl_a_t",
    );
    assert_eq!(
        bare,
        BTreeMap::from([
            ("OVERLORD_KEY".to_owned(), "/k".to_owned()),
            ("OVERLORD_PROFILE".to_owned(), "worker".to_owned()),
            ("OVERLORD_SESSION".to_owned(), "Ann".to_owned()),
            ("OVERLORD_TOKEN".to_owned(), "ovl_a_t".to_owned()),
            (
                "OVERLORD_URL".to_owned(),
                "http://127.0.0.1:7380".to_owned()
            ),
        ])
    );
    let env = Env::empty()
        .with("GITHUB_TOKEN", "secret")
        .with("OVERLORD_URL", "https://overlord.example");
    let full = session_env("Q", Some(Profile::Lead), true, "/k", &env, "ovl_a_t");
    assert_eq!(full["OVERLORD_PROFILE"], "lead");
    assert_eq!(full["OVERLORD_MAIN"], "1");
    let none = session_env("B", None, false, "/k", &env, "ovl_a_t");
    assert_eq!(none["OVERLORD_PROFILE"], "");
    assert!(!none.contains_key("OVERLORD_MAIN"));
    assert_eq!(full["OVERLORD_URL"], "https://overlord.example");
    assert!(!full.contains_key("GITHUB_TOKEN"));
}

const RPC_CHILD: [(&str, &str); 2] = [("OVERLORD_SESSION", "Ann"), ("OVERLORD_KEY", "/from/start")];

#[test]
fn project_wins_else_refused_with_no_start_identity_whatever_pane_is_around() {
    let db = testdb();
    let dir = tempfile::tempdir().unwrap();
    let env = Env::empty()
        .with("HERDR_PANE_ID", "Ann")
        .with("OVERLORD_STATE_DIR", dir.path().to_string_lossy());
    assert_eq!(
        workspace_of(&db, Some("/explicit"), &env).unwrap(),
        "/explicit"
    );
    let e = workspace_of(&db, None, &env).unwrap_err();
    assert!(e.is_refusal());
    assert_eq!(
        e.message(),
        "no workspace key: pass --project <key or name>, or run from a workspace's session"
    );
}

#[test]
fn a_name_resolves_to_its_key_and_an_unknown_one_is_refused() {
    let db = testdb();
    init_workspace(
        &db,
        "/other",
        "Q2",
        NOW,
        &WorkspaceFields {
            name: Some("secret garden"),
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    let env = Env::empty();
    assert_eq!(
        workspace_of(&db, Some("secret garden"), &env).unwrap(),
        "/other"
    );
    assert_eq!(
        workspace_of(&db, Some("/test/workspace"), &env).unwrap(),
        "/test/workspace"
    );
    assert_eq!(
        workspace_of(&db, Some("no such workspace"), &env)
            .unwrap_err()
            .message(),
        "no workspace named 'no such workspace': keys start with '/'; `overlord workspaces` lists both"
    );
}

#[test]
fn the_session_key_needs_both_overlord_session_and_overlord_key() {
    let db = testdb();
    let child: Env = RPC_CHILD.into_iter().collect();
    assert_eq!(workspace_of(&db, None, &child).unwrap(), "/from/start");
    assert_eq!(workspace_of(&db, Some(""), &child).unwrap(), "/from/start");
    assert_eq!(
        workspace_of(&db, Some("/explicit"), &child).unwrap(),
        "/explicit"
    );
    // A pane id of the herdr era changes nothing.
    let paned = child.clone().with("HERDR_PANE_ID", "wX:p2");
    assert_eq!(workspace_of(&db, None, &paned).unwrap(), "/from/start");
    for missing in ["OVERLORD_SESSION", "OVERLORD_KEY"] {
        let env = child.clone().without(missing);
        assert!(workspace_of(&db, None, &env).unwrap_err().is_refusal());
        assert_eq!(session_identity(&env), None);
        let empty = child.clone().with(missing, "");
        assert_eq!(session_identity(&empty), None);
    }
}
