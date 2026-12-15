//! The one place that knows lavish-axi's server: its start (arguments and environment), its `/health`, the calls that
//! open a session, hand an artifact load to a viewer and end a session, the paths its content is served under, the tag it
//! injects into a page and the messages its SDK speaks. Everything here was read from, and is pinned by the recorded
//! answers of, lavish-axi 0.1.100 (`tests/fixtures/lavish/<version>/`, `scripts/lavish-record.sh`); a pin bump that
//! changes any of it fails a test in this file first.

use std::path::Path;
use std::time::Duration;

use overlord_core::Error;
use overlord_core::http::{HttpClient, HttpFailure, JSON_HEADERS};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Value, json};

/// What `/health` names itself.
pub const APP: &str = "lavish-axi";
/// The one address lavish is started on and asked at.
pub const LOOPBACK: &str = "127.0.0.1";
/// The `content-security-policy` lavish sends with an artifact's page and assets: every capability but the page's own
/// origin. A document under it, framed without `allow-same-origin`, has an opaque origin.
pub const ARTIFACT_CSP: &str =
    "sandbox allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox allow-downloads";
/// The tag lavish injects into every artifact page, before its closing `</body>`.
pub const SDK_TAG: &str = "<script src=\"/sdk.js?";
/// The `lavish:` messages the viewer sends to or hears from the frame (`packages/core/src/artifacts/lavishProtocol.ts`);
/// the recorded `sdk.js` must still mention each.
pub const SDK_MESSAGES_USED: [&str; 6] = [
    "lavish:queuePrompt",
    "lavish:sendQueuedPrompts",
    "lavish:documentMeta",
    "lavish:setAnnotationMode",
    "lavish:restoreScroll",
    "lavish:revealElement",
];

const CALL_TIMEOUT: Duration = Duration::from_secs(10);
/// How long `GET /health` may take: a loopback server that answers nothing within it is not ready.
const HEALTH_TIMEOUT: Duration = Duration::from_secs(1);

/// The arguments after `node`: lavish's cli, then `server --port <port>`.
pub fn server_args(cli: &Path, port: u16) -> Vec<String> {
    vec![
        cli.to_string_lossy().into_owned(),
        "server".to_owned(),
        "--port".to_owned(),
        port.to_string(),
    ]
}

/// The environment of every lavish process Overlord runs: lavish's own state apart from the user's `~/.lavish-axi`, no
/// browser, no telemetry (lavish reports usage to a third party unless `LAVISH_AXI_TELEMETRY` is `0`), and `HOME` and
/// `PATH` (whose first entry is the folder of the node that runs it).
pub fn child_env(state: &Path, home: &str, path: &str) -> Vec<(String, String)> {
    vec![
        (
            "LAVISH_AXI_STATE_DIR".to_owned(),
            state.to_string_lossy().into_owned(),
        ),
        ("LAVISH_AXI_NO_OPEN".to_owned(), "1".to_owned()),
        ("LAVISH_AXI_TELEMETRY".to_owned(), "0".to_owned()),
        ("HOME".to_owned(), home.to_owned()),
        ("PATH".to_owned(), path.to_owned()),
    ]
}

/// [`child_env`] plus the explicit loopback host, which turns off lavish's automatic Tailscale binding.
pub fn server_env(state: &Path, home: &str, path: &str) -> Vec<(String, String)> {
    let mut env = child_env(state, home, path);
    env.push(("LAVISH_AXI_HOST".to_owned(), LOOPBACK.to_owned()));
    env
}

/// The origin lavish compares a handoff's `Origin` header with.
pub fn origin_of(port: u16) -> String {
    format!("http://{LOOPBACK}:{port}")
}

/// What `/health` says of a server that is ready.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Health {
    pub version: String,
    pub state_dir: String,
}

/// A text field of a lavish answer.
fn text<'a>(said: &'a Value, name: &str) -> Option<&'a str> {
    said.get(name).and_then(Value::as_str)
}

/// `/health`'s answer as JSON, when it says ok from lavish-axi.
fn health_said(body: &str) -> Result<Value, String> {
    let said: Value =
        serde_json::from_str(body).map_err(|e| format!("/health is not JSON: {e}"))?;
    if said.get("ok") != Some(&Value::Bool(true)) || text(&said, "app") != Some(APP) {
        return Err(format!("/health does not say ok from {APP}: {body}"));
    }
    Ok(said)
}

