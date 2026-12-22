//! `GET /files/read` and `POST /files/resolve`: a file off the host for the chat's side
//! panel (or a picture it shows), and which of the paths a session wrote may be opened. `POST /sessions/{id}/uploads`:
//! a file the user attaches to a prompt that cannot ride in it (a video, a PDF, an archive), stored on the host for the
//! agent to open by its path. the user's session only; the checks are [`crate::api::files`]'s.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path as FsPath, PathBuf};

use axum::body::Body;
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::Response;
use overlord_core::Error;
use overlord_core::clock::to_ms;
use overlord_core::state::StateDir;
use serde::Deserialize;
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::actions::rpc_session;
use crate::api::extract::{self, ANY, Json, Path, Query, RawBody};
use crate::api::files::{DOWNLOAD_CAP, HostRead, Mode, Readable};
use crate::api::gate::{BodyCap, audited, read};
use crate::api::{ApiError, Call, Reply, Shared, Target, ok, schema};
use crate::swarm::panes::{session_dir, session_home};

/// The longest name a stored upload keeps, in bytes, its end (the extension) kept.
const UPLOAD_NAME_MAX: usize = 120;

/// `name` as a file name a shell takes unquoted: its last path segment, any character but an ASCII letter, digit, `.`,
/// `_` or `-` turned to `_`, its last [`UPLOAD_NAME_MAX`] bytes, no leading dot; `file` when nothing is left.
pub fn upload_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let safe: Vec<char> = last
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let kept: String = safe
        .iter()
        .skip(safe.len().saturating_sub(UPLOAD_NAME_MAX))
        .collect();
    match kept.trim_start_matches('.') {
        "" => "file".to_owned(),
        rest => rest.to_owned(),
    }
}

/// `bytes` written in `dir` as `<stamp>-<name>`, or `<stamp>-<n>-<name>` when that is taken: never over another file,
/// and no partial file left when the write fails.
pub fn store_upload(dir: &FsPath, stamp: &str, name: &str, bytes: &[u8]) -> Result<PathBuf, Error> {
    std::fs::create_dir_all(dir)?;
    for n in 0..1000_u32 {
        let file = if n == 0 {
            format!("{stamp}-{name}")
        } else {
            format!("{stamp}-{n}-{name}")
        };
        let path = dir.join(file);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut out) => {
                if let Err(e) = out.write_all(bytes) {
                    let _ = std::fs::remove_file(&path);
                    return Err(e.into());
                }
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(Error::internal(format!(
        "every name for {name} at {stamp} is taken in {}",
        dir.display()
    )))
}

/// `name` as a `Content-Disposition` filename, any character a header cannot hold percent-encoded
/// (`encodeURIComponent`).
fn attachment(name: &str) -> String {
    let mut out = String::from("attachment; filename*=UTF-8''");
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// `new Date(ms).toUTCString()`.
fn http_date(ms: i64) -> String {
    jiff::Timestamp::from_millisecond(ms).map_or_else(
        |_| "Invalid Date".to_owned(),
        |t| t.strftime("%a, %d %b %Y %H:%M:%S GMT").to_string(),
    )
}

fn set(response: &mut Response, name: &'static str, value: &str) -> Result<(), ApiError> {
    let value = HeaderValue::from_str(value).map_err(Error::internal)?;
    response
        .headers_mut()
        .insert(HeaderName::from_static(name), value);
    Ok(())
}

/// `download=1`: the file as an attachment.
#[derive(Debug, Deserialize, ToSchema)]
enum Download {
    #[serde(rename = "1")]
    Yes,
}

/// A file read's query: the path, and whether it is a download.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct FileQuery {
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[param(min_length = 1)]
    path: String,
    #[param(inline, nullable = false)]
    download: Option<Download>,
}

#[utoipa::path(
    get,
    path = "/files/read",
    tag = "files",
    params(FileQuery),
    responses(
        (status = 200, description = "The file: a picture typed by its bytes, text and code as plain text, never HTML. `x-overlord-kind`, `x-overlord-size` and `x-overlord-truncated` say what it is; `x-overlord-download-limit` gives the maximum attachment size in bytes. With `download=1` it comes as an attachment", content((schema::Binary = "application/json"), (schema::Binary = "application/octet-stream"), (schema::Binary = "image/gif"), (schema::Binary = "image/jpeg"), (schema::Binary = "image/png"), (schema::Binary = "image/webp"), (schema::Binary = "text/plain"))),
        (status = 304, description = "Unchanged since the `If-None-Match` etag"),
        (status = 400, description = "The path is not absolute", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "Outside the readable roots (links resolved), denied (keys, tokens, overlord's db), or not a regular file", body = schema::Error),
        (status = 404, description = "No such file", body = schema::Error),
        (status = 409, description = "The caller is not a session", body = schema::Error),
        (status = 413, description = "Over the cap: 20 MiB for a picture, 200 MiB for a download", body = schema::Error)
    )
)]
async fn file_read(
    call: Call,
    Query(FileQuery { path, download }): Query<FileQuery>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's chat reads files off the host")?;
    let download = download.is_some();
    let known = call.header("if-none-match").map(str::to_owned);
    let readable = Readable::of(&call.deps.db(), &call.deps.env)?;
    let mode = if download { Mode::Download } else { Mode::View };
    let known_tag = known.clone();
    let file =
        tokio::task::spawn_blocking(move || readable.read(&path, mode, known_tag.as_deref()))
            .await
            .map_err(Error::internal)??;
    let (mut response, etag) = match file {
        HostRead::Unchanged => {
            let mut response = Response::new(Body::empty());
            *response.status_mut() = StatusCode::NOT_MODIFIED;
            (response, known.unwrap_or_default())
        }
        HostRead::File(file) => {
            let mut response = Response::new(Body::from(file.bytes));
            set(&mut response, "content-type", file.mime_type)?;
            set(&mut response, "last-modified", &http_date(file.mtime))?;
            set(&mut response, "x-overlord-kind", file.kind.as_str())?;
            set(&mut response, "x-overlord-size", &file.size.to_string())?;
            set(
                &mut response,
                "x-overlord-download-limit",
                &DOWNLOAD_CAP.to_string(),
            )?;
            set(
                &mut response,
                "x-overlord-truncated",
                if file.truncated { "1" } else { "0" },
            )?;
            if download {
                set(
                    &mut response,
                    "content-disposition",
                    &attachment(&file.name),
                )?;
            }
            (response, file.etag)
        }
    };
    set(&mut response, "cache-control", "private, no-cache")?;
    // Nothing served runs in the panel's origin: no sniffing past the type, and a sandbox if it is opened directly.
    set(&mut response, "content-security-policy", "sandbox")?;
    response.headers_mut().insert(
        header::ETAG,
        HeaderValue::from_str(&etag).map_err(Error::internal)?,
    );
    set(&mut response, "x-content-type-options", "nosniff")?;
    Ok(Reply::raw(response))
}

