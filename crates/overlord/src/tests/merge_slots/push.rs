//! `overlord merge push ask|request|revoke|status`: the user's ladder for a push to a protected branch through the CLI
//! and its verb server, with the settings write its level is picked by.

use super::*;
use crate::store::stored::store_value;

/// `overlord merge push <verb> --project KEY <args>` as `session` (the nested verb comes before the options).
fn push(s: &Suite, session: Option<&str>, verb: &str, args: &[&str]) -> Ran {
    let full: Vec<&str> = ["merge", "push", verb, "--project", KEY]
        .into_iter()
        .chain(args.iter().copied())
        .collect();
    s.run_as(session, &full)
}

/// [`push`], approved in the panel when it waits for the user.
fn push_approved(s: &Suite, session: Option<&str>, verb: &str, args: &[&str]) -> Ran {
    let full: Vec<&str> = ["merge", "push", verb, "--project", KEY]
        .into_iter()
        .chain(args.iter().copied())
        .collect();
    s.run_approved(session, &full)
}

/// The workspace's push ladder at `level`.
fn level(s: &Suite, level: &str) {
    let db = s.db();
    store_value(&db, KEY, crate::config::stored::PROTECTED_PUSH, level, T0).unwrap();
}

#[test]
fn the_status_reads_the_level_its_window_the_force_mode_and_no_yes_on_by_default() {
    let s = Suite::new();
    let ran = push(&s, Some(ANN), "status", &[]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(
        ran.json(),
        json!({
            "level": "on",
            "window_minutes": 1440,
            "grants": [],
            "force_mode": "refuse",
            "force_grants": [],
        })
    );
}

#[test]
fn the_main_session_gives_a_branch_and_a_session_never_gives_itself_one() {
    let s = Suite::new();
    level(&s, "ask-every-time");
    let refused = push(
        &s,
        Some(ANN),
        "ask",
        &["--repo", REPO, "--branch", "main", "--session", ANN],
    );
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused.error().contains("main session"),
        "{}",
        refused.error()
    );
    let given = push_approved(
        &s,
        Some(MAIN),
        "ask",
        &["--repo", REPO, "--branch", "main", "--session", ANN],
    );
    assert_eq!(given.code, 0, "{}", given.err);
    let grant = given.json();
    assert_eq!(grant["branch"], json!("main"));
    assert_eq!(grant["session"], json!(ANN));
    assert_eq!(grant["granted_by"], json!(MAIN));
    assert_eq!(grant["level"], json!("ask-every-time"));
    let status = push(&s, Some(ANN), "status", &[]);
    assert_eq!(status.json()["grants"][0]["branch"], json!("main"));
}

#[test]
fn a_request_gives_nothing_and_is_refused_where_the_level_has_nothing_to_ask() {
    let s = Suite::new();
    for fixed in ["on", "off"] {
        level(&s, fixed);
        let refused = push(
            &s,
            Some(ANN),
            "request",
            &["--repo", REPO, "--branch", "main"],
        );
        assert_eq!(refused.code, 1, "{fixed}: {}", refused.out);
        assert!(
            refused.error().contains("guard.push"),
            "{}",
            refused.error()
        );
    }
    level(&s, "off");
    let answered = push(
        &s,
        Some(MAIN),
        "ask",
        &["--repo", REPO, "--branch", "main", "--session", ANN],
    );
    assert_eq!(answered.code, 0, "off: {}", answered.err);
    assert_eq!(answered.json()["approval_needed"], json!(false));
    level(&s, "on");
    let refused = push(
        &s,
        Some(MAIN),
        "ask",
        &["--repo", REPO, "--branch", "main", "--session", ANN],
    );
    assert_eq!(refused.code, 1, "on: {}", refused.out);
    level(&s, "ask-every-time");
    let asked = push(
        &s,
        Some(ANN),
        "request",
        &["--repo", REPO, "--branch", "main"],
    );
    assert_eq!(asked.code, 0, "{}", asked.err);
    assert_eq!(asked.json()["level"], json!("ask-every-time"));
    let status = push(&s, Some(ANN), "status", &[]);
    assert_eq!(status.json()["grants"], json!([]), "a request is no yes");
}

