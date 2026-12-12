//! `GET /plugins/v/{cap}/{*path}`: a plugin screen's files for its sandboxed frame. The frame's document has an opaque
//! origin and sends no cookie, so a capability in the path is its authority: 32 random bytes minted by an authenticated
//! call from the user's web session (`POST /api/plugins/{id}/frame`), bound to that session, one plugin and its version,
//! and kept in memory under the same TTL and cap as an artifact's ([`crate::lavish::capability`]). The route sits on the
//! root router, outside `/api` and its gate.
//!
//! It serves static files only, from the plugin's `web/` folder: a path with a `..`, empty or absolute part, or one that
//! resolves (through a symlink) outside the folder, is a 404. Each answer carries the sandbox CSP of README section 3,
//! with no network at all. An `.html` file gets the Overlord kit's stylesheet and bridge script injected; the kit itself is
//! `_overlord/<file>`, read from the web build's `plugin-kit/` folder.

use std::path::{Path, PathBuf};

use axum::Router;
use axum::body::Body;
use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::Response;
use axum::routing::get;
use overlord_core::Error;
use percent_encoding::utf8_percent_encode;

use crate::api::Shared;
use crate::api::auth::base64url;
use crate::digest::random_bytes;
use crate::lavish::adapter::STRICT;

/// What a plugin capability opens: one plugin's `web/` folder, as it was when the frame was minted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginGrant {
    pub plugin: String,
    pub version: String,
    /// The plugin's `web/` folder.
    pub web_dir: PathBuf,
    /// The https origins its `network` permission names: the only network its frame has.
    pub network_origins: Vec<String>,
    /// A dev folder (`plugins.dev_dirs`): its files change under a held capability, so none is cached.
    pub dev: bool,
}

/// The largest file the route serves.
const MAX_FILE: u64 = 32 * 1024 * 1024;

/// The kit's folder under the web build, and the path part a frame reads it under.
const KIT_DIR: &str = "plugin-kit";
const KIT_PART: &str = "_overlord";

/// A frame's sandbox CSP (README section 3). No `connect-src` and no `img-src` origin: a plugin has no network until a
/// permission names an origin. `frame-ancestors 'self'` lets only the web app frame it.
pub const CSP: &str = "sandbox allow-scripts allow-forms; default-src 'none'; script-src 'self'; \
style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self'; connect-src 'none'; \
form-action 'none'; base-uri 'none'; frame-ancestors 'self'";

/// [`CSP`] with `origins` (the plugin's granted `network` origins) allowed for images and requests.
pub fn csp_for(origins: &[String]) -> String {
    if origins.is_empty() {
        return CSP.to_owned();
    }
    let listed = origins.join(" ");
    CSP.replace(
        "img-src 'self' data: blob:",
        &format!("img-src 'self' data: blob: {listed}"),
    )
    .replace("connect-src 'none'", &format!("connect-src {listed}"))
}

pub fn router(deps: Shared) -> Router {
    Router::new()
        .route("/plugins/v/{cap}/{*rest}", get(serve))
        .method_not_allowed_fallback(|| async { status(StatusCode::NOT_FOUND) })
        .with_state(deps)
}

fn status(code: StatusCode) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = code;
    response
}

/// The `src` of a screen's frame: `entry` (relative to `web/`) under `cap`, with the load token the frame's messages carry.
pub fn frame_src(cap: &str, entry: &str, token: &str) -> String {
    let path: Vec<String> = entry
        .split('/')
        .map(|part| utf8_percent_encode(part, STRICT).to_string())
        .collect();
    format!(
        "/plugins/v/{cap}/{}?plugin_load_token={token}",
        path.join("/")
    )
}

/// A fresh load token: 16 random bytes, base64url.
pub fn load_token() -> Result<String, Error> {
    Ok(base64url(&random_bytes(16)?))
}

/// `rest` as a file inside `dir`, canonical; `None` for a part that is not plain, a file that is not there and a path
/// that resolves outside the folder (a symlink).
pub fn contained_file(dir: &Path, rest: &str) -> Option<PathBuf> {
    let plain = !rest.contains(['\\', '\0'])
        && rest
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..");
    if !plain {
        return None;
    }
    let base = dir.canonicalize().ok()?;
    let file = base.join(rest).canonicalize().ok()?;
    (file.starts_with(&base) && file.is_file()).then_some(file)
}

/// The content type of a file by its extension; a plugin's files are static assets, so the list is closed.
pub fn content_type(file: &Path) -> &'static str {
    match file
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json" | "map") => "application/json",
        Some("txt") => "text/plain; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        _ => "application/octet-stream",
    }
}

