//! The one way the web reads a file off the host: one a session names in the chat, opened in its
//! side panel, or a picture it shows. Only under a root overlord's sessions write to, links resolved before the root is
//! checked, never a file the deny list names (keys, tokens, the db that holds sessions and sealed secrets), read
//! through one descriptor.

use std::collections::HashSet;
use std::fs::File;
use std::os::unix::fs::{FileExt as _, MetadataExt as _};
use std::path::{Component, Path, PathBuf};

use axum::http::StatusCode;
use overlord_core::state::{SECRET_FILES, StateDir};
use overlord_core::{Env, Error};
use overlord_db::{DB_FILE, Db};
use rustix::fs::OFlags;
use serde::Serialize;
use utoipa::ToSchema;

use super::http::ApiError;
use crate::secrets::age::identity_path;
use crate::store::tickets::open_worktrees_everywhere;
use crate::store::workspaces::{list_workspaces, read_workspace};
use crate::swarm::worktree::worktrees_root;

const MIB: u64 = 1024 * 1024;
/// The most a view of a text, code or binary file reads: the panel shows this much and says the rest is cut.
pub const VIEW_CAP: u64 = 2 * MIB;
/// The largest picture shown: a screenshot fits many times over, a stray video does not.
pub const IMAGE_CAP: u64 = 20 * MIB;
/// The largest download.
pub const DOWNLOAD_CAP: u64 = 200 * MIB;
/// The bytes `kind_of` reads to tell text from binary.
const HEAD: u64 = 8192;
/// The most paths one resolve call checks.
pub const RESOLVE_MAX: usize = 50;

/// What a file is, as the panel shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum FileKind {
    Markdown,
    Code,
    Text,
    Json,
    Image,
    Binary,
}

impl FileKind {
    pub fn as_str(self) -> &'static str {
        match self {
            FileKind::Markdown => "markdown",
            FileKind::Code => "code",
            FileKind::Text => "text",
            FileKind::Json => "json",
            FileKind::Image => "image",
            FileKind::Binary => "binary",
        }
    }
}

/// Why a read refuses a path, without a transport's words for it; `From<FileError> for ApiError` says what each is on
/// the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The request is malformed: a path that is not absolute.
    Malformed,
    /// Nothing is at the path.
    Missing,
    /// The policy forbids it: outside the roots, denied, or not a regular file.
    Forbidden,
    /// The file is past the cap of what is read whole.
    TooLarge,
}

/// Why a file is not served (TS `FileRefused`, and any other failure of the read).
#[derive(Debug)]
pub enum FileError {
    /// A request refused for `reason`, nothing read past that point.
    Refused { refusal: Refusal, reason: String },
    /// The read itself failed.
    Failed(Error),
}

impl FileError {
    fn refused(refusal: Refusal, reason: impl Into<String>) -> FileError {
        FileError::Refused {
            refusal,
            reason: reason.into(),
        }
    }
}

impl From<std::io::Error> for FileError {
    fn from(e: std::io::Error) -> FileError {
        FileError::Failed(Error::internal(e))
    }
}

impl From<FileError> for ApiError {
    fn from(e: FileError) -> ApiError {
        match e {
            FileError::Refused { refusal, reason } => {
                let status = match refusal {
                    Refusal::Malformed => StatusCode::BAD_REQUEST,
                    Refusal::Missing => StatusCode::NOT_FOUND,
                    Refusal::Forbidden => StatusCode::FORBIDDEN,
                    Refusal::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
                };
                ApiError::Http(status, reason)
            }
            FileError::Failed(e) => ApiError::Core(e),
        }
    }
}

/// `path` made absolute against `base` and its `.` and `..` dropped, as Node's `path.resolve` does; `..` at `/` stays
/// there.
fn resolve_lexical(base: &Path, path: &Path) -> PathBuf {
    let mut out = PathBuf::from("/");
    for part in base.join(path).components() {
        match part {
            Component::Normal(name) => out.push(name),
            Component::ParentDir => {
                out.pop();
            }
            Component::RootDir | Component::CurDir | Component::Prefix(_) => {}
        }
    }
    out
}

