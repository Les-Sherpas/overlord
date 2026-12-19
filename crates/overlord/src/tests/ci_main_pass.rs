//! overlordd's main-CI watch, one pass at a time: main's history and its Actions check runs answered by a scripted
//! `gh` (`FakeExec`), a dispatch that records the ticket it was given, and a recorded notify. The state file lives in
//! a temp dir, so a second pass sees what the first did.
#![allow(clippy::assert_is_empty)]

use crate::tests::notice_support::Told;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use crate::ci_main::pass::{CiConfig, CiDeps, CiHost, CiOutcome, CiTicket, ci_main};
use crate::rpc::backend::BoxFuture;
use crate::store::sessions::{NewSession, add_worker};
use crate::store::stored::store_value;
use crate::store::tickets::{NewTicket, add};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use overlord_core::Error;
use overlord_core::exec::{CallEnv, FakeExec, Ran};
use overlord_db::{Db, testdb};
use serde_json::{Value, json};

const KEY: &str = "/test/ci-main";
const REPO: &str = "o/r";
const T0: f64 = 1_795_600_800.0;

/// A sha whose first seven characters are `n` in hex padded to seven.
fn sha(n: u64) -> String {
    format!("{n:07x}{:033}", 0)
}

/// A recording dispatch: the ticket joins the db as a ticket of a session named `Fixer<n>`, unless told to refuse.
#[derive(Debug)]
struct Host<'a> {
    db: &'a Mutex<Db>,
    dispatched: Mutex<Vec<CiTicket>>,
    refuse: Mutex<Option<String>>,
}

impl CiHost for Host<'_> {
    fn dispatch<'a>(&'a self, key: &'a str, t: &'a CiTicket) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let Some(why) = self.refuse.lock().unwrap().clone() {
                return Err(Error::refused(why));
            }
            let n = {
                let mut sent = self.dispatched.lock().unwrap();
                sent.push(t.clone());
                sent.len()
            };
            let name = format!("Fixer{n}");
            let db = self.db.lock().unwrap();
            add_worker(
                &db,
                key,
                NewSession {
                    name: &name,
                    pane: Some("w1:p1"),
                    ..NewSession::default()
                },
                T0,
            )?;
            add(
                &db,
                key,
                &NewTicket {
                    slug: &t.slug,
                    title: &t.title,
                    body: &t.body,
                    session: Some(&name),
                    repo: None,
                    worktree: None,
                    branch: None,
                    opened_by: None,
                    project: None,
                    follows: None,
                },
                T0,
            )
            .map(|_| ())
        })
    }
}

/// One check of a commit's rollup: `(name, state, run)`, `state` a GraphQL conclusion (`SUCCESS`, `FAILURE`, …) or
/// `PENDING` for a run still going, `run` the Actions run it belongs to.
fn item(name: &str, state: &str, run: u64) -> Value {
    item_at(name, state, run, 1)
}

/// `item` on attempt `attempt` of the run: a rerun keeps the run id and posts a higher attempt.
fn item_at(name: &str, state: &str, run: u64, attempt: u64) -> Value {
    let url = format!("https://github.com/o/r/actions/runs/{run}/attempts/{attempt}");
    if state == "PENDING" {
        json!({"name": name, "status": "IN_PROGRESS", "detailsUrl": url})
    } else {
        json!({"name": name, "status": "COMPLETED", "conclusion": state, "detailsUrl": url})
    }
}

/// `item` linked to its job's page (`…/runs/<run>/job/<job>`), which names no attempt.
fn item_by_job(name: &str, state: &str, run: u64) -> Value {
    let url = format!("https://github.com/o/r/actions/runs/{run}/job/4201");
    if state == "PENDING" {
        json!({"name": name, "status": "IN_PROGRESS", "detailsUrl": url})
    } else {
        json!({"name": name, "status": "COMPLETED", "conclusion": state, "detailsUrl": url})
    }
}

/// Commit `n` of main with its checks; the rollup is `null` when there is none.
fn commit(n: u64, subject: &str, checks: &[Value]) -> Value {
    json!({"oid": sha(n), "messageHeadline": subject, "author": {"name": "Ada"},
    "committedDate": crate::date_parse::utc_iso(T0),
    "statusCheckRollup": if checks.is_empty() { Value::Null } else {
        json!({"contexts": {"nodes": checks}})
    }})
}

/// Commit `n`, the rust gate in `state` and the web gate green on run `run`.
fn ran(n: u64, state: &str, run: u64) -> Value {
    let web = if state == "FAILURE" { "SUCCESS" } else { state };
    commit(
        n,
        &format!("change {n} (#{n})"),
        &[
            item("main / rust", state, run),
            item("main / web", web, run),
        ],
    )
}

/// Commit `n`, the rust gate in `state` on the restart's attempt 2 of run `run` (`gh run rerun` keeps the run id),
/// the web gate green where it was.
fn reran(n: u64, state: &str, run: u64) -> Value {
    let web = if state == "FAILURE" { "SUCCESS" } else { state };
    commit(
        n,
        &format!("change {n} (#{n})"),
        &[
            item_at("main / rust", state, run, 2),
            item_at("main / web", web, run, 1),
        ],
    )
}

