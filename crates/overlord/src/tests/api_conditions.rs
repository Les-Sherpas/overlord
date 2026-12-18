//! A condition's token against the public reads a close condition makes (`routes::conditions`): each answers its
//! shape, a thing that is not there is a 404, and the token reaches nothing else.

use crate::tests::api_support;

use std::sync::Arc;

use axum::Router;
use axum::http::{Method, StatusCode};
use overlord_core::exec::Ran;
use overlord_core::{Exec, FakeExec};
use serde_json::json;

use crate::merge::slots::{NewOrder, Size, order};
use crate::secrets::OVERLORD_SECRETS;
use crate::store::tickets::{self, NewTicket};
use crate::store::tokens::{issue_condition_token, mint_session_token, revoke_token};
use api_support::{As, Fixture, KEY, T0, app, audit_rows, send};

const PR: &str = "https://github.com/o/r/pull/7";
type Case<'a> = (&'a str, Vec<(&'a str, &'a str)>, f64, &'a str);

struct Api {
    app: Router,
    f: Fixture,
    token: String,
}

fn api(exec: FakeExec) -> Api {
    let f = Fixture::new();
    let mut deps = f.deps();
    let exec: Arc<dyn Exec> = Arc::new(exec);
    deps.seams.conditions.exec = Some(exec);
    let db = f.open_db();
    tickets::add(
        &db,
        KEY,
        &NewTicket {
            slug: "t-open",
            title: "open",
            session: Some("Ann"),
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
    tickets::add(
        &db,
        KEY,
        &NewTicket {
            slug: "t-done",
            title: "done",
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
    tickets::close(&db, KEY, "t-done", "test", "done", T0 + 5.0).unwrap();
    order(
        &db,
        KEY,
        &NewOrder {
            repo: "o/r",
            base: "main",
            default_base: "main",
            slug: "t-open",
            session: "Ann",
            branch: "feat/x",
            areas: &[],
            size: Size::Small,
            eta_minutes: None,
            depends: &[],
            note: None,
        },
        T0,
    )
    .unwrap();
    let token = issue_condition_token(&db, KEY, T0).unwrap();
    Api {
        app: app(deps),
        f,
        token,
    }
}

impl Api {
    async fn get(&self, path: &str) -> api_support::Answer {
        self.send(Method::GET, path).await
    }

    async fn send(&self, method: Method, path: &str) -> api_support::Answer {
        let who = As::Header(format!("Bearer {}", self.token));
        send(&self.app, method, path, &who, None).await
    }
}

fn p() -> String {
    format!("project={}", KEY.replace('/', "%2F"))
}

fn gh() -> FakeExec {
    let pr = json!({
        "number": 7, "url": PR, "state": "OPEN", "headRefOid": "abc123",
        "mergeCommit": null,
        "statusCheckRollup": [{"name": "build", "status": "COMPLETED", "conclusion": "FAILURE"}]
    });
    FakeExec::new()
        .on("repos/o/gone", Ran::code(1).with_err("gh: Not Found (HTTP 404)"))
        .on("gh pr view https://github.com/o/r/pull/7", Ran::ok(pr.to_string()))
        .on("gh pr view", Ran::code(1).with_err("GraphQL: Could not resolve to a PullRequest"))
        .on(
            "commits/abc123/check-runs",
            Ran::ok(json!({"check_runs": [{"name": "build", "status": "completed", "conclusion": "failure"}]}).to_string()),
        )
        .on("commits/abc123/status", Ran::ok(json!({"statuses": []}).to_string()))
        .on("git/ref/tags/v1", Ran::ok(json!({"object": {"type": "commit", "sha": "deadbeef"}}).to_string()))
        .on("git/ref/tags/", Ran::code(1).with_err("gh: Not Found (HTTP 404)"))
        .on("repos/o/r", Ran::ok("{}"))
}

#[tokio::test]
async fn a_condition_token_reads_each_public_route_of_its_workspace() {
    let t = api(gh());
    let q = p();

    let a = t.get(&format!("/api/ticket-states/t-open?{q}")).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.text);
    assert_eq!(
        a.json(),
        json!({"slug": "t-open", "open": true, "closed": null, "session": "Ann"})
    );
    let a = t
        .get(&format!("/api/ticket-states/t-done?{q}"))
        .await
        .json();
    assert_eq!(a["open"], false);
    assert!(a["closed"].as_str().unwrap().ends_with('Z'));

    let a = t.get(&format!("/api/merge/slots/1?{q}")).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.text);
    let a = a.json();
    assert_eq!(
        (a["number"].clone(), a["repo"].clone(), a["state"].clone()),
        (json!(1), json!("o/r"), json!("ordered"))
    );
    assert_eq!(a["pr"], json!(null));

    let a = t.get(&format!("/api/pulls?{q}&url={PR}")).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.text);
    assert_eq!(
        a.json(),
        json!({"url": PR, "state": "open", "head": "abc123", "merge_commit": null, "checks": "failed", "failed": ["build"]})
    );

    let a = t
        .get(&format!("/api/tags?{q}&repo=o/r&tag=v1"))
        .await
        .json();
    assert_eq!(
        a,
        json!({"repo": "o/r", "tag": "v1", "exists": true, "sha": "deadbeef"})
    );
    let a = t
        .get(&format!("/api/tags?{q}&repo=o/r&tag=v2"))
        .await
        .json();
    assert_eq!(
        a,
        json!({"repo": "o/r", "tag": "v2", "exists": false, "sha": null})
    );

    let secret = OVERLORD_SECRETS.all()[0];
    let a = t
        .get(&format!(
            "/api/credentials/{}/{}?{q}",
            secret.scope, secret.name
        ))
        .await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.text);
    assert_eq!(a.json()["exists"], false);

    crate::node::enroll::issue(&t.f.open_db(), "mac1", T0).unwrap();
    let a = t.get(&format!("/api/nodes/mac1?{q}")).await.json();
    assert_eq!(
        a,
        json!({"name": "mac1", "enrolled": false, "online": false, "version": null})
    );

    let file = t.f.world.state_dir().join("ann.jsonl");
    std::fs::write(
        &file,
        [
            json!({"type": "message", "timestamp": "2026-12-18T10:00:00Z", "message": {"role": "user"}}),
            json!({"type": "message", "timestamp": "2026-12-18T10:00:05Z", "message": {"role": "assistant"}}),
        ]
        .map(|l| format!("{l}\n"))
        .concat(),
    )
    .unwrap();
    t.f.open_db()
        .conn()
        .execute(
            "UPDATE sessions SET session_file=?1 WHERE name='Ann'",
            [file.to_str().unwrap()],
        )
        .unwrap();
    let a = t.get(&format!("/api/sessions/Ann/turn?{q}")).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.text);
    let a = a.json();
    assert_eq!(a["turn_started"], "2026-12-18T10:00:00Z");
    assert_eq!(a["status"], json!(null));

    let a = t.get(&format!("/api/tickets?{q}")).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.text);
}