/// `path` with its links resolved (after its `..`, as Node's `realpathSync`); `None` when it does not exist.
fn real(path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(resolve_lexical(Path::new("/"), path)).ok()
}

/// Where a file may come from, links resolved: the state dir (sessions' scratch, briefs, shared research), the worktrees
/// (the built-in's root, and every open ticket's own, wherever `worktree.command` put it), each workspace's cwd, and the
/// temp dirs. Only an absolute root counts; one not on disk is left out.
pub fn image_roots(db: &Db, env: &Env) -> Result<Vec<PathBuf>, Error> {
    let mut candidates = vec![StateDir::resolve(env)?.path().to_path_buf()];
    // A malformed overlordd.json costs the built-in's root, never the rest.
    candidates.extend(worktrees_root(env).ok());
    let mut open = db.conn().prepare(
        "SELECT worktree FROM subjects WHERE closed_ts IS NULL AND worktree IS NOT NULL",
    )?;
    let worktrees = open
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<String>, _>>()?;
    candidates.extend(worktrees.into_iter().map(PathBuf::from));
    for listing in list_workspaces(db)? {
        if let Some(cwd) = read_workspace(db, &listing.key)?.cwd {
            candidates.push(PathBuf::from(cwd));
        }
    }
    candidates.push(PathBuf::from("/tmp"));
    candidates.push(env.tmpdir());
    let mut seen = HashSet::new();
    Ok(candidates
        .iter()
        .filter(|root| root.is_absolute())
        .filter_map(|root| real(root))
        .filter(|root| seen.insert(root.clone()))
        .collect())
}

/// Directories never read from, wherever they sit: credentials of ssh, gpg, the clouds, the container tools.
const DENIED_DIRS: [&str; 5] = [".ssh", ".gnupg", ".aws", ".kube", ".docker"];
/// Two-level directories never read from.
const DENIED_PAIRS: [(&str, &str); 2] = [(".config", "gcloud"), (".config", "sops")];

/// A file name never read, matched on the base name (TS `DENIED_NAMES`).
fn denied_name(name: &str) -> bool {
    let yaml = |rest: &str| matches!(rest.rsplit_once('.'), Some((_, "yml" | "yaml")));
    name == ".env"
        || name
            .strip_prefix(".env.")
            .is_some_and(|rest| !rest.is_empty())
        || [".pem", ".key", ".p12"]
            .iter()
            .any(|ext| name.ends_with(ext))
        || name
            .strip_prefix("id_")
            .is_some_and(|alg| ["rsa", "dsa", "ecdsa", "ed25519"].contains(&alg))
        || name.contains(".sops.")
        || name.strip_prefix("secrets").is_some_and(yaml)
        || [".netrc", ".npmrc", ".pypirc"].contains(&name)
}

/// The state dir's own: its secrets (`SECRET_FILES`), the db and its siblings (`-wal`, `-shm`, `-journal`, `-waiters`:
/// sessions, sealed secrets), the session host's kept entries and those of the session host before it
/// (`session-host*.json`, `agent-host*.json`, a `.converted` or `.tmp` one included).
fn denied_state(name: &str) -> bool {
    SECRET_FILES.contains(&name)
        || ["session-host", "agent-host"].iter().any(|host| {
            name.strip_prefix(host)
                .is_some_and(|rest| rest.contains(".json"))
        })
        || name
            .strip_prefix(DB_FILE)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('-') || rest.starts_with('.'))
}

/// `path` (links resolved) is `root` or under it.
pub(crate) fn under(path: &str, root: &str) -> bool {
    path == root
        || if root.ends_with('/') {
            path.starts_with(root)
        } else {
            path.strip_prefix(root)
                .is_some_and(|rest| rest.starts_with('/'))
        }
}