/// `ran`, its checks linked to their job's page: no attempt on either side of a restart.
fn ran_by_job(n: u64, state: &str, run: u64) -> Value {
    let web = if state == "FAILURE" { "SUCCESS" } else { state };
    commit(
        n,
        &format!("change {n} (#{n})"),
        &[
            item_by_job("main / rust", state, run),
            item_by_job("main / web", web, run),
        ],
    )
}

/// Commit `n`, its rust gate a check run whose link is no Actions run (an external reporter): it names no run.
fn external(n: u64, state: &str) -> Value {
    commit(
        n,
        &format!("change {n} (#{n})"),
        &[
            json!({"name": "main / rust", "status": "COMPLETED", "conclusion": state,
                 "detailsUrl": "https://ci.example/repos/3/pipeline/9/1"}),
        ],
    )
}

/// `gh api graphql` answering main's history, newest first.
fn history_ran(history: &[Value]) -> Ran {
    let reply =
        json!({"data": {"repository": {"ref": {"target": {"history": {"nodes": history}}}}}});
    Ran::ok(reply.to_string())
}

/// The exec a pass reads with: main's history, the Actions reads of a red `main / rust`, and a restart that answers.
fn reads(history: &[Value]) -> FakeExec {
    actions_reads()
        .on("graphql", history_ran(history))
        .on("run rerun", Ran::ok(""))
}

/// The Actions reads a red `main / rust` asks for: the run's jobs (`rust` failed at its `test` step) and that step's
/// log, a failing test.
fn actions_reads() -> FakeExec {
    let jobs = json!({"total_count": 2, "jobs": [
        {"id": 4201, "name": "rust", "conclusion": "FAILURE",
         "steps": [{"name": "clone", "conclusion": "success"}, {"name": "test", "conclusion": "failure"}]},
        {"id": 4202, "name": "web", "conclusion": "SUCCESS", "steps": []}]});
    let log = "running 40 tests\ntest api::login ... FAILED\n1\n";
    FakeExec::new()
        .on("actions/runs/9/jobs", Ran::ok(jobs.to_string()))
        .on("actions/runs/10/jobs", Ran::ok(jobs.to_string()))
        .on("actions/jobs/4201/logs", Ran::ok(log.to_owned()))
}

struct World {
    dir: tempfile::TempDir,
    db: Mutex<Db>,
    told: Told,
    config: CiConfig,
    /// Epoch seconds the pass runs at: a minute after every commit of the history was made.
    now: Mutex<f64>,
}

fn world() -> World {
    let db = testdb();
    init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
    World {
        dir: tempfile::tempdir().unwrap(),
        db: Mutex::new(db),
        told: Told::default(),
        config: CiConfig {
            workspace: KEY.to_owned(),
            repo: REPO.to_owned(),
            stale_after_secs: crate::config::stored::CI_STALE_AFTER_SECONDS,
        },
        now: Mutex::new(T0 + 60.0),
    }
}

impl World {
    fn state_file(&self) -> PathBuf {
        self.dir.path().join("ci-main.json")
    }

    async fn pass(&self, host: &Host<'_>, exec: &FakeExec) -> Result<CiOutcome, Error> {
        let now = *self.now.lock().unwrap();
        ci_main(&CiDeps {
            db: &self.db,
            notify: &self.told,
            host,
            exec,
            gh_env: &[("GH_TOKEN".to_owned(), "token-of-the-account".to_owned())],
            config: &self.config,
            state_file: &self.state_file(),
            now,
        })
        .await
    }

    fn host(&self) -> Host<'_> {
        Host {
            db: &self.db,
            dispatched: Mutex::new(Vec::new()),
            refuse: Mutex::new(None),
        }
    }

    fn add_open_ticket(&self) {
        let db = self.db.lock().unwrap();
        add_worker(
            &db,
            KEY,
            NewSession {
                name: "Fixer",
                pane: Some("w9:p1"),
                ..NewSession::default()
            },
            T0,
        )
        .unwrap();
        add(
            &db,
            KEY,
            &NewTicket {
                slug: "ci-main-0000003",
                title: "main is red",
                body: "",
                session: Some("Fixer"),
                repo: None,
                worktree: None,
                branch: None,
                opened_by: None,
                project: None,
                follows: None,
            },
            T0,
        )
        .unwrap();
    }
}

#[tokio::test]
async fn history_is_read_as_the_repository_account_from_mains_graphql_history() {
    let w = world();
    let host = w.host();
    let exec = FakeExec::new().on("graphql", history_ran(&[ran(5, "SUCCESS", 9)]));
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Green);
    let calls = exec.calls();
    let [only] = calls.as_slice() else {
        panic!("one gh call expected, got {calls:?}");
    };
    let argv = only.argv.join(" ");
    assert!(argv.starts_with("gh api graphql -f query="), "{argv}");
    assert!(
        argv.contains("statusCheckRollup { contexts(first: 100) { nodes {"),
        "{argv}"
    );
    assert!(
        argv.ends_with("-f owner=o -f name=r -f branch=refs/heads/main -F count=50"),
        "{argv}"
    );
    let expected = BTreeMap::from([("GH_TOKEN".to_owned(), "token-of-the-account".to_owned())]);
    assert_eq!(only.env, CallEnv::Add(expected));
}

