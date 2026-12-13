//! overlordd's main-CI watch, one pass at a time: main's history and its Woodpecker statuses answered by a scripted
//! `gh` (`FakeExec`), the Woodpecker API by an in-process route, a dispatch that records the ticket it was given, and a
//! recorded notify. The state file lives in a temp dir, so a second pass sees what the first did.
#![allow(clippy::assert_is_empty)]

use crate::tests::notice_support::Told;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use crate::ci_main::pass::{CiConfig, CiDeps, CiHost, CiOutcome, CiTicket, ci_main};
use crate::ci_main::woodpecker::WoodpeckerApi;
use crate::rpc::backend::BoxFuture;
use crate::store::sessions::{NewSession, add_worker};
use crate::store::stored::store_value;
use crate::store::tickets::{NewTicket, add};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use overlord_core::exec::{CallEnv, FakeExec, Ran};
use overlord_core::http::{HttpClient, HttpRoute};
use overlord_core::{Env, Error};
use overlord_db::{Db, testdb};
use overlord_testkit::json_reply;
use serde_json::{Value, json};

const KEY: &str = "/test/ci-main";
const REPO: &str = "o/r";
const SERVER: &str = "https://ci.example";
const TOKEN: &str = "woodpecker-token";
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
                },
                T0,
            )
            .map(|_| ())
        })
    }
}

/// Commit `n` of main with its Woodpecker statuses: `(workflow, GraphQL state, pipeline)`; a workflow named
/// `tag/<name>` is a tag pipeline's.
fn commit(n: u64, subject: &str, statuses: &[(&str, &str, u64)]) -> Value {
    let contexts: Vec<Value> = statuses
        .iter()
        .enumerate()
        .map(|(pid, (name, state, pipeline))| {
            let context = match name.strip_prefix("tag/") {
                Some(workflow) => format!("ci/woodpecker/tag/{workflow}"),
                None => format!("ci/woodpecker/push/{name}"),
            };
            json!({"context": context, "state": state,
                "targetUrl": format!("{SERVER}/repos/3/pipeline/{pipeline}/{}", pid + 1)})
        })
        .collect();
    json!({"oid": sha(n), "messageHeadline": subject, "author": {"name": "Ada"},
        "committedDate": crate::date_parse::utc_iso(T0),
        "status": if contexts.is_empty() { Value::Null } else { json!({"contexts": contexts}) }})
}

/// Commit `n`, both workflows in `state` on `pipeline`.
fn ran(n: u64, state: &str, pipeline: u64) -> Value {
    let web = if state == "FAILURE" { "SUCCESS" } else { state };
    commit(
        n,
        &format!("change {n} (#{n})"),
        &[
            ("linux-rust", state, pipeline),
            ("linux-web", web, pipeline),
        ],
    )
}

/// `gh api graphql` answering main's history, newest first.
fn github(history: &[Value]) -> FakeExec {
    let reply =
        json!({"data": {"repository": {"ref": {"target": {"history": {"nodes": history}}}}}});
    FakeExec::new().on("graphql", Ran::ok(reply.to_string()))
}

fn log_line(text: &str, kind: u8) -> Value {
    json!({"data": STANDARD.encode(text), "type": kind, "line": 0})
}

/// The Woodpecker server as overlordd asks it: a restart answers the next pipeline number; every pipeline's `rust`
/// workflow failed at its `test` step (step 42), whose log is a failing test, unless `broken` answers 500 everywhere.
/// Each request is recorded as `METHOD path auth`.
#[derive(Clone, Default)]
struct Woodpecker {
    requests: Arc<Mutex<Vec<String>>>,
    broken: Arc<AtomicBool>,
}

