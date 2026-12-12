//! The TS guard session tests, translated: the kill-by-pattern and in-text
//! cases, the texts of `reason`, the session's identity, and the guard's checks over a fixed probe. Left out, with the
//! reason: the two `overlord-coordinator-unproven` cases (the rule is removed, design "Removed") and the `set-state`,
//! `waive` and `rewind` rows of "a main-only overlord verb" (the verbs leave the tree, layer 08 Deviation 3).

use std::cell::RefCell;
use std::collections::BTreeMap;

use crate::guard::check::{SessionState, StandingMemo, check};
use crate::guard::host::HostProbe;
use crate::guard::session::{Guard, Identity, identity, reason};
use overlord_core::Env;
use overlord_core::exec::{FakeExec, Ran};
use overlord_core::guard::{Defs, Hit, Probe, ProbeError, RepoForm, RowRef, Rule, Standing};
use serde_json::{Value, json};

/// A probe with fixed answers: the checkout's branch, no git or gh facts, no rc definitions.
#[derive(Debug, Default)]
struct Fixed;

impl Probe for Fixed {
    fn branch(&self, _: &str) -> Result<Option<String>, ProbeError> {
        Ok(Some("feat".to_owned()))
    }
    fn default_branch(&self, _: &str, _: &str) -> Result<Option<String>, ProbeError> {
        Ok(None)
    }
    fn config(&self, _: &str, _: &str) -> Result<Option<String>, ProbeError> {
        Ok(None)
    }
    fn url_rewrites(&self, _: &str) -> Result<Vec<String>, ProbeError> {
        Ok(Vec::new())
    }
    fn git_aliases(&self, _: &str) -> Result<BTreeMap<String, String>, ProbeError> {
        Ok(BTreeMap::new())
    }
    fn gh_aliases(&self) -> Result<BTreeMap<String, String>, ProbeError> {
        Ok(BTreeMap::new())
    }
    fn shell_defs(&self) -> Result<Defs, ProbeError> {
        Ok(Defs::empty())
    }
    fn read_file(&self, _: &str) -> Result<Option<String>, ProbeError> {
        Ok(None)
    }
    fn env(&self, _: &str) -> Result<Option<String>, ProbeError> {
        Ok(None)
    }
    fn owner(&self, _: &RowRef) -> Result<Option<String>, ProbeError> {
        Ok(None)
    }
    fn holds_call(&self, _: &str, _: i64) -> Result<bool, ProbeError> {
        Ok(false)
    }
    fn conventional_owners(&self) -> Result<Option<Vec<String>>, ProbeError> {
        Ok(Some(Vec::new()))
    }
    fn repo_root(&self, _: &str) -> Result<Option<String>, ProbeError> {
        Ok(None)
    }
    fn state_dir(&self) -> Result<String, ProbeError> {
        Ok("/state".to_owned())
    }
    fn physical_path(&self, path: &str) -> Result<String, ProbeError> {
        Ok(path.to_owned())
    }
    fn repo_form(&self, _: &str) -> Result<RepoForm, ProbeError> {
        Ok(RepoForm::None)
    }
    fn known_remote_paths(&self) -> Result<Vec<String>, ProbeError> {
        Ok(Vec::new())
    }
}

/// A probe whose gh alias read fails: the checker cannot decide what `gh` runs.
#[derive(Debug, Default)]
struct Failing;

