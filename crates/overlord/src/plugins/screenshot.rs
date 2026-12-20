//! `overlord plugin screenshot <dir>`: what a plugin's screens look like, as PNGs an agent can read.
//!
//! One headless Chrome per screen and scheme, pointed at a page this process serves on a loopback port: an embedded host
//! page (`templates/plugin-screenshot/`) that frames the screen exactly as the dock does (same sandbox, same CSP, same
//! kit) and plays a fake bridge host: `ready` is answered with `init` (the theme of the scheme, every declared permission
//! as granted), a `call` with an empty value or `permission_denied`. What the frame reports of its own failures, and every
//! file it asked for that was not there, come back as `errors`. The host page is served once, to the one-shot token
//! minted for that Chrome run; the folder's files are served under a capability only that page knows.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use axum::routing::{get, post};
use overlord_core::exec::{Call, Exec};
use overlord_core::{Env, Error};
use serde::Serialize;
use serde_json::{Value, json};

use super::bridge::{
    PluginBridgeToFrame, PluginFonts, PluginHostInfo, PluginScheme, PluginSurface,
    PluginThemeTokens,
};
use super::check::check_folder;
use super::frame::{contained_file, content_type, csp_for, frame_src, inject_kit, load_token};
use super::kit_theme::kit_theme;
use super::lint::OPERATION_PERMISSIONS;
use super::loader::PluginState;
use super::manifest::{PluginManifestV1, ScreenDecl, web_relative};
use super::permission::Permission;
use super::{CONTRACT_MAJOR, CONTRACT_MINOR};
use crate::digest::{base64url, random_bytes};

pub const CHROME_ID: &str = "plugins.chrome";
pub const CHROME_ENV: &str = "OVERLORD_CHROME";

const HOST_HTML: &str = include_str!("../../templates/plugin-screenshot/host.html");
const HOST_JS: &str = include_str!("../../templates/plugin-screenshot/host.js");
const FRAME_ERRORS_JS: &str = include_str!("../../templates/plugin-screenshot/frame-errors.js");

/// The kit's folder under the web build, as `frame.rs` reads it.
const KIT_DIR: &str = "plugin-kit";
/// How long one Chrome run may take before it is stopped.
const RUN_LIMIT: Duration = Duration::from_secs(90);
/// Shots older than this are removed when a new run starts.
const KEEP_SECONDS: u64 = 24 * 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Scheme {
    Light,
    Dark,
}

impl Scheme {
    pub fn name(self) -> &'static str {
        match self {
            Scheme::Light => "light",
            Scheme::Dark => "dark",
        }
    }

    /// The scheme a `--live` shot opens in before it switches to `self`.
    #[must_use]
    pub fn other(self) -> Scheme {
        match self {
            Scheme::Light => Scheme::Dark,
            Scheme::Dark => Scheme::Light,
        }
    }

    /// The schemes `--scheme` names: `light`, `dark` or `both`.
    pub fn parse(value: &str) -> Result<Vec<Scheme>, Error> {
        match value {
            "light" => Ok(vec![Scheme::Light]),
            "dark" => Ok(vec![Scheme::Dark]),
            "both" => Ok(vec![Scheme::Light, Scheme::Dark]),
            other => Err(Error::refused(format!(
                "--scheme takes light, dark or both; not {other:?}"
            ))),
        }
    }
}

// ── Finding Chrome ──────────────────────────────────────────────────────────────────────────────────────────────────

/// The programs looked up on `PATH`, in order.
const PATH_NAMES: [&str; 5] = [
    "google-chrome",
    "google-chrome-stable",
    "chromium",
    "chromium-browser",
    "chrome",
];

/// The Chrome for Testing omp downloads (`~/.omp/puppeteer/chrome/<platform>-<version>/chrome-linux64/chrome`), the
/// newest version first.
fn omp_chromes(home: &Path) -> Vec<PathBuf> {
    let root = home.join(".omp/puppeteer/chrome");
    let Ok(read) = std::fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut versions: Vec<PathBuf> = read.filter_map(Result::ok).map(|e| e.path()).collect();
    versions.sort();
    versions.reverse();
    versions
        .into_iter()
        .map(|version| version.join("chrome-linux64/chrome"))
        .collect()
}