/// A lavish-axi of any version, whatever it listens on: what a server left on a state dir is told apart by.
pub fn parse_health_of_any_version(body: &str) -> Result<Health, String> {
    let said = health_said(body)?;
    Ok(Health {
        version: text(&said, "version").unwrap_or_default().to_owned(),
        state_dir: text(&said, "state_dir").unwrap_or_default().to_owned(),
    })
}

/// A ready lavish at `pin` listening on loopback alone; else what is wrong.
pub fn parse_health(body: &str, pin: &str) -> Result<Health, String> {
    let said = health_said(body)?;
    let version = text(&said, "version").unwrap_or_default();
    if version != pin {
        return Err(format!(
            "lavish-axi {version} answered, pins.lock says {pin}"
        ));
    }
    let hosts: Vec<&str> = said
        .get("hosts")
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |hosts| {
            hosts.iter().filter_map(Value::as_str).collect()
        });
    if hosts.is_empty() || hosts.iter().any(|host| *host != LOOPBACK) {
        return Err(format!(
            "lavish listens on {hosts:?}, not on {LOOPBACK} alone"
        ));
    }
    Ok(Health {
        version: version.to_owned(),
        state_dir: text(&said, "state_dir").unwrap_or_default().to_owned(),
    })
}

/// The key lavish gave the file: `POST /api/sessions {file, reopen: true}`'s answer.
pub fn parse_opened(status: u16, body: &str) -> Result<String, Error> {
    let said: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    match (status, text(&said, "status"), text(&said, "key")) {
        (200, Some("opened"), Some(key)) => Ok(key.to_owned()),
        (400, _, _) => Err(Error::refused(
            text(&said, "error")
                .unwrap_or("lavish refused the file")
                .to_owned(),
        )),
        _ => Err(Error::Unavailable(format!(
            "lavish did not open the file ({status}): {body}"
        ))),
    }
}

/// `POST /api/<key>/chrome-loads/begin`'s answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handoff {
    pub chrome_load_token: String,
    /// The sequence of the load that is current now: the next one asks for one more.
    pub artifact_load_sequence: u64,
}

pub fn parse_handoff(body: &str) -> Result<Handoff, Error> {
    let said: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    match text(&said, "chrome_load_token") {
        Some(token) => Ok(Handoff {
            chrome_load_token: token.to_owned(),
            artifact_load_sequence: said
                .get("artifact_load_sequence")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        }),
        None => Err(Error::Unavailable(format!(
            "lavish's handoff has no token: {body}"
        ))),
    }
}

/// `POST /api/<key>/artifact-loads/begin`'s answer: what the page and the SDK are fetched with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Load {
    pub artifact_load_token: String,
    pub artifact_revision: u64,
}

pub fn parse_load(status: u16, body: &str) -> Result<Load, Error> {
    let said: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    match (
        status,
        text(&said, "artifact_load_token"),
        said.get("artifact_revision").and_then(Value::as_u64),
    ) {
        (200, Some(token), Some(revision)) => Ok(Load {
            artifact_load_token: token.to_owned(),
            artifact_revision: revision,
        }),
        _ => Err(Error::Unavailable(format!(
            "lavish refused the artifact load ({status}): {}",
            text(&said, "status").unwrap_or(body)
        ))),
    }
}

/// What a call answers when nothing listens on lavish's port any more: the server exited and its exit is not seen yet.
pub const GONE: &str = "lavish is not listening";

/// The call failed because lavish was gone ([`GONE`]): the caller may start it again (`Lavish::lost`, `ensure`) and retry
/// once.
pub fn gone(e: &Error) -> bool {
    matches!(e, Error::Unavailable(message) if message.starts_with(GONE))
}

/// What a transport failure's text says of a refused connection: nothing listens on the port.
const CONNECT_FAILED: &str = "client error (Connect)";

async fn send(
    http: &HttpClient,
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&Value>,
) -> Result<(u16, String), Error> {
    let reply = http
        .raw(
            method,
            url,
            headers,
            body.map(Value::to_string),
            Some(CALL_TIMEOUT),
        )
        .await
        .map_err(|e| match &e {
            HttpFailure::Transport(text) if text.contains(CONNECT_FAILED) => {
                Error::Unavailable(format!("{GONE}: {e}"))
            }
            _ => Error::Unavailable(format!("lavish did not answer: {e}")),
        })?;
    Ok((reply.status, reply.body))
}

