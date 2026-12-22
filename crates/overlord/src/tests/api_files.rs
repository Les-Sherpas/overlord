//! Files off the host for the chat's side panel: only under a root once links are resolved,
//! never a denied file (keys, tokens, overlord's db), capped, typed so nothing runs in the browser, and only to the user's
//! session.
//!
//! Left out: "is matched by a panel language for every code extension" (it checks the web bundle's grammar table,
//! `packages/core/src/files/highlight/languages.ts`, which is TypeScript and stays there).

use crate::tests::api_support;

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use crate::api::ApiError;
use crate::api::files::{
    CODE_EXTENSIONS, DOWNLOAD_CAP, FileError, FileKind, HostFile, HostRead, IMAGE_CAP, Mode,
    RESOLVE_MAX, Readable, Resolved, VIEW_CAP, kind_of,
};
use api_support::{As, FakeBackend, Fixture, KEY, T0, app, running, send, sign_in};
use axum::http::{Method, StatusCode};
use base64::Engine as _;
use overlord_core::Env;
use overlord_node_proto::session::SessionStatus;
use overlord_testkit::World;
use serde_json::json;

const PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
const MIB: u64 = 1024 * 1024;

fn png() -> Vec<u8> {
    base64::engine::general_purpose::STANDARD
        .decode(PNG_B64)
        .unwrap()
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// A world, and a root and an outside dir in its temp dir, links resolved as `image_roots` gives them.
struct Host {
    world: World,
    root: PathBuf,
    outside: PathBuf,
}

impl Host {
    fn new() -> Host {
        let world = World::new();
        fs::create_dir_all(world.state_dir()).unwrap();
        let root = world.root().join("root");
        let outside = world.root().join("outside");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let root = fs::canonicalize(root).unwrap();
        let outside = fs::canonicalize(outside).unwrap();
        Host {
            world,
            root,
            outside,
        }
    }

    fn env(&self) -> &Env {
        &self.world.env
    }

    fn readable(&self, roots: &[&Path]) -> Readable {
        let roots: Vec<PathBuf> = roots.iter().map(|r| r.to_path_buf()).collect();
        Readable::new(&roots, self.env()).unwrap()
    }
}

/// What a read refuses `path` with: the status and the reason.
fn refusal(readable: &Readable, path: &Path, mode: Mode) -> (StatusCode, String) {
    match readable.read(&text(path), mode, None) {
        Err(e @ FileError::Refused { .. }) => match ApiError::from(e) {
            ApiError::Http(status, reason) => (status, reason),
            other => panic!("{}: {other:?}", path.display()),
        },
        Err(FileError::Failed(e)) => panic!("{}: {e:?}", path.display()),
        Ok(_) => panic!("{} was served", path.display()),
    }
}

/// The file a read serves at `path`; a first read, so never unchanged.
fn served(readable: &Readable, path: &Path, mode: Mode) -> HostFile {
    match readable.read(&text(path), mode, None).unwrap() {
        HostRead::File(file) => file,
        HostRead::Unchanged => panic!("{} read as unchanged with no etag given", path.display()),
    }
}

fn reading_host() -> Host {
    let host = Host::new();
    let root = &host.root;
    fs::create_dir(root.join("a")).unwrap();
    fs::create_dir(root.join(".ssh")).unwrap();
    fs::write(root.join("shot.png"), png()).unwrap();
    fs::write(root.join("notes.md"), "# Notes\n\nhello\n").unwrap();
    fs::write(root.join("code.ts"), "export const x = 1;\n").unwrap();
    fs::write(root.join(".ssh").join("config"), "Host *\n").unwrap();
    fs::write(host.outside.join("secret.md"), "nope\n").unwrap();
    host
}

#[test]
fn reads_a_file_under_a_root_with_its_kind_and_type_then_nothing_for_its_own_etag() {
    let host = reading_host();
    let readable = host.readable(&[&host.root]);
    let notes = host.root.join("notes.md");
    let md = served(&readable, &notes, Mode::View);
    assert_eq!(
        (md.kind, md.mime_type, md.truncated, md.name.as_str()),
        (
            FileKind::Markdown,
            "text/plain; charset=utf-8",
            false,
            "notes.md"
        )
    );
    assert_eq!(md.bytes, b"# Notes\n\nhello\n");
    assert_eq!(
        readable
            .read(&text(&notes), Mode::View, Some(&md.etag))
            .unwrap(),
        HostRead::Unchanged
    );
    assert_eq!(
        served(&readable, &host.root.join("shot.png"), Mode::View).mime_type,
        "image/png"
    );
}

#[test]
fn refuses_a_climb_out_of_the_root_and_a_link_under_it_that_points_outside() {
    let host = reading_host();
    let readable = host.readable(&[&host.root]);
    // Written out, not joined: the `..` reach the read as a request would send them.
    let outside_name = host.outside.file_name().unwrap().to_string_lossy();
    let climb = format!("{}/a/../../{outside_name}/secret.md", host.root.display());
    assert_eq!(
        refusal(&readable, Path::new(&climb), Mode::View),
        (StatusCode::FORBIDDEN, "outside the readable roots".into())
    );
    symlink(host.outside.join("secret.md"), host.root.join("link.md")).unwrap();
    assert_eq!(
        refusal(&readable, &host.root.join("link.md"), Mode::View),
        (StatusCode::FORBIDDEN, "outside the readable roots".into())
    );
}

#[test]
fn refuses_every_denied_file_under_a_root_and_says_which_rule() {
    let host = reading_host();
    let readable = host.readable(&[&host.root]);
    for name in [
        ".env",
        ".env.local",
        "server.pem",
        "tls.key",
        "cert.p12",
        "id_ed25519",
        "id_rsa",
        "secrets.sops.yaml",
        "secrets.prod.yaml",
        ".netrc",
        ".npmrc",
        ".pypirc",
    ] {
        fs::write(host.root.join(name), "secret\n").unwrap();
        assert_eq!(
            refusal(&readable, &host.root.join(name), Mode::View),
            (StatusCode::FORBIDDEN, format!("denied: {name}"))
        );
    }
    assert_eq!(
        refusal(
            &readable,
            &host.root.join(".ssh").join("config"),
            Mode::View
        ),
        (StatusCode::FORBIDDEN, "denied: .ssh".into())
    );
    // Their public halves and look-alikes are ordinary files.
    fs::write(host.root.join("id_ed25519.pub"), "ssh-ed25519 AAAA\n").unwrap();
    fs::write(host.root.join("id_map.ts"), "export {};\n").unwrap();
    assert_eq!(
        served(&readable, &host.root.join("id_ed25519.pub"), Mode::View).name,
        "id_ed25519.pub"
    );
    assert_eq!(
        served(&readable, &host.root.join("id_map.ts"), Mode::View).kind,
        FileKind::Code
    );
}

#[test]
fn refuses_the_state_dirs_tokens_and_db_and_a_link_to_them_from_under_a_root() {
    let host = reading_host();
    // Their names anywhere under the state dir are denied: a throwaway folder there.
    let state = fs::canonicalize(host.world.state_dir()).unwrap();
    let own = state.join("files-deny");
    fs::create_dir(&own).unwrap();
    let readable = host.readable(&[&state]);
    for name in [
        "api-token",
        "mimic-key",
        "state.db",
        "state.db-wal",
        "state.db-shm",
        "state.db-waiters",
        "agent-host.json",
        "agent-host.v2.json",
        "agent-host.v2.json.converted",
        "session-host.json",
    ] {
        fs::write(own.join(name), "secret\n").unwrap();
        assert_eq!(
            readable.denied(&own.join(name)),
            Some(format!("state {name}"))
        );
        assert_eq!(
            refusal(&readable, &own.join(name), Mode::View),
            (StatusCode::FORBIDDEN, format!("denied: state {name}"))
        );
    }
    symlink(own.join("api-token"), host.root.join("token.txt")).unwrap();
    let both = host.readable(&[&host.root, &state]);
    assert_eq!(
        refusal(&both, &host.root.join("token.txt"), Mode::View),
        (StatusCode::FORBIDDEN, "denied: state api-token".into())
    );
}

#[test]
fn views_a_binary_with_no_bytes_its_kind_and_size_said_and_downloads_it_whole() {
    let host = reading_host();
    let readable = host.readable(&[&host.root]);
    let blob = host.root.join("blob.bin");
    fs::write(&blob, [1_u8, 0, 2, 3]).unwrap();
    let view = served(&readable, &blob, Mode::View);
    assert_eq!(
        (view.kind, view.bytes.len(), view.size, view.truncated),
        (FileKind::Binary, 0, 4, false)
    );
    assert_eq!(served(&readable, &blob, Mode::Download).bytes, [1, 0, 2, 3]);
    fs::File::options()
        .write(true)
        .open(&blob)
        .unwrap()
        .set_len(VIEW_CAP + 1)
        .unwrap();
    let big = served(&readable, &blob, Mode::View);
    assert_eq!(
        (big.bytes.len(), big.size, big.truncated),
        (0, VIEW_CAP + 1, false)
    );
}

#[test]
fn caps_a_view_at_2_mib_and_says_so_a_download_is_whole_a_picture_capped_at_20_mib() {
    let host = reading_host();
    let readable = host.readable(&[&host.root]);
    let log = host.root.join("big.log");
    fs::write(&log, vec![b'a'; usize::try_from(VIEW_CAP + MIB).unwrap()]).unwrap();
    let view = served(&readable, &log, Mode::View);
    assert_eq!(
        (
            u64::try_from(view.bytes.len()).unwrap(),
            view.size,
            view.truncated
        ),
        (VIEW_CAP, VIEW_CAP + MIB, true)
    );
    let whole = served(&readable, &log, Mode::Download);
    assert_eq!(
        (u64::try_from(whole.bytes.len()).unwrap(), whole.truncated),
        (VIEW_CAP + MIB, false)
    );
    let huge = host.root.join("huge.log");
    fs::write(&huge, "x").unwrap();
    fs::File::options()
        .write(true)
        .open(&huge)
        .unwrap()
        .set_len(DOWNLOAD_CAP + 1)
        .unwrap();
    assert_eq!(
        refusal(&readable, &huge, Mode::Download),
        (StatusCode::PAYLOAD_TOO_LARGE, "over 200 MiB".into())
    );
    let pic = host.root.join("big.png");
    fs::write(&pic, png()).unwrap();
    fs::File::options()
        .write(true)
        .open(&pic)
        .unwrap()
        .set_len(IMAGE_CAP + 1)
        .unwrap();
    assert_eq!(
        refusal(&readable, &pic, Mode::View),
        (StatusCode::PAYLOAD_TOO_LARGE, "over 20 MiB".into())
    );
}

#[test]
fn kind_of_tells_a_picture_and_binary_by_bytes_the_rest_by_extension() {
    let png = png();
    let text = b"hello\n";
    let cases: [(&str, &[u8], FileKind); 11] = [
        ("a.png", &png, FileKind::Image),
        ("a.txt", &png, FileKind::Image),
        ("a.bin", &[1, 0, 2], FileKind::Binary),
        ("a.md", text, FileKind::Markdown),
        ("a.MARKDOWN", text, FileKind::Markdown),
        ("a.json", text, FileKind::Json),
        ("a.ts", text, FileKind::Code),
        ("a.yaml", text, FileKind::Code),
        ("a.log", text, FileKind::Text),
        ("Makefile", text, FileKind::Text),
        ("a.docx", text, FileKind::Binary),
    ];
    for (name, head, kind) in cases {
        assert_eq!(kind_of(name, head), kind, "{name}");
    }
    assert!(CODE_EXTENSIONS.len() > 30);
}

fn resolving_host() -> Host {
    let host = Host::new();
    let root = &host.root;
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("src").join("a.ts"), "1\n2\n3\n").unwrap();
    fs::write(root.join("README.md"), "# r\n").unwrap();
    fs::write(root.join(".env"), "SECRET=1\n").unwrap();
    fs::write(root.join("odd:7"), "a file named with a colon\n").unwrap();
    host
}

