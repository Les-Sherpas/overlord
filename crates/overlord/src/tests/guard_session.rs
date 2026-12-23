//! The TS guard session tests, translated: the kill-by-pattern and in-text
//! cases, the texts of `reason`, the session's identity, and the guard's checks over a fixed probe. Left out, with the
//! reason: the two `overlord-coordinator-unproven` cases (the rule is removed, design "Removed") and the `set-state`,
//! `waive` and `rewind` rows of "a main-only overlord verb" (the verbs leave the tree, layer 08 Deviation 3).

use std::cell::RefCell;
use std::collections::BTreeMap;

use crate::guard::DEFS_MARKER;
use crate::guard::check::{StandingMemo, check};
use crate::guard::host::HostProbe;
use crate::guard::session::{Guard, Identity, MERGE_TOLD, ROUTE_TO_MAIN, identity, reason};
use overlord_core::Env;
use overlord_core::exec::{FakeExec, Ran};
use overlord_core::guard::{Defs, Hit, Probe, ProbeError, RepoForm, RowRef, Rule, Standing};
use overlord_core::http::HttpRoute;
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
    fn config_all(&self, _: &str, _: &str) -> Result<Vec<String>, ProbeError> {
        Ok(Vec::new())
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
    fn config_all(&self, _: &str, _: &str) -> Result<Vec<String>, ProbeError> {
        Ok(Vec::new())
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
fn reason_for_a_merge_is_the_same_for_every_session_and_names_overlord_s_land() {
    let orchestrator = Standing::new(Some("orchestrator"), false);
    for standing in [worker(), orchestrator, main_session()] {
        for (rule, command) in [
            (Rule::GhPrMerge, "gh pr merge 5 --repo o/r --squash"),
            (Rule::GhPrMerge, "gh pr merge 5 --repo o/r --admin"),
            (Rule::GhApiMerge, "gh api -X PUT repos/o/r/pulls/5/merge"),
        ] {
            assert_eq!(
                reason(&hit(rule, command), Some(&standing)),
                format!(
                    "merge guard: refused before it ran (rule `{}`): {command}\n{MERGE_TOLD}",
                    rule.as_str()
                ),
                "{standing:?}"
            );
        }
    }
    assert!(MERGE_TOLD.contains("records the result with `merge_review`"));
    assert!(MERGE_TOLD.contains("Let Écluse handle bases it manages"));
    assert!(MERGE_TOLD.contains("`merge_call`"));
    assert!(!MERGE_TOLD.contains("--admin"));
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
        identity(&env_with(&[("OVERLORD_PROFILE", "documentalist")])),
        Some(Identity {
            session: None,
            standing: Some(Standing::new(Some("documentalist"), false)),
            key: None,
        })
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
fn a_command_that_is_not_text_is_refused_to_a_worker_and_left_to_the_main_session() {
    let defs = RefCell::new(Defs::empty());
    let exec = FakeExec::new();
    let worker_id = ident(ANN, Some(worker()));
    let got = check_as(
        &worker_id,
        &Fixed,
        &defs,
        &RefCell::new(None),
        "bash",
        json!({"command": 5}),
        &exec,
    );
    assert_eq!(got.unwrap().map(|h| h.rule), Some(Rule::ParseLimit));
    let main_id = ident(Some("Lead"), Some(main_session()));
    let got = check_as(
        &main_id,
        &Fixed,
        &defs,
        &RefCell::new(None),
        "bash",
        json!({"command": 5}),
        &exec,
    );
    assert_eq!(got, Ok(None));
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
    let fallback = Guard::fallback("bash", &json!({"command": "echo x\ngh pr merge 5"}), None);
    assert_eq!(
        fallback,
        Some(Hit {
            rule: Rule::UnparsedMerge,
            matched: "gh pr merge 5".to_owned(),
            in_text: false,
        })
    );
    assert_eq!(
        Guard::fallback(
            "bash",
            &json!({"command": "gh pr view 1"}),
            Some(&main_session())
        ),
        None
    );
    assert_eq!(Guard::fallback("read", &json!({"path": "x"}), None), None);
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
        let got = Guard::fallback(tool, &case["input"], Some(&main_session()));
        let want = case["matched"]
            .as_str()
            .map(|m| hit(Rule::UnparsedMerge, m));
        assert_eq!(got, want, "{case}");
        let Some(got) = got else {
            let line = case["worker"].as_str();
            let refused = Guard::fallback(tool, &case["input"], Some(&worker()));
            assert_eq!(
                refused,
                line.map(|m| hit(Rule::GuardUnavailable, m)),
                "{case}"
            );
            if let Some(refused) = refused {
                let text = reason(&refused, Some(&worker()));
                let lines: Vec<&str> = text.split('\n').collect();
                assert!(
                    lines[0].starts_with(vectors["unavailable_heading"].as_str().unwrap()),
                    "{text}"
                );
                assert_eq!(lines[1..], [vectors["unavailable_own"].as_str().unwrap()]);
            }
            continue;
        };
        for standing in [worker(), main_session()] {
            let text = reason(&got, Some(&standing));
            let lines: Vec<&str> = text.split('\n').collect();
            assert!(lines[0].starts_with(&format!("{heading}: ")), "{text}");
            assert_eq!(lines[1..], [vectors["own"].as_str().unwrap()]);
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
    let env2 = env_with(&[("OVERLORD_PROFILE", "documentalist")]);
    let quiet = FakeExec::new();
    let documentalist = Standing::new(Some("documentalist"), false);
    let id2 = ident(ANN, Some(documentalist.clone()));
    let g2 = Guard::new(&id2, &env2, &quiet, &Fixed, &defs, &from_env);
    assert_eq!(g2.standing(), Some(documentalist));
    assert!(quiet.calls().is_empty());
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

#[test]
fn the_host_probe_reads_every_value_of_a_config_key_an_empty_one_too() {
    let env = env_with(&[]);
    let rc = RefCell::new(None);
    let exec = FakeExec::new().on(
        "--get-all",
        Ran {
            code: 0,
            out: "refs/heads/a:refs/heads/b\0\0+x y\nz\0".to_owned(),
            ..Ran::default()
        },
    );
    let probe = HostProbe::new(&env, &exec, None, &rc);
    assert_eq!(
        probe.config_all("/w", "remote.origin.push"),
        Ok(vec![
            "refs/heads/a:refs/heads/b".to_owned(),
            String::new(),
            "+x y\nz".to_owned()
        ])
    );
    let unset = FakeExec::new().otherwise(Ran {
        code: 1,
        ..Ran::default()
    });
    let probe = HostProbe::new(&env, &unset, None, &rc);
    assert_eq!(probe.config_all("/w", "remote.origin.push"), Ok(vec![]));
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
    for command in [
        "jq '.sessions | keys' /nonexistent/state/session-host.json",
        "jq '.' notes.json",
    ] {
        let diagnostic = check(&request(command, Value::Null), &env, &exec).unwrap();
        assert_eq!(diagnostic["block"], true, "{diagnostic}");
        assert_eq!(diagnostic["rule"], Value::Null, "{diagnostic}");
        assert_eq!(diagnostic["call"], Value::Null, "{diagnostic}");
        assert!(
            diagnostic["reason"]
                .as_str()
                .is_some_and(|reason| reason.contains("checker is unavailable")),
            "{diagnostic}"
        );
    }
    for command in ["ls", "rg -F /nonexistent/state/session-host.json notes.txt"] {
        let harmless = check(&request(command, Value::Null), &env, &exec).unwrap();
        assert_eq!(harmless["block"], false, "{harmless}");
        assert!(harmless["notify"].is_string(), "{harmless}");
    }
}

// ── the vault rules ─────────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn a_vault_habit_is_refused_with_the_grant_tools_and_what_was_caught() {
    let text = reason(&hit(Rule::VaultHabit, "op read"), Some(&worker()));
    assert_eq!(
        text,
        format!(
            "overlord guard: refused before it ran (rule `vault-habit`): op read\nCredentials (passwords, tokens, keys) come only from unlock_vault, search_credential, get_credential and with_credentials. op read was refused.\n{ROUTE_TO_MAIN}"
        )
    );
}

#[test]
fn a_secret_scan_refusal_names_the_lines_and_how_to_clear_them() {
    let text = reason(
        &hit(
            Rule::SecretScan,
            "git commit: src/db.rs:12 (a value handed out by with_credentials)",
        ),
        Some(&worker()),
    );
    assert!(text.starts_with(
        "overlord guard: refused before it ran (rule `secret-scan`): git commit: src/db.rs:12 (a value handed out by with_credentials)\n"
    ));
    assert!(text.contains("with_credentials"), "{text}");
}

/// A worker's `git commit` checked against a fake overlordd that answers `POST /api/vault/scan` with `answer`.
fn commit_checked_against(answer: HttpRoute) -> Value {
    commit_checked_as(answer, false)
}

/// `git commit -m x` checked for a worker, or for the main session when `main`, against overlordd's scan `answer`.
fn commit_checked_as(answer: HttpRoute, main: bool) -> Value {
    let (profile, main_flag) = if main { ("lead", "1") } else { ("worker", "0") };
    let env = env_with(&[
        ("OVERLORD_SESSION", "Ann"),
        ("OVERLORD_PROFILE", profile),
        ("OVERLORD_MAIN", main_flag),
        ("OVERLORD_STATE_DIR", "/nonexistent/state"),
        ("OVERLORD_URL", "http://127.0.0.1:9"),
        ("OVERLORD_TOKEN", "ovl_a_test"),
    ])
    .with_http_route("http://127.0.0.1:9", answer);
    let exec = FakeExec::new()
        .on("bash -ic", Ran::ok(format!("\n{DEFS_MARKER}\n")))
        .otherwise(Ran::code(1));
    let request = json!({"tool": "bash", "input": {"command": "git commit -m x"}, "cwd": "/w", "state": null});
    check(&request, &env, &exec).unwrap()
}

fn json_reply(status: u16, body: &Value) -> http::Response<Vec<u8>> {
    http::Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(body.to_string().into_bytes())
        .unwrap()
}

#[test]
fn a_commit_holding_a_handed_out_value_is_refused_naming_file_and_line() {
    let reply = commit_checked_against(HttpRoute::from_fn(|request| {
        assert_eq!(request.uri().path(), "/api/vault/scan");
        let body: Value = serde_json::from_slice(request.body()).unwrap();
        assert_eq!(body, json!({"cwd": "/w", "kind": "commit"}));
        json_reply(
            200,
            &json!({"hits": [{"file": "a/b.rs", "line": 12, "what": "a value handed out by with_credentials"}]}),
        )
    }));
    assert_eq!(reply["block"], true, "{reply}");
    let reason = reply["reason"].as_str().unwrap();
    assert!(reason.contains("(rule `secret-scan`)"), "{reason}");
    assert!(
        reason.contains("a/b.rs:12 (a value handed out by with_credentials)"),
        "{reason}"
    );
}

#[test]
fn a_commit_with_no_hit_runs_without_a_warning() {
    let reply = commit_checked_against(HttpRoute::from_fn(|_| {
        json_reply(200, &json!({"scanned": "change", "hits": []}))
    }));
    assert_eq!(
        (&reply["block"], &reply["notify"]),
        (&json!(false), &Value::Null),
        "{reply}"
    );
}

#[test]
fn a_commit_where_no_checkout_is_yet_runs_without_a_warning() {
    for scanned in ["no_checkout", "no_commit"] {
        let reply = commit_checked_against(HttpRoute::from_fn(move |_| {
            json_reply(200, &json!({"scanned": scanned, "hits": []}))
        }));
        assert_eq!(
            (&reply["block"], &reply["notify"]),
            (&json!(false), &Value::Null),
            "{scanned}: {reply}"
        );
    }
}

#[test]
fn a_scan_overlordd_cannot_answer_refuses_a_worker_s_commit_and_lets_the_main_session_s_run_with_a_warning()
 {
    let answers = || {
        [
            HttpRoute::Refused,
            HttpRoute::from_fn(|_| json_reply(500, &json!({"error": "boom"}))),
            HttpRoute::from_fn(|_| json_reply(504, &json!({"error": "timed out"}))),
            HttpRoute::from_fn(|_| {
                json_reply(
                    409,
                    &json!({"error": "/w is a git checkout git cannot read"}),
                )
            }),
            HttpRoute::from_fn(|_| json_reply(200, &json!({"nothing": true}))),
        ]
    };
    for answer in answers() {
        let reply = commit_checked_as(answer, false);
        assert_eq!(reply["block"], true, "{reply}");
        assert!(
            reply["reason"]
                .as_str()
                .is_some_and(|r| r.contains("(rule `guard-unavailable`)")
                    && r.contains("only a `git commit` or `git push` waits for it")),
            "{reply}"
        );
        assert!(
            reply["notify"]
                .as_str()
                .is_some_and(|n| n.contains("secret scan unavailable")),
            "{reply}"
        );
    }
    for answer in answers() {
        let reply = commit_checked_as(answer, true);
        assert_eq!(reply["block"], false, "{reply}");
        assert!(
            reply["notify"]
                .as_str()
                .is_some_and(|n| n.contains("secret scan unavailable")),
            "{reply}"
        );
    }
}

#[test]
fn diagnostic_paths_treat_an_empty_state_override_as_the_default() {
    let env = env_with(&[("OVERLORD_SESSION", "Ann"), ("OVERLORD_STATE_DIR", "")]);
    let exec = FakeExec::new().otherwise(Ran::code(1));
    let request =
        |path: &str| json!({"tool": "read", "input": {"path": path}, "cwd": "/w", "state": null});
    let private = check(
        &request("/nonexistent/.local/state/overlord/session-host.json"),
        &env,
        &exec,
    )
    .unwrap();
    assert_eq!(private["block"], true, "{private}");
    assert_eq!(private["rule"], Value::Null, "{private}");
    let source = check(&request("/w/session-host.json"), &env, &exec).unwrap();
    assert_eq!(source["block"], false, "{source}");
}

#[test]
fn session_host_diagnostics_refuse_the_restore_store_even_for_main() {
    for main in [false, true] {
        let env = env_with(&[("OVERLORD_SESSION", "Ann")]);
        let id = identity(&env).unwrap();
        let defs = RefCell::new(Defs::empty());
        let memo = RefCell::new(Some(StandingMemo {
            standing: Some(Standing::new(Some("worker"), main)),
        }));
        let exec = FakeExec::new();
        let guard = Guard::new(&id, &env, &exec, &Fixed, &defs, &memo);
        // Verdicts only: nothing reads or creates a store.
        for (tool, input) in [
            (
                "bash",
                json!({"command": "jq -r '.sessions | keys[]' /state/session-host.json"}),
            ),
            (
                "run_process",
                json!({"command": "jq keys < session-host.json.tmp", "cwd": "/state"}),
            ),
            ("read", json!({"path": "/state/session-host.json:raw"})),
            (
                "grep",
                json!({"path": "/state/session-host.json.tmp", "pattern": "pid"}),
            ),
            ("glob", json!({"path": "/state/session-host.json"})),
        ] {
            let refused = guard.check(tool, &input, "/w").unwrap().unwrap();
            assert_eq!(refused.rule, Rule::SessionHostReach, "{tool}, main={main}");
            assert!(
                reason(&refused, memo.borrow().as_ref().unwrap().standing.as_ref())
                    .contains("overlord api get")
            );
            assert_eq!(refused.matched, "session-host.json");
            assert_eq!(
                guard.fallback_launch_store(tool, &input, "/w"),
                Some(refused)
            );
        }
        for (tool, input) in [
            (
                "bash",
                json!({"command": "overlord api get /sessions/Ann/status"}),
            ),
            (
                "bash",
                json!({"command": "rg -F /state/session-host.json crates"}),
            ),
            ("read", json!({"path": "/w/session-host.json"})),
            (
                "grep",
                json!({"path": "/w", "pattern": "/state/session-host.json"}),
            ),
            (
                "eval",
                json!({"code": r#"print("open('/state/session-host.json')")"#}),
            ),
            (
                "eval",
                json!({"code": "# open('/state/session-host.json')\nprint('ready')"}),
            ),
            (
                "bash",
                json!({"command": "jq '\"/state/session-host.json\"' notes.json"}),
            ),
        ] {
            assert_eq!(
                guard.check(tool, &input, "/w").unwrap(),
                None,
                "{tool}: {input}"
            );
        }
    }
}

#[test]
fn a_spinoff_s_guard_refuses_read_grep_and_glob_of_the_state_dir_s_secrets_and_lets_the_worktree_through()
 {
    let pairs: Vec<(String, String)> = crate::spinoff::spinoff_env().into_iter().collect();
    let borrowed: Vec<(&str, &str)> = pairs
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let env = env_with(&borrowed);
    let id = identity(&env).expect("a documentalist profile names a guarded session");
    assert_eq!(id.session, None);
    assert_eq!(
        id.standing,
        Some(Standing::new(Some("documentalist"), false))
    );

    let defs = RefCell::new(Defs::empty());
    let memo = RefCell::new(None);
    let exec = FakeExec::new();
    let guard = Guard::new(&id, &env, &exec, &Fixed, &defs, &memo);
    for (tool, input) in [
        ("read", json!({ "path": "/state/api-token" })),
        (
            "grep",
            json!({ "pattern": "a", "path": "/state/api-token" }),
        ),
        ("glob", json!({ "path": "/state/api-token" })),
    ] {
        let verdict = guard.check(tool, &input, "/w").unwrap();
        assert_eq!(
            verdict.map(|h| h.rule),
            Some(Rule::SessionHostReach),
            "{tool}"
        );
    }
    for (tool, input) in [
        ("read", json!({ "path": "/w/src/main.rs" })),
        ("grep", json!({ "pattern": "a", "path": "/w/src" })),
        ("glob", json!({ "path": "/w" })),
    ] {
        assert_eq!(guard.check(tool, &input, "/w").unwrap(), None, "{tool}");
    }
}
