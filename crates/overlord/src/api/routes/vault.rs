//! The vault windows held by the vault nodes (design art-kteplztg): the panel's vault pane (`GET /vault`), and the
//! cleaning and scan every session's extensions call (`/vault/clean`, `/vault/scan`, open to a session's token:
//! [`child_may`]).

use std::path::Path as FsPath;

use axum::http::Method;
use overlord_node_proto::vault::{Provider, Via};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::Json;
use crate::api::gate::{BodyCap, read};
use crate::api::http::{ApiError, Call, Reply, Shared, ok};
use crate::api::schema;
use crate::audit::{AuditEntry, audit};
use crate::node::registry::{self, NodeState};
use crate::vault::scan::scan;

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(vault)))
        .routes(read().cap(BodyCap::verb()).on(routes!(clean_state, clean)))
        .routes(read().on(routes!(vault_scan)))
}

/// Whether a session's token may call `method path` here: the cleaning and the scan, which every session's
/// extensions call. The pane is the user's.
pub fn child_may(method: &Method, path: &str) -> bool {
    match *method {
        Method::GET => path == "/api/vault/clean",
        Method::POST => path == "/api/vault/clean" || path == "/api/vault/scan",
        _ => false,
    }
}

fn provider(provider: Provider) -> schema::VaultProvider {
    match provider {
        Provider::OnePassword => schema::VaultProvider::OnePassword,
        Provider::Bitwarden => schema::VaultProvider::Bitwarden,
    }
}

const fn via(via: Via) -> schema::VaultVia {
    match via {
        Via::Biometric => schema::VaultVia::Biometric,
        Via::Password => schema::VaultVia::Password,
        Via::Ssh => schema::VaultVia::Ssh,
    }
}

/// The pane: every enrolled node with its state and capabilities, and every window open on an online node.
fn view(call: &Call) -> Result<schema::VaultView, ApiError> {
    let links = &call.deps.nodes;
    let live = links.live();
    let enrolled = registry::list(&call.deps.db())?;
    let nodes = enrolled
        .into_iter()
        .filter(|node| node.state == NodeState::Enrolled)
        .map(|node| {
            let link = live.iter().find(|n| n.id == node.id);
            schema::VaultNode {
                node: node.id.0,
                name: node.name,
                online: link.is_some_and(|n| n.online),
                capabilities: link
                    .and_then(|n| n.load.as_ref())
                    .map_or_else(Vec::new, |load| load.capabilities.clone()),
                version: link.and_then(|n| n.version().map(str::to_owned)),
                on_central_release: link.is_none_or(|n| n.on_central_release),
                upgrade: link.and_then(|n| n.upgrade().map(schema::NodeUpgradeView::from)),
            }
        })
        .collect();
    let windows = links
        .vault_windows()
        .into_iter()
        .map(|w| schema::VaultWindow {
            node: w.node.0,
            node_name: w.node_name,
            provider: provider(w.info.provider),
            via: via(w.info.via),
            opened_by: w.info.opened_by,
            reason: w.info.reason,
            opened_ts: w.info.opened_ts,
            until_ts: w.info.until_ts,
        })
        .collect();
    Ok(schema::VaultView { nodes, windows })
}

#[utoipa::path(
    get,
    path = "/vault",
    tag = "vault",
    responses(
        (status = 200, description = "Every enrolled node with its online state and vault capabilities, and every window the online nodes hold open", body = schema::VaultView),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error)
    )
)]
async fn vault(call: Call) -> Result<Reply, ApiError> {
    ok(view(&call)?)
}

#[utoipa::path(
    get,
    path = "/vault/clean",
    tag = "vault",
    responses(
        (status = 200, description = "Whether cleaning is on: from the first credential value handed out until overlordd restarts", body = schema::VaultCleanState),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error)
    )
)]
async fn clean_state(call: Call) -> Result<Reply, ApiError> {
    ok(schema::VaultCleanState {
        active: call.deps.nodes.vault.cleaner.active(),
    })
}

#[utoipa::path(
    post,
    path = "/vault/clean",
    tag = "vault",
    request_body = schema::VaultTexts,
    responses(
        (status = 200, description = "Each text with every form of every value handed out replaced by [secret], in the same order", body = schema::VaultTexts),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 413, description = "The body is larger than the cap", body = schema::Error)
    )
)]
async fn clean(call: Call, Json(body): Json<schema::VaultTexts>) -> Result<Reply, ApiError> {
    let cleaner = &call.deps.nodes.vault.cleaner;
    ok(schema::VaultTexts {
        texts: body.texts.iter().map(|text| cleaner.clean(text)).collect(),
    })
}

#[utoipa::path(
    post,
    path = "/vault/scan",
    tag = "vault",
    request_body = schema::VaultScanBody,
    responses(
        (status = 200, description = "Every added line of the change holding a value handed out, as file and line; none at once while cleaning is off", body = schema::VaultScan),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 409, description = "The directory is a git checkout git cannot read, or git could not read its change", body = schema::Error)
    )
)]
async fn vault_scan(
    call: Call,
    Json(body): Json<schema::VaultScanBody>,
) -> Result<Reply, ApiError> {
    let crate::vault::scan::Scan { scanned, hits } = scan(
        FsPath::new(&body.cwd),
        body.kind,
        &call.deps.nodes.vault.cleaner,
    )
    .await?;
    if !hits.is_empty() {
        let at: Vec<String> = hits
            .iter()
            .map(|h| format!("{}:{}", h.file, h.line))
            .collect();
        audit(
            &call.deps.db(),
            &AuditEntry {
                subject: Some(call.subject()),
                verb: "vault.scan".to_owned(),
                target: Some(body.cwd.clone()),
                ip: call.ip.clone(),
                outcome: "refused",
                detail: Some(serde_json::json!({ "kind": body.kind, "hits": at }).to_string()),
            },
            call.now(),
        );
    }
    ok(schema::VaultScan { scanned, hits })
}