fn hit(kind: FileKind, line: Option<u64>, path: &str, resolved: &Path, size: u64) -> Resolved {
    Resolved {
        kind,
        line,
        path: path.to_owned(),
        resolved: text(resolved),
        size,
    }
}

#[test]
fn resolves_relative_paths_against_the_base_with_a_line_and_leaves_the_unreadable_out() {
    let host = resolving_host();
    let root = &host.root;
    let readable = host.readable(&[root]);
    let absolute = format!("{}/src/a.ts:3:9", root.display());
    let paths: Vec<String> = [
        "src/a.ts:2",
        "./README.md",
        &absolute,
        "missing.md",
        ".env",
        "/etc/hosts",
        "odd:7",
    ]
    .iter()
    .map(|p| (*p).to_owned())
    .collect();
    let a_ts = root.join("src").join("a.ts");
    assert_eq!(
        readable.resolve(&paths, root).unwrap(),
        vec![
            hit(FileKind::Code, Some(2), "src/a.ts:2", &a_ts, 6),
            hit(
                FileKind::Markdown,
                None,
                "./README.md",
                &root.join("README.md"),
                4
            ),
            hit(FileKind::Code, Some(3), &absolute, &a_ts, 6),
            // A file whose own name ends in `:7` is that file, not line 7 of `odd`.
            hit(FileKind::Text, None, "odd:7", &root.join("odd:7"), 26),
        ]
    );
}