/// `html` with the kit's stylesheet before `</head>` and its bridge script before `</body>` (at the start and end when
/// either is missing). Absolute paths under `cap`, so a page in a sub-folder loads them too.
pub fn inject_kit(html: &str, cap: &str) -> String {
    let link = format!("<link rel=\"stylesheet\" href=\"/plugins/v/{cap}/{KIT_PART}/plugin.css\">");
    let script = format!("<script src=\"/plugins/v/{cap}/{KIT_PART}/plugin-bridge.js\"></script>");
    // ASCII lowercasing keeps every byte offset, so a match position indexes `html` itself.
    let lower = html.to_ascii_lowercase();
    let mut page = String::with_capacity(html.len() + link.len() + script.len());
    let head = lower.find("</head>").unwrap_or(0);
    page.push_str(&html[..head]);
    page.push_str(&link);
    let body = lower
        .rfind("</body>")
        .filter(|at| *at >= head)
        .unwrap_or(html.len());
    page.push_str(&html[head..body]);
    page.push_str(&script);
    page.push_str(&html[body..]);
    page
}

fn apply(response: &mut Response, headers: &[(&'static str, String)]) {
    for (name, value) in headers {
        if let Ok(value) = HeaderValue::from_str(value) {
            response
                .headers_mut()
                .insert(HeaderName::from_static(name), value);
        }
    }
}

/// Which files an answer carries, which decides how it is cached.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Kit,
    Plugin,
    DevPlugin,
}

fn answer(body: Vec<u8>, file: &Path, source: Source, csp: String) -> Response {
    let mut response = Response::new(Body::from(body));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(content_type(file)),
    );
    let mut headers = vec![
        ("content-security-policy", csp),
        ("referrer-policy", "no-referrer".to_owned()),
        ("x-content-type-options", "nosniff".to_owned()),
    ];
    // The frame's opaque origin fetches module scripts and fonts in CORS mode, so every file is readable by any origin;
    // the capability in the URL is what gates them.
    headers.push(("access-control-allow-origin", "*".to_owned()));
    match source {
        // The kit follows the app's build, and a dev folder follows its author's saves: neither is cached.
        Source::Kit | Source::DevPlugin => headers.push(("cache-control", "no-store".to_owned())),
        // The capability in the URL changes with each mint, so a file is immutable under it.
        Source::Plugin => headers.push((
            "cache-control",
            "private, max-age=31536000, immutable".to_owned(),
        )),
    }
    apply(&mut response, &headers);
    response
}

async fn read_capped(file: &Path) -> Option<Vec<u8>> {
    let meta = tokio::fs::metadata(file).await.ok()?;
    if meta.len() > MAX_FILE {
        return None;
    }
    tokio::fs::read(file).await.ok()
}

/// `_overlord/<file>`: the kit's file, a single plain name in the build's `plugin-kit/` folder.
async fn kit(deps: &Shared, name: &str) -> Response {
    let Some(dist) = deps.web_dist.as_deref() else {
        return status(StatusCode::NOT_FOUND);
    };
    let Some(file) = Some(name)
        .filter(|name| !name.contains('/'))
        .and_then(|name| contained_file(&dist.join(KIT_DIR), name))
    else {
        return status(StatusCode::NOT_FOUND);
    };
    match read_capped(&file).await {
        Some(bytes) => answer(bytes, &file, Source::Kit, CSP.to_owned()),
        None => status(StatusCode::NOT_FOUND),
    }
}

async fn serve(
    State(deps): State<Shared>,
    UrlPath((cap, rest)): UrlPath<(String, String)>,
) -> Response {
    let grant = {
        let db = deps.db();
        deps.plugins.capabilities.lookup(&cap, deps.now(), &db)
    };
    let Some(grant) = grant else {
        return status(StatusCode::NOT_FOUND);
    };
    if let Some(name) = rest.strip_prefix(&format!("{KIT_PART}/")) {
        return kit(&deps, name).await;
    }
    let Some(file) = contained_file(&grant.web_dir, &rest) else {
        return status(StatusCode::NOT_FOUND);
    };
    let Some(bytes) = read_capped(&file).await else {
        return status(StatusCode::NOT_FOUND);
    };
    let html = content_type(&file).starts_with("text/html");
    let source = if grant.dev {
        Source::DevPlugin
    } else {
        Source::Plugin
    };
    if !html {
        return answer(bytes, &file, source, csp_for(&grant.network_origins));
    }
    match String::from_utf8(bytes) {
        Ok(page) => answer(
            inject_kit(&page, &cap).into_bytes(),
            &file,
            source,
            csp_for(&grant.network_origins),
        ),
        Err(_) => status(StatusCode::BAD_GATEWAY),
    }
}
