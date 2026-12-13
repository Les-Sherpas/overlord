//! The upgrade as API routes: anyone authorized reads it, only the user's session acts, each
//! action audited once. The newest release is what a release check left in the state dir; GitHub is asked only by
//! Check now, through a fake `gh`.

use crate::tests::api_support;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::upgrade::channel::Channel;
use crate::upgrade::panel::PanelDeps;
use crate::upgrade::queue::Handoff;
use crate::upgrade::release::{Latest, Release, latest_file};
use crate::upgrade::source::UpgradeSource;
use crate::upgrade::store::{arm, open_upgrade, request_now};
use api_support::{As, Fixture, KEY, T0, app, audit_rows, send, sign_in};
use axum::Router;
use axum::http::{Method, StatusCode};
use overlord_core::exec::{FakeExec, Ran};
use overlord_core::version::Pin;
use overlord_core::{Env, Error, FixedClock};
use serde_json::{Value, json};

struct Upgrade {
    f: Fixture,
    _dir: tempfile::TempDir,
    app: Router,
    session: As,
    handed: Arc<Mutex<Vec<String>>>,
    installed: String,
    tip: String,
}

/// The installed 0.3.0 and a last release check that found 0.4.0; `gh` answers nothing.
fn upgrade() -> Upgrade {
    upgrade_with(FakeExec::new().otherwise(Ran::code(1)))
}

/// [`upgrade`] on a host whose upgrades come from `source`.
fn upgrade_from(source: UpgradeSource) -> Upgrade {
    upgrade_on(FakeExec::new().otherwise(Ran::code(1)), source)
}

/// [`upgrade`] with `exec` as the `gh` Check now asks.
fn upgrade_with(exec: FakeExec) -> Upgrade {
    upgrade_on(exec, UpgradeSource::Launchd)
}

fn upgrade_on(exec: FakeExec, source: UpgradeSource) -> Upgrade {
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let (installed, tip) = ("0.3.0".to_owned(), "0.4.0".to_owned());
    let latest = Latest {
        checked_ts: T0,
        channel: Channel::Repository,
        release: Some(Release {
            version: tip.clone(),
            tag: format!("v{tip}"),
            notes_url: format!("https://github.com/Les-Sherpas/overlord/releases/tag/v{tip}"),
        }),
        error: None,
    };
    let file = latest_file(dir.path());
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, serde_json::to_string(&latest).unwrap()).unwrap();
    let handed = Arc::new(Mutex::new(Vec::new()));
    let now = T0 + 10.0;
    let pin = Pin {
        version: Some(installed.clone()),
        tag: Some(format!("v{installed}")),
        commit: Some("a".repeat(40)),
        file: PathBuf::from("test"),
        why: None,
    };
    let recorded = Arc::clone(&handed);
    let mut deps = f.deps_at(now);
    deps.web = Some(Fixture::web(true));
    deps.seams.upgrade.panel = Some(PanelDeps {
        env: f.env.clone().with("OVERLORD_UPGRADE_WORKSPACE", KEY),
        state: dir.path().to_path_buf(),
        pin: Arc::new(move || pin.clone()),
        exec: Arc::new(exec),
        clock: Arc::new(FixedClock::new(now)),
        hand_off: Arc::new(move |request: String| {
            recorded.lock().unwrap().push(request);
            Box::pin(std::future::ready(Ok::<_, Error>(Handoff::Taken)))
        }),
        source,
        last_result: Arc::new(|| None),
        job: None,
    });
    let session = As::Session(sign_in(&f.open_db(), now));
    Upgrade {
        app: app(deps),
        f,
        _dir: dir,
        session,
        handed,
        installed,
        tip,
    }
}

impl Upgrade {
    async fn call(
        &self,
        method: Method,
        path: &str,
        session: bool,
        body: Option<Value>,
    ) -> api_support::Answer {
        let who = if session { &self.session } else { &As::Bearer };
        let text = body.map(|b| b.to_string());
        send(
            &self.app,
            method,
            &format!("/api{path}"),
            who,
            text.as_deref(),
        )
        .await
    }

    fn last_audit(&self) -> (String, String) {
        let (_, verb, _, outcome, _) = audit_rows(&self.f.open_db()).into_iter().next().unwrap();
        (verb, outcome)
    }

    fn handed(&self) -> Vec<String> {
        self.handed.lock().unwrap().clone()
    }
}