#[tokio::test]
async fn what_does_not_exist_is_a_404_naming_it() {
    let t = api(gh());
    let q = p();
    for path in [
        format!("/api/ticket-states/nope?{q}"),
        format!("/api/merge/slots/99?{q}"),
        format!("/api/pulls?{q}&url=https://github.com/o/r/pull/8"),
        format!("/api/tags?{q}&repo=o/gone&tag=v1"),
        format!("/api/credentials/work/NO_SUCH?{q}"),
        format!("/api/nodes/ghost?{q}"),
        format!("/api/sessions/Nobody/turn?{q}"),
    ] {
        let a = t.get(&path).await;
        assert_eq!(a.status, StatusCode::NOT_FOUND, "{path}: {}", a.text);
        assert!(!a.error().is_empty(), "{path}");
    }
}

#[tokio::test]
async fn a_condition_token_reaches_nothing_but_gets_of_the_public_api_of_its_workspace() {
    let t = api(gh());
    let q = p();
    for (method, path) in [
        (
            Method::GET,
            "/api/ticket-states/t-open?project=%2Fother".to_owned(),
        ),
        (Method::GET, "/api/tickets/t-open".to_owned()),
        (Method::POST, format!("/api/verb?{q}")),
        (Method::POST, format!("/api/tickets/t-open/delete?{q}")),
        (Method::GET, format!("/api/sessions/Ann/transcript?{q}")),
        (Method::GET, format!("/api/settings?{q}")),
        (Method::GET, format!("/api/github/token?{q}")),
    ] {
        let a = t.send(method.clone(), &path).await;
        assert_eq!(
            a.status,
            StatusCode::FORBIDDEN,
            "{method} {path}: {}",
            a.text
        );
        assert!(a.error().contains("condition token"), "{}", a.text);
    }
    let rows = audit_rows(&t.f.open_db());
    assert!(
        rows.iter()
            .any(|r| r.0.as_deref() == Some(&format!("condition:{KEY}")) && r.3 == "refused")
    );
}