impl Probe for Failing {
    fn branch(&self, _: &str) -> Result<Option<String>, ProbeError> {
        Ok(None)
    }
    fn default_branch(&self, _: &str, _: &str) -> Result<Option<String>, ProbeError> {
        Ok(None)
    }
    fn config(&self, _: &str, _: &str) -> Result<Option<String>, ProbeError> {
        Ok(None)
    }
    fn url_rewrites(&self, _: &str) -> Result<Vec<String>, ProbeError> {
        Ok(Vec::new())
    }
    fn git_aliases(&self, _: &str) -> Result<BTreeMap<String, String>, ProbeError> {
        Ok(BTreeMap::new())
    }
    fn gh_aliases(&self) -> Result<BTreeMap<String, String>, ProbeError> {
        Err(ProbeError("gh alias list failed".to_owned()))
    }
    fn shell_defs(&self) -> Result<Defs, ProbeError> {
        Ok(Defs::empty())
    }
    fn read_file(&self, _: &str) -> Result<Option<String>, ProbeError> {
        Ok(None)
    }
    fn env(&self, _: &str) -> Result<Option<String>, ProbeError> {
        Ok(None)
    }
    fn owner(&self, _: &RowRef) -> Result<Option<String>, ProbeError> {
        Ok(None)
    }
    fn holds_call(&self, _: &str, _: i64) -> Result<bool, ProbeError> {
        Ok(false)
    }
    fn conventional_owners(&self) -> Result<Option<Vec<String>>, ProbeError> {
        Ok(Some(Vec::new()))
    }
    fn repo_root(&self, _: &str) -> Result<Option<String>, ProbeError> {
        Ok(None)
    }
    fn state_dir(&self) -> Result<String, ProbeError> {
        Ok("/state".to_owned())
    }
    fn physical_path(&self, path: &str) -> Result<String, ProbeError> {
        Ok(path.to_owned())
    }
    fn repo_form(&self, _: &str) -> Result<RepoForm, ProbeError> {
        Ok(RepoForm::None)
    }
    fn known_remote_paths(&self) -> Result<Vec<String>, ProbeError> {
        Ok(Vec::new())
    }
}

const ANN: Option<&str> = Some("Ann");

fn hit(rule: Rule, matched: &str) -> Hit {
    Hit {
        rule,
        matched: matched.to_owned(),
        in_text: false,
        detail: None,
    }
}

/// An env that names no db or state dir, so no guard read reaches the real home.
fn env_with(pairs: &[(&str, &str)]) -> Env {
    pairs
        .iter()
        .fold(Env::empty().with("HOME", "/nonexistent"), |env, (k, v)| {
            env.with(k, *v)
        })
}

/// A worker session's standing.
fn worker() -> Standing {
    Standing::new(Some("worker"), false)
}

/// The main session's standing.
fn main_session() -> Standing {
    Standing::new(Some("lead"), true)
}

fn ident(session: Option<&str>, standing: Option<Standing>) -> Identity {
    Identity {
        session: session.map(str::to_owned),
        standing,
        key: Some("/test/workspace".to_owned()),
    }
}

// ── reason ──────────────────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn reason_names_the_kill_by_pattern_and_the_shared_host() {
    let text = reason(&hit(Rule::KillPattern, "pkill -f bun"), Some(&worker()));
    assert!(text.starts_with("process guard: refused before it ran (rule `kill-pattern`)"));
    assert!(text.contains("shared"));
    assert!(text.contains("$!"));
    assert!(!text.contains("Merges belong"));
}

#[test]
fn reason_says_a_main_verb_is_the_mains_never_a_merge() {
    for (command, expected) in [
        (
            "overlord dispatch --to Bob --slug s",
            "The main session dispatches tickets",
        ),
        (
            "overlord spawn --role builder",
            "The main session spawns sessions",
        ),
        (
            "overlord retire --name Bob",
            "The main session retires sessions",
        ),
        (
            "overlord subject reassign --slug s --to Bob",
            "The main session reassigns tickets",
        ),
        (
            "overlord create --size 1 --model m",
            "The user creates workspaces",
        ),
        ("overlord stop", "The main session stops the workspace"),
    ] {
        let text = reason(&hit(Rule::OverlordMainVerb, command), Some(&worker()));
        assert!(text.contains(expected), "{command}: {text}");
        assert!(!text.contains("Merges belong"), "{command}");
    }
}

#[test]
fn reason_says_a_session_reaches_another_by_message_only() {
    let text = reason(
        &hit(
            Rule::SessionHostReach,
            "cat ~/.local/state/overlord/api-token",
        ),
        Some(&worker()),
    );
    assert!(text.starts_with("overlord guard: refused before it ran (rule `session-host-reach`)"));
    assert!(text.contains("by message"));
    assert!(!text.contains("Merges belong"));
}

#[test]
fn reason_says_a_command_runs_under_the_sessions_own_identity() {
    let text = reason(
        &hit(Rule::IdentityForge, "open /tmp/x.command"),
        Some(&worker()),
    );
    assert!(text.contains("own identity"));
}

