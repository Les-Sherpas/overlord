//! `GET /lavish/v/{cap}/{*rest}`: the artifact's content for a sandboxed frame. The frame's document has an opaque origin
//! and sends no cookie, so a capability in the path is its authority (`capability`); the route sits on the root router,
//! outside `/api` and its gate. What is forwarded to lavish is the path the adapter allows and three query parameters
//! rebuilt from the browser's, from this process alone: nothing else of the browser's request, and none of lavish's `Set-Cookie`.

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, Uri, header};
use axum::response::Response;
use axum::routing::get;
use percent_encoding::utf8_percent_encode;
use tower_http::services::ServeDir;

use super::adapter::{self, Route};
use crate::api::Shared;

/// The largest page held whole to rewrite its SDK tag.
const MAX_PAGE: usize = 32 * 1024 * 1024;

pub fn router(deps: Shared) -> Router {
    Router::new()
        .route("/lavish/v/{cap}/{*rest}", get(serve))
        .method_not_allowed_fallback(|| async { gone() })
        .with_state(deps)
}

fn gone() -> Response {
    status(StatusCode::NOT_FOUND)
}

fn status(code: StatusCode) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = code;
    response
}

fn apply(response: &mut Response, headers: Vec<(&'static str, String)>) {
    for (name, value) in headers {
        if let Ok(value) = HeaderValue::from_str(&value) {
            response
                .headers_mut()
                .insert(HeaderName::from_static(name), value);
        }
    }
}

/// What the frame's document shows for a navigation the proxy could not answer: the viewer's frame never shows a bare
/// status or a browser error page. Static, no script, in the app's light and dark colours.
const FAILED_PAGE: &str = "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Artifact unavailable</title>\
<meta name=\"color-scheme\" content=\"light dark\"><style>\
body{margin:0;display:grid;place-items:center;min-height:100vh;font:14px/1.5 system-ui,sans-serif;background:#f8f9fb;color:#242933}\
main{max-width:28rem;padding:1.5rem}h1{font-size:1rem;margin:0 0 .25rem}p{margin:0;color:#4c566a}\
@media(prefers-color-scheme:dark){body{background:#2e3440;color:#eceff4}p{color:#c2ccda}}\
</style></head><body><main><h1>This artifact can't be shown</h1><p>{reason}</p></main></body></html>";

/// Why a page navigation failed, in words for the person looking at the frame.
fn failed_reason(code: StatusCode) -> &'static str {
    match code {
        StatusCode::NOT_FOUND => {
            "Its link expired or its file is gone. Reopen it from the side panel."
        }
        StatusCode::SERVICE_UNAVAILABLE => "The artifact viewer isn't running.",
        _ => "The artifact viewer answered with an error. Try again from the side panel.",
    }
}

fn failed_page(code: StatusCode) -> Response {
    let mut response = Response::new(Body::from(
        FAILED_PAGE.replace("{reason}", failed_reason(code)),
    ));
    *response.status_mut() = code;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    apply(&mut response, adapter::security_headers(None, false));
    response
}

async fn serve(
    State(deps): State<Shared>,
    path: Path<(String, String)>,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    let navigates = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|accept| accept.contains("text/html"));
    let response = answer(State(deps), path, uri).await;
    if navigates && (response.status().is_client_error() || response.status().is_server_error()) {
        failed_page(response.status())
    } else {
        response
    }
}