#[test]
fn a_session_drops_only_its_own_yes_and_the_main_session_any() {
    let s = Suite::new();
    level(&s, "ask-once");
    for (branch, session) in [("main", ANN), ("master", MAIN)] {
        let given = push_approved(
            &s,
            Some(MAIN),
            "ask",
            &["--repo", REPO, "--branch", branch, "--session", session],
        );
        assert_eq!(given.code, 0, "{}", given.err);
    }
    let refused = push(
        &s,
        Some(ANN),
        "revoke",
        &["--repo", REPO, "--session", MAIN],
    );
    assert_eq!(refused.code, 1, "{}", refused.out);
    let ann = push(&s, Some(ANN), "revoke", &["--repo", REPO]);
    assert_eq!(ann.json()["revoked"], json!(1), "Ann's own row only");
    let ended = push(
        &s,
        Some(MAIN),
        "revoke",
        &["--repo", REPO, "--branch", "master"],
    );
    assert_eq!(ended.json()["revoked"], json!(1));
    let status = push(&s, Some(ANN), "status", &[]);
    assert_eq!(status.json()["grants"], json!([]));
}

#[test]
fn a_worker_never_loosens_the_push_ladder_itself() {
    let s = Suite::new();
    let refused = s.run_as(
        Some(ANN),
        &[
            "config",
            "set",
            "--project",
            KEY,
            "--id",
            "guard.push",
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

/// A force yes through the verbs: refused outside `guard.push-force` `ask`; under it a session requests one naming the
/// tips, the main session gives it on the user's click, the status lists it, and a worker never sets the mode itself.
#[test]
fn a_force_yes_is_requested_and_given_only_under_the_ask_mode() {
    let s = Suite::new();
    store_value(
        &s.db(),
        KEY,
        crate::config::stored::PROTECTED_PUSH,
        "ask-every-time",
        0.0,
    )
    .unwrap();
    let force = [
        "--repo", REPO, "--branch", "main", "--force", "--old", "aaaaaaa", "--new", "bbbbbbb",
    ];
    let refused = push(&s, Some(ANN), "request", &force);
    assert_eq!(refused.code, 1, "refuse: {}", refused.out);
    assert!(
        refused.error().contains("guard.push-force"),
        "{}",
        refused.error()
    );
    let worker_set = s.run_as(
        Some(ANN),
        &[
            "config",
            "set",
            "--project",
            KEY,
            "--id",
            "guard.push-force",
            "--value",
            "allow",
        ],
    );
    assert_eq!(worker_set.code, 1, "{}", worker_set.out);
    store_value(&s.db(), KEY, crate::config::stored::FORCE_PUSH, "ask", 0.0).unwrap();
    let asked = push(&s, Some(ANN), "request", &force);
    assert_eq!(asked.code, 0, "{}", asked.err);
    assert_eq!(asked.json()["force"], json!(true));
    assert_eq!(asked.json()["level"], json!("ask"));
    let given = push_approved(
        &s,
        Some(MAIN),
        "ask",
        &[
            "--repo",
            REPO,
            "--branch",
            "main",
            "--session",
            ANN,
            "--force",
            "--old",
            "aaaaaaa",
            "--new",
            "bbbbbbb",
        ],
    );
    assert_eq!(given.code, 0, "{}", given.err);
    assert_eq!(given.json()["old_sha"], json!("aaaaaaa"));
    let status = push(&s, Some(ANN), "status", &[]);
    assert_eq!(status.json()["force_mode"], json!("ask"));
    assert_eq!(status.json()["force_grants"][0]["session"], json!(ANN));
    assert_eq!(
        status.json()["grants"],
        json!([]),
        "a force yes is no plain yes"
    );
}
