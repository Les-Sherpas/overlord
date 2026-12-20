//! The loop an agent writing a plugin runs: `plugin check`, `plugin lint` and `plugin screenshot` (tools `plugin_check`,
//! `plugin_lint`, `plugin_screenshot`). Lint has a fixture folder per rule; the screenshot runs against a Chrome that is
//! a fake `Exec` standing in for it, and fetches what the real one would from the page overlordd serves.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use overlord_core::Env;
use overlord_core::exec::{Call, Exec, Ran};
use serde_json::{Value, json};

use crate::cli::tools::{Role, catalogue};
use crate::plugins::kit_theme::{kit_theme, nearest_token};
use crate::plugins::lint::{Finding, OPERATION_PERMISSIONS, Severity, lint_folder};
use crate::plugins::screenshot::{Rig, Scheme, capture, chrome_args, find_chrome};
use crate::tests::verb_support::{Cli, run_client};

// ── Fixtures ────────────────────────────────────────────────────────────────────────────────────────────────────────

const CLEAN_HTML: &str = r#"<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <title>Fixture</title>
  </head>
  <body>
    <main id="app">hello</main>
    <script type="module" src="main.js"></script>
  </body>
</html>
"#;

const CLEAN_JS: &str = "document.getElementById('app').textContent = 'hi';\n";

/// A plugin folder in `parent` named `fx`, with `permissions` and these `web/` files.
fn plugin(parent: &Path, permissions: &Value, files: &[(&str, &str)]) -> PathBuf {
    let root = parent.join("fx");
    std::fs::create_dir_all(root.join("web")).unwrap();
    std::fs::write(
        root.join("plugin.json"),
        json!({
            "$schema": "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json",
            "name": "fx",
            "version": "1.0.0",
            "extensions": { "com.les-sherpas.overlord": {
                "contract": { "major": 1, "minor": 0 },
                "screens": [{ "id": "main", "title": "Main", "icon": "puzzle", "entry": "web/index.html",
                              "placement": "resident", "order": 100, "fill": false }],
                "permissions": permissions,
                "settings": []
            } }
        })
        .to_string(),
    )
    .unwrap();
    for (name, text) in files {
        std::fs::write(root.join("web").join(name), text).unwrap();
    }
    root
}

/// The findings of a folder with `permissions`, `index.html` as `html` and `main.js` as `js`: `(severity, rule)` pairs.
fn findings(permissions: &Value, html: &str, js: &str) -> Vec<(Severity, &'static str)> {
    let tmp = tempfile::tempdir().unwrap();
    let root = plugin(
        tmp.path(),
        permissions,
        &[("index.html", html), ("main.js", js)],
    );
    lint_folder(&root)
        .findings
        .iter()
        .map(|f| (f.severity, f.rule))
        .collect()
}

fn with_body(body: &str) -> String {
    CLEAN_HTML.replace("<main id=\"app\">hello</main>", body)
}

fn with_head(head: &str) -> String {
    CLEAN_HTML.replace(
        "<title>Fixture</title>",
        &format!("<title>Fixture</title>{head}"),
    )
}

// ── Lint ────────────────────────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn a_clean_folder_has_no_finding_at_all() {
    assert_eq!(findings(&json!([]), CLEAN_HTML, CLEAN_JS), vec![]);
}

#[test]
fn the_sdk_template_lints_without_an_error() {
    let template = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugin-sdk/template");
    let report = lint_folder(&template);
    let errors: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.severity == Severity::Error)
        .collect();
    assert!(report.ok && errors.is_empty(), "{errors:#?}");
}

#[test]
fn every_error_rule_fires_on_its_fixture_and_names_a_fix() {
    use Severity::Error;
    let none = json!([]);
    let cases: Vec<(&str, Value, String, &str)> = vec![
        (
            "external-url",
            none.clone(),
            with_body("<img src=\"https://cdn.example.com/a.png\">"),
            CLEAN_JS,
        ),
        (
            "inline-script",
            none.clone(),
            with_body("<script>run()</script>"),
            CLEAN_JS,
        ),
        (
            "inline-handler",
            none.clone(),
            with_body("<button onclick=\"run()\">go</button>"),
            CLEAN_JS,
        ),
        (
            "network-api",
            none.clone(),
            CLEAN_HTML.to_owned(),
            "fetch('/x');",
        ),
        (
            "network-api",
            none.clone(),
            CLEAN_HTML.to_owned(),
            "new WebSocket('wss://x.example');",
        ),
        (
            "network-api",
            none.clone(),
            CLEAN_HTML.to_owned(),
            "const m = await import('https://x.example/m.js');",
        ),
        (
            "window-open",
            none.clone(),
            CLEAN_HTML.to_owned(),
            "window.open('https://x.example');",
        ),
        (
            "outside-web",
            none.clone(),
            CLEAN_HTML.replace("main.js", "../secret.js"),
            CLEAN_JS,
        ),
        (
            "operation-permission",
            none.clone(),
            CLEAN_HTML.to_owned(),
            "host.call(\"tickets.list\");",
        ),
        (
            "operation-permission",
            none.clone(),
            CLEAN_HTML.to_owned(),
            "host.openUrl(\"https://x.example\");",
        ),
        (
            "unknown-topic",
            none.clone(),
            CLEAN_HTML.to_owned(),
            "plugin.subscribe([\"pins\"]);",
        ),
        (
            "operation-permission",
            none.clone(),
            CLEAN_HTML.to_owned(),
            "kit.cite({ ref: \"a\", title: \"A\", facts: [] });",
        ),
    ];
    for (rule, permissions, html, js) in cases {
        let tmp = tempfile::tempdir().unwrap();
        let root = plugin(
            tmp.path(),
            &permissions,
            &[("index.html", &html), ("main.js", js)],
        );
        let report = lint_folder(&root);
        let hit = report
            .findings
            .iter()
            .find(|f| f.rule == rule)
            .unwrap_or_else(|| panic!("{rule}: {:#?}", report.findings));
        assert_eq!(hit.severity, Error, "{rule}");
        assert!(!hit.fix.is_empty() && !hit.message.is_empty(), "{rule}");
        assert!(!report.ok, "{rule}");
    }
}

