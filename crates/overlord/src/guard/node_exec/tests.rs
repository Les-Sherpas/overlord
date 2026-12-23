#![allow(clippy::unwrap_used, clippy::panic)]

use overlord_core::Env;
use overlord_db::{Db, testdb};
use overlord_node_proto::ExecBody;

use super::refusal;
use crate::config::stored::{FORCE_PUSH, PROTECTED_PUSH};
use crate::store::stored::store_value;
use crate::store::workspaces::{WorkspaceFields, init_workspace};

const KEY: &str = "/test/node-exec";
const LEAD: &str = "Lead";
const T0: f64 = 1_800_000_000.0;

fn world() -> Db {
    let db = testdb();
    init_workspace(&db, KEY, LEAD, T0, &WorkspaceFields::default()).unwrap();
    db
}

fn exec(argv: &[&str]) -> ExecBody {
    ExecBody {
        request: String::new(),
        argv: argv.iter().map(|w| (*w).to_owned()).collect(),
        cwd: None,
        timeout_s: 60,
        stdin: None,
    }
}

/// `--cmd`'s body: `/bin/sh -c <cmd>`.
fn shell(cmd: &str) -> ExecBody {
    exec(&["/bin/sh", "-c", cmd])
}

fn verdict(db: &Db, body: &ExecBody) -> Option<String> {
    refusal(db, &Env::empty(), KEY, LEAD, body, T0).unwrap()
}

fn assert_refused(db: &Db, body: &ExecBody, rule: &str) {
    let text = verdict(db, body).unwrap_or_else(|| panic!("{:?} ran", body.argv));
    assert!(
        text.contains("refused before it ran") && text.contains(&format!("rule `{rule}`")),
        "{:?}: {text}",
        body.argv
    );
}

#[test]
fn a_vault_read_with_a_raw_session_key_is_refused_as_a_session_s_own_command_is() {
    let db = world();
    assert_refused(
        &db,
        &shell("op --session abc123 item get github"),
        "vault-habit",
    );
    assert_refused(
        &db,
        &exec(&["op", "--session", "abc123", "item", "get", "github"]),
        "vault-habit",
    );
    assert_refused(
        &db,
        &shell("OP_SESSION_my=abc123 op item get github --reveal"),
        "vault-habit",
    );
    assert_refused(
        &db,
        &exec(&[
            "env",
            "OP_SESSION_my=abc123",
            "op",
            "item",
            "get",
            "github",
            "--fields",
            "password",
        ]),
        "vault-habit",
    );
    assert_refused(&db, &shell("echo \"$OP_SESSION_my\""), "vault-habit");
    let text = verdict(&db, &shell("op --session abc123 item get github")).unwrap();
    assert!(!text.contains("abc123"), "the key is never shown: {text}");
}

#[test]
fn a_merge_is_refused_on_a_node_as_anywhere() {
    let db = world();
    assert_refused(&db, &shell("gh pr merge 12 --squash"), "gh-pr-merge");
    assert_refused(
        &db,
        &exec(&["gh", "pr", "merge", "12", "--admin"]),
        "gh-pr-merge",
    );
    assert_refused(
        &db,
        &exec(&["gh", "api", "-X", "PUT", "repos/o/r/pulls/12/merge"]),
        "gh-api-merge",
    );
}

#[test]
fn a_remote_diagnostic_does_not_use_the_central_restore_directory() {
    let db = world();
    let env = Env::empty().with("OVERLORD_STATE_DIR", "/synthetic-central");
    let remote_file = "/synthetic-central/session-host.json";
    for body in [
        exec(&["jq", "keys", remote_file]),
        shell(&format!("jq keys < {remote_file}")),
    ] {
        assert_eq!(refusal(&db, &env, KEY, LEAD, &body, T0).unwrap(), None);
    }
}

#[test]
fn a_script_on_a_shell_s_stdin_is_judged_as_the_shell_runs_it() {
    let db = world();
    let mut script = exec(&["/bin/sh", "-s"]);
    script.stdin = Some("set -u\nOVERLORD_NODE_EXEC_STDIN\ngh pr merge 3\n".to_owned());
    assert_refused(&db, &script, "gh-pr-merge");
    script.stdin = Some("uname -a\ndf -h /\n".to_owned());
    assert_eq!(verdict(&db, &script), None);
}