#[tokio::test]
async fn a_head_with_no_check_yet_running_or_green_does_nothing() {
    let w = world();
    let host = w.host();
    for (history, outcome) in [
        (
            vec![commit(8, "new", &[]), ran(7, "FAILURE", 9)],
            CiOutcome::Idle,
        ),
        (
            vec![ran(8, "PENDING", 10), ran(7, "FAILURE", 9)],
            CiOutcome::Idle,
        ),
        (
            vec![ran(8, "SUCCESS", 10), ran(7, "FAILURE", 9)],
            CiOutcome::Green,
        ),
    ] {
        let exec = FakeExec::new().on("graphql", history_ran(&history));
        assert_eq!(w.pass(&host, &exec).await.unwrap(), outcome);
    }
    assert!(host.dispatched.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_cancelled_head_run_is_no_red_and_its_replacement_on_the_commit_answers_for_it() {
    let w = world();
    let host = w.host();
    let cancelled = |n: u64, run: u64| {
        commit(
            n,
            &format!("change {n} (#{n})"),
            &[
                item("main / rust", "CANCELLED", run),
                item("main / web", "CANCELLED", run),
            ],
        )
    };
    for (history, outcome) in [
        (
            vec![cancelled(8, 10), ran(7, "SUCCESS", 9)],
            CiOutcome::Idle,
        ),
        (
            vec![
                commit(
                    8,
                    "change 8 (#8)",
                    &[
                        item("main / rust", "CANCELLED", 10),
                        item("main / web", "CANCELLED", 10),
                        item("main / rust", "SUCCESS", 11),
                        item("main / web", "SUCCESS", 11),
                    ],
                ),
                ran(7, "SUCCESS", 9),
            ],
            CiOutcome::Green,
        ),
        (
            vec![
                commit(
                    8,
                    "change 8 (#8)",
                    &[
                        item("main / rust", "CANCELLED", 10),
                        item("main / web", "SUCCESS", 11),
                    ],
                ),
                ran(7, "SUCCESS", 9),
            ],
            CiOutcome::Idle,
        ),
    ] {
        let exec = FakeExec::new().on("graphql", history_ran(&history));
        assert_eq!(w.pass(&host, &exec).await.unwrap(), outcome);
        assert_eq!(exec.calls().len(), 1, "no Actions read, no restart");
    }
    assert!(host.dispatched.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_check_that_is_not_the_watchs_is_ignored() {
    let w = world();
    let host = w.host();
    let exec = FakeExec::new().on(
        "graphql",
        history_ran(&[commit(
            8,
            "feat: merged (#8)",
            &[item("pr / rust", "FAILURE", 12)],
        )]),
    );
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Idle);
    assert!(host.dispatched.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_red_head_is_restarted_once_and_a_second_red_opens_one_ticket() {
    let w = world();
    let host = w.host();

    let first = [
        ran(7, "FAILURE", 9),
        ran(6, "SUCCESS", 8),
        ran(5, "SUCCESS", 7),
    ];
    let exec = reads(&first);
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Restarted(9));
    let rerun: Vec<String> = exec
        .calls()
        .iter()
        .map(|c| c.argv.join(" "))
        .filter(|argv| argv.contains("run rerun"))
        .collect();
    assert_eq!(rerun, ["gh run rerun 9 --failed --repo o/r"], "{rerun:?}");
    assert!(host.dispatched.lock().unwrap().is_empty());

    assert_eq!(
        w.pass(&host, &exec).await.unwrap(),
        CiOutcome::Idle,
        "the restart has not reported yet"
    );
    assert_eq!(rerun.len(), 1, "restarted once");

    let second = [
        reran(7, "FAILURE", 9),
        ran(6, "SUCCESS", 8),
        ran(5, "SUCCESS", 7),
    ];
    let exec = reads(&second);
    assert_eq!(
        w.pass(&host, &exec).await.unwrap(),
        CiOutcome::Ticket("ci-main-0000007".to_owned())
    );
    let sent = host.dispatched.lock().unwrap().clone();
    let [ticket] = sent.as_slice() else {
        panic!("one ticket expected, got {sent:?}");
    };
    assert_eq!(ticket.slug, "ci-main-0000007");
    assert_eq!(
        ticket.repo, REPO,
        "the ticket works in the watched repository"
    );
    assert_eq!(ticket.title, "main is red at 0000007: main / rust failed");
    for part in [
        "on its first run and again on its restart: https://github.com/o/r/actions/runs/9",
        "### main / rust, step `test`\nhttps://github.com/o/r/actions/runs/9/attempts/2",
        "<untrusted origin=\"github-actions-log\">\n```\nrunning 40 tests\ntest api::login ... FAILED\n1\n```\n</untrusted>",
        "Last green run: https://github.com/o/r/actions/runs/8 at 0000006",
        "- 0000007 change 7 (#7) (Ada)",
        "None noted.",
    ] {
        assert!(
            ticket.body.contains(part),
            "{part:?} not in\n{}",
            ticket.body
        );
    }
    assert!(!ticket.body.contains("change 6"), "{}", ticket.body);

    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Idle);
    assert_eq!(host.dispatched.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_restart_whose_links_name_no_attempt_is_ticketed_when_red_after_its_pending_round() {
    let w = world();
    let host = w.host();
    let history = |state: &str| {
        [
            ran_by_job(7, state, 9),
            ran(6, "SUCCESS", 8),
            ran(5, "SUCCESS", 7),
        ]
    };

    let red = reads(&history("FAILURE"));
    assert_eq!(w.pass(&host, &red).await.unwrap(), CiOutcome::Restarted(9));
    assert_eq!(
        w.pass(&host, &red).await.unwrap(),
        CiOutcome::Idle,
        "a red read before the restart's jobs turn pending is still the first attempt's"
    );
    let pending = reads(&history("PENDING"));
    assert_eq!(w.pass(&host, &pending).await.unwrap(), CiOutcome::Idle);
    assert_eq!(
        w.pass(&host, &red).await.unwrap(),
        CiOutcome::Ticket("ci-main-0000007".to_owned()),
        "the pending round was kept across passes, so this red is the restart's"
    );
    assert_eq!(host.dispatched.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_head_that_goes_green_on_the_restart_opens_no_ticket_and_is_listed_in_the_next_one() {
    let w = world();
    let host = w.host();

    let red = [ran(5, "FAILURE", 7), ran(4, "SUCCESS", 6)];
    let exec = reads(&red);
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Restarted(7));
    // The restart's attempt 2 of run 7.
    let mut attempt2 = ran(5, "SUCCESS", 7);
    attempt2["statusCheckRollup"]["contexts"]["nodes"][0]["detailsUrl"] =
        json!("https://github.com/o/r/actions/runs/7/attempts/2");
    let green = FakeExec::new().on("graphql", history_ran(&[attempt2]));
    assert_eq!(w.pass(&host, &green).await.unwrap(), CiOutcome::Flaky(7));
    assert_eq!(w.pass(&host, &green).await.unwrap(), CiOutcome::Green);
    assert!(host.dispatched.lock().unwrap().is_empty());
    assert!(w.told.sent().is_empty());

    let broken = [ran(7, "FAILURE", 9), ran(5, "SUCCESS", 8)];
    let exec = reads(&broken);
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Restarted(9));
    let still = [reran(7, "FAILURE", 9), ran(5, "SUCCESS", 8)];
    let exec = reads(&still);
    assert!(matches!(
        w.pass(&host, &exec).await.unwrap(),
        CiOutcome::Ticket(_)
    ));
    let body = host.dispatched.lock().unwrap()[0].body.clone();
    assert!(
        body.contains(
            "- https://github.com/o/r/actions/runs/7 at 0000005: main / rust failed and passed on its restart"
        ),
        "{body}"
    );
}

#[tokio::test]
async fn a_red_head_whose_checks_link_no_run_is_ticketed_at_once() {
    let w = world();
    let host = w.host();
    let exec = FakeExec::new().on(
        "graphql",
        history_ran(&[external(7, "FAILURE"), ran(5, "SUCCESS", 7)]),
    );
    assert_eq!(
        w.pass(&host, &exec).await.unwrap(),
        CiOutcome::Ticket("ci-main-0000007".to_owned())
    );
    let body = host.dispatched.lock().unwrap()[0].body.clone();
    for part in [
        "not restarted: its check links no Actions run",
        "### main / rust\nhttps://ci.example/repos/3/pipeline/9/1",
        "(log unavailable: the check links no Actions run.)",
    ] {
        assert!(body.contains(part), "{part:?} not in\n{body}");
    }
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Idle);
}

#[tokio::test]
async fn a_failure_while_a_fix_ticket_is_open_is_told_to_its_session_not_ticketed_again() {
    let w = world();
    w.add_open_ticket();
    let host = w.host();
    let first = [ran(7, "FAILURE", 9), ran(5, "SUCCESS", 7)];
    let exec = reads(&first);
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Restarted(9));
    let second = [reran(7, "FAILURE", 9), ran(5, "SUCCESS", 7)];
    let exec = reads(&second);
    assert_eq!(
        w.pass(&host, &exec).await.unwrap(),
        CiOutcome::Appended("ci-main-0000003".to_owned())
    );
    assert!(host.dispatched.lock().unwrap().is_empty());
    let sent = w.told.sent();
    let [(to, text)] = sent.as_slice() else {
        panic!("one notice expected, got {sent:?}");
    };
    assert_eq!(to, "Fixer");
    assert!(
        text.starts_with("[ci-main-0000003] main is red again\nfrom overlord"),
        "{text}"
    );
    assert!(text.contains("test api::login ... FAILED"), "{text}");

    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Idle);
    assert_eq!(w.told.sent().len(), 1);
}

#[tokio::test]
async fn when_no_ticket_can_be_dispatched_the_main_session_is_told_once() {
    let w = world();
    let host = w.host();
    *host.refuse.lock().unwrap() = Some("no session could start".to_owned());
    let first = [ran(7, "FAILURE", 9), ran(5, "SUCCESS", 7)];
    let exec = reads(&first);
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Restarted(9));
    let second = [reran(7, "FAILURE", 9), ran(5, "SUCCESS", 7)];
    let exec = reads(&second);
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::MainTold);
    let sent = w.told.sent();
    let [(to, text)] = sent.as_slice() else {
        panic!("one notice expected, got {sent:?}");
    };
    assert_eq!(to, "Lead");
    assert!(
        text.starts_with("[ci-main] main is red; no fix ticket could start\nfrom overlord"),
        "{text}"
    );
    assert!(
        text.contains("could not be dispatched: no session could start"),
        "{text}"
    );

    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Idle);
    assert_eq!(w.told.sent().len(), 1);
}