#[test]
fn reason_for_a_merge_names_the_slot_and_the_main_is_told_it_never_merges() {
    let session = reason(&hit(Rule::GhPrMerge, "gh pr merge 5"), Some(&worker()));
    assert_eq!(
        session,
        "merge guard: refused before it ran (rule `gh-pr-merge`): gh pr merge 5\nMerges need a called merge slot: run the merge procedure from your system prompt (`merge_order`, `merge_attach`, `merge_update` with `ready: true`, then wait for the call notice); once called, name the pull request by number and --repo."
    );
    let main_session = reason(
        &hit(Rule::GhPrMerge, "gh pr merge 5"),
        Some(&main_session()),
    );
    assert!(main_session.contains("The main session never merges"));
}

#[test]
fn reason_for_an_admin_merge_names_the_ladder_and_how_to_ask_and_a_plain_merge_does_not() {
    for command in [
        "gh pr merge 5 --repo o/r --admin",
        "gh pr merge 5 --repo o/r --admin=true --squash",
    ] {
        let text = reason(&hit(Rule::GhPrMerge, command), Some(&worker()));
        assert!(
            text.starts_with(&format!(
                "merge guard: refused before it ran (rule `gh-pr-merge`): {command}\n"
            )) && text.contains("`merge.admin` ladder")
                && text.contains("merge admin request --repo <owner/name> --pr <n>"),
            "{command}: {text}"
        );
    }
    // `--admin=false` asks for no admin merge, and a word after `--` is a target: the ordinary reason.
    for command in ["gh pr merge 5 --admin=false", "gh pr merge -- --admin"] {
        let text = reason(&hit(Rule::GhPrMerge, command), Some(&worker()));
        assert!(
            text.contains("Merges need a called merge slot"),
            "{command}: {text}"
        );
    }
}

#[test]
fn reason_for_a_squash_without_a_conventional_subject_points_at_the_call_notice_s_command() {
    let text = reason(
        &hit(Rule::GhPrMergeSubject, "gh pr merge 5 --squash"),
        Some(&worker()),
    );
    assert!(
        text.starts_with(
            "merge guard: refused before it ran (rule `gh-pr-merge-subject`): gh pr merge 5 --squash\n"
        ) && text.contains("run the merge command of your call notice as given, its `--subject` included")
            && text.contains("type one of feat, fix,"),
        "{text}"
    );
}

#[test]
fn reason_for_a_mass_deletion_is_overlordd_s_refusal_as_it_names_the_counts() {
    let refusal = "slot #3 cannot merge: head 01ef4ed deletes the repository: its tree holds no file, where main holds 3433";
    let text = reason(
        &Hit {
            detail: Some(refusal.to_owned()),
            ..hit(
                Rule::GhPrMergeMassDeletion,
                "gh pr merge 5 --repo o/r --match-head-commit 01ef4ed",
            )
        },
        Some(&worker()),
    );
    assert_eq!(
        text,
        format!(
            "merge guard: refused before it ran (rule `gh-pr-merge-mass-deletion`): gh pr merge 5 --repo o/r \
             --match-head-commit 01ef4ed\n{refusal}"
        )
    );
}

#[test]
fn reason_for_an_unknown_main_verb_says_dispatching_is_the_mains() {
    let text = reason(
        &hit(Rule::OverlordMainVerb, "overlord frobnicate"),
        Some(&worker()),
    );
    assert_eq!(
        text,
        "overlord guard: refused before it ran (rule `overlord-main-verb`): overlord frobnicate\nDispatching and staffing tickets is the main session's: message it (`write` to its `agent://<pid>`)."
    );
}

#[test]
fn a_refused_push_to_a_protected_branch_names_the_ladder_and_the_request_tool() {
    let text = reason(
        &hit(Rule::GitPushProtected, "git push origin main"),
        Some(&worker()),
    );
    assert!(text.starts_with(
        "merge guard: refused before it ran (rule `git-push-protected`): git push origin main\n"
    ));
    assert!(text.contains("`guard.push`"), "{text}");
    assert!(text.contains("merge_push_request"), "{text}");
    assert!(text.contains("force push"), "{text}");
}

#[test]
fn reason_quotes_an_in_text_command_as_text_not_a_command() {
    let quoted = Hit {
        rule: Rule::OverlordMainVerb,
        matched: "overlord subject reassign --slug ticket".to_owned(),
        in_text: true,
        detail: None,
    };
    let text = reason(&quoted, Some(&worker()));
    assert!(text.contains("double quotes"));
    assert!(text.contains("single quotes"));
}

// ── identity, env paths, the main session's switch ──────────────────────────────────────────────────────────────────────

