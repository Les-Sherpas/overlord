//! `POST /artifacts`, `GET /artifacts`, `POST /artifacts/{id}/frame` and `POST /artifacts/{id}/end`: the artifacts (HTML,
//! Markdown, SVG, images) agents publish with `overlord artifact publish` and the user views in the web app. Who may do what is decided here (a session's token
//! publishes, lists and ends its own; the user's web session frames, lists and ends); what each does is
//! [`crate::lavish::service`]'s.

use axum::http::{Method, StatusCode};
use overlord_core::Error;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{self, ANY, Json, Path, Query};
use crate::api::gate::{audited, read};
use crate::api::http::{ApiError, Call, Principal, Reply, Shared, Target, ok};
use crate::api::schema::{self, MaybeProject};
use crate::lavish::service::{self, Author, Ender, Scheme};
use crate::lavish::store::{self, Artifact, ArtifactKind, ArtifactState};

/// What a session's token may do to artifacts besides run verbs: publish, list, end its own (the handlers check
/// ownership). Paths as sent, `/api` included.
pub fn child_may(method: &Method, path: &str) -> bool {
    match *method {
        Method::POST | Method::GET if path == "/api/artifacts" => true,
        Method::POST => path
            .strip_prefix("/api/artifacts/")
            .and_then(|rest| rest.strip_suffix("/end"))
            .is_some_and(|id| !id.is_empty() && !id.contains('/')),
        _ => false,
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PublishBody {
    /// The files: absolute, inside the session's worktree (or working directory). One `.html`/`.htm` (alone), one `.md`,
    /// one `.svg`, or one to twenty `.png`/`.jpg`/`.jpeg`/`.gif`/`.webp`.
    #[schema(min_items = 1)]
    pub files: Vec<String>,
    /// The title; else a Markdown file's first heading, an HTML or SVG `<title>`, else the first file's name.
    #[serde(default, deserialize_with = "extract::opt_text::<_, 1, ANY>")]
    #[schema(min_length = 1, nullable = false)]
    pub title: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum KindView {
    Report,
    Doc,
    Lavish,
    Diagram,
    Images,
}

fn kind_view(kind: ArtifactKind) -> KindView {
    match kind {
        ArtifactKind::Report => KindView::Report,
        ArtifactKind::Doc => KindView::Doc,
        ArtifactKind::Lavish => KindView::Lavish,
        ArtifactKind::Diagram => KindView::Diagram,
        ArtifactKind::Images => KindView::Images,
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PublishedView {
    pub id: String,
    pub kind: KindView,
    pub title: String,
    /// The web app's link to the Artifacts space with the artifact open.
    pub url: String,
    /// An Overlord page of the workspace was open and now shows the artifact: the link need not be opened.
    pub shown: bool,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum StateView {
    Open,
    Ended,
    Archived,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactView {
    pub id: String,
    pub kind: KindView,
    /// None for an artifact overlordd filed itself.
    pub session: Option<String>,
    pub slug: Option<String>,
    pub project: Option<String>,
    pub ticket_title: Option<String>,
    pub title: String,
    pub state: StateView,
    pub file: String,
    pub files: Vec<String>,
    /// The pull request a merged report is of.
    pub pr: Option<PrView>,
    pub created_ts: f64,
    pub updated_ts: f64,
    pub ended_ts: Option<f64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PrView {
    pub repo: String,
    pub number: u64,
}

/// `owner/repo#n` as the store keeps it.
fn pr_view(pr: &str) -> Option<PrView> {
    let (repo, number) = pr.rsplit_once('#')?;
    Some(PrView {
        repo: repo.to_owned(),
        number: number.parse().ok()?,
    })
}

fn state_view(state: ArtifactState) -> StateView {
    match state {
        ArtifactState::Open => StateView::Open,
        ArtifactState::Ended => StateView::Ended,
        ArtifactState::Archived => StateView::Archived,
    }
}

pub(crate) fn view(a: Artifact) -> ArtifactView {
    ArtifactView {
        id: a.id,
        kind: kind_view(a.kind),
        session: a.session,
        slug: a.slug,
        project: a.project,
        ticket_title: a.ticket_title,
        title: a.title,
        state: state_view(a.state),
        file: a.file.to_string_lossy().into_owned(),
        files: a
            .files
            .iter()
            .map(|f| f.to_string_lossy().into_owned())
            .collect(),
        pr: a.pr.as_deref().and_then(pr_view),
        created_ts: a.created_ts,
        updated_ts: a.updated_ts,
        ended_ts: a.ended_ts,
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum SchemeBody {
    Light,
    Dark,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct FrameBody {
    pub scheme: SchemeBody,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ArtifactFrame {
    /// The iframe's `src`, under a capability: `/lavish/v/<cap>/artifact/<key>/index.html?…`.
    pub src: String,
    pub revision: u64,
    pub title: String,
    pub state: StateView,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct ListQuery {
    #[serde(default, deserialize_with = "extract::opt_text::<_, 1, ANY>")]
    #[param(min_length = 1, nullable = false)]
    project: Option<String>,
    #[serde(default, deserialize_with = "extract::opt_text::<_, 1, ANY>")]
    #[param(min_length = 1, nullable = false)]
    session: Option<String>,
    #[serde(default, deserialize_with = "extract::opt_text::<_, 1, ANY>")]
    #[param(min_length = 1, nullable = false)]
    slug: Option<String>,
    /// `report`, `doc`, `lavish`, `diagram` or `images`.
    #[serde(default)]
    #[param(inline, nullable = false)]
    kind: Option<KindQuery>,
}

#[derive(Debug, Clone, Copy, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
enum KindQuery {
    Report,
    Doc,
    Lavish,
    Diagram,
    Images,
}

impl From<KindQuery> for ArtifactKind {
    fn from(kind: KindQuery) -> Self {
        match kind {
            KindQuery::Report => ArtifactKind::Report,
            KindQuery::Doc => ArtifactKind::Doc,
            KindQuery::Lavish => ArtifactKind::Lavish,
            KindQuery::Diagram => ArtifactKind::Diagram,
            KindQuery::Images => ArtifactKind::Images,
        }
    }
}

/// The workspace the call acts in: a session's token its own (naming another is refused), anyone else's the `project`
/// they name.
fn workspace_of(call: &Call, project: Option<&str>) -> Result<String, ApiError> {
    match &call.principal {
        Some(Principal::Child { workspace, .. }) => {
            if project.is_some_and(|p| p != workspace) {
                return Err(ApiError::http(
                    StatusCode::FORBIDDEN,
                    "a session acts in its own workspace",
                ));
            }
            Ok(workspace.clone())
        }
        _ => project
            .map(str::to_owned)
            .ok_or_else(|| ApiError::Invalid("project is required".to_owned())),
    }
}

#[utoipa::path(
    post,
    path = "/artifacts",
    tag = "artifacts",
    params(MaybeProject),
    request_body(content = PublishBody),
    responses(
        (status = 200, description = "Published: the artifact's id, title and the web app's link to it", body = PublishedView),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "The query names another workspace than the session's", body = schema::Error),
        (status = 409, description = "The caller is not a session, or the files do not make one artifact (mixed kinds, a wrong extension) or are not inside its worktree or working directory", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 503, description = "Lavish could not be started: its install is missing or it keeps failing", body = schema::Error)
    )
)]
async fn publish(
    call: Call,
    Query(MaybeProject { project }): Query<MaybeProject>,
    Json(body): Json<PublishBody>,
) -> Result<Reply, ApiError> {
    let Some(Principal::Child { session, workspace }) = call.principal.clone() else {
        return Err(Error::refused(
            "only a session publishes: an artifact has an authoring session",
        )
        .into());
    };
    workspace_of(&call, project.as_deref())?;
    let kind = service::kind_of(&body.files)?;
    let author = Author { workspace, session };
    let title = body.title.as_deref();
    let published = match (kind, body.files.as_slice()) {
        (ArtifactKind::Lavish, [file]) => {
            let mut published = service::publish(&call.deps, &author, file).await?;
            if let Some(title) = title {
                store::set_title(
                    &call.deps.db(),
                    &author.workspace,
                    &published.id,
                    title,
                    call.deps.now(),
                )?;
                title.clone_into(&mut published.title);
            }
            published
        }
        _ => service::file_documents(&call.deps, &author, kind, &body.files, title).await?,
    };
    Ok(ok(PublishedView {
        id: published.id.clone(),
        kind: kind_view(published.kind),
        title: published.title,
        url: published.url,
        shown: published.shown,
    })?
    .detail(published.id))
}

#[utoipa::path(
    get,
    path = "/artifacts",
    tag = "artifacts",
    params(ListQuery),
    responses(
        (status = 200, description = "The workspace's artifacts, newest first, narrowed to a session, a ticket and/or a kind", body = Vec<ArtifactView>),
        (status = 400, description = "The query does not fit, or names no project", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "The query names another workspace than the session's", body = schema::Error)
    )
)]
async fn list(call: Call, Query(q): Query<ListQuery>) -> Result<Reply, ApiError> {
    let workspace = workspace_of(&call, q.project.as_deref())?;
    let rows = store::list(
        &call.deps.db(),
        &workspace,
        q.session.as_deref(),
        q.slug.as_deref(),
        q.kind.map(ArtifactKind::from),
    )?;
    ok(rows.into_iter().map(view).collect::<Vec<_>>())
}

#[utoipa::path(
    post,
    path = "/artifacts/{id}/frame",
    tag = "artifacts",
    params(("id" = String, Path), schema::Project),
    request_body(content = FrameBody),
    responses(
        (status = 200, description = "A frame of the artifact: lavish started if it was not running, the load handed over, the iframe's `src` under a fresh capability", body = ArtifactFrame),
        (status = 400, description = "The body or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf, or a session's token", body = schema::Error),
        (status = 404, description = "No such artifact", body = schema::Error),
        (status = 409, description = "The caller is not the user's web session, or the artifact's file is gone", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Lavish could not be started or did not answer", body = schema::Error)
    )
)]
async fn frame(
    call: Call,
    Query(schema::Project { project }): Query<schema::Project>,
    Path(id): Path<String>,
    Json(body): Json<FrameBody>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's web session views an artifact")?;
    let Some(Principal::Session { session_id, .. }) = &call.principal else {
        return Err(Error::refused("only the user's web session views an artifact").into());
    };
    let scheme = match body.scheme {
        SchemeBody::Light => Scheme::Light,
        SchemeBody::Dark => Scheme::Dark,
    };
    let framed = service::frame(&call.deps, &project, &id, scheme, session_id).await?;
    // The change stream watches this artifact's file while a viewer holds a frame (`lavish::watch`).
    call.deps
        .artifact_watch
        .touch(&project, &id, call.deps.now());
    ok(ArtifactFrame {
        src: framed.src,
        revision: framed.revision,
        title: framed.title,
        state: state_view(framed.state),
    })
}

#[utoipa::path(
    post,
    path = "/artifacts/{id}/end",
    tag = "artifacts",
    params(("id" = String, Path), MaybeProject),
    responses(
        (status = 200, description = "The artifact, ended (an artifact that was not open is answered as it is)", body = ArtifactView),
        (status = 400, description = "The query names no project", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "Not its author, or a session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such artifact", body = schema::Error),
        (status = 409, description = "The caller is neither its author's token nor the user's web session", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn end(
    call: Call,
    Query(MaybeProject { project }): Query<MaybeProject>,
    Path(id): Path<String>,
) -> Result<Reply, ApiError> {
    let workspace = workspace_of(&call, project.as_deref())?;
    let ended = match &call.principal {
        Some(Principal::Child { session, .. }) => {
            service::end(&call.deps, &workspace, &id, Ender::Author(session)).await?
        }
        _ if call.from_web_session() => {
            service::end(&call.deps, &workspace, &id, Ender::User).await?
        }
        _ => {
            return Err(Error::refused(
                "only its author or the user's web session ends an artifact",
            )
            .into());
        }
    };
    Ok(ok(view(ended))?.detail(id))
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(audited("artifact.publish", Target::Fixed("artifact")).on(routes!(publish)))
        .routes(read().on(routes!(list)))
        .routes(read().on(routes!(frame)))
        .routes(audited("artifact.end", Target::Param("id")).on(routes!(end)))
}

#[cfg(test)]
mod tests {
    use axum::http::Method;

    use super::child_may;

    #[test]
    fn a_sessions_token_may_publish_list_and_end_and_nothing_else_of_artifacts() {
        assert!(child_may(&Method::POST, "/api/artifacts"));
        assert!(child_may(&Method::GET, "/api/artifacts"));
        assert!(child_may(&Method::POST, "/api/artifacts/art-k3j9x2qd/end"));
        assert!(!child_may(
            &Method::POST,
            "/api/artifacts/art-k3j9x2qd/frame"
        ));
        assert!(!child_may(&Method::DELETE, "/api/artifacts"));
        assert!(!child_may(&Method::POST, "/api/artifacts//end"));
        assert!(!child_may(&Method::POST, "/api/artifacts/a/b/end"));
        assert!(!child_may(&Method::GET, "/api/artifacts/art-k3j9x2qd"));
    }
}
