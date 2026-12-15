#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use std::sync::{Arc, Mutex};

use aws_lc_rs::encoding::AsDer as _;
use aws_lc_rs::rsa::{KeyPair, KeySize};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use overlord_core::clock::FakeClock;
use overlord_core::exec::{CallEnv, FakeExec, Ran};
use overlord_core::http::HttpRoute;
use overlord_core::state::TEST_MARK;
use overlord_core::{Env, Exec};
use serde_json::{Value, json};

use super::{DaemonGithub, GhAuth, account_auth, pr_url_repo};
use crate::github_app::{GithubHttp, GithubRequest, GithubResponse, TokenUse};
use crate::rpc::backend::BoxFuture;

const NOW: f64 = 1_800_000_000.0;

fn key_pem() -> String {
    let pair = KeyPair::generate(KeySize::Rsa2048).unwrap();
    let body = STANDARD.encode(pair.as_der().unwrap().as_ref());
    let lines: Vec<&str> = body
        .as_bytes()
        .chunks(64)
        .map(|c| std::str::from_utf8(c).unwrap())
        .collect();
    // Built at run time: a literal PEM header in the source is a private key to the leaks scan.
    let label = "PRIVATE KEY";
    format!(
        "-----BEGIN {label}-----\n{}\n-----END {label}-----\n",
        lines.join("\n")
    )
}

fn iso(seconds: f64) -> String {
    #[allow(clippy::as_conversions, clippy::cast_possible_truncation)]
    jiff::Timestamp::from_second(seconds as i64)
        .unwrap()
        .to_string()
}

/// GitHub's answer to one request of the minter: `installed` names the installation lookups that find it (a path
/// suffix such as `/repos/o/r/installation` or `/orgs/o/installation`); a token request gets what it asked for.
fn answer(installed: &[&str], path: &str, body: Option<&Value>) -> (u16, Value) {
    if path.ends_with("/installation") {
        return if installed.iter().any(|i| path.ends_with(i)) {
            (200, json!({"id": 77}))
        } else {
            (404, json!({"message": "Not Found"}))
        };
    }
    let body = body.unwrap();
    let mut permissions = body["permissions"].clone();
    permissions["metadata"] = json!("read");
    let repositories: Vec<Value> = body
        .get("repositories")
        .and_then(Value::as_array)
        .map_or_else(
            || vec![json!({"name": "r"}), json!({"name": "s"})],
            |names| names.iter().map(|n| json!({"name": n})).collect(),
        );
    (
        201,
        json!({
            "token": "ghs_app",
            "expires_at": iso(NOW + 3600.0),
            "permissions": permissions,
            "repositories": repositories,
        }),
    )
}

/// api.github.com as a test sets it: every request kept.
#[derive(Debug)]
struct FakeGithub {
    installed: Vec<&'static str>,
    seen: Mutex<Vec<GithubRequest>>,
}

impl GithubHttp for FakeGithub {
    fn send(&self, request: GithubRequest) -> BoxFuture<'_, GithubResponse> {
        Box::pin(async move {
            let (status, body) = answer(&self.installed, &request.path, request.body.as_ref());
            self.seen.lock().unwrap().push(request);
            Ok(GithubResponse { status, body })
        })
    }
}

impl FakeGithub {
    fn paths(&self) -> Vec<String> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.path.clone())
            .collect()
    }
}

pub(crate) struct Rig {
    pub(crate) github: DaemonGithub,
    fake: Arc<FakeGithub>,
    clock: FakeClock,
    _dir: tempfile::TempDir,
}