#[tokio::test]
async fn a_failure_nobody_heard_of_is_tried_again_next_round() {
    let w = world();
    let host = w.host();
    *host.refuse.lock().unwrap() = Some("no session could start".to_owned());
    w.told.refuse(Some("main session is not running"));
    let first = [ran(7, "FAILURE", 9), ran(5, "SUCCESS", 7)];
    let exec = reads(&first);
    w.pass(&host, &exec).await.unwrap();

    let second = [reran(7, "FAILURE", 9), ran(5, "SUCCESS", 7)];
    let exec = reads(&second);
    let err = w.pass(&host, &exec).await.unwrap_err();
    assert!(
        err.message().contains("main session is not running"),
        "{}",
        err.message()
    );

    w.told.refuse(None);
    *host.refuse.lock().unwrap() = None;
    assert_eq!(
        w.pass(&host, &exec).await.unwrap(),
        CiOutcome::Ticket("ci-main-0000007".to_owned())
    );
}

#[tokio::test]
async fn a_github_error_is_the_rounds_and_changes_nothing() {
    let w = world();
    let host = w.host();
    let exec = FakeExec::new().on("graphql", Ran::code(1).with_err("HTTP 502"));
    let err = w.pass(&host, &exec).await.unwrap_err();
    assert!(err.message().contains("HTTP 502"), "{}", err.message());
    assert!(!w.state_file().exists());
}