#[test]
fn reads_tilde_from_the_home_and_checks_at_most_the_cap() {
    let host = resolving_host();
    let home = host.world.root().join("home");
    fs::create_dir_all(&home).unwrap();
    let at_home = host.readable(&[&fs::canonicalize(&home).unwrap()]);
    assert_eq!(
        at_home
            .resolve(&["~/no-such-file-here.md".to_owned()], &host.root)
            .unwrap(),
        vec![]
    );
    let readable = host.readable(&[&host.root]);
    let mut many: Vec<String> = vec!["src/a.ts".to_owned(); RESOLVE_MAX + 5];
    many.push("README.md".to_owned());
    let got: Vec<String> = readable
        .resolve(&many, &host.root)
        .unwrap()
        .into_iter()
        .map(|r| r.path)
        .collect();
    assert_eq!(got, ["src/a.ts", "README.md"]);
}

/// The routes' world: Ann runs in a test dir under the state dir (one of the roots); the user signed in.
struct Routes {
    /// Holds the world's temp dir for the test's length.
    _fixture: Fixture,
    dir: PathBuf,
    notes: PathBuf,
    browser: As,
    app: axum::Router,
}

fn routes() -> Routes {
    let mut fixture = Fixture::new();
    let dir = fs::canonicalize(fixture.world.state_dir())
        .unwrap()
        .join("files-test");
    fs::create_dir_all(&dir).unwrap();
    let notes = dir.join("notes é.md");
    fs::write(&notes, "# Notes\n").unwrap();
    fs::write(dir.join(".env"), "SECRET=1\n").unwrap();
    fixture.rpc = FakeBackend::with(&[(
        "Ann",
        SessionStatus {
            cwd: Some(text(&dir)),
            ..running("s-ann")
        },
    )]);
    let session = sign_in(&fixture.open_db(), T0);
    let mut deps = fixture.deps();
    deps.web = Some(Fixture::web());
    Routes {
        _fixture: fixture,
        dir,
        notes,
        browser: As::Session(session),
        app: app(deps),
    }
}