#[test]
fn identity_needs_a_profile_or_a_session_name() {
    assert_eq!(identity(&env_with(&[])), None);
    assert_eq!(
        identity(&env_with(&[
            ("OVERLORD_SESSION", "Ann"),
            ("OVERLORD_KEY", "/k")
        ])),
        Some(Identity {
            session: Some("Ann".to_owned()),
            standing: None,
            key: Some("/k".to_owned()),
        })
    );
    assert_eq!(
        identity(&env_with(&[
            ("OVERLORD_SESSION", "Ann"),
            ("OVERLORD_PROFILE", "")
        ])),
        Some(Identity {
            session: Some("Ann".to_owned()),
            standing: Some(Standing::new(None, false)),
            key: None,
        })
    );
    // An empty value names nothing.
    assert_eq!(
        identity(&env_with(&[
            ("OVERLORD_SESSION", ""),
            ("OVERLORD_PROFILE", "")
        ])),
        None
    );
    assert_eq!(
        identity(&env_with(&[
            ("OVERLORD_PROFILE", "lead"),
            ("OVERLORD_MAIN", "1")
        ])),
        Some(Identity {
            session: None,
            standing: Some(main_session()),
            key: None,
        })
    );
    assert_eq!(
        identity(&env_with(&[("OVERLORD_PROFILE", "reviewer")])),
        Some(Identity {
            session: None,
            standing: Some(Standing::new(Some("reviewer"), false)),
            key: None,
        })
    );
}

#[test]
fn the_state_dir_is_the_variable_else_the_live_dir() {
    let set = env_with(&[("OVERLORD_STATE_DIR", "/s")]);
    assert_eq!(
        crate::guard::session::state_dir(&set).to_string_lossy(),
        "/s"
    );
    let home = env_with(&[]);
    assert_eq!(
        crate::guard::session::state_dir(&home).to_string_lossy(),
        "/nonexistent/.local/state/overlord"
    );
}

// ── the guard's checks ──────────────────────────────────────────────────────────────────────────────────────────

#[expect(
    clippy::needless_pass_by_value,
    reason = "each call builds its input as a JSON literal"
)]
fn check_as(
    id: &Identity,
    probe: &dyn Probe,
    state: &RefCell<Defs>,
    role: &RefCell<Option<StandingMemo>>,
    tool: &str,
    input: serde_json::Value,
    exec: &FakeExec,
) -> Result<Option<Hit>, ProbeError> {
    let env = env_with(&[]);
    Guard::new(id, &env, exec, probe, state, role).check(tool, &input, "/w")
}

#[test]
fn a_bash_merge_is_refused_as_a_session_and_nothing_else_is() {
    let id = ident(ANN, Some(worker()));
    let defs = RefCell::new(Defs::empty());
    let role = RefCell::new(None);
    let exec = FakeExec::new();
    let merged = check_as(
        &id,
        &Fixed,
        &defs,
        &role,
        "bash",
        json!({"command": "gh pr merge 5"}),
        &exec,
    );
    assert_eq!(merged.unwrap().map(|h| h.rule), Some(Rule::GhPrMerge));
    let ls = check_as(
        &id,
        &Fixed,
        &defs,
        &role,
        "bash",
        json!({"command": "ls"}),
        &exec,
    );
    assert_eq!(ls, Ok(None));
    let view = check_as(
        &id,
        &Fixed,
        &defs,
        &role,
        "bash",
        json!({"command": "gh pr view 1"}),
        &exec,
    );
    assert_eq!(view, Ok(None));
}

#[test]
fn run_process_is_read_as_bash() {
    let id = ident(ANN, Some(worker()));
    let defs = RefCell::new(Defs::empty());
    let role = RefCell::new(None);
    let exec = FakeExec::new();
    let got = check_as(
        &id,
        &Fixed,
        &defs,
        &role,
        "run_process",
        json!({"command": "gh pr merge 5"}),
        &exec,
    );
    assert_eq!(got.unwrap().map(|h| h.rule), Some(Rule::GhPrMerge));
}

#[test]
fn a_command_that_is_not_text_is_not_checked() {
    let id = ident(ANN, Some(worker()));
    let defs = RefCell::new(Defs::empty());
    let role = RefCell::new(None);
    let exec = FakeExec::new();
    assert_eq!(
        check_as(
            &id,
            &Fixed,
            &defs,
            &role,
            "bash",
            json!({"command": 5}),
            &exec
        ),
        Ok(None)
    );
}