#[tokio::test]
async fn a_restart_actions_refuses_is_the_rounds_and_is_tried_again() {
    let w = world();
    let host = w.host();
    let exec = FakeExec::new()
        .on(
            "run rerun",
            Ran::code(1).with_err("gh: run 9 cannot be rerun"),
        )
        .on("graphql", history_ran(&[ran(7, "FAILURE", 9)]));
    let err = w.pass(&host, &exec).await.unwrap_err();
    assert!(
        err.message().contains("gh run rerun 9"),
        "{}",
        err.message()
    );
    assert!(!w.state_file().exists());
    let exec = FakeExec::new()
        .on("run rerun", Ran::ok(""))
        .on("graphql", history_ran(&[ran(7, "FAILURE", 9)]));
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Restarted(9));
}

/// Release commit `n` (`chore(main): release 9.0.1`), the gates green on run `gate` and the release workflow in
/// `release` on run `release_run`.
fn release_commit(n: u64, release: &str, gate: u64, release_run: u64) -> Value {
    commit(
        n,
        "chore(main): release 9.0.1 (#1076)",
        &[
            item("main / rust", "SUCCESS", gate),
            item("main / web", "SUCCESS", gate),
            item("release / please", release, release_run),
        ],
    )
}

fn release_calls(exec: &FakeExec) -> Vec<String> {
    exec.calls()
        .iter()
        .map(|c| c.argv.join(" "))
        .filter(|argv| argv.contains("/releases/"))
        .collect()
}

#[tokio::test]
async fn a_release_step_red_on_a_release_already_cut_opens_no_ticket_and_restarts_nothing() {
    let w = world();
    let host = w.host();
    let history = [release_commit(8, "FAILURE", 11, 12), ran(7, "SUCCESS", 10)];
    let exec = FakeExec::new()
        .on("graphql", history_ran(&history))
        .on("releases/tags/v9.0.1", Ran::ok("42"));
    assert_eq!(
        w.pass(&host, &exec).await.unwrap(),
        CiOutcome::ReleaseCut("v9.0.1".to_owned())
    );
    assert_eq!(
        release_calls(&exec),
        ["gh api repos/o/r/releases/tags/v9.0.1 --jq .id"]
    );
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Idle);
    assert_eq!(release_calls(&exec).len(), 1, "asked once per commit");
    assert!(host.dispatched.lock().unwrap().is_empty());
    assert!(w.told.sent().is_empty());
}