/// `encodeURIComponent`.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

async fn read(r: &Routes, path: &str, who: &As, download: bool) -> api_support::Answer {
    let uri = format!(
        "/api/files/read?path={}{}",
        encode(path),
        if download { "&download=1" } else { "" }
    );
    send(&r.app, Method::GET, &uri, who, None).await
}

#[tokio::test]
async fn answers_the_users_browser_with_the_file_typed_and_sandboxed_then_304_on_its_etag() {
    let r = routes();
    let res = read(&r, &text(&r.notes), &r.browser, false).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(
        res.header("content-type"),
        Some("text/plain; charset=utf-8")
    );
    assert_eq!(res.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(res.header("content-security-policy"), Some("sandbox"));
    assert_eq!(res.header("x-overlord-kind"), Some("markdown"));
    assert_eq!(res.header("x-overlord-size"), Some("8"));
    assert_eq!(res.header("x-overlord-truncated"), Some("0"));
    assert_eq!(res.header("content-disposition"), None);
    assert_eq!(res.text, "# Notes\n");
    let etag = res.header("etag").unwrap().to_owned();
    let uri = format!("/api/files/read?path={}", encode(&text(&r.notes)));
    let mut req = axum::http::Request::builder()
        .method(Method::GET)
        .uri(uri)
        .header("if-none-match", etag.as_str());
    if let As::Session(s) = &r.browser {
        req = req
            .header("cookie", s.cookie.as_str())
            .header("origin", api_support::ORIGIN)
            .header("x-overlord-csrf", s.csrf.as_str());
    }
    let mut req = req.body(axum::body::Body::empty()).unwrap();
    req.extensions_mut()
        .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            50_000,
        ))));
    let again = tower::ServiceExt::oneshot(r.app.clone(), req)
        .await
        .unwrap();
    assert_eq!(again.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(
        again.headers().get("etag").and_then(|v| v.to_str().ok()),
        Some(etag.as_str())
    );
}

