//! `overlord merge admin ask|request|revoke|status`: the user's `--admin` ladder through the CLI and its verb server, with the
//! settings write its level is picked by.

use super::*;
use crate::store::stored::store_value;

/// `overlord merge admin <verb> --project KEY <args>` as `session` (the nested verb comes before the options).
fn admin(s: &Suite, session: Option<&str>, verb: &str, args: &[&str]) -> Ran {
    let full: Vec<&str> = ["merge", "admin", verb, "--project", KEY]
        .into_iter()
        .chain(args.iter().copied())
        .collect();
    s.run_as(session, &full)
}

/// [`admin`], approved in the panel when it waits for the user.
fn admin_approved(s: &Suite, session: Option<&str>, verb: &str, args: &[&str]) -> Ran {
    let full: Vec<&str> = ["merge", "admin", verb, "--project", KEY]
        .into_iter()
        .chain(args.iter().copied())
        .collect();
    s.run_approved(session, &full)
}

/// The workspace's ladder at `level`.
fn level(s: &Suite, level: &str) {
    let db = s.db();
    store_value(&db, KEY, crate::config::stored::ADMIN_MERGE, level, T0).unwrap();
}

#[test]
fn the_status_reads_the_level_its_window_and_no_yes_on_by_default() {
    let s = Suite::new();
    let ran = admin(&s, Some(ANN), "status", &[]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(
        ran.json(),
        json!({ "level": "on", "window_minutes": 1440, "grants": [] })
    );
}

#[test]
fn the_main_session_gives_one_pull_request_under_ask_every_time() {
    let s = Suite::new();
    level(&s, "ask-every-time");
    let waiting = admin(
        &s,
        Some(MAIN),
        "ask",
        &["--repo", REPO, "--pr", "971", "--session", ANN],
    );
    assert_eq!(waiting.code, 2, "{}", waiting.err);
    assert!(waiting.json()["approval"].is_i64(), "{}", waiting.out);
    let status = admin(&s, Some(ANN), "status", &[]);
    assert_eq!(
        status.json()["grants"],
        json!([]),
        "nothing before the user approves"
    );
    let ran = admin_approved(
        &s,
        Some(MAIN),
        "ask",
        &["--repo", REPO, "--pr", "971", "--session", ANN],
    );
    assert_eq!(ran.code, 0, "{}", ran.err);
    let grant = ran.json();
    assert_eq!(
        (grant["pr"].as_i64(), &grant["level"]),
        (Some(971), &json!("ask-every-time"))
    );
    assert_eq!(grant["session"], json!(ANN));
    assert_eq!(grant["granted_by"], json!(MAIN));
    assert_eq!(grant["expires_ts"], Value::Null);
    let status = admin(&s, Some(ANN), "status", &[]);
    assert_eq!(status.json()["level"], json!("ask-every-time"));
    assert_eq!(status.json()["grants"][0]["pr"], json!(971));
}

#[test]
fn a_session_never_gives_itself_a_yes() {
    let s = Suite::new();
    level(&s, "ask-every-time");
    let refused = admin(
        &s,
        Some(ANN),
        "ask",
        &["--repo", REPO, "--pr", "971", "--session", ANN],
    );
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused.error().contains("main session"),
        "{}",
        refused.error()
    );
    let status = admin(&s, Some(ANN), "status", &[]);
    assert_eq!(status.json()["grants"], json!([]));
}

#[test]
fn a_request_gives_nothing_and_is_refused_where_the_level_has_nothing_to_ask() {
    let s = Suite::new();
    for fixed in ["on", "off"] {
        level(&s, fixed);
        let refused = admin(&s, Some(ANN), "request", &["--repo", REPO, "--pr", "971"]);
        assert_eq!(refused.code, 1, "{fixed}: {}", refused.out);
        assert!(
            refused.error().contains("merge.admin"),
            "{}",
            refused.error()
        );
    }
    level(&s, "ask-every-time");
    let asked = admin(&s, Some(ANN), "request", &["--repo", REPO, "--pr", "971"]);
    assert_eq!(asked.code, 0, "{}", asked.err);
    assert_eq!(asked.json()["level"], json!("ask-every-time"));
    let status = admin(&s, Some(ANN), "status", &[]);
    assert_eq!(status.json()["grants"], json!([]), "a request is no yes");
}

#[test]
fn the_main_sessions_ask_raises_no_approval_where_the_level_gives_no_yes() {
    let s = Suite::new();
    let ask = ["--repo", REPO, "--pr", "971", "--session", ANN];
    level(&s, "off");
    let answered = admin(&s, Some(MAIN), "ask", &ask);
    assert_eq!(answered.code, 0, "{}", answered.err);
    let answer = answered.json();
    assert_eq!(answer["approval_needed"], json!(false), "{answer}");
    assert!(
        answer["note"]
            .as_str()
            .unwrap()
            .contains("past its base branch policy by itself"),
        "{answer}"
    );
    level(&s, "on");
    let refused = admin(&s, Some(MAIN), "ask", &ask);
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused.error().contains("always refused"),
        "{}",
        refused.error()
    );
    let status = admin(&s, Some(ANN), "status", &[]);
    assert_eq!(status.json()["grants"], json!([]), "neither gives a yes");
}

#[test]
fn ask_once_covers_the_repository_and_a_session_drops_only_its_own_yes() {
    let s = Suite::new();
    level(&s, "ask-once");
    let given = admin_approved(
        &s,
        Some(MAIN),
        "ask",
        &["--repo", REPO, "--pr", "971", "--session", ANN],
    );
    assert_eq!(given.code, 0, "{}", given.err);
    assert_eq!(given.json()["pr"], json!(0), "the repository's, not 971");
    let other = admin_approved(
        &s,
        Some(MAIN),
        "ask",
        &["--repo", REPO, "--pr", "2", "--session", MAIN],
    );
    assert_eq!(other.code, 0, "{}", other.err);
    // Ann may not end the main session's yes; she ends her own alone.
    let refused = admin(
        &s,
        Some(ANN),
        "revoke",
        &["--repo", REPO, "--session", MAIN],
    );
    assert_eq!(refused.code, 1, "{}", refused.out);
    let ann = admin(&s, Some(ANN), "revoke", &["--repo", REPO]);
    assert_eq!(ann.code, 0, "{}", ann.err);
    assert_eq!(ann.json()["revoked"], json!(1), "Ann's own row only");
    let status = admin(&s, Some(ANN), "status", &[]);
    assert_eq!(status.json()["grants"].as_array().unwrap().len(), 1);
    // The main session, naming nobody, ends every session's.
    let ended = admin(&s, Some(MAIN), "revoke", &["--repo", REPO]);
    assert_eq!(ended.code, 0, "{}", ended.err);
    assert_eq!(ended.json()["revoked"], json!(1));
    let status = admin(&s, Some(ANN), "status", &[]);
    assert_eq!(status.json()["grants"], json!([]));
}

#[test]
fn a_worker_never_loosens_the_ladder_itself() {
    let s = Suite::new();
    let refused = s.run_as(
        Some(ANN),
        &[
            "config",
            "set",
            "--project",
            KEY,
            "--id",
            "merge.admin",
            "--value",
            "off",
        ],
    );
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused.error().contains("main session"),
        "{}",
        refused.error()
    );
}