#[tokio::test]
async fn a_release_step_red_without_its_release_or_beside_another_red_check_is_a_red_main() {
    let w = world();
    let host = w.host();
    let exec = FakeExec::new()
        .on(
            "graphql",
            history_ran(&[release_commit(8, "FAILURE", 11, 12)]),
        )
        .on(
            "releases/tags/v9.0.1",
            Ran::code(1).with_err("gh: Not Found (HTTP 404)"),
        )
        .on("run rerun", Ran::ok(""));
    assert_eq!(
        w.pass(&host, &exec).await.unwrap(),
        CiOutcome::Restarted(12)
    );

    let w = world();
    let host = w.host();
    let both = commit(
        8,
        "chore(main): release 9.0.1 (#1076)",
        &[
            item("main / rust", "FAILURE", 11),
            item("release / please", "FAILURE", 11),
        ],
    );
    let exec = FakeExec::new()
        .on("graphql", history_ran(&[both]))
        .on("releases/tags/v9.0.1", Ran::ok("42"))
        .on("run rerun", Ran::ok(""));
    assert_eq!(
        w.pass(&host, &exec).await.unwrap(),
        CiOutcome::Restarted(11)
    );
    assert!(release_calls(&exec).is_empty());

    let w = world();
    let host = w.host();
    let not_a_release = commit(
        9,
        "fix: a change (#9)",
        &[item("release / please", "FAILURE", 12)],
    );
    let exec = FakeExec::new()
        .on("graphql", history_ran(&[not_a_release]))
        .on("releases/tags", Ran::ok("42"))
        .on("run rerun", Ran::ok(""));
    assert_eq!(
        w.pass(&host, &exec).await.unwrap(),
        CiOutcome::Restarted(12)
    );
    assert!(release_calls(&exec).is_empty());
}

#[tokio::test]
async fn a_release_lookup_github_refuses_is_the_rounds_and_is_tried_again() {
    let w = world();
    let host = w.host();
    let exec = FakeExec::new()
        .on(
            "graphql",
            history_ran(&[release_commit(8, "FAILURE", 11, 12)]),
        )
        .on("releases/tags/v9.0.1", Ran::code(1).with_err("HTTP 502"));
    let err = w.pass(&host, &exec).await.unwrap_err();
    assert!(err.message().contains("HTTP 502"), "{}", err.message());
    assert!(host.dispatched.lock().unwrap().is_empty());
}

#[test]
fn the_config_reads_the_workspaces_repository_and_is_none_while_it_is_empty() {
    let db = testdb();
    init_workspace(&db, KEY, "Q", T0, &WorkspaceFields::default()).unwrap();
    assert_eq!(CiConfig::of_workspace(&db, KEY).unwrap(), None);
    store_value(&db, KEY, "ci-main.repo", "a/b", T0).unwrap();
    assert_eq!(
        CiConfig::of_workspace(&db, KEY).unwrap(),
        Some(CiConfig {
            workspace: KEY.to_owned(),
            repo: "a/b".to_owned(),
            stale_after_secs: crate::config::stored::CI_STALE_AFTER_SECONDS,
        })
    );
}

#[test]
fn the_settings_check_refuses_a_repository_that_is_no_owner_name() {
    use crate::ci_main::pass::check_repo;
    assert!(check_repo("acme/app").is_ok());
    for bad in ["acme", "acme/", "/app", "a/b/c", "a b/c"] {
        assert!(check_repo(bad).is_err(), "{bad}");
    }
}

#[tokio::test]
async fn a_ticket_names_what_it_could_not_read_instead_of_failing() {
    let w = world();
    let host = w.host();
    let red = [ran(7, "FAILURE", 9), ran(5, "SUCCESS", 7)];
    let exec = reads(&red);
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Restarted(9));
    let second = [reran(7, "FAILURE", 9), ran(5, "SUCCESS", 7)];
    let exec = FakeExec::new()
        .on("graphql", history_ran(&second))
        .on("actions/runs/9/jobs", Ran::code(1).with_err("HTTP 502"));
    assert_eq!(
        w.pass(&host, &exec).await.unwrap(),
        CiOutcome::Ticket("ci-main-0000007".to_owned())
    );
    let body = host.dispatched.lock().unwrap()[0].body.clone();
    assert!(
        body.contains("(log unavailable: gh api repos/o/r/actions/runs/9/jobs: HTTP 502"),
        "{body}"
    );
}

#[tokio::test]
async fn a_failed_head_with_no_green_commit_in_the_history_says_the_whole_span_is_open() {
    let w = world();
    let host = w.host();
    let first = [
        ran(7, "FAILURE", 9),
        ran(6, "FAILURE", 8),
        commit(5, "x", &[]),
    ];
    let exec = reads(&first);
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Restarted(9));
    let second = [
        reran(7, "FAILURE", 9),
        ran(6, "FAILURE", 8),
        commit(5, "x", &[]),
    ];
    let exec = reads(&second);
    assert!(matches!(
        w.pass(&host, &exec).await.unwrap(),
        CiOutcome::Ticket(_)
    ));
    let body = host.dispatched.lock().unwrap()[0].body.clone();
    assert!(
        body.contains("No green run among main's last 50 commits: the whole span is open."),
        "{body}"
    );
}