#[test]
fn a_finding_carries_its_file_and_line() {
    let tmp = tempfile::tempdir().unwrap();
    let html = with_body("<p>one</p>\n<p>two</p>\n<button onclick=\"run()\">go</button>");
    let root = plugin(
        tmp.path(),
        &json!([]),
        &[("index.html", &html), ("main.js", CLEAN_JS)],
    );
    let hit = &lint_folder(&root).findings[0];
    assert_eq!(
        (hit.file.as_str(), hit.rule),
        ("web/index.html", "inline-handler")
    );
    assert_eq!(hit.line, Some(11));
}

#[test]
fn declaring_the_permission_clears_the_errors_it_caused() {
    let permissions = json!([
        { "kind": "network", "origins": ["https://cdn.example.com"] },
        { "kind": "links", "origins": ["https://docs.example.com"] },
        { "kind": "tickets.read" },
        { "kind": "chat.cite" },
    ]);
    let html = with_body(
        "<img src=\"https://cdn.example.com/a.png\"><a href=\"https://docs.example.com/x\">docs</a>",
    );
    let js = "fetch('https://cdn.example.com/data.json'); host.call(\"tickets.list\"); host.openUrl('https://docs.example.com/x'); kit.cite({ ref: 'a', title: 'A', facts: [] });";
    assert_eq!(findings(&permissions, &html, js), vec![]);
}

#[test]
fn a_subscribe_to_an_unknown_topic_is_an_error_naming_the_contracts_topics() {
    let tmp = tempfile::tempdir().unwrap();
    let js = "await host.subscribe([\"snapshot\", 'plugin']);\nawait plugin.subscribe([ 'todos', \"pins\" ]);";
    let root = plugin(
        tmp.path(),
        &json!([]),
        &[("index.html", CLEAN_HTML), ("main.js", js)],
    );
    let report = lint_folder(&root);
    let hits: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.rule == "unknown-topic")
        .collect();
    assert_eq!(hits.len(), 1, "{:#?}", report.findings);
    let hit = hits[0];
    assert_eq!(
        (hit.severity, hit.file.as_str(), hit.line),
        (Severity::Error, "web/main.js", Some(2))
    );
    assert!(hit.message.contains("`pins`"), "{}", hit.message);
    for topic in [
        "snapshot",
        "sessions",
        "session-status",
        "todos",
        "artifacts",
        "plugin",
        "plugin-files",
    ] {
        assert!(hit.fix.contains(topic), "{topic} missing from {}", hit.fix);
    }
    assert!(!report.ok);
}

#[test]
fn an_operation_name_that_is_a_string_variable_is_not_guessed_at_and_storage_needs_no_permission() {
    let js = "host.call(\"storage.get\", {}); const op = pick(); host.call(op);";
    assert_eq!(findings(&json!([]), CLEAN_HTML, js), vec![]);
}

#[test]
fn the_kits_proxied_fetch_needs_no_network_permission_but_the_global_fetch_does() {
    let proxied = "const url = pick();\nawait overlordPlugin.fetch(url, { method: 'POST' });\nhost.fetch(url);\nhost.call(\"net.fetch\", { url });";
    assert_eq!(findings(&json!([]), CLEAN_HTML, proxied), vec![]);
    for global in [
        "const url = pick();\nawait fetch(url);",
        "const url = pick();\nawait window.fetch(url);",
        "const url = pick();\nawait globalThis . fetch(url);",
    ] {
        assert_eq!(
            findings(&json!([]), CLEAN_HTML, global),
            vec![(Severity::Error, "network-api")],
            "{global}"
        );
    }
}

/// The lint findings of `css` as a `<style>` block whose first rule starts on line 7 of the page.
fn style_findings(css: &str) -> Vec<Finding> {
    let html = with_head(&format!("<style>\n{css}\n</style>"));
    let tmp = tempfile::tempdir().unwrap();
    let root = plugin(
        tmp.path(),
        &json!([]),
        &[("index.html", &html), ("main.js", CLEAN_JS)],
    );
    lint_folder(&root).findings
}

