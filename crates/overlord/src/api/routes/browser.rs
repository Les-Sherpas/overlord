//! The server's Chrome in the web app (`crate::browser`): `GET /browser` lists its tabs with the session that drives
//! each; `GET /browser/tabs/{id}/live` is a tab's live view, a WebSocket that streams its screencast and, once the user
//! takes the tab over, forwards their mouse and keyboard until they hand it back. Both are the user's web session's
//! alone; the socket opens only from the web app's own origin, as a terminal's does.
//!
//! Server → browser, text frames: `{"type":"frame","data":<base64 JPEG>,"width":n,"height":n}`,
//! `{"type":"state","tab":{…}}` (the tab changed: its title, URL, owner or holder), `{"type":"gone","reason":…}` (the
//! tab closed or the browser went away; the socket then closes). Browser → server: `{"type":"take"}`,
//! `{"type":"release"}`, `mouse`, `wheel`, `key`, `text` and `{"type":"dialog","accept":bool,"promptText":…}` (the
//! answer to the page's JavaScript dialog). Input takes the tab over when the user does not hold it yet; a hover does not.

use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::StatusCode;
use overlord_core::Error;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::Path;
use crate::api::gate::{audited, read};
use crate::api::http::{ApiError, Call, Reply, Shared, Target, ok};
use crate::api::schema;
use crate::browser::gateway::{Browser, Unreachable};
use crate::browser::mux::{Dialog, Input, Tab, ViewerOut};

const USER_ONLY: &str = "only the user's web session sees the server browser";

/// One open tab of the server's Chrome.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct BrowserTab {
    pub id: String,
    pub title: String,
    pub url: String,
    /// The session driving it; none for a tab the user opened.
    pub owner: Option<String>,
    /// The user has taken it over: its session's commands wait.
    pub held: bool,
    /// A JavaScript dialog (alert, confirm, prompt, leave-page) the page waits on; the screencast does not show it.
    pub dialog: Option<BrowserDialog>,
}

/// A JavaScript dialog open on a tab: the page takes no input until it is answered.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BrowserDialog {
    /// `alert`, `confirm`, `prompt` or `beforeunload`.
    pub kind: String,
    pub message: String,
    /// A `prompt`'s default answer.
    pub default_prompt: String,
}

impl From<Tab> for BrowserTab {
    fn from(t: Tab) -> BrowserTab {
        BrowserTab {
            id: t.id,
            title: t.title,
            url: t.url,
            owner: t.owner,
            held: t.held,
            dialog: t.dialog.map(|d: Dialog| BrowserDialog {
                kind: d.kind,
                message: d.message,
                default_prompt: d.default_prompt,
            }),
        }
    }
}

/// The server browser's state.
#[derive(Debug, Serialize, ToSchema)]
pub struct BrowserState {
    /// `browser.socket` is set: there is a server browser.
    pub enabled: bool,
    /// Its host answers.
    pub up: bool,
    pub tabs: Vec<BrowserTab>,
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(browser_get)))
        .routes(audited("browser.watch", Target::Param("id")).on(routes!(browser_live)))
        .routes(audited("browser.close", Target::Param("id")).on(routes!(browser_close)))
}

#[utoipa::path(
    post,
    path = "/browser/tabs/{id}/close",
    tag = "browser",
    params(("id" = String, Path)),
    responses(
        (status = 200, description = "The tab was asked to close; its owner's next call on it fails saying the user closed it", body = BrowserClosed),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "There is no server browser, or no such tab is open", body = schema::Error),
        (status = 409, description = "Not the user's web session", body = schema::Error),
    )
)]
async fn browser_close(call: Call, Path(id): Path<String>) -> Result<Reply, ApiError> {
    call.user_only(USER_ONLY)?;
    let Ok(snapshot) = call.deps.browser.snapshot().await else {
        return Err(ApiError::http(
            StatusCode::NOT_FOUND,
            "there is no server browser",
        ));
    };
    if !snapshot.tabs.iter().any(|t| t.id == id) {
        return Err(ApiError::http(StatusCode::NOT_FOUND, "no such tab is open"));
    }
    call.deps.browser.close(&id).await;
    ok(BrowserClosed { closed: id })
}

