//! The artifact routes: who may publish, list, frame and end, over the real router, the fake lavish and the document's
//! own schema (`api_support::send` checks each 2xx JSON answer against it).

use crate::tests::api_stream::Wire;
use crate::tests::api_support;
use crate::tests::lavish_support;

use std::sync::Arc;
use std::time::Duration;

use crate::lavish::runtime::{Lavish, Timing};
use crate::lavish::watch::Watch;
use crate::store::tickets::{NewTicket, add};
use crate::store::tokens::mint_session_token;
use api_support::{As, Fixture, KEY, T0, app, send, sign_in};
use axum::http::{Method, StatusCode};
use lavish_support::{FakeSpawner, Mode, lavish_root, node_exec};
use overlord_core::FixedClock;
use serde_json::{Value, json};

struct Rig {
    fixture: Fixture,
    app: axum::Router,
    tree: tempfile::TempDir,
    ann: String,
    bob: String,
    watch: Arc<Watch>,
}

fn rig() -> Rig {
    let fixture = Fixture::new();
    let env = lavish_root(&fixture.world);
    let tree = tempfile::tempdir().unwrap();
    let tree_path = std::fs::canonicalize(tree.path()).unwrap();
    let db = fixture.open_db();
    add(
        &db,
        KEY,
        &NewTicket {
            slug: "t1",
            title: "Billing",
            session: Some("Ann"),
            worktree: Some(tree_path.to_str().unwrap()),
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
    let (ann, bob) = (
        mint_session_token(&db, KEY, "Ann", T0).unwrap(),
        mint_session_token(&db, KEY, "Bob", T0).unwrap(),
    );
    let mut deps = fixture.deps();
    deps.web = Some(Fixture::web());
    deps.lavish = Arc::new(Lavish::with(
        &env,
        Arc::new(FixedClock::new(T0)),
        node_exec(),
        FakeSpawner::new(&env, Mode::Healthy),
        Timing {
            ready_within: Duration::from_millis(600),
            ready_poll: Duration::from_millis(20),
            term_after: Duration::from_millis(150),
            kill_after: Duration::from_millis(400),
        },
    ));
    let watch = Arc::clone(&deps.artifact_watch);
    Rig {
        fixture,
        app: app(deps),
        tree,
        ann,
        bob,
        watch,
    }
}

fn bearer(token: &str) -> As {
    As::Header(format!("Bearer {token}"))
}

fn page(rig: &Rig) -> String {
    let path = rig.tree.path().join(".lavish/billing/index.html");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        "<html><head><title>Billing options</title></head><body>x</body></html>",
    )
    .unwrap();
    path.to_string_lossy().into_owned()
}

async fn publish(rig: &Rig, token: &str) -> Value {
    let body = json!({ "files": [page(rig)] }).to_string();
    send(
        &rig.app,
        Method::POST,
        "/api/artifacts",
        &bearer(token),
        Some(&body),
    )
    .await
    .json()
}

#[tokio::test]
async fn a_sessions_token_publishes_and_the_answer_names_the_id_the_title_and_the_link() {
    let rig = rig();
    let answer = publish(&rig, &rig.ann).await;
    let id = answer["id"].as_str().unwrap();
    assert!(id.starts_with("art-"));
    assert_eq!(answer["title"], "Billing options");
    assert_eq!(answer["kind"], "lavish");
    assert_eq!(
        answer["url"],
        format!("http://workspace.test/artifacts?artifact={id}")
    );
    let audit = api_support::audit_rows(&rig.fixture.open_db());
    assert!(
        audit.iter().any(|(subject, verb, _, outcome, _)| {
            subject.as_deref() == Some("session:Ann")
                && verb == "artifact.publish"
                && outcome == "ok"
        }),
        "{audit:?}"
    );
}

#[test]
fn artifact_publish_derives_a_title_without_a_flag_and_honors_an_explicit_title() {
    let rig = rig();
    let env = &rig.fixture.world.env;
    let _server = crate::tests::in_process::InProcessServer::serve(
        env,
        &crate::bind::overlord_url(env),
        rig.app.clone(),
    );
    let root = rig.tree.path().canonicalize().unwrap();
    let publish = |file: &str, title: Option<&str>| {
        let path = root.join(file);
        std::fs::write(&path, "# Title from the document\n").unwrap();
        let mut cli = crate::tests::verb_support::Cli::new(&rig.fixture.world);
        cli.env("OVERLORD_SESSION", "Ann")
            .env("OVERLORD_KEY", KEY)
            .args(["artifact", "publish", "--files", path.to_str().unwrap()]);
        if let Some(title) = title {
            cli.args(["--title", title]);
        }
        let answer = cli.run();
        assert_eq!(answer.code, 0, "{}\n{}", answer.stdout, answer.stderr);
        answer.stdout
    };
    assert!(publish("from-heading.md", None).contains(": Title from the document\n"));
    assert!(
        publish("explicit.md", Some("Title from the flag")).contains(": Title from the flag\n")
    );
}

#[tokio::test]
async fn a_publish_with_no_overlord_page_open_is_not_shown() {
    let rig = rig();
    assert_eq!(publish(&rig, &rig.ann).await["shown"], false);
}

#[tokio::test]
async fn a_publish_opens_in_the_workspaces_open_page_and_says_so() {
    let rig = rig();
    let mut page = Wire::open(&rig.app).await;
    let answer = publish(&rig, &rig.ann).await;
    assert_eq!(answer["shown"], true);
    assert_eq!(
        page.artifact(Duration::from_secs(2)).await,
        Some(json!({ "id": answer["id"], "session": "Ann" }))
    );
}

#[tokio::test]
async fn a_page_that_opens_no_artifacts_is_neither_told_nor_counted() {
    let rig = rig();
    let mut alone = Wire::open_at(
        &rig.app,
        "/api/stream?project=%2Ftest%2Fworkspace&opens_artifacts=false",
    )
    .await;
    assert_eq!(publish(&rig, &rig.ann).await["shown"], false);
    assert_eq!(alone.artifact(Duration::from_millis(300)).await, None);
}

#[tokio::test]
async fn a_closed_page_no_longer_counts_as_showing() {
    let rig = rig();
    drop(Wire::open(&rig.app).await);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(publish(&rig, &rig.ann).await["shown"], false);
}

#[tokio::test]
async fn nobody_but_a_session_publishes() {
    let rig = rig();
    let body = json!({ "files": [page(&rig)] }).to_string();
    for who in [As::Bearer, As::Session(sign_in(&rig.fixture.open_db(), T0))] {
        let path = "/api/artifacts?project=%2Ftest%2Fworkspace";
        let answer = send(&rig.app, Method::POST, path, &who, Some(&body)).await;
        assert_eq!(answer.status, StatusCode::CONFLICT, "{who:?}");
        assert!(
            answer.error().contains("only a session publishes"),
            "{}",
            answer.error()
        );
    }
    let anonymous = send(
        &rig.app,
        Method::POST,
        "/api/artifacts",
        &As::Nobody,
        Some(&body),
    )
    .await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    // A file outside the worktree is the handler's refusal, not the gate's.
    let elsewhere = tempfile::tempdir().unwrap();
    let file = elsewhere.path().join("x.html");
    std::fs::write(&file, "<title>x</title>").unwrap();
    let outside = send(
        &rig.app,
        Method::POST,
        "/api/artifacts",
        &bearer(&rig.ann),
        Some(&json!({ "files": [file] }).to_string()),
    )
    .await;
    assert_eq!(outside.status, StatusCode::CONFLICT);
    assert!(outside.error().contains("outside"));
    let missing = send(
        &rig.app,
        Method::POST,
        "/api/artifacts",
        &bearer(&rig.ann),
        Some("{}"),
    )
    .await;
    assert_eq!(missing.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_session_and_the_users_session_list_the_workspaces_artifacts_narrowed_by_session_slug_and_kind()
 {
    let rig = rig();
    let published = publish(&rig, &rig.ann).await;
    let mine = send(
        &rig.app,
        Method::GET,
        "/api/artifacts",
        &bearer(&rig.ann),
        None,
    )
    .await
    .json();
    assert_eq!(mine.as_array().unwrap().len(), 1);
    let first = &mine[0];
    assert_eq!(first["id"], published["id"]);
    assert_eq!(first["session"], "Ann");
    assert_eq!(first["kind"], "lavish");
    assert_eq!(first["slug"], "t1");
    assert_eq!(first["pr"], Value::Null);
    assert_eq!(first["files"], json!([first["file"]]));
    assert_eq!(first["state"], "open");
    assert_eq!(first["endedTs"], Value::Null);
    assert!(
        first["createdTs"].is_number() && first["file"].as_str().unwrap().ends_with("index.html")
    );
    // Bob sees the workspace's, narrowed as he asks.
    let get = |path: &'static str, who: As| {
        let app = rig.app.clone();
        async move { send(&app, Method::GET, path, &who, None).await.json() }
    };
    assert_eq!(
        get("/api/artifacts", bearer(&rig.bob))
            .await
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        get("/api/artifacts?session=Bob", bearer(&rig.bob)).await,
        json!([])
    );
    assert_eq!(
        get("/api/artifacts?kind=doc", bearer(&rig.bob)).await,
        json!([])
    );
    assert_eq!(
        get("/api/artifacts?kind=lavish", bearer(&rig.bob))
            .await
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let web = As::Session(sign_in(&rig.fixture.open_db(), T0));
    let all = send(
        &rig.app,
        Method::GET,
        "/api/artifacts?project=%2Ftest%2Fworkspace",
        &web,
        None,
    )
    .await
    .json();
    assert_eq!(all.as_array().unwrap().len(), 1);
    let by_slug = send(
        &rig.app,
        Method::GET,
        "/api/artifacts?project=%2Ftest%2Fworkspace&slug=nope",
        &web,
        None,
    )
    .await
    .json();
    assert_eq!(by_slug, json!([]));
    let no_project = send(&rig.app, Method::GET, "/api/artifacts", &web, None).await;
    assert_eq!(no_project.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn only_the_users_web_session_frames_an_artifact() {
    let rig = rig();
    let id = publish(&rig, &rig.ann).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = format!("/api/artifacts/{id}/frame?project=%2Ftest%2Fworkspace");
    let body = json!({ "scheme": "dark" }).to_string();
    let web = As::Session(sign_in(&rig.fixture.open_db(), T0));
    let framed = send(&rig.app, Method::POST, &path, &web, Some(&body)).await;
    assert_eq!(framed.status, StatusCode::OK, "{}", framed.text);
    let framed = framed.json();
    assert!(framed["src"].as_str().unwrap().starts_with("/lavish/v/"));
    assert_eq!(
        (
            framed["revision"].as_u64(),
            framed["title"].as_str(),
            framed["state"].as_str()
        ),
        (Some(1), Some("Billing options"), Some("open"))
    );
    assert_eq!(
        rig.watch.live(KEY, T0),
        std::slice::from_ref(&id),
        "a frame puts the artifact on the change stream's watch"
    );
    // A session's token is refused by the gate, the bearer by the route.
    let child = send(
        &rig.app,
        Method::POST,
        &path,
        &bearer(&rig.ann),
        Some(&body),
    )
    .await;
    assert_eq!(child.status, StatusCode::FORBIDDEN);
    let api = send(&rig.app, Method::POST, &path, &As::Bearer, Some(&body)).await;
    assert_eq!(api.status, StatusCode::CONFLICT);
    let bad = send(
        &rig.app,
        Method::POST,
        &path,
        &web,
        Some(&json!({ "scheme": "sepia" }).to_string()),
    )
    .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    let none = send(
        &rig.app,
        Method::POST,
        "/api/artifacts/art-zzzzzzzz/frame?project=%2Ftest%2Fworkspace",
        &web,
        Some(&body),
    )
    .await;
    assert_eq!(none.status, StatusCode::NOT_FOUND);
    assert_eq!(
        rig.watch.live(KEY, T0),
        std::slice::from_ref(&id),
        "a refused or failed frame watches nothing"
    );
}

#[tokio::test]
async fn the_author_or_the_users_session_ends_an_artifact_and_nobody_else() {
    let rig = rig();
    let id = publish(&rig, &rig.ann).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = format!("/api/artifacts/{id}/end");
    let other = send(&rig.app, Method::POST, &path, &bearer(&rig.bob), None).await;
    assert_eq!(other.status, StatusCode::FORBIDDEN);
    let api = send(
        &rig.app,
        Method::POST,
        &format!("{path}?project=%2Ftest%2Fworkspace"),
        &As::Bearer,
        None,
    )
    .await;
    assert_eq!(api.status, StatusCode::CONFLICT);
    let ended = send(&rig.app, Method::POST, &path, &bearer(&rig.ann), None).await;
    assert_eq!(ended.status, StatusCode::OK, "{}", ended.text);
    assert_eq!(ended.json()["state"], "ended");
    let again = send(
        &rig.app,
        Method::POST,
        &format!("{path}?project=%2Ftest%2Fworkspace"),
        &As::Session(sign_in(&rig.fixture.open_db(), T0)),
        None,
    )
    .await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(again.json()["state"], "ended");
}