#[test]
fn a_script_writing_a_literal_colour_into_a_style_is_a_raw_colour_warning() {
    let script = "const el = document.body;\nel.style.backgroundColor = \"#123456\";\nel.style.setProperty(\"color\", 'red');\nel.style.cssText = \"border-color: rgb(1 2 3)\";\nel.style.color = \"var(--primary)\";\nel.style.width = `${40}%`;\n";
    let tmp = tempfile::tempdir().unwrap();
    let root = plugin(
        tmp.path(),
        &json!([]),
        &[("index.html", CLEAN_HTML), ("main.js", script)],
    );
    let got: Vec<_> = lint_folder(&root)
        .findings
        .into_iter()
        .map(|f| (f.severity, f.rule, f.file, f.line))
        .collect();
    let at = |line| {
        (
            Severity::Warning,
            "raw-colour",
            "web/main.js".to_owned(),
            Some(line),
        )
    };
    assert_eq!(got, vec![at(2), at(3), at(4)]);
}

#[test]
fn a_hard_coded_colour_font_size_spacing_radius_or_custom_property_is_a_warning_naming_the_token() {
    let cases: [(&str, &str, &str); 11] = [
        ("p { color: #161a21; }", "raw-colour", "var(--"),
        (
            "p { background: rgb(249 250 251); }",
            "raw-colour",
            "var(--card)",
        ),
        ("p { color: red; }", "raw-colour", "var(--"),
        (
            "p { font-family: Arial; }",
            "font-family",
            "var(--font-mono)",
        ),
        (
            "p { font-size: 13px; }",
            "font-size",
            "var(--text-sm) (0.8125rem design size)",
        ),
        ("p { font-size: 0.8125rem; }", "font-size", "var(--text-sm)"),
        (
            "p { padding: 16px; }",
            "raw-length",
            "calc(var(--spacing) * 4)",
        ),
        ("p { gap: 8px; }", "raw-length", "calc(var(--spacing) * 2)"),
        (
            "p { border-radius: 2px; }",
            "raw-length",
            "var(--radius-sm)",
        ),
        ("p { --mine: 1; }", "custom-property", "var(--foreground)"),
        (
            "p { border: 3px solid var(--border); }",
            "raw-length",
            "calc(var(--spacing) * 1)",
        ),
    ];
    for (css, rule, token) in cases {
        let hits: Vec<_> = style_findings(css)
            .into_iter()
            .filter(|f| f.severity == Severity::Warning)
            .collect();
        assert_eq!(hits.len(), 1, "{css}: {hits:#?}");
        let hit = &hits[0];
        assert_eq!(hit.rule, rule, "{css}");
        assert_eq!(hit.line, Some(7), "{css}");
        assert_eq!(hit.file, "web/index.html");
        assert!(hit.fix.contains(token), "{css}: {}", hit.fix);
    }
}

#[test]
fn css_that_only_reads_tokens_has_no_finding() {
    let css = "@media (min-width: 600px) { p { gap: 0; } }\n\
        /* color: red; padding: 16px; */\n\
        p { padding: calc(var(--spacing) * 3); font-size: var(--text-xs); color: var(--muted-foreground);\n\
          border: 1px solid var(--border); border-radius: var(--radius-sm); width: 100%; flex: 1 1 0;\n\
          line-height: 1.5; font-family: var(--font-mono); font: inherit; transition: color 0.2s;\n\
          background: color-mix(in oklab, var(--primary) 20%, transparent); outline: 2px solid currentcolor; }";
    assert_eq!(style_findings(css), vec![]);
}

#[test]
fn style_attributes_and_stylesheets_are_noted_and_a_missing_viewport_or_lang_is_a_warning() {
    let html = with_body("<p style=\"margin: 4px\">x</p>")
        .replace(
            "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />",
            "",
        )
        .replace("<html lang=\"en\">", "<html>");
    let tmp = tempfile::tempdir().unwrap();
    let root = plugin(
        tmp.path(),
        &json!([]),
        &[
            ("index.html", &html),
            ("main.js", CLEAN_JS),
            ("app.css", "a {\n  color: #fff;\n}\n"),
        ],
    );
    let report = lint_folder(&root);
    let got: Vec<_> = report
        .findings
        .iter()
        .map(|f| (f.severity, f.rule, f.file.as_str(), f.line))
        .collect();
    assert_eq!(
        got,
        vec![
            (Severity::Warning, "raw-colour", "web/app.css", Some(2)),
            (
                Severity::Warning,
                "missing-viewport",
                "web/index.html",
                None
            ),
            (Severity::Warning, "missing-lang", "web/index.html", None),
            (Severity::Warning, "raw-length", "web/index.html", Some(9)),
        ]
    );
    assert!(report.ok, "style never refuses a plugin");
}