/// The text of `path`, as the checks compare it.
fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Node's `path.extname`: the last `.` of the base name and what follows, `""` when the name has none past its
/// leading dots.
fn extname(name: &str) -> &str {
    let base = name.rsplit('/').next().unwrap_or(name);
    match base.rfind('.') {
        Some(at)
            if base
                .get(..at)
                .is_some_and(|head| head.chars().any(|c| c != '.')) =>
        {
            base.get(at..).unwrap_or("")
        }
        _ => "",
    }
}

/// The base name of `path`, `""` for `/`.
fn basename(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// The picture `bytes` hold, by their first bytes; `None` for anything else.
pub fn sniff_image(bytes: &[u8]) -> Option<&'static str> {
    let starts = |sig: &[u8], at: usize| bytes.get(at..).is_some_and(|b| b.starts_with(sig));
    if starts(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a], 0) {
        return Some("image/png");
    }
    if starts(&[0xff, 0xd8, 0xff], 0) {
        return Some("image/jpeg");
    }
    if starts(&[0x47, 0x49, 0x46, 0x38], 0) {
        return Some("image/gif");
    }
    if starts(&[0x52, 0x49, 0x46, 0x46], 0) && starts(&[0x57, 0x45, 0x42, 0x50], 8) {
        return Some("image/webp");
    }
    None
}

/// The extensions overlordd serves as code; the web panel names a grammar for each.
pub const CODE_EXTENSIONS: &[&str] = &[
    "ts", "tsx", "js", "jsx", "mjs", "cjs", "py", "rs", "go", "rb", "java", "kt", "swift", "c",
    "h", "cpp", "hpp", "cs", "sh", "bash", "zsh", "fish", "toml", "yaml", "yml", "sql", "css",
    "scss", "html", "xml", "vue", "svelte", "lua", "php",
];

/// An extension's kind (with its dot, lower-cased); one not listed is binary.
fn kind_by_ext(ext: &str) -> FileKind {
    match ext {
        "" | ".csv" | ".log" | ".txt" => FileKind::Text,
        ".json" => FileKind::Json,
        ".markdown" | ".md" => FileKind::Markdown,
        _ => match ext.strip_prefix('.') {
            Some(bare) if !bare.is_empty() && CODE_EXTENSIONS.contains(&bare) => FileKind::Code,
            _ => FileKind::Binary,
        },
    }
}

/// What a file is, by its first bytes (a picture, a NUL meaning binary), then by its extension.
pub fn kind_of(name: &str, head: &[u8]) -> FileKind {
    if sniff_image(head).is_some() {
        return FileKind::Image;
    }
    let cut = head
        .get(..usize::try_from(HEAD).unwrap_or(usize::MAX))
        .unwrap_or(head);
    if cut.contains(&0) {
        return FileKind::Binary;
    }
    kind_by_ext(&extname(name).to_lowercase())
}

/// The `Content-Type` a file of `kind` is served with: never anything a browser would run.
fn mime_of(kind: FileKind, head: &[u8]) -> &'static str {
    match kind {
        FileKind::Image => sniff_image(head).unwrap_or("application/octet-stream"),
        FileKind::Json => "application/json",
        FileKind::Binary => "application/octet-stream",
        FileKind::Markdown | FileKind::Code | FileKind::Text => "text/plain; charset=utf-8",
    }
}

/// Up to `size` bytes from the start of `file`, fewer if it shrank meanwhile.
fn read_up_to(file: &File, size: u64) -> Result<Vec<u8>, FileError> {
    let len = usize::try_from(size)
        .map_err(Error::internal)
        .map_err(FileError::Failed)?;
    let mut buf = vec![0; len];
    let mut at = 0;
    while let Some(rest) = buf.get_mut(at..).filter(|rest| !rest.is_empty()) {
        let offset = u64::try_from(at)
            .map_err(Error::internal)
            .map_err(FileError::Failed)?;
        let n = file.read_at(rest, offset)?;
        if n == 0 {
            break;
        }
        at += n;
    }
    buf.truncate(at);
    Ok(buf)
}