#[test]
fn a_script_file_on_the_node_is_refused_unread_not_passed() {
    let db = world();
    for body in [
        shell("sh /tmp/x.sh"),
        exec(&["/bin/sh", "/tmp/x.sh"]),
        exec(&["python3", "/tmp/x.py"]),
        shell("./x.sh"),
        shell("cat /tmp/x.sh | sh"),
    ] {
        let text = verdict(&db, &body).unwrap_or_else(|| panic!("{:?} ran", body.argv));
        assert!(
            text.contains("not readable from the central"),
            "{:?}: {text}",
            body.argv
        );
    }
    assert_eq!(
        verdict(&db, &shell("printf 'gh pr merge 5\\n' > /tmp/x.sh")),
        None
    );
}

#[test]
fn a_push_to_a_protected_branch_follows_the_workspace_s_push_ladder() {
    let db = world();
    assert_refused(&db, &shell("git push origin main"), "git-push-protected");
    assert_refused(
        &db,
        &exec(&["git", "push", "origin", "main"]),
        "git-push-protected",
    );
    let by_url = exec(&["git", "push", "https://github.com/o/r", "HEAD:main"]);
    assert_refused(&db, &by_url, "git-push-protected");

    store_value(&db, KEY, PROTECTED_PUSH, "off", T0).unwrap();
    assert_eq!(
        verdict(&db, &by_url),
        None,
        "`off` lets a plain push through"
    );
    let recorded: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM protected_push_event WHERE workspace=?1 AND repo='o/r' AND branch='main'",
            [KEY],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(recorded, 1, "the push it let through is recorded");
    assert_refused(
        &db,
        &exec(&[
            "git",
            "push",
            "--force",
            "https://github.com/o/r",
            "HEAD:main",
        ]),
        "git-push-protected",
    );
}

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

/// `git push` to `main` of `o/r` by URL, with `flags` before the remote and `spec` as its refspec.
fn push_main(flags: &[&str], spec: &str) -> ExecBody {
    let mut argv = vec!["git", "push"];
    argv.extend_from_slice(flags);
    argv.extend_from_slice(&["https://github.com/o/r", spec]);
    exec(&argv)
}