#[test]
fn a_manifest_the_check_refuses_is_a_lint_error_with_the_checks_pointer() {
    let tmp = tempfile::tempdir().unwrap();
    let root = plugin(
        tmp.path(),
        &json!([]),
        &[("index.html", CLEAN_HTML), ("main.js", CLEAN_JS)],
    );
    let text = std::fs::read_to_string(root.join("plugin.json"))
        .unwrap()
        .replace("puzzle", "nope");
    std::fs::write(root.join("plugin.json"), text).unwrap();
    let report = lint_folder(&root);
    assert!(!report.ok);
    assert_eq!(report.findings[0].rule, "manifest");
    assert!(
        report.findings[0].message.contains("/screens/0/icon"),
        "{:?}",
        report.findings[0]
    );
}

#[test]
fn the_lint_verb_prints_the_findings_and_exits_one_on_an_error() {
    let world = overlord_testkit::World::new();
    let tmp = tempfile::tempdir().unwrap();
    let root = plugin(
        tmp.path(),
        &json!([]),
        &[
            ("index.html", &with_body("<script>x()</script>")),
            ("main.js", CLEAN_JS),
        ],
    );
    let said = Cli::new(&world)
        .args(["plugin", "lint", root.to_str().unwrap()])
        .run();
    assert_eq!(said.code, 1, "{}{}", said.stdout, said.stderr);
    let report: Value = serde_json::from_str(&said.stdout).unwrap();
    assert_eq!(report["ok"], false);
    assert_eq!(report["findings"][0]["rule"], "inline-script");
    assert_eq!(report["findings"][0]["severity"], "error");
    let clean = plugin(
        tmp.path().join("clean").as_path(),
        &json!([]),
        &[("index.html", CLEAN_HTML), ("main.js", CLEAN_JS)],
    );
    let said = Cli::new(&world)
        .args(["plugin", "lint", clean.to_str().unwrap()])
        .run();
    assert_eq!(said.code, 0, "{}{}", said.stdout, said.stderr);
    assert_eq!(
        serde_json::from_str::<Value>(&said.stdout).unwrap()["findings"],
        json!([])
    );
}

fn sdk_text(tail: &str) -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(tail),
    )
    .unwrap()
}

#[test]
fn the_operation_permission_table_is_the_sdks() {
    let sdk = sdk_text("plugin-sdk/src/grants.ts");
    let table = sdk
        .split("OPERATION_PERMISSION:")
        .nth(1)
        .unwrap()
        .split("};")
        .next()
        .unwrap();
    let wanted: BTreeMap<String, Option<String>> = table
        .lines()
        .filter_map(|line| {
            let (op, rest) = line.trim().strip_prefix('"')?.split_once("\": ")?;
            Some((
                op.to_owned(),
                rest.trim_end_matches(',').trim_matches('"').to_owned(),
            ))
        })
        .map(|(op, kind)| (op, (kind != "null").then_some(kind)))
        .collect();
    let ours: BTreeMap<String, Option<String>> = OPERATION_PERMISSIONS
        .iter()
        .map(|(op, kind)| ((*op).to_owned(), kind.map(str::to_owned)))
        .collect();
    assert_eq!(ours, wanted);
}

#[test]
fn the_screenshot_theme_has_every_token_the_app_hands_a_frame_and_a_dark_scheme_that_differs() {
    let tokens = sdk_text("packages/core/src/theme/themeTokens.ts");
    let listed: Vec<&str> = tokens
        .split("tokens: [")
        .skip(1)
        .filter_map(|group| group.split(']').next())
        .flat_map(|list| list.split('"').skip(1).step_by(2))
        .collect();
    assert!(listed.len() > 30, "{listed:?}");
    let theme = kit_theme();
    for token in &listed {
        assert!(
            theme.light.contains_key(*token),
            "light is missing --{token}"
        );
        assert!(theme.dark.contains_key(*token), "dark is missing --{token}");
    }
    assert_ne!(theme.light["background"], theme.dark["background"]);
    assert_eq!(nearest_token("#161a21").as_deref(), Some("--foreground"));
    // The scrim shares #161a21's rgb at 40% alpha: a translucent token is never the suggestion.
    assert_ne!(nearest_token("#161a21").as_deref(), Some("--scrim"));
}

// ── Screenshot ──────────────────────────────────────────────────────────────────────────────────────────────────────

/// What the fake Chrome saw when it opened the host page.
#[derive(Debug, Default)]
struct Visit {
    host_first: u16,
    host_again: u16,
    host_wrong_token: u16,
    config: Value,
    frame_status: u16,
    frame_csp: String,
    frame_body: String,
    missing_status: u16,
}

/// A Chrome that writes its PNG, and (when `browse`) loads the host page the way the real one does.
#[derive(Debug)]
struct FakeChrome {
    calls: Mutex<Vec<Call>>,
    visits: Mutex<Vec<Visit>>,
    browse: bool,
    say_ready: bool,
    write_png: bool,
    exit: i32,
}

impl FakeChrome {
    fn new() -> FakeChrome {
        FakeChrome {
            calls: Mutex::default(),
            visits: Mutex::default(),
            browse: true,
            say_ready: true,
            write_png: true,
            exit: 0,
        }
    }

