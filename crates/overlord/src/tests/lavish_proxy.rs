//! The proxy: what a sandboxed frame may fetch under its capability, what lavish is sent, what comes back.

use crate::tests::api_support;
use crate::tests::lavish_support;

use std::net::SocketAddr;
use std::sync::Arc;

use crate::api::ApiDeps;
use crate::api::auth::sessions::{create_session, revoke_all};
use crate::lavish::runtime::Lavish;
use crate::lavish::service::{self, Author, Scheme};
use api_support::{Fixture, KEY, ORIGIN, T0, app};
use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use lavish_support::{FakeSpawner, Mode, lavish_deps, ticket_tree};
use tower::ServiceExt as _;

struct Rig {
    fixture: Fixture,
    spawner: Arc<FakeSpawner>,
    lavish: Arc<Lavish>,
    app: Router,
    /// The frame's path, and the capability and key inside it.
    src: String,
    cap: String,
    dist: tempfile::TempDir,
    _tree: tempfile::TempDir,
}

async fn rig(with_dist: bool) -> Rig {
    let fixture = Fixture::new();
    let spawner = FakeSpawner::new(&fixture.env, Mode::Healthy);
    let tree = ticket_tree(&fixture);
    let dist = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dist.path().join("artifact-kit")).unwrap();
    std::fs::write(dist.path().join("artifact-kit/theme.css"), ":root{--x:1}").unwrap();
    std::fs::write(dist.path().join("artifact-kit/bridge.js"), "// bridge").unwrap();
    let mut deps = lavish_deps(&fixture, spawner.clone());
    if with_dist {
        deps.web_dist = Some(dist.path().to_owned());
    }
    let lavish = deps.lavish.clone();
    let file = tree.path().join(".lavish/billing/index.html");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        "<html><head><title>Billing options</title></head><body>x</body></html>",
    )
    .unwrap();
    let published = service::publish(
        &deps,
        &Author {
            workspace: KEY.into(),
            session: "Ann".into(),
        },
        file.to_str().unwrap(),
    )
    .await
    .unwrap();
    let (_cookie, web) = create_session(&fixture.open_db(), "user", T0).unwrap();
    let framed = service::frame(&deps, KEY, &published.id, Scheme::Dark, &web.id)
        .await
        .unwrap();
    let cap = framed.src["/lavish/v/".len()..]
        .split('/')
        .next()
        .unwrap()
        .to_owned();
    Rig {
        fixture,
        spawner,
        lavish,
        app: app(deps),
        src: framed.src,
        cap,
        dist,
        _tree: tree,
    }
}

async fn get(app: &Router, path: &str, extra: &[(&str, &str)]) -> (StatusCode, HeaderMap, String) {
    let mut req = Request::builder().method(Method::GET).uri(path);
    for (name, value) in extra {
        req = req.header(*name, *value);
    }
    let mut req = req.body(Body::empty()).unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 50_000))));
    let res = app.clone().oneshot(req).await.unwrap();
    let (status, headers) = (res.status(), res.headers().clone());
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    (
        status,
        headers,
        String::from_utf8_lossy(&bytes).into_owned(),
    )
}

