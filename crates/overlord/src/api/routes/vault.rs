//! Vault grants held by the nodes (docs/specs/2026-12-06-privileged-access.md sections 6, 7 and 10): the panel's vault
//! pane (`GET /vault`), the user's revoke of a grant (`POST /vault/grants/{grant}/revoke`, the user's passkey session
//! only), and the cleaning and scan every session's extensions call (`/vault/clean`, `/vault/scan`, open to a
//! session's token: [`child_may`]).

use std::path::Path as FsPath;
use std::time::Duration;

use axum::http::Method;
use overlord_node_proto::vault::{Provider, VaultAnswer, VaultCall, VaultRefusal};
use serde::Deserialize;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::auth::audit::{AuditEntry, audit};
use crate::api::extract::{Json, Path};
use crate::api::gate::{BodyCap, audited, read};
use crate::api::http::{ApiError, Call, Reply, Shared, Target, ok};
use crate::api::schema;
use crate::node::registry::{self, NodeState};
use crate::vault::scan::scan;

/// How long a revoke waits for the node.
const REVOKE_WITHIN: Duration = Duration::from_secs(30);

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(vault)))
        .routes(audited("vault.revoke", Target::Param("grant")).on(routes!(vault_revoke)))
        .routes(read().cap(BodyCap::verb()).on(routes!(clean_state, clean)))
        .routes(read().on(routes!(vault_scan)))
}

/// Whether a session's token may call `method path` here: the cleaning and the scan, which every session's
/// extensions call. The rest (the pane, the revoke) are the user's.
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

/// The pane: every enrolled node with its state and capabilities, and every grant open.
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
    let grants = links
        .vault_grants()
        .into_iter()
        .map(|g| schema::VaultGrant {
            grant: g.info.grant,
            node: g.node.0,
            node_name: g.node_name,
            provider: provider(g.info.provider),
            session: g.info.session,
            reason: g.info.reason,
            opened_ts: g.info.opened_ts,
            until_ts: g.info.until_ts,
        })
        .collect();
    Ok(schema::VaultView { nodes, grants })
}

#[utoipa::path(
    get,
    path = "/vault",
    tag = "vault",
    responses(
        (status = 200, description = "Every enrolled node with its online state and vault capabilities, and every grant the nodes hold open", body = schema::VaultView),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error)
    )
)]
async fn vault(call: Call) -> Result<Reply, ApiError> {
    ok(view(&call)?)
}

#[derive(Debug, Deserialize)]
struct GrantPath {
    grant: String,
}

#[utoipa::path(
    post,
    path = "/vault/grants/{grant}/revoke",
    tag = "vault",
    params(("grant" = String, Path, min_length = 1, description = "The grant's id")),
    responses(
        (status = 200, description = "The pane after the revoke: the node signed the grant out", body = schema::VaultView),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's token, or a passkey session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such grant open", body = schema::Error),
        (status = 409, description = "Not the user's passkey session, or the node refused the revoke", body = schema::Error),
        (status = 503, description = "The grant's node is not connected", body = schema::Error),
        (status = 504, description = "The node took the revoke and did not answer in time", body = schema::Error)
    )
)]
async fn vault_revoke(
    call: Call,
    Path(GrantPath { grant }): Path<GrantPath>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's web session revokes a vault grant")?;
    let links = &call.deps.nodes;
    let open = links
        .vault_grants()
        .into_iter()
        .find(|g| g.info.grant == grant)
        .ok_or_else(|| overlord_core::Error::NotFound(format!("no vault grant {grant} is open")))?;
    let call_revoke = VaultCall::Revoke {
        grant: grant.clone(),
        session: Some(open.info.session.clone()),
    };
    match links
        .vault_call(&open.node, call_revoke, REVOKE_WITHIN)
        .await?
    {
        VaultAnswer::Revoked { .. } => {}
        VaultAnswer::Refused {
            code: VaultRefusal::NoGrant,
            ..
        } => links.vault.forget_grant(&open.node, &grant),
        VaultAnswer::Refused { code, detail } => {
            return Err(overlord_core::Error::refused(format!(
                "{} refused the revoke: {}: {}",
                open.node_name,
                code.as_str(),
                links.vault.cleaner.clean(&detail)
            ))
            .into());
        }
        _ => {
            return Err(overlord_core::Error::internal(format!(
                "{} answered the revoke with something else",
                open.node_name
            ))
            .into());
        }
    }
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