impl Woodpecker {
    fn env(&self) -> Env {
        let requests = Arc::clone(&self.requests);
        let broken = Arc::clone(&self.broken);
        Env::empty().with_http_route(
            SERVER,
            HttpRoute::from_fn(move |request| {
                let path = request.uri().path().to_owned();
                let auth = request
                    .headers()
                    .get("authorization")
                    .map_or_default(|v| v.to_str().unwrap().to_owned());
                requests
                    .lock()
                    .unwrap()
                    .push(format!("{} {path} {auth}", request.method()));
                if broken.load(Ordering::SeqCst) {
                    return json_reply(500, &[], br#"{"message":"down"}"#.to_vec());
                }
                let parts: Vec<&str> = path.split('/').collect();
                let body = match (request.method().as_str(), parts.as_slice()) {
                    ("POST", ["", "api", "repos", "3", "pipelines", n]) => {
                        json!({"number": n.parse::<u64>().unwrap() + 1})
                    }
                    ("GET", ["", "api", "repos", "3", "pipelines", n]) => json!({
                        "number": n.parse::<u64>().unwrap(),
                        "workflows": [
                            {"name": "linux-rust", "state": "failure", "children": [
                                {"id": 41, "name": "clone", "state": "success"},
                                {"id": 42, "name": "test", "state": "failure"},
                                {"id": 43, "name": "after", "state": "skipped"}]},
                            {"name": "linux-web", "state": "success", "children": [
                                {"id": 44, "name": "gate", "state": "success"}]}]
                    }),
                    ("GET", ["", "api", "repos", "3", "logs", _, "42"]) => json!([
                        log_line("running 40 tests", 0),
                        log_line("test api::login ... FAILED\n", 1),
                        log_line("1", 2),
                    ]),
                    _ => return json_reply(404, &[], b"{}".to_vec()),
                };
                json_reply(200, &[], body.to_string().into_bytes())
            }),
        )
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

struct World {
    dir: tempfile::TempDir,
    db: Mutex<Db>,
    told: Told,
    config: CiConfig,
    woodpecker: Woodpecker,
    /// No `WOODPECKER_TOKEN` secret: the Woodpecker API cannot be opened.
    no_token: bool,
    /// How many times the pass opened the Woodpecker API (read the token).
    opened: AtomicUsize,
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
            woodpecker: SERVER.to_owned(),
            stale_after_secs: crate::config::stored::CI_STALE_AFTER_SECONDS,
        },
        woodpecker: Woodpecker::default(),
        no_token: false,
        opened: AtomicUsize::new(0),
        now: Mutex::new(T0 + 60.0),
    }
}

impl World {
    fn state_file(&self) -> PathBuf {
        self.dir.path().join("ci-main.json")
    }

    async fn pass(&self, host: &Host<'_>, exec: &FakeExec) -> Result<CiOutcome, Error> {
        let now = *self.now.lock().unwrap();
        let env = self.woodpecker.env();
        let open = || -> Result<Option<WoodpeckerApi>, Error> {
            self.opened.fetch_add(1, Ordering::SeqCst);
            if self.no_token {
                return Ok(None);
            }
            Ok(Some(WoodpeckerApi {
                http: HttpClient::new(&env)?,
                server: SERVER.to_owned(),
                token: TOKEN.to_owned(),
            }))
        };
        ci_main(&CiDeps {
            db: &self.db,
            notify: &self.told,
            host,
            exec,
            gh_env: &[("GH_TOKEN".to_owned(), "token-of-the-account".to_owned())],
            woodpecker: &open,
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
            },
            T0,
        )
        .unwrap();
    }
}

const AUTH: &str = "Bearer woodpecker-token";

#[tokio::test]
async fn history_is_read_as_the_repository_account_from_mains_graphql_history() {
    let w = world();
    let host = w.host();
    let exec = github(&[ran(5, "SUCCESS", 9)]);
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Green);
    let calls = exec.calls();
    let [only] = calls.as_slice() else {
        panic!("one gh call expected, got {calls:?}");
    };
    let argv = only.argv.join(" ");
    assert!(argv.starts_with("gh api graphql -f query="), "{argv}");
    assert!(
        argv.ends_with("-f owner=o -f name=r -f branch=refs/heads/main -F count=50"),
        "{argv}"
    );
    let expected = BTreeMap::from([("GH_TOKEN".to_owned(), "token-of-the-account".to_owned())]);
    assert_eq!(only.env, CallEnv::Add(expected));
}