    fn calls(&self) -> Vec<Call> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    async fn browse(url: &str, say_ready: bool) -> Visit {
        let client = reqwest::Client::new();
        let status = |r: reqwest::Result<reqwest::Response>| r.map_or(0, |r| r.status().as_u16());
        let base = url.rsplit_once('/').unwrap().0.to_owned();
        let origin = url.split("/shot/").next().unwrap().to_owned();
        let mut visit = Visit {
            host_first: status(client.get(url).send().await),
            host_again: status(client.get(url).send().await),
            host_wrong_token: status(
                client
                    .get(format!("{origin}/shot/nottoken/host.html"))
                    .send()
                    .await,
            ),
            ..Visit::default()
        };
        visit.config = client
            .get(format!("{base}/config.json"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let frame = format!("{origin}{}", visit.config["frame"].as_str().unwrap());
        let answer = client.get(&frame).send().await.unwrap();
        visit.frame_status = answer.status().as_u16();
        visit.frame_csp = answer
            .headers()
            .get("content-security-policy")
            .map_or_default(|v| v.to_str().unwrap().to_owned());
        visit.frame_body = answer.text().await.unwrap();
        let cap = frame
            .split("/plugins/v/")
            .nth(1)
            .unwrap()
            .split('/')
            .next()
            .unwrap();
        visit.missing_status = status(
            client
                .get(format!("{origin}/plugins/v/{cap}/web-missing.js"))
                .send()
                .await,
        );
        client
            .post(format!("{base}/report"))
            .body(json!({"kind": "frame", "message": "boom in main.js"}).to_string())
            .send()
            .await
            .unwrap();
        if say_ready {
            client
                .post(format!("{base}/report"))
                .body(json!({"kind": "ready", "message": ""}).to_string())
                .send()
                .await
                .unwrap();
        }
        visit
    }
}

impl Exec for FakeChrome {
    fn run(&self, _call: &Call) -> Ran {
        Ran::code(1)
    }

    fn run_async<'a>(
        &'a self,
        call: &'a Call,
    ) -> std::pin::Pin<Box<dyn Future<Output = Ran> + Send + 'a>> {
        Box::pin(async move {
            self.calls
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(call.clone());
            let out = call
                .argv
                .iter()
                .find_map(|a| a.strip_prefix("--screenshot="))
                .unwrap();
            if self.write_png {
                std::fs::write(out, b"\x89PNG fake").unwrap();
            }
            if self.browse {
                let url = call.argv.last().unwrap();
                let visit = FakeChrome::browse(url, self.say_ready).await;
                self.visits
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(visit);
            }
            Ran::code(self.exit).with_err(if self.exit == 0 {
                ""
            } else {
                "boom\nsecond\nthird\nfourth"
            })
        })
    }
}

struct Stage {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    kit: PathBuf,
    out: PathBuf,
}

impl Stage {
    fn new(permissions: &Value) -> Stage {
        let tmp = tempfile::tempdir().unwrap();
        let root = plugin(
            tmp.path(),
            permissions,
            &[("index.html", CLEAN_HTML), ("main.js", CLEAN_JS)],
        );
        let kit = tmp.path().join("kit");
        std::fs::create_dir_all(&kit).unwrap();
        std::fs::write(kit.join("plugin.css"), "body{}").unwrap();
        std::fs::write(kit.join("plugin-bridge.js"), "/* kit */").unwrap();
        let out = tmp.path().join("shots");
        Stage {
            _tmp: tmp,
            root,
            kit,
            out,
        }
    }

    fn rig(&self, chrome: &Arc<FakeChrome>, no_sandbox: bool) -> Rig {
        Rig {
            exec: chrome.clone(),
            chrome: PathBuf::from("/fake/chrome"),
            kit_dir: self.kit.clone(),
            out_dir: self.out.clone(),
            no_sandbox,
            stamp: "7".to_owned(),
            answers: serde_json::Map::new(),
            live: false,
        }
    }
}

#[tokio::test]
async fn chrome_is_run_with_the_documented_arguments_once_per_screen_and_scheme_and_the_pngs_are_returned()
 {
    let stage = Stage::new(&json!([]));
    let chrome = Arc::new(FakeChrome::new());
    let report = capture(
        &stage.rig(&chrome, false),
        &stage.root,
        None,
        &[Scheme::Light, Scheme::Dark],
        (420, 800),
    )
    .await
    .unwrap();
    assert!(report.rendered, "{report:#?}");
    let calls = chrome.calls();
    assert_eq!(calls.len(), 2);
    let light = stage.out.join("fx-main-light-7.png");
    let dark = stage.out.join("fx-main-dark-7.png");
    let argv = &calls[0].argv;
    assert_eq!(
        &argv[..7],
        [
            "/fake/chrome".to_owned(),
            "--headless=new".to_owned(),
            "--disable-gpu".to_owned(),
            "--hide-scrollbars".to_owned(),
            "--window-size=420,800".to_owned(),
            format!("--screenshot={}", light.display()),
            "--virtual-time-budget=4000".to_owned(),
        ]
    );
    assert!(argv[7].starts_with("--user-data-dir="), "{argv:?}");
    assert!(
        argv[8].starts_with("http://127.0.0.1:") && argv[8].ends_with("/host.html"),
        "{argv:?}"
    );
    assert_eq!(argv.len(), 9);
    assert!(
        calls[1]
            .argv
            .contains(&format!("--screenshot={}", dark.display()))
    );
    assert_eq!(
        report
            .shots
            .iter()
            .map(|s| (s.scheme, s.path.clone(), s.rendered))
            .collect::<Vec<_>>(),
        vec![
            (Scheme::Light, light.display().to_string(), true),
            (Scheme::Dark, dark.display().to_string(), true)
        ]
    );
    assert!(light.is_file() && dark.is_file());
}