/// `GET /health` of the server on `port`.
pub async fn health(http: &HttpClient, port: u16, pin: &str) -> Result<Health, String> {
    parse_health(&health_body(http, port).await?, pin)
}

/// `/health` of a lavish-axi at any version: the server a dead overlordd left, which may be of an older pin.
pub async fn health_of_any_version(http: &HttpClient, port: u16) -> Result<Health, String> {
    parse_health_of_any_version(&health_body(http, port).await?)
}

async fn health_body(http: &HttpClient, port: u16) -> Result<String, String> {
    let url = format!("{}/health", origin_of(port));
    let reply = http
        .raw("GET", &url, &[], None, Some(HEALTH_TIMEOUT))
        .await
        .map_err(|e| e.to_string())?;
    if !(200..300).contains(&reply.status) {
        return Err(format!("/health answered {}", reply.status));
    }
    Ok(reply.body)
}

/// Open (or resume) a session on `file`, `reopen` set so an artifact its viewer ended once still opens: lavish's key for it.
pub async fn open(http: &HttpClient, port: u16, file: &Path) -> Result<String, Error> {
    let (status, body) = send(
        http,
        "POST",
        &format!("{}/api/sessions", origin_of(port)),
        &JSON_HEADERS,
        Some(&json!({ "file": file, "reopen": true })),
    )
    .await?;
    parse_opened(status, &body)
}

/// The load a viewer fetches the page with: lavish requires the handoff's `Origin` to be its own, and the load sequence
/// to be at least the last one's (one more than the handoff says is current), with a request id of its own.
pub async fn handshake(http: &HttpClient, port: u16, key: &str) -> Result<Load, Error> {
    let origin = origin_of(port);
    let (_, body) = send(
        http,
        "POST",
        &format!("{origin}/api/{key}/chrome-loads/begin"),
        &[("origin", origin.as_str())],
        None,
    )
    .await?;
    let handoff = parse_handoff(&body)?;
    let request_id = crate::digest::hex(&crate::digest::random_bytes(8)?);
    let (status, body) = send(
        http,
        "POST",
        &format!("{origin}/api/{key}/artifact-loads/begin"),
        &JSON_HEADERS,
        Some(&json!({
            "request_id": request_id,
            "request_sequence": handoff.artifact_load_sequence + 1,
            "chrome_load_token": handoff.chrome_load_token,
        })),
    )
    .await?;
    parse_load(status, &body)
}

/// End the session on `file`, as its author does (it reopens with a plain publish).
pub async fn end(http: &HttpClient, port: u16, file: &Path) -> Result<(), Error> {
    let (status, body) = send(
        http,
        "POST",
        &format!("{}/api/end", origin_of(port)),
        &JSON_HEADERS,
        Some(&json!({ "file": file })),
    )
    .await?;
    if status == 200 {
        Ok(())
    } else {
        Err(Error::Unavailable(format!(
            "lavish did not end the session ({status}): {body}"
        )))
    }
}

/// Ask the server to stop (`reason: "stop"`); an answer is all that is waited for.
pub async fn shutdown(http: &HttpClient, port: u16) {
    let _ = send(
        http,
        "POST",
        &format!("{}/shutdown", origin_of(port)),
        &JSON_HEADERS,
        Some(&json!({ "reason": "stop" })),
    )
    .await;
}

/// What a request path under a capability may name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route<'a> {
    /// `artifact/<key>/index.html`
    Page,
    /// `artifact/<key>/<asset path>`
    Asset(&'a str),
    /// `sdk.js`
    Sdk,
    /// `_overlord/<file>`: the Overlord kit, served from the web build.
    Kit(&'a str),
}

/// The route `rest` (the path after `/lavish/v/<cap>/`) names for a capability on `key`; none for anything else.
pub fn route_of<'a>(rest: &'a str, key: &str) -> Option<Route<'a>> {
    // A URL parser reads `\` as `/` in an http path and drops dot segments after it, so `..\..\api` would climb out
    // of the artifact's folder once forwarded; a control character has no place in a path either, nor an empty part
    // (`a//b`), which proxies and servers read differently.
    if rest.chars().any(|c| c == '\\' || c.is_control()) || rest.split('/').any(str::is_empty) {
        return None;
    }
    if rest == "sdk.js" {
        return Some(Route::Sdk);
    }
    if let Some(file) = rest.strip_prefix("_overlord/") {
        let plain = !file.is_empty() && !file.contains('/') && !file.starts_with('.');
        return plain.then_some(Route::Kit(file));
    }
    let tail = rest
        .strip_prefix("artifact/")?
        .strip_prefix(key)?
        .strip_prefix('/')?;
    if tail == "index.html" {
        return Some(Route::Page);
    }
    let climbs = tail.split('/').any(|part| part == ".." || part == ".");
    (!tail.is_empty() && !climbs).then_some(Route::Asset(tail))
}

