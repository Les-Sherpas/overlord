//! The web app's built bundle (`web/dist`) and `serveApp`'s not-found, served beside `/api` when overlordd is given
//! one: a file as itself (tower-http's `ServeDir`), any other path as `index.html` (its `ServeFile` fallback) so the
//! SPA's router answers it. Hashed assets are cached for good; the HTML never is.

use std::path::PathBuf;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use tower_http::services::{ServeDir, ServeFile};

use super::http::{Shared, problem};

/// Everything outside `/api` and `/healthz`: the bundle's file or its `index.html` for a GET, else the 404.
pub async fn serve(deps: &Shared, req: Request) -> Response {
    let not_found = |dist: bool| {
        problem(
            StatusCode::NOT_FOUND,
            if dist {
                "no such route"
            } else {
                "no web bundle: set OVERLORD_WEB_DIST or install one (packaging/macos)"
            },
        )
    };
    let Some(dist) = deps.web_dist.as_deref() else {
        return not_found(false);
    };
    if req.method() != Method::GET && req.method() != Method::HEAD {
        return not_found(true);
    }
    let path = req.uri().path().to_owned();
    let served = ServeDir::new(dist)
        .fallback(ServeFile::new(dist.join("index.html")))
        .try_call(req)
        .await;
    let Ok(response) = served else {
        return not_found(true);
    };
    let mut response = response.map(Body::new);
    if response.status() == StatusCode::NOT_FOUND {
        return not_found(true);
    }
    let html = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.starts_with("text/html"));
    let immutable = !html && path.starts_with("/assets/");
    let headers = response.headers_mut();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(if immutable {
            "public, max-age=31536000, immutable"
        } else {
            "no-store"
        }),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    // The PWA's service worker (`web/src/sw/worker.js`) controls the whole origin; like every file outside
    // `/assets` it is `no-store`, so the browser checks it on every update and an upgrade reaches an installed app.
    if path == "/sw.js" {
        headers.insert(
            header::HeaderName::from_static("service-worker-allowed"),
            HeaderValue::from_static("/"),
        );
    }
    if html {
        let origins = deps.origins().join(" ");
        let csp = [
            "default-src 'self'".to_owned(),
            "script-src 'self' 'sha256-xiXviHO1lSPAiXrw9FGQPsL5PXdBJIIwzSQoyaQo8mU='".to_owned(),
            format!("connect-src 'self' {origins}"),
            format!("img-src 'self' data: blob: {origins}"),
            "style-src 'self' 'unsafe-inline'".to_owned(),
            "frame-ancestors 'none'".to_owned(),
            "base-uri 'none'".to_owned(),
            "form-action 'self'".to_owned(),
        ]
        .join("; ");
        if let Ok(value) = HeaderValue::from_str(&csp) {
            headers.insert(header::CONTENT_SECURITY_POLICY, value);
        }
    }
    response
}

/// The SPA bundle overlordd serves: `OVERLORD_WEB_DIST`, else the install's `web/dist`; `None` unless it holds
/// `index.html`.
pub fn web_dist(env: &overlord_core::Env) -> Option<PathBuf> {
    let dist = crate::config::daemon::daemon_setting(env, "OVERLORD_WEB_DIST")
        .ok()
        .flatten()
        .map_or_else(
            || overlord_core::version::install_dir(env).join("web/dist"),
            PathBuf::from,
        );
    dist.join("index.html").exists().then_some(dist)
}