#[test]
fn the_sandbox_is_switched_off_only_when_asked_and_the_window_follows_the_flags() {
    let args = chrome_args(
        Path::new("/c"),
        Path::new("/o.png"),
        Path::new("/p"),
        "http://x/h",
        (300, 500),
        true,
    );
    assert!(
        args.contains(&"--no-sandbox".to_owned())
            && args.contains(&"--window-size=300,500".to_owned())
    );
    let args = chrome_args(
        Path::new("/c"),
        Path::new("/o.png"),
        Path::new("/p"),
        "http://x/h",
        (300, 500),
        false,
    );
    assert!(!args.contains(&"--no-sandbox".to_owned()));
}

#[tokio::test]
async fn the_host_page_is_served_once_to_its_token_and_the_frame_gets_the_docks_sandbox_csp_and_the_kit()
 {
    let stage = Stage::new(
        &json!([{ "kind": "network", "origins": ["https://cdn.example.com"] }, { "kind": "tickets.read" }]),
    );
    let chrome = Arc::new(FakeChrome::new());
    let mut rig = stage.rig(&chrome, false);
    rig.answers
        .insert("tickets.list".to_owned(), json!([{ "slug": "s" }]));
    capture(&rig, &stage.root, Some("main"), &[Scheme::Dark], (420, 800))
        .await
        .unwrap();
    let visits = chrome.visits.lock().unwrap();
    let visit = &visits[0];
    assert_eq!(
        (visit.host_first, visit.host_again, visit.host_wrong_token),
        (200, 404, 404)
    );
    assert_eq!(visit.frame_status, 200);
    assert!(
        visit
            .frame_csp
            .starts_with("sandbox allow-scripts allow-forms; default-src 'none'"),
        "{}",
        visit.frame_csp
    );
    assert!(
        visit
            .frame_csp
            .contains("connect-src https://cdn.example.com"),
        "{}",
        visit.frame_csp
    );
    assert!(
        visit.frame_body.contains("_overlord/plugin.css")
            && visit.frame_body.contains("_overlord/plugin-bridge.js")
    );
    assert!(visit.frame_body.contains("_overlord/shot-errors.js"));
    assert_eq!(visit.missing_status, 404);
    let init = &visit.config["init"];
    assert_eq!(
        (
            init["kind"].as_str(),
            init["theme"]["scheme"].as_str(),
            init["plugin"]["screen"].as_str()
        ),
        (Some("init"), Some("dark"), Some("main"))
    );
    assert_eq!(init["grants"], json!(["network", "tickets.read"]));
    assert_eq!(visit.config["operations"]["tickets.list"], "tickets.read");
    assert_eq!(
        visit.config["answers"],
        json!({ "tickets.list": [{ "slug": "s" }] }),
        "--answers reaches the host page, which answers the call with it"
    );
    assert!(
        visit.config["frame"]
            .as_str()
            .unwrap()
            .contains("plugin_load_token=")
    );
}

#[tokio::test]
async fn a_live_shot_opens_in_the_other_scheme_and_the_host_switches_it_with_a_theme_frame() {
    let stage = Stage::new(&json!([]));
    let chrome = Arc::new(FakeChrome::new());
    let mut rig = stage.rig(&chrome, false);
    rig.live = true;
    let report = capture(&rig, &stage.root, Some("main"), &[Scheme::Dark], (420, 800))
        .await
        .unwrap();
    let live = stage.out.join("fx-main-dark-live-7.png");
    assert_eq!(
        report
            .shots
            .iter()
            .map(|s| (s.scheme, s.live, s.path.clone()))
            .collect::<Vec<_>>(),
        vec![(Scheme::Dark, true, live.display().to_string())]
    );
    let visits = chrome.visits.lock().unwrap();
    let config = &visits[0].config;
    assert_eq!(
        (
            config["init"]["theme"]["scheme"].as_str(),
            config["switch"]["kind"].as_str(),
            config["switch"]["theme"]["scheme"].as_str(),
        ),
        (Some("light"), Some("theme"), Some("dark")),
        "{config}"
    );
    assert_ne!(
        config["init"]["theme"]["colours"]["card"], config["switch"]["theme"]["colours"]["card"],
        "the switch carries the other scheme's colours"
    );
}