/// The pushes of `main` the audit trail holds: each `pushed` event's detail, oldest first.
fn pushed_details(db: &Db) -> Vec<String> {
    let mut stmt = db
        .conn()
        .prepare(
            "SELECT detail FROM protected_push_event
              WHERE workspace=?1 AND repo='o/r' AND branch='main' AND kind='pushed' ORDER BY id",
        )
        .unwrap();
    stmt.query_map([KEY], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<String>>>()
        .unwrap()
}

/// Each `guard.push-force` mode against a plain push, `--force`, `+main`, a bare lease, a pinned lease and a deletion,
/// with `guard.push` at `off` (so a plain push goes through): what passes, and that each push let through lands in the
/// audit trail with how it forced. A deletion is refused in every mode.
#[test]
fn each_force_push_mode_lets_through_only_its_force_pushes_and_records_them() {
    let lease = format!("--force-with-lease=main:{SHA}");
    let cases: [(&str, ExecBody); 7] = [
        ("plain", push_main(&[], "HEAD:main")),
        ("--force", push_main(&["--force"], "HEAD:main")),
        ("+main", push_main(&[], "+HEAD:main")),
        (
            "bare lease",
            push_main(&["--force-with-lease"], "HEAD:main"),
        ),
        (
            "unpinned lease",
            push_main(&["--force-with-lease=main"], "HEAD:main"),
        ),
        ("pinned lease", push_main(&[lease.as_str()], "HEAD:main")),
        ("deletion", push_main(&["--delete"], "main")),
    ];
    for (mode, passes) in [
        ("refuse", ["plain"].as_slice()),
        ("ask", &["plain"]),
        ("with-lease", &["plain", "pinned lease"]),
        (
            "allow",
            &[
                "plain",
                "--force",
                "+main",
                "bare lease",
                "unpinned lease",
                "pinned lease",
            ],
        ),
    ] {
        let db = world();
        store_value(&db, KEY, PROTECTED_PUSH, "off", T0).unwrap();
        store_value(&db, KEY, FORCE_PUSH, mode, T0).unwrap();
        for (name, body) in &cases {
            let ran = verdict(&db, body).is_none();
            assert_eq!(ran, passes.contains(name), "{mode}: {name}");
            if !ran {
                assert_refused(&db, body, "git-push-protected");
            }
        }
        let forced = passes.len() - 1;
        let details = pushed_details(&db);
        assert_eq!(details.len(), passes.len(), "{mode}: {details:?}");
        assert_eq!(
            details.iter().filter(|d| d.starts_with("force")).count(),
            forced,
            "{mode}: {details:?}"
        );
        if passes.contains(&"pinned lease") {
            assert!(
                details.iter().any(
                    |d| d == &format!("force (lease on {}) at {FORCE_PUSH} {mode}", &SHA[..12])
                ),
                "{mode}: {details:?}"
            );
        }
    }
}

/// Under `ask`, a force push waits for the user's yes to that branch for that session; the yes lets one force push
/// through, of any kind, and that push spends it. `guard.push` at `on` refuses every force push whatever the mode.
#[test]
fn an_ask_force_yes_covers_one_force_push_and_guard_push_on_refuses_them_all() {
    let db = world();
    store_value(&db, KEY, PROTECTED_PUSH, "ask-every-time", T0).unwrap();
    store_value(&db, KEY, FORCE_PUSH, "ask", T0).unwrap();
    let force = push_main(&["--force"], "HEAD:main");
    assert_refused(&db, &force, "git-push-protected");
    crate::merge::push_grants::grant_force(
        &db,
        KEY,
        "o/r",
        "main",
        LEAD,
        crate::merge::push_grants::Tips::default(),
        LEAD,
        T0,
    )
    .unwrap();
    assert_refused(&db, &push_main(&[], "HEAD:main"), "git-push-protected");
    assert_eq!(verdict(&db, &force), None, "the force yes lets it through");
    assert_eq!(
        pushed_details(&db),
        [format!("force (no lease) at {FORCE_PUSH} ask")]
    );
    assert_refused(&db, &force, "git-push-protected");
    assert_refused(&db, &push_main(&["--delete"], "main"), "git-push-protected");

    // A yes naming the old tip covers only a lease pinning that tip.
    crate::merge::push_grants::grant_force(
        &db,
        KEY,
        "o/r",
        "main",
        LEAD,
        crate::merge::push_grants::Tips {
            old: Some(&SHA[..7]),
            new: None,
        },
        LEAD,
        T0,
    )
    .unwrap();
    assert_refused(&db, &force, "git-push-protected");
    assert_refused(
        &db,
        &push_main(&["--force-with-lease=main:fedcba9"], "HEAD:main"),
        "git-push-protected",
    );
    assert_eq!(
        verdict(
            &db,
            &push_main(&[&format!("--force-with-lease=main:{SHA}")], "HEAD:main")
        ),
        None
    );

    store_value(&db, KEY, PROTECTED_PUSH, "on", T0).unwrap();
    store_value(&db, KEY, FORCE_PUSH, "allow", T0).unwrap();
    assert_refused(&db, &force, "git-push-protected");
    assert_refused(
        &db,
        &push_main(&[&format!("--force-with-lease=main:{SHA}")], "HEAD:main"),
        "git-push-protected",
    );
}

#[test]
fn a_command_whose_push_target_lives_in_the_node_s_git_state_is_refused_not_guessed() {
    let db = world();
    let text = verdict(&db, &shell("cd /repo && git push")).unwrap();
    assert!(text.contains("not readable from the central"), "{text}");
}

#[test]
fn reads_and_a_plain_ssh_run() {
    let db = world();
    for body in [
        exec(&["readlink", "-f", "/usr/local/bin/omp"]),
        shell("readlink ~/.local/bin/overlord"),
        exec(&["ls", "-la", "/Users/loup/code"]),
        shell("ls -la ~ | head"),
        exec(&["ssh", "builder", "uptime"]),
        shell("ssh builder 'df -h /'"),
        shell("git -C /repo status && git log --oneline -3"),
    ] {
        assert_eq!(verdict(&db, &body), None, "{:?}", body.argv);
    }
}