/// `gh` logged in to one working account; its release list answers `releases`.
fn gh_answering(releases: Ran) -> FakeExec {
    FakeExec::new()
        .on(
            "gh auth status",
            Ran::ok(r#"{"hosts":{"github.com":[{"login":"t","active":true,"state":"success"}]}}"#),
        )
        .on("gh auth token", Ran::ok("tok\n"))
        .on("releases?per_page=30", releases)
        .otherwise(Ran::code(1))
}

/// One GitHub release as its API lists it, carrying its runtime.
fn gh_release(version: &str) -> Value {
    json!({
        "tag_name": format!("v{version}"),
        "draft": false,
        "prerelease": false,
        "html_url": format!("https://github.com/Les-Sherpas/overlord/releases/tag/v{version}"),
        "assets": [
            { "name": format!("overlord-{version}-darwin-arm64.tar.gz") },
            { "name": "SHA256SUMS" },
        ],
    })
}

#[tokio::test]
async fn get_answers_the_status_to_the_bearer_and_to_a_session_alike() {
    let u = upgrade();
    for session in [false, true] {
        let res = u.call(Method::GET, "/upgrade", session, None).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text);
        let body = res.json();
        assert_eq!(
            (
                &body["auto"],
                &body["workspace"],
                &body["state"],
                &body["target"]
            ),
            (
                &json!(false),
                &json!(KEY),
                &json!("available"),
                &json!(u.tip)
            )
        );
    }
}

#[tokio::test]
async fn post_hands_the_shown_target_off_for_the_users_session_audited() {
    let u = upgrade();
    let res = u
        .call(
            Method::POST,
            "/upgrade",
            true,
            Some(json!({ "target": u.tip })),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(u.handed(), std::slice::from_ref(&u.tip));
    assert!(
        open_upgrade(&u.f.open_db())
            .unwrap()
            .unwrap()
            .by
            .starts_with("web:")
    );
    assert_eq!(u.last_audit(), ("upgrade.request".into(), "ok".into()));
}

#[tokio::test]
async fn an_apt_server_hands_upgrade_now_to_its_upgrade_unit_and_refuses_auto() {
    let u = upgrade_from(UpgradeSource::Apt);
    let says = UpgradeSource::Apt.host_says().unwrap();
    let status = u.call(Method::GET, "/upgrade", true, None).await.json();
    assert_eq!(
        (
            &status["host_managed"],
            &status["installs_now"],
            &status["state"]
        ),
        (&json!(says), &json!(true), &json!("available"))
    );
    let pressed = u
        .call(
            Method::POST,
            "/upgrade",
            true,
            Some(json!({ "target": u.tip })),
        )
        .await;
    assert_eq!(pressed.status, StatusCode::OK, "{}", pressed.text);
    assert_eq!(
        pressed.json()["log"],
        "/var/lib/overlord-upgrade/upgrade.log"
    );
    assert_eq!(u.handed(), std::slice::from_ref(&u.tip));
    assert_eq!(u.last_audit(), ("upgrade.request".into(), "ok".into()));
    let running = u.call(Method::GET, "/upgrade", true, None).await.json();
    assert_eq!(running["state"], "running");
    let project = format!("project={}", KEY.replace('/', "%2F"));
    let auto = u
        .call(
            Method::PUT,
            &format!("/settings/upgrade.auto?{project}"),
            true,
            Some(json!({ "value": "on" })),
        )
        .await;
    assert_eq!(auto.status, StatusCode::CONFLICT, "{}", auto.text);
    assert!(
        auto.text
            .contains("Upgrade automatically is not available here"),
        "{}",
        auto.text
    );
}

#[tokio::test]
async fn a_host_that_installs_releases_itself_says_so_and_refuses_upgrade_now_and_auto() {
    let u = upgrade_from(UpgradeSource::Container);
    let says = UpgradeSource::Container.host_says().unwrap();
    let status = u.call(Method::GET, "/upgrade", true, None).await.json();
    assert_eq!(
        (
            &status["host_managed"],
            &status["installs_now"],
            &status["state"],
            &status["target"]
        ),
        (
            &json!(says),
            &json!(false),
            &json!("available"),
            &json!(u.tip)
        )
    );
    let pressed = u
        .call(
            Method::POST,
            "/upgrade",
            true,
            Some(json!({ "target": u.tip })),
        )
        .await;
    assert_eq!(pressed.status, StatusCode::CONFLICT, "{}", pressed.text);
    assert!(pressed.text.contains(says), "{}", pressed.text);
    assert_eq!(u.last_audit(), ("upgrade.request".into(), "refused".into()));
    let project = format!("project={}", KEY.replace('/', "%2F"));
    let auto = u
        .call(
            Method::PUT,
            &format!("/settings/upgrade.auto?{project}"),
            true,
            Some(json!({ "value": "on" })),
        )
        .await;
    assert_eq!(auto.status, StatusCode::CONFLICT, "{}", auto.text);
    assert!(auto.text.contains(says), "{}", auto.text);
    // Off is what it already is there: never refused.
    let off = u
        .call(
            Method::PUT,
            &format!("/settings/upgrade.auto?{project}"),
            true,
            Some(json!({ "value": "off" })),
        )
        .await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.text);
    assert_eq!(u.handed(), Vec::<String>::new());
    let launchd = upgrade().call(Method::GET, "/upgrade", true, None).await;
    assert_eq!(
        (
            &launchd.json()["host_managed"],
            &launchd.json()["installs_now"]
        ),
        (&Value::Null, &json!(true))
    );
}