async fn answer(
    State(deps): State<Shared>,
    Path((cap, rest)): Path<(String, String)>,
    uri: Uri,
) -> Response {
    let grant = {
        let db = deps.db();
        deps.lavish.capabilities.lookup(&cap, deps.now(), &db)
    };
    let Some(grant) = grant else {
        return gone();
    };
    let target = match adapter::route_of(&rest, &grant.key) {
        Some(Route::Kit(file)) => return kit(&deps, file).await,
        Some(Route::Sdk)
            if adapter::query_key(uri.query()).as_deref() == Some(grant.key.as_str()) =>
        {
            "sdk.js".to_owned()
        }
        Some(Route::Page) => format!("artifact/{}/index.html", grant.key),
        Some(Route::Asset(tail)) => {
            let tail: Vec<String> = tail
                .split('/')
                .map(|part| utf8_percent_encode(part, adapter::STRICT).to_string())
                .collect();
            format!("artifact/{}/{}", grant.key, tail.join("/"))
        }
        Some(Route::Sdk) | None => return gone(),
    };
    let Some(query) = adapter::forwarded_query(uri.query()) else {
        return gone();
    };
    let page = matches!(adapter::route_of(&rest, &grant.key), Some(Route::Page));
    forward(&deps, &cap, &target, &query, page).await
}

async fn forward(deps: &Shared, cap: &str, target: &str, query: &str, page: bool) -> Response {
    let endpoint = match deps.lavish.ensure().await {
        Ok(endpoint) => endpoint,
        Err(e) => {
            tracing::info!("lavish: proxy: {}", e.message());
            return status(StatusCode::SERVICE_UNAVAILABLE);
        }
    };
    let url = if query.is_empty() {
        format!("{}/{target}", endpoint.origin())
    } else {
        format!("{}/{target}?{query}", endpoint.origin())
    };
    let reply = match deps.lavish.http().bytes("GET", &url, &[], None, None).await {
        Ok(reply) => reply,
        Err(e) => {
            tracing::info!("lavish: proxy: {e}");
            return status(StatusCode::BAD_GATEWAY);
        }
    };
    let code = StatusCode::from_u16(reply.status).unwrap_or(StatusCode::BAD_GATEWAY);
    let header_of = |name: &str| {
        reply
            .headers
            .iter()
            .find_map(|(held, value)| (held == name).then(|| value.clone()))
    };
    let csp = header_of("content-security-policy");
    let (content_type, disposition) = (header_of("content-type"), header_of("content-disposition"));
    let rewrite = page && code == StatusCode::OK;
    let body = if rewrite {
        if reply.body.len() > MAX_PAGE {
            return status(StatusCode::BAD_GATEWAY);
        }
        let Ok(html) = String::from_utf8(reply.body) else {
            tracing::warn!("lavish: proxy: adapter check failed: the page is not UTF-8");
            return status(StatusCode::BAD_GATEWAY);
        };
        match adapter::rewrite_index(&html, cap) {
            Ok(page) => Body::from(page),
            Err(why) => {
                tracing::warn!("lavish: proxy: {why}");
                return status(StatusCode::BAD_GATEWAY);
            }
        }
    } else {
        Body::from(reply.body)
    };
    let mut response = Response::new(body);
    *response.status_mut() = code;
    let carried = [
        (header::CONTENT_TYPE, content_type),
        (header::CONTENT_DISPOSITION, disposition),
    ];
    for (name, value) in carried {
        if let Some(value) = value.and_then(|v| HeaderValue::from_str(&v).ok()) {
            response.headers_mut().insert(name, value);
        }
    }
    apply(
        &mut response,
        adapter::security_headers(csp.as_deref(), false),
    );
    response
}

/// `_overlord/<file>`: the Overlord kit (theme, bridge, fonts) from the web build's `artifact-kit/`.
async fn kit(deps: &Shared, file: &str) -> Response {
    let Some(dist) = deps.web_dist.as_deref() else {
        return gone();
    };
    let Ok(request) = axum::http::Request::builder()
        .uri(format!("/{file}"))
        .body(Body::empty())
    else {
        return gone();
    };
    let Ok(served) = ServeDir::new(dist.join("artifact-kit"))
        .try_call(request)
        .await
    else {
        return gone();
    };
    if served.status() != StatusCode::OK {
        return gone();
    }
    let mut response = served.map(Body::new);
    apply(&mut response, adapter::security_headers(None, true));
    response
}