/// The tab the user closed.
#[derive(Debug, Serialize, ToSchema)]
pub struct BrowserClosed {
    pub closed: String,
}

#[utoipa::path(
    get,
    path = "/browser",
    tag = "browser",
    responses(
        (status = 200, description = "Whether there is a server browser and its host answers, and its open tabs", body = BrowserState),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 409, description = "Not the user's web session", body = schema::Error)
    )
)]
async fn browser_get(call: Call) -> Result<Reply, ApiError> {
    call.user_only(USER_ONLY)?;
    let state = match call.deps.browser.snapshot().await {
        Ok(s) => BrowserState {
            enabled: true,
            up: s.up,
            tabs: s.tabs.into_iter().map(BrowserTab::from).collect(),
        },
        Err(Unreachable::Off) => BrowserState {
            enabled: false,
            up: false,
            tabs: Vec::new(),
        },
        Err(Unreachable::Down) => BrowserState {
            enabled: true,
            up: false,
            tabs: Vec::new(),
        },
    };
    ok(state)
}

/// What the live view's browser sends; anything else ends the socket.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
enum Inbound {
    Take,
    Release,
    #[serde(rename_all = "camelCase")]
    Mouse {
        event: MouseEvent,
        x: f64,
        y: f64,
        #[serde(default)]
        button: Button,
        #[serde(default)]
        click_count: i64,
        #[serde(default)]
        modifiers: i64,
    },
    #[serde(rename_all = "camelCase")]
    Wheel {
        x: f64,
        y: f64,
        delta_x: f64,
        delta_y: f64,
        #[serde(default)]
        modifiers: i64,
    },
    #[serde(rename_all = "camelCase")]
    Key {
        event: KeyEvent,
        key: String,
        code: String,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        key_code: Option<i64>,
        #[serde(default)]
        modifiers: i64,
    },
    Text {
        text: String,
    },
    Stop,
    #[serde(rename_all = "camelCase")]
    Dialog {
        accept: bool,
        #[serde(default)]
        prompt_text: Option<String>,
    },
}

#[derive(Debug, Deserialize, Serialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
enum MouseEvent {
    #[serde(rename = "mousePressed")]
    Pressed,
    #[serde(rename = "mouseReleased")]
    Released,
    #[serde(rename = "mouseMoved")]
    Moved,
}

#[derive(Debug, Deserialize, Serialize, Clone, Copy, Default)]
#[serde(rename_all = "lowercase")]
enum Button {
    #[default]
    None,
    Left,
    Middle,
    Right,
}

#[derive(Debug, Deserialize, Serialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
enum KeyEvent {
    KeyDown,
    KeyUp,
    RawKeyDown,
    Char,
}

fn cdp_name<T: Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// What the viewer's `inbound` asks of the mux: none for `take` and `release`, which are not input.
fn input_of(inbound: Inbound) -> Option<Input> {
    match inbound {
        Inbound::Take | Inbound::Release => None,
        Inbound::Mouse {
            event,
            x,
            y,
            button,
            click_count,
            modifiers,
        } => Some(Input::Mouse {
            event: cdp_name(&event),
            x,
            y,
            button: cdp_name(&button),
            click_count,
            modifiers,
        }),
        Inbound::Wheel {
            x,
            y,
            delta_x,
            delta_y,
            modifiers,
        } => Some(Input::Wheel {
            x,
            y,
            delta_x,
            delta_y,
            modifiers,
        }),
        Inbound::Key {
            event,
            key,
            code,
            text,
            key_code,
            modifiers,
        } => Some(Input::Key {
            event: cdp_name(&event),
            key,
            code,
            text,
            key_code,
            modifiers,
        }),
        Inbound::Text { text } => Some(Input::Text(text)),
        Inbound::Stop => Some(Input::Stop),
        Inbound::Dialog {
            accept,
            prompt_text,
        } => Some(Input::Dialog {
            accept,
            prompt_text,
        }),
    }
}

async fn send_json(ws: &mut WebSocket, value: serde_json::Value) -> bool {
    ws.send(Message::Text(value.to_string().into()))
        .await
        .is_ok()
}