/// The `key` of an `sdk.js` request's query.
pub fn query_key(query: Option<&str>) -> Option<String> {
    url::form_urlencoded::parse(query?.as_bytes())
        .find(|(name, _)| name == "key")
        .map(|(_, value)| value.into_owned())
}

/// What a forwarded path segment or query value is encoded with: everything but ALPHA, DIGIT and `-._~`.
pub const STRICT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// The query parameters lavish reads of a page, an asset or its SDK; nothing else of the browser's query goes through.
const FORWARDED_PARAMS: [&str; 3] = ["key", "artifact_load_token", "artifact_revision"];

/// The query forwarded to lavish: only [`FORWARDED_PARAMS`], each encoded afresh, in the browser's order. A parameter
/// given twice is ambiguous (two parsers may pick different ones): none.
pub fn forwarded_query(query: Option<&str>) -> Option<String> {
    let mut kept: Vec<(&str, String)> = Vec::new();
    for (name, value) in url::form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
        let Some(known) = FORWARDED_PARAMS.iter().find(|known| **known == name) else {
            continue;
        };
        if kept.iter().any(|(held, _)| held == known) {
            return None;
        }
        kept.push((known, utf8_percent_encode(&value, STRICT).to_string()));
    }
    Some(
        kept.iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join("&"),
    )
}

/// The `src` a viewer's iframe loads: the page under its capability, with the load lavish checks and the scheme the
/// Overlord bridge themes the page by.
pub fn artifact_src(cap: &str, key: &str, load: &Load, scheme: &str) -> String {
    format!(
        "/lavish/v/{cap}/artifact/{key}/index.html?artifact_load_token={}&artifact_revision={}&overlord_scheme={scheme}",
        utf8_percent_encode(&load.artifact_load_token, STRICT),
        load.artifact_revision
    )
}

/// The page with lavish's SDK tag (the last one: lavish injects it before `</body>`, after anything the page says) moved under the capability's path, then the Overlord theme and bridge after it. A
/// page without the tag means lavish changed its injection: refused, naming what was looked for.
pub fn rewrite_index(html: &str, cap: &str) -> Result<String, String> {
    let at = html.rfind(SDK_TAG).ok_or_else(|| {
        format!("adapter check failed: index.html carries no `{SDK_TAG}` tag (lavish no longer injects its SDK as pinned)")
    })?;
    let (head, rest) = html.split_at(at);
    let close = rest
        .find("</script>")
        .ok_or_else(|| "adapter check failed: lavish's SDK tag is not closed".to_owned())?
        + "</script>".len();
    let (tag, tail) = rest.split_at(close);
    let moved = tag.replacen(
        SDK_TAG,
        &format!("<script src=\"/lavish/v/{cap}/sdk.js?"),
        1,
    );
    Ok(format!(
        "{head}{moved}<link rel=\"stylesheet\" href=\"/lavish/v/{cap}/_overlord/theme.css\"><script src=\"/lavish/v/{cap}/_overlord/bridge.js\"></script>{tail}"
    ))
}

/// The headers overlordd sets on every proxied answer: lavish's own CSP (or the pinned one, when lavish sent none) plus
/// `frame-ancestors 'self'`, no referrer (so an artifact's CDN request never carries the capability), no cache and no
/// sniffing; the Overlord kit's files also open to the opaque origin's CORS-mode font loads.
pub fn security_headers(lavish_csp: Option<&str>, kit: bool) -> Vec<(&'static str, String)> {
    let mut headers = vec![
        (
            "content-security-policy",
            format!(
                "{}; frame-ancestors 'self'",
                lavish_csp.unwrap_or(ARTIFACT_CSP)
            ),
        ),
        ("referrer-policy", "no-referrer".to_owned()),
        ("cache-control", "no-store".to_owned()),
        ("x-content-type-options", "nosniff".to_owned()),
    ];
    if kit {
        headers.push(("access-control-allow-origin", "*".to_owned()));
    }
    headers
}