#[tokio::test]
async fn a_session_that_cannot_be_told_of_the_new_failure_still_counts_as_appended() {
    let w = world();
    w.add_open_ticket();
    w.told.refuse(Some("Fixer is not running"));
    let host = w.host();
    let first = [ran(7, "FAILURE", 9), ran(5, "SUCCESS", 7)];
    let exec = reads(&first);
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Restarted(9));
    let second = [reran(7, "FAILURE", 9), ran(5, "SUCCESS", 7)];
    let exec = reads(&second);
    assert_eq!(
        w.pass(&host, &exec).await.unwrap(),
        CiOutcome::Appended("ci-main-0000003".to_owned())
    );
    assert!(w.told.sent().is_empty());
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Idle);
}

#[tokio::test]
async fn a_head_with_no_check_after_fifteen_minutes_is_told_to_the_main_session_once() {
    let w = world();
    let host = w.host();
    let exec = FakeExec::new().on(
        "graphql",
        history_ran(&[commit(8, "feat: merged (#8)", &[]), ran(7, "SUCCESS", 9)]),
    );

    *w.now.lock().unwrap() = T0 + 14.0 * 60.0;
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Idle);
    assert!(w.told.sent().is_empty());

    *w.now.lock().unwrap() = T0 + 16.0 * 60.0;
    assert_eq!(
        w.pass(&host, &exec).await.unwrap(),
        CiOutcome::Stale(sha(8))
    );
    let sent = w.told.sent();
    let [(to, text)] = sent.as_slice() else {
        panic!("one notice expected, got {sent:?}");
    };
    assert_eq!(to, "Lead");
    for part in [
        "[ci-main] main's head has no check\nfrom overlord",
        "Main's head 0000008 (feat: merged (#8))",
        "over 15 minutes ago",
    ] {
        assert!(text.contains(part), "{part:?} not in\n{text}");
    }

    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Idle);
    assert_eq!(w.told.sent().len(), 1, "said once for this commit");
    assert!(host.dispatched.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_failed_release_job_on_a_commit_of_main_is_told_to_the_main_session_once() {
    let w = world();
    let host = w.host();
    let exec = FakeExec::new().on(
        "graphql",
        history_ran(&[
            ran(8, "SUCCESS", 12),
            commit(
                7,
                "chore(main): release 8.3.0 (#7)",
                &[
                    item("main / rust", "SUCCESS", 9),
                    item("release / macos", "FAILURE", 10),
                    item("release / tap", "SUCCESS", 10),
                ],
            ),
        ]),
    );
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Green);
    let sent = w.told.sent();
    let [(to, text)] = sent.as_slice() else {
        panic!("one notice expected, got {sent:?}");
    };
    assert_eq!(to, "Lead");
    for part in [
        "[ci-main] a release pipeline failed\nfrom overlord",
        "0000007 (chore(main): release 8.3.0 (#7))",
        "- release / macos: https://github.com/o/r/actions/runs/10/attempts/1",
        "`tag=vX.Y.Z`",
    ] {
        assert!(text.contains(part), "{part:?} not in\n{text}");
    }
    assert!(
        !text.contains("release / tap"),
        "a green release job is not listed"
    );

    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Green);
    assert_eq!(w.told.sent().len(), 1, "said once for this commit");
    assert!(
        host.dispatched.lock().unwrap().is_empty(),
        "no fix ticket: main is green"
    );
}

#[tokio::test]
async fn a_release_job_never_changes_what_main_head_says() {
    let w = world();
    let host = w.host();
    let exec = FakeExec::new().on(
        "graphql",
        history_ran(&[commit(
            8,
            "chore(main): release 8.3.0 (#8)",
            &[
                item("main / rust", "SUCCESS", 12),
                item("release / macos", "FAILURE", 13),
            ],
        )]),
    );
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Green);
    assert!(
        host.dispatched.lock().unwrap().is_empty(),
        "no restart for a release job"
    );
}

#[tokio::test]
async fn a_head_whose_check_arrives_after_the_stale_notice_is_judged_as_usual() {
    let w = world();
    let host = w.host();
    *w.now.lock().unwrap() = T0 + 30.0 * 60.0;
    let missing = FakeExec::new().on(
        "graphql",
        history_ran(&[commit(8, "feat: merged (#8)", &[]), ran(7, "SUCCESS", 9)]),
    );
    assert_eq!(
        w.pass(&host, &missing).await.unwrap(),
        CiOutcome::Stale(sha(8))
    );
    let red = [ran(8, "FAILURE", 12), ran(7, "SUCCESS", 9)];
    let exec = reads(&red);
    assert_eq!(
        w.pass(&host, &exec).await.unwrap(),
        CiOutcome::Restarted(12)
    );
}

