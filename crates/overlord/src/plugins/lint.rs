//! `overlord plugin lint <dir>`: the rules a plugin's files break that [`check_folder`] cannot see, because they live in
//! `web/` and not in `plugin.json`. An error is something the sandbox refuses or the contract forbids, so the screen
//! would not work or would not be allowed; a warning is a house style the screen can live without. Each finding names the
//! file, the line when it has one, the rule and the fix.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

use super::bridge;
use super::check::check_folder;
use super::kit_theme::nearest_token;
use super::loader::PluginState;
use super::manifest::PluginManifestV1;
use super::permission::Permission;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub severity: Severity,
    pub rule: &'static str,
    /// Relative to the plugin folder.
    pub file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    pub message: String,
    pub fix: String,
}

/// The permission each `/api/plugin/v1` operation needs; none for the implicit ones. Held equal to the `OpenAPI`
/// document's `x-overlord-permission` by `tests/plugin_check_loop.rs`.
pub const OPERATION_PERMISSIONS: [(&str, Option<&str>); 19] = [
    ("artifacts.list", Some("artifacts.read")),
    ("asks.list", Some("asks.read")),
    ("ecluse.queues", Some("ecluse.read")),
    ("files.read", Some("files.read")),
    ("github.graphql", Some("github.read")),
    ("pins.done", Some("pins.write")),
    ("pins.list", Some("pins.read")),
    ("pins.undone", Some("pins.write")),
    ("sessions.list", Some("sessions.read")),
    ("sessions.transcript", Some("transcript.read")),
    ("settings.get", None),
    ("storage.delete", None),
    ("storage.get", None),
    ("storage.list", None),
    ("storage.set", None),
    ("tickets.get", Some("tickets.read")),
    ("tickets.list", Some("tickets.read")),
    ("todos.list", Some("todos.read")),
    ("workspace.get", None),
];

/// What the kit's root font size is, in px: a `font-size` in rem follows it.
const ROOT_PX: f64 = 14.0;

/// The largest file read: a bigger one is a bundle, not something an author wrote.
const MAX_FILE: u64 = 2 * 1024 * 1024;

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|e| unreachable!("{pattern}: {e}"))
}

static URL: LazyLock<Regex> = LazyLock::new(|| re(r#"https?://[^\s"'`<>()\\]+"#));
static SCRIPT_TAG: LazyLock<Regex> = LazyLock::new(|| re(r"(?is)<script\b([^>]*)>"));
static HANDLER: LazyLock<Regex> = LazyLock::new(|| re(r"(?is)<[a-z][^<>]*?\s(on[a-z]+)\s*="));
static NETWORK_API: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r#"\bfetch\s*\(|\bnew\s+(?:XMLHttpRequest|WebSocket|EventSource)\b|\bsendBeacon\s*\(|\bimport\s*\(\s*["'`]https?://|\bfrom\s+["']https?://"#,
    )
});
static WINDOW_OPEN: LazyLock<Regex> =
    LazyLock::new(|| re(r"\b(?:window|globalThis|self|top|parent)\.open\s*\("));