/// A Chrome that `plugin screenshot` runs: `plugins.chrome` (`OVERLORD_CHROME`), else the one omp downloaded, else one on
/// `PATH`. The error names every place that was looked in.
pub fn find_chrome(env: &Env) -> Result<PathBuf, Error> {
    use crate::config::daemon::daemon_setting;
    use crate::doctor::host::find_program;
    let mut searched = Vec::new();
    if let Some(set) = daemon_setting(env, CHROME_ENV)? {
        return match find_program(env, &set) {
            Some(found) => Ok(found),
            None => Err(Error::refused(format!(
                "{CHROME_ID} ({CHROME_ENV}) names {set}, which is not an executable"
            ))),
        };
    }
    searched.push(format!("{CHROME_ID} / {CHROME_ENV}: not set"));
    let omp = omp_chromes(&env.home());
    for candidate in &omp {
        if let Some(found) = find_program(env, &candidate.to_string_lossy()) {
            return Ok(found);
        }
    }
    searched.push(format!(
        "{}: no Chrome there",
        env.home().join(".omp/puppeteer/chrome").display()
    ));
    for name in PATH_NAMES {
        if let Some(found) = find_program(env, name) {
            return Ok(found);
        }
    }
    searched.push(format!("PATH: none of {}", PATH_NAMES.join(", ")));
    Err(Error::refused(format!(
        "no Chrome to take the screenshot with. Looked in: {}. Install Chrome or Chromium, or name one with \
         `overlord config set {CHROME_ID} /path/to/chrome` (or {CHROME_ENV}); on a server the docker `chrome` profile \
         runs one.",
        searched.join("; ")
    )))
}

// ── The page Chrome loads ───────────────────────────────────────────────────────────────────────────────────────────

/// What one Chrome run is served: the folder's files under `cap`, and the host page under `token`.
struct Shot {
    token: String,
    cap: String,
    web_dir: PathBuf,
    origins: Vec<String>,
    kit_dir: PathBuf,
    config: Value,
    host_served: AtomicBool,
    ready: AtomicBool,
    errors: Mutex<Vec<String>>,
}

impl Shot {
    fn note(&self, message: String) {
        let mut errors = self.errors.lock().unwrap_or_else(PoisonError::into_inner);
        if !errors.contains(&message) {
            errors.push(message);
        }
    }
}

fn not_found() -> Response {
    StatusCode::NOT_FOUND.into_response()
}

fn served(body: Vec<u8>, content_type: &'static str, csp: Option<String>) -> Response {
    let mut response = Response::new(Body::from(body));
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if let Some(csp) = csp.and_then(|csp| HeaderValue::from_str(&csp).ok()) {
        headers.insert(header::CONTENT_SECURITY_POLICY, csp);
    }
    response
}

async fn host_asset(
    State(shot): State<Arc<Shot>>,
    UrlPath((token, name)): UrlPath<(String, String)>,
) -> Response {
    if token != shot.token {
        return not_found();
    }
    match name.as_str() {
        "host.html" if shot.host_served.swap(true, Ordering::SeqCst) => not_found(),
        "host.html" => served(
            HOST_HTML.as_bytes().to_vec(),
            "text/html; charset=utf-8",
            None,
        ),
        "host.js" => served(
            HOST_JS.as_bytes().to_vec(),
            "text/javascript; charset=utf-8",
            None,
        ),
        "config.json" => served(
            shot.config.to_string().into_bytes(),
            "application/json",
            None,
        ),
        _ => not_found(),
    }
}

async fn host_report(
    State(shot): State<Arc<Shot>>,
    UrlPath(token): UrlPath<String>,
    body: String,
) -> Response {
    if token != shot.token {
        return not_found();
    }
    let said: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    let message = said
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match said.get("kind").and_then(Value::as_str) {
        Some("ready") => shot.ready.store(true, Ordering::SeqCst),
        Some("frame") if !message.is_empty() => shot.note(message.to_owned()),
        _ => {}
    }
    StatusCode::NO_CONTENT.into_response()
}