#[tokio::test]
async fn a_head_with_no_pipeline_yet_running_or_green_does_nothing_and_opens_no_token() {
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
        assert_eq!(w.pass(&host, &github(&history)).await.unwrap(), outcome);
    }
    assert_eq!(w.opened.load(Ordering::SeqCst), 0);
    assert!(w.woodpecker.requests().is_empty());
    assert!(host.dispatched.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_red_head_is_restarted_once_and_a_second_red_opens_one_ticket() {
    let w = world();
    let host = w.host();

    let first = github(&[
        ran(7, "FAILURE", 9),
        ran(6, "SUCCESS", 8),
        ran(5, "SUCCESS", 7),
    ]);
    assert_eq!(
        w.pass(&host, &first).await.unwrap(),
        CiOutcome::Restarted(9)
    );
    assert_eq!(
        w.woodpecker.requests(),
        [format!("POST /api/repos/3/pipelines/9 {AUTH}")]
    );
    assert!(host.dispatched.lock().unwrap().is_empty());

    assert_eq!(
        w.pass(&host, &first).await.unwrap(),
        CiOutcome::Idle,
        "the restart has not reported yet"
    );
    assert_eq!(w.woodpecker.requests().len(), 1, "restarted once");

    let second = github(&[
        ran(7, "FAILURE", 10),
        ran(6, "SUCCESS", 8),
        ran(5, "SUCCESS", 7),
    ]);
    assert_eq!(
        w.pass(&host, &second).await.unwrap(),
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
    assert_eq!(ticket.title, "main is red at 0000007: linux-rust failed");
    for part in [
        "on its first pipeline and again on its restart: https://ci.example/repos/3/pipeline/10",
        "### linux-rust, step `test`\nhttps://ci.example/repos/3/pipeline/10/1",
        "running 40 tests\ntest api::login ... FAILED\n```",
        "Last green pipeline: https://ci.example/repos/3/pipeline/8 at 0000006",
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
    assert_eq!(
        w.woodpecker.requests()[1..],
        [
            format!("GET /api/repos/3/pipelines/10 {AUTH}"),
            format!("GET /api/repos/3/logs/10/42 {AUTH}"),
        ]
    );

    assert_eq!(w.pass(&host, &second).await.unwrap(), CiOutcome::Idle);
    assert_eq!(host.dispatched.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_head_that_goes_green_on_the_restart_opens_no_ticket_and_is_listed_in_the_next_one() {
    let w = world();
    let host = w.host();

    let red = github(&[ran(5, "FAILURE", 7), ran(4, "SUCCESS", 6)]);
    assert_eq!(w.pass(&host, &red).await.unwrap(), CiOutcome::Restarted(7));
    let green = github(&[ran(5, "SUCCESS", 8), ran(4, "SUCCESS", 6)]);
    assert_eq!(w.pass(&host, &green).await.unwrap(), CiOutcome::Flaky(8));
    assert_eq!(w.pass(&host, &green).await.unwrap(), CiOutcome::Green);
    assert!(host.dispatched.lock().unwrap().is_empty());
    assert!(w.told.sent().is_empty());

    let broken = github(&[ran(7, "FAILURE", 9), ran(5, "SUCCESS", 8)]);
    assert_eq!(
        w.pass(&host, &broken).await.unwrap(),
        CiOutcome::Restarted(9)
    );
    let still = github(&[ran(7, "FAILURE", 10), ran(5, "SUCCESS", 8)]);
    assert!(matches!(
        w.pass(&host, &still).await.unwrap(),
        CiOutcome::Ticket(_)
    ));
    let body = host.dispatched.lock().unwrap()[0].body.clone();
    assert!(
        body.contains(
            "- https://ci.example/repos/3/pipeline/7 at 0000005: linux-rust failed and passed on the restart"
        ),
        "{body}"
    );
}

#[tokio::test]
async fn with_no_woodpecker_token_a_red_head_is_ticketed_at_once_saying_why() {
    let mut w = world();
    w.no_token = true;
    let host = w.host();
    let exec = github(&[ran(7, "FAILURE", 9), ran(5, "SUCCESS", 7)]);
    assert_eq!(
        w.pass(&host, &exec).await.unwrap(),
        CiOutcome::Ticket("ci-main-0000007".to_owned())
    );
    let body = host.dispatched.lock().unwrap()[0].body.clone();
    for part in [
        "not restarted: overlordd has no Woodpecker token. Set it in Settings → Security",
        "### linux-rust\nhttps://ci.example/repos/3/pipeline/9/1",
        "(log unavailable: overlordd has no Woodpecker token. Set it in Settings → Security",
    ] {
        assert!(body.contains(part), "{part:?} not in\n{body}");
    }
    assert!(w.woodpecker.requests().is_empty());
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Idle);
}

#[tokio::test]
async fn a_status_linking_off_the_woodpecker_server_is_no_pipeline_and_gets_no_token() {
    let w = world();
    let host = w.host();
    let mut head = ran(7, "FAILURE", 9);
    head["status"]["contexts"][0]["targetUrl"] = json!("https://evil.example/repos/3/pipeline/9/1");
    head["status"]["contexts"][1]["targetUrl"] = json!("https://evil.example/repos/3/pipeline/9/2");
    assert_eq!(
        w.pass(&host, &github(&[head])).await.unwrap(),
        CiOutcome::Idle
    );
    assert_eq!(w.opened.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_failure_while_a_fix_ticket_is_open_is_told_to_its_session_not_ticketed_again() {
    let w = world();
    w.add_open_ticket();
    let host = w.host();
    let first = github(&[ran(7, "FAILURE", 9), ran(5, "SUCCESS", 7)]);
    assert_eq!(
        w.pass(&host, &first).await.unwrap(),
        CiOutcome::Restarted(9)
    );
    let exec = github(&[ran(7, "FAILURE", 10), ran(5, "SUCCESS", 7)]);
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
    let mut w = world();
    w.no_token = true;
    let host = w.host();
    *host.refuse.lock().unwrap() = Some("no session could start".to_owned());
    let exec = github(&[ran(7, "FAILURE", 9), ran(5, "SUCCESS", 7)]);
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
    let mut w = world();
    w.no_token = true;
    let host = w.host();
    *host.refuse.lock().unwrap() = Some("no session could start".to_owned());
    w.told.refuse(Some("main session is not running"));
    let exec = github(&[ran(7, "FAILURE", 9), ran(5, "SUCCESS", 7)]);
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
async fn a_restart_woodpecker_refuses_is_the_rounds_and_is_tried_again() {
    let w = world();
    w.woodpecker.broken.store(true, Ordering::SeqCst);
    let host = w.host();
    let exec = github(&[ran(7, "FAILURE", 9)]);
    let err = w.pass(&host, &exec).await.unwrap_err();
    assert!(
        err.message().contains("woodpecker POST"),
        "{}",
        err.message()
    );
    assert!(!w.state_file().exists());
    w.woodpecker.broken.store(false, Ordering::SeqCst);
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Restarted(9));
}

/// Release commit `n` (`chore(main): release 9.0.1`), the gates green and the release workflow in `release`.
fn release_commit(n: u64, release: &str, pipeline: u64) -> Value {
    commit(
        n,
        "chore(main): release 9.0.1 (#1076)",
        &[
            ("linux-rust", "SUCCESS", pipeline),
            ("linux-web", "SUCCESS", pipeline),
            ("linux-release-please", release, pipeline),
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
    let history = [release_commit(8, "FAILURE", 11), ran(7, "SUCCESS", 10)];
    let exec = github(&history).on("releases/tags/v9.0.1", Ran::ok("42"));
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
    assert!(w.woodpecker.requests().is_empty());
    assert!(host.dispatched.lock().unwrap().is_empty());
    assert!(w.told.sent().is_empty());
}

#[tokio::test]
async fn a_release_step_red_without_its_release_or_beside_another_red_workflow_is_a_red_main() {
    let w = world();
    let host = w.host();
    let missing = github(&[release_commit(8, "FAILURE", 11)]).on(
        "releases/tags/v9.0.1",
        Ran::code(1).with_err("gh: Not Found (HTTP 404)"),
    );
    assert_eq!(
        w.pass(&host, &missing).await.unwrap(),
        CiOutcome::Restarted(11)
    );

    let w = world();
    let both = commit(
        8,
        "chore(main): release 9.0.1 (#1076)",
        &[
            ("linux-rust", "FAILURE", 11),
            ("linux-release-please", "FAILURE", 11),
        ],
    );
    let exec = github(&[both]).on("releases/tags/v9.0.1", Ran::ok("42"));
    assert_eq!(
        w.pass(&host, &exec).await.unwrap(),
        CiOutcome::Restarted(11)
    );
    assert!(release_calls(&exec).is_empty());

    let w = world();
    let not_a_release = commit(
        9,
        "fix: a change (#9)",
        &[("linux-release-please", "FAILURE", 12)],
    );
    let exec = github(&[not_a_release]).on("releases/tags", Ran::ok("42"));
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
    let exec = github(&[release_commit(8, "FAILURE", 11)])
        .on("releases/tags/v9.0.1", Ran::code(1).with_err("HTTP 502"));
    let err = w.pass(&host, &exec).await.unwrap_err();
    assert!(err.message().contains("HTTP 502"), "{}", err.message());
    assert!(host.dispatched.lock().unwrap().is_empty());
}

#[test]
fn the_config_reads_the_workspaces_repository_and_woodpecker_server_and_is_none_while_either_is_empty()
 {
    let db = testdb();
    init_workspace(&db, KEY, "Q", T0, &WorkspaceFields::default()).unwrap();
    assert_eq!(CiConfig::of_workspace(&db, KEY).unwrap(), None);
    store_value(&db, KEY, "ci-main.repo", "a/b", T0).unwrap();
    assert_eq!(CiConfig::of_workspace(&db, KEY).unwrap(), None);
    store_value(&db, KEY, "ci-main.woodpecker", "https://ci.test/", T0).unwrap();
    assert_eq!(
        CiConfig::of_workspace(&db, KEY).unwrap(),
        Some(CiConfig {
            workspace: KEY.to_owned(),
            repo: "a/b".to_owned(),
            woodpecker: "https://ci.test".to_owned(),
            stale_after_secs: crate::config::stored::CI_STALE_AFTER_SECONDS,
        })
    );
}

#[test]
fn the_settings_checks_refuse_a_repository_that_is_no_owner_name_and_a_server_that_is_no_address() {
    use crate::ci_main::pass::{check_repo, check_woodpecker};
    assert!(check_repo("acme/app").is_ok());
    for bad in ["acme", "acme/", "/app", "a/b/c", "a b/c"] {
        assert!(check_repo(bad).is_err(), "{bad}");
    }
    assert!(check_woodpecker("https://ci.example.com").is_ok());
    assert!(check_woodpecker("ci.example.com").is_err());
}

#[tokio::test]
async fn a_ticket_names_what_it_could_not_read_instead_of_failing() {
    let w = world();
    let host = w.host();
    let red = github(&[ran(7, "FAILURE", 9), ran(5, "SUCCESS", 7)]);
    assert_eq!(w.pass(&host, &red).await.unwrap(), CiOutcome::Restarted(9));
    w.woodpecker.broken.store(true, Ordering::SeqCst);
    let exec = github(&[ran(7, "FAILURE", 10), ran(5, "SUCCESS", 7)]);
    assert_eq!(
        w.pass(&host, &exec).await.unwrap(),
        CiOutcome::Ticket("ci-main-0000007".to_owned())
    );
    let body = host.dispatched.lock().unwrap()[0].body.clone();
    assert!(
        body.contains(
            "(log unavailable: woodpecker GET https://ci.example/api/repos/3/pipelines/10"
        ),
        "{body}"
    );
}

#[tokio::test]
async fn a_failed_head_with_no_green_commit_in_the_history_says_the_whole_span_is_open() {
    let mut w = world();
    w.no_token = true;
    let host = w.host();
    let exec = github(&[
        ran(7, "FAILURE", 9),
        ran(6, "FAILURE", 8),
        commit(5, "x", &[]),
    ]);
    assert!(matches!(
        w.pass(&host, &exec).await.unwrap(),
        CiOutcome::Ticket(_)
    ));
    let body = host.dispatched.lock().unwrap()[0].body.clone();
    assert!(
        body.contains("No green pipeline among main's last 50 commits: the whole span is open."),
        "{body}"
    );
}

#[tokio::test]
async fn a_session_that_cannot_be_told_of_the_new_failure_still_counts_as_appended() {
    let mut w = world();
    w.no_token = true;
    w.add_open_ticket();
    w.told.refuse(Some("Fixer is not running"));
    let host = w.host();
    let exec = github(&[ran(7, "FAILURE", 9), ran(5, "SUCCESS", 7)]);
    assert_eq!(
        w.pass(&host, &exec).await.unwrap(),
        CiOutcome::Appended("ci-main-0000003".to_owned())
    );
    assert!(w.told.sent().is_empty());
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Idle);
}

#[tokio::test]
async fn a_head_with_no_status_after_fifteen_minutes_is_told_to_the_main_session_once() {
    let w = world();
    let host = w.host();
    let exec = github(&[commit(8, "feat: merged (#8)", &[]), ran(7, "SUCCESS", 9)]);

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
        "[ci-main] main's head has no Woodpecker status\nfrom overlord",
        "Main's head 0000008 (feat: merged (#8))",
        "over 15 minutes ago",
        "https://ci.example",
    ] {
        assert!(text.contains(part), "{part:?} not in\n{text}");
    }

    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Idle);
    assert_eq!(w.told.sent().len(), 1, "said once for this commit");
    assert_eq!(w.opened.load(Ordering::SeqCst), 0);
    assert!(host.dispatched.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_failed_tag_pipeline_on_a_commit_of_main_is_told_to_the_main_session_once() {
    let w = world();
    let host = w.host();
    let exec = github(&[
        ran(8, "SUCCESS", 12),
        commit(
            7,
            "chore(main): release 8.3.0 (#7)",
            &[
                ("linux-rust", "SUCCESS", 9),
                ("tag/macos-release", "FAILURE", 10),
                ("tag/linux-homebrew-tap", "SUCCESS", 10),
            ],
        ),
    ]);
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Green);
    let sent = w.told.sent();
    let [(to, text)] = sent.as_slice() else {
        panic!("one notice expected, got {sent:?}");
    };
    assert_eq!(to, "Lead");
    for part in [
        "[ci-main] a release pipeline failed\nfrom overlord",
        "0000007 (chore(main): release 8.3.0 (#7))",
        "- macos-release: https://ci.example/repos/3/pipeline/10/",
        "`TAG=vX.Y.Z`",
    ] {
        assert!(text.contains(part), "{part:?} not in\n{text}");
    }
    assert!(
        !text.contains("linux-homebrew-tap"),
        "a green tag workflow is not listed"
    );

    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Green);
    assert_eq!(w.told.sent().len(), 1, "said once for this commit");
    assert!(
        host.dispatched.lock().unwrap().is_empty(),
        "no fix ticket: main is green"
    );
}

#[tokio::test]
async fn a_tag_pipeline_never_changes_what_main_head_says() {
    let w = world();
    let host = w.host();
    let exec = github(&[commit(
        8,
        "chore(main): release 8.3.0 (#8)",
        &[
            ("linux-rust", "SUCCESS", 12),
            ("tag/macos-release", "FAILURE", 13),
        ],
    )]);
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Green);
    assert!(
        w.woodpecker.requests().is_empty(),
        "no restart for a tag pipeline"
    );
}

#[tokio::test]
async fn a_head_whose_status_arrives_after_the_stale_notice_is_judged_as_usual() {
    let w = world();
    let host = w.host();
    *w.now.lock().unwrap() = T0 + 30.0 * 60.0;
    let missing = github(&[commit(8, "feat: merged (#8)", &[]), ran(7, "SUCCESS", 9)]);
    assert_eq!(
        w.pass(&host, &missing).await.unwrap(),
        CiOutcome::Stale(sha(8))
    );
    let red = github(&[ran(8, "FAILURE", 12), ran(7, "SUCCESS", 9)]);
    assert_eq!(w.pass(&host, &red).await.unwrap(), CiOutcome::Restarted(12));
}

#[tokio::test]
async fn a_head_with_a_pending_status_is_never_stale_however_old() {
    let w = world();
    let host = w.host();
    *w.now.lock().unwrap() = T0 + 24.0 * 3600.0;
    let exec = github(&[ran(8, "PENDING", 12)]);
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Idle);
    assert!(w.told.sent().is_empty());
}

#[tokio::test]
async fn a_stale_notice_nobody_heard_is_tried_again_next_round() {
    let w = world();
    let host = w.host();
    *w.now.lock().unwrap() = T0 + 30.0 * 60.0;
    w.told.refuse(Some("main session is not running"));
    let exec = github(&[commit(8, "feat: merged (#8)", &[])]);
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
        let mut w = world();
        w.no_token = true;
        orchestrator(&w, slot);
        let host = w.host();
        let exec = github(&[ran(7, "FAILURE", 9), ran(5, "SUCCESS", 7)]);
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
                "[merge] CI red o/r#main push {}: linux-rust https://ci.example/repos/3/pipeline/9/1\nfrom overlord",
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
async fn a_failed_tag_pipeline_tells_the_orchestrator_once_while_its_repository_has_a_live_slot() {
    let w = world();
    orchestrator(&w, true);
    let host = w.host();
    let exec = github(&[
        ran(8, "SUCCESS", 12),
        commit(
            7,
            "chore(main): release 8.3.0 (#7)",
            &[
                ("linux-rust", "SUCCESS", 9),
                ("tag/macos-release", "FAILURE", 10),
                ("tag/linux-homebrew-tap", "SUCCESS", 10),
            ],
        ),
    ]);
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Green);
    assert_eq!(w.pass(&host, &exec).await.unwrap(), CiOutcome::Green);
    let told = told_orchestrator(&w);
    let [text] = told.as_slice() else {
        panic!("one notice expected, got {told:?}");
    };
    assert!(
        text.starts_with(&format!(
            "[merge] CI red o/r tag {}: macos-release https://ci.example/repos/3/pipeline/10/2\nfrom overlord\n\n\
             A tag pipeline (a release build) of o/r failed on 0000007: overlord told the main session",
            sha(7)
        )),
        "{text}"
    );
}