/// How a file is read: a view for the panel, or a download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    View,
    Download,
}

/// A file read off the host; `etag` changes with the file's mtime or size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostFile {
    pub bytes: Vec<u8>,
    pub kind: FileKind,
    pub mime_type: &'static str,
    /// The file's whole size, which `bytes` is shorter than when `truncated`.
    pub size: u64,
    pub truncated: bool,
    pub etag: String,
    pub name: String,
    /// Epoch ms.
    pub mtime: i64,
}

/// A read: the file, or `Unchanged` when the browser holds it still.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostRead {
    File(HostFile),
    Unchanged,
}

/// A path the chat may link: what the session wrote, where it leads, the line it names, and what the panel will show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Resolved {
    #[schema(inline)]
    pub kind: FileKind,
    #[schema(required = true)]
    pub line: Option<u64>,
    pub path: String,
    pub resolved: String,
    pub size: u64,
}

/// An open, checked file.
struct Checked {
    file: File,
    resolved: PathBuf,
    size: u64,
    mtime: i64,
}

/// What may be read: the roots (links resolved, as [`image_roots`] gives them), and what the deny list compares
/// against (the state dir, the age identity) and `~` expands to.
#[derive(Debug, Clone)]
pub struct Readable {
    roots: Vec<String>,
    state: String,
    identity: Option<String>,
    home: PathBuf,
}

impl Readable {
    /// The production roots of [`image_roots`].
    pub fn of(db: &Db, env: &Env) -> Result<Readable, Error> {
        Readable::new(&image_roots(db, env)?, env)
    }

    /// Reads under `roots` (links resolved), denied as `env`'s state dir and age identity say.
    pub fn new(roots: &[PathBuf], env: &Env) -> Result<Readable, Error> {
        let state = StateDir::resolve(env)?.path().to_path_buf();
        let identity = identity_path(env, None)?;
        Ok(Readable {
            roots: roots.iter().map(|r| text(r)).collect(),
            state: text(&real(&state).unwrap_or(state)),
            identity: real(&identity).map(|p| text(&p)),
            home: env.home(),
        })
    }

    /// The rule that refuses `resolved` (a realpath), or `None`: a credentials directory among its components, a
    /// secret's file name, the state dir's own tokens and db, or the age identity.
    pub fn denied(&self, resolved: &Path) -> Option<String> {
        let whole = text(resolved);
        let parts: Vec<&str> = whole.split('/').collect();
        if let Some(dir) = parts.iter().find(|part| DENIED_DIRS.contains(part)) {
            return Some((*dir).to_owned());
        }
        for (a, b) in DENIED_PAIRS {
            if parts.windows(2).any(|w| w == [a, b]) {
                return Some(format!("{a}/{b}"));
            }
        }
        let name = basename(resolved);
        if denied_name(&name) {
            return Some(name);
        }
        if under(&whole, &self.state) && denied_state(&name) {
            return Some(format!("state {name}"));
        }
        if self.identity.as_deref() == Some(whole.as_str()) {
            return Some("the age identity".to_owned());
        }
        None
    }