async fn frame_file(
    State(shot): State<Arc<Shot>>,
    UrlPath((cap, rest)): UrlPath<(String, String)>,
) -> Response {
    if cap != shot.cap {
        return not_found();
    }
    if let Some(name) = rest.strip_prefix("_overlord/") {
        if name == "shot-errors.js" {
            return served(
                FRAME_ERRORS_JS.as_bytes().to_vec(),
                "text/javascript; charset=utf-8",
                Some(csp_for(&[])),
            );
        }
        let file = Some(name)
            .filter(|name| !name.contains('/'))
            .and_then(|name| contained_file(&shot.kit_dir, name));
        let Some(file) = file else {
            shot.note(format!(
                "the kit file {name} is not in the web build's {KIT_DIR}/"
            ));
            return not_found();
        };
        return match tokio::fs::read(&file).await {
            Ok(bytes) => served(bytes, content_type(&file), Some(csp_for(&[]))),
            Err(_) => not_found(),
        };
    }
    let Some(file) = contained_file(&shot.web_dir, &rest) else {
        shot.note(format!(
            "the screen asked for web/{rest}, which is not a file there"
        ));
        return not_found();
    };
    let Ok(bytes) = tokio::fs::read(&file).await else {
        return not_found();
    };
    let csp = csp_for(&shot.origins);
    let kind = content_type(&file);
    if !kind.starts_with("text/html") {
        return served(bytes, kind, Some(csp));
    }
    let Ok(page) = String::from_utf8(bytes) else {
        return StatusCode::BAD_GATEWAY.into_response();
    };
    let page = inject_kit(&page, &shot.cap);
    let stylesheet = format!(
        "<link rel=\"stylesheet\" href=\"/plugins/v/{}/_overlord/plugin.css\">",
        shot.cap
    );
    let reporter = format!(
        "<script src=\"/plugins/v/{}/_overlord/shot-errors.js\"></script>",
        shot.cap
    );
    let page = page.replacen(&stylesheet, &format!("{reporter}{stylesheet}"), 1);
    served(page.into_bytes(), kind, Some(csp))
}

fn router(shot: Arc<Shot>) -> Router {
    Router::new()
        .route("/shot/{token}/report", post(host_report))
        .route("/shot/{token}/{name}", get(host_asset))
        .route("/plugins/v/{cap}/{*rest}", get(frame_file))
        .with_state(shot)
}

// ── What the host tells the frame ───────────────────────────────────────────────────────────────────────────────────

fn theme_of(scheme: Scheme) -> PluginThemeTokens {
    let theme = kit_theme();
    let (scheme, colours) = match scheme {
        Scheme::Light => (PluginScheme::Light, &theme.light),
        Scheme::Dark => (PluginScheme::Dark, &theme.dark),
    };
    PluginThemeTokens {
        scheme,
        colours: colours.clone(),
        fonts: PluginFonts {
            sans: theme.sans.clone(),
            mono: theme.mono.clone(),
        },
        text_scale: Some(1.into()),
    }
}

fn init_frame(
    manifest: &PluginManifestV1,
    plugin: &str,
    version: &str,
    screen: &ScreenDecl,
    scheme: Scheme,
) -> PluginBridgeToFrame {
    PluginBridgeToFrame::Init {
        v: 1,
        host: PluginHostInfo {
            overlord_version: env!("CARGO_PKG_VERSION").to_owned(),
            contract: super::manifest::ContractVersion {
                major: CONTRACT_MAJOR,
                minor: CONTRACT_MINOR,
            },
        },
        plugin: super::bridge::PluginContext {
            id: plugin.to_owned(),
            screen: screen.id.clone(),
            version: version.to_owned(),
            workspace: super::bridge::PluginWorkspace {
                name: "Screenshot".to_owned(),
            },
        },
        theme: theme_of(scheme),
        surface: PluginSurface::Tab,
        grants: manifest
            .permissions
            .iter()
            .map(|p| p.kind().as_str().to_owned())
            .collect(),
        permissions: manifest.permissions.clone(),
    }
}

fn network_origins(permissions: &[Permission]) -> Vec<String> {
    permissions
        .iter()
        .flat_map(|p| match p {
            Permission::Network { origins } => origins.clone(),
            _ => Vec::new(),
        })
        .collect()
}

// ── Running Chrome ──────────────────────────────────────────────────────────────────────────────────────────────────

/// Everything a capture needs besides the folder: where Chrome is, where the kit is, where the PNGs go.
#[derive(Debug)]
pub struct Rig {
    pub exec: Arc<dyn Exec>,
    pub chrome: PathBuf,
    /// The web build's `plugin-kit/` folder.
    pub kit_dir: PathBuf,
    pub out_dir: PathBuf,
    /// Chrome's sandbox cannot start as root.
    pub no_sandbox: bool,
    /// Names the PNGs, so a second run never reads the first's.
    pub stamp: String,
    /// What the fake host answers each operation the plugin may call, by operation name; an operation not here
    /// answers empty (`[]` for a `.list`, else `null`).
    pub answers: serde_json::Map<String, Value>,
    /// `--live`: each shot opens in the other scheme, then the host posts a `theme` frame of its own scheme once the
    /// screen is up, as the dock does on a theme switch; the PNG shows what the screen redrew without a reload.
    pub live: bool,
}

