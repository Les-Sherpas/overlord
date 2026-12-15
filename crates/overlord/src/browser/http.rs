//! The loopback endpoint sessions' omp attaches to: `http://127.0.0.1:<port>/s/<session>/<proof>` is a Chrome `DevTools`
//! discovery endpoint (`/json/version`, `/json`) and the browser's WebSocket (`/ws`), confined by [`super::mux`] to the
//! session's own tabs. A path whose proof does not hold, whose session is gone or retired, or whose role may not use the
//! browser is a plain 404: nothing says which part failed. Not part of `/api`; bound to loopback only.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use axum::routing::get;
use overlord_core::state::StateDir;
use overlord_core::{Env, Error};
use overlord_db::Db;
use serde_json::{Value, json};
use tokio::net::TcpListener;

use super::gateway::Browser;
use super::{allowed, proof_holds};
use crate::api::token::ensure_browser_key;
use crate::session_access::access_profile;
use crate::store::sessions::find_session;

/// How often an open connection is checked against the session's and its role's standing.
const RECHECK_EVERY: Duration = Duration::from_secs(30);

#[derive(Clone)]
struct Gateway {
    browser: Arc<Browser>,
    db: Arc<Mutex<Db>>,
    key: Arc<str>,
    port: u16,
}

impl Gateway {
    /// The session `session`, when `proof` is its own and it is live and allowed the browser.
    fn authorize(&self, session: &str, proof: &str) -> bool {
        let db = self.db.lock().unwrap_or_else(PoisonError::into_inner);
        let Ok(Some(found)) = find_session(&db, session, None) else {
            return false;
        };
        found.retired_ts.is_none()
            && proof_holds(&self.key, &found.workspace, session, proof)
            && allowed(
                &db,
                &found.workspace,
                access_profile(found.main, found.profile),
            )
            .unwrap_or(false)
    }

    fn ws_url(&self, session: &str, proof: &str) -> String {
        format!("ws://127.0.0.1:{}/s/{session}/{proof}/ws", self.port)
    }
}

/// The endpoint's routes over `browser`, the sessions in `db`, the proofs' `key`, on `port`.
pub fn router_for(browser: Arc<Browser>, db: Arc<Mutex<Db>>, key: Arc<str>, port: u16) -> Router {
    router(Gateway {
        browser,
        db,
        key,
        port,
    })
}

fn router(gateway: Gateway) -> Router {
    Router::new()
        .route("/s/{session}/{proof}/json/version", get(version))
        .route("/s/{session}/{proof}/json", get(list))
        .route("/s/{session}/{proof}/json/list", get(list))
        .route("/s/{session}/{proof}/ws", get(socket))
        .with_state(gateway)
}

async fn version(
    State(g): State<Gateway>,
    Path((session, proof)): Path<(String, String)>,
) -> Response {
    if !g.authorize(&session, &proof) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let snapshot = match g.browser.snapshot().await {
        Ok(s) if s.up => s,
        _ => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let held = snapshot.version.unwrap_or(Value::Null);
    let field = |key: &str| held.get(key).cloned().unwrap_or(Value::Null);
    Json(json!({
        "Browser": field("product"),
        "Protocol-Version": field("protocolVersion"),
        "User-Agent": field("userAgent"),
        "V8-Version": field("jsVersion"),
        "webSocketDebuggerUrl": g.ws_url(&session, &proof),
    }))
    .into_response()
}

async fn list(
    State(g): State<Gateway>,
    Path((session, proof)): Path<(String, String)>,
) -> Response {
    if !g.authorize(&session, &proof) {
        return StatusCode::NOT_FOUND.into_response();
    }
    match g.browser.snapshot().await {
        Ok(s) if s.up => Json(
            s.tabs
                .into_iter()
                .filter(|t| t.owner.as_deref() == Some(session.as_str()))
                .map(|t| json!({ "id": t.id, "type": "page", "title": t.title, "url": t.url, "description": "" }))
                .collect::<Vec<_>>(),
        )
        .into_response(),
        _ => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}

async fn socket(
    State(g): State<Gateway>,
    Path((session, proof)): Path<(String, String)>,
    upgrade: WebSocketUpgrade,
) -> Response {
    if !g.authorize(&session, &proof) {
        return StatusCode::NOT_FOUND.into_response();
    }
    upgrade
        .max_message_size(64 * 1024 * 1024)
        .on_upgrade(move |ws| pump(g, session, proof, ws))
}

/// One omp connection: its messages to the mux, the mux's to it, until either side ends or the session loses its right.
async fn pump(g: Gateway, session: String, proof: String, mut ws: WebSocket) {
    let Ok(mut conn) = g.browser.connect(&session).await else {
        drop(ws);
        return;
    };
    let id = conn.id;
    let mut recheck = tokio::time::interval(RECHECK_EVERY);
    recheck.tick().await;
    loop {
        tokio::select! {
            incoming = ws.recv() => match incoming {
                Some(Ok(Message::Text(text))) => {
                    if let Ok(msg) = serde_json::from_str::<Value>(&text) {
                        g.browser.send(id, msg).await;
                    }
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Binary(_))) => {}
                _ => break,
            },
            outgoing = conn.from_chrome.recv() => match outgoing {
                Some(msg) => {
                    if ws.send(Message::Text(msg.to_string().into())).await.is_err() {
                        break;
                    }
                }
                None => break,
            },
            _ = recheck.tick() => {
                if !g.authorize(&session, &proof) {
                    break;
                }
            }
        }
    }
    g.browser.disconnect(id).await;
    drop(ws);
}

/// Binds the endpoint on loopback and serves it; the browser's actor starts with it. A bind that fails is logged and
/// leaves the server browser unreachable to sessions: overlordd runs on.
pub fn start(browser: Arc<Browser>, db: Arc<Mutex<Db>>, env: &Env) -> Result<(), Error> {
    let Some(config) = super::config(env)? else {
        return Ok(());
    };
    let key: Arc<str> = ensure_browser_key(&StateDir::resolve(env)?)?.into();
    browser.spawn();
    let app = router_for(browser, db, key, config.port);
    tokio::spawn(async move {
        match TcpListener::bind(("127.0.0.1", config.port)).await {
            Ok(listener) => {
                tracing::info!("browser: sessions attach on 127.0.0.1:{}", config.port);
                if let Err(e) = axum::serve(listener, app).await {
                    tracing::warn!("browser: the endpoint ended: {e}");
                }
            }
            Err(e) => tracing::warn!("browser: cannot bind 127.0.0.1:{}: {e}", config.port),
        }
    });
    Ok(())
}