static OUTSIDE: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r#"(?i)(?:\b(?:src|href|poster|action)\s*=\s*|\burl\(\s*|\bfrom\s+|\bimport\s*\(\s*|\bimport\s+)["']?((?:\.\./|/|file:)[^"')\s]*)"#,
    )
});
static HOST_CALL: LazyLock<Regex> = LazyLock::new(|| re(r#"\.call\(\s*["']([a-z]+\.[a-z]+)["']"#));
static SUBSCRIBE: LazyLock<Regex> = LazyLock::new(|| re(r"\.subscribe\(\s*\[([^\]]*)\]"));
static STRING_LITERAL: LazyLock<Regex> = LazyLock::new(|| re(r#""([^"\\]*)"|'([^'\\]*)'"#));
/// The topics a screen may subscribe to, read off the bridge contract's `PluginTopic`.
static TOPICS: LazyLock<Vec<String>> = LazyLock::new(|| {
    bridge::schema()
        .pointer("/$defs/PluginTopic/oneOf")
        .and_then(|variants| variants.as_array())
        .into_iter()
        .flatten()
        .filter_map(|variant| variant.get("const")?.as_str().map(str::to_owned))
        .collect()
});
static OPEN_URL: LazyLock<Regex> = LazyLock::new(|| re(r"\.openUrl\s*\("));
static OPEN_ARTIFACT: LazyLock<Regex> = LazyLock::new(|| re(r"\.openArtifact\s*\("));
static CITE: LazyLock<Regex> = LazyLock::new(|| re(r"\.cite\s*\("));
static HEX: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?:^|[^&\w#])(#(?:[0-9a-fA-F]{8}|[0-9a-fA-F]{6}|[0-9a-fA-F]{3}))\b"));
static FUNC_COLOUR: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\b(?:rgba?|hsla?)\([^)]*\)"));
static PX_FONT: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)font-size\s*:\s*([0-9.]+)px"));
static FONT_FAMILY: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)font-family\s*:\s*([^;}]*)"));
static STYLE_BLOCK: LazyLock<Regex> = LazyLock::new(|| re(r"(?is)<style\b[^>]*>(.*?)</style>"));
static STYLE_ATTR: LazyLock<Regex> = LazyLock::new(|| re(r#"(?is)\sstyle\s*=\s*"([^"]*)""#));
static VIEWPORT: LazyLock<Regex> =
    LazyLock::new(|| re(r#"(?is)<meta\b[^>]*\bname\s*=\s*["']?viewport"#));
static HTML_TAG: LazyLock<Regex> = LazyLock::new(|| re(r"(?is)<html\b([^>]*)>"));
static LANG_ATTR: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\blang\s*="));
static SRC_ATTR: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\bsrc\s*="));

fn is_emoji(c: char) -> bool {
    matches!(u32::from(c),
        0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B50 | 0x2B55 | 0xFE0F | 0x200D | 0x2300..=0x23FF | 0x2B05..=0x2B07)
}

fn line_of(text: &str, offset: usize) -> usize {
    text[..offset].bytes().filter(|b| *b == b'\n').count() + 1
}

struct Linter<'a> {
    permissions: &'a [Permission],
    found: Vec<Finding>,
}

impl Linter<'_> {
    fn has(&self, kind: &str) -> bool {
        self.permissions.iter().any(|p| p.kind().as_str() == kind)
    }

    fn origins(&self) -> Vec<&str> {
        self.permissions
            .iter()
            .flat_map(Permission::origins)
            .map(String::as_str)
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        severity: Severity,
        rule: &'static str,
        file: &str,
        text: Option<(&str, usize)>,
        message: String,
        fix: String,
    ) {
        self.found.push(Finding {
            severity,
            rule,
            file: file.to_owned(),
            line: text.map(|(text, at)| line_of(text, at)),
            message,
            fix,
        });
    }

    fn error(
        &mut self,
        rule: &'static str,
        file: &str,
        at: (&str, usize),
        message: String,
        fix: &str,
    ) {
        self.add(
            Severity::Error,
            rule,
            file,
            Some(at),
            message,
            fix.to_owned(),
        );
    }

    fn scan(&mut self, file: &str, text: &str) {
        let ext = file.rsplit('.').next().unwrap_or("");
        let html = matches!(ext, "html" | "htm");
        let script = matches!(ext, "js" | "mjs");
        let css = ext == "css";
        self.urls(file, text);
        self.emoji(file, text);
        self.outside(file, text);
        if html {
            self.html(file, text);
        }
        if html || script {
            self.code(file, text);
        }
        if html || css {
            for (start, segment) in style_segments(text, css) {
                self.style(file, text, start, segment);
            }
        }
    }

    fn urls(&mut self, file: &str, text: &str) {
        let origins = self
            .origins()
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        for m in URL.find_iter(text) {
            let url = m.as_str().trim_end_matches(['.', ',', ';', ':']);
            let origin = url.split('/').take(3).collect::<Vec<_>>().join("/");
            if origin == "http://www.w3.org" || origins.contains(&origin) {
                continue;
            }
            self.error(
                "external-url",
                file,
                (text, m.start()),
                format!("`{url}` is outside the sandbox: its origin {origin} is not one of the plugin's network or links origins"),
                "bundle the file under web/ and load it by a relative path; for an image or request add a `network` permission naming the origin, for a link a `links` permission",
            );
        }
    }

    fn emoji(&mut self, file: &str, text: &str) {
        if let Some((at, c)) = text.char_indices().find(|(_, c)| is_emoji(*c)) {
            self.error(
                "emoji",
                file,
                (text, at),
                format!("U+{:04X} is an emoji or pictograph; the house style has none", u32::from(c)),
                "say it in words, or draw it with an icon name the screen's `icon` list allows; remove the character",
            );
        }
    }

    fn outside(&mut self, file: &str, text: &str) {
        for c in OUTSIDE.captures_iter(text) {
            let target = &c[1];
            let at = c.get(1).map_or(0, |m| m.start());
            self.error(
                "outside-web",
                file,
                (text, at),
                format!("`{target}` reaches outside web/: a frame serves only files inside the plugin's web/ folder, by relative path"),
                "move the file under web/ and refer to it relative to this page, e.g. `./lib/util.js`",
            );
        }
    }

    fn html(&mut self, file: &str, text: &str) {
        for c in SCRIPT_TAG.captures_iter(text) {
            let has_src = SRC_ATTR.is_match(&c[1]);
            if !has_src {
                let at = c.get(0).map_or(0, |m| m.start());
                self.error(
                    "inline-script",
                    file,
                    (text, at),
                    "an inline <script> body: the sandbox's CSP allows scripts from the plugin's own files only".to_owned(),
                    "move the code to web/<name>.js and load it with <script type=\"module\" src=\"<name>.js\"></script>",
                );
            }
        }
        for c in HANDLER.captures_iter(text) {
            let at = c.get(1).map_or(0, |m| m.start());
            self.error(
                "inline-handler",
                file,
                (text, at),
                format!("the inline `{}` handler: the CSP forbids inline event handlers", &c[1]),
                "remove the attribute and bind the event in an external web/*.js file with addEventListener",
            );
        }
        if !VIEWPORT.is_match(text) {
            self.add(
                Severity::Warning,
                "missing-viewport",
                file,
                None,
                "no <meta name=\"viewport\">: a narrow dock panel would lay out as a desktop page".to_owned(),
                "add <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"> to <head>".to_owned(),
            );
        }
        let lang = HTML_TAG
            .captures(text)
            .is_some_and(|c| LANG_ATTR.is_match(&c[1]));
        if !lang {
            self.add(
                Severity::Warning,
                "missing-lang",
                file,
                None,
                "the <html> element has no lang attribute: screen readers cannot pick a voice"
                    .to_owned(),
                "write <html lang=\"en\"> (or the screen's language)".to_owned(),
            );
        }
    }

    fn code(&mut self, file: &str, text: &str) {
        if !self.has("network") {
            for m in NETWORK_API.find_iter(text) {
                self.error(
                    "network-api",
                    file,
                    (text, m.start()),
                    format!("`{}` needs the network, and the plugin has no `network` permission (the frame's CSP has connect-src 'none')", m.as_str().trim()),
                    "read data through `host.call(\"<operation>\")` with the matching permission; to reach an https origin add a `network` permission naming it",
                );
            }
        }
        for m in WINDOW_OPEN.find_iter(text) {
            self.error(
                "window-open",
                file,
                (text, m.start()),
                "window.open: the sandbox has no allow-popups, so it does nothing".to_owned(),
                "call `host.openUrl(url)` and add a `links` permission naming the origin",
            );
        }
        for c in HOST_CALL.captures_iter(text) {
            let op = &c[1];
            let at = c.get(1).map_or(0, |m| m.start());
            match OPERATION_PERMISSIONS.iter().find(|(name, _)| *name == op) {
                Some((_, Some(kind))) if !self.has(kind) => self.error(
                    "operation-permission",
                    file,
                    (text, at),
                    format!("`{op}` needs the `{kind}` permission, which plugin.json does not declare: the host answers permission_denied"),
                    &format!("add {{\"kind\": \"{kind}\"}} to the Overlord block's permissions (the user reviews it before it takes effect)"),
                ),
                Some(_) => {}
                None => self.add(
                    Severity::Warning,
                    "unknown-operation",
                    file,
                    Some((text, at)),
                    format!("`{op}` is not an operation of contract 1"),
                    format!("use one of: {}", OPERATION_PERMISSIONS.map(|(n, _)| n).join(", ")),
                ),
            }
        }
        for list in SUBSCRIBE.captures_iter(text) {
            let Some(items) = list.get(1) else { continue };
            for literal in STRING_LITERAL.captures_iter(items.as_str()) {
                let Some(topic) = literal.get(1).or_else(|| literal.get(2)) else {
                    continue;
                };
                if TOPICS.iter().any(|known| known == topic.as_str()) {
                    continue;
                }
                self.error(
                    "unknown-topic",
                    file,
                    (text, items.start() + topic.start()),
                    format!("`{}` is not a topic of contract 1: the host fails the screen on this subscribe", topic.as_str()),
                    &format!("subscribe to one of: {} (pins, tickets and asks move on `snapshot`)", TOPICS.join(", ")),
                );
            }
        }
        if !self.has("links") {
            for m in OPEN_URL.find_iter(text) {
                self.error(
                    "operation-permission",
                    file,
                    (text, m.start()),
                    "`openUrl` needs a `links` permission naming the page's origin".to_owned(),
                    "add {\"kind\": \"links\", \"origins\": [\"https://example.com\"]} to the permissions",
                );
            }
        }
        if !self.has("artifacts.read") {
            for m in OPEN_ARTIFACT.find_iter(text) {
                self.error(
                    "operation-permission",
                    file,
                    (text, m.start()),
                    "`openArtifact` needs the `artifacts.read` permission".to_owned(),
                    "add {\"kind\": \"artifacts.read\"} to the permissions",
                );
            }
        }
        if !self.has("chat.cite") {
            for m in CITE.find_iter(text) {
                self.error(
                    "operation-permission",
                    file,
                    (text, m.start()),
                    "`cite` needs the `chat.cite` permission: the host answers permission_denied"
                        .to_owned(),
                    "add {\"kind\": \"chat.cite\"} to the permissions",
                );
            }
        }
    }

    /// Style declarations: `segment` is the CSS text found at byte `start` of `text`.
    fn style(&mut self, file: &str, text: &str, start: usize, segment: &str) {
        let warn = |me: &mut Self, rule, at: usize, message: String, fix: String| {
            me.add(
                Severity::Warning,
                rule,
                file,
                Some((text, start + at)),
                message,
                fix,
            );
        };
        for m in HEX.captures_iter(segment) {
            let colour = m.get(1).map_or("", |g| g.as_str());
            let at = m.get(1).map_or(0, |g| g.start());
            warn(
                self,
                "raw-colour",
                at,
                format!(
                    "the raw colour {colour} does not follow the theme or the light and dark schemes"
                ),
                colour_fix(colour),
            );
        }
        for m in FUNC_COLOUR.find_iter(segment) {
            warn(
                self,
                "raw-colour",
                m.start(),
                format!(
                    "the raw colour {} does not follow the theme or the light and dark schemes",
                    m.as_str()
                ),
                colour_fix(m.as_str()),
            );
        }
        for c in PX_FONT.captures_iter(segment) {
            let at = c.get(1).map_or(0, |g| g.start());
            let px: f64 = c[1].parse().unwrap_or(ROOT_PX);
            warn(
                self,
                "px-font-size",
                at,
                format!("font-size {}px ignores the reader's text size", &c[1]),
                format!(
                    "the kit has no size variable, only a {ROOT_PX}px root: write {}rem",
                    (px / ROOT_PX * 1000.0).round() / 1000.0
                ),
            );
        }
        for c in FONT_FAMILY.captures_iter(segment) {
            if c[1].contains("var(--font-") {
                continue;
            }
            let at = c.get(0).map_or(0, |g| g.start());
            warn(
                self,
                "font-family",
                at,
                "a font-family declaration replaces the kit's Geist faces".to_owned(),
                "delete it; the kit sets the sans face on <html>, and `font-family: var(--font-mono)` is the monospace one".to_owned(),
            );
        }
    }
}

fn colour_fix(colour: &str) -> String {
    match nearest_token(colour) {
        Some(token) => format!("use the nearest kit variable, `var({token})`; the kit sets every `--<token>` per scheme"),
        None => "use a kit variable such as `var(--foreground)`, `var(--muted-foreground)`, `var(--border)`, `var(--primary)`; the kit sets every `--<token>` per scheme".to_owned(),
    }
}

/// The CSS in `text`: all of it for a stylesheet, else each `<style>` body and `style=""` attribute, with its offset.
fn style_segments(text: &str, whole: bool) -> Vec<(usize, &str)> {
    if whole {
        return vec![(0, text)];
    }
    let blocks = STYLE_BLOCK.captures_iter(text).filter_map(|c| c.get(1));
    let attrs = STYLE_ATTR.captures_iter(text).filter_map(|c| c.get(1));
    blocks
        .chain(attrs)
        .map(|g| (g.start(), g.as_str()))
        .collect()
}

/// Every text file under `dir`, relative to `root`, in name order; a symlink that resolves outside `dir` is returned
/// apart.
fn files_under(root: &Path, dir: &Path, out: &mut Vec<PathBuf>, escaping: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = read.filter_map(Result::ok).collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() {
            let inside = path
                .canonicalize()
                .ok()
                .zip(root.canonicalize().ok())
                .is_some_and(|(real, base)| real.starts_with(base.join("web")));
            if !inside {
                escaping.push(path);
            }
        } else if kind.is_dir() {
            files_under(root, &path, out, escaping);
        } else if kind.is_file() {
            out.push(path);
        }
    }
}

/// The lint of the plugin folder `root`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LintReport {
    pub dir: String,
    pub ok: bool,
    pub findings: Vec<Finding>,
}

pub fn lint_folder(root: &Path) -> LintReport {
    let report = check_folder(root);
    let mut found = Vec::new();
    let manifest: Option<PluginManifestV1> = match report.state {
        PluginState::Ok(manifest) => Some(manifest),
        PluginState::Invalid(issues) => {
            found.extend(issues.into_iter().map(|issue| Finding {
                severity: Severity::Error,
                rule: "manifest",
                file: "plugin.json".to_owned(),
                line: None,
                message: format!("{}: {}", issue.pointer, issue.message),
                fix: "fix plugin.json at that JSON pointer; `plugin_check` prints the same errors".to_owned(),
            }));
            None
        }
        PluginState::Unsupported(contract) => {
            found.push(Finding {
                severity: Severity::Error,
                rule: "manifest",
                file: "plugin.json".to_owned(),
                line: None,
                message: format!(
                    "the plugin needs contract {}.{}, which this Overlord does not serve",
                    contract.major, contract.minor
                ),
                fix: "declare a contract this Overlord serves, or upgrade Overlord".to_owned(),
            });
            None
        }
    };
    let permissions = manifest
        .as_ref()
        .map_or(&[][..], |m| m.permissions.as_slice());
    let mut linter = Linter { permissions, found };
    let (mut files, mut escaping) = (Vec::new(), Vec::new());
    files_under(root, &root.join("web"), &mut files, &mut escaping);
    let relative = |path: &Path| {
        path.strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned()
    };
    for link in &escaping {
        let file = relative(link);
        linter.add(
            Severity::Error,
            "outside-web",
            &file,
            None,
            "a symlink that resolves outside web/: the frame refuses it".to_owned(),
            "copy the file into web/ instead of linking it".to_owned(),
        );
    }
    for path in &files {
        let readable = std::fs::metadata(path).is_ok_and(|m| m.len() <= MAX_FILE);
        let text = readable
            .then(|| std::fs::read_to_string(path).ok())
            .flatten();
        if let Some(text) = text {
            linter.scan(&relative(path), &text);
        }
    }
    let mut findings = linter.found;
    findings.sort_by(|a, b| (&a.file, a.line, a.severity).cmp(&(&b.file, b.line, b.severity)));
    LintReport {
        dir: root.display().to_string(),
        ok: !findings.iter().any(|f| f.severity == Severity::Error),
        findings,
    }
}
