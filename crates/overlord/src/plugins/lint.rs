//! `overlord plugin lint <dir>`: the rules a plugin's files break that [`check_folder`] cannot see, because they live in
//! `web/` and not in `plugin.json`. An error is something the sandbox refuses or the contract forbids, so the screen
//! would not work or would not be allowed; a warning is a house style the screen can live without; style (raw colours, lengths, fonts, own CSS, emoji) is always a warning, design system first and deviate where nothing fits. Each finding names the
//! file, the line when it has one, the rule and the fix.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

use super::bridge;
use super::check::check_folder;
use super::kit_theme::{nearest_radius, nearest_text_step, nearest_token, text_steps};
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
pub const OPERATION_PERMISSIONS: [(&str, Option<&str>); 20] = [
    ("artifacts.list", Some("artifacts.read")),
    ("asks.list", Some("asks.read")),
    ("ecluse.queues", Some("ecluse.read")),
    ("files.read", Some("files.read")),
    ("github.graphql", Some("github.read")),
    ("net.fetch", None),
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

/// What the kit's root font size is, in px: the browser's own, so a `px` length is a sixteenth of a rem.
const ROOT_PX: f64 = 16.0;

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
    LazyLock::new(|| re(r"#(?:[0-9a-fA-F]{8}|[0-9a-fA-F]{6}|[0-9a-fA-F]{3,4})\b"));
static FUNC_COLOUR: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch|color)\([^)]*\)"));
static IDENT: LazyLock<Regex> = LazyLock::new(|| re(r"[A-Za-z_-][A-Za-z0-9_-]*"));
static LENGTH: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)(-?(?:\d+\.?\d*|\.\d+))(px|rem|em|ex|ch|pt|pc|cm|mm|in|q|lh|rlh)\b"));
static OPAQUE: LazyLock<Regex> = LazyLock::new(|| re(r#"(?is)url\([^)]*\)|"[^"]*"|'[^']*'"#));
static CSS_COMMENT: LazyLock<Regex> = LazyLock::new(|| re(r"(?s)/\*.*?\*/"));
static STYLE_BLOCK: LazyLock<Regex> = LazyLock::new(|| re(r"(?is)<style\b[^>]*>(.*?)</style>"));
static STYLE_ATTR: LazyLock<Regex> = LazyLock::new(|| re(r#"(?is)\sstyle\s*=\s*"([^"]*)""#));
/// A script writing a literal into an element's style: `.style.color = "#fff"` (group 1 the property, 3 the value) or
/// `.style.setProperty("color", "#fff")` (group 4 the property, 6 the value). Values built at run time are not read.
static SCRIPT_STYLE: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r#"\.style\.([A-Za-z]+)\s*=\s*(["'`])([^"'`$]*)["'`]|\.style\.setProperty\(\s*["']([\w-]+)["']\s*,\s*(["'`])([^"'`$]*)["'`]"#,
    )
});
static VIEWPORT: LazyLock<Regex> =
    LazyLock::new(|| re(r#"(?is)<meta\b[^>]*\bname\s*=\s*["']?viewport"#));
static HTML_TAG: LazyLock<Regex> = LazyLock::new(|| re(r"(?is)<html\b([^>]*)>"));
static LANG_ATTR: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\blang\s*="));
static SRC_ATTR: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\bsrc\s*="));

fn is_emoji(c: char) -> bool {
    matches!(u32::from(c),
        0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B50 | 0x2B55 | 0xFE0F | 0x200D | 0x2300..=0x23FF | 0x2B05..=0x2B07)
}

/// Whether the `fetch(` at `start` is a method of some object (`overlordPlugin.fetch(`, `host.fetch(`: the kit's fetch
/// through overlordd's egress proxy) rather than the global one (`fetch(`, `window.fetch(`), which needs the network.
fn is_method_fetch(text: &str, start: usize) -> bool {
    let Some(object) = text[..start].trim_end().strip_suffix('.') else {
        return false;
    };
    let object = object.trim_end();
    let name = &object[object
        .trim_end_matches(|c: char| c.is_alphanumeric() || c == '_' || c == '$')
        .len()..];
    !matches!(name, "window" | "globalThis" | "self")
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

    /// A style note: advice toward the design system, a warning that never fails a lint.
    fn note(
        &mut self,
        rule: &'static str,
        file: &str,
        at: (&str, usize),
        message: String,
        fix: &str,
    ) {
        self.add(
            Severity::Warning,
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
            self.script_colours(file, text);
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
            self.note(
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
                if m.as_str().starts_with("fetch") && is_method_fetch(text, m.start()) {
                    continue;
                }
                self.error(
                    "network-api",
                    file,
                    (text, m.start()),
                    format!("`{}` needs the network, and the plugin has no `network` permission (the frame's CSP has connect-src 'none')", m.as_str().trim()),
                    "call an https API with `overlordPlugin.fetch(url, init)` (overlordd's egress proxy, no permission) or read data through `host.call(\"<operation>\")` with the matching permission; to load content from an https origin directly add a `network` permission naming it",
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

    /// Style declarations: `segment` is the CSS text found at byte `start` of `text`. Every finding is a warning: style never refuses.
    fn style(&mut self, file: &str, text: &str, start: usize, segment: &str) {
        for Declaration { at, prop, value } in declarations(segment) {
            let at = (text, start + at);
            if prop.starts_with("--") {
                self.note(
                    "custom-property",
                    file,
                    at,
                    format!("`{prop}` declares a design token of the plugin's own: a copy drifts from the app's"),
                    "delete it and use the kit's tokens, `var(--foreground)`, `var(--border)`, `var(--text-xs)`, `calc(var(--spacing) * 3)`, `var(--radius-sm)`",
                );
                continue;
            }
            let value = value.trim();
            let value = value
                .strip_suffix("!important")
                .map_or(value, str::trim_end);
            let lower = value.to_ascii_lowercase();
            if prop == "font-family" || prop == "font" {
                let allowed = if prop == "font" {
                    ["inherit"].as_slice()
                } else {
                    ["var(--font-mono)", "var(--font-sans)", "inherit"].as_slice()
                };
                if !allowed.contains(&lower.as_str()) {
                    self.note(
                        "font-family",
                        file,
                        at,
                        format!("`{prop}: {value}` is not one of the design system's faces"),
                        if prop == "font" {
                            "delete the shorthand; the kit sets the face, `font-size: var(--text-xs)` the size"
                        } else {
                            "delete it (the kit sets the page face, mono), or write `font-family: var(--font-mono)` or `var(--font-sans)`"
                        },
                    );
                }
                continue;
            }
            if prop == "font-size" {
                if let Some(message) = font_size_problem(value) {
                    self.note("font-size", file, at, message.0, &message.1);
                }
                continue;
            }
            let plain = OPAQUE.replace_all(value, |c: &regex::Captures| " ".repeat(c[0].len()));
            self.colours(file, at, &prop, &plain);
            self.lengths(file, at, &prop, &plain);
        }
    }

    /// Colours a script writes into a style as literals: the theme's `theme` frame cannot redraw them on a switch.
    fn script_colours(&mut self, file: &str, text: &str) {
        for c in SCRIPT_STYLE.captures_iter(text) {
            let (Some(prop), Some(value)) = (c.get(1).or(c.get(4)), c.get(3).or(c.get(6))) else {
                continue;
            };
            // `backgroundColor` is `background-color`; a `--token` or kebab name passes through.
            let mut kebab = String::with_capacity(prop.len() + 4);
            for ch in prop.as_str().chars() {
                if ch.is_ascii_uppercase() {
                    kebab.push('-');
                }
                kebab.push(ch.to_ascii_lowercase());
            }
            if kebab == "css-text" {
                for Declaration { at, prop, value: v } in declarations(value.as_str()) {
                    self.colours(file, (text, value.start() + at), &prop, &v);
                }
            } else {
                self.colours(file, (text, value.start()), &kebab, value.as_str());
            }
        }
    }

    fn colours(&mut self, file: &str, at: (&str, usize), prop: &str, value: &str) {
        let skip_names = [
            "grid",
            "animation",
            "counter",
            "container-name",
            "view-transition-name",
            "will-change",
            "transition",
        ]
        .iter()
        .any(|p| prop.starts_with(p));
        let mut raw: Vec<(String, Option<String>)> = Vec::new();
        for m in HEX.find_iter(value).chain(FUNC_COLOUR.find_iter(value)) {
            raw.push((m.as_str().to_owned(), None));
        }
        if !skip_names {
            for m in IDENT.find_iter(value) {
                let before = value[..m.start()].chars().next_back();
                let after = value[m.end()..].chars().next();
                let word = m.as_str().to_ascii_lowercase();
                if before.is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '#' | '.'))
                    || after == Some('(')
                    || !NAMED_COLOURS.contains(&word.as_str())
                {
                    continue;
                }
                raw.push((m.as_str().to_owned(), named_rgb(&word).map(str::to_owned)));
            }
        }
        for (colour, rgb) in raw {
            let fix = colour_fix(rgb.as_deref().unwrap_or(&colour));
            self.note(
                "raw-colour",
                file,
                at,
                format!("the raw colour {colour} bypasses the design system's colour tokens and its light and dark schemes"),
                &fix,
            );
        }
    }

    fn lengths(&mut self, file: &str, at: (&str, usize), prop: &str, value: &str) {
        let radius = prop.contains("radius");
        let hairline = !radius
            && (prop.starts_with("border")
                || prop.starts_with("outline")
                || prop.starts_with("column-rule"));
        for c in LENGTH.captures_iter(value) {
            let whole = c.get(0).map_or(0..0, |m| m.range());
            let before = value[..whole.start].chars().next_back();
            if before
                .is_some_and(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | '#'))
            {
                continue;
            }
            let number: f64 = c[1].parse().unwrap_or(1.0);
            let unit = c[2].to_ascii_lowercase();
            let near = |x: f64| (number - x).abs() < f64::EPSILON;
            if near(0.0) || (hairline && unit == "px" && (near(1.0) || near(2.0))) {
                continue;
            }
            let rem = rem_of(number, &unit);
            let literal = &value[whole];
            let fix = if radius {
                format!(
                    "use the radius token: `var({})`; for a pill use the kit's `data-shape=\"pill\"` badge",
                    nearest_radius(rem).map_or("--radius-lg".to_owned(), |(name, _)| format!(
                        "--radius-{name}"
                    )),
                )
            } else {
                let steps = ((rem * 4.0 * 2.0).round() / 2.0).max(0.5);
                format!(
                    "use the spacing token: `calc(var(--spacing) * {steps})` ({steps} x 0.25rem)"
                )
            };
            self.note(
                "raw-length",
                file,
                at,
                format!("`{prop}: {}` hard-codes the length {literal}; sizes come from the design system's spacing and radius tokens", value.trim()),
                &fix,
            );
        }
    }
}

struct Declaration {
    at: usize,
    prop: String,
    value: String,
}

/// The `prop: value` declarations of `css`, with the byte offset of each: rule preludes (`.a`, `@media (...)`) and comments
/// are not declarations.
fn declarations(css: &str) -> Vec<Declaration> {
    let clean = CSS_COMMENT.replace_all(css, |c: &regex::Captures| {
        c[0].chars()
            .map(|ch| if ch == '\n' { '\n' } else { ' ' })
            .collect::<String>()
    });
    let bytes = clean.as_bytes();
    let mut out = Vec::new();
    let (mut from, mut depth, mut quote) = (0, 0_u32, None::<u8>);
    let mut emit = |from: usize, to: usize| {
        let chunk = &clean[from..to];
        let Some(colon) = chunk.find(':') else { return };
        let prop = chunk[..colon].trim().to_ascii_lowercase();
        let valid = !prop.is_empty()
            && prop.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && !prop.starts_with('@');
        if valid {
            let lead = chunk.len() - chunk.trim_start().len();
            out.push(Declaration {
                at: from + lead,
                prop,
                value: chunk[colon + 1..].to_owned(),
            });
        }
    };
    for (i, &b) in bytes.iter().enumerate() {
        match (quote, b) {
            (Some(q), _) if b == q => quote = None,
            (None, b'"' | b'\'') => quote = Some(b),
            (None, b'(') => depth += 1,
            (None, b')') => depth = depth.saturating_sub(1),
            (None, b'{') if depth == 0 => from = i + 1,
            (None, b';' | b'}') if depth == 0 => {
                emit(from, i);
                from = i + 1;
            }
            _ => {}
        }
    }
    emit(from, bytes.len());
    out
}

/// The `(message, fix)` of a `font-size` value that is not a text-scale step or `inherit`.
fn font_size_problem(value: &str) -> Option<(String, String)> {
    let lower = value.to_ascii_lowercase();
    if lower == "inherit" {
        return None;
    }
    let steps = text_steps();
    if let Some(step) = lower
        .strip_prefix("var(--text-")
        .and_then(|v| v.strip_suffix(')'))
        && steps.iter().any(|(name, _)| name == step)
    {
        return None;
    }
    let literal = LENGTH
        .captures(&lower)
        .filter(|c| c.get(0).is_some_and(|m| m.as_str() == lower));
    let fix = match literal {
        Some(c) => {
            let rem = rem_of(c[1].parse().unwrap_or(1.0), &c[2]);
            nearest_text_step(rem).map_or_else(String::new, |(name, size)| {
                format!("use var(--text-{name}) ({size}rem design size)")
            })
        }
        None => String::new(),
    };
    let fix = if fix.is_empty() {
        let list = steps
            .iter()
            .map(|(n, s)| format!("var(--text-{n}) = {s}rem"))
            .collect::<Vec<_>>()
            .join(", ");
        format!("use a step of the text scale: {list}")
    } else {
        fix
    };
    Some((
        format!("font-size {value} is not a step of the design system's text scale"),
        fix,
    ))
}

/// `number` of `unit` in rem; the font-relative units count as the root's.
fn rem_of(number: f64, unit: &str) -> f64 {
    let px = match unit.to_ascii_lowercase().as_str() {
        "px" => number,
        "pt" => number * 96.0 / 72.0,
        "pc" => number * 16.0,
        "cm" => number * 96.0 / 2.54,
        "mm" => number * 96.0 / 25.4,
        "in" => number * 96.0,
        "q" => number * 96.0 / 101.6,
        "ex" | "ch" => number * ROOT_PX / 2.0,
        "lh" | "rlh" => number * ROOT_PX * 1.5,
        _ => number * ROOT_PX,
    };
    px / ROOT_PX
}

/// The CSS named colours (`transparent` and `currentcolor` are not here: they follow the surroundings).
const NAMED_COLOURS: &[&str] = &[
    "aliceblue",
    "antiquewhite",
    "aqua",
    "aquamarine",
    "azure",
    "beige",
    "bisque",
    "black",
    "blanchedalmond",
    "blue",
    "blueviolet",
    "brown",
    "burlywood",
    "cadetblue",
    "chartreuse",
    "chocolate",
    "coral",
    "cornflowerblue",
    "cornsilk",
    "crimson",
    "cyan",
    "darkblue",
    "darkcyan",
    "darkgoldenrod",
    "darkgray",
    "darkgreen",
    "darkgrey",
    "darkkhaki",
    "darkmagenta",
    "darkolivegreen",
    "darkorange",
    "darkorchid",
    "darkred",
    "darksalmon",
    "darkseagreen",
    "darkslateblue",
    "darkslategray",
    "darkslategrey",
    "darkturquoise",
    "darkviolet",
    "deeppink",
    "deepskyblue",
    "dimgray",
    "dimgrey",
    "dodgerblue",
    "firebrick",
    "floralwhite",
    "forestgreen",
    "fuchsia",
    "gainsboro",
    "ghostwhite",
    "gold",
    "goldenrod",
    "gray",
    "green",
    "greenyellow",
    "grey",
    "honeydew",
    "hotpink",
    "indianred",
    "indigo",
    "ivory",
    "khaki",
    "lavender",
    "lavenderblush",
    "lawngreen",
    "lemonchiffon",
    "lightblue",
    "lightcoral",
    "lightcyan",
    "lightgoldenrodyellow",
    "lightgray",
    "lightgreen",
    "lightgrey",
    "lightpink",
    "lightsalmon",
    "lightseagreen",
    "lightskyblue",
    "lightslategray",
    "lightslategrey",
    "lightsteelblue",
    "lightyellow",
    "lime",
    "limegreen",
    "linen",
    "magenta",
    "maroon",
    "mediumaquamarine",
    "mediumblue",
    "mediumorchid",
    "mediumpurple",
    "mediumseagreen",
    "mediumslateblue",
    "mediumspringgreen",
    "mediumturquoise",
    "mediumvioletred",
    "midnightblue",
    "mintcream",
    "mistyrose",
    "moccasin",
    "navajowhite",
    "navy",
    "oldlace",
    "olive",
    "olivedrab",
    "orange",
    "orangered",
    "orchid",
    "palegoldenrod",
    "palegreen",
    "paleturquoise",
    "palevioletred",
    "papayawhip",
    "peachpuff",
    "peru",
    "pink",
    "plum",
    "powderblue",
    "purple",
    "rebeccapurple",
    "red",
    "rosybrown",
    "royalblue",
    "saddlebrown",
    "salmon",
    "sandybrown",
    "seagreen",
    "seashell",
    "sienna",
    "silver",
    "skyblue",
    "slateblue",
    "slategray",
    "slategrey",
    "snow",
    "springgreen",
    "steelblue",
    "tan",
    "teal",
    "thistle",
    "tomato",
    "turquoise",
    "violet",
    "wheat",
    "white",
    "whitesmoke",
    "yellow",
    "yellowgreen",
];

/// The hex of the common named colours, so the fix can name the nearest token.
fn named_rgb(name: &str) -> Option<&'static str> {
    Some(match name {
        "red" => "#ff0000",
        "green" => "#008000",
        "blue" => "#0000ff",
        "white" => "#ffffff",
        "black" => "#000000",
        "gray" | "grey" => "#808080",
        "orange" => "#ffa500",
        "yellow" => "#ffff00",
        "purple" => "#800080",
        "lime" => "#00ff00",
        "pink" => "#ffc0cb",
        "silver" => "#c0c0c0",
        _ => return None,
    })
}

fn colour_fix(colour: &str) -> String {
    match nearest_token(colour) {
        Some(token) => format!("use the nearest design token, `var({token})`; the kit sets every `--<token>` per scheme"),
        None => "use a design token such as `var(--foreground)`, `var(--muted-foreground)`, `var(--border)`, `var(--primary)`; the kit sets every `--<token>` per scheme".to_owned(),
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

/// The kit's style rules over a lens's HTML (a `<style>` body or `style=""` attribute: raw colours, raw lengths, own
/// tokens, font sizes), as advisory notes: a lens has no plugin permissions for the other rules to read, and style never refuses.
pub fn lint_lens_html(html: &str) -> Vec<Finding> {
    let mut linter = Linter {
        permissions: &[],
        found: Vec::new(),
    };
    for (start, segment) in style_segments(html, false) {
        linter.style("lens", html, start, segment);
    }
    linter.found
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