#[test]
fn an_alias_defined_by_one_call_applies_to_the_next() {
    // `alias m='gh pr merge'` is refused where it is defined (the rules expand the alias body), so the carried alias
    // here is a merge-free one: `g` then runs `git push origin main`, which the next call must see.
    let id = ident(ANN, Some(worker()));
    let defs = RefCell::new(Defs::empty());
    let role = RefCell::new(None);
    let exec = FakeExec::new();
    let defined = check_as(
        &id,
        &Fixed,
        &defs,
        &role,
        "bash",
        json!({"command": "alias g=git"}),
        &exec,
    );
    assert_eq!(defined, Ok(None));
    let used = check_as(
        &id,
        &Fixed,
        &defs,
        &role,
        "bash",
        json!({"command": "g push origin main"}),
        &exec,
    );
    assert_eq!(used.unwrap().map(|h| h.rule), Some(Rule::GitPushProtected));
}

#[test]
fn an_alias_of_a_merge_is_refused_where_it_is_defined() {
    let id = ident(ANN, Some(worker()));
    let defs = RefCell::new(Defs::empty());
    let role = RefCell::new(None);
    let exec = FakeExec::new();
    let defined = check_as(
        &id,
        &Fixed,
        &defs,
        &role,
        "bash",
        json!({"command": "alias m='gh pr merge'"}),
        &exec,
    );
    assert_eq!(defined.unwrap().map(|h| h.rule), Some(Rule::GhPrMerge));
}

#[test]
fn eval_code_that_spawns_a_merge_is_refused() {
    let id = ident(ANN, Some(worker()));
    let defs = RefCell::new(Defs::empty());
    let role = RefCell::new(None);
    let exec = FakeExec::new();
    let got = check_as(
        &id,
        &Fixed,
        &defs,
        &role,
        "eval",
        json!({"code": "import subprocess\nsubprocess.run([\"gh\", \"pr\", \"merge\", \"5\"])", "language": "py"}),
        &exec,
    );
    assert!(got.unwrap().is_some());
}

#[test]
fn a_probe_read_that_fails_is_the_error_and_the_fallback_answers() {
    let id = ident(Some("Lead"), Some(main_session()));
    let defs = RefCell::new(Defs::empty());
    let role = RefCell::new(None);
    let exec = FakeExec::new();
    let failed = check_as(
        &id,
        &Failing,
        &defs,
        &role,
        "bash",
        json!({"command": "gh pm 5"}),
        &exec,
    );
    assert!(failed.is_err());
    let fallback = Guard::fallback("bash", &json!({"command": "echo x\ngh pr merge 5"}));
    assert_eq!(
        fallback,
        Some(Hit {
            rule: Rule::UnparsedMerge,
            matched: "gh pr merge 5".to_owned(),
            in_text: false,
            detail: None,
        })
    );
    assert_eq!(
        Guard::fallback("bash", &json!({"command": "gh pr view 1"})),
        None
    );
    assert_eq!(Guard::fallback("read", &json!({"path": "x"})), None);
}

/// `fixtures/guard_fallback_vectors.json`: the cases and refusal sentences `Guard::fallback` is tested against.
#[test]
fn the_fallback_answers_every_shared_vector_in_the_guards_words() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/guard_fallback_vectors.json");
    let vectors: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let heading = vectors["heading"].as_str().unwrap();
    for case in vectors["cases"].as_array().unwrap() {
        let tool = case["tool"].as_str().unwrap();
        let got = Guard::fallback(tool, &case["input"]);
        let want = case["matched"]
            .as_str()
            .map(|m| hit(Rule::UnparsedMerge, m));
        assert_eq!(got, want, "{case}");
        let Some(got) = got else { continue };
        for (role, standing) in [("session", worker()), ("main", main_session())] {
            let text = reason(&got, Some(&standing));
            let lines: Vec<&str> = text.split('\n').collect();
            assert!(lines[0].starts_with(&format!("{heading}: ")), "{text}");
            assert_eq!(lines[1..], [vectors["own"][role].as_str().unwrap()]);
        }
    }
}