#[tokio::test]
async fn sends_a_download_as_an_attachment_named_after_the_file() {
    let r = routes();
    let res = read(&r, &text(&r.notes), &r.browser, true).await;
    assert_eq!(
        res.header("content-disposition"),
        Some("attachment; filename*=UTF-8''notes%20%C3%A9.md")
    );
    assert_eq!(res.text, "# Notes\n");
}

#[tokio::test]
async fn a_preview_advertises_the_size_limit_enforced_by_downloads() {
    let r = routes();
    let path = r.dir.join("large.bin");
    fs::File::create(&path)
        .unwrap()
        .set_len(DOWNLOAD_CAP + 1)
        .unwrap();
    let path = text(&path);
    let preview = read(&r, &path, &r.browser, false).await;
    assert_eq!(preview.status, StatusCode::OK);
    let limit: u64 = preview
        .header("x-overlord-download-limit")
        .unwrap()
        .parse()
        .unwrap();
    let size: u64 = preview.header("x-overlord-size").unwrap().parse().unwrap();
    assert_eq!((limit, size), (DOWNLOAD_CAP, DOWNLOAD_CAP + 1));
    let download = read(&r, &path, &r.browser, true).await;
    assert_eq!(download.status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn refuses_403_with_the_reason_outside_every_root_a_climb_out_a_denied_file() {
    let r = routes();
    let outside = read(&r, "/etc/hosts", &r.browser, false).await;
    assert_eq!(
        (outside.status, outside.json()),
        (
            StatusCode::FORBIDDEN,
            json!({ "error": "outside the readable roots" })
        )
    );
    // Climbs past the filesystem's root whatever the state dir's depth: `..` at `/` stays there.
    let climb = format!("{}{}/etc/hosts", r.dir.display(), "/..".repeat(40));
    let climbed = read(&r, &climb, &r.browser, false).await;
    assert_eq!(
        (climbed.status, climbed.json()),
        (
            StatusCode::FORBIDDEN,
            json!({ "error": "outside the readable roots" })
        )
    );
    let env = read(&r, &text(&r.dir.join(".env")), &r.browser, false).await;
    assert_eq!(
        (env.status, env.json()),
        (StatusCode::FORBIDDEN, json!({ "error": "denied: .env" }))
    );
}

#[tokio::test]
async fn serves_a_pinned_documents_pictures_from_its_own_folder_and_still_refuses_a_climb_out() {
    let r = routes();
    let folder = r.dir.join("docs/Les-Sherpas/overlord/docs/reports/rework");
    let assets = folder.join("rework");
    fs::create_dir_all(&assets).unwrap();
    fs::write(folder.join("rework.md"), "![after](rework/after one.png)\n").unwrap();
    fs::write(assets.join("after one.png"), png()).unwrap();
    // Written out as the web resolves a document's `rework/after%20one.png` against its folder.
    let picture = read(&r, &text(&assets.join("after one.png")), &r.browser, false).await;
    assert_eq!(picture.status, StatusCode::OK, "{}", picture.text);
    assert_eq!(picture.header("x-overlord-kind"), Some("image"));
    assert_eq!(picture.header("content-type"), Some("image/png"));
    let sibling = format!("{}/../rework/rework/after one.png", folder.display());
    assert_eq!(
        read(&r, &sibling, &r.browser, false).await.status,
        StatusCode::OK
    );
    let escape = format!("{}{}/etc/hosts", assets.display(), "/..".repeat(40));
    let refused = read(&r, &escape, &r.browser, false).await;
    assert_eq!(
        (refused.status, refused.json()),
        (
            StatusCode::FORBIDDEN,
            json!({ "error": "outside the readable roots" })
        )
    );
}

#[tokio::test]
async fn answers_no_one_but_a_session_401_without_one_409_to_the_bearer() {
    let r = routes();
    let notes = text(&r.notes);
    assert_eq!(
        read(&r, &notes, &As::Nobody, false).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        read(&r, &notes, &As::Bearer, false).await.status,
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn resolves_a_sessions_paths_against_its_working_directory_the_unreadable_left_out() {
    let r = routes();
    let body =
        json!({ "session": "Ann", "paths": ["notes é.md:3", ".env", "nope.md"], "project": KEY })
            .to_string();
    let res = send(
        &r.app,
        Method::POST,
        "/api/files/resolve",
        &r.browser,
        Some(&body),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(
        res.json(),
        json!({ "files": [
            { "kind": "markdown", "line": 3, "path": "notes é.md:3", "resolved": text(&r.notes), "size": 8 }
        ] })
    );
    let bearer = send(
        &r.app,
        Method::POST,
        "/api/files/resolve",
        &As::Bearer,
        Some(&body),
    )
    .await;
    assert_eq!(bearer.status, StatusCode::CONFLICT);
}

/// `POST /api/sessions/{session}/uploads` of `body` named `name`, as `who`.
async fn upload(
    r: &Routes,
    session: &str,
    name: &str,
    who: &As,
    body: &str,
) -> api_support::Answer {
    let uri = format!(
        "/api/sessions/{session}/uploads?project={}&name={}",
        encode(KEY),
        encode(name)
    );
    send(&r.app, Method::POST, &uri, who, Some(body)).await
}

#[tokio::test]
async fn stores_an_attached_file_in_the_sessions_uploads_never_over_another_and_answers_its_path() {
    let r = routes();
    let first = upload(&r, "Ann", "clip 720p.mp4", &r.browser, "not really a video").await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.text);
    let stored = PathBuf::from(first.json()["path"].as_str().unwrap());
    assert_eq!(first.json()["size"], 18);
    assert_eq!(fs::read_to_string(&stored).unwrap(), "not really a video");
    assert!(
        stored.to_string_lossy().ends_with("-clip_720p.mp4"),
        "{}",
        stored.display()
    );
    let uploads = r.dir.parent().unwrap().join("sessions/ann/uploads");
    assert_eq!(fs::canonicalize(stored.parent().unwrap()).unwrap(), uploads);
    // The clock stands still: the same name at the same time is a second file, the first one untouched.
    let second = upload(&r, "Ann", "clip 720p.mp4", &r.browser, "another").await;
    let again = PathBuf::from(second.json()["path"].as_str().unwrap());
    assert_ne!(again, stored);
    assert_eq!(fs::read_to_string(&again).unwrap(), "another");
    assert_eq!(fs::read_to_string(&stored).unwrap(), "not really a video");
}

#[tokio::test]
async fn refuses_an_upload_to_no_session_or_from_anyone_but_the_users_browser() {
    let r = routes();
    assert_eq!(
        upload(&r, "Nobody", "a.mp4", &r.browser, "x").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        upload(&r, "Ann", "a.mp4", &As::Bearer, "x").await.status,
        StatusCode::CONFLICT
    );
    assert_eq!(
        upload(&r, "Ann", "a.mp4", &As::Nobody, "x").await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn refuses_a_file_over_100_mib_saying_what_to_do_and_stores_nothing() {
    let r = routes();
    let body = "x".repeat(crate::api::UPLOAD_BODY_MAX + 1);
    let res = upload(&r, "Ann", "huge.mov", &r.browser, &body).await;
    assert_eq!(res.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(
        res.json(),
        json!({ "error": "the file is over 100 MiB, the most a prompt attaches: cut or compress it, or give the agent its path on the host" })
    );
    assert!(
        !r.dir
            .parent()
            .unwrap()
            .join("sessions/ann/uploads")
            .exists()
    );
}

#[test]
fn an_uploads_name_is_shell_safe_its_last_segment_and_keeps_its_extension() {
    use crate::api::routes::files::upload_name;
    assert_eq!(upload_name("../../etc/passwd"), "passwd");
    assert_eq!(upload_name("C:\\clips\\a b.mp4"), "a_b.mp4");
    assert_eq!(upload_name("ma vidéo (1).mov"), "ma_vid_o__1_.mov");
    assert_eq!(upload_name(".env"), "env");
    assert_eq!(upload_name("..."), "file");
    let long = format!("{}.mp4", "a".repeat(300));
    let kept = upload_name(&long);
    assert_eq!(kept.len(), 120);
    assert!(kept.ends_with("a.mp4"));
}