/// The page's first `<title>`: entities decoded, whitespace squeezed; none when it is absent or blank.
pub fn html_title(html: &str) -> Option<String> {
    // ASCII lowercasing keeps every byte offset, so the match positions index `html` itself.
    let lower = html.to_ascii_lowercase();
    let open = lower.find("<title")?;
    let start = open + lower.get(open..)?.find('>')? + 1;
    let end = start + lower.get(start..)?.find("</title>")?;
    let raw = html.get(start..end)?;
    let decoded = raw
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    let squeezed = decoded.split_whitespace().collect::<Vec<_>>().join(" ");
    (!squeezed.is_empty()).then_some(squeezed)
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use std::path::Path;

    use super::*;

    macro_rules! fixture {
        ($file:literal) => {
            include_str!(concat!("../../tests/fixtures/lavish/0.1.100/", $file))
        };
    }

    fn pin() -> String {
        crate::tool_pins::get(crate::tool_pins::Kind::Npm, "lavish-axi")
            .unwrap()
            .version
            .clone()
    }

    #[test]
    fn the_fixtures_are_the_pins_version() {
        assert_eq!(
            pin(),
            "0.1.100",
            "re-record with scripts/lavish-record.sh and move the fixtures to the new version's folder"
        );
    }

    #[test]
    fn the_recorded_health_is_ready_and_a_wrong_version_or_host_is_refused() {
        let health = parse_health(fixture!("health.json"), "0.1.100").unwrap();
        assert_eq!(health.version, "0.1.100");
        let wrong = parse_health(fixture!("health.json"), "0.1.101").unwrap_err();
        assert!(
            wrong.contains("0.1.100") && wrong.contains("0.1.101"),
            "{wrong}"
        );
        let beyond = fixture!("health.json").replace(
            "\"hosts\": [\n    \"127.0.0.1\"\n  ]",
            "\"hosts\": [\n    \"127.0.0.1\",\n    \"100.64.0.1\"\n  ]",
        );
        assert!(
            parse_health(&beyond, "0.1.100")
                .unwrap_err()
                .contains("127.0.0.1 alone")
        );
        assert!(parse_health("{\"ok\":false,\"app\":\"lavish-axi\"}", "0.1.100").is_err());
        assert!(parse_health("{\"ok\":true,\"app\":\"other\"}", "0.1.100").is_err());
        assert!(parse_health("nope", "0.1.100").is_err());
    }

    #[test]
    fn the_recorded_session_and_handshakes_parse() {
        assert_eq!(
            parse_opened(200, fixture!("sessions.json")).unwrap(),
            "<key>"
        );
        let user_ended = r#"{"key":"k","status":"user-ended"}"#;
        assert!(parse_opened(200, user_ended).is_err());
        let refused = parse_opened(400, r#"{"status":"error","code":"VALIDATION_ERROR","error":"Lavish Editor expects an HTML file"}"#).unwrap_err();
        assert_eq!(refused.to_string(), "Lavish Editor expects an HTML file");
        let handoff = parse_handoff(fixture!("chrome-loads-begin.json")).unwrap();
        assert_eq!(
            (
                handoff.chrome_load_token.as_str(),
                handoff.artifact_load_sequence
            ),
            ("<token>", 0)
        );
        let load = parse_load(200, fixture!("artifact-loads-begin.json")).unwrap();
        assert_eq!(
            (load.artifact_load_token.as_str(), load.artifact_revision),
            ("<token>", 1)
        );
        let stale = parse_load(409, r#"{"status":"out-of-order"}"#).unwrap_err();
        assert!(stale.to_string().contains("out-of-order"), "{stale}");
    }

    #[test]
    fn the_server_starts_with_exactly_the_four_variables_and_home_and_path() {
        let env = server_env(Path::new("/s/lavish"), "/h", "/n:/r/bin");
        let names: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            names,
            [
                "LAVISH_AXI_STATE_DIR",
                "LAVISH_AXI_NO_OPEN",
                "LAVISH_AXI_TELEMETRY",
                "HOME",
                "PATH",
                "LAVISH_AXI_HOST"
            ]
        );
        let value = |name: &str| env.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
        assert_eq!(value("LAVISH_AXI_HOST"), Some("127.0.0.1"));
        assert_eq!(value("LAVISH_AXI_STATE_DIR"), Some("/s/lavish"));
        assert_eq!(value("LAVISH_AXI_NO_OPEN"), Some("1"));
        assert_eq!(value("LAVISH_AXI_TELEMETRY"), Some("0"));
        assert_eq!(child_env(Path::new("/s/lavish"), "/h", "/p").len(), 5);
        assert_eq!(
            server_args(Path::new("/c/cli.mjs"), 4410),
            ["/c/cli.mjs", "server", "--port", "4410"]
        );
        assert_eq!(origin_of(4410), "http://127.0.0.1:4410");
    }

    #[test]
    fn the_recorded_page_is_rewritten_once_and_a_page_without_lavishs_tag_is_refused() {
        let page = fixture!("artifact-page.html");
        let rewritten = rewrite_index(page, "CAP").unwrap();
        assert!(rewritten.contains(
            "<script src=\"/lavish/v/CAP/sdk.js?key=<key>&artifact_revision=1&artifact_load_token=<token>\"></script><link rel=\"stylesheet\" href=\"/lavish/v/CAP/_overlord/theme.css\"><script src=\"/lavish/v/CAP/_overlord/bridge.js\"></script></body>"
        ), "{rewritten}");
        assert_eq!(rewritten.matches("sdk.js").count(), 1);
        assert!(!rewritten.contains("src=\"/sdk.js"));
        // The author's own markup is untouched.
        assert!(rewritten.starts_with("<!doctype html>\n<html data-theme=\"overlord\">"));
        assert!(rewritten.contains("<img src=\"pic.svg\">"));
        let refused = rewrite_index("<html><body>x</body></html>", "CAP").unwrap_err();
        assert!(refused.contains(SDK_TAG), "{refused}");
        assert!(rewrite_index("<script src=\"/sdk.js?key=1\"", "CAP").is_err());
    }

    #[test]
    fn the_sdk_tag_moved_is_the_injected_one_not_one_the_author_wrote_earlier() {
        let html = format!(
            "<p>{SDK_TAG}key=author\"></script></p><body></body>{SDK_TAG}key=k1\"></script>"
        );
        let rewritten = rewrite_index(&html, "CAP").unwrap();
        assert!(rewritten.starts_with(&format!("<p>{SDK_TAG}key=author\"></script></p>")));
        assert!(rewritten.contains("<script src=\"/lavish/v/CAP/sdk.js?key=k1\">"));
        assert_eq!(rewritten.matches("/lavish/v/CAP/sdk.js").count(), 1);
    }

    #[test]
    fn only_the_three_params_lavish_reads_are_forwarded_and_re_encoded() {
        assert_eq!(
            forwarded_query(Some(
                "overlord_scheme=dark&artifact_load_token=t%20o%2Fk&x=1&artifact_revision=7&key=k%261"
            ))
            .as_deref(),
            Some("artifact_load_token=t%20o%2Fk&artifact_revision=7&key=k%261")
        );
        assert_eq!(forwarded_query(Some("a=b")).as_deref(), Some(""));
        assert_eq!(forwarded_query(None).as_deref(), Some(""));
        assert_eq!(forwarded_query(Some("key=k1&key=k2")), None);
        assert_eq!(
            forwarded_query(Some("artifact_revision=1&artifact_revision=2")),
            None
        );
    }

    #[test]
    fn the_sdk_still_speaks_every_message_the_viewer_relies_on() {
        let recorded: Vec<String> =
            serde_json::from_str(fixture!("sdk-message-types.json")).unwrap();
        for used in SDK_MESSAGES_USED {
            assert!(
                recorded.iter().any(|m| m == used),
                "lavish's sdk.js no longer mentions {used}"
            );
        }
    }

    #[test]
    fn the_proxy_serves_only_the_capabilitys_key_and_never_a_path_that_climbs() {
        assert_eq!(route_of("artifact/k1/index.html", "k1"), Some(Route::Page));
        assert_eq!(
            route_of("artifact/k1/img/pic.svg", "k1"),
            Some(Route::Asset("img/pic.svg"))
        );
        assert_eq!(route_of("artifact/k2/index.html", "k1"), None);
        assert_eq!(route_of("artifact/k1/", "k1"), None);
        assert_eq!(route_of("artifact/k1/a//b.svg", "k1"), None);
        assert_eq!(route_of("artifact/k1//a.svg", "k1"), None);
        assert_eq!(route_of("artifact/k1/a/", "k1"), None);
        assert_eq!(route_of("artifact/k1/../k2/index.html", "k1"), None);
        assert_eq!(route_of("artifact/k1/a/../../x", "k1"), None);
        assert_eq!(route_of("artifact/k1/..\\..\\api/sessions", "k1"), None);
        assert_eq!(route_of("artifact/k1/a\\b.svg", "k1"), None);
        assert_eq!(route_of("artifact/k1/a\0b.svg", "k1"), None);
        assert_eq!(route_of("_overlord/..\\x", "k1"), None);
        assert_eq!(route_of("sdk.js", "k1"), Some(Route::Sdk));
        assert_eq!(
            route_of("_overlord/theme.css", "k1"),
            Some(Route::Kit("theme.css"))
        );
        assert_eq!(route_of("_overlord/fonts/a.woff2", "k1"), None);
        assert_eq!(route_of("_overlord/..", "k1"), None);
        assert_eq!(route_of("whiteboard-frame", "k1"), None);
        assert_eq!(route_of("api/sessions", "k1"), None);
        assert_eq!(
            query_key(Some("key=k1&artifact_revision=2")).as_deref(),
            Some("k1")
        );
        assert_eq!(query_key(Some("artifact_revision=2")), None);
        assert_eq!(query_key(None), None);
    }

    #[test]
    fn the_frame_src_carries_the_load_and_the_scheme() {
        let load = Load {
            artifact_load_token: "t o/k".to_owned(),
            artifact_revision: 7,
        };
        assert_eq!(
            artifact_src("CAP", "k1", &load, "dark"),
            "/lavish/v/CAP/artifact/k1/index.html?artifact_load_token=t%20o%2Fk&artifact_revision=7&overlord_scheme=dark"
        );
    }

    #[test]
    fn the_headers_keep_lavishs_sandbox_and_add_ours() {
        let headers = security_headers(Some(fixture!("artifact-page.csp").trim()), false);
        let get = |name: &str| {
            headers
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(
            get("content-security-policy"),
            Some(
                "sandbox allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox allow-downloads; frame-ancestors 'self'"
            )
        );
        assert_eq!(get("referrer-policy"), Some("no-referrer"));
        assert_eq!(get("cache-control"), Some("no-store"));
        assert_eq!(get("x-content-type-options"), Some("nosniff"));
        assert_eq!(get("access-control-allow-origin"), None);
        // sdk.js carries no CSP of lavish's: the sandbox is ours.
        let sdk = security_headers(None, false);
        assert!(sdk.iter().any(|(k, v)| *k == "content-security-policy"
            && v == &format!("{ARTIFACT_CSP}; frame-ancestors 'self'")));
        let kit = security_headers(None, true);
        assert!(
            kit.iter()
                .any(|(k, v)| *k == "access-control-allow-origin" && v == "*")
        );
    }

    #[test]
    fn a_title_is_the_pages_first_one_decoded_and_squeezed() {
        assert_eq!(
            html_title(fixture!("artifact-page.html")).as_deref(),
            Some("Billing options")
        );
        assert_eq!(
            html_title("<HEAD><TITLE>\n  A &amp; B &lt;c&gt;\n  d </TITLE></HEAD>").as_deref(),
            Some("A & B <c> d")
        );
        assert_eq!(html_title("<p>none</p>"), None);
        assert_eq!(html_title("<title>   </title>"), None);
    }

    #[tokio::test]
    async fn a_call_to_a_port_nothing_listens_on_is_gone_and_other_failures_are_not() {
        let origin = overlord_testkit::fake_origin();
        let port: u16 = origin.rsplit(':').next().unwrap().parse().unwrap();
        let env = overlord_core::Env::for_tests();
        let unrouted = open(
            &HttpClient::loopback(&env),
            port,
            Path::new("/x/index.html"),
        )
        .await
        .unwrap_err();
        assert!(!gone(&unrouted), "{}", unrouted.message());
        let env = env.with_http_route(&origin, overlord_core::http::HttpRoute::Refused);
        let err = open(
            &HttpClient::loopback(&env),
            port,
            Path::new("/x/index.html"),
        )
        .await
        .unwrap_err();
        assert!(gone(&err), "{}", err.message());
        assert!(!gone(&Error::Unavailable(
            "lavish did not answer: timed out".to_owned()
        )));
        assert!(!gone(&Error::refused("lavish is not listening")));
    }
}