/// overlordd with overlordd's own GitHub App registered, installed where `installed` says.
pub(crate) fn rig(installed: &[&'static str]) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let (info, pem) = (dir.path().join("app.json"), dir.path().join("app.pem"));
    std::fs::write(&info, r#"{"app_id":"9","slug":"les-sherpas-overlord"}"#).unwrap();
    std::fs::write(&pem, key_pem()).unwrap();
    let fake = Arc::new(FakeGithub {
        installed: installed.to_vec(),
        seen: Mutex::new(Vec::new()),
    });
    let clock = FakeClock::new(NOW);
    Rig {
        github: DaemonGithub::from_files(&info, &pem, fake.clone(), Arc::new(clock.clone())),
        fake,
        clock,
        _dir: dir,
    }
}

fn exec_of(fake: FakeExec) -> (Arc<FakeExec>, Arc<dyn Exec>) {
    let fake = Arc::new(fake);
    let exec: Arc<dyn Exec> = fake.clone();
    (fake, exec)
}

#[tokio::test]
async fn a_repository_the_app_is_installed_on_is_called_as_the_app_never_as_its_account() {
    let rig = rig(&["/repos/Les-Sherpas/overlord/installation"]);
    let (calls, exec) = exec_of(FakeExec::new().on("auth token", Ran::ok("ghp_person\n")));
    let auth = rig
        .github
        .auth(&exec, "Les-Sherpas/overlord", Some("loup".to_owned()))
        .await
        .unwrap();
    assert_eq!(auth.token(), Some("ghs_app"));
    assert_eq!(auth.who(), "the GitHub App les-sherpas-overlord");
    assert!(calls.calls().is_empty(), "no gh account token was read");

    let asked = rig.fake.seen.lock().unwrap()[1].body.clone().unwrap();
    let wanted: Value = serde_json::to_value(TokenUse::Overlordd.permissions()).unwrap();
    assert_eq!(asked["permissions"], wanted);
    assert_eq!(asked["repositories"], json!(["overlord"]));

    rig.github
        .auth(&exec, "Les-Sherpas/overlord", Some("loup".to_owned()))
        .await
        .unwrap();
    assert_eq!(
        rig.fake.paths().len(),
        2,
        "the token is reused, not minted again"
    );
}

#[tokio::test]
async fn a_repository_without_the_app_runs_as_its_account_and_github_is_asked_again_only_after_ten_minutes()
 {
    let rig = rig(&[]);
    let (calls, exec) =
        exec_of(FakeExec::new().on("auth token -u ephasme", Ran::ok("gho_personal\n")));
    let auth = rig
        .github
        .auth(&exec, "Ephasme/notes", Some("ephasme".to_owned()))
        .await
        .unwrap();
    assert_eq!(auth.token(), Some("gho_personal"));
    assert_eq!(auth.who(), "gh account ephasme");
    assert_eq!(calls.calls().len(), 1);

    let active = rig.github.auth(&exec, "Ephasme/notes", None).await.unwrap();
    assert!(active.is_active());
    assert_eq!(
        rig.fake.paths(),
        ["/repos/Ephasme/notes/installation"],
        "a not-installed answer stands"
    );
    rig.clock.advance(std::time::Duration::from_secs(601));
    rig.github.auth(&exec, "Ephasme/notes", None).await.unwrap();
    assert_eq!(rig.fake.paths().len(), 2, "asked again past ten minutes");
}

#[tokio::test]
async fn a_broken_app_key_is_an_error_never_a_fall_back_to_a_persons_token() {
    let dir = tempfile::tempdir().unwrap();
    let (info, pem) = (dir.path().join("app.json"), dir.path().join("app.pem"));
    std::fs::write(&info, r#"{"app_id":"9","slug":"les-sherpas-overlord"}"#).unwrap();
    std::fs::write(&pem, "not a key").unwrap();
    let fake = Arc::new(FakeGithub {
        installed: vec![],
        seen: Mutex::new(Vec::new()),
    });
    let github = DaemonGithub::from_files(&info, &pem, fake, Arc::new(FakeClock::new(NOW)));
    let (calls, exec) = exec_of(FakeExec::new().on("auth token", Ran::ok("ghp_person\n")));
    let error = github
        .auth(&exec, "Les-Sherpas/overlord", Some("loup".to_owned()))
        .await
        .unwrap_err();
    assert!(error.message().contains("unusable"), "{}", error.message());
    assert!(calls.calls().is_empty());
}

#[tokio::test]
async fn no_app_registered_runs_every_call_as_a_gh_account() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Arc::new(FakeGithub {
        installed: vec![],
        seen: Mutex::new(Vec::new()),
    });
    let github = DaemonGithub::from_files(
        &dir.path().join("absent.json"),
        &dir.path().join("absent.pem"),
        fake.clone(),
        Arc::new(FakeClock::new(NOW)),
    );
    let (_, exec) = exec_of(FakeExec::new().on("auth token -u loup", Ran::ok("tok\n")));
    let auth = github
        .auth(&exec, "Les-Sherpas/overlord", Some("loup".to_owned()))
        .await
        .unwrap();
    assert_eq!(auth.who(), "gh account loup");
    assert!(fake.paths().is_empty(), "GitHub is never asked for an App");
}

#[tokio::test]
async fn an_owner_read_takes_the_org_installation_then_the_users_with_read_permissions_for_every_repository()
 {
    let rig = rig(&["/users/Ephasme/installation"]);
    let (_, exec) = exec_of(FakeExec::new());
    let auth = rig
        .github
        .owner_read_auth(&exec, "Ephasme", None)
        .await
        .unwrap();
    assert_eq!(auth.token(), Some("ghs_app"));
    assert_eq!(
        rig.fake.paths(),
        [
            "/orgs/Ephasme/installation",
            "/users/Ephasme/installation",
            "/app/installations/77/access_tokens"
        ]
    );
    let asked = rig.fake.seen.lock().unwrap()[2].body.clone().unwrap();
    assert!(
        asked.get("repositories").is_none(),
        "every repository of the owner"
    );
    assert!(
        asked["permissions"]
            .as_object()
            .unwrap()
            .values()
            .all(|level| level == "read")
    );
}

#[tokio::test]
async fn a_pull_request_url_is_read_as_the_app_where_it_is_installed_else_as_each_login() {
    let rig = rig(&["/repos/Les-Sherpas/overlord/installation"]);
    let reply = json!({
        "number": 5, "url": "u", "state": "OPEN", "mergeCommit": null,
        "statusCheckRollup": [], "headRefOid": "h",
    })
    .to_string();
    let (calls, exec) = exec_of(FakeExec::new().on("pr view", Ran::ok(reply.clone())));
    rig.github
        .url_pr(&exec, "https://github.com/Les-Sherpas/overlord/pull/5")
        .await
        .unwrap();
    let call = calls.calls()[0].clone();
    let CallEnv::Add(vars) = &call.env;
    assert_eq!(vars.get("GH_TOKEN").map(String::as_str), Some("ghs_app"));

    let (calls, exec) = exec_of(FakeExec::new().on("pr view", Ran::ok(reply)));
    rig.github
        .url_pr(&exec, "https://github.com/Ephasme/notes/pull/2")
        .await
        .unwrap();
    let CallEnv::Add(vars) = &calls.calls()[0].env;
    assert!(
        vars.get("GH_TOKEN").is_none(),
        "the active login first, as before"
    );
}

#[test]
fn a_pull_request_url_names_its_repository() {
    assert_eq!(
        pr_url_repo("https://github.com/Les-Sherpas/overlord/pull/12").as_deref(),
        Some("Les-Sherpas/overlord")
    );
    for other in [
        "https://github.com/o/r",
        "https://github.com/o/r/issues/1",
        "https://example.com/o/r/pull/1",
        "https://github.com/o/../pull/1",
    ] {
        assert_eq!(pr_url_repo(other), None, "{other}");
    }
}

#[test]
fn an_auth_never_shows_its_token_and_an_account_not_signed_in_is_named() {
    let auth = GhAuth::app("overlord", "ghs_secret".to_owned());
    assert!(!format!("{auth:?}").contains("ghs_secret"));
    let error = account_auth(
        &FakeExec::new().on("auth token", Ran::code(1).with_err("not logged in\n")),
        "octocat",
    )
    .unwrap_err();
    assert_eq!(
        error.message(),
        "gh auth token -u octocat failed: not logged in"
    );
    assert!(
        account_auth(
            &FakeExec::new().on("auth token", Ran::ok("  \n")),
            "octocat"
        )
        .is_err()
    );
}

/// The whole path overlordd runs: the state dir's key files, the token minted from a fake api.github.com the
/// environment routes, the `gh` call carrying it.
#[tokio::test]
async fn overlordd_reads_its_app_from_the_state_dir_and_mints_through_the_routed_github() {
    let (home, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    std::fs::write(
        state
            .path()
            .join(overlord_core::state::GITHUB_DAEMON_APP_FILE),
        r#"{"app_id":"9","slug":"les-sherpas-overlord"}"#,
    )
    .unwrap();
    std::fs::write(
        state
            .path()
            .join(overlord_core::state::GITHUB_DAEMON_APP_KEY_FILE),
        key_pem(),
    )
    .unwrap();
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = Arc::clone(&seen);
    let env = Env::empty()
        .with(TEST_MARK, "1")
        .with("HOME", home.path().to_str().unwrap())
        .with("OVERLORD_NOW", NOW.to_string())
        .with("OVERLORD_STATE_DIR", state.path().to_str().unwrap())
        .with_http_route(
            "https://api.github.com",
            HttpRoute::from_fn(move |request| {
                let path = request.uri().path().to_owned();
                assert!(
                    request
                        .headers()
                        .get("authorization")
                        .unwrap()
                        .to_str()
                        .unwrap()
                        .starts_with("Bearer ey"),
                    "the App's JWT"
                );
                let body: Option<Value> = serde_json::from_slice(request.body()).ok();
                let (status, reply) = answer(
                    &["/repos/Les-Sherpas/overlord/installation"],
                    &path,
                    body.as_ref(),
                );
                log.lock().unwrap().push(path);
                http::Response::builder()
                    .status(status)
                    .body(reply.to_string().into_bytes())
                    .unwrap()
            }),
        );
    let github = DaemonGithub::shared(&env);
    let (calls, exec) = exec_of(FakeExec::new().on("auth token", Ran::ok("ghp_person\n")));
    let auth = github
        .auth(&exec, "Les-Sherpas/overlord", Some("loup".to_owned()))
        .await
        .unwrap();
    assert_eq!(auth.token(), Some("ghs_app"));
    assert!(calls.calls().is_empty());
    assert_eq!(
        *seen.lock().unwrap(),
        [
            "/repos/Les-Sherpas/overlord/installation",
            "/app/installations/77/access_tokens"
        ]
    );
    assert!(
        Arc::ptr_eq(&github, &DaemonGithub::shared(&env)),
        "one per state dir"
    );
}