/// The web build's kit folder, as `frame.rs` serves it.
pub fn kit_dir(env: &Env) -> Result<PathBuf, Error> {
    let dist = crate::api::static_files::web_dist(env).ok_or_else(|| {
        Error::refused(
            "no web build to take the kit from (plugin.css and the bridge script): set OVERLORD_WEB_DIST to a built web/dist"
                .to_owned(),
        )
    })?;
    let kit = dist.join(KIT_DIR);
    if kit.join("plugin-bridge.js").is_file() {
        Ok(kit)
    } else {
        Err(Error::refused(format!(
            "{} has no {KIT_DIR}/plugin-bridge.js: build the web app (`bun run build` in web/)",
            dist.display()
        )))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ShotFile {
    pub screen: String,
    pub scheme: Scheme,
    /// Opened in the other scheme and switched to `scheme` live (`--live`).
    pub live: bool,
    pub path: String,
    pub rendered: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ShotReport {
    pub dir: String,
    pub name: String,
    /// Every shot has its PNG.
    pub rendered: bool,
    pub shots: Vec<ShotFile>,
    /// What went wrong, in the frame and in Chrome; not empty with `rendered` when the screen failed on the way.
    pub errors: Vec<String>,
}

fn plain(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// The arguments of one Chrome run: `out` is the PNG, `profile` a folder of its own, `url` the host page.
pub fn chrome_args(
    chrome: &Path,
    out: &Path,
    profile: &Path,
    url: &str,
    (width, height): (u32, u32),
    no_sandbox: bool,
) -> Vec<String> {
    let mut argv = vec![
        chrome.to_string_lossy().into_owned(),
        "--headless=new".to_owned(),
        "--disable-gpu".to_owned(),
        "--hide-scrollbars".to_owned(),
        format!("--window-size={width},{height}"),
        format!("--screenshot={}", out.display()),
        "--virtual-time-budget=4000".to_owned(),
        format!("--user-data-dir={}", profile.display()),
    ];
    if no_sandbox {
        argv.push("--no-sandbox".to_owned());
    }
    argv.push(url.to_owned());
    argv
}

fn prune(dir: &Path) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|at| at.elapsed().ok())
            .is_some_and(|age| age.as_secs() > KEEP_SECONDS);
        if old && entry.path().extension().is_some_and(|e| e == "png") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

struct One<'a> {
    rig: &'a Rig,
    root: &'a Path,
    manifest: &'a PluginManifestV1,
    plugin: &'a str,
    version: &'a str,
    size: (u32, u32),
}

impl One<'_> {
    async fn take(
        &self,
        screen: &ScreenDecl,
        scheme: Scheme,
        errors: &mut Vec<String>,
    ) -> Result<ShotFile, Error> {
        let entry = web_relative(&screen.entry).ok_or_else(|| {
            Error::refused(format!("screen entry {} is not inside web/", screen.entry))
        })?;
        let cap = base64url(&random_bytes(32)?);
        let token = base64url(&random_bytes(16)?);
        let loaded = load_token()?;
        let operations: serde_json::Map<String, Value> = OPERATION_PERMISSIONS
            .iter()
            .map(|(op, needed)| ((*op).to_owned(), json!(needed)))
            .collect();
        let opened = if self.rig.live {
            scheme.other()
        } else {
            scheme
        };
        let init = init_frame(self.manifest, self.plugin, self.version, screen, opened);
        let switch = if self.rig.live {
            json!(PluginBridgeToFrame::Theme {
                theme: theme_of(scheme),
                v: 1,
            })
        } else {
            Value::Null
        };
        let shot = Arc::new(Shot {
            token: token.clone(),
            cap: cap.clone(),
            web_dir: self.root.join("web"),
            origins: network_origins(&self.manifest.permissions),
            kit_dir: self.rig.kit_dir.clone(),
            config: json!({
                "frame": frame_src(&cap, entry, &loaded),
                "loadToken": loaded,
                "init": init,
                "switch": switch,
                "operations": operations,
                "answers": self.rig.answers,
            }),
            host_served: AtomicBool::new(false),
            ready: AtomicBool::new(false),
            errors: Mutex::new(Vec::new()),
        });
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(Error::internal)?;
        let port = listener.local_addr().map_err(Error::internal)?.port();
        let server = tokio::spawn({
            let app = router(Arc::clone(&shot));
            async move { axum::serve(listener, app).await }
        });
        let out = self.rig.out_dir.join(format!(
            "{}-{}-{}{}-{}.png",
            plain(self.plugin),
            plain(&screen.id),
            scheme.name(),
            if self.rig.live { "-live" } else { "" },
            self.rig.stamp
        ));
        let profile = tempfile::tempdir().map_err(Error::internal)?;
        let url = format!("http://127.0.0.1:{port}/shot/{token}/host.html");
        let argv = chrome_args(
            &self.rig.chrome,
            &out,
            profile.path(),
            &url,
            self.size,
            self.rig.no_sandbox,
        );
        let ran = self
            .rig
            .exec
            .run_async(&Call::new(argv).timeout(RUN_LIMIT))
            .await;
        server.abort();
        let label = format!("{} ({})", screen.id, scheme.name());
        if ran.timed_out {
            errors.push(format!(
                "{label}: Chrome did not finish within {RUN_LIMIT:?}"
            ));
        } else if ran.code != 0 {
            let said = ran.err.trim();
            errors.push(format!(
                "{label}: Chrome exited {}{}",
                ran.code,
                if said.is_empty() {
                    String::new()
                } else {
                    format!(": {}", last_lines(said))
                }
            ));
        }
        let rendered = out.is_file();
        if !rendered && ran.code == 0 && !ran.timed_out {
            errors.push(format!("{label}: Chrome exited 0 but wrote no PNG"));
        }
        if rendered && !shot.ready.load(Ordering::SeqCst) {
            errors.push(format!(
                "{label}: the screen never said `ready`: its page did not load the kit's bridge script, or it failed before it ran (the PNG shows the page without a host)"
            ));
        }
        let found =
            std::mem::take(&mut *shot.errors.lock().unwrap_or_else(PoisonError::into_inner));
        errors.extend(found.into_iter().map(|e| format!("{label}: {e}")));
        Ok(ShotFile {
            screen: screen.id.clone(),
            scheme,
            live: self.rig.live,
            path: out.display().to_string(),
            rendered,
        })
    }
}

fn last_lines(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let from = lines.len().saturating_sub(3);
    lines.get(from..).unwrap_or_default().join(" | ")
}

/// Takes the screenshots: every screen of the folder `root` (or the one named) in each scheme. A folder that fails
/// `plugin check` is refused.
pub async fn capture(
    rig: &Rig,
    root: &Path,
    screen: Option<&str>,
    schemes: &[Scheme],
    size: (u32, u32),
) -> Result<ShotReport, Error> {
    let found = check_folder(root);
    let (name, version) = (
        found.name.clone().unwrap_or_default(),
        found.version.clone().unwrap_or_default(),
    );
    let manifest = match found.state {
        PluginState::Ok(manifest) => manifest,
        PluginState::Invalid(issues) => {
            let listed: Vec<String> = issues
                .iter()
                .take(5)
                .map(|i| format!("{}: {}", i.pointer, i.message))
                .collect();
            return Err(Error::refused(format!(
                "{} fails `plugin check`, so it is not rendered: {}. Fix those and run `plugin_check` until it is ok.",
                root.display(),
                listed.join("; ")
            )));
        }
        PluginState::Unsupported(contract) => {
            return Err(Error::refused(format!(
                "{} needs contract {}.{}, which this Overlord does not serve",
                root.display(),
                contract.major,
                contract.minor
            )));
        }
    };
    let wanted: Vec<&ScreenDecl> = manifest
        .screens
        .iter()
        .filter(|s| screen.is_none_or(|id| s.id == id))
        .collect();
    if wanted.is_empty() {
        let ids: Vec<&str> = manifest.screens.iter().map(|s| s.id.as_str()).collect();
        return Err(Error::refused(format!(
            "the plugin has no screen {:?}; its screens are {}",
            screen.unwrap_or_default(),
            ids.join(", ")
        )));
    }
    std::fs::create_dir_all(&rig.out_dir).map_err(Error::internal)?;
    prune(&rig.out_dir);
    let one = One {
        rig,
        root,
        manifest: &manifest,
        plugin: &name,
        version: &version,
        size,
    };
    let (mut shots, mut errors) = (Vec::new(), Vec::new());
    for screen in wanted {
        for scheme in schemes {
            shots.push(one.take(screen, *scheme, &mut errors).await?);
        }
    }
    Ok(ShotReport {
        dir: root.display().to_string(),
        name,
        rendered: shots.iter().all(|s| s.rendered),
        shots,
        errors,
    })
}