async fn send_state(ws: &mut WebSocket, browser: &Browser, tab: &str) -> Option<bool> {
    let snapshot = browser.snapshot().await.ok()?;
    let found = snapshot.tabs.into_iter().find(|t| t.id == tab)?;
    Some(
        send_json(
            ws,
            serde_json::json!({ "type": "state", "tab": BrowserTab::from(found) }),
        )
        .await,
    )
}

/// One live view until the tab closes, the browser goes or the user's page closes the socket.
async fn live(browser: &Browser, tab: &str, mut ws: WebSocket) {
    let Ok(Some(viewing)) = browser.watch(tab).await else {
        let _ = send_json(
            &mut ws,
            serde_json::json!({ "type": "gone", "reason": "no such tab is open" }),
        )
        .await;
        return;
    };
    let id = viewing.id;
    let mut out = viewing.out;
    let mut changes = browser.changes();
    if send_state(&mut ws, browser, tab).await != Some(true) {
        browser.unwatch(id).await;
        return;
    }
    loop {
        tokio::select! {
            incoming = ws.recv() => {
                let Some(Ok(Message::Text(text))) = incoming else {
                    if matches!(incoming, Some(Ok(Message::Ping(_) | Message::Pong(_)))) {
                        continue;
                    }
                    break;
                };
                match serde_json::from_str::<Inbound>(&text) {
                    Ok(Inbound::Take) => browser.take(id).await,
                    Ok(Inbound::Release) => browser.release(id).await,
                    Ok(other) => {
                        if let Some(input) = input_of(other) {
                            browser.input(id, input).await;
                        }
                    }
                    Err(_) => break,
                }
            }
            sent = out.recv() => match sent {
                Some(ViewerOut::Frame { data, width, height, ack }) => {
                    let frame = serde_json::json!({ "type": "frame", "data": data, "width": width, "height": height });
                    if !send_json(&mut ws, frame).await {
                        break;
                    }
                    browser.ack(id, ack).await;
                }
                Some(ViewerOut::Gone(reason)) => {
                    let _ = send_json(&mut ws, serde_json::json!({ "type": "gone", "reason": reason })).await;
                    break;
                }
                None => {
                    let _ = send_json(&mut ws, serde_json::json!({ "type": "gone", "reason": "the browser went away" })).await;
                    break;
                }
            },
            _ = changes.changed() => {
                if send_state(&mut ws, browser, tab).await == Some(false) {
                    break;
                }
            }
        }
    }
    browser.unwatch(id).await;
    drop(ws);
}

#[utoipa::path(
    get,
    path = "/browser/tabs/{id}/live",
    tag = "browser",
    params(("id" = String, Path)),
    responses(
        (status = 101, description = "The tab's live view: text frames {\"type\":\"frame\",\"data\":<base64 JPEG>,\"width\":n,\"height\":n}, {\"type\":\"state\",\"tab\":{…}} and {\"type\":\"gone\",\"reason\":…}; the user sends {\"type\":\"take\"}, {\"type\":\"release\"} and, while holding the tab, mouse, wheel, key and text events"),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "An Origin the web app is not served from", body = schema::Error),
        (status = 404, description = "There is no server browser", body = schema::Error),
        (status = 409, description = "Not the user's web session", body = schema::Error),
        (status = 426, description = "Not a WebSocket upgrade", body = schema::Error)
    )
)]
async fn browser_live(
    call: Call,
    Path(id): Path<String>,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Result<Reply, ApiError> {
    call.user_only(USER_ONLY)?;
    let listed = call
        .header("origin")
        .is_some_and(|origin| call.deps.origins().iter().any(|o| o == origin));
    if !listed {
        return Err(ApiError::http(
            StatusCode::FORBIDDEN,
            "a live view opens only from the web app's own origin",
        ));
    }
    if !call.deps.browser.enabled() {
        return Err(Error::NotFound(
            "there is no server browser: browser.socket is not set".to_owned(),
        )
        .into());
    }
    let upgrade =
        upgrade.map_err(|e| ApiError::http(StatusCode::UPGRADE_REQUIRED, e.body_text()))?;
    let deps = std::sync::Arc::clone(&call.deps);
    let response = upgrade
        .max_message_size(1024 * 1024)
        .on_upgrade(move |socket| async move { live(&deps.browser, &id, socket).await });
    Ok(Reply::raw(response))
}