    /// `path`, checked and opened: absolute, existing, under one of the roots once its own links are resolved, not
    /// denied, a regular file.
    fn open_checked(&self, path: &str) -> Result<Checked, FileError> {
        if !path.starts_with('/') || path.contains('\0') {
            return Err(FileError::refused(
                Refusal::Malformed,
                "the path must be absolute",
            ));
        }
        let Some(resolved) = real(Path::new(path)) else {
            return Err(FileError::refused(Refusal::Missing, "no such file"));
        };
        let whole = text(&resolved);
        if !self.roots.iter().any(|root| under(&whole, root)) {
            return Err(FileError::refused(
                Refusal::Forbidden,
                "outside the readable roots",
            ));
        }
        if let Some(rule) = self.denied(&resolved) {
            return Err(FileError::refused(
                Refusal::Forbidden,
                format!("denied: {rule}"),
            ));
        }
        // One descriptor from here on: what is checked is what is read, whatever happens to the path meanwhile.
        // Opened non-blocking, so a FIFO under a root is refused below instead of holding the read forever; and
        // without following a link, so a file swapped for one since `realpath` is refused rather than followed out of
        // the roots.
        let fd = rustix::fs::open(
            &resolved,
            OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            rustix::fs::Mode::empty(),
        )
        .map_err(|_| {
            FileError::refused(Refusal::Forbidden, "changed while it was being checked")
        })?;
        let file = File::from(fd);
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(FileError::refused(
                StatusCode::FORBIDDEN,
                "not a regular file",
            ));
        }
        Ok(Checked {
            file,
            resolved,
            size: meta.len(),
            mtime: meta.mtime() * 1000 + meta.mtime_nsec() / 1_000_000,
        })
    }

    /// The file at `path`, if it may be served. A view reads a picture whole (up to [`IMAGE_CAP`]), a binary not at all
    /// (the panel shows only its download), and anything else up to [`VIEW_CAP`], marking it `truncated`; a download
    /// reads it whole, up to [`DOWNLOAD_CAP`].
    /// [`HostRead::Unchanged`] when `known` is its etag still: the browser holds it, nothing more is read.
    pub fn read(&self, path: &str, mode: Mode, known: Option<&str>) -> Result<HostRead, FileError> {
        let Checked {
            file,
            resolved,
            size,
            mtime,
        } = self.open_checked(path)?;
        let etag = format!("\"{mtime}-{size}\"");
        if known == Some(etag.as_str()) {
            return Ok(HostRead::Unchanged);
        }
        let name = text(&resolved);
        let head = read_up_to(&file, size.min(HEAD))?;
        let kind = kind_of(&name, &head);
        within_cap(mode, kind, size)?;
        let (wanted, truncated) = extent(mode, kind, size);
        let bytes = read_up_to(&file, wanted)?;
        Ok(HostRead::File(HostFile {
            bytes,
            etag,
            kind,
            mime_type: mime_of(kind, &head),
            mtime,
            name: basename(&resolved),
            size,
            truncated,
        }))
    }

    /// `raw` made absolute: `~/…` from the home, a relative path from `base`.
    fn absolute(&self, raw: &str, base: &Path) -> PathBuf {
        if raw == "~" || raw.starts_with("~/") {
            return resolve_lexical(
                &self.home,
                Path::new(raw.get(1..).unwrap_or("").trim_start_matches('/')),
            );
        }
        resolve_lexical(base, Path::new(raw))
    }

    /// One candidate, checked as a read would check it; `None` when it may not be read.
    fn resolve_one(&self, raw: &str, base: &Path) -> Result<Option<Resolved>, FileError> {
        let whole = self.absolute(raw, base);
        // A file whose own name ends in `:42` is that file; only a path that does not exist as written loses its
        // suffix.
        let (abs, line) = match line_of(raw) {
            Some((file, line)) if real(&whole).is_none() => (self.absolute(file, base), Some(line)),
            _ => (whole, None),
        };
        match self.open_checked(&text(&abs)) {
            Ok(Checked {
                file,
                resolved,
                size,
                ..
            }) => {
                let head = read_up_to(&file, size.min(HEAD))?;
                let name = text(&resolved);
                Ok(Some(Resolved {
                    kind: kind_of(&name, &head),
                    line,
                    path: raw.to_owned(),
                    resolved: name,
                    size,
                }))
            }
            Err(FileError::Refused { .. }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// The paths of `paths` (at most [`RESOLVE_MAX`]) that may be read, relative ones against `base`; the others
    /// left out.
    pub fn resolve(&self, paths: &[String], base: &Path) -> Result<Vec<Resolved>, FileError> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for raw in paths
            .iter()
            .filter(|raw| seen.insert(raw.as_str()))
            .take(RESOLVE_MAX)
        {
            if raw.contains('\0') {
                continue;
            }
            if let Some(hit) = self.resolve_one(raw, base)? {
                out.push(hit);
            }
        }
        Ok(out)
    }
}

/// Refused past the cap of what is read whole: a download (up to [`DOWNLOAD_CAP`]), a picture's view (up to
/// [`IMAGE_CAP`]).
fn within_cap(mode: Mode, kind: FileKind, size: u64) -> Result<(), FileError> {
    let cap = if mode == Mode::Download {
        DOWNLOAD_CAP
    } else {
        IMAGE_CAP
    };
    if (mode == Mode::Download || kind == FileKind::Image) && size > cap {
        return Err(FileError::refused(
            Refusal::TooLarge,
            format!("over {} MiB", cap / MIB),
        ));
    }
    Ok(())
}

/// How many of a file's `size` bytes `mode` reads, and whether a view stops short of its end (`truncated`): a download
/// or a picture whole, a binary's view nothing, any other view up to [`VIEW_CAP`].
fn extent(mode: Mode, kind: FileKind, size: u64) -> (u64, bool) {
    let wanted = match (mode, kind) {
        (Mode::Download, _) | (Mode::View, FileKind::Image) => size,
        (Mode::View, FileKind::Binary) => 0,
        (Mode::View, _) => size.min(VIEW_CAP),
    };
    (
        wanted,
        mode == Mode::View && kind != FileKind::Binary && wanted < size,
    )
}

/// `raw` split into a path and a `:line[:col]` suffix, the column dropped; `None` when it names no line
/// (TS `/^(.*?):(\d+)(?::\d+)?$/u`, an empty path naming none).
fn line_of(raw: &str) -> Option<(&str, u64)> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    for (at, _) in raw.match_indices(':') {
        let (file, rest) = (raw.get(..at)?, raw.get(at + 1..)?);
        if file.contains(['\n', '\r', '\u{2028}', '\u{2029}']) {
            return None;
        }
        let line = match rest.split_once(':') {
            Some((line, col)) if digits(line) && digits(col) => line,
            None if digits(rest) => rest,
            _ => continue,
        };
        if file.is_empty() {
            return None;
        }
        return line.parse().ok().map(|line| (file, line));
    }
    None
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use super::*;

    #[test]
    fn a_line_suffix_is_split_off_the_path() {
        assert_eq!(line_of("src/a.ts:2"), Some(("src/a.ts", 2)));
        assert_eq!(line_of("/w/a.ts:3:9"), Some(("/w/a.ts", 3)));
        assert_eq!(line_of("a:b:4"), Some(("a:b", 4)));
        assert_eq!(line_of(":12"), None);
        assert_eq!(line_of("a.ts:x"), None);
        assert_eq!(line_of("a.ts"), None);
    }

    #[test]
    fn extname_is_nodes() {
        assert_eq!(extname("/w/a.MD"), ".MD");
        assert_eq!(extname("/w/.env"), "");
        assert_eq!(extname("/w/.env.local"), ".local");
        assert_eq!(extname("Makefile"), "");
        assert_eq!(extname("a."), ".");
    }

    #[test]
    fn climbs_stop_at_the_root() {
        assert_eq!(
            resolve_lexical(Path::new("/a/b"), Path::new("../../../../etc/./hosts")),
            PathBuf::from("/etc/hosts")
        );
        assert_eq!(
            resolve_lexical(Path::new("/a"), Path::new("/x/y/../z")),
            PathBuf::from("/x/z")
        );
    }
}