#[tokio::test]
async fn a_head_with_a_pending_check_is_never_stale_however_old() {
    let w = world();
    let host = w.host();
    *w.now.lock().unwrap() = T0 + 24.0 * 3600.0;
    let exec = FakeExec::new().on("graphql", history_ran(&[ran(8, "PENDING", 12)]));
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Idle);
    assert!(w.told.sent().is_empty());
}

#[tokio::test]
async fn a_stale_notice_nobody_heard_is_tried_again_next_round() {
    let w = world();
    let host = w.host();
    *w.now.lock().unwrap() = T0 + 30.0 * 60.0;
    w.told.refuse(Some("main session is not running"));
    let exec = FakeExec::new().on(
        "graphql",
        history_ran(&[commit(8, "feat: merged (#8)", &[])]),
    );
    let err = w.pass(&host, &exec).await.unwrap_err();
    assert!(
        err.message().contains("main session is not running"),
        "{}",
        err.message()
    );
    w.told.refuse(None);
    assert_eq!(
        w.pass(&host, &exec).await.unwrap(),
        CiOutcome::Stale(sha(8))
    );
}

/// The workspace's orchestrator `Orch`, and, with `slot`, a live merge slot on the watched repository.
fn orchestrator(w: &World, slot: bool) {
    let db = w.db.lock().unwrap();
    db.conn()
        .execute_batch(&format!(
            "INSERT INTO sessions (profile, workspace, name, created_ts) VALUES ('orchestrator', '{KEY}', 'Orch', {T0})"
        ))
        .unwrap();
    if slot {
        db.conn()
            .execute_batch(&format!(
                "INSERT INTO subjects (workspace, slug, title, created_ts) VALUES ('{KEY}', 'fix', '', {T0});
                 INSERT INTO merge_slot (workspace, slot_no, repo, pr, base, slug, session, head_sha, state, ordered_ts,
                                         phase_ts, updated_ts)
                 VALUES ('{KEY}', 1, 'O/R', 5, 'main', 'fix', 'Ann', '{}', 'preparing', {T0}, {T0}, {T0})",
                sha(1)
            ))
            .unwrap();
    }
}

/// What `Orch` was sent: each notice's text.
fn told_orchestrator(w: &World) -> Vec<String> {
    w.told
        .sent()
        .into_iter()
        .filter(|(to, _)| to == "Orch")
        .map(|(_, text)| text)
        .collect()
}

#[tokio::test]
async fn a_red_main_acted_on_tells_the_orchestrator_once_only_while_its_repository_has_a_live_slot()
{
    for slot in [false, true] {
        let w = world();
        orchestrator(&w, slot);
        let host = w.host();
        let first = [ran(7, "FAILURE", 9), ran(5, "SUCCESS", 7)];
        let exec = reads(&first);
        assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Restarted(9));
        let second = [reran(7, "FAILURE", 9), ran(5, "SUCCESS", 7)];
        let exec = reads(&second);
        assert_eq!(
            w.pass(&host, &exec).await.unwrap(),
            CiOutcome::Ticket("ci-main-0000007".to_owned())
        );
        assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Idle);
        let told = told_orchestrator(&w);
        if !slot {
            assert!(told.is_empty(), "no live slot, no notice: {told:?}");
            continue;
        }
        let [text] = told.as_slice() else {
            panic!("one notice expected, got {told:?}");
        };
        for part in [
            format!(
                "[merge] CI red o/r#main push {}: main / rust https://github.com/o/r/actions/runs/9/attempts/2\nfrom overlord",
                sha(7)
            ),
            "overlord opened the fix ticket `ci-main-0000007`. A red base holds its calls"
                .to_owned(),
            r#""notice":"ci-red","version":1,"on":"push","branch":"main","repo":"o/r""#.to_owned(),
        ] {
            assert!(text.contains(&part), "{part:?} not in\n{text}");
        }
    }
}

#[tokio::test]
async fn a_failed_release_job_tells_the_orchestrator_once_while_its_repository_has_a_live_slot() {
    let w = world();
    orchestrator(&w, true);
    let host = w.host();
    let exec = FakeExec::new().on(
        "graphql",
        history_ran(&[
            ran(8, "SUCCESS", 12),
            commit(
                7,
                "chore(main): release 8.3.0 (#7)",
                &[
                    item("main / rust", "SUCCESS", 9),
                    item("release / macos", "FAILURE", 10),
                    item("release / tap", "SUCCESS", 10),
                ],
            ),
        ]),
    );
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Green);
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Green);
    let told = told_orchestrator(&w);
    let [text] = told.as_slice() else {
        panic!("one notice expected, got {told:?}");
    };
    assert!(
        text.starts_with(&format!(
            "[merge] CI red o/r tag {}: release / macos https://github.com/o/r/actions/runs/10/attempts/1\nfrom overlord\n\n\
             A release job of o/r failed on 0000007: overlord told the main session",
            sha(7)
        )),
        "{text}"
    );
}