#[tokio::test]
async fn a_revoked_condition_token_is_401_and_a_session_token_reads_the_same_routes() {
    let t = api(gh());
    let q = p();
    let db = t.f.open_db();
    let session = mint_session_token(&db, KEY, "Ann", T0).unwrap();
    let a = send(
        &t.app,
        Method::GET,
        &format!("/api/ticket-states/t-open?{q}"),
        &As::Header(format!("Bearer {session}")),
        None,
    )
    .await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.text);
    revoke_token(&db, &t.token, T0 + 1.0).unwrap();
    let a = t.get(&format!("/api/ticket-states/t-open?{q}")).await;
    assert_eq!(a.status, StatusCode::UNAUTHORIZED, "{}", a.text);
}

/// The real router on a loopback port: what a condition script reaches over the wire.
async fn serve(t: &Api) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app = t.app.clone();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    url
}

async fn run_tool(
    url: &str,
    token: &str,
    name: &str,
    args: &[(&str, &str)],
    since: f64,
) -> crate::idleness::probes::ProbeRun {
    let tool = crate::conditions::catalog::tool(name).unwrap();
    run_script(url, token, tool.script, args, since).await
}

async fn run_script(
    url: &str,
    token: &str,
    script: &str,
    args: &[(&str, &str)],
    since: f64,
) -> crate::idleness::probes::ProbeRun {
    use crate::idleness::probes::{ConditionCall, run_condition};
    let args: std::collections::BTreeMap<String, String> = args
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    let env = overlord_core::Env::for_tests().with("OVERLORD_URL", url);
    let call = ConditionCall {
        key: KEY,
        token,
        args: &args,
        since,
        timeout_s: 30,
    };
    run_condition(&env, script, &call).await
}

fn word(run: &crate::idleness::probes::ProbeRun) -> &'static str {
    use crate::idleness::probes::ProbeRun;
    match run {
        ProbeRun::Held(_) => "held",
        ProbeRun::NotYet(_) => "not-yet",
        ProbeRun::Missing(_) => "missing",
        ProbeRun::Failed(_) => "failed",
        ProbeRun::Broken(_) => "broken",
    }
}

