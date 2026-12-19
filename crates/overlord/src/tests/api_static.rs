//! The SPA bundle overlordd serves beside `/api` when it is given one, and only then.

use crate::tests::api_support;

use std::fs;
use std::path::Path;

use crate::api::static_files::web_dist;
use api_support::{As, Fixture, app, get, send};
use axum::Router;
use axum::http::{Method, StatusCode};
use tempfile::TempDir;

/// A bundle: `index.html` and one hashed asset.
fn bundle() -> TempDir {
    let dist = tempfile::Builder::new()
        .prefix("overlord-dist-")
        .tempdir()
        .unwrap();
    fs::write(dist.path().join("index.html"), "<html>spa</html>").unwrap();
    fs::create_dir(dist.path().join("assets")).unwrap();
    fs::write(dist.path().join("assets/a.js"), "export {};\n").unwrap();
    dist
}

/// The API over the base workspace, serving `dist` when given.
fn serve(f: &Fixture, dist: Option<&Path>) -> Router {
    let mut deps = f.deps();
    deps.web_dist = dist.map(Path::to_path_buf);
    app(deps)
}

#[tokio::test]
async fn serves_index_html_for_root_and_unknown_spa_paths_files_as_themselves() {
    let f = Fixture::new();
    let dist = bundle();
    let api = serve(&f, Some(dist.path()));
    let root = send(&api, Method::GET, "/", &As::Nobody, None).await;
    assert!(root.text.contains("spa"), "{}", root.text);
    assert_eq!(root.header("cache-control"), Some("no-store"));
    let csp = root.header("content-security-policy").unwrap();
    assert!(csp.contains("frame-ancestors 'none'"));
    // The page's scripts stay `'self'` plus one inline hash: a `blob:` or `data:` here would let any injected script URL run.
    let script_src = csp
        .split("; ")
        .find(|directive| directive.starts_with("script-src "))
        .unwrap();
    assert!(script_src.contains("'self'"), "{script_src}");
    assert!(
        !script_src.contains("blob:") && !script_src.contains("data:"),
        "{script_src}"
    );
    let spa = send(&api, Method::GET, "/sessions/w1", &As::Nobody, None).await;
    assert!(spa.text.contains("spa"), "{}", spa.text);
    let asset = send(&api, Method::GET, "/assets/a.js", &As::Nobody, None).await;
    assert_eq!(asset.header("content-type"), Some("text/javascript"));
    assert!(asset.header("cache-control").unwrap().contains("immutable"));
}

#[tokio::test]
async fn serves_the_lens_frame_shell_under_its_own_csp_that_runs_inline_scripts() {
    let f = Fixture::new();
    let dist = bundle();
    fs::write(
        dist.path().join("lens-frame.html"),
        "<script>shell</script>",
    )
    .unwrap();
    let api = serve(&f, Some(dist.path()));
    let shell = send(&api, Method::GET, "/lens-frame.html", &As::Nobody, None).await;
    assert_eq!(shell.status, StatusCode::OK, "{}", shell.text);
    assert!(shell.text.contains("shell"), "{}", shell.text);
    // The page's CSP would block every inline script of the lens document the shell is handed.
    assert_eq!(
        shell.header("content-security-policy"),
        Some(
            "sandbox allow-scripts; default-src 'none'; style-src 'unsafe-inline'; \
script-src 'unsafe-inline'; img-src data: blob:; base-uri 'none'; form-action 'none'; frame-ancestors 'self'"
        )
    );
    // Every other page keeps the app's CSP.
    let root = send(&api, Method::GET, "/", &As::Nobody, None).await;
    assert!(
        !root
            .header("content-security-policy")
            .unwrap()
            .contains("'unsafe-inline'; img-src data:"),
        "{:?}",
        root.header("content-security-policy")
    );
}

#[tokio::test]
async fn leaves_api_and_healthz_to_the_api() {
    let f = Fixture::new();
    let dist = bundle();
    let api = serve(&f, Some(dist.path()));
    let health = send(&api, Method::GET, "/healthz", &As::Nobody, None).await;
    assert_eq!(health.status, StatusCode::OK);
    let unknown = get(&api, "/api/nope").await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    assert_eq!(unknown.error(), "no such route");
    // `/api/` is the API's too: the gate's 401, then its 404, never the SPA.
    let anonymous = send(&api, Method::GET, "/api/", &As::Nobody, None).await;
    assert_eq!(
        anonymous.status,
        StatusCode::UNAUTHORIZED,
        "{}",
        anonymous.text
    );
    let root = get(&api, "/api/").await;
    assert_eq!(root.status, StatusCode::NOT_FOUND);
    assert_eq!(root.error(), "no such route");
}

#[tokio::test]
async fn without_a_bundle_root_is_404_json_naming_overlord_web_dist() {
    let f = Fixture::new();
    let api = serve(&f, None);
    let res = send(&api, Method::GET, "/", &As::Nobody, None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    assert!(res.error().contains("OVERLORD_WEB_DIST"), "{}", res.text);
}

#[tokio::test]
async fn never_serves_a_file_outside_the_bundle_a_climbing_path_reads_as_the_spa() {
    let f = Fixture::new();
    let dist = bundle();
    let api = serve(&f, Some(dist.path()));
    let res = send(
        &api,
        Method::GET,
        "/..%2f..%2fetc%2fpasswd",
        &As::Nobody,
        None,
    )
    .await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(res.text.contains("spa"), "{}", res.text);
}

/// The PWA's files: the worker never cached by the browser and allowed the whole origin, the manifest as one.
#[tokio::test]
async fn serves_the_service_worker_uncached_over_the_whole_origin_and_the_manifest_typed() {
    let f = Fixture::new();
    let dist = bundle();
    fs::write(dist.path().join("sw.js"), "self.addEventListener;\n").unwrap();
    fs::write(dist.path().join("manifest.webmanifest"), "{}\n").unwrap();
    let api = serve(&f, Some(dist.path()));
    let worker = send(&api, Method::GET, "/sw.js", &As::Nobody, None).await;
    assert_eq!(worker.status, StatusCode::OK);
    assert_eq!(worker.header("content-type"), Some("text/javascript"));
    assert_eq!(worker.header("cache-control"), Some("no-store"));
    assert_eq!(worker.header("service-worker-allowed"), Some("/"));
    let manifest = send(
        &api,
        Method::GET,
        "/manifest.webmanifest",
        &As::Nobody,
        None,
    )
    .await;
    assert_eq!(
        manifest.header("content-type"),
        Some("application/manifest+json")
    );
    assert_eq!(manifest.header("cache-control"), Some("no-store"));
    let asset = send(&api, Method::GET, "/assets/a.js", &As::Nobody, None).await;
    assert_eq!(asset.header("service-worker-allowed"), None);
}

/// `OVERLORD_WEB_DIST` names the bundle, taken only when it holds `index.html`.
#[test]
fn overlord_web_dist_names_the_bundle_only_when_it_holds_index_html() {
    let f = Fixture::new();
    let dist = bundle();
    let env = f
        .env
        .clone()
        .with("OVERLORD_WEB_DIST", dist.path().to_string_lossy());
    assert_eq!(web_dist(&env), Some(dist.path().to_path_buf()));
    let empty = tempfile::tempdir().unwrap();
    let env = f
        .env
        .clone()
        .with("OVERLORD_WEB_DIST", empty.path().to_string_lossy());
    assert_eq!(web_dist(&env), None);
}