#[tokio::test]
async fn what_the_frame_reports_and_the_files_it_misses_come_back_as_errors() {
    let stage = Stage::new(&json!([]));
    let chrome = Arc::new(FakeChrome::new());
    let report = capture(
        &stage.rig(&chrome, false),
        &stage.root,
        None,
        &[Scheme::Light],
        (420, 800),
    )
    .await
    .unwrap();
    assert!(report.rendered);
    assert!(
        report
            .errors
            .iter()
            .any(|e| e == "main (light): boom in main.js"),
        "{:?}",
        report.errors
    );
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.contains("web/web-missing.js")),
        "{:?}",
        report.errors
    );
}

#[tokio::test]
async fn a_screen_that_never_says_ready_a_missing_png_and_a_failing_chrome_are_reported() {
    let stage = Stage::new(&json!([]));
    let silent = Arc::new(FakeChrome {
        say_ready: false,
        ..FakeChrome::new()
    });
    let report = capture(
        &stage.rig(&silent, false),
        &stage.root,
        None,
        &[Scheme::Light],
        (420, 800),
    )
    .await
    .unwrap();
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.contains("never said `ready`")),
        "{:?}",
        report.errors
    );

    let stage = Stage::new(&json!([]));
    let blank = Arc::new(FakeChrome {
        browse: false,
        write_png: false,
        ..FakeChrome::new()
    });
    let report = capture(
        &stage.rig(&blank, false),
        &stage.root,
        None,
        &[Scheme::Light],
        (420, 800),
    )
    .await
    .unwrap();
    assert!(!report.rendered && !report.shots[0].rendered);
    assert!(
        report.errors.iter().any(|e| e.contains("wrote no PNG")),
        "{:?}",
        report.errors
    );

    let stage = Stage::new(&json!([]));
    let failing = Arc::new(FakeChrome {
        browse: false,
        write_png: false,
        exit: 3,
        ..FakeChrome::new()
    });
    let report = capture(
        &stage.rig(&failing, false),
        &stage.root,
        None,
        &[Scheme::Light],
        (420, 800),
    )
    .await
    .unwrap();
    assert!(
        report.errors[0].contains("Chrome exited 3: second | third | fourth"),
        "{:?}",
        report.errors
    );
}

