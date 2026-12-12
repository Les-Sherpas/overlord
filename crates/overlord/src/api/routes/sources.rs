//! `/sources/…`: a scout source's own icon, the picture Settings → Integrations shows (and every todo of that source)
//! in place of the logo the web app ships. Vigie stores it: this side checks the upload (a PNG, JPEG or WebP, sniffed,
//! at most [`ICON_MAX`]) and forwards. Listed with its content hash in its URL, so a URL names one picture for good and
//! the browser keeps it.

use axum::http::StatusCode;
use base64::Engine as _;
use overlord_core::Error;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use utoipa::IntoParams;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{self, ANY, Json, Path, Query};
use crate::api::files::sniff_image;
use crate::api::gate::{BodyCap, audited, read};
use crate::api::schema::{self, Project, wire_name};
use crate::api::{ApiError, Call, Reply, Shared, Target, ok};
use crate::store::workspaces::assert_workspace;
use crate::vigie::client::{Request, Timeout};
use crate::vigie::forward;

/// The largest icon stored: 512 KiB.
pub const ICON_MAX: usize = 512 * 1024;

/// The types an icon may have.
const ICON_TYPES: [&str; 3] = ["image/png", "image/jpeg", "image/webp"];

/// The scout sources Vigie runs.
const SOURCES: [&str; 5] = ["slack", "gmail-work", "gmail-perso", "whatsapp", "imessage"];

/// The `{source}` parameter: a scout source ([`schema::IconSource`]).
fn source_of(name: &str) -> Result<&'static str, ApiError> {
    SOURCES
        .into_iter()
        .find(|source| *source == name)
        .ok_or_else(|| ApiError::Invalid(format!("no scout source {name}")))
}

/// An icon read's query: the workspace, and the content hash the URL names when it has one.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct IconQuery {
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[param(min_length = 1)]
    #[allow(
        dead_code,
        reason = "the workspace stays a required query, as the contract says"
    )]
    project: String,
    #[param(nullable = false)]
    v: Option<String>,
}

/// The icon's bytes, or a 304 when the browser holds this version. A URL carrying the stored hash (`v`) is cached for
/// good: a new upload is a new URL.
#[utoipa::path(
    get,
    path = "/sources/{source}/icon",
    tag = "settings",
    params(("source" = inline(schema::IconSource), Path), IconQuery),
    responses(
        (status = 200, description = "The icon's bytes. With `v` its content hash, cached for good (`immutable`); without, revalidated by its etag", content((schema::Binary = "image/jpeg"), (schema::Binary = "image/png"), (schema::Binary = "image/webp"))),
        (status = 304, description = "Unchanged since the `If-None-Match` etag"),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "No icon uploaded for this source", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn icon_read(
    call: Call,
    Query(IconQuery { v, .. }): Query<IconQuery>,
    Path(source): Path<String>,
) -> Result<Reply, ApiError> {
    let source = source_of(&source)?;
    let path = format!("/sources/{source}/icon");
    let query: Vec<(&str, &str)> = v.iter().map(|v| ("v", v.as_str())).collect();
    let revalidated: Vec<(&str, &str)> = call
        .header("if-none-match")
        .map(|etag| ("if-none-match", etag))
        .into_iter()
        .collect();
    let request = Request {
        query: &query,
        headers: &revalidated,
        ..Request::get(&path)
    };
    forward::reply_bytes(&call, request).await
}

/// The upload's bytes once they are what they claim: base64, a PNG, JPEG or WebP by their first bytes, at most
/// [`ICON_MAX`].
fn checked_upload(body: &schema::SourceIconUpload) -> Result<(&'static str, Vec<u8>), ApiError> {
    let declared = wire_name(&body.mime_type);
    let declared = declared.as_str();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&body.data)
        .map_err(|_| ApiError::Invalid("the icon is not valid base64".into()))?;
    if bytes.len() > ICON_MAX {
        return Err(ApiError::http(
            StatusCode::PAYLOAD_TOO_LARGE,
            format!("the icon is larger than {} KiB", ICON_MAX / 1024),
        ));
    }
    let sniffed = sniff_image(&bytes).filter(|t| ICON_TYPES.contains(t));
    match sniffed {
        Some(mime) if mime == declared => Ok((mime, bytes)),
        _ => Err(ApiError::Invalid(format!(
            "the icon is not a {declared}: a PNG, JPEG or WebP picture only"
        ))),
    }
}