#[tokio::test]
async fn every_catalog_tool_answers_from_the_real_public_api_over_the_wire() {
    let t = api(gh());
    let url = serve(&t).await;
    let file = t.f.world.state_dir().join("ann.jsonl");
    std::fs::write(
        &file,
        format!(
            "{}\n",
            json!({"type": "message", "timestamp": "2026-12-18T10:00:00Z", "message": {"role": "user"}})
        ),
    )
    .unwrap();
    t.f.open_db()
        .conn()
        .execute(
            "UPDATE sessions SET session_file=?1 WHERE name='Ann'",
            [file.to_str().unwrap()],
        )
        .unwrap();
    let secret = OVERLORD_SECRETS.all()[0];
    let before_turn = 1_700_000_000.0;
    let after_turn = 1_900_000_000.0;
    let ci_pr = [("pr", PR)];
    let cases: Vec<Case> = vec![
        ("ticket-closed", vec![("ticket", "t-done")], 0.0, "held"),
        ("ticket-closed", vec![("ticket", "t-open")], 0.0, "not-yet"),
        ("ticket-closed", vec![("ticket", "nope")], 0.0, "missing"),
        ("slot-ready", vec![("slot", "1")], 0.0, "not-yet"),
        ("slot-ready", vec![("slot", "99")], 0.0, "missing"),
        ("pr-merged", ci_pr.to_vec(), 0.0, "not-yet"),
        (
            "pr-merged",
            vec![("pr", "https://github.com/o/r/pull/8")],
            0.0,
            "missing",
        ),
        ("ci-green-on-head", ci_pr.to_vec(), 0.0, "failed"),
        (
            "release-tag-exists",
            vec![("repo", "o/r"), ("tag", "v1")],
            0.0,
            "held",
        ),
        (
            "release-tag-exists",
            vec![("repo", "o/r"), ("tag", "v2")],
            0.0,
            "not-yet",
        ),
        (
            "release-tag-exists",
            vec![("repo", "o/gone"), ("tag", "v1")],
            0.0,
            "missing",
        ),
        (
            "credential-exists",
            vec![("scope", secret.scope.name()), ("name", secret.name)],
            0.0,
            "not-yet",
        ),
        (
            "credential-exists",
            vec![("scope", "work"), ("name", "NO_SUCH")],
            0.0,
            "missing",
        ),
        (
            "node-version-at-least",
            vec![("node", "ghost"), ("version", "1.0.0")],
            0.0,
            "missing",
        ),
        (
            "session-turn-started",
            vec![("session", "Ann")],
            before_turn,
            "held",
        ),
        (
            "session-turn-started",
            vec![("session", "Ann")],
            after_turn,
            "not-yet",
        ),
        (
            "session-turn-started",
            vec![("session", "Nobody")],
            0.0,
            "missing",
        ),
    ];
    for (name, args, since, want) in cases {
        let run = run_tool(&url, &t.token, name, &args, since).await;
        assert_eq!(word(&run), want, "{name} {args:?}: {run:?}");
    }
}

#[tokio::test]
async fn a_condition_script_that_writes_or_reads_outside_the_public_api_is_refused_by_the_api() {
    let t = api(gh());
    let url = serve(&t).await;
    // Each request prints the status the API answered; the script ends 1 so the run's output carries it.
    let script = |request: &str| {
        format!(
            "#!/bin/sh\ncode=$(curl -s -o /dev/null -w '%{{http_code}}' {request})\necho \"$code\"\nexit 1"
        )
    };
    let project = format!("project={}", KEY.replace('/', "%2F"));
    let auth = "-H \"authorization: Bearer $OVERLORD_TOKEN\"";
    let base = "$OVERLORD_URL/api";
    for (what, request) in [
        (
            "a write verb",
            format!("-X POST {auth} \"{base}/verb?{project}\""),
        ),
        (
            "a delete",
            format!("-X DELETE {auth} \"{base}/tickets/t-open?{project}\""),
        ),
        (
            "a read outside the public API",
            format!("{auth} \"{base}/settings?{project}\""),
        ),
        (
            "another workspace",
            format!("{auth} \"{base}/ticket-states/t-open?project=%2Fother\""),
        ),
    ] {
        let run = run_script(&url, &t.token, &script(&request), &[], 0.0).await;
        assert_eq!(
            run,
            crate::idleness::probes::ProbeRun::NotYet("403".into()),
            "{what}"
        );
    }
    let allowed = script(&format!("{auth} \"{base}/ticket-states/t-open?{project}\""));
    let run = run_script(&url, &t.token, &allowed, &[], 0.0).await;
    assert_eq!(
        run,
        crate::idleness::probes::ProbeRun::NotYet("200".into()),
        "a public read passes"
    );
    let revoked = {
        revoke_token(&t.f.open_db(), &t.token, T0 + 1.0).unwrap();
        run_script(
            &url,
            &t.token,
            &script(&format!("{auth} \"{base}/ticket-states/t-open?{project}\"")),
            &[],
            0.0,
        )
        .await
    };
    assert_eq!(
        revoked,
        crate::idleness::probes::ProbeRun::NotYet("401".into())
    );
}