#[tokio::test]
async fn post_refuses_the_bearer_a_stale_target_and_a_malformed_one() {
    let u = upgrade();
    let bearer = u
        .call(
            Method::POST,
            "/upgrade",
            false,
            Some(json!({ "target": u.tip })),
        )
        .await;
    assert_eq!(bearer.status, StatusCode::CONFLICT);
    assert_eq!(u.last_audit(), ("upgrade.request".into(), "refused".into()));
    let stale = u
        .call(
            Method::POST,
            "/upgrade",
            true,
            Some(json!({ "target": u.installed })),
        )
        .await;
    assert_eq!(stale.status, StatusCode::CONFLICT);
    let malformed = u
        .call(
            Method::POST,
            "/upgrade",
            true,
            Some(json!({ "target": "main" })),
        )
        .await;
    assert_eq!(malformed.status, StatusCode::BAD_REQUEST);
    assert_eq!(u.handed(), Vec::<String>::new());
}

#[tokio::test]
async fn cancel_stops_an_armed_countdown_for_the_users_session_and_refuses_the_bearer() {
    let u = upgrade();
    arm(
        &u.f.open_db(),
        &Env::empty(),
        &u.tip,
        T0,
        Some(&u.installed),
    )
    .unwrap();
    let bearer = u.call(Method::POST, "/upgrade/cancel", false, None).await;
    assert_eq!(bearer.status, StatusCode::CONFLICT);
    let res = u.call(Method::POST, "/upgrade/cancel", true, None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(res.json(), json!({ "cancelled": u.tip }));
    assert_eq!(u.last_audit(), ("upgrade.cancel".into(), "ok".into()));
}

#[tokio::test]
async fn check_asks_github_now_for_the_users_session_and_answers_the_fresh_status_installing_nothing()
 {
    let releases = json!([gh_release("0.5.0"), gh_release("0.4.0")]);
    let u = upgrade_with(gh_answering(Ran::ok(releases.to_string())));
    let res = u.call(Method::POST, "/upgrade/check", true, None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    let body = res.json();
    assert_eq!(
        (
            &body["latest"],
            &body["target"],
            &body["state"],
            &body["checked_ts"],
            &body["check_error"],
            &body["notes_url"]
        ),
        (
            &json!("0.5.0"),
            &json!("0.5.0"),
            &json!("available"),
            &json!(1_800_000_010),
            &Value::Null,
            &json!("https://github.com/Les-Sherpas/overlord/releases/tag/v0.5.0")
        )
    );
    // Kept for every reader: the status read after it shows the same release.
    let read = u.call(Method::GET, "/upgrade", false, None).await.json();
    assert_eq!(read["latest"], json!("0.5.0"));
    assert_eq!(u.handed(), Vec::<String>::new());
    assert!(open_upgrade(&u.f.open_db()).unwrap().is_none());
    assert_eq!(u.last_audit(), ("upgrade.check".into(), "ok".into()));
}

#[tokio::test]
async fn a_failed_check_answers_why_and_keeps_the_release_it_knew() {
    let u = upgrade_with(gh_answering(
        Ran::code(1).with_err("gh: HTTP 503: Service Unavailable"),
    ));
    let res = u.call(Method::POST, "/upgrade/check", true, None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    let body = res.json();
    assert_eq!(
        (&body["latest"], &body["state"], &body["checked_ts"]),
        (&json!(u.tip), &json!("available"), &json!(1_800_000_010))
    );
    let error = body["check_error"].as_str().unwrap();
    assert!(error.contains("HTTP 503"), "{error}");
    assert_eq!(u.last_audit(), ("upgrade.check".into(), "ok".into()));
}

#[tokio::test]
async fn check_refuses_the_bearer_and_leaves_the_last_check_as_it_was() {
    let releases = json!([gh_release("0.5.0")]);
    let u = upgrade_with(gh_answering(Ran::ok(releases.to_string())));
    let bearer = u.call(Method::POST, "/upgrade/check", false, None).await;
    assert_eq!(bearer.status, StatusCode::CONFLICT);
    assert_eq!(u.last_audit(), ("upgrade.check".into(), "refused".into()));
    let read = u.call(Method::GET, "/upgrade", false, None).await.json();
    assert_eq!(
        (&read["latest"], &read["checked_ts"]),
        (&json!(u.tip), &json!(1_800_000_000))
    );
}

#[tokio::test]
async fn quiesce_stops_the_sessions_for_the_bearer_alone_audited() {
    let u = upgrade();
    let refused = u.call(Method::POST, "/upgrade/quiesce", true, None).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    assert_eq!(u.last_audit(), ("upgrade.quiesce".into(), "refused".into()));
    assert_eq!(u.f.rpc.calls(), Vec::<Value>::new());
    let res = u.call(Method::POST, "/upgrade/quiesce", false, None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(
        res.json(),
        json!({"waited_s": 1.5, "cut": [{"session": "Ann", "call": "call-1"}]})
    );
    assert_eq!(u.f.rpc.calls(), [json!(["quiesce"])]);
    assert_eq!(u.last_audit(), ("upgrade.quiesce".into(), "ok".into()));
}

#[tokio::test]
async fn restart_is_accepted_for_the_users_session_audited_and_answers_the_run_that_goes_down() {
    let u = upgrade();
    let before = u.call(Method::GET, "/restart", true, None).await;
    assert_eq!(before.status, StatusCode::OK, "{}", before.text);
    assert_eq!(before.json()["started_ts"].as_f64(), Some(T0 + 10.0));
    assert_eq!(before.json()["refusal"], Value::Null);
    let res = u.call(Method::POST, "/restart", true, None).await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.text);
    assert_eq!(res.json()["started_ts"].as_f64(), Some(T0 + 10.0));
    assert_eq!(u.f.rpc.calls(), [json!(["restart"])]);
    let (subject, verb, target, outcome, _) =
        audit_rows(&u.f.open_db()).into_iter().next().unwrap();
    assert_eq!(
        (subject, verb, target, outcome),
        (
            Some("web:user".to_owned()),
            "overlord.restart".to_owned(),
            Some("overlord".to_owned()),
            "ok".to_owned()
        )
    );
}

#[tokio::test]
async fn restart_is_refused_to_the_bearer_audited_and_nothing_stops() {
    let u = upgrade();
    let res = u.call(Method::POST, "/restart", false, None).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.text);
    assert_eq!(
        u.last_audit(),
        ("overlord.restart".into(), "refused".into())
    );
    assert_eq!(u.f.rpc.calls(), Vec::<Value>::new());
}

#[tokio::test]
async fn restart_is_refused_while_an_upgrade_runs_and_the_status_says_why_beforehand() {
    let u = upgrade();
    request_now(&u.f.open_db(), &u.tip, "web:user", T0, Some(&u.installed)).unwrap();
    let status = u.call(Method::GET, "/restart", true, None).await;
    let refusal = status.json()["refusal"].as_str().unwrap().to_owned();
    assert!(refusal.contains("upgrade to 0.4.0 is running"), "{refusal}");
    let res = u.call(Method::POST, "/restart", true, None).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.text);
    assert_eq!(res.json()["error"], json!(refusal));
    assert_eq!(
        u.last_audit(),
        ("overlord.restart".into(), "refused".into())
    );
    assert_eq!(u.f.rpc.calls(), Vec::<Value>::new());
}

#[tokio::test]
async fn restart_answers_the_session_hosts_refusal_once_an_upgrades_stop_ran() {
    let u = upgrade();
    u.f.rpc.0.lock().unwrap().refuse.insert(
        "restart".to_owned(),
        "an upgrade already stopped the sessions and restarts overlord itself".to_owned(),
    );
    let res = u.call(Method::POST, "/restart", true, None).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.text);
    assert!(
        res.text.contains("already stopped the sessions"),
        "{}",
        res.text
    );
    assert_eq!(
        u.last_audit(),
        ("overlord.restart".into(), "refused".into())
    );
}