#[tokio::test]
async fn a_folder_that_fails_the_check_is_refused_before_chrome_starts_and_an_unknown_screen_names_the_real_ones()
 {
    let stage = Stage::new(&json!([]));
    let chrome = Arc::new(FakeChrome::new());
    let broken = std::fs::read_to_string(stage.root.join("plugin.json"))
        .unwrap()
        .replace("puzzle", "nope");
    std::fs::write(stage.root.join("plugin.json"), broken).unwrap();
    let refused = capture(
        &stage.rig(&chrome, false),
        &stage.root,
        None,
        &[Scheme::Light],
        (420, 800),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        refused.contains("fails `plugin check`") && refused.contains("/screens/0/icon"),
        "{refused}"
    );
    assert!(chrome.calls().is_empty());

    let stage = Stage::new(&json!([]));
    let refused = capture(
        &stage.rig(&chrome, false),
        &stage.root,
        Some("nope"),
        &[Scheme::Light],
        (420, 800),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(refused.contains("its screens are main"), "{refused}");
    assert!(chrome.calls().is_empty());
}

#[test]
fn chrome_is_the_setting_first_then_the_one_omp_downloaded() {
    use std::os::unix::fs::PermissionsExt as _;
    let tmp = tempfile::tempdir().unwrap();
    let executable = |path: &Path| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    let home = tmp.path().to_str().unwrap();
    let env = Env::empty().with("HOME", home).with("PATH", "").with(
        "OVERLORD_DAEMON_CONFIG",
        tmp.path().join("none.json").to_str().unwrap(),
    );
    let old = tmp
        .path()
        .join(".omp/puppeteer/chrome/linux-100.0/chrome-linux64/chrome");
    let new = tmp
        .path()
        .join(".omp/puppeteer/chrome/linux-157.0/chrome-linux64/chrome");
    executable(&old);
    executable(&new);
    assert_eq!(find_chrome(&env).unwrap(), new);
    let mine = tmp.path().join("mine/chrome");
    executable(&mine);
    assert_eq!(
        find_chrome(&env.clone().with("OVERLORD_CHROME", mine.to_str().unwrap())).unwrap(),
        mine
    );
    let said = find_chrome(&env.with("OVERLORD_CHROME", "/no/such/chrome"))
        .unwrap_err()
        .to_string();
    assert!(said.contains("/no/such/chrome"), "{said}");
}

#[test]
fn the_verbs_are_tools_of_the_main_session_that_take_a_dir() {
    let tools = catalogue(&crate::cli::registry(&Env::empty()).unwrap()).unwrap();
    for name in ["plugin_check", "plugin_lint", "plugin_screenshot"] {
        let tool = tools
            .iter()
            .find(|t| t.name == name)
            .unwrap_or_else(|| panic!("no tool {name}"));
        assert_eq!(tool.roles, [Role::Main], "{name}");
        let schema = tool.schema();
        assert_eq!(
            schema["properties"]["dir"]["type"], "string",
            "{name}: {schema}"
        );
        assert_eq!(schema["required"], json!(["dir"]), "{name}: {schema}");
    }
    let shot = tools
        .iter()
        .find(|t| t.name == "plugin_screenshot")
        .unwrap()
        .schema();
    for property in ["screen", "scheme", "width", "height", "live"] {
        assert!(
            shot["properties"].get(property).is_some(),
            "{property}: {shot}"
        );
    }
}

/// A plugin repository's CI types the verbs with no overlordd and no `OVERLORD_*` variable: they run where they are typed.
#[test]
fn the_verbs_typed_with_no_overlordd_run_where_they_are_typed() {
    let tmp = tempfile::tempdir().unwrap();
    let root = plugin(
        tmp.path(),
        &json!([]),
        &[("index.html", CLEAN_HTML), ("main.js", CLEAN_JS)],
    );
    let dir = root.to_str().unwrap();
    let home = tmp.path().join("home");
    let env = Env::empty()
        .with("HOME", home.to_str().unwrap())
        .with("PATH", "");
    for verb in ["check", "lint"] {
        let said = run_client(&env, &["plugin", verb, dir]);
        assert_eq!(said.code, 0, "{verb}: {}{}", said.stdout, said.stderr);
        let report: Value = serde_json::from_str(&said.stdout).unwrap();
        assert_eq!(report["ok"], true, "{verb}: {report}");
    }
    let said = run_client(&env, &["plugin", "screenshot", dir]);
    let all = format!("{}{}", said.stdout, said.stderr);
    assert_ne!(said.code, 0, "{all}");
    assert!(
        all.contains("no Chrome to take the screenshot with"),
        "{all}"
    );
    assert!(!all.contains("overlordd"), "{all}");
}

#[test]
fn the_screenshot_verb_without_a_chrome_exits_non_zero_naming_the_setting() {
    let world = overlord_testkit::World::new();
    let tmp = tempfile::tempdir().unwrap();
    let stage = Stage::new(&json!([]));
    drop(tmp);
    let said = Cli::new(&world)
        .env("OVERLORD_CHROME", "/no/such/chrome")
        .args(["plugin", "screenshot", stage.root.to_str().unwrap()])
        .run();
    assert_ne!(said.code, 0, "{}{}", said.stdout, said.stderr);
    assert!(
        format!("{}{}", said.stdout, said.stderr).contains("plugins.chrome"),
        "{}{}",
        said.stdout,
        said.stderr
    );
}

/// A real Chrome renders the SDK template: `OVERLORD_TEST_KIT_DIR=<web/dist/plugin-kit> cargo test -- --ignored real_chrome`.
#[tokio::test]
#[ignore = "needs a Chrome (omp's ~/.omp/puppeteer one will do) and a built kit"]
async fn real_chrome_renders_the_sdk_template_in_both_schemes() {
    let kit = PathBuf::from(std::env::var("OVERLORD_TEST_KIT_DIR").expect("OVERLORD_TEST_KIT_DIR"));
    let env = Env::process();
    let out = tempfile::tempdir().unwrap();
    let rig = Rig {
        exec: Arc::new(overlord_core::exec::RealExec::new(env.clone())),
        chrome: find_chrome(&env).unwrap(),
        kit_dir: kit,
        out_dir: out.path().to_owned(),
        no_sandbox: rustix::process::geteuid().is_root(),
        stamp: "1".to_owned(),
        answers: serde_json::Map::new(),
        live: false,
    };
    let template = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugin-sdk/template");
    let report = capture(
        &rig,
        &template,
        None,
        &[Scheme::Light, Scheme::Dark],
        (420, 800),
    )
    .await
    .unwrap();
    eprintln!("{report:#?}");
    for shot in &report.shots {
        eprintln!("{}", shot.path);
        std::fs::copy(&shot.path, format!("/tmp/shot-{}.png", shot.scheme.name())).unwrap();
    }
    assert!(report.rendered && report.errors.is_empty(), "{report:#?}");
}

#[test]
fn raw_style_and_emoji_only_note_while_an_undeclared_permission_still_refuses() {
    let tmp = tempfile::tempdir().unwrap();
    let styled = with_body("<p style=\"padding: 13px; color: #ff0000\">done \u{2705}</p>");
    let root = plugin(
        tmp.path(),
        &json!([]),
        &[("index.html", &styled), ("main.js", CLEAN_JS)],
    );
    let report = lint_folder(&root);
    assert!(report.ok, "{:#?}", report.findings);
    let rules: Vec<_> = report.findings.iter().map(|f| f.rule).collect();
    for rule in ["raw-length", "raw-colour", "emoji"] {
        assert!(rules.contains(&rule), "{rule}: {rules:?}");
    }
    assert!(
        report
            .findings
            .iter()
            .all(|f| f.severity == Severity::Warning)
    );
    let tmp = tempfile::tempdir().unwrap();
    let root = plugin(
        tmp.path(),
        &json!([]),
        &[
            ("index.html", CLEAN_HTML),
            ("main.js", "host.call(\"tickets.list\");"),
        ],
    );
    assert!(!lint_folder(&root).ok, "an undeclared permission refuses");
}