#[tokio::test]
async fn the_page_loads_through_the_proxy_rewritten_and_lavish_is_sent_nothing_of_the_browsers() {
    let rig = rig(true).await;
    let browser = [
        ("cookie", "overlord_sid=secret"),
        ("authorization", "Bearer t0k"),
        ("origin", ORIGIN),
        ("referer", "http://workspace.test/sessions/Ann"),
    ];
    let (status, headers, body) = get(&rig.app, &rig.src, &browser).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let cap = &rig.cap;
    assert!(body.contains(&format!("<script src=\"/lavish/v/{cap}/sdk.js?key=fakekey&artifact_revision=1&artifact_load_token=tok1\"></script>")), "{body}");
    assert!(body.contains(&format!("<link rel=\"stylesheet\" href=\"/lavish/v/{cap}/_overlord/theme.css\"><script src=\"/lavish/v/{cap}/_overlord/bridge.js\"></script>")));
    assert!(!body.contains("src=\"/sdk.js"));
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    assert_eq!(
        header("content-security-policy").as_deref(),
        Some(
            "sandbox allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox allow-downloads; frame-ancestors 'self'"
        )
    );
    assert_eq!(header("referrer-policy").as_deref(), Some("no-referrer"));
    assert_eq!(header("cache-control").as_deref(), Some("no-store"));
    assert_eq!(header("x-content-type-options").as_deref(), Some("nosniff"));
    assert_eq!(header("set-cookie"), None, "lavish's cookie is dropped");
    assert_eq!(
        header("content-type").as_deref(),
        Some("text/html; charset=utf-8")
    );
    let seen = rig.spawner.seen.lock().unwrap();
    let asked = seen
        .iter()
        .rev()
        .find(|s| s.path == "/artifact/fakekey/index.html")
        .unwrap();
    let port = rig.lavish.running().unwrap().port;
    assert_eq!(
        asked.header("host"),
        Some(format!("127.0.0.1:{port}").as_str())
    );
    assert_eq!(asked.query, "artifact_load_token=tok1&artifact_revision=1");
    for name in ["cookie", "authorization", "origin", "referer"] {
        assert_eq!(asked.header(name), None, "{name} reached lavish");
    }
}