#[test]
fn the_standing_is_resolved_once_from_whoami_when_the_env_names_none() {
    let exec = FakeExec::new().otherwise(Ran::ok("{\"profile\": \"worker\", \"main\": false}"));
    let env = env_with(&[("OVERLORD_KEY", "/k")]);
    let id = ident(ANN, None);
    let defs = RefCell::new(Defs::empty());
    let memo = RefCell::new(None);
    let guard = Guard::new(&id, &env, &exec, &Fixed, &defs, &memo);
    assert_eq!(guard.standing(), Some(worker()));
    assert_eq!(guard.standing(), Some(worker()));
    assert_eq!(exec.calls().len(), 1, "whoami runs once per session");
    assert_eq!(
        exec.calls()[0].argv,
        ["overlord", "whoami", "--project", "/test/workspace"]
    );

    let from_env = RefCell::new(None);
    let env2 = env_with(&[("OVERLORD_PROFILE", "reviewer")]);
    let quiet = FakeExec::new();
    let reviewer = Standing::new(Some("reviewer"), false);
    let id2 = ident(ANN, Some(reviewer.clone()));
    let g2 = Guard::new(&id2, &env2, &quiet, &Fixed, &defs, &from_env);
    assert_eq!(g2.standing(), Some(reviewer));
    assert!(quiet.calls().is_empty());
}

#[test]
fn a_session_state_round_trips_through_json() {
    let state = SessionState {
        failing: "boom".to_owned(),
        ..SessionState::default()
    };
    let text = serde_json::to_value(&state).unwrap();
    let back: SessionState = serde_json::from_value(text).unwrap();
    assert_eq!(back, state);
}

#[test]
fn the_host_probe_reads_every_url_rewrite_git_has() {
    let env = env_with(&[]);
    let rc = RefCell::new(None);
    let exec = FakeExec::new().on(
        "--get-regexp",
        Ran {
            code: 0,
            out: "url.git@github.com:o/r.git.pushinsteadof\n/tmp/x\0url.a b.insteadof\ngh:\0url.c.insteadof\0"
                .to_owned(),
            ..Ran::default()
        },
    );
    let probe = HostProbe::new(&env, &exec, None, &rc);
    assert_eq!(
        probe.url_rewrites("/w"),
        Ok(vec!["/tmp/x".to_owned(), "gh:".to_owned(), String::new()])
    );
    let none = FakeExec::new().otherwise(Ran {
        code: 1,
        ..Ran::default()
    });
    let probe = HostProbe::new(&env, &none, None, &rc);
    assert_eq!(probe.url_rewrites("/w"), Ok(vec![]));
}

// ── the checker failing ──────────────────────────────────────────────────────────────────────────────────────────

/// A checker that cannot read the host (the rc probe timed out) still refuses the plainest merge from its raw text,
/// warns once per failure, keeps no rc snapshot, and lets a harmless command run.
#[test]
fn a_checker_failure_falls_back_to_the_plain_text_and_warns_once() {
    let env = env_with(&[
        ("OVERLORD_SESSION", "Ann"),
        ("OVERLORD_PROFILE", "worker"),
        ("OVERLORD_STATE_DIR", "/nonexistent/state"),
    ]);
    let exec = FakeExec::new()
        .on(
            "bash -ic",
            Ran {
                code: 137,
                timed_out: true,
                ..Ran::default()
            },
        )
        .otherwise(Ran::code(1));
    let request = |command: &str, state: Value| json!({"tool": "bash", "input": {"command": command}, "cwd": "/w", "state": state});
    let first = check(&request("gh pr merge 1", Value::Null), &env, &exec).unwrap();
    assert_eq!(first["block"], true, "{first}");
    assert!(
        first["notify"]
            .as_str()
            .is_some_and(|n| n.contains("checker failed")),
        "{first}"
    );
    assert!(
        first["state"]["failing"]
            .as_str()
            .is_some_and(|f| f.contains("timed out")),
        "{first}"
    );
    assert_eq!(first["state"]["rc"], Value::Null, "{first}");
    let again = check(
        &request("gh pr merge 1", first["state"].clone()),
        &env,
        &exec,
    )
    .unwrap();
    assert_eq!(
        (&again["block"], &again["notify"]),
        (&json!(true), &Value::Null),
        "{again}"
    );
    let harmless = check(&request("ls", Value::Null), &env, &exec).unwrap();
    assert_eq!(harmless["block"], false, "{harmless}");
    assert!(harmless["notify"].is_string(), "{harmless}");
}