#[utoipa::path(
    post,
    path = "/files/resolve",
    tag = "files",
    request_body(content = schema::ResolveBody),
    responses(
        (status = 200, description = "The paths that may be opened, each with where it leads, the line it names, its kind and size; the rest left out. Relative paths against the session's working directory, `~` from the home", body = schema::ResolvedFiles),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such session", body = schema::Error),
        (status = 409, description = "The caller is not a session", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn resolve(
    call: Call,
    Json(schema::ResolveBody {
        project,
        session: name,
        paths,
    }): Json<schema::ResolveBody>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's chat resolves files on the host")?;
    let session = rpc_session(&call.deps, &name, Some(&project))?;
    let base = session_home(call.deps.rpc.as_ref(), &session, &call.deps.env).await?;
    let readable = Readable::of(&call.deps.db(), &call.deps.env)?;
    let files = tokio::task::spawn_blocking(move || readable.resolve(&paths, &base))
        .await
        .map_err(Error::internal)??;
    ok(schema::ResolvedFiles { files })
}

/// An upload's query: the workspace, and the file's name as the user's browser knows it.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct UploadQuery {
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[param(min_length = 1)]
    project: String,
    #[serde(deserialize_with = "extract::text::<_, 1, 255>")]
    #[param(min_length = 1, max_length = 255)]
    name: String,
}

#[utoipa::path(
    post,
    path = "/sessions/{id}/uploads",
    tag = "files",
    params(("id" = String, Path), UploadQuery),
    request_body(content = schema::Binary, content_type = "application/octet-stream"),
    responses(
        (status = 200, description = "The file stored in the session's own directory (`uploads/<time>-<name>`, the name made shell-safe), for a prompt to name by its path", body = schema::Uploaded),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such session", body = schema::Error),
        (status = 409, description = "The caller is not a session", body = schema::Error),
        (status = 413, description = "Over 100 MiB", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn upload(
    call: Call,
    Query(UploadQuery { project, name }): Query<UploadQuery>,
    Path(id): Path<String>,
    RawBody(bytes): RawBody,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's chat attaches files")?;
    let session = rpc_session(&call.deps, &id, Some(&project))?;
    let dir = session_dir(&session, StateDir::resolve(&call.deps.env)?.path())?.join("uploads");
    let stamp = format!("{:.0}", to_ms(call.now()));
    let stored_name = upload_name(&name);
    let size = u64::try_from(bytes.len()).map_err(Error::internal)?;
    let path =
        tokio::task::spawn_blocking(move || store_upload(&dir, &stamp, &stored_name, &bytes))
            .await
            .map_err(Error::internal)??;
    let path = path.to_string_lossy().into_owned();
    let detail = format!("{path} ({size} bytes)");
    Ok(ok(schema::Uploaded { path, size })?.detail(detail))
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(file_read)))
        .routes(read().on(routes!(resolve)))
        .routes(
            audited("session.upload", Target::Param("id"))
                .cap(BodyCap::upload())
                .on(routes!(upload)),
        )
}

#[cfg(test)]
mod tests {
    use super::{attachment, http_date};

    #[test]
    fn a_name_is_percent_encoded_as_encode_uri_component() {
        assert_eq!(
            attachment("notes é.md"),
            "attachment; filename*=UTF-8''notes%20%C3%A9.md"
        );
        assert_eq!(
            attachment("a(1)!.txt"),
            "attachment; filename*=UTF-8''a(1)!.txt"
        );
    }

    #[test]
    fn a_date_reads_as_to_utc_string() {
        assert_eq!(http_date(0), "Thu, 01 Jan 1970 00:00:00 GMT");
    }
}