#[tokio::test]
async fn assets_and_the_sdk_come_through_and_nothing_else_of_lavish_is_reachable() {
    let rig = rig(true).await;
    let cap = &rig.cap;
    let (status, headers, body) = get(
        &rig.app,
        &format!("/lavish/v/{cap}/artifact/fakekey/pic.svg"),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers.get("content-type").unwrap(), "image/svg+xml");
    assert!(body.starts_with("<svg"));
    assert!(
        headers
            .get("content-security-policy")
            .unwrap()
            .to_str()
            .unwrap()
            .ends_with("; frame-ancestors 'self'")
    );
    let (status, headers, body) = get(
        &rig.app,
        &format!("/lavish/v/{cap}/sdk.js?key=fakekey&artifact_revision=1&artifact_load_token=tok1"),
        &[],
    )
    .await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, "// sdk"));
    assert!(
        headers
            .get("content-security-policy")
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("sandbox ")
    );
    for path in [
        format!("/lavish/v/{cap}/sdk.js?key=otherkey"),
        format!("/lavish/v/{cap}/sdk.js"),
        format!("/lavish/v/{cap}/sdk.js?key=fakekey&key=otherkey"),
        format!("/lavish/v/{cap}/artifact/fakekey/a//pic.svg"),
        format!("/lavish/v/{cap}/artifact/otherkey/index.html"),
        format!("/lavish/v/{cap}/artifact/fakekey/%2e%2e/%2e%2e/etc/passwd"),
        format!("/lavish/v/{cap}/artifact/fakekey/..%5C..%5Capi/sessions"),
        format!("/lavish/v/{cap}/artifact/fakekey/%2e%2e%5Cotherkey%5Cindex.html"),
        format!("/lavish/v/{cap}/artifact/fakekey/a%00b.svg"),
        format!("/lavish/v/{cap}/whiteboard-frame"),
        format!("/lavish/v/{cap}/api/sessions"),
        format!("/lavish/v/{cap}/_overlord/fonts/a.woff2"),
        "/lavish/v/not-a-capability/artifact/fakekey/index.html".to_owned(),
    ] {
        let (status, _, body) = get(&rig.app, &path, &[]).await;
        assert_eq!(
            (status, body.as_str()),
            (StatusCode::NOT_FOUND, ""),
            "{path}"
        );
    }
    assert!(
        rig.spawner
            .seen
            .lock()
            .unwrap()
            .iter()
            .all(|s| !(s.path == "/whiteboard-frame"
                || s.path.contains("passwd")
                || s.path.contains("otherkey")
                || (s.method == "GET" && s.path.starts_with("/api/"))))
    );
    let (status, ..) = get(
        &rig.app,
        &format!("/lavish/v/{cap}/artifact/fakekey/pic.svg?key=fakekey&evil=1&x%5B%5D=2&artifact_revision=3"),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let last = rig.spawner.seen.lock().unwrap().last().cloned().unwrap();
    assert_eq!(
        (last.path.as_str(), last.query.as_str()),
        (
            "/artifact/fakekey/pic.svg",
            "key=fakekey&artifact_revision=3"
        )
    );
    let post = rig
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/lavish/v/{cap}/sdk.js?key=fakekey"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(post.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_capability_ends_after_twelve_hours_and_with_the_web_session_it_was_minted_for() {
    let rig = rig(true).await;
    let (status, ..) = get(&rig.app, &rig.src, &[]).await;
    assert_eq!(status, StatusCode::OK);
    // The same lavish, a clock thirteen hours on.
    let mut late: ApiDeps = rig.fixture.deps_at(T0 + 13.0 * 3600.0);
    late.lavish = rig.lavish.clone();
    let (status, _, body) = get(&app(late), &rig.src, &[]).await;
    assert_eq!((status, body.as_str()), (StatusCode::NOT_FOUND, ""));
    revoke_all(&rig.fixture.open_db(), "user").unwrap();
    let (status, ..) = get(&rig.app, &rig.src, &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_overlord_kit_comes_from_the_web_build_with_cors_for_the_fonts() {
    let rig = rig(true).await;
    let cap = &rig.cap;
    let (status, headers, body) = get(
        &rig.app,
        &format!("/lavish/v/{cap}/_overlord/theme.css"),
        &[],
    )
    .await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, ":root{--x:1}"));
    assert_eq!(headers.get("access-control-allow-origin").unwrap(), "*");
    assert!(
        headers
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("text/css")
    );
    assert_eq!(headers.get("cache-control").unwrap(), "no-store");
    let (status, ..) = get(
        &rig.app,
        &format!("/lavish/v/{cap}/_overlord/missing.css"),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(rig.dist.path().join("artifact-kit/bridge.js").exists());
    let bare = rig_without_dist().await;
    let (status, ..) = get(
        &bare.app,
        &format!("/lavish/v/{}/_overlord/theme.css", bare.cap),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "no web bundle, no kit");
}

async fn rig_without_dist() -> Rig {
    rig(false).await
}

#[tokio::test]
async fn a_page_without_lavishs_tag_is_a_502_and_a_stopped_lavish_starts_again_for_the_browser() {
    let rig = rig(true).await;
    *rig.spawner.page.lock().unwrap() = "<html><body>plain</body></html>".to_owned();
    let (status, ..) = get(&rig.app, &rig.src, &[]).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    rig.spawner.stop_all();
    for _ in 0..100 {
        if rig.lavish.running().is_none() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let starts = rig.spawner.starts();
    let (status, ..) = get(
        &rig.app,
        &format!("/lavish/v/{}/artifact/fakekey/pic.svg", rig.cap),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rig.spawner.starts(), starts + 1);
}

#[tokio::test]
async fn a_page_the_proxy_refuses_gets_a_readable_page_for_the_frame_and_an_asset_stays_bare() {
    let rig = rig(true).await;
    *rig.spawner.page.lock().unwrap() = "<html><body>plain</body></html>".to_owned();
    let navigation = [("accept", "text/html,application/xhtml+xml")];
    let (status, headers, body) = get(&rig.app, &rig.src, &navigation).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(headers["content-type"], "text/html; charset=utf-8");
    assert!(
        headers["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("sandbox")
    );
    assert!(body.contains("This artifact can't be shown"), "{body}");
    assert!(!body.contains("<script"), "{body}");

    let expired = "/lavish/v/unknown-capability/artifact/fakekey/index.html";
    let (status, _, body) = get(&rig.app, expired, &navigation).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("link expired"), "{body}");

    let (status, _, body) = get(&rig.app, expired, &[("accept", "image/svg+xml")]).await;
    assert_eq!((status, body.as_str()), (StatusCode::NOT_FOUND, ""));
}