/// Vigie's answer as the typed value it declares, `fix`ed, answered as a 200; its refusals as they came.
fn rewritten<T: DeserializeOwned + crate::api::http::Answer>(
    forwarded: forward::Forwarded,
    fix: impl FnOnce(&mut T),
) -> Result<Reply, ApiError> {
    if !forwarded.ok() {
        return forwarded.into_reply();
    }
    let mut answer: T = serde_json::from_str(&forwarded.body)
        .map_err(|e| Error::internal(format!("Vigie's icon answer does not fit: {e}")))?;
    fix(&mut answer);
    ok(answer)
}

/// The icon's URL as overlordd serves it, in the workspace `key`.
fn local_url(icon: &mut schema::SourceIcon, key: &str) {
    if let Some(url) = forward::icon_url(&icon.url, key) {
        icon.url = url;
    }
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(icons_list)))
        .routes(read().on(routes!(icon_read)))
        .routes(
            audited("source.icon.set", Target::Param("source"))
                .cap(BodyCap::icon())
                .on(routes!(icon_set)),
        )
        .routes(audited("source.icon.reset", Target::Param("source")).on(routes!(icon_reset)))
}

#[utoipa::path(
    get,
    path = "/sources/icons",
    tag = "settings",
    params(Project),
    responses(
        (status = 200, description = "Every source of the workspace with an uploaded icon, in the scouts' order; a source not listed shows its logo", body = schema::SourceIcons),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn icons_list(
    call: Call,
    Query(Project { project }): Query<Project>,
) -> Result<Reply, ApiError> {
    let forwarded = forward::send_as(&call, Request::get("/sources/icons"), false).await?;
    rewritten(forwarded, |icons: &mut schema::SourceIcons| {
        icons.icons.iter_mut().for_each(|i| local_url(i, &project));
    })
}

#[utoipa::path(
    put,
    path = "/sources/{source}/icon",
    tag = "settings",
    params(("source" = inline(schema::IconSource), Path), Project),
    request_body(content = schema::SourceIconUpload),
    responses(
        (status = 200, description = "The icon stored in place of any before it", body = schema::SourceIcon),
        (status = 400, description = "The body does not fit, is not base64, or is not a PNG, JPEG or WebP of the declared type (an SVG is refused: the web app redraws one as a PNG)", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "No such workspace", body = schema::Error),
        (status = 413, description = "Over 512 KiB", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn icon_set(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(source): Path<String>,
    Json(body): Json<schema::SourceIconUpload>,
) -> Result<Reply, ApiError> {
    let source = source_of(&source)?;
    let (mime, bytes) = checked_upload(&body)?;
    let size = bytes.len();
    assert_workspace(&call.deps.db(), &key)?;
    let path = format!("/sources/{source}/icon");
    let request = Request {
        bytes: Some((mime, bytes)),
        ..Request::new("PUT", &path, Timeout::Mutation)
    };
    let forwarded = forward::send_as(&call, request, false).await?;
    let reply = rewritten(forwarded, |icon: &mut schema::SourceIcon| {
        local_url(icon, &key);
    })?;
    Ok(reply.detail(format!("{mime}, {size} bytes")))
}

#[utoipa::path(
    delete,
    path = "/sources/{source}/icon",
    tag = "settings",
    params(("source" = inline(schema::IconSource), Path), Project),
    responses(
        (status = 200, description = "The uploaded icon gone, the logo back; nothing uploaded is no error", body = schema::SourceIconReset),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No icon is uploaded for this source", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn icon_reset(
    call: Call,
    _: Query<Project>,
    Path(source): Path<String>,
) -> Result<Reply, ApiError> {
    let source = source_of(&source)?;
    let path = format!("/sources/{source}/icon");
    let forwarded = forward::send_as(
        &call,
        Request::new("DELETE", &path, Timeout::Mutation),
        false,
    )
    .await?;
    rewritten(forwarded, |_: &mut schema::SourceIconReset| {})
}
