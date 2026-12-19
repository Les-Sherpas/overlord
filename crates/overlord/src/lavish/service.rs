//! What publishing, framing and ending an artifact do. The routes (`api::routes::artifacts`) check who calls; this checks
//! the file, talks to lavish through the adapter, keeps the row, and tells the workspace's open pages to show what was
//! published.

use std::io::Read as _;
use std::path::{Path, PathBuf};

use axum::http::StatusCode;
use overlord_core::Error;

use super::adapter;
use super::capability::Grant;
use super::runtime::Endpoint;
use super::shows::Shown;
use super::store::{self, Artifact, ArtifactKind, ArtifactState, NewArtifact};
use crate::api::{ApiDeps, ApiError};
use crate::store::tickets::open_of_session;
use crate::swarm::panes::artifacts_dir;

/// The session that publishes, in its workspace.
#[derive(Debug, Clone)]
pub struct Author {
    pub workspace: String,
    pub session: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Published {
    pub id: String,
    pub kind: ArtifactKind,
    pub title: String,
    pub url: String,
    /// An Overlord page of the workspace was open and was told to show it.
    pub shown: bool,
}

/// The web app's link to the artifact: the Artifacts space with it open.
pub fn app_url(deps: &ApiDeps, id: &str) -> String {
    let origin = deps.web.as_ref().map_or_else(
        || crate::bind::overlord_url(&deps.env),
        |web| web.origin.clone(),
    );
    format!("{}/artifacts?artifact={id}", origin.trim_end_matches('/'))
}

/// At most this many images make one artifact.
const MAX_IMAGES: usize = 20;

fn extension_of(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map_or_else(String::new, str::to_ascii_lowercase)
}

/// The kind `files` publish as, from their extensions: one `.html`/`.htm` (lavish, alone), one `.md` (doc), one `.svg`
/// (diagram), or one to twenty `.png`/`.jpg`/`.jpeg`/`.gif`/`.webp` (images). Anything else is refused naming the file.
pub fn kind_of(files: &[String]) -> Result<ArtifactKind, Error> {
    const RULE: &str = "one .html or .htm file (lavish), one .md file (doc), one .svg file (diagram), or 1 to 20 .png, .jpg, .jpeg, .gif or .webp files (images)";
    let Some(first) = files.first() else {
        return Err(Error::refused(format!("no file to publish: {RULE}")));
    };
    let single = |kind: ArtifactKind, what: &str| {
        if files.len() == 1 {
            Ok(kind)
        } else {
            Err(Error::refused(format!(
                "{what} is published alone, with no other file: {RULE}"
            )))
        }
    };
    match extension_of(Path::new(first)).as_str() {
        "html" | "htm" => single(ArtifactKind::Lavish, "an HTML file"),
        "md" => single(ArtifactKind::Doc, "a Markdown file"),
        "svg" => single(ArtifactKind::Diagram, "an SVG file"),
        "png" | "jpg" | "jpeg" | "gif" | "webp" => {
            if let Some(bad) = files.iter().find(|f| {
                !matches!(
                    extension_of(Path::new(f)).as_str(),
                    "png" | "jpg" | "jpeg" | "gif" | "webp"
                )
            }) {
                return Err(Error::refused(format!(
                    "{bad} cannot be published with images: {RULE}"
                )));
            }
            if files.len() > MAX_IMAGES {
                return Err(Error::refused(format!(
                    "{} images is more than {MAX_IMAGES}: {RULE}",
                    files.len()
                )));
            }
            Ok(ArtifactKind::Images)
        }
        _ => Err(Error::refused(format!(
            "{first} cannot be published: {RULE}"
        ))),
    }
}

fn is_html(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
}

/// The ticket the author works (its head) and the folder its artifacts live in: that ticket's worktree, else the
/// session's working directory.
async fn home_of(deps: &ApiDeps, author: &Author) -> Result<(Option<String>, PathBuf), ApiError> {
    let tickets = open_of_session(&deps.db(), &author.workspace, &author.session)?;
    let slug = tickets.first().map(|t| t.slug.clone());
    if let Some(worktree) = tickets.first().and_then(|t| t.worktree.clone()) {
        return Ok((slug, PathBuf::from(worktree)));
    }
    let cwd = deps
        .rpc
        .status(&author.session)
        .await?
        .status
        .and_then(|s| s.cwd);
    match cwd {
        Some(cwd) => Ok((slug, PathBuf::from(cwd))),
        None => Err(Error::refused(format!(
            "{} has no worktree or working directory to publish from: an artifact lives inside one",
            author.session
        ))
        .into()),
    }
}

/// The canonical path of a file reached through a link can be bytes that are not text, which lavish's JSON cannot carry.
fn require_utf8(canonical: &Path) -> Result<(), Error> {
    match canonical.to_str() {
        Some(_) => Ok(()),
        None => Err(Error::refused(format!(
            "{} is not valid UTF-8, and lavish takes its paths as text: rename the file or a folder above it",
            canonical.display()
        ))),
    }
}

/// `file` canonical, when it is an existing file inside `home` once links are resolved.
fn inside(file: &str, home: &Path) -> Result<PathBuf, Error> {
    let path = Path::new(file);
    if !path.is_absolute() {
        return Err(Error::refused(format!("{file} is not an absolute path")));
    }
    let canonical = std::fs::canonicalize(path).map_err(|e| {
        Error::refused(format!(
            "{file}: {}",
            if e.kind() == std::io::ErrorKind::NotFound {
                "No such file".to_owned()
            } else {
                e.to_string()
            }
        ))
    })?;
    require_utf8(&canonical)?;
    let inside = std::fs::canonicalize(home)
        .map_err(|e| Error::refused(format!("{}: {e}", home.display())))?;
    if !canonical.starts_with(&inside) || !canonical.is_file() {
        return Err(Error::refused(format!(
            "{} is outside {}, or not a file: keep what you publish inside your worktree",
            canonical.display(),
            inside.display()
        )));
    }
    Ok(canonical)
}

/// `file` canonical, when it is an existing HTML file inside `home`.
fn checked(file: &str, home: &Path) -> Result<PathBuf, Error> {
    if !is_html(Path::new(file)) {
        return Err(Error::refused(format!(
            "{file} is not an HTML file: lavish serves .html and .htm files"
        )));
    }
    let canonical = inside(file, home).map_err(|e| {
        Error::refused(format!(
            "{} (an HTML artifact lives in its own folder inside your worktree, .lavish/<name>/index.html, since lavish serves the file's whole directory tree)",
            e.message()
        ))
    })?;
    if !is_html(&canonical) {
        return Err(Error::refused(format!(
            "{} is not an HTML file: lavish serves .html and .htm files",
            canonical.display()
        )));
    }
    Ok(canonical)
}

/// The first 64 KiB of the file as text, enough for its `<title>`.
fn head_of(file: &Path) -> String {
    let mut bytes = Vec::new();
    if let Ok(opened) = std::fs::File::open(file) {
        let _ = opened.take(64 * 1024).read_to_end(&mut bytes);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn title_of(file: &Path) -> String {
    adapter::html_title(&head_of(file)).unwrap_or_else(|| {
        file.file_name().map_or_else(
            || "artifact".to_owned(),
            |n| n.to_string_lossy().into_owned(),
        )
    })
}

/// Publish `file` as `author`: the same artifact when the file is open already, a reopened one when it had ended.
pub async fn publish(deps: &ApiDeps, author: &Author, file: &str) -> Result<Published, ApiError> {
    let (slug, home) = home_of(deps, author).await?;
    let file = {
        let file = file.to_owned();
        tokio::task::spawn_blocking(move || checked(&file, &home))
            .await
            .map_err(Error::internal)??
    };
    let title = {
        let file = file.clone();
        tokio::task::spawn_blocking(move || title_of(&file))
            .await
            .map_err(Error::internal)?
    };
    let endpoint = deps.lavish.ensure().await?;
    let key = match adapter::open(deps.lavish.http(), endpoint.port, &file).await {
        Err(e) if adapter::gone(&e) => {
            let again = relaunched(deps, &endpoint, &e).await?;
            adapter::open(deps.lavish.http(), again.port, &file).await?
        }
        opened => opened?,
    };
    let (artifact, _how) = store::publish(
        &deps.db(),
        &author.workspace,
        &NewArtifact {
            session: &author.session,
            slug: slug.as_deref(),
            file: &file,
            title: &title,
            lavish_key: &key,
        },
        deps.now(),
    )?;
    Ok(published(deps, author, artifact))
}

/// The answer for a stored artifact, after telling the workspace's open pages to show it.
fn published(deps: &ApiDeps, author: &Author, artifact: Artifact) -> Published {
    let shown = deps.artifact_shows.show(Shown {
        workspace: artifact.workspace.clone(),
        session: author.session.clone(),
        id: artifact.id.clone(),
    });
    Published {
        url: app_url(deps, &artifact.id),
        kind: artifact.kind,
        title: artifact.title,
        id: artifact.id,
        shown,
    }
}

/// A Markdown file's first `# ` heading, outside code fences.
fn markdown_title(text: &str) -> Option<String> {
    let mut fenced = false;
    for line in text.lines() {
        let line = line.trim_start();
        if line.starts_with("```") || line.starts_with("~~~") {
            fenced = !fenced;
        } else if !fenced && let Some(heading) = line.strip_prefix("# ") {
            let heading = heading.trim().trim_end_matches('#').trim();
            if !heading.is_empty() {
                return Some(heading.to_owned());
            }
        }
    }
    None
}

/// The title of a document artifact when the author gave none: a Markdown file's first heading, an SVG's `<title>`
/// (the HTML reader finds it as well), else the first file's name without its extension.
fn document_title(kind: ArtifactKind, first: &Path) -> String {
    let head = head_of(first);
    let found = match kind {
        ArtifactKind::Doc => markdown_title(&head),
        _ => adapter::html_title(&head),
    };
    found.unwrap_or_else(|| {
        first.file_stem().map_or_else(
            || "artifact".to_owned(),
            |n| n.to_string_lossy().into_owned(),
        )
    })
}

/// Copy `files` into `dir`, flat and in order, and the copies' paths. Two files of one name keep apart by a numeric prefix.
fn copy_into(files: &[PathBuf], dir: &Path) -> Result<Vec<PathBuf>, Error> {
    std::fs::create_dir_all(dir).map_err(|e| Error::internal(format!("{}: {e}", dir.display())))?;
    let mut copies = Vec::with_capacity(files.len());
    for (n, file) in files.iter().enumerate() {
        let name = file
            .file_name()
            .map_or_else(|| "file".to_owned(), |n| n.to_string_lossy().into_owned());
        let taken = |candidate: &PathBuf| copies.iter().any(|c: &PathBuf| c == candidate);
        let mut target = dir.join(&name);
        let mut prefix = n;
        while taken(&target) {
            target = dir.join(format!("{prefix}-{name}"));
            prefix += 1;
        }
        std::fs::copy(file, &target)
            .map_err(|e| Error::internal(format!("{}: {e}", file.display())))?;
        copies.push(target);
    }
    Ok(copies)
}

/// Publish `files` (all of one non-lavish `kind`, see [`kind_of`]) as `author`: checked inside the author's home,
/// copied into `<state>/artifacts/<workspace>/<id>/` so they outlive the worktree, and filed. Publishing the same
/// first file again files another artifact: the copies, not the source, identify a row.
pub async fn file_documents(
    deps: &ApiDeps,
    author: &Author,
    kind: ArtifactKind,
    files: &[String],
    title: Option<&str>,
) -> Result<Published, ApiError> {
    let (slug, home) = home_of(deps, author).await?;
    let state_dir = deps.swarm.state_dir()?;
    let root = artifacts_dir(&author.workspace, state_dir.path());
    let id = store::free_id(&deps.db(), &author.workspace)?;
    let files = files.to_vec();
    let dir = root.join(&id);
    let (kind_title, copies) = tokio::task::spawn_blocking(move || -> Result<_, Error> {
        let sources = files
            .iter()
            .map(|f| inside(f, &home))
            .collect::<Result<Vec<_>, _>>()?;
        // The kind was read off the names as sent; a symlink must not file a picture that is Markdown underneath.
        let resolved = sources
            .iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        if kind_of(&resolved)? != kind {
            return Err(Error::refused(format!(
                "a file links to another kind of file ({}): publish the file itself",
                resolved.join(", ")
            )));
        }
        let first = sources
            .first()
            .ok_or_else(|| Error::refused("no file to publish"))?;
        let title = document_title(kind, first);
        Ok((title, copy_into(&sources, &dir)?))
    })
    .await
    .map_err(Error::internal)??;
    let title = title.map_or(kind_title, str::to_owned);
    let (artifact, _how) = store::file_document_as(
        &deps.db(),
        &author.workspace,
        &store::NewDocument {
            kind,
            session: Some(&author.session),
            slug: slug.as_deref(),
            files: &copies,
            title: &title,
            pr: None,
        },
        Some(&id),
        deps.now(),
    )?;
    Ok(published(deps, author, artifact))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Light,
    Dark,
}

impl Scheme {
    pub fn as_str(self) -> &'static str {
        match self {
            Scheme::Light => "light",
            Scheme::Dark => "dark",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Framed {
    pub src: String,
    pub revision: u64,
    pub title: String,
    pub state: ArtifactState,
}

/// A frame of `id` for the user's web session `web_session`: lavish is started when it is not running, told of the file again
/// (so a reset state costs nothing), a load handed over, and a capability minted for its path.
pub async fn frame(
    deps: &ApiDeps,
    workspace: &str,
    id: &str,
    scheme: Scheme,
    web_session: &str,
) -> Result<Framed, ApiError> {
    let artifact = store::get(&deps.db(), workspace, id)?
        .ok_or_else(|| Error::NotFound(format!("no artifact {id}")))?;
    if artifact.kind != ArtifactKind::Lavish {
        return Err(Error::refused(format!(
            "artifact {id} is a {}: the panel reads its files, lavish frames only HTML artifacts",
            artifact.kind.as_str()
        ))
        .into());
    }
    let present = {
        let file = artifact.file.clone();
        tokio::task::spawn_blocking(move || file.is_file())
            .await
            .map_err(Error::internal)?
    };
    if !present {
        return Err(Error::refused(format!(
            "the artifact's file is gone: {}",
            artifact.file.display()
        ))
        .into());
    }
    let endpoint = deps.lavish.ensure().await?;
    let (key, load) = match frame_load(deps, &endpoint, &artifact.file).await {
        Err(e) if adapter::gone(&e) => {
            let again = relaunched(deps, &endpoint, &e).await?;
            frame_load(deps, &again, &artifact.file).await?
        }
        loaded => loaded?,
    };
    let title = {
        let file = artifact.file.clone();
        tokio::task::spawn_blocking(move || title_of(&file))
            .await
            .map_err(Error::internal)?
    };
    let now = deps.now();
    {
        let db = deps.db();
        if artifact.lavish_key.as_deref() != Some(key.as_str()) {
            store::set_key(&db, workspace, id, &key, now)?;
        }
        if title != artifact.title {
            store::set_title(&db, workspace, id, &title, now)?;
        }
    }
    let cap = deps.lavish.capabilities.mint(
        Grant {
            workspace: workspace.to_owned(),
            id: id.to_owned(),
            key: key.clone(),
        },
        web_session,
        now,
    )?;
    Ok(Framed {
        src: adapter::artifact_src(&cap, &key, &load, scheme.as_str()),
        revision: load.artifact_revision,
        title,
        state: artifact.state,
    })
}

/// Who ends an artifact.
#[derive(Debug, Clone, Copy)]
pub enum Ender<'a> {
    /// The session that published it.
    Author(&'a str),
    /// The user, from the viewer.
    User,
}

/// End `id`: lavish is told when it runs (never started for this, but for the one retry when it exited in the gap), the
/// row is `ended`. Ending an artifact that is not open changes nothing.
pub async fn end(
    deps: &ApiDeps,
    workspace: &str,
    id: &str,
    ender: Ender<'_>,
) -> Result<Artifact, ApiError> {
    let artifact = store::get(&deps.db(), workspace, id)?
        .ok_or_else(|| Error::NotFound(format!("no artifact {id}")))?;
    if artifact.kind != ArtifactKind::Lavish {
        return Err(Error::refused(format!(
            "artifact {id} is a {}: only an HTML artifact's review ends; a document stays as it is",
            artifact.kind.as_str()
        ))
        .into());
    }
    if let Ender::Author(session) = ender
        && artifact.session.as_deref() != Some(session)
    {
        return Err(ApiError::http(
            StatusCode::FORBIDDEN,
            "only its author or the user ends an artifact",
        ));
    }
    if artifact.state != ArtifactState::Open {
        return Ok(artifact);
    }
    if let Some(endpoint) = deps.lavish.running() {
        let http = deps.lavish.http();
        let told = match adapter::end(http, endpoint.port, &artifact.file).await {
            // Lavish exited in the gap: started again to hear the end, which it acts on (and exits a second later when
            // that was its last session).
            Err(e) if adapter::gone(&e) => match relaunched(deps, &endpoint, &e).await {
                Ok(again) => adapter::end(http, again.port, &artifact.file).await,
                Err(e) => Err(e),
            },
            told => told,
        };
        if let Err(e) = told {
            tracing::info!("lavish: the end of {id} was not passed on: {}", e.message());
        }
    }
    store::set_ended(&deps.db(), workspace, id, deps.now())?;
    Ok(store::get(&deps.db(), workspace, id)?.unwrap_or(artifact))
}

/// The lavish part of a frame: the file registered again (its key), then the handoff and its load, in `key`'s turn
/// ([`Lavish::handoff`](super::runtime::Lavish::handoff)) so a concurrent frame of the same artifact waits instead of
/// superseding this one mid-handshake.
async fn frame_load(
    deps: &ApiDeps,
    endpoint: &Endpoint,
    file: &Path,
) -> Result<(String, adapter::Load), Error> {
    let http = deps.lavish.http();
    let key = adapter::open(http, endpoint.port, file).await?;
    let _turn = deps.lavish.handoff(&key).await;
    let load = adapter::handshake(http, endpoint.port, &key).await?;
    Ok((key, load))
}

/// A call to `endpoint` found lavish gone ([`adapter::gone`]): that server is let go (`Lavish::lost`, which leaves alone
/// a newer one another caller started meanwhile) and the one `ensure` gives now is answered, for the one retry
/// `publish`, `frame` and `end` make. The proxy never retries: the viewer frames again.
async fn relaunched(deps: &ApiDeps, endpoint: &Endpoint, gone: &Error) -> Result<Endpoint, Error> {
    tracing::info!("lavish: {}; starting it again", gone.message());
    deps.lavish.lost(endpoint).await;
    deps.lavish.ensure().await
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::os::unix::ffi::OsStrExt as _;

    use super::*;

    #[test]
    fn a_path_that_is_not_text_is_refused_with_its_name() {
        let path = Path::new(std::ffi::OsStr::from_bytes(b"/work/caf\xe9/index.html"));
        let refused = require_utf8(path).unwrap_err().to_string();
        assert!(
            refused.contains("not valid UTF-8") && refused.contains("caf"),
            "{refused}"
        );
        assert!(require_utf8(Path::new("/work/café/index.html")).is_ok());
    }
}
