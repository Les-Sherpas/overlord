//! Plugins: an Overlord block's check, the committed contract schemas, omp's plugin list read into typed structs, the
//! plugin routes and the frame route's containment, headers and kit.

use std::path::Path;
use std::sync::Arc;

use crate::api::auth::sessions::{create_session, revoke_all};
use crate::api::routes::plugin_v1::ImplicitPermission;
use crate::config::daemon::DaemonFile;
use crate::config::stored::PLUGINS_ENABLED;
use crate::plugins::bridge;
use crate::plugins::frame::PluginGrant;
use crate::plugins::frame::{self, CSP};
use crate::plugins::grants;
use crate::plugins::loader::{Loader, PluginListError, PluginState};
use crate::plugins::manage::{self, ManageError, OmpErrorCode, PluginActionOutcome};
use crate::plugins::manifest::{self, Checked, ContractVersion};
use crate::plugins::permission::PermissionKind;
use crate::plugins::shown;
use crate::store::stored::{store_value, stored_text};
use crate::tests::api_support::{As, Fixture, KEY, T0, app, send, sign_in};
use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use overlord_core::exec::{Call, Exec, FakeExec, Ran};
use serde_json::{Value, json};
use std::pin::Pin;
use tower::ServiceExt as _;

const BLOCK: &str = "/extensions/com.les-sherpas.overlord";

fn block() -> Value {
    json!({
        "contract": { "major": 1, "minor": 0 },
        "screens": [{
            "id": "hello",
            "title": "Hello",
            "icon": "puzzle",
            "entry": "web/index.html",
            "placement": "resident",
            "order": 10,
            "fill": false
        }],
        "permissions": [],
        "settings": [
            { "type": "text", "key": "board", "title": "Board", "default": "a/4", "pattern": "^[^/]+/[0-9]+$" },
            { "type": "number", "key": "days", "title": "Days", "min": 1, "max": 30, "step": 1 },
            { "type": "switch", "key": "dense", "title": "Dense" },
            { "type": "choice", "key": "sort", "title": "Sort", "options": [{ "value": "a", "label": "A" }] }
        ]
    })
}

fn invalid(block: &Value) -> Vec<(String, String)> {
    match manifest::check(block) {
        Checked::Invalid(issues) => issues.into_iter().map(|i| (i.pointer, i.message)).collect(),
        other => panic!("expected invalid, got {other:?}"),
    }
}

fn with(patch: impl FnOnce(&mut Value)) -> Value {
    let mut b = block();
    patch(&mut b);
    b
}

// ---- the manifest ----

#[test]
fn a_valid_block_is_checked_into_its_typed_manifest() {
    let Checked::Ok(m) = manifest::check(&block()) else {
        panic!("valid block");
    };
    assert_eq!(m.screens.len(), 1);
    assert_eq!(m.screens[0].order, 10);
    assert_eq!(m.settings.len(), 4);
}

#[test]
fn a_screen_without_order_or_fill_gets_the_defaults() {
    let Checked::Ok(m) = manifest::check(&with(|b| {
        b["screens"][0].as_object_mut().unwrap().remove("order");
        b["screens"][0].as_object_mut().unwrap().remove("fill");
    })) else {
        panic!("valid block");
    };
    assert_eq!((m.screens[0].order, m.screens[0].fill), (0, false));
}

#[test]
fn a_screen_is_a_card_only_when_it_declares_one() {
    let Checked::Ok(plain) = manifest::check(&block()) else {
        panic!("valid block");
    };
    assert_eq!(plain.screens[0].card, None);
    let Checked::Ok(carded) = manifest::check(&with(|b| {
        b["contract"]["minor"] = json!(5);
        b["screens"][0]["card"] = json!({ "size": "m" });
    })) else {
        panic!("valid block");
    };
    assert_eq!(
        carded.screens[0].card,
        Some(manifest::CardDecl {
            size: manifest::CardSize::M
        })
    );
    let Checked::Ok(large) = manifest::check(&with(|b| {
        b["contract"]["minor"] = json!(6);
        b["screens"][0]["card"] = json!({ "size": "l" });
    })) else {
        panic!("valid block with card size l");
    };
    assert_eq!(
        large.screens[0].card,
        Some(manifest::CardDecl {
            size: manifest::CardSize::L
        })
    );
}

#[test]
fn a_card_size_other_than_s_m_or_l_is_a_pointer_into_plugin_json() {
    for card in [
        json!({ "size": "xl" }),
        json!({ "size": "auto" }),
        json!({ "size": 200 }),
        json!({}),
        json!({ "size": "s", "wide": true }),
    ] {
        let issues = invalid(&with(|b| b["screens"][0]["card"] = card.clone()));
        assert!(
            issues
                .iter()
                .any(|(pointer, _)| pointer.starts_with(&format!("{BLOCK}/screens/0/card"))),
            "{card}: {issues:?}"
        );
    }
}

#[test]
fn an_unknown_icon_is_a_pointer_into_plugin_json() {
    let issues = invalid(&with(|b| b["screens"][0]["icon"] = json!("rocket")));
    assert!(
        issues
            .iter()
            .any(|(pointer, _)| pointer == &format!("{BLOCK}/screens/0/icon")),
        "{issues:?}"
    );
}

#[test]
fn every_violation_is_listed_not_only_the_first() {
    let issues = invalid(&with(|b| {
        b["screens"][0]["title"] = json!("");
        b["screens"][0]["id"] = json!("Bad Id");
        b["extra"] = json!(1);
    }));
    let pointers: Vec<&str> = issues.iter().map(|(p, _)| p.as_str()).collect();
    assert!(
        pointers.contains(&format!("{BLOCK}/screens/0/title").as_str()),
        "{pointers:?}"
    );
    assert!(
        pointers.contains(&format!("{BLOCK}/screens/0/id").as_str()),
        "{pointers:?}"
    );
    assert!(
        pointers.contains(&BLOCK),
        "an unknown field points at the block: {pointers:?}"
    );
}

#[test]
fn a_title_of_twenty_five_characters_is_refused_and_twenty_four_pass() {
    let long = "x".repeat(25);
    assert!(matches!(
        manifest::check(&with(|b| b["screens"][0]["title"] = json!(long))),
        Checked::Invalid(_)
    ));
    let fits = "x".repeat(24);
    assert!(matches!(
        manifest::check(&with(|b| b["screens"][0]["title"] = json!(fits))),
        Checked::Ok(_)
    ));
}

fn all_permissions() -> Value {
    json!([
        { "kind": "sessions.read" },
        { "kind": "transcript.read", "sessions": "main" },
        { "kind": "tickets.read" },
        { "kind": "pins.read" },
        { "kind": "pins.write" },
        { "kind": "asks.read" },
        { "kind": "todos.read" },
        { "kind": "artifacts.read" },
        { "kind": "ecluse.read" },
        { "kind": "github.read", "owners": "any" },
        { "kind": "files.read", "paths": ["~/.lavish-axi/state.json", "/etc/hosts"] },
        { "kind": "network", "origins": ["https://avatars.githubusercontent.com"] },
        { "kind": "links", "origins": ["https://github.com"] },
        { "kind": "chat.cite" }
    ])
}

#[test]
fn every_permission_kind_the_contract_defines_is_accepted_with_its_scope() {
    let Checked::Ok(found) = manifest::check(&with(|b| b["permissions"] = all_permissions()))
    else {
        panic!("not ok");
    };
    assert_eq!(found.permissions.len(), 14);
    let owners = with(|b| {
        b["permissions"] = json!([{ "kind": "github.read", "owners": ["Les-Sherpas", "octocat"] }]);
    });
    assert!(matches!(manifest::check(&owners), Checked::Ok(_)));
}

#[test]
fn a_permission_the_contract_does_not_define_or_with_a_wrong_scope_is_refused_at_its_pointer() {
    for permission in [
        json!({ "kind": "network", "origins": ["https://a.example"], "extra": 1 }),
        json!({ "kind": "root" }),
        json!({ "kind": "github.read" }),
        json!({ "kind": "sessions.read", "sessions": "any" }),
    ] {
        let issues = invalid(&with(|b| b["permissions"] = json!([permission])));
        assert!(
            issues
                .iter()
                .any(|(p, _)| p.starts_with(&format!("{BLOCK}/permissions"))),
            "{permission}: {issues:?}"
        );
    }
}

#[test]
fn a_scope_that_cannot_hold_is_named_at_its_own_pointer() {
    for (permission, pointer) in [
        (
            json!({ "kind": "network", "origins": ["http://a.example"] }),
            "origins/0",
        ),
        (
            json!({ "kind": "links", "origins": ["https://a.example/path"] }),
            "origins/0",
        ),
        (
            json!({ "kind": "links", "origins": ["https://*.example"] }),
            "origins/0",
        ),
        (json!({ "kind": "links", "origins": [] }), "origins"),
        (
            json!({ "kind": "network", "origins": ["http://localhost:4387"] }),
            "origins/0",
        ),
        (
            json!({ "kind": "links", "origins": ["http://example.com:80"] }),
            "origins/0",
        ),
        (
            json!({ "kind": "links", "origins": ["http://localhost"] }),
            "origins/0",
        ),
        (
            json!({ "kind": "links", "origins": ["http://localhost:4387/session"] }),
            "origins/0",
        ),
        (
            json!({ "kind": "files.read", "paths": ["relative.md"] }),
            "paths/0",
        ),
        (
            json!({ "kind": "files.read", "paths": ["~/a/../b"] }),
            "paths/0",
        ),
        (
            json!({ "kind": "github.read", "owners": ["a/b"] }),
            "owners/0",
        ),
    ] {
        let issues = invalid(&with(|b| b["permissions"] = json!([permission])));
        assert!(
            issues
                .iter()
                .any(|(p, _)| p == &format!("{BLOCK}/permissions/0/{pointer}")),
            "{permission}: {issues:?}"
        );
    }
}

#[test]
fn a_links_origin_may_be_the_hosts_own_loopback_with_a_port() {
    let block = with(|b| {
        b["permissions"] = json!([{ "kind": "links",
            "origins": ["http://localhost:4387", "http://127.0.0.1:8080", "https://github.com"] }]);
    });
    assert!(
        matches!(manifest::check(&block), Checked::Ok(_)),
        "{:?}",
        invalid(&block)
    );
}

#[test]
fn a_permission_kind_is_listed_once() {
    let issues = invalid(&with(|b| {
        b["permissions"] = json!([
            { "kind": "links", "origins": ["https://a.example"] },
            { "kind": "links", "origins": ["https://b.example"] }
        ]);
    }));
    assert!(
        issues
            .iter()
            .any(|(p, m)| p == &format!("{BLOCK}/permissions/1/kind") && m.contains("twice")),
        "{issues:?}"
    );
}

// ---- grants ----

#[test]
fn the_components_of_a_package_are_its_skills_and_the_mcp_servers_omp_would_load() {
    use crate::plugins::grants::{Components, McpTransport};
    let dir = tempfile::tempdir().unwrap();
    for skill in ["b-skill", "a-skill"] {
        std::fs::create_dir_all(dir.path().join("skills").join(skill)).unwrap();
        std::fs::write(
            dir.path().join("skills").join(skill).join("SKILL.md"),
            "---\n---\n",
        )
        .unwrap();
    }
    std::fs::create_dir_all(dir.path().join("skills/no-skill-file")).unwrap();
    std::fs::write(
        dir.path().join("mcp.json"),
        json!({ "mcpServers": {
            "tool": { "type": "stdio", "command": "./bin/tool", "args": ["--x"], "env": { "K": "v" } },
            "remote": { "type": "streamable-http", "url": "https://mcp.example/x" },
            "odd": { "type": "carrier-pigeon" }
        } })
        .to_string(),
    )
    .unwrap();
    let found = Components::read(dir.path());
    assert_eq!(found.skills, ["a-skill", "b-skill"]);
    let names: Vec<_> = found.mcp_servers.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["remote", "tool"]);
    assert_eq!(found.mcp_servers[1].transport, McpTransport::Stdio);
    assert_eq!(found.mcp_servers[1].command.as_deref(), Some("./bin/tool"));
    assert_eq!(found.mcp_servers[1].args, ["--x"]);
    assert_eq!(
        found.mcp_servers[0].url.as_deref(),
        Some("https://mcp.example/x")
    );
    assert!(Components::read(&dir.path().join("missing")).is_empty());
}

#[test]
fn an_entry_outside_web_is_refused_whatever_its_spelling() {
    for entry in [
        "index.html",
        "web/../secret.html",
        "web//a.html",
        "web/",
        "../web/a.html",
        "web/a\\b.html",
        "/web/a.html",
    ] {
        let issues = invalid(&with(|b| b["screens"][0]["entry"] = json!(entry)));
        assert!(
            issues
                .iter()
                .any(|(p, _)| p == &format!("{BLOCK}/screens/0/entry")),
            "{entry}: {issues:?}"
        );
    }
    assert_eq!(
        manifest::web_relative("web/app/index.html"),
        Some("app/index.html")
    );
}

#[test]
fn a_screen_id_and_a_setting_key_are_unique_within_the_plugin() {
    let twice = invalid(&with(|b| {
        let screen = b["screens"][0].clone();
        b["screens"].as_array_mut().unwrap().push(screen);
        let setting = b["settings"][0].clone();
        b["settings"].as_array_mut().unwrap().push(setting);
    }));
    let pointers: Vec<&str> = twice.iter().map(|(p, _)| p.as_str()).collect();
    assert!(
        pointers.contains(&format!("{BLOCK}/screens/1/id").as_str()),
        "{pointers:?}"
    );
    assert!(
        pointers.contains(&format!("{BLOCK}/settings/4/key").as_str()),
        "{pointers:?}"
    );
}

#[test]
fn a_contract_this_host_does_not_serve_is_unsupported_whatever_else_the_block_says() {
    for (major, minor) in [(2, 0), (0, 0), (1, crate::plugins::CONTRACT_MINOR + 1)] {
        let found = manifest::check(&json!({
            "contract": { "major": major, "minor": minor },
            "screens": "a newer contract may change the shape"
        }));
        assert_eq!(
            found,
            Checked::Unsupported(ContractVersion { major, minor })
        );
    }
}

#[test]
fn a_block_without_a_readable_contract_is_invalid_not_unsupported() {
    let issues = invalid(&json!({ "screens": [] }));
    assert!(issues.iter().any(|(p, _)| p == BLOCK), "{issues:?}");
    let issues = invalid(&json!({ "contract": { "major": "one", "minor": 0 } }));
    assert!(
        issues.iter().any(|(p, _)| p.ends_with("/contract/major")),
        "{issues:?}"
    );
}

// ---- the committed contract ----

fn contract_file(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../contract/plugin/v1")
        .join(name)
}

fn held_to_committed(name: &str, generated: &Value) {
    let path = contract_file(name);
    let text = format!("{}\n", overlord_core::json::dumps(generated));
    if std::env::var("OVERLORD_PLUGIN_SCHEMA_BLESS").as_deref() == Ok("1") {
        std::fs::write(&path, &text).unwrap();
    }
    let committed = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        committed == text,
        "{} is not the schema the Rust types generate: run `just plugin-schemas`",
        path.display()
    );
}

#[test]
fn the_committed_manifest_schema_is_the_one_the_type_generates() {
    held_to_committed("manifest.schema.json", &manifest::schema());
}

#[test]
fn the_committed_bridge_schema_is_the_one_the_types_generate() {
    held_to_committed("bridge.schema.json", &bridge::schema());
}

#[test]
fn the_frames_the_web_posts_fit_the_bridge_schema() {
    let theme = json!({
        "scheme": "dark",
        "colours": { "primary": "rgb(1 2 3)" },
        "fonts": { "sans": "Geist", "mono": "Geist Mono" },
        "text_scale": 1.125
    });
    let samples = json!({
        "to_host": { "v": 1, "kind": "action", "token": "t", "id": 7,
            "action": { "a": "setBadge", "count": 3, "label": "notes" } },
        "to_frame": { "v": 1, "kind": "init",
            "host": { "overlord_version": "10.0.0", "contract": { "major": 1, "minor": 0 } },
            "plugin": { "id": "reference@overlord", "screen": "hello", "version": "1.0.0", "workspace": { "name": "w" } },
            "theme": theme, "surface": "card", "grants": ["links"],
            "permissions": [{ "kind": "links", "origins": ["https://github.com"] }] }
    });
    let validator = jsonschema::validator_for(&bridge::schema()).unwrap();
    let errors: Vec<String> = validator
        .iter_errors(&samples)
        .map(|e| e.to_string())
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    let bad = json!({ "to_host": { "v": 2, "kind": "ready", "token": "t" }, "to_frame": samples["to_frame"] });
    assert!(
        !validator.is_valid(&bad),
        "a bridge frame of another version is refused"
    );
    let typed: bridge::PluginBridgeToHost =
        serde_json::from_value(samples["to_host"].clone()).unwrap();
    assert!(matches!(
        typed,
        bridge::PluginBridgeToHost::Action { id: 7, .. }
    ));
    let call = json!({ "to_host": { "v": 1, "kind": "call", "token": "t", "id": 8, "op": "pins.list", "params": {} },
        "to_frame": samples["to_frame"] });
    assert!(
        validator.is_valid(&call),
        "a call frame names an operation of the contract"
    );
    let unknown = json!({ "to_host": { "v": 1, "kind": "call", "token": "t", "id": 8, "op": "sessions.kill", "params": {} },
        "to_frame": samples["to_frame"] });
    assert!(
        !validator.is_valid(&unknown),
        "an operation outside the contract is refused"
    );
    let open = json!({ "to_host": { "v": 1, "kind": "action", "token": "t", "id": 9,
        "action": { "a": "openUrl", "url": "https://github.com/x" } }, "to_frame": samples["to_frame"] });
    assert!(validator.is_valid(&open));
    let cite = json!({ "v": 1, "kind": "action", "token": "t", "id": 13,
        "action": { "a": "cite", "ref": "deploy-2", "title": "Ship the API", "facts": ["unlocks billing"] } });
    let frame = json!({ "to_host": cite, "to_frame": samples["to_frame"] });
    assert!(validator.is_valid(&frame), "contract 1.6: {cite}");
    for to_host in [
        json!({ "v": 1, "kind": "action", "token": "t", "id": 14,
            "action": { "a": "cite", "ref": "has space", "title": "x", "facts": [] } }),
        json!({ "v": 1, "kind": "action", "token": "t", "id": 15,
            "action": { "a": "cite", "ref": "r", "title": "", "facts": [] } }),
    ] {
        let frame = json!({ "to_host": to_host, "to_frame": samples["to_frame"] });
        assert!(
            !validator.is_valid(&frame),
            "a cite with a bad ref or an empty title is refused: {to_host}"
        );
    }
    for to_host in [
        json!({ "v": 1, "kind": "action", "token": "t", "id": 11,
            "action": { "a": "openArtifact", "id": "art-k3j9x2qd" } }),
        json!({ "v": 1, "kind": "call", "token": "t", "id": 12, "op": "files.read",
            "params": { "path": "~/.lavish-axi/state.json" } }),
    ] {
        let frame = json!({ "to_host": to_host, "to_frame": samples["to_frame"] });
        assert!(validator.is_valid(&frame), "contract 1.4: {to_host}");
    }
    let follow = json!({ "to_host": { "v": 1, "kind": "follow", "token": "t", "id": 10, "session": "Lead",
        "after": "c1" }, "to_frame": { "v": 1, "kind": "session-event", "session": "Lead",
        "event": { "type": "entry", "entry": { "at": 1, "role": "result", "text": "boom", "tool": "bash",
            "error": true, "from": null } } } });
    assert!(
        validator.is_valid(&follow),
        "{:?}",
        validator
            .iter_errors(&follow)
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
    );
    let reset = json!({ "to_host": follow["to_host"], "to_frame": { "v": 1, "kind": "session-event",
        "session": "Lead", "event": { "type": "reset", "reason": "the session restarted" } } });
    assert!(validator.is_valid(&reset));
    let unknown_role = json!({ "to_host": follow["to_host"], "to_frame": { "v": 1, "kind": "session-event",
        "session": "Lead", "event": { "type": "entry", "entry": { "at": 1, "role": "sudo", "text": "",
            "tool": null, "error": false, "from": null } } } });
    assert!(
        !validator.is_valid(&unknown_role),
        "a role outside the contract is refused"
    );
}

// ---- omp's list ----

fn plugin_dir(root: &Path, name: &str, plugin_json: Option<&Value>) -> std::path::PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(dir.join("web")).unwrap();
    std::fs::write(
        dir.join("web/index.html"),
        "<html><head></head><body>hi</body></html>",
    )
    .unwrap();
    std::fs::write(dir.join("web/main.js"), "console.log(1)").unwrap();
    if let Some(json) = plugin_json {
        std::fs::write(dir.join("plugin.json"), json.to_string()).unwrap();
    }
    dir
}

fn manifest_json(name: &str, block: &Value) -> Value {
    json!({ "name": name, "version": "1.0.0", "description": format!("{name} plugin"),
        "extensions": { "com.les-sherpas.overlord": block } })
}

fn omp_says(list: &Value) -> FakeExec {
    FakeExec::new().on("plugin list --json", Ran::ok(list.to_string()))
}

fn marketplace(id: &str, entries: &[(&str, &Path, &str)]) -> Value {
    json!({ "id": id, "scope": "user", "entries": entries.iter().map(|(scope, path, version)|
        json!({ "scope": scope, "installPath": path, "version": version, "installedAt": "2026-12-09T17:27:48.864Z" })
    ).collect::<Vec<_>>() })
}

#[test]
fn omps_list_is_read_into_the_plugins_that_carry_an_overlord_block() {
    let f = Fixture::new();
    let tmp = tempfile::tempdir().unwrap();
    let ours = plugin_dir(tmp.path(), "ours", Some(&manifest_json("ours", &block())));
    let broken = plugin_dir(
        tmp.path(),
        "broken",
        Some(&manifest_json(
            "broken",
            &with(|b| b["screens"][0]["icon"] = json!("nope")),
        )),
    );
    let future = plugin_dir(
        tmp.path(),
        "future",
        Some(&manifest_json(
            "future",
            &json!({ "contract": { "major": 2, "minor": 0 } }),
        )),
    );
    let foreign = plugin_dir(
        tmp.path(),
        "foreign",
        Some(&json!({ "name": "foreign", "extensions": { "other.ns": {} } })),
    );
    let bare = plugin_dir(tmp.path(), "bare", None);
    let npm_root = plugin_dir(
        tmp.path(),
        "npm-one",
        Some(&manifest_json("npm-one", &block())),
    );
    let list = json!({
        "npm": [
            { "name": "npm-one", "version": "2.0.0", "path": npm_root, "enabled": false, "manifest": { "x": 1 } }
        ],
        "marketplace": [
            marketplace("ours@market", &[("project", &foreign, "0.0.1"), ("user", &ours, "1.2.3")]),
            marketplace("broken@market", &[("user", &broken, "1.0.0")]),
            marketplace("future@market", &[("user", &future, "1.0.0")]),
            marketplace("foreign@market", &[("user", &foreign, "1.0.0")]),
            marketplace("bare@market", &[("user", &bare, "1.0.0")]),
            marketplace("empty@market", &[])
        ]
    });
    let exec = omp_says(&list);
    let plugins = Loader::list(&f.env, &exec).unwrap();
    let ids: Vec<&str> = plugins.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(
        ids,
        ["broken@market", "future@market", "npm-one", "ours@market"]
    );
    let by = |id: &str| plugins.iter().find(|p| p.id == id).unwrap();
    assert_eq!(
        by("ours@market").version,
        "1.2.3",
        "the user install is read, not the project one"
    );
    assert_eq!(
        by("ours@market").description.as_deref(),
        Some("ours plugin")
    );
    assert!(matches!(by("ours@market").state, PluginState::Ok(_)));
    assert!(
        by("ours@market").enabled,
        "omp's marketplace listing carries no flag: enabled"
    );
    assert!(!by("npm-one").enabled);
    assert!(matches!(by("broken@market").state, PluginState::Invalid(_)));
    assert_eq!(
        by("future@market").state,
        PluginState::Unsupported(ContractVersion { major: 2, minor: 0 })
    );
    let call = &exec.calls()[0];
    assert_eq!(&call.argv[1..], ["plugin", "list", "--json"]);
}

#[test]
fn a_shape_omp_does_not_print_is_a_typed_error_naming_the_field() {
    let f = Fixture::new();
    let cases = [
        (json!({ "npm": [] }), "marketplace"),
        (
            json!({ "npm": [], "marketplace": [{ "id": "a@b", "entries": [{ "scope": "user", "version": "1" }] }] }),
            "marketplace[0].entries[0].installPath",
        ),
        (
            json!({ "npm": [{ "name": "n", "version": "1" }], "marketplace": [] }),
            "npm[0].path",
        ),
        (
            json!({ "npm": [{ "name": "n", "version": 1, "path": "/p" }], "marketplace": [] }),
            "npm[0].version",
        ),
        (json!({ "npm": {}, "marketplace": [] }), "npm"),
    ];
    for (list, field) in cases {
        match Loader::list(&f.env, &omp_says(&list)) {
            Err(PluginListError::Shape {
                field: got,
                expected,
            }) => {
                assert_eq!(got, field, "{list}: {expected}");
            }
            other => panic!("{list}: {other:?}"),
        }
    }
}

#[test]
fn omp_failing_or_printing_no_json_is_a_typed_error() {
    let f = Fixture::new();
    let said = |ran: Ran| FakeExec::new().on("plugin list", ran);
    assert!(matches!(
        Loader::list(&f.env, &said(Ran::ok("Marketplace Plugins:\n"))),
        Err(PluginListError::NotJson(_))
    ));
    assert!(matches!(
        Loader::list(&f.env, &said(Ran::code(1).with_err("boom"))),
        Err(PluginListError::Run(_))
    ));
    let shape = Loader::list(&f.env, &omp_says(&json!({})))
        .unwrap_err()
        .to_string();
    assert!(
        shape.contains("`marketplace`") || shape.contains("`npm`"),
        "{shape}"
    );
}

// ---- the routes ----

struct Rig {
    fixture: Fixture,
    app: Router,
    web: As,
    tmp: tempfile::TempDir,
    dist: tempfile::TempDir,
}

fn rig() -> Rig {
    let fixture = Fixture::new();
    let tmp = tempfile::tempdir().unwrap();
    let dist = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dist.path().join("plugin-kit")).unwrap();
    std::fs::write(dist.path().join("plugin-kit/plugin.css"), ":root{--x:1}").unwrap();
    std::fs::write(dist.path().join("plugin-kit/plugin-bridge.js"), "// bridge").unwrap();
    let ours = plugin_dir(tmp.path(), "ours", Some(&manifest_json("ours", &block())));
    std::fs::write(tmp.path().join("secret.txt"), "secret").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(tmp.path().join("secret.txt"), ours.join("web/leak.txt")).unwrap();
    let broken = plugin_dir(
        tmp.path(),
        "broken",
        Some(&manifest_json(
            "broken",
            &with(|b| b["screens"][0]["icon"] = json!("nope")),
        )),
    );
    let list = json!({ "npm": [], "marketplace": [
        marketplace("ours@market", &[("user", &ours, "1.0.0")]),
        marketplace("broken@market", &[("user", &broken, "1.0.0")])
    ] });
    let mut deps = fixture.deps();
    deps.web = Some(Fixture::web());
    deps.web_dist = Some(dist.path().to_owned());
    deps.seams.plugins.exec = Some(Arc::new(omp_says(&list)));
    let session = sign_in(&fixture.open_db(), T0);
    Rig {
        fixture,
        app: app(deps),
        web: As::Session(session),
        tmp,
        dist,
    }
}

async fn fetch(app: &Router, path: &str) -> (StatusCode, HeaderMap, String) {
    let mut req = Request::builder()
        .method(Method::GET)
        .uri(path)
        .body(Body::empty())
        .unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            50_000,
        ))));
    let res = app.clone().oneshot(req).await.unwrap();
    let (status, headers) = (res.status(), res.headers().clone());
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    (
        status,
        headers,
        String::from_utf8_lossy(&bytes).into_owned(),
    )
}

async fn mint(rig: &Rig, id: &str, screen: &str) -> crate::tests::api_support::Answer {
    send(
        &rig.app,
        Method::POST,
        &format!("/api/plugins/{id}/frame"),
        &rig.web,
        Some(&json!({ "screen": screen }).to_string()),
    )
    .await
}

#[tokio::test]
async fn the_list_names_each_plugin_its_state_and_its_screens() {
    let rig = rig();
    let answer = send(&rig.app, Method::GET, "/api/plugins", &As::Bearer, None).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
    let json = answer.json();
    let plugins = json["plugins"].as_array().unwrap();
    assert_eq!(plugins.len(), 2);
    let broken = &plugins[0];
    assert_eq!(broken["id"], "broken@market");
    assert_eq!(broken["state"]["kind"], "invalid");
    assert_eq!(broken["screens"], json!([]));
    assert_eq!(
        broken["state"]["errors"][0]["pointer"],
        format!("{BLOCK}/screens/0/icon")
    );
    let ours = &plugins[1];
    assert_eq!(ours["state"], json!({ "kind": "ok" }));
    assert_eq!(
        ours["screens"],
        json!([{ "id": "hello", "title": "Hello", "icon": "puzzle", "placement": "resident", "order": 10, "fill": false, "card": null }])
    );
    assert_eq!(ours["enabled"], true);
}

#[tokio::test]
async fn a_shape_omp_does_not_print_is_a_409_naming_it() {
    let fixture = Fixture::new();
    let mut deps = fixture.deps();
    deps.seams.plugins.exec = Some(Arc::new(omp_says(&json!({ "npm": [] }))));
    let answer = send(&app(deps), Method::GET, "/api/plugins", &As::Bearer, None).await;
    assert_eq!(answer.status, StatusCode::CONFLICT);
    assert!(answer.error().contains("`marketplace`"), "{}", answer.text);
}

#[tokio::test]
async fn only_the_users_web_session_frames_a_screen_of_a_valid_plugin() {
    let rig = rig();
    let body = json!({ "screen": "hello" }).to_string();
    let bearer = send(
        &rig.app,
        Method::POST,
        "/api/plugins/ours@market/frame",
        &As::Bearer,
        Some(&body),
    )
    .await;
    assert_eq!(bearer.status, StatusCode::CONFLICT, "{}", bearer.text);
    assert_eq!(
        mint(&rig, "nope@market", "hello").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        mint(&rig, "ours@market", "nope").await.status,
        StatusCode::NOT_FOUND
    );
    let refused = mint(&rig, "broken@market", "hello").await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert!(
        refused.error().contains("no valid Overlord block"),
        "{}",
        refused.text
    );
    let framed = mint(&rig, "ours@market", "hello").await;
    assert_eq!(framed.status, StatusCode::OK, "{}", framed.text);
    let src = framed.json()["src"].as_str().unwrap().to_owned();
    assert!(src.starts_with("/plugins/v/"), "{src}");
    assert!(src.contains("/index.html?plugin_load_token="), "{src}");
    drop(rig.fixture);
}

#[tokio::test]
async fn a_frames_page_is_served_under_its_capability_with_the_sandbox_csp_and_the_kit_injected() {
    let rig = rig();
    let src = mint(&rig, "ours@market", "hello").await.json()["src"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, headers, body) = fetch(&rig.app, &src).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let cap = src["/plugins/v/".len()..].split('/').next().unwrap();
    assert_eq!(
        body,
        format!(
            "<html><head><link rel=\"stylesheet\" href=\"/plugins/v/{cap}/_overlord/plugin.css\"></head><body>hi<script src=\"/plugins/v/{cap}/_overlord/plugin-bridge.js\"></script></body></html>"
        )
    );
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    assert_eq!(header("content-security-policy").as_deref(), Some(CSP));
    assert_eq!(header("referrer-policy").as_deref(), Some("no-referrer"));
    assert_eq!(header("x-content-type-options").as_deref(), Some("nosniff"));
    assert_eq!(
        header("content-type").as_deref(),
        Some("text/html; charset=utf-8")
    );
    assert_eq!(
        header("cache-control").as_deref(),
        Some("private, max-age=31536000, immutable")
    );
    let (status, headers, body) = fetch(&rig.app, &format!("/plugins/v/{cap}/main.js")).await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, "console.log(1)"));
    assert_eq!(
        headers.get("content-type").and_then(|v| v.to_str().ok()),
        Some("text/javascript; charset=utf-8")
    );
    assert!(!CSP.contains("connect-src 'self'") && CSP.contains("connect-src 'none'"));
}

#[tokio::test]
async fn the_kit_is_served_from_the_web_build_and_never_cached() {
    let rig = rig();
    let src = mint(&rig, "ours@market", "hello").await.json()["src"]
        .as_str()
        .unwrap()
        .to_owned();
    let cap = src["/plugins/v/".len()..]
        .split('/')
        .next()
        .unwrap()
        .to_owned();
    let (status, headers, body) = fetch(
        &rig.app,
        &format!("/plugins/v/{cap}/_overlord/plugin-bridge.js"),
    )
    .await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, "// bridge"));
    assert_eq!(
        headers.get("cache-control").and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    assert_eq!(
        headers
            .get("access-control-allow-origin")
            .and_then(|v| v.to_str().ok()),
        Some("*")
    );
    for path in [
        "_overlord/missing.js",
        "_overlord/../../etc/passwd",
        "_overlord/sub/plugin.css",
    ] {
        let (status, ..) = fetch(&rig.app, &format!("/plugins/v/{cap}/{path}")).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
    assert!(rig.dist.path().join("plugin-kit/plugin.css").exists());
}

#[tokio::test]
async fn a_path_leaving_web_is_a_404_by_dot_dots_encoded_dots_and_symlinks() {
    let rig = rig();
    let src = mint(&rig, "ours@market", "hello").await.json()["src"]
        .as_str()
        .unwrap()
        .to_owned();
    let cap = src["/plugins/v/".len()..]
        .split('/')
        .next()
        .unwrap()
        .to_owned();
    for path in [
        "../plugin.json",
        "%2e%2e/plugin.json",
        "..%2fplugin.json",
        "a/../../plugin.json",
        "leak.txt",
        "missing.html",
        "%5Cmain.js",
        "main.js%00",
    ] {
        let (status, _, body) = fetch(&rig.app, &format!("/plugins/v/{cap}/{path}")).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}: {body}");
    }
    let (status, ..) = fetch(&rig.app, &format!("/plugins/v/{cap}/")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(rig.tmp.path().join("secret.txt").exists());
}

#[tokio::test]
async fn an_unknown_or_revoked_capability_opens_nothing() {
    let rig = rig();
    let src = mint(&rig, "ours@market", "hello").await.json()["src"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, ..) = fetch(&rig.app, "/plugins/v/nope/index.html").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(fetch(&rig.app, &src).await.0, StatusCode::OK);
    revoke_all(&rig.fixture.open_db(), "user").unwrap();
    assert_eq!(
        fetch(&rig.app, &src).await.0,
        StatusCode::NOT_FOUND,
        "a logout ends it"
    );
}

// ---- consent ----

struct Consent {
    app: Router,
    web: As,
    fixture: Fixture,
    dirs: std::path::PathBuf,
    _tmp: tempfile::TempDir,
}

/// Plugins with the given permissions, each a `<name>@m` listed by a scripted omp, and a signed-in web session.
fn consent_rig(plugins: &[(&str, Value)]) -> Consent {
    consent_rig_with(plugins, |exec| exec)
}

/// [`consent_rig`] whose scripted omp also answers what `script` adds (`gh auth token`).
fn consent_rig_with(
    plugins: &[(&str, Value)],
    script: impl FnOnce(FakeExec) -> FakeExec,
) -> Consent {
    let blocks: Vec<(&str, Value)> = plugins
        .iter()
        .map(|(name, permissions)| (*name, with(|b| b["permissions"] = permissions.clone())))
        .collect();
    block_rig(&blocks, script)
}

/// An age key pair for `f`'s secrets store, so a secret can be sealed and opened.
fn with_age_key(f: &mut Fixture) {
    #[expect(
        deprecated,
        reason = "the code under test opens X25519 identities only, so test keys are X25519"
    )]
    let identity = age::x25519::Identity::generate();
    let keys = f.world.root().join("keys.txt");
    std::fs::write(
        &keys,
        format!(
            "{}\n",
            age::secrecy::ExposeSecret::expose_secret(&identity.to_string())
        ),
    )
    .unwrap();
    f.env = f
        .env
        .clone()
        .with("SOPS_AGE_KEY_FILE", keys.to_string_lossy())
        .with(
            "OVERLORD_BACKUP_RECIPIENT",
            identity.to_public().to_string(),
        );
}

/// [`consent_rig_with`] for plugins given their whole Overlord block.
fn block_rig(plugins: &[(&str, Value)], script: impl FnOnce(FakeExec) -> FakeExec) -> Consent {
    let mut fixture = Fixture::new();
    with_age_key(&mut fixture);
    let tmp = tempfile::tempdir().unwrap();
    let mut listed = Vec::new();
    for (name, block) in plugins {
        let dir = plugin_dir(tmp.path(), name, Some(&manifest_json(name, block)));
        listed.push(marketplace(
            &format!("{name}@m"),
            &[("user", &dir, "1.0.0")],
        ));
    }
    let list = json!({ "npm": [], "marketplace": listed });
    let mut deps = fixture.deps();
    deps.web = Some(Fixture::web());
    deps.seams.stream.tick = Some(std::time::Duration::from_millis(20));
    deps.seams.plugins.exec = Some(Arc::new(script(omp_says(&list))));
    let session = sign_in(&fixture.open_db(), T0);
    Consent {
        app: app(deps),
        web: As::Session(session),
        dirs: tmp.path().to_owned(),
        fixture,
        _tmp: tmp,
    }
}

async fn plugin_view(c: &Consent, id: &str) -> Value {
    let list = send(&c.app, Method::GET, "/api/plugins", &As::Bearer, None).await;
    list.json()["plugins"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == id)
        .cloned()
        .unwrap_or_else(|| panic!("{id} not listed: {}", list.text))
}

async fn mint_for(c: &Consent, id: &str, body: &str) -> crate::tests::api_support::Answer {
    send(
        &c.app,
        Method::POST,
        &format!("/api/plugins/{id}/frame"),
        &c.web,
        Some(body),
    )
    .await
}

async fn allow(c: &Consent, id: &str, key: &str) -> crate::tests::api_support::Answer {
    send(
        &c.app,
        Method::POST,
        &format!("/api/plugins/{id}/allow"),
        &c.web,
        Some(&json!({ "grant_key": key }).to_string()),
    )
    .await
}

#[tokio::test]
async fn a_plugin_with_permissions_needs_review_until_the_user_allows_exactly_what_they_were_shown()
{
    let c = consent_rig(&[("asks", json!([{ "kind": "pins.read" }]))]);
    let before = plugin_view(&c, "asks@m").await;
    assert_eq!(before["grant"], "needs_review");
    assert_eq!(
        before["screens"].as_array().unwrap().len(),
        1,
        "the screen is listed so the dock can ask for the review"
    );
    assert_eq!(before["permissions"], json!([{ "kind": "pins.read" }]));
    assert_eq!(
        before["components"],
        json!({ "skills": [], "mcp_servers": [] })
    );
    let key = before["grant_key"].as_str().unwrap().to_owned();
    assert_eq!(key.len(), 64);
    let body = json!({ "screen": "hello" }).to_string();
    let refused = mint_for(&c, "asks@m", &body).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    assert!(
        refused.error().contains("needs the user's review"),
        "{}",
        refused.text
    );

    let stale = allow(&c, "asks@m", &"0".repeat(64)).await;
    assert_eq!(stale.status, StatusCode::CONFLICT);
    assert!(
        stale.error().contains("changed since the user reviewed"),
        "{}",
        stale.text
    );
    let bearer = send(
        &c.app,
        Method::POST,
        "/api/plugins/asks@m/allow",
        &As::Bearer,
        Some(&json!({ "grant_key": key }).to_string()),
    )
    .await;
    assert_eq!(
        bearer.status,
        StatusCode::CONFLICT,
        "only the web session allows"
    );

    let allowed = allow(&c, "asks@m", &key).await;
    assert_eq!(allowed.status, StatusCode::OK, "{}", allowed.text);
    assert_eq!(allowed.json()["grant"], "granted");
    assert_eq!(allowed.json()["screens"].as_array().unwrap().len(), 1);
    assert_eq!(mint_for(&c, "asks@m", &body).await.status, StatusCode::OK);
    drop(c.fixture);
}

#[tokio::test]
async fn an_upgrade_that_changes_permissions_or_components_asks_again_but_frame_code_does_not() {
    let c = consent_rig(&[("asks", json!([{ "kind": "pins.read" }]))]);
    let key = plugin_view(&c, "asks@m").await["grant_key"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(allow(&c, "asks@m", &key).await.status, StatusCode::OK);
    let dir = c.dirs.join("asks");

    std::fs::write(dir.join("web/main.js"), "console.log(2)").unwrap();
    assert_eq!(
        plugin_view(&c, "asks@m").await["grant"],
        "granted",
        "frame code only"
    );

    let skill = dir.join("skills/helper");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\n---\n").unwrap();
    let with_skill = plugin_view(&c, "asks@m").await;
    assert_eq!(
        with_skill["grant"], "needs_review",
        "a new skill runs unsandboxed in omp"
    );
    assert_eq!(with_skill["components"]["skills"], json!(["helper"]));
    std::fs::remove_dir_all(dir.join("skills")).unwrap();
    assert_eq!(
        plugin_view(&c, "asks@m").await["grant"],
        "granted",
        "back to what was allowed"
    );

    std::fs::write(
        dir.join("plugin.json"),
        manifest_json(
            "asks",
            &with(|b| {
                b["permissions"] = json!([{ "kind": "pins.read" }, { "kind": "pins.write" }]);
            }),
        )
        .to_string(),
    )
    .unwrap();
    assert_eq!(
        plugin_view(&c, "asks@m").await["grant"],
        "needs_review",
        "a new permission"
    );
    drop(c.fixture);
}

#[tokio::test]
async fn a_plugin_with_no_permission_and_no_component_has_nothing_to_review() {
    let c = consent_rig(&[("bare", json!([]))]);
    assert_eq!(plugin_view(&c, "bare@m").await["grant"], "granted");
    drop(c.fixture);
}

#[tokio::test]
async fn a_granted_network_origin_is_the_only_network_the_frame_gets() {
    let c = consent_rig(&[(
        "net",
        json!([{ "kind": "network", "origins": ["https://avatars.example", "https://img.example"] }]),
    )]);
    let key = plugin_view(&c, "net@m").await["grant_key"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(allow(&c, "net@m", &key).await.status, StatusCode::OK);
    // The dist folder is absent, so the page itself is the file to ask for.
    let src = send(
        &c.app,
        Method::POST,
        "/api/plugins/net@m/frame",
        &c.web,
        Some(&json!({ "screen": "hello" }).to_string()),
    )
    .await
    .json()["src"]
        .as_str()
        .unwrap()
        .to_owned();
    let (_, headers, _) = fetch(&c.app, &src).await;
    let csp = headers
        .get("content-security-policy")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(
        csp.contains("connect-src https://avatars.example https://img.example;"),
        "{csp}"
    );
    assert!(
        csp.contains("img-src 'self' data: blob: https://avatars.example https://img.example;"),
        "{csp}"
    );
    assert_eq!(frame::csp_for(&[]), CSP);
    drop(c.fixture);
}

// ---- /api/plugin/v1 ----

/// A call as plugin `plugin` through the bearer (the CLI's), whose session-less call the server checks like the host's.
async fn call_as(
    c: &Consent,
    method: Method,
    path: &str,
    plugin: Option<&str>,
) -> crate::tests::api_support::Answer {
    let headers: Vec<(&str, &str)> = plugin
        .map(|p| ("x-overlord-plugin", p))
        .into_iter()
        .collect();
    crate::tests::api_support::send_with(&c.app, method, path, &As::Bearer, None, &headers).await
}

const P: &str = "project=%2Ftest%2Fworkspace";

/// Whether an operation's `x-overlord-permission` needs no consent: it acts only on what the plugin is shown or keeps.
fn implicit(permission: &str) -> bool {
    ImplicitPermission::ALL
        .iter()
        .any(|implicit| implicit.as_str() == permission)
}

/// Every `/api/plugin/v1` operation of the generated document: method, path with its parameters filled, and the
/// permission it declares in `x-overlord-permission`.
fn v1_operations() -> Vec<(Method, String, String)> {
    let doc = crate::api::openapi::document();
    let mut ops = Vec::new();
    for (path, item) in doc["paths"].as_object().unwrap() {
        if !path.starts_with("/api/plugin/v1/") {
            continue;
        }
        for (method, op) in item.as_object().unwrap() {
            let permission = op["x-overlord-permission"]
                .as_str()
                .unwrap_or_else(|| panic!("{method} {path} declares no x-overlord-permission"))
                .to_owned();
            let filled = path
                .replace("{slug}", "t1")
                .replace("{id}", "nothing")
                .replace("{session}", "Lead");
            // files.read needs the file it reads: one `all_permissions` declares.
            let query = if filled == "/api/plugin/v1/files" {
                format!("{P}&path=~/.lavish-axi/state.json")
            } else {
                P.to_owned()
            };
            ops.push((
                Method::from_bytes(method.to_ascii_uppercase().as_bytes()).unwrap(),
                format!("{filled}?{query}"),
                permission,
            ));
        }
    }
    ops
}

#[tokio::test]
async fn an_operation_without_the_plugins_declared_permission_is_a_403_with_the_code_and_one_it_declared_is_not()
 {
    let all = all_permissions();
    let c = consent_rig(&[
        ("full", all.clone()),
        ("bare", json!([])),
        ("reads", json!([{ "kind": "sessions.read" }])),
    ]);
    for name in ["full", "reads"] {
        let key = plugin_view(&c, &format!("{name}@m")).await["grant_key"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(
            allow(&c, &format!("{name}@m"), &key).await.status,
            StatusCode::OK
        );
    }
    let ops = v1_operations();
    assert!(ops.len() >= 10, "{ops:?}");
    for (method, path, permission) in &ops {
        let bare = call_as(&c, method.clone(), path, Some("bare@m")).await;
        let full = call_as(&c, method.clone(), path, Some("full@m")).await;
        if implicit(permission) {
            assert_ne!(bare.status, StatusCode::FORBIDDEN, "{path}: {}", bare.text);
        } else {
            assert_eq!(
                bare.status,
                StatusCode::FORBIDDEN,
                "{method} {path}: {}",
                bare.text
            );
            assert_eq!(bare.json()["code"], "permission_denied", "{path}");
            assert!(bare.error().contains(permission.as_str()), "{}", bare.text);
        }
        assert_ne!(
            full.status,
            StatusCode::FORBIDDEN,
            "{method} {path}: {}",
            full.text
        );
        let reads = call_as(&c, method.clone(), path, Some("reads@m")).await;
        assert_eq!(
            reads.status == StatusCode::FORBIDDEN,
            !(implicit(permission) || permission == PermissionKind::SessionsRead.as_str()),
            "{method} {path}: {}",
            reads.text
        );
    }
    drop(c.fixture);
}

#[tokio::test]
async fn a_plugin_is_refused_unless_it_is_loaded_valid_and_reviewed() {
    let c = consent_rig(&[("stale", json!([{ "kind": "pins.read" }]))]);
    let path = format!("/api/plugin/v1/pins?{P}");
    let stale = call_as(&c, Method::GET, &path, Some("stale@m")).await;
    assert_eq!(stale.status, StatusCode::FORBIDDEN);
    assert!(
        stale.error().contains("needs the user's review"),
        "{}",
        stale.text
    );
    assert_eq!(
        call_as(&c, Method::GET, &path, Some("ghost@m"))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let unnamed = call_as(&c, Method::GET, &path, None).await;
    assert_eq!(unnamed.status, StatusCode::BAD_REQUEST);
    assert_eq!(unnamed.json()["code"], "invalid_params");
    let key = plugin_view(&c, "stale@m").await["grant_key"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(allow(&c, "stale@m", &key).await.status, StatusCode::OK);
    let pins = call_as(&c, Method::GET, &path, Some("stale@m")).await;
    assert_eq!(pins.status, StatusCode::OK, "{}", pins.text);
    drop(c.fixture);
}

#[tokio::test]
async fn the_reads_answer_with_the_workspaces_data_in_the_contracts_shapes() {
    let c = consent_rig(&[("full", all_permissions())]);
    crate::store::tickets::add(
        &c.fixture.open_db(),
        crate::tests::api_support::KEY,
        &crate::store::tickets::NewTicket {
            slug: "t1",
            title: "First",
            session: Some("Ann"),
            ..Default::default()
        },
        T0,
    )
    .unwrap();
    let key = plugin_view(&c, "full@m").await["grant_key"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(allow(&c, "full@m", &key).await.status, StatusCode::OK);
    let get = |path: String| {
        let c = &c;
        async move {
            call_as(
                c,
                Method::GET,
                &format!("/api/plugin/v1/{path}?{P}"),
                Some("full@m"),
            )
            .await
        }
    };
    let workspace = get("workspace".into()).await;
    assert_eq!(workspace.status, StatusCode::OK, "{}", workspace.text);
    assert_eq!(workspace.json()["key"], "/test/workspace");
    assert_eq!(workspace.json()["main_session"], "Lead");
    let sessions = get("sessions".into()).await.json();
    assert_eq!(sessions[0]["name"], "Lead");
    assert_eq!(sessions[0]["main"], true);
    let names: Vec<&str> = sessions
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"Ann") && names.contains(&"Bob"),
        "{names:?}"
    );
    let tickets = get("tickets".into()).await.json();
    assert_eq!(tickets[0]["slug"], "t1");
    assert_eq!(tickets[0]["session"], "Ann");
    let ann = sessions
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "Ann")
        .unwrap();
    assert_eq!(ann["ticket"], "t1");
    let one = get("tickets/t1".into()).await;
    assert_eq!(one.status, StatusCode::OK, "{}", one.text);
    assert_eq!(one.json()["slug"], "t1");
    assert_eq!(get("tickets/nope".into()).await.json()["code"], "not_found");
    assert_eq!(get("pins".into()).await.json(), json!([]));
    assert_eq!(get("asks".into()).await.json(), json!([]));
    assert_eq!(get("artifacts".into()).await.json(), json!([]));
    drop(c.fixture);
}

/// The main session `Lead`'s conversation on file: what the user asked, the agent's answer and a tool call that failed.
fn lead_conversation(c: &Consent) {
    let line = |v: Value| format!("{v}\n");
    let file = c.dirs.join("lead.jsonl");
    std::fs::write(
        &file,
        line(json!({ "id": "u1", "type": "message", "timestamp": "1970-01-01T00:00:01.000Z",
            "message": { "content": "check the board", "role": "user", "timestamp": 1000 } }))
            + &line(json!({ "id": "a1", "type": "message", "timestamp": "1970-01-01T00:00:02.000Z",
                "message": { "role": "assistant", "timestamp": 2000, "content": [
                    { "text": "reading it", "type": "text" },
                    { "arguments": { "path": "a.ts" }, "id": "c1", "name": "read", "type": "toolCall" } ] } }))
            + &line(json!({ "id": "r1", "type": "message", "timestamp": "1970-01-01T00:00:03.000Z",
                "message": { "content": [{ "text": "no such file", "type": "text" }], "role": "toolResult",
                    "timestamp": 3000, "toolCallId": "c1", "toolName": "read", "isError": true } })),
    )
    .unwrap();
    crate::store::sessions::set_session_file(
        &c.fixture.open_db(),
        crate::tests::api_support::KEY,
        "Lead",
        Some(file.to_str().unwrap()),
    )
    .unwrap();
}

#[tokio::test]
async fn the_main_sessions_conversation_reads_in_the_contracts_shape_and_another_session_only_with_any()
 {
    let c = consent_rig(&[
        (
            "journal",
            json!([{ "kind": "transcript.read", "sessions": "main" }]),
        ),
        (
            "watcher",
            json!([{ "kind": "transcript.read", "sessions": "any" }]),
        ),
    ]);
    for name in ["journal", "watcher"] {
        let key = plugin_view(&c, &format!("{name}@m")).await["grant_key"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(
            allow(&c, &format!("{name}@m"), &key).await.status,
            StatusCode::OK
        );
    }
    lead_conversation(&c);
    let read = |session: &'static str, plugin: &'static str| {
        let c = &c;
        async move {
            call_as(
                c,
                Method::GET,
                &format!("/api/plugin/v1/sessions/{session}/transcript?{P}"),
                Some(plugin),
            )
            .await
        }
    };
    let lead = read("Lead", "journal@m").await;
    assert_eq!(lead.status, StatusCode::OK, "{}", lead.text);
    assert_eq!(
        lead.json()["entries"],
        json!([
            { "at": 1000, "role": "user", "text": "check the board", "tool": null, "error": false, "from": null },
            { "at": 2000, "role": "assistant", "text": "reading it", "tool": null, "error": false, "from": null },
            { "at": 2000, "role": "tool", "text": "read: a.ts", "tool": "read", "error": false, "from": null },
            { "at": 3000, "role": "result", "text": "no such file", "tool": "read", "error": true, "from": null },
        ])
    );
    assert!(lead.json()["next"].as_str().is_some_and(|n| !n.is_empty()));

    let ann = read("Ann", "journal@m").await;
    assert_eq!(ann.status, StatusCode::FORBIDDEN, "{}", ann.text);
    assert_eq!(ann.json()["code"], "permission_denied");
    assert!(
        ann.error().contains("main session's conversation only"),
        "{}",
        ann.text
    );
    let unrecorded = read("Ann", "watcher@m").await;
    assert_eq!(
        unrecorded.status,
        StatusCode::NOT_FOUND,
        "{}",
        unrecorded.text
    );
    assert_eq!(unrecorded.json()["code"], "not_found");
    let stranger = read("Nobody", "watcher@m").await;
    assert_eq!(stranger.json()["code"], "not_found", "{}", stranger.text);
    drop(c.fixture);
}

#[tokio::test]
async fn marking_a_pin_done_needs_pins_write_and_is_audited() {
    let c = consent_rig(&[
        ("writer", json!([{ "kind": "pins.write" }])),
        ("reader", json!([{ "kind": "pins.read" }])),
    ]);
    for name in ["writer", "reader"] {
        let key = plugin_view(&c, &format!("{name}@m")).await["grant_key"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(
            allow(&c, &format!("{name}@m"), &key).await.status,
            StatusCode::OK
        );
    }
    let path = format!("/api/plugin/v1/pins/p1/done?{P}");
    let denied = call_as(&c, Method::POST, &path, Some("reader@m")).await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN, "{}", denied.text);
    let absent = call_as(&c, Method::POST, &path, Some("writer@m")).await;
    assert_eq!(absent.status, StatusCode::NOT_FOUND, "{}", absent.text);
    assert_eq!(absent.json()["code"], "not_found");
    let rows = crate::tests::api_support::audit_rows(&c.fixture.open_db());
    assert!(
        rows.iter()
            .any(|r| r.1 == "plugin.pins.done" && r.3 == "refused"),
        "{rows:?}"
    );
    drop(c.fixture);
}

#[tokio::test]
async fn todos_come_from_vigie_in_the_contracts_shape_with_what_a_message_screen_reads() {
    use overlord_testkit::fake_vigie::Answer;
    let c = consent_rig(&[("msgs", json!([{ "kind": "todos.read" }]))]);
    let key = plugin_view(&c, "msgs@m").await["grant_key"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(allow(&c, "msgs@m", &key).await.status, StatusCode::OK);
    let path = format!("/api/plugin/v1/todos?{P}&band=needs,hand&source=slack&sort=-age&limit=5");
    let off = call_as(&c, Method::GET, &path, Some("msgs@m")).await;
    assert_eq!(off.status, StatusCode::CONFLICT, "{}", off.text);
    assert_eq!(off.json()["code"], "unavailable");

    let fake = c.fixture.vigie();
    let mut todo = crate::tests::api_support::todo("a1", "new");
    todo["followups"] = json!([crate::tests::api_support::followup()]);
    todo["sources"] = json!([{ "channel": "slack", "msg_id": "m1", "permalink": "https://x.example/p",
        "sender": "Marie", "msg_ts": 5.0, "chat": "#general" }]);
    let page = json!({ "items": [todo], "total": 9,
        "counts": { "band": {}, "age": {}, "source": {}, "level": {}, "state": {}, "commitment": {} },
        "summary": { "bands": {}, "unseen_needs": 0 }, "next_cursor": null });
    fake.route("GET", "/v1/todos", Answer::json(200, &page));
    let answer = call_as(&c, Method::GET, &path, Some("msgs@m")).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
    let body = answer.json();
    assert_eq!(body["total"], 9);
    let item = &body["items"][0];
    assert_eq!(item["id"], "a1");
    assert_eq!(item["band"], "needs");
    assert_eq!(item["sources"][0]["chat"], "#general");
    assert_eq!(item["followups"][0]["kind"], "decision");
    assert_eq!(item["followups"][0]["state"], "ready");
    let asked = fake.requests();
    let query = asked.last().unwrap().query.clone();
    assert!(
        query.contains("band=needs%2Chand") || query.contains("band=needs,hand"),
        "{query}"
    );
    assert!(
        query.contains("limit=5") && query.contains("source=slack") && query.contains("sort=-age"),
        "{query}"
    );
    assert!(query.contains("viewer="), "{query}");
}

// ---- github.graphql ----

/// What the fake GitHub saw of each request: its `authorization` header and its JSON body.
type Seen = Arc<std::sync::Mutex<Vec<(String, Value)>>>;

/// GitHub's GraphQL endpoint answering every request with `status`, `headers` and `body`, recording what it saw.
fn fake_github(c: &Consent, status: u16, headers: &[(&str, &str)], body: &Value) -> Seen {
    let seen: Seen = Arc::default();
    let (log, body) = (Arc::clone(&seen), body.to_string().into_bytes());
    let headers: Vec<(String, String)> = headers
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    c.fixture.env.http_routes().serve(
        "https://api.github.com",
        overlord_core::http::HttpRoute::from_fn(move |request| {
            assert_eq!(request.uri().path(), "/graphql");
            let authorization = request
                .headers()
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_owned();
            let sent = serde_json::from_slice(request.body()).unwrap_or(Value::Null);
            log.lock().unwrap().push((authorization, sent));
            overlord_testkit::json_reply(status, &headers, body.clone())
        }),
    );
    seen
}

async fn allowed_github_rig(owners: Value) -> Consent {
    let c = consent_rig_with(
        &[("gh", json!([{ "kind": "github.read", "owners": owners }]))],
        |exec| {
            exec.on("gh auth token -u octo-bot", Ran::ok("tok-bot\n"))
                .on("gh auth token", Ran::ok("tok-active\n"))
        },
    );
    let key = plugin_view(&c, "gh@m").await["grant_key"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(allow(&c, "gh@m", &key).await.status, StatusCode::OK);
    c
}

async fn graphql(c: &Consent, body: Value) -> crate::tests::api_support::Answer {
    plugin_call(c, "gh@m", Method::POST, "github/graphql", Some(body)).await
}

#[tokio::test]
async fn a_query_reads_as_the_owners_account_and_a_mutation_or_an_owner_not_granted_is_refused_before_github()
 {
    let c = allowed_github_rig(json!(["Les-Sherpas"])).await;
    store_value(
        &c.fixture.open_db(),
        KEY,
        "github.accounts",
        "Les-Sherpas=octo-bot",
        T0,
    )
    .unwrap();
    let seen = fake_github(
        &c,
        200,
        &[],
        &json!({ "data": { "viewer": { "login": "octo-bot" } } }),
    );
    let query = "query($n: Int!) { viewer { login repositories(first: $n) { totalCount } } }";
    let read = graphql(
        &c,
        json!({ "owner": "les-sherpas", "query": query, "variables": { "n": 1 } }),
    )
    .await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.text);
    assert_eq!(
        read.json(),
        json!({ "data": { "viewer": { "login": "octo-bot" } },
                "token": { "kind": "account", "name": "octo-bot" } }),
        "the answer says whose token read"
    );
    assert_eq!(
        seen.lock().unwrap().clone(),
        [(
            "bearer tok-bot".to_owned(),
            json!({ "query": query, "variables": { "n": 1 } })
        )]
    );

    let mutation = graphql(
        &c,
        json!({ "owner": "Les-Sherpas", "query": "mutation { addStar(input: {starrableId: \"x\"}) { clientMutationId } }" }),
    )
    .await;
    assert_eq!(
        mutation.status,
        StatusCode::BAD_REQUEST,
        "{}",
        mutation.text
    );
    assert_eq!(mutation.json()["code"], "invalid_params");
    assert!(mutation.error().contains("mutation"), "{}", mutation.text);

    let elsewhere = graphql(
        &c,
        json!({ "owner": "acme", "query": "{ viewer { login } }" }),
    )
    .await;
    assert_eq!(
        elsewhere.status,
        StatusCode::FORBIDDEN,
        "{}",
        elsewhere.text
    );
    assert_eq!(elsewhere.json()["code"], "permission_denied");
    assert_eq!(
        seen.lock().unwrap().len(),
        1,
        "neither refusal reached GitHub"
    );
}

#[tokio::test]
async fn a_plugins_own_github_token_is_sent_instead_of_the_servers_accounts_until_removed() {
    let c = allowed_github_rig(json!("any")).await;
    store_value(
        &c.fixture.open_db(),
        KEY,
        "github.accounts",
        "acme=octo-bot",
        T0,
    )
    .unwrap();
    let seen = fake_github(
        &c,
        200,
        &[("x-oauth-scopes", "repo, read:org")],
        &json!({ "data": { "viewer": { "login": "own-bot" } } }),
    );
    let token = "/api/plugins/gh@m/github-token";
    let unset = send(&c.app, Method::GET, token, &c.web, None).await;
    assert_eq!(unset.status, StatusCode::OK, "{}", unset.text);
    assert_eq!(unset.json()["set"], false);
    assert_eq!(
        seen.lock().unwrap().len(),
        0,
        "an unset token asks GitHub nothing"
    );

    let set = send(
        &c.app,
        Method::PUT,
        token,
        &c.web,
        Some(&json!({ "token": "own-tok-0123456789abcdefWXYZ" }).to_string()),
    )
    .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.text);
    let view = set.json();
    assert_eq!(view["set"], true);
    assert_eq!(view["login"], "own-bot");
    assert_eq!(view["scopes"], json!(["repo", "read:org"]));
    assert_eq!(
        view["missing"],
        json!(["read:project"]),
        "a board read needs read:project"
    );
    assert_eq!(view["hint"], "WXYZ");
    assert!(
        !set.text.contains("own-tok-0123"),
        "the value never comes back: {}",
        set.text
    );

    let read = graphql(
        &c,
        json!({ "owner": "acme", "query": "{ viewer { login } }" }),
    )
    .await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.text);
    assert_eq!(
        seen.lock().unwrap().last().unwrap().0,
        "bearer own-tok-0123456789abcdefWXYZ",
        "the plugin's own token goes before the owner's gh account"
    );

    let gone = send(&c.app, Method::DELETE, token, &c.web, None).await;
    assert_eq!(gone.status, StatusCode::OK, "{}", gone.text);
    assert_eq!(gone.json()["set"], false);
    let again = graphql(&c, json!({ "owner": "acme", "query": "{ viewer { id } }" })).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.text);
    assert_eq!(
        seen.lock().unwrap().last().unwrap().0,
        "bearer tok-bot",
        "removed, the owner's gh account reads again"
    );
}

#[tokio::test]
async fn a_scope_refusal_reaches_the_plugin_once_with_the_needed_scope() {
    let c = allowed_github_rig(json!("any")).await;
    let field = |name: &str| {
        json!({ "type": "INSUFFICIENT_SCOPES", "message": format!(
        "The '{name}' field requires one of the following scopes: ['read:project'], but your token has only been \
         granted the: ['repo'] scopes." ) })
    };
    fake_github(
        &c,
        200,
        &[("x-oauth-scopes", "repo")],
        &json!({ "data": null, "errors": [field("number"), field("title"), field("number")] }),
    );
    let read = graphql(
        &c,
        json!({ "owner": "acme", "query": "{ viewer { login } }" }),
    )
    .await;
    assert_eq!(read.status, StatusCode::BAD_GATEWAY, "{}", read.text);
    let body = read.json();
    assert_eq!(
        body["github"],
        json!({ "kind": "missing_scope", "granted": ["repo"], "needed": ["read:project"],
                "token": { "kind": "account", "name": null } })
    );
    let words = body["error"].as_str().unwrap();
    assert_eq!(words.matches("read:project").count(), 1, "{words}");
}

#[tokio::test]
async fn the_sixty_first_github_call_in_a_minute_is_rate_limited() {
    let c = allowed_github_rig(json!("any")).await;
    let seen = fake_github(
        &c,
        200,
        &[],
        &json!({ "data": { "viewer": { "login": "me" } } }),
    );
    // Each call its own query: the same one would answer from its kept reply, unsent and uncounted.
    let body =
        |n: u32| json!({ "owner": "acme", "query": format!("{{ v{n}: viewer {{ login }} }}") });
    for n in 1..=60 {
        let answer = graphql(&c, body(n)).await;
        assert_eq!(answer.status, StatusCode::OK, "call {n}: {}", answer.text);
    }
    let over = graphql(&c, body(61)).await;
    assert_eq!(over.status, StatusCode::TOO_MANY_REQUESTS, "{}", over.text);
    assert_eq!(over.json()["code"], "rate_limited");
    assert_eq!(seen.lock().unwrap().len(), 60);
    assert_eq!(
        seen.lock().unwrap()[0].0,
        "bearer tok-active",
        "an owner github.accounts does not list reads as the active account"
    );
}

#[tokio::test]
async fn the_same_query_within_a_minute_answers_from_its_kept_reply_without_reaching_github() {
    let c = allowed_github_rig(json!("any")).await;
    let seen = fake_github(
        &c,
        200,
        &[],
        &json!({ "data": { "viewer": { "login": "me" } } }),
    );
    let body = json!({ "owner": "acme", "query": "{ viewer { login } }", "variables": { "n": 1 } });
    for _ in 0..5 {
        let answer = graphql(&c, body.clone()).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
        assert_eq!(
            answer.json(),
            json!({ "data": { "viewer": { "login": "me" } }, "token": { "kind": "account", "name": null } })
        );
    }
    assert_eq!(seen.lock().unwrap().len(), 1, "one read reached GitHub");
    let other =
        json!({ "owner": "acme", "query": "{ viewer { login } }", "variables": { "n": 2 } });
    assert_eq!(graphql(&c, other).await.status, StatusCode::OK);
    assert_eq!(
        seen.lock().unwrap().len(),
        2,
        "other variables are another read"
    );
}

#[tokio::test]
async fn under_the_reserve_a_plugin_waits_for_the_reset_without_reaching_github() {
    let c = allowed_github_rig(json!("any")).await;
    let reset = (crate::github_quota::wall_now() + 1800.0).ceil();
    let reset_text = format!("{reset}");
    let seen = fake_github(
        &c,
        200,
        &[
            ("x-ratelimit-remaining", "999"),
            ("x-ratelimit-reset", &reset_text),
            ("x-ratelimit-resource", "graphql"),
        ],
        &json!({ "data": { "viewer": { "login": "me" } } }),
    );
    let first = graphql(
        &c,
        json!({ "owner": "acme", "query": "{ a: viewer { login } }" }),
    )
    .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.text);
    let held = graphql(
        &c,
        json!({ "owner": "acme", "query": "{ b: viewer { login } }" }),
    )
    .await;
    assert_eq!(held.status, StatusCode::TOO_MANY_REQUESTS, "{}", held.text);
    assert_eq!(held.json()["code"], "rate_limited");
    assert!(
        held.error().contains("has 999 points left until"),
        "{}",
        held.text
    );
    assert_eq!(held.json()["github"]["kind"], "rate_limit");
    assert_eq!(
        held.json()["github"]["reset_ts"].as_f64(),
        Some(reset),
        "the reset in the reason, for the screen to say when"
    );
    assert_eq!(
        seen.lock().unwrap().len(),
        1,
        "the held call never reached GitHub"
    );
}

#[tokio::test]
async fn a_token_without_read_project_is_upstream_with_the_typed_missing_scope_reason() {
    let c = allowed_github_rig(json!("any")).await;
    fake_github(
        &c,
        200,
        &[("x-oauth-scopes", "repo, read:org")],
        &json!({ "data": { "organization": { "projectV2": null } }, "errors": [{
            "type": "INSUFFICIENT_SCOPES",
            "message": "Your token has not been granted the required scopes to execute this query."
        }] }),
    );
    let answer = graphql(
        &c,
        json!({ "owner": "Les-Sherpas", "query": "{ organization(login: \"Les-Sherpas\") { projectV2(number: 4) { id } } }" }),
    )
    .await;
    assert_eq!(answer.status, StatusCode::BAD_GATEWAY, "{}", answer.text);
    assert_eq!(answer.json()["code"], "upstream");
    assert_eq!(
        answer.json()["reason"],
        json!({ "kind": "missing_scope", "granted": ["repo", "read:org"] })
    );
}

// ---- ecluse.queues ----

/// A plugin `q@m` allowed `ecluse.read`, a fake écluse at `http://ecluse.test` answering `GET /v1/queues` with `status`
/// and `body`, and what it saw of each request's `authorization` header.
async fn allowed_ecluse_rig(
    status: u16,
    body: &Value,
) -> (Consent, Arc<std::sync::Mutex<Vec<String>>>) {
    let c = consent_rig(&[("q", json!([{ "kind": "ecluse.read" }]))]);
    let key = plugin_view(&c, "q@m").await["grant_key"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(allow(&c, "q@m", &key).await.status, StatusCode::OK);
    let seen: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let (log, body) = (Arc::clone(&seen), body.to_string().into_bytes());
    c.fixture.env.http_routes().serve(
        "http://ecluse.test",
        overlord_core::http::HttpRoute::from_fn(move |request| {
            assert_eq!(request.uri().path(), "/v1/queues");
            log.lock().unwrap().push(
                request
                    .headers()
                    .get("authorization")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default()
                    .to_owned(),
            );
            overlord_testkit::json_reply(status, &[], body.clone())
        }),
    );
    (c, seen)
}

fn ecluse_entry(id: i64, pr: u64, state: &str) -> Value {
    json!({
        "id": id, "queue": {"repo": "Les-Sherpas/overlord", "base": "main"}, "pr": pr, "head_sha": format!("h{pr}"),
        "title": format!("feat(web): change {pr} (#{pr})"), "message": "", "requested_by": "api:overlord for slot #3",
        "via_label": false, "state": state, "built_on": null,
        "candidate": if state == "queued" { Value::Null } else { json!(format!("c{pr}")) },
        "candidate_tree": null, "build_started": if state == "queued" { Value::Null } else { json!(1_700_000_100) },
        "landed_sha": null, "eject_reason": if state == "ejected" { json!("conflict") } else { Value::Null },
        "detail": if state == "ejected" { json!("conflict in web/src/a.ts") } else { Value::Null },
        "check_run_id": null, "reported": null, "label_cleared": true, "created": 1_700_000_000, "updated": 1_700_000_200,
    })
}

#[tokio::test]
async fn ecluse_queues_reads_every_queue_ecluse_s_token_sees_with_the_hosts_token() {
    let mut building = ecluse_entry(7, 12, "building");
    building["checks"] =
        json!([{"name": "pr / rust", "status": "pending", "url": "https://github.com/x"}]);
    let queue = |repo: &str| {
        json!({
            "queue": format!("{repo}#main"), "repo": repo, "base": "main", "depth": 1, "configured_depth": 3,
            "paused": false, "halted": null, "reds": 3, "queue_checks": ["pr / rust"], "admission_checks": [], "label": "ecluse",
            "health": {"last_ok": 1_700_000_300, "last_error": null},
            "entries": [building.clone(), ecluse_entry(8, 13, "queued")],
            "recent": [ecluse_entry(5, 10, "landed"), ecluse_entry(6, 11, "ejected")],
        })
    };
    // A batch-mode queue of a newer écluse: a carried entry, the probe that went red, and a state this overlordd does
    // not know yet, which reads as `unknown` instead of failing the whole read.
    let mut batch_queue = queue("Les-Sherpas/mimic");
    let mut probe = ecluse_entry(9, 14, "red");
    probe["eject_reason"] = json!("checks_failed");
    probe["detail"] = json!("pr / rust, on a batch of #15, #14");
    batch_queue["mode"] = json!("batch");
    batch_queue["batch_size"] = json!(2);
    batch_queue["configured_batch_size"] = json!(4);
    batch_queue["batch"] = json!({"passed": [], "building": null, "carries": [15, 14], "suspects": [14], "queued": [16]});
    batch_queue["entries"] = json!([
        ecluse_entry(10, 15, "batched"),
        probe,
        ecluse_entry(11, 16, "teleporting")
    ]);
    let (c, seen) =
        allowed_ecluse_rig(200, &json!([queue("Les-Sherpas/overlord"), batch_queue])).await;

    let db = c.fixture.open_db();
    store_value(&db, KEY, "merge.ecluse-url", "http://ecluse.test/", T0).unwrap();
    let off = plugin_call(&c, "q@m", Method::GET, "ecluse/queues", None).await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.text);
    assert_eq!(
        off.json(),
        json!({"configured": false, "error": null, "queues": []}),
        "no écluse token on this host: nothing to read écluse with"
    );
    assert!(seen.lock().unwrap().is_empty(), "nor is it asked");

    std::fs::write(c.fixture.world.state_dir().join("ecluse-token"), "tok-e\n").unwrap();
    let read = plugin_call(&c, "q@m", Method::GET, "ecluse/queues", None).await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.text);
    assert_eq!(seen.lock().unwrap().clone(), ["Bearer tok-e"]);
    let body = read.json();
    assert_eq!(body["error"], Value::Null);
    let queues = body["queues"].as_array().unwrap();
    assert_eq!(
        queues
            .iter()
            .map(|q| q["repo"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["Les-Sherpas/overlord", "Les-Sherpas/mimic"],
        "every queue écluse's token sees: {body}"
    );
    let q = &queues[0];
    assert_eq!(
        (
            &q["repo"],
            &q["depth"],
            &q["configured_depth"],
            &q["reds"],
            &q["last_pass_ok_ts"]
        ),
        (
            &json!("Les-Sherpas/overlord"),
            &json!(1),
            &json!(3),
            &json!(3),
            &json!(1_700_000_300)
        )
    );
    assert_eq!(
        q["entries"][0],
        json!({
            "id": 7, "pr": 12, "title": "feat(web): change 12 (#12)", "state": "building", "ecluse_state": "building",
            "head_sha": "h12",
            "candidate": "c12", "build_started_ts": 1_700_000_100, "eject_reason": null, "detail": null,
            "requested_by": "api:overlord for slot #3", "created_ts": 1_700_000_000, "updated_ts": 1_700_000_200,
            "checks": [{"name": "pr / rust", "status": "pending", "url": "https://github.com/x"}],
        })
    );
    assert_eq!(
        q["entries"][1]["checks"],
        json!([]),
        "an older écluse sends no checks"
    );
    assert_eq!(
        (&q["recent"][0]["pr"], &q["recent"][0]["eject_reason"]),
        (&json!(11), &json!("conflict")),
        "recent is newest first"
    );
    assert_eq!(
        (&q["mode"], &q["batch_size"], &q["batch"]),
        (&json!("stack"), &json!(1), &Value::Null),
        "an écluse before batch mode reads as a stack queue whose batch size is its depth"
    );

    let b = &queues[1];
    assert_eq!(
        (&b["mode"], &b["batch_size"], &b["batch"]),
        (
            &json!("batch"),
            &json!(2),
            &json!({"passed": [], "building": null, "carries": [15, 14], "suspects": [14], "queued": [16]})
        )
    );
    assert_eq!(
        b["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| (
                e["state"].as_str().unwrap(),
                e["ecluse_state"].as_str().unwrap()
            ))
            .collect::<Vec<_>>(),
        [
            ("building", "batched"),
            ("building", "red"),
            ("queued", "unknown")
        ],
        "`state` keeps contract 1.0's values for a screen written against them; `ecluse_state` says écluse's own, \
         `unknown` for one a newer écluse adds"
    );
    assert_eq!(
        (&b["entries"][1]["eject_reason"], &b["entries"][1]["detail"]),
        (
            &json!("checks_failed"),
            &json!("pr / rust, on a batch of #15, #14")
        ),
        "a red probe still in the queue carries its reason"
    );
}

#[tokio::test]
async fn ecluse_queues_says_why_ecluse_cannot_be_read_and_refuses_a_plugin_without_ecluse_read() {
    let (c, _) = allowed_ecluse_rig(401, &json!({"error": "unknown token"})).await;
    let db = c.fixture.open_db();
    store_value(&db, KEY, "merge.ecluse-url", "http://ecluse.test", T0).unwrap();
    std::fs::write(c.fixture.world.state_dir().join("ecluse-token"), "stale").unwrap();
    let refused = plugin_call(&c, "q@m", Method::GET, "ecluse/queues", None).await;
    assert_eq!(refused.status, StatusCode::OK, "{}", refused.text);
    assert_eq!(
        refused.json(),
        json!({"configured": true, "error": "écluse answered 401: unknown token", "queues": []})
    );

    let other = consent_rig(&[("p", json!([{ "kind": "pins.read" }]))]);
    let key = plugin_view(&other, "p@m").await["grant_key"]
        .as_str()
        .unwrap()
        .to_owned();
    allow(&other, "p@m", &key).await;
    let denied = plugin_call(&other, "p@m", Method::GET, "ecluse/queues", None).await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN, "{}", denied.text);
    assert_eq!(denied.json()["code"], "permission_denied");
}

// ---- storage, settings, live topics ----

async fn plugin_call(
    c: &Consent,
    plugin: &str,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> crate::tests::api_support::Answer {
    let url = format!("/api/plugin/v1/{path}");
    let url = if url.contains('?') {
        format!("{url}&{P}")
    } else {
        format!("{url}?{P}")
    };
    crate::tests::api_support::send_with(
        &c.app,
        method,
        &url,
        &As::Bearer,
        body.map(|b| b.to_string()).as_deref(),
        &[("x-overlord-plugin", plugin)],
    )
    .await
}

#[tokio::test]
async fn a_plugin_stores_reads_lists_and_deletes_its_own_values_and_no_other_plugin_sees_them() {
    let c = consent_rig(&[("one", json!([])), ("two", json!([]))]);
    let set = plugin_call(
        &c,
        "one@m",
        Method::PUT,
        "storage/value",
        Some(json!({ "key": "cache/a", "value": { "n": [1, 2] } })),
    )
    .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.text);
    assert!(set.json()["used_bytes"].as_u64().unwrap() > 0);
    let got = plugin_call(
        &c,
        "one@m",
        Method::GET,
        "storage/value?key=cache%2Fa",
        None,
    )
    .await;
    assert_eq!(got.json()["value"], json!({ "n": [1, 2] }));
    let keys = plugin_call(
        &c,
        "one@m",
        Method::GET,
        "storage/keys?prefix=cache%2F",
        None,
    )
    .await
    .json();
    assert_eq!(keys["keys"][0]["key"], "cache/a");
    assert_eq!(keys["quota_bytes"], 1_048_576);
    let other = plugin_call(
        &c,
        "two@m",
        Method::GET,
        "storage/value?key=cache%2Fa",
        None,
    )
    .await;
    assert_eq!(other.status, StatusCode::NOT_FOUND);
    assert_eq!(other.json()["code"], "not_found");
    assert_eq!(
        plugin_call(&c, "two@m", Method::GET, "storage/keys", None)
            .await
            .json()["keys"],
        json!([])
    );
    let gone = plugin_call(
        &c,
        "one@m",
        Method::DELETE,
        "storage/value?key=cache%2Fa",
        None,
    )
    .await;
    assert_eq!(gone.json()["deleted"], true);
    let again = plugin_call(
        &c,
        "one@m",
        Method::DELETE,
        "storage/value?key=cache%2Fa",
        None,
    )
    .await;
    assert_eq!(again.json()["deleted"], false);
    let rows = crate::tests::api_support::audit_rows(&c.fixture.open_db());
    assert!(rows.iter().any(|r| r.1 == "plugin.storage.set"), "{rows:?}");
}

#[tokio::test]
async fn a_write_past_one_mib_is_invalid_params_naming_the_limit_and_a_replacement_is_counted_once()
{
    let c = consent_rig(&[("big", json!([]))]);
    let chunk = "x".repeat(600 * 1024);
    let put = |key: &str, text: &str| {
        plugin_call(
            &c,
            "big@m",
            Method::PUT,
            "storage/value",
            Some(json!({ "key": key, "value": text })),
        )
    };
    assert_eq!(put("a", &chunk).await.status, StatusCode::OK);
    let over = put("b", &chunk).await;
    assert_eq!(over.status, StatusCode::BAD_REQUEST, "{}", over.text);
    assert_eq!(over.json()["code"], "invalid_params");
    assert!(over.error().contains("1048576"), "{}", over.text);
    assert_eq!(
        put("a", &chunk).await.status,
        StatusCode::OK,
        "rewriting a key replaces its bytes"
    );
    let bad = plugin_call(
        &c,
        "big@m",
        Method::PUT,
        "storage/value",
        Some(json!({ "key": "a\nb", "value": 1 })),
    )
    .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST, "{}", bad.text);
}

async fn read(c: &Consent) -> crate::tests::api_support::Answer {
    plugin_call(c, "cfg@m", Method::GET, "settings", None).await
}
async fn set_in(c: &Consent, key: &str, value: Value) -> crate::tests::api_support::Answer {
    send(
        &c.app,
        Method::PUT,
        &format!("/api/plugins/cfg@m/settings/{key}?{P}"),
        &c.web,
        Some(&json!({ "value": value }).to_string()),
    )
    .await
}

#[tokio::test]
async fn a_user_sets_a_plugins_setting_per_workspace_and_the_plugin_reads_it_through_settings_get()
{
    let c = consent_rig(&[("cfg", json!([]))]);
    assert_eq!(
        read(&c).await.json()["values"],
        json!({ "board": "a/4", "days": null, "dense": null, "sort": null }),
        "defaults, null where none is declared"
    );
    let set = |key: &'static str, value: Value| set_in(&c, key, value);
    let ok = set("board", json!("org/9")).await;
    assert_eq!(ok.status, StatusCode::OK, "{}", ok.text);
    assert_eq!(ok.json()["values"]["board"], "org/9");
    assert_eq!(set("days", json!(7)).await.status, StatusCode::OK);
    assert_eq!(set("dense", json!(true)).await.status, StatusCode::OK);
    assert_eq!(set("sort", json!("a")).await.status, StatusCode::OK);
    let values = read(&c).await.json()["values"].clone();
    assert_eq!(
        values,
        json!({ "board": "org/9", "days": 7, "dense": true, "sort": "a" })
    );
    for (key, value) in [
        ("board", json!("no slash")),
        ("days", json!(31)),
        ("days", json!("7")),
        ("dense", json!("yes")),
        ("sort", json!("z")),
    ] {
        let bad = set(key, value.clone()).await;
        assert_eq!(
            bad.status,
            StatusCode::BAD_REQUEST,
            "{key} {value}: {}",
            bad.text
        );
    }
    assert_eq!(set("nope", json!(1)).await.status, StatusCode::NOT_FOUND);
    let reset = set("board", Value::Null).await;
    assert_eq!(reset.json()["values"]["board"], "a/4");
    let by_bearer = send(
        &c.app,
        Method::PUT,
        &format!("/api/plugins/cfg@m/settings/board?{P}"),
        &As::Bearer,
        Some(&json!({ "value": "x/1" }).to_string()),
    )
    .await;
    assert_eq!(
        by_bearer.status,
        StatusCode::CONFLICT,
        "only the web session sets"
    );
    let listed = plugin_view(&c, "cfg@m").await;
    assert_eq!(listed["settings"][0]["key"], "board");
    let other_workspace = send(
        &c.app,
        Method::GET,
        "/api/plugins/cfg@m/settings?project=%2Fnowhere",
        &As::Bearer,
        None,
    )
    .await;
    assert_eq!(other_workspace.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_stored_setting_that_no_longer_fits_its_declaration_reads_as_the_default() {
    let c = consent_rig(&[("cfg", json!([]))]);
    crate::store::stored::store_value(
        &c.fixture.open_db(),
        crate::tests::api_support::KEY,
        "plugin.cfg@m.board",
        "no slash",
        T0,
    )
    .unwrap();
    let values = plugin_call(&c, "cfg@m", Method::GET, "settings", None)
        .await
        .json()["values"]
        .clone();
    assert_eq!(values["board"], "a/4");
}

#[tokio::test]
async fn the_streams_plugin_topic_moves_with_the_plugins_storage_and_settings_and_no_other() {
    use crate::tests::api_stream::Wire;
    use std::time::Duration;
    let c = consent_rig(&[("live", json!([])), ("quiet", json!([]))]);
    plugin_view(&c, "live@m").await;
    let mut wire = Wire::open(&c.app).await;
    assert_eq!(wire.changed(Duration::from_millis(300)).await, None);
    plugin_call(
        &c,
        "live@m",
        Method::PUT,
        "storage/value",
        Some(json!({ "key": "k", "value": 1 })),
    )
    .await;
    let topics = wire
        .changed(Duration::from_secs(5))
        .await
        .expect("storage moved");
    assert!(topics.contains(&"plugin:live@m".to_owned()), "{topics:?}");
    assert!(!topics.contains(&"plugin:quiet@m".to_owned()), "{topics:?}");
    send(
        &c.app,
        Method::PUT,
        &format!("/api/plugins/live@m/settings/dense?{P}"),
        &c.web,
        Some(&json!({ "value": true }).to_string()),
    )
    .await;
    let topics = wire
        .changed(Duration::from_secs(5))
        .await
        .expect("a setting moved");
    assert!(topics.contains(&"plugin:live@m".to_owned()), "{topics:?}");
    plugin_call(&c, "live@m", Method::DELETE, "storage/value?key=k", None).await;
    let topics = wire
        .changed(Duration::from_secs(5))
        .await
        .expect("a delete moved");
    assert!(topics.contains(&"plugin:live@m".to_owned()), "{topics:?}");
}

#[tokio::test]
async fn the_streams_artifacts_topic_moves_when_an_artifact_is_published() {
    use crate::tests::api_stream::Wire;
    use std::time::Duration;
    let c = consent_rig(&[]);
    let mut wire = Wire::open(&c.app).await;
    assert_eq!(wire.changed(Duration::from_millis(300)).await, None);
    let file = c.dirs.join("page.html");
    std::fs::write(&file, "<p>x</p>").unwrap();
    crate::lavish::store::publish(
        &c.fixture.open_db(),
        crate::tests::api_support::KEY,
        &crate::lavish::store::NewArtifact {
            session: "Ann",
            slug: None,
            file: &file,
            title: "Page",
            lavish_key: "k1",
        },
        T0,
    )
    .unwrap();
    let topics = wire
        .changed(Duration::from_secs(5))
        .await
        .expect("a publish");
    assert!(topics.contains(&"artifacts".to_owned()), "{topics:?}");
}

#[tokio::test]
async fn the_files_topic_follows_the_declared_files_and_globs_only() {
    use crate::tests::api_stream::Wire;
    use std::time::Duration;
    let tmp = tempfile::tempdir().unwrap();
    let watched = tmp.path().join("notes");
    std::fs::create_dir_all(&watched).unwrap();
    std::fs::write(watched.join("a.md"), "1").unwrap();
    let c = consent_rig(&[(
        "files",
        json!([{ "kind": "files.read", "paths": [format!("{}/*.md", watched.display())] }]),
    )]);
    plugin_view(&c, "files@m").await;
    let mut wire = Wire::open(&c.app).await;
    assert_eq!(wire.changed(Duration::from_millis(300)).await, None);
    std::fs::write(watched.join("other.txt"), "1").unwrap();
    assert_eq!(
        wire.changed(Duration::from_millis(300)).await,
        None,
        "a file the declaration does not match"
    );
    std::fs::write(watched.join("b.md"), "1").unwrap();
    let topics = wire
        .changed(Duration::from_secs(5))
        .await
        .expect("a new match");
    assert!(
        topics.contains(&"plugin-files:files@m".to_owned()),
        "{topics:?}"
    );
}

/// Allows `id`'s permissions as the user would, from the key `/api/plugins` shows.
async fn allowed(c: &Consent, id: &str) {
    let key = plugin_view(c, id).await["grant_key"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(allow(c, id, &key).await.status, StatusCode::OK);
}

#[tokio::test]
async fn files_read_returns_a_declared_file_and_refuses_every_other_path() {
    let tmp = tempfile::tempdir().unwrap();
    let notes = tmp.path().join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(notes.join("a.md"), "# A\n").unwrap();
    std::fs::write(notes.join("secret.txt"), "no").unwrap();
    let c = consent_rig(&[
        (
            "reader",
            json!([{ "kind": "files.read",
                "paths": [format!("{}/*.md", notes.display()), "~/.lavish-axi/state.json"] }]),
        ),
        ("bare", json!([])),
    ]);
    allowed(&c, "reader@m").await;
    let home = c.fixture.env.home();
    std::fs::create_dir_all(home.join(".lavish-axi")).unwrap();
    std::fs::write(home.join(".lavish-axi/state.json"), r#"{"sessions":{}}"#).unwrap();
    let read = |plugin: &'static str, path: String| {
        let c = &c;
        async move { plugin_call(c, plugin, Method::GET, &format!("files?path={path}"), None).await }
    };
    let notes = notes.display();

    let a = read("reader@m", format!("{notes}/a.md")).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.text);
    assert_eq!(a.json()["path"], format!("{notes}/a.md"));
    assert_eq!(a.json()["text"], "# A\n");
    assert_eq!(a.json()["bytes"], 4);
    assert!(a.json()["modified_ts"].as_f64().unwrap() > 0.0);
    for spelling in [
        "~/.lavish-axi/state.json".to_owned(),
        format!("{}/.lavish-axi/state.json", home.display()),
    ] {
        let state = read("reader@m", spelling.clone()).await;
        assert_eq!(state.status, StatusCode::OK, "{spelling}: {}", state.text);
        assert_eq!(state.json()["text"], r#"{"sessions":{}}"#);
    }

    for undeclared in [
        format!("{notes}/secret.txt"),
        format!("{notes}/../notes/a.md"),
        format!("{notes}/sub/a.md"),
        "~/.lavish-axi/other.json".to_owned(),
        "notes/a.md".to_owned(),
    ] {
        let refused = read("reader@m", undeclared.clone()).await;
        assert_eq!(
            refused.status,
            StatusCode::FORBIDDEN,
            "{undeclared}: {}",
            refused.text
        );
        assert_eq!(refused.json()["code"], "permission_denied", "{undeclared}");
        assert!(
            refused
                .error()
                .contains("not a file plugin `reader@m` declared"),
            "{}",
            refused.text
        );
    }
    let bare = read("bare@m", format!("{notes}/a.md")).await;
    assert_eq!(bare.status, StatusCode::FORBIDDEN, "{}", bare.text);
    assert_eq!(bare.json()["code"], "permission_denied");

    let missing = read("reader@m", format!("{notes}/b.md")).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND, "{}", missing.text);
    assert_eq!(missing.json()["code"], "not_found");

    let max = crate::plugins::files::READ_MAX_BYTES;
    std::fs::write(
        tmp.path().join("notes/big.md"),
        vec![b'x'; usize::try_from(max + 1).unwrap()],
    )
    .unwrap();
    let big = read("reader@m", format!("{notes}/big.md")).await;
    assert_eq!(big.status, StatusCode::SERVICE_UNAVAILABLE, "{}", big.text);
    assert_eq!(big.json()["code"], "unavailable");
    assert!(big.error().contains(&max.to_string()), "{}", big.text);
    drop(c.fixture);
}

/// Publishes an artifact of `Ann` titled `title`, its lavish session `key`, at `T0`.
fn publish_page(c: &Consent, title: &str, key: &str) {
    let file = c.dirs.join(format!("{key}.html"));
    std::fs::write(&file, "<p>x</p>").unwrap();
    crate::lavish::store::publish(
        &c.fixture.open_db(),
        crate::tests::api_support::KEY,
        &crate::lavish::store::NewArtifact {
            session: "Ann",
            slug: Some("t1"),
            file: &file,
            title,
            lavish_key: key,
        },
        T0,
    )
    .unwrap();
}

#[tokio::test]
async fn artifacts_say_which_open_pages_wait_on_the_users_decision_from_overlords_lavish_state() {
    let c = consent_rig(&[("decisions", json!([{ "kind": "artifacts.read" }]))]);
    allowed(&c, "decisions@m").await;
    publish_page(&c, "Waits", "k-wait");
    publish_page(&c, "Answered", "k-answered");
    publish_page(&c, "Fresh", "k-fresh");
    let state = c.fixture.world.state_dir().join("lavish/state.json");
    std::fs::create_dir_all(state.parent().unwrap()).unwrap();
    std::fs::write(
        &state,
        r#"{"sessions":{
          "k-wait":{"status":"open","pending_prompts":0,"updated_at":"2027-01-15T08:00:00Z","chat":[{"role":"assistant"}]},
          "k-answered":{"status":"open","pending_prompts":0,"updated_at":"2027-01-15T09:00:00Z","chat":[{"role":"user"}]}}}"#,
    )
    .unwrap();
    let listed = plugin_call(&c, "decisions@m", Method::GET, "artifacts", None).await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.text);
    let by_title = |title: &str| {
        listed
            .json()
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["title"] == title)
            .cloned()
            .unwrap_or_else(|| panic!("{title}: {}", listed.text))
    };
    let waits = by_title("Waits");
    assert_eq!(waits["waiting_on_user"], true);
    assert_eq!(
        waits["waiting_since_ts"].as_f64(),
        overlord_core::state::parse_ts("2027-01-15T08:00:00Z").ok()
    );
    let answered = by_title("Answered");
    assert_eq!(answered["waiting_on_user"], false);
    assert_eq!(answered["waiting_since_ts"], Value::Null);
    let fresh = by_title("Fresh");
    assert_eq!(
        (
            fresh["waiting_on_user"].clone(),
            fresh["waiting_since_ts"].as_f64()
        ),
        (json!(true), Some(T0)),
        "a page lavish holds no session for yet waits since it was published"
    );
    drop(c.fixture);
}

#[tokio::test]
async fn the_streams_artifacts_topic_moves_when_overlords_lavish_state_does() {
    use crate::tests::api_stream::Wire;
    use std::time::Duration;
    let c = consent_rig(&[]);
    let state = c.fixture.world.state_dir().join("lavish/state.json");
    std::fs::create_dir_all(state.parent().unwrap()).unwrap();
    let mut wire = Wire::open(&c.app).await;
    assert_eq!(wire.changed(Duration::from_millis(300)).await, None);
    std::fs::write(&state, r#"{"sessions":{}}"#).unwrap();
    let topics = wire
        .changed(Duration::from_secs(5))
        .await
        .expect("an answer in lavish");
    assert!(topics.contains(&"artifacts".to_owned()), "{topics:?}");
}

#[test]
fn a_setting_that_suggests_github_projects_needs_a_github_read() {
    let suggesting = |b: &mut Value| {
        b["contract"]["minor"] = json!(9);
        b["settings"][0]["suggest"] = json!("github-projects");
    };
    let issues = invalid(&with(suggesting));
    assert_eq!(
        issues.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>(),
        [format!("{BLOCK}/settings/0/suggest").as_str()],
        "{issues:?}"
    );
    let Checked::Ok(m) = manifest::check(&with(|b| {
        suggesting(b);
        b["permissions"] = json!([{ "kind": "github.read", "owners": "any" }]);
    })) else {
        panic!("valid block");
    };
    assert!(matches!(
        m.settings[0],
        manifest::SettingDecl::Text {
            suggest: Some(manifest::SettingSuggest::GithubProjects),
            ..
        }
    ));
    let unknown = invalid(&with(|b| {
        b["settings"][0]["suggest"] = json!("jira-boards");
    }));
    assert!(
        unknown
            .iter()
            .any(|(p, _)| p.starts_with(&format!("{BLOCK}/settings/0"))),
        "{unknown:?}"
    );
}

#[tokio::test]
async fn a_board_setting_suggests_the_open_projects_each_account_reads_once_each_and_a_refusal_is_a_note()
 {
    let suggesting = with(|b| {
        b["contract"]["minor"] = json!(9);
        b["permissions"] = json!([{ "kind": "github.read", "owners": ["loup", "Les-Sherpas"] }]);
        b["settings"][0]["suggest"] = json!("github-projects");
    });
    let c = block_rig(&[("gh", suggesting)], |exec| {
        exec.on("gh auth token -u octo-bot", Ran::ok("tok-bot\n"))
            .on(
                "gh auth token -u gone",
                Ran::code(1).with_err("no account gone"),
            )
            .on("gh auth token", Ran::ok("tok-active\n"))
    });
    store_value(
        &c.fixture.open_db(),
        KEY,
        "github.accounts",
        "Les-Sherpas=octo-bot,acme=octo-bot,other=gone",
        T0,
    )
    .unwrap();
    let owner = |login: &str, projects: Value| json!({ "login": login, "projectsV2": { "nodes": projects } });
    let seen: Seen = Arc::default();
    let log = Arc::clone(&seen);
    c.fixture.env.http_routes().serve(
        "https://api.github.com",
        overlord_core::http::HttpRoute::from_fn(move |request| {
            let authorization = request
                .headers()
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_owned();
            let sent = serde_json::from_slice(request.body()).unwrap_or(Value::Null);
            log.lock().unwrap().push((authorization.clone(), sent));
            let sherpas = owner(
                "Les-Sherpas",
                json!([{ "number": 4, "title": "Product board", "closed": false },
                       { "number": 1, "title": "Archived", "closed": true }]),
            );
            let body = if authorization == "bearer tok-active" {
                let mut viewer = owner(
                    "loup",
                    json!([{ "number": 2, "title": "Home", "closed": false }]),
                );
                viewer["organizations"] = json!({ "nodes": [sherpas] });
                json!({ "data": { "viewer": viewer } })
            } else {
                let mut viewer = owner("octo-bot", json!([]));
                viewer["organizations"] = json!({ "nodes": [sherpas,
                    owner("acme", json!([{ "number": 9, "title": "Not granted", "closed": false }])),
                    { "login": "saml", "projectsV2": null }] });
                json!({ "data": { "viewer": viewer },
                    "errors": [{ "type": "FORBIDDEN", "message": "protected by SAML" }] })
            };
            overlord_testkit::json_reply(200, &[], body.to_string().into_bytes())
        }),
    );
    let answer = send(
        &c.app,
        Method::GET,
        &format!("/api/plugins/gh@m/settings/board/suggestions?{P}"),
        &c.web,
        None,
    )
    .await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
    assert_eq!(
        answer.json()["suggestions"],
        json!([
            { "value": "loup/2", "label": "Home", "detail": "loup/2" },
            { "value": "Les-Sherpas/4", "label": "Product board", "detail": "Les-Sherpas/4" }
        ]),
        "open projects only, each once, of owners github.read covers"
    );
    let notes = answer.json()["notes"].clone();
    let notes: Vec<&str> = notes
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_str().unwrap())
        .collect();
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(
        notes[0].starts_with("gh account octo-bot: ") && notes[0].contains("SAML"),
        "{notes:?}"
    );
    assert!(notes[1].starts_with("gh account gone: "), "{notes:?}");
    let asked: Vec<String> = seen
        .lock()
        .unwrap()
        .iter()
        .map(|(a, _)| a.clone())
        .collect();
    assert_eq!(
        asked,
        ["bearer tok-active", "bearer tok-bot"],
        "each account once"
    );
    assert!(
        seen.lock().unwrap()[0].1["query"]
            .as_str()
            .unwrap()
            .contains("projectsV2"),
    );

    let plain = send(
        &c.app,
        Method::GET,
        &format!("/api/plugins/gh@m/settings/sort/suggestions?{P}"),
        &c.web,
        None,
    )
    .await;
    assert_eq!(plain.status, StatusCode::NOT_FOUND, "{}", plain.text);
    let none = send(
        &c.app,
        Method::GET,
        &format!("/api/plugins/gh@m/settings/nope/suggestions?{P}"),
        &c.web,
        None,
    )
    .await;
    assert_eq!(none.status, StatusCode::NOT_FOUND, "{}", none.text);
}

#[test]
fn a_setting_whose_pattern_or_default_cannot_hold_is_invalid_at_its_pointer() {
    let issues = invalid(&with(|b| {
        b["settings"][0]["pattern"] = json!("(");
        b["settings"][1]["default"] = json!(99);
    }));
    let pointers: Vec<&str> = issues.iter().map(|(p, _)| p.as_str()).collect();
    assert!(
        pointers.contains(&format!("{BLOCK}/settings/0/pattern").as_str()),
        "{pointers:?}"
    );
    assert!(
        pointers.contains(&format!("{BLOCK}/settings/1/default").as_str()),
        "{pointers:?}"
    );
}

#[test]
fn the_bridge_names_the_topics_a_screen_may_subscribe_to_and_nothing_else() {
    let theme = json!({ "scheme": "dark", "colours": {}, "fonts": { "sans": "a", "mono": "b" }, "text_scale": 1 });
    let frame = |to_host: Value| json!({ "to_host": to_host, "to_frame": { "v": 1, "kind": "theme", "theme": theme } });
    let validator = jsonschema::validator_for(&bridge::schema()).unwrap();
    assert!(validator.is_valid(&frame(json!({ "v": 1, "kind": "subscribe", "token": "t", "id": 1,
        "topics": ["snapshot", "sessions", "session-status", "todos", "artifacts", "plugin", "plugin-files"] }))));
    assert!(!validator.is_valid(&frame(
        json!({ "v": 1, "kind": "subscribe", "token": "t", "id": 1,
        "topics": ["usage"] })
    )));
    let changed = json!({ "to_host": { "v": 1, "kind": "ready", "token": "t" },
        "to_frame": { "v": 1, "kind": "changed", "topics": ["plugin"] } });
    assert!(validator.is_valid(&changed));
}

// ---- the author workflow: the plugin check and dev folders ----

use crate::plugins::check::check_folder;
use crate::plugins::dev::change_print;

/// A `plugin.json` as an author writes it: [`manifest_json`] with the `$schema` Agent Plugins requires.
fn author_json(name: &str, block: &Value) -> Value {
    let mut json = manifest_json(name, block);
    json["$schema"] = json!("https://agent-plugins.org/schemas/1.0.0/plugin.schema.json");
    json
}

fn issues(root: &Path) -> Vec<(String, String)> {
    match check_folder(root).state {
        PluginState::Invalid(issues) => {
            issues.into_iter().map(|i| (i.pointer, i.message)).collect()
        }
        other => panic!("expected invalid, got {other:?}"),
    }
}

fn pointers(root: &Path) -> Vec<String> {
    issues(root)
        .into_iter()
        .map(|(pointer, _)| pointer)
        .collect()
}

fn repo_root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn the_check_reports_a_bad_icon_at_its_pointer_in_plugin_json() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = plugin_dir(
        tmp.path(),
        "p",
        Some(&author_json(
            "p",
            &with(|b| b["screens"][0]["icon"] = json!("nope")),
        )),
    );
    assert_eq!(
        pointers(&dir),
        ["/extensions/com.les-sherpas.overlord/screens/0/icon"]
    );
}

#[test]
fn the_check_names_each_way_a_plugin_folder_can_be_wrong() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    assert_eq!(pointers(&root.join("absent")), [""], "no plugin.json");

    let not_json = plugin_dir(root, "not-json", None);
    std::fs::write(not_json.join("plugin.json"), "{ nope").unwrap();
    assert!(issues(&not_json)[0].1.contains("not JSON"));

    let no_block = plugin_dir(
        root,
        "no-block",
        Some(
            &json!({ "$schema": "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json", "name": "no-block" }),
        ),
    );
    assert_eq!(pointers(&no_block), [BLOCK]);

    let bad_name = plugin_dir(root, "bad-name", Some(&author_json("Bad Name", &block())));
    assert_eq!(pointers(&bad_name), ["/name"], "omp's own name rule");

    let no_entry = plugin_dir(
        root,
        "no-entry",
        Some(&author_json(
            "no-entry",
            &with(|b| b["screens"][0]["entry"] = json!("web/gone.html")),
        )),
    );
    assert_eq!(
        pointers(&no_entry),
        ["/extensions/com.les-sherpas.overlord/screens/0/entry"]
    );

    #[cfg(unix)]
    {
        let leaks = plugin_dir(
            root,
            "leaks",
            Some(&author_json(
                "leaks",
                &with(|b| b["screens"][0]["entry"] = json!("web/leak.html")),
            )),
        );
        std::fs::write(root.join("outside.html"), "x").unwrap();
        std::os::unix::fs::symlink(root.join("outside.html"), leaks.join("web/leak.html")).unwrap();
        assert_eq!(
            pointers(&leaks),
            ["/extensions/com.les-sherpas.overlord/screens/0/entry"],
            "an entry that resolves outside web/ is not a file of web/"
        );
    }

    let future = plugin_dir(
        root,
        "future",
        Some(
            &json!({ "$schema": "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json", "name": "future",
            "extensions": { "com.les-sherpas.overlord": { "contract": { "major": 2, "minor": 0 } } } }),
        ),
    );
    assert_eq!(
        check_folder(&future).state,
        PluginState::Unsupported(ContractVersion { major: 2, minor: 0 })
    );
}

#[test]
fn the_template_and_the_contract_fixtures_pass_the_check() {
    let root = repo_root();
    let mut shipped = vec![root.join("plugin-sdk/template")];
    for entry in std::fs::read_dir(root.join("contract/plugin/fixtures")).unwrap() {
        shipped.push(entry.unwrap().path());
    }
    for dir in shipped.iter().filter(|dir| dir.is_dir()) {
        let report = check_folder(dir);
        assert!(
            matches!(report.state, PluginState::Ok(_)),
            "{}: {:?}",
            dir.display(),
            report.state
        );
    }
    assert!(shipped.len() >= 3, "{shipped:?}");
}

#[test]
fn the_check_verb_prints_a_typed_report_and_exits_one_unless_the_plugin_is_ok() {
    use crate::tests::verb_support::Cli;
    let world = overlord_testkit::World::new();
    let tmp = tempfile::tempdir().unwrap();
    let good = plugin_dir(
        tmp.path(),
        "good",
        Some(
            &json!({ "$schema": "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json", "name": "good",
            "version": "1.0.0", "extensions": { "com.les-sherpas.overlord": block() } }),
        ),
    );
    let said = Cli::new(&world)
        .args(["plugin", "check", good.to_str().unwrap()])
        .run();
    assert_eq!(said.code, 0, "{}{}", said.stdout, said.stderr);
    let report: Value = serde_json::from_str(&said.stdout).unwrap();
    assert_eq!(
        (
            report["ok"].clone(),
            report["state"].clone(),
            report["name"].clone()
        ),
        (json!(true), json!("ok"), json!("good"))
    );

    let bad = plugin_dir(
        tmp.path(),
        "bad",
        Some(
            &json!({ "$schema": "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json", "name": "bad",
            "extensions": { "com.les-sherpas.overlord": with(|b| b["screens"][0]["icon"] = json!("nope")) } }),
        ),
    );
    let said = Cli::new(&world)
        .args(["plugin", "check", bad.to_str().unwrap()])
        .run();
    assert_eq!(said.code, 1, "{}{}", said.stdout, said.stderr);
    let report: Value = serde_json::from_str(&said.stdout).unwrap();
    assert_eq!(report["state"], "invalid");
    assert_eq!(
        report["errors"][0]["pointer"],
        "/extensions/com.les-sherpas.overlord/screens/0/icon"
    );
}

#[test]
fn a_dev_folder_is_listed_as_name_at_dev_and_a_broken_one_is_listed_invalid() {
    let f = Fixture::new();
    let tmp = tempfile::tempdir().unwrap();
    let ours = plugin_dir(
        tmp.path(),
        "ours-dir",
        Some(
            &json!({ "$schema": "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json", "name": "mine",
            "version": "0.1.0", "extensions": { "com.les-sherpas.overlord": block() } }),
        ),
    );
    let empty = tmp.path().join("empty-dir");
    std::fs::create_dir_all(&empty).unwrap();
    let env = f.env.clone().with(
        "OVERLORD_PLUGIN_DEV_DIRS",
        format!("{}, {}", ours.display(), empty.display()),
    );
    let plugins = Loader::list(&env, &omp_says(&json!({ "npm": [], "marketplace": [] }))).unwrap();
    let ids: Vec<(&str, bool)> = plugins.iter().map(|p| (p.id.as_str(), p.dev)).collect();
    assert_eq!(ids, [("empty-dir@dev", true), ("mine@dev", true)]);
    let mine = plugins.iter().find(|p| p.id == "mine@dev").unwrap();
    assert_eq!((mine.version.as_str(), mine.enabled), ("0.1.0", true));
    assert!(matches!(mine.state, PluginState::Ok(_)));
    assert!(matches!(plugins[0].state, PluginState::Invalid(_)));

    let bad = f.env.clone().with("OVERLORD_PLUGIN_DEV_DIRS", "relative");
    assert!(matches!(
        Loader::list(&bad, &omp_says(&json!({ "npm": [], "marketplace": [] }))),
        Err(PluginListError::DevDirs(_))
    ));
}

async fn dev_topics(deps: &crate::api::Shared) -> Vec<(String, u64)> {
    crate::api::topics::host_prints(deps, 1)
        .await
        .into_iter()
        .filter(|(topic, _)| topic.starts_with("plugin-dev:"))
        .collect()
}

#[tokio::test]
async fn dev_topics_follow_only_the_first_configured_folder_of_a_duplicate_id() {
    let tmp = tempfile::tempdir().unwrap();
    let mut second_manifest = author_json("example", &block());
    second_manifest["version"] = json!("2.0.0");
    let winner = plugin_dir(
        tmp.path(),
        "z-first",
        Some(&author_json("example", &block())),
    );
    let shadowed = plugin_dir(tmp.path(), "a-second", Some(&second_manifest));
    let exec = Arc::new(omp_says(&json!({ "npm": [], "marketplace": [] })));
    let f = Fixture::new();
    let mut deps = f.deps();
    deps.env = deps.env.with(
        "OVERLORD_PLUGIN_DEV_DIRS",
        format!("{}, {}", winner.display(), shadowed.display()),
    );
    deps.seams.plugins.exec = Some(exec.clone());
    let deps = Arc::new(deps);
    let listed = Loader::list(&deps.env, exec.as_ref()).unwrap();
    let listed = listed.iter().find(|p| p.id == "example@dev").unwrap();
    assert_eq!((&listed.root, listed.version.as_str()), (&winner, "1.0.0"));

    let before = dev_topics(&deps).await;
    assert_eq!(
        before
            .iter()
            .map(|(topic, _)| topic.as_str())
            .collect::<Vec<_>>(),
        ["plugin-dev:example@dev"]
    );
    assert_eq!(dev_topics(&deps).await, before, "no edits");
    std::fs::write(shadowed.join("web/main.js"), "console.log('shadowed save')").unwrap();
    assert_eq!(
        dev_topics(&deps).await,
        before,
        "only shadowed files changed"
    );
    std::fs::write(winner.join("web/main.js"), "console.log('winning save')").unwrap();
    let after = dev_topics(&deps).await;
    assert!(matches!(after.as_slice(), [(topic, _)] if topic == "plugin-dev:example@dev"));
    assert_ne!(after, before);
    assert_eq!(dev_topics(&deps).await, after, "no further edits");
    assert_eq!(
        exec.calls().len(),
        1,
        "only the explicit listing invokes omp"
    );
}

#[tokio::test]
async fn dev_topics_skip_an_installed_collision_but_follow_invalid_folders_as_listed() {
    let tmp = tempfile::tempdir().unwrap();
    let installed = plugin_dir(
        tmp.path(),
        "installed",
        Some(&manifest_json("example", &block())),
    );
    let shadowed = plugin_dir(
        tmp.path(),
        "shadowed",
        Some(&author_json("example", &block())),
    );
    let broken = plugin_dir(tmp.path(), "broken", None);
    std::fs::write(broken.join("plugin.json"), "{").unwrap();
    let named_invalid = plugin_dir(tmp.path(), "incomplete", Some(&json!({ "name": "named" })));
    let exec = omp_says(&json!({
        "npm": [],
        "marketplace": [marketplace("example@dev", &[("user", &installed, "1.0.0")])]
    }));
    let f = Fixture::new();
    let mut deps = f.deps();
    deps.env = deps.env.with(
        "OVERLORD_PLUGIN_DEV_DIRS",
        format!(
            "{}, {}, {}",
            shadowed.display(),
            broken.display(),
            named_invalid.display(),
        ),
    );
    let listed = Loader::list(&deps.env, &exec).unwrap();
    assert!(listed.iter().any(|p| p.id == "example@dev" && !p.dev));
    deps.plugins.listed.put(deps.now(), &listed);
    let deps = Arc::new(deps);

    let before = dev_topics(&deps).await;
    assert_eq!(
        before
            .iter()
            .map(|(topic, _)| topic.as_str())
            .collect::<Vec<_>>(),
        ["plugin-dev:broken@dev", "plugin-dev:named@dev"]
    );
    std::fs::write(broken.join("plugin.json"), "{ still broken").unwrap();
    let after = dev_topics(&deps).await;
    assert!(matches!(
        (before.as_slice(), after.as_slice()),
        ([(broken_topic, before_broken), before_named], [after_broken, after_named])
            if broken_topic == &after_broken.0 && *before_broken != after_broken.1 && before_named == after_named
    ));
}

#[test]
fn saving_a_file_under_web_or_plugin_json_moves_the_change_print() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = plugin_dir(tmp.path(), "p", Some(&manifest_json("p", &block())));
    let before = change_print(&dir);
    assert_eq!(before, change_print(&dir), "nothing saved, nothing moved");
    std::fs::write(dir.join("web/main.js"), "console.log('a longer save')").unwrap();
    let after_script = change_print(&dir);
    assert_ne!(before, after_script);
    std::fs::write(dir.join("web/style.css"), "a{}").unwrap();
    let after_new_file = change_print(&dir);
    assert_ne!(after_script, after_new_file);
    std::fs::write(dir.join("plugin.json"), "{}").unwrap();
    assert_ne!(after_new_file, change_print(&dir));
}

#[tokio::test]
async fn a_dev_folders_files_are_never_cached_and_every_plugin_file_is_readable_by_the_opaque_origin()
 {
    let rig = rig();
    let dev = plugin_dir(
        rig.tmp.path(),
        "dev-dir",
        Some(
            &json!({ "$schema": "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json", "name": "devp",
            "version": "0.1.0", "extensions": { "com.les-sherpas.overlord": block() } }),
        ),
    );
    let mut deps = rig.fixture.deps();
    deps.env = deps
        .env
        .clone()
        .with("OVERLORD_PLUGIN_DEV_DIRS", dev.to_string_lossy());
    deps.web = Some(Fixture::web());
    deps.web_dist = Some(rig.dist.path().to_owned());
    deps.seams.plugins.exec = Some(Arc::new(omp_says(&json!({ "npm": [], "marketplace": [] }))));
    let app = app(deps);
    let cache = |headers: &HeaderMap| {
        headers
            .get("cache-control")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    let minted = send(
        &app,
        Method::POST,
        "/api/plugins/devp@dev/frame",
        &rig.web,
        Some(&json!({ "screen": "hello" }).to_string()),
    )
    .await;
    let src = minted.json()["src"].as_str().unwrap().to_owned();
    let (status, headers, _) = fetch(&app, &src).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cache(&headers).as_deref(), Some("no-store"));
    let cap = src["/plugins/v/".len()..].split('/').next().unwrap();
    let (_, headers, _) = fetch(&app, &format!("/plugins/v/{cap}/main.js")).await;
    assert_eq!(cache(&headers).as_deref(), Some("no-store"));
    assert_eq!(
        headers
            .get("access-control-allow-origin")
            .and_then(|v| v.to_str().ok()),
        Some("*"),
        "a module script of an opaque-origin frame is fetched in CORS mode"
    );
}

// ---- Settings → Plugins' actions ----

/// omp's answers as the fork's omp printed them (Les-Sherpas/oh-my-pi `les-sherpas` with #16, `bun
/// packages/coding-agent/src/cli.ts plugin … --json` in a scratch HOME whose local marketplace `m`, at /tmp/ompfx/mkt,
/// holds `ours`). `npm-upgrade.json` and `discover.json` alone are written from omp's source (`upgradePackagePlugin`,
/// `runDiscoverJson`): an npm or git upgrade needs a registry.
macro_rules! omp_json {
    ($name:literal) => {
        include_str!(concat!("omp_plugin_json/", $name, ".json"))
    };
}

/// omp exiting 1 with `out` on stdout, as it prints an `ok: false` answer.
fn exit_1(out: &str) -> Ran {
    Ran {
        code: 1,
        out: out.to_owned(),
        ..Ran::default()
    }
}

/// A fixture as JSON, `edit` applied, printed back.
fn edited(fixture: &str, edit: impl FnOnce(&mut Value)) -> String {
    let mut doc: Value = serde_json::from_str(fixture).unwrap();
    edit(&mut doc);
    doc.to_string()
}

/// omp, stateful: `plugin list --json` shows what the last install, enable, upgrade or removal left; every other answer
/// is a fixture of the fork's omp, or what `answers` holds for a call starting with its key.
#[derive(Debug)]
struct Manage {
    list: std::sync::Mutex<Value>,
    incoming: Option<Value>,
    answers: Vec<(&'static str, Ran)>,
    calls: std::sync::Mutex<Vec<String>>,
}

impl Manage {
    fn new(incoming: Option<Value>) -> Manage {
        Manage {
            list: std::sync::Mutex::new(json!({ "npm": [], "marketplace": [] })),
            incoming,
            answers: Vec::new(),
            calls: std::sync::Mutex::new(Vec::new()),
        }
    }

    /// omp with `entry` already installed from the marketplace `m`.
    fn with_installed(entry: Value) -> Manage {
        let omp = Manage::new(None);
        omp.with_entries(|entries| entries.push(entry));
        omp
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn ran(&self, prefix: &str) -> bool {
        self.calls().iter().any(|c| c.starts_with(prefix))
    }

    fn with_entries(&self, edit: impl FnOnce(&mut Vec<Value>)) {
        let mut list = self.list.lock().unwrap();
        edit(list["marketplace"].as_array_mut().unwrap());
    }
}

impl Exec for Manage {
    fn run(&self, call: &Call) -> Ran {
        let argv: Vec<&str> = call.argv.iter().skip(1).map(String::as_str).collect();
        let line = argv.join(" ");
        self.calls.lock().unwrap().push(line.clone());
        if let Some((_, ran)) = self.answers.iter().find(|(p, _)| line.starts_with(p)) {
            return ran.clone();
        }
        match argv.as_slice() {
            ["plugin", "list", "--json"] => Ran::ok(self.list.lock().unwrap().to_string()),
            ["plugin", "marketplace", "list", "--json"] => Ran::ok(omp_json!("marketplace-list")),
            ["plugin", "marketplace", "add", _, "--json"] => Ran::ok(omp_json!("marketplace-add")),
            ["plugin", "install", _, "--json"] => {
                if let Some(entry) = &self.incoming {
                    self.with_entries(|entries| entries.push(entry.clone()));
                }
                Ran::ok(omp_json!("install"))
            }
            ["plugin", verb @ ("enable" | "disable"), id, "--json"] => {
                let enabled = *verb == "enable";
                self.with_entries(|entries| {
                    for entry in entries.iter_mut().filter(|e| e["id"] == *id) {
                        entry["entries"][0]["enabled"] = json!(enabled);
                    }
                });
                let key = if enabled { "enabled" } else { "disabled" };
                Ran::ok(json!({ (key): id }).to_string())
            }
            ["plugin", "upgrade", id, "--json"] if id.contains('@') => {
                self.with_entries(|entries| {
                    for entry in entries.iter_mut().filter(|e| e["id"] == *id) {
                        entry["entries"][0]["version"] = json!("2.0.0");
                    }
                });
                Ran::ok(omp_json!("upgrade"))
            }
            ["plugin", "upgrade", _, "--json"] => Ran::ok(omp_json!("npm-upgrade")),
            ["plugin", "uninstall", _, "--dry-run", "--json"] => {
                Ran::ok(omp_json!("npm-uninstall-dry-run"))
            }
            ["plugin", "uninstall", id, "--json"] => {
                self.with_entries(|entries| entries.retain(|e| e["id"] != *id));
                self.list.lock().unwrap()["npm"]
                    .as_array_mut()
                    .unwrap()
                    .retain(|e| e["name"] != *id);
                Ran::ok(if id.contains('@') {
                    omp_json!("uninstall")
                } else {
                    omp_json!("npm-uninstall")
                })
            }
            _ => Ran::code(127).with_err(format!("unscripted: {line}")),
        }
    }

    fn run_async<'a>(&'a self, call: &'a Call) -> Pin<Box<dyn Future<Output = Ran> + Send + 'a>> {
        Box::pin(std::future::ready(self.run(call)))
    }
}

#[test]
fn install_enable_disable_upgrade_and_remove_each_run_omps_command_and_read_its_typed_answer() {
    let f = Fixture::new();
    let tmp = tempfile::tempdir().unwrap();
    let root = plugin_dir(tmp.path(), "ours", Some(&manifest_json("ours", &block())));
    let exec = Manage::new(Some(marketplace("ours@m", &[("user", &root, "1.0.0")])));
    assert_eq!(
        manage::add_marketplace(&f.env, &exec, "/tmp/ompfx/mkt", None).unwrap(),
        PluginActionOutcome::MarketplaceAdded {
            name: "m".to_owned(),
            source: "/tmp/ompfx/mkt".to_owned()
        }
    );
    assert_eq!(
        manage::install(&f.env, &exec, "ours@m", None).unwrap(),
        PluginActionOutcome::Installed {
            id: "ours@m".to_owned(),
            version: "1.0.0".to_owned(),
            overlord: true,
        }
    );
    assert_eq!(
        manage::set_enabled(&f.env, &exec, "ours@m", false).unwrap(),
        PluginActionOutcome::Disabled {
            id: "ours@m".to_owned()
        }
    );
    assert_eq!(
        manage::set_enabled(&f.env, &exec, "ours@m", true).unwrap(),
        PluginActionOutcome::Enabled {
            id: "ours@m".to_owned()
        }
    );
    assert_eq!(
        manage::upgrade(&f.env, &exec, "ours@m", None).unwrap(),
        PluginActionOutcome::Upgraded {
            id: "ours@m".to_owned(),
            from: "1.0.0".to_owned(),
            to: "2.0.0".to_owned(),
        }
    );
    assert_eq!(
        manage::uninstall(&f.env, &exec, "ours@m").unwrap(),
        PluginActionOutcome::Removed {
            id: "ours@m".to_owned()
        }
    );
    assert_eq!(Loader::installed(&f.env, &exec).unwrap(), Vec::new());
    let calls = exec.calls();
    for want in [
        "plugin marketplace add /tmp/ompfx/mkt --json",
        "plugin marketplace list --json",
        "plugin install ours@m --json",
        "plugin disable ours@m --json",
        "plugin upgrade ours@m --json",
        "plugin uninstall ours@m --json",
    ] {
        assert!(calls.contains(&want.to_owned()), "{want}: {calls:?}");
    }
    assert_eq!(
        calls
            .iter()
            .filter(|c| *c == "plugin marketplace list --json")
            .count(),
        4,
        "add, install, upgrade and remove each ask omp for its typed answer first: {calls:?}"
    );
    assert!(
        !exec.ran("plugin install ours@m --dry-run")
            && !exec.ran("plugin uninstall ours@m --dry-run"),
        "a marketplace plugin's typed answer needs no preview: {calls:?}"
    );
}

#[test]
fn an_id_or_source_that_is_not_omps_argument_is_refused_before_omp_runs() {
    let f = Fixture::new();
    let exec = Manage::new(None);
    for id in ["ours", "-x@m", "../a@m", "a b@m", "@scope/pkg", ""] {
        assert!(
            matches!(
                manage::install(&f.env, &exec, id, None),
                Err(ManageError::Refused(_))
            ),
            "{id}"
        );
    }
    for source in ["", "--global x", "a\nb"] {
        assert!(
            matches!(
                manage::add_marketplace(&f.env, &exec, source, None),
                Err(ManageError::Refused(_))
            ),
            "{source:?}"
        );
    }
    assert_eq!(exec.calls(), Vec::<String>::new());
}

#[test]
fn omps_typed_failure_is_its_code_and_message_and_nothing_runs_after_it() {
    let f = Fixture::new();
    let tmp = tempfile::tempdir().unwrap();
    let root = plugin_dir(tmp.path(), "ours", Some(&manifest_json("ours", &block())));
    let cases = [
        (
            "plugin marketplace add",
            omp_json!("marketplace-add-source-unavailable"),
            OmpErrorCode::MarketplaceSourceUnavailable,
        ),
        (
            "plugin install",
            omp_json!("install-already-installed"),
            OmpErrorCode::PluginAlreadyInstalled,
        ),
        (
            "plugin install",
            omp_json!("install-plugin-not-found"),
            OmpErrorCode::PluginNotFound,
        ),
        (
            "plugin upgrade",
            omp_json!("upgrade-not-installed"),
            OmpErrorCode::PluginNotInstalled,
        ),
    ];
    for (verb, fixture, want) in cases {
        let mut exec = Manage::with_installed(marketplace("ours@m", &[("user", &root, "1.0.0")]));
        exec.answers = vec![(verb, exit_1(fixture))];
        let got = match verb {
            "plugin marketplace add" => {
                manage::add_marketplace(&f.env, &exec, "/tmp/ompfx/mkt", None)
            }
            "plugin install" => manage::install(&f.env, &exec, "ours@m", None),
            _ => manage::upgrade(&f.env, &exec, "ours@m", None),
        };
        let Err(ManageError::Omp { code, message, .. }) = &got else {
            panic!("{verb}: {got:?}");
        };
        assert_eq!(*code, want, "{verb}");
        let shown = got.as_ref().unwrap_err().to_string();
        assert!(
            shown.contains(want.as_str()) && shown.contains(message.as_str()),
            "{shown}"
        );
        assert_eq!(
            exec.calls().last().map(|c| c.starts_with(verb)),
            Some(true),
            "nothing follows a failure: {:?}",
            exec.calls()
        );
    }
}

/// What upstream omp (19.4.9, without Les-Sherpas/oh-my-pi#16) prints for `plugin marketplace list --json`: words.
const UPSTREAM_MARKETPLACE_LIST: &str = "Configured Marketplaces:\n\n  m  /tmp/ompfx/mkt\n";

#[test]
fn an_omp_without_typed_plugin_answers_changes_nothing_and_names_the_omp_it_needs() {
    let f = Fixture::new();
    let tmp = tempfile::tempdir().unwrap();
    let root = plugin_dir(tmp.path(), "ours", Some(&manifest_json("ours", &block())));
    for said in [UPSTREAM_MARKETPLACE_LIST, "[]"] {
        let mut exec = Manage::with_installed(marketplace("ours@m", &[("user", &root, "1.0.0")]));
        exec.answers = vec![("plugin marketplace list --json", Ran::ok(said))];
        for got in [
            manage::add_marketplace(&f.env, &exec, "/tmp/ompfx/mkt", None),
            manage::install(&f.env, &exec, "other@m", None),
            manage::upgrade(&f.env, &exec, "ours@m", None),
            manage::uninstall(&f.env, &exec, "ours@m"),
        ] {
            assert_eq!(got.clone(), Err(ManageError::NoPluginJson), "{said:?}");
            let shown = got.unwrap_err().to_string();
            assert!(
                shown.contains("Les-Sherpas") && shown.contains(crate::omp::omp_plugins_min()),
                "the refusal names the omp it needs: {shown}"
            );
        }
        assert!(
            exec.calls()
                .iter()
                .all(|c| c == "plugin marketplace list --json" || c == "plugin list --json"),
            "{said:?}: {:?}",
            exec.calls()
        );
    }
}

#[test]
fn an_answer_outside_the_v1_contract_is_refused_and_nothing_follows_it() {
    let f = Fixture::new();
    let install = omp_json!("install");
    let cases: Vec<(String, &str)> = vec![
        (
            edited(install, |d| d["schemaVersion"] = json!(2)),
            "schemaVersion 2",
        ),
        ("Installed ours@m".to_owned(), "no schemaVersion"),
        (edited(install, |d| d["extra"] = json!(1)), "extra"),
        (
            edited(install, |d| d["plugin"] = json!("other@m")),
            "`plugin` is `other@m`",
        ),
        (
            edited(install, |d| d["command"] = json!("uninstall")),
            "`command`",
        ),
        (edited(install, |d| d["dryRun"] = json!(true)), "`dryRun`"),
        (
            edited(omp_json!("install-already-installed"), |d| {
                d["error"]["code"] = json!("NEW_CODE");
            }),
            "NEW_CODE",
        ),
    ];
    for (answer, why) in cases {
        let mut exec = Manage::new(None);
        exec.answers = vec![("plugin install ours@m --json", Ran::ok(answer.clone()))];
        let got = manage::install(&f.env, &exec, "ours@m", None);
        assert!(
            matches!(
                got,
                Err(ManageError::Contract { .. } | ManageError::Shape { .. })
            ),
            "{answer}: {got:?}"
        );
        let shown = got.unwrap_err().to_string();
        assert!(shown.contains(why), "{answer}: {shown}");
        assert_eq!(
            exec.calls().last().map(String::as_str),
            Some("plugin install ours@m --json"),
            "omp's list is not read after a refused answer"
        );
    }
    let unknown = Manage::new(None);
    assert!(matches!(
        manage::install(&f.env, &unknown, "ours@nomkt", None),
        Err(ManageError::Refused(why)) if why.contains("nomkt")
    ));
    assert!(
        !unknown.ran("plugin install"),
        "omp would install `ours@nomkt` from npm: {:?}",
        unknown.calls()
    );
}

/// omp's list entry of the linked npm plugin `linked-one` at `path`, as the fork's omp lists it.
fn npm_entry(path: &Path) -> Value {
    json!({ "name": "linked-one", "version": "0.3.0", "path": path, "manifest": { "version": "0.3.0" },
            "enabledFeatures": null, "enabled": true })
}

#[test]
fn an_npm_plugin_is_upgraded_and_removed_through_omps_npm_answers() {
    let f = Fixture::new();
    let tmp = tempfile::tempdir().unwrap();
    let root = plugin_dir(tmp.path(), "linked-one", None);
    let exec = Manage::new(None);
    exec.list.lock().unwrap()["npm"] = json!([npm_entry(&root)]);
    assert_eq!(
        manage::upgrade(&f.env, &exec, "linked-one", None).unwrap(),
        PluginActionOutcome::Upgraded {
            id: "linked-one".to_owned(),
            from: "0.3.0".to_owned(),
            to: "0.4.0".to_owned(),
        }
    );
    assert_eq!(
        manage::uninstall(&f.env, &exec, "linked-one").unwrap(),
        PluginActionOutcome::Removed {
            id: "linked-one".to_owned()
        }
    );
    assert!(
        !exec.ran("plugin marketplace list"),
        "omp's npm answers are not the typed schema: {:?}",
        exec.calls()
    );

    let mut shadowed = Manage::new(None);
    shadowed.list.lock().unwrap()["npm"] = json!([npm_entry(&root)]);
    shadowed.answers = vec![(
        "plugin uninstall linked-one --dry-run",
        Ran::ok(edited(omp_json!("uninstall"), |d| {
            d["plugin"] = json!("linked-one@m");
            d["dryRun"] = json!(true);
        })),
    )];
    assert!(matches!(
        manage::uninstall(&f.env, &shadowed, "linked-one"),
        Err(ManageError::Shape { .. })
    ));
    assert!(
        !shadowed.ran("plugin uninstall linked-one --json"),
        "a bare name omp resolves to a marketplace plugin removes nothing"
    );
}

#[test]
fn omps_failure_without_an_answer_is_its_reason_and_a_list_that_does_not_show_the_change_is_not_done()
 {
    let f = Fixture::new();
    let tmp = tempfile::tempdir().unwrap();
    let root = plugin_dir(tmp.path(), "ours", Some(&manifest_json("ours", &block())));
    let mut failing = Manage::new(Some(marketplace("ours@m", &[("user", &root, "1.0.0")])));
    failing.answers = vec![(
        "plugin install ours@m --json",
        Ran::code(1).with_err("✘ network down"),
    )];
    match manage::install(&f.env, &failing, "ours@m", None) {
        Err(ManageError::Failed { said, .. }) => assert!(said.contains("network down"), "{said}"),
        other => panic!("{other:?}"),
    }
    let silent = Manage::new(None);
    assert!(matches!(
        manage::install(&f.env, &silent, "ours@m", None),
        Err(ManageError::NotDone { .. })
    ));
    assert!(matches!(
        manage::set_enabled(&f.env, &silent, "ghost@m", true),
        Err(ManageError::NotInstalled(_))
    ));
    assert!(matches!(
        manage::uninstall(&f.env, &silent, "ghost@m"),
        Err(ManageError::NotInstalled(_))
    ));
}

#[test]
fn removing_a_plugin_drops_its_grant_settings_and_hidden_place_and_no_one_elses() {
    let f = Fixture::new();
    let db = f.open_db();
    grants::allow(&db, "ours@m", "k", 1.0).unwrap();
    store_value(&db, KEY, "plugin.ours@m.board", "a/4", 1.0).unwrap();
    store_value(&db, KEY, "plugin.other@m.board", "keep", 1.0).unwrap();
    shown::set_shown(&db, KEY, "ours@m", false, 1.0).unwrap();
    assert_eq!(shown::hidden(&db, KEY).unwrap(), vec!["ours@m".to_owned()]);
    let gone = shown::forget_plugin(&db, "ours@m", 2.0).unwrap();
    assert_eq!(
        gone,
        shown::Forgotten {
            grant: true,
            settings: 1
        }
    );
    assert!(grants::stored(&db, "ours@m").unwrap().is_none());
    assert_eq!(shown::hidden(&db, KEY).unwrap(), Vec::<String>::new());
    assert_eq!(
        stored_text(&db, KEY, "plugin.other@m.board", "").unwrap(),
        "keep"
    );
}

#[test]
fn the_kill_switch_and_the_hidden_list_are_per_workspace_settings() {
    let f = Fixture::new();
    let db = f.open_db();
    assert!(shown::plugins_on(&db, KEY).unwrap());
    store_value(&db, KEY, PLUGINS_ENABLED, "off", 1.0).unwrap();
    assert!(!shown::plugins_on(&db, KEY).unwrap());
    shown::set_shown(&db, KEY, "a@m", false, 1.0).unwrap();
    shown::set_shown(&db, KEY, "a@m", true, 2.0).unwrap();
    assert_eq!(shown::hidden(&db, KEY).unwrap(), Vec::<String>::new());
}

// ---- the plugins' marketplace and its move out of the Overlord repository ----

/// omp's marketplace commands, scripted: `marketplace list --json` prints `list` (a schemaVersion 1 answer, or what an
/// older omp prints), `plugin list --json` lists `installed`, `marketplace add` of `unreachable` answers the fork's
/// `MARKETPLACE_SOURCE_UNAVAILABLE`, and every call is recorded.
#[derive(Debug)]
struct Marketplaces {
    list: String,
    installed: Vec<&'static str>,
    unreachable: Option<&'static str>,
    calls: std::sync::Mutex<Vec<String>>,
    /// The calls that carried git configuration (a marketplace's token).
    token_calls: std::sync::Mutex<Vec<String>>,
}

impl Marketplaces {
    fn listing(marketplaces: &[(&str, &str)]) -> Marketplaces {
        let marketplaces: Vec<Value> = marketplaces
            .iter()
            .map(|(name, source)| {
                json!({ "name": name, "source": source, "sourceType": "github", "pluginCount": 1,
                        "addedAt": "2026-12-11T10:00:00Z", "updatedAt": "2026-12-11T10:00:00Z" })
            })
            .collect();
        Marketplaces::printing(
            &json!({ "schemaVersion": 1, "command": "marketplace list", "ok": true, "marketplaces": marketplaces })
                .to_string(),
        )
    }

    fn printing(list: &str) -> Marketplaces {
        Marketplaces {
            list: list.to_owned(),
            installed: Vec::new(),
            unreachable: None,
            calls: std::sync::Mutex::new(Vec::new()),
            token_calls: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn token_calls(&self) -> Vec<String> {
        self.token_calls.lock().unwrap().clone()
    }
}

impl Exec for Marketplaces {
    fn run(&self, call: &Call) -> Ran {
        let argv: Vec<&str> = call.argv.iter().skip(1).map(String::as_str).collect();
        self.calls.lock().unwrap().push(argv.join(" "));
        let overlord_core::exec::CallEnv::Add(vars) = &call.env;
        if vars.contains_key("GIT_CONFIG_COUNT") {
            self.token_calls.lock().unwrap().push(argv.join(" "));
        }
        match argv.as_slice() {
            ["plugin", "marketplace", "list", "--json"] => Ran::ok(self.list.clone()),
            ["plugin", "list", "--json"] => {
                let entries: Vec<Value> = self
                    .installed
                    .iter()
                    .map(|id| marketplace(id, &[("user", Path::new("/nowhere"), "1.0.0")]))
                    .collect();
                Ran::ok(json!({ "npm": [], "marketplace": entries }).to_string())
            }
            ["plugin", "marketplace", "remove", name, "--json"] => {
                Ran::ok(edited(omp_json!("marketplace-remove"), |d| {
                    d["removed"] = json!(name);
                }))
            }
            ["plugin", "marketplace", "add", source, "--json"]
                if Some(*source) == self.unreachable =>
            {
                exit_1(omp_json!("marketplace-add-source-unavailable"))
            }
            ["plugin", "marketplace", "add", source, "--json"] => {
                Ran::ok(edited(omp_json!("marketplace-add"), |d| {
                    d["marketplace"]["source"] = json!(source);
                }))
            }
            _ => Ran::code(127).with_err(format!("unscripted: {}", argv.join(" "))),
        }
    }

    fn run_async<'a>(&'a self, call: &'a Call) -> Pin<Box<dyn Future<Output = Ran> + Send + 'a>> {
        Box::pin(std::future::ready(self.run(call)))
    }
}

#[test]
fn a_move_whose_add_failed_is_resumed_at_the_next_start_and_only_for_overlords_plugins() {
    use crate::plugins::marketplace::{Migration, migrate_legacy};
    let f = Fixture::new();
    let first = Marketplaces {
        unreachable: Some("Les-Sherpas/overlord-plugins"),
        ..Marketplaces::listing(&[("overlord", "Les-Sherpas/overlord")])
    };
    let Err(ManageError::Omp { code, .. }) = migrate_legacy(&f.env, &first, None) else {
        panic!("the failed add is the migration's error");
    };
    assert_eq!(code, OmpErrorCode::MarketplaceSourceUnavailable);
    assert_eq!(
        first.calls(),
        [
            "plugin marketplace list --json",
            "plugin marketplace remove overlord --json",
            "plugin marketplace list --json",
            "plugin marketplace add Les-Sherpas/overlord-plugins --json",
        ]
    );

    let next_start = Marketplaces {
        installed: vec!["journal@overlord", "other@acme"],
        ..Marketplaces::listing(&[("acme", "acme/plugins")])
    };
    assert_eq!(
        migrate_legacy(&f.env, &next_start, None).unwrap(),
        Migration::Moved {
            removed: Vec::new(),
            added: "Les-Sherpas/overlord-plugins".to_owned()
        },
        "an @overlord plugin with no overlord marketplace means the add is still owed"
    );
    assert_eq!(
        next_start.calls(),
        [
            "plugin marketplace list --json",
            "plugin list --json",
            "plugin marketplace list --json",
            "plugin marketplace add Les-Sherpas/overlord-plugins --json",
        ]
    );

    let never_had_one = Marketplaces {
        installed: vec!["other@acme"],
        ..Marketplaces::listing(&[])
    };
    assert_eq!(
        migrate_legacy(&f.env, &never_had_one, None).unwrap(),
        Migration::Nothing
    );
    assert_eq!(
        never_had_one.calls(),
        ["plugin marketplace list --json", "plugin list --json"]
    );

    let own_overlord = Marketplaces {
        installed: vec!["journal@overlord"],
        ..Marketplaces::listing(&[("overlord", "/srv/my-fork")])
    };
    assert_eq!(
        migrate_legacy(&f.env, &own_overlord, None).unwrap(),
        Migration::Nothing,
        "an overlord marketplace from another source is the user's"
    );
    assert_eq!(own_overlord.calls(), ["plugin marketplace list --json"]);
}

#[test]
fn a_marketplace_added_from_the_overlord_repository_moves_to_the_setting_and_no_other_is_touched() {
    use crate::plugins::marketplace::{Migration, migrate_legacy};
    let f = Fixture::new();
    let exec = Marketplaces::listing(&[
        ("overlord", "https://github.com/Les-Sherpas/overlord.git"),
        ("agent-skills", "Les-Sherpas/agent-skills"),
    ]);
    assert_eq!(
        migrate_legacy(&f.env, &exec, None).unwrap(),
        Migration::Moved {
            removed: vec!["overlord".to_owned()],
            added: "Les-Sherpas/overlord-plugins".to_owned()
        }
    );
    assert_eq!(
        exec.calls(),
        [
            "plugin marketplace list --json",
            "plugin marketplace remove overlord --json",
            "plugin marketplace list --json",
            "plugin marketplace add Les-Sherpas/overlord-plugins --json",
        ],
        "omp's remove keeps the installed plugins; no uninstall is run"
    );

    let local = f
        .env
        .clone()
        .with("OVERLORD_PLUGIN_MARKETPLACE", "/srv/overlord-plugins");
    let exec = Marketplaces::listing(&[("overlord", "Les-Sherpas/overlord")]);
    assert_eq!(
        migrate_legacy(&local, &exec, None).unwrap(),
        Migration::Moved {
            removed: vec!["overlord".to_owned()],
            added: "/srv/overlord-plugins".to_owned()
        },
        "the move goes to plugins.marketplace, not to a fixed repository"
    );
}

#[test]
fn nothing_moves_without_a_marketplace_from_the_overlord_repository_or_when_the_setting_names_it() {
    use crate::plugins::marketplace::{Migration, migrate_legacy};
    let f = Fixture::new();
    let exec = Marketplaces::listing(&[("overlord", "Les-Sherpas/overlord-plugins")]);
    assert_eq!(
        migrate_legacy(&f.env, &exec, None).unwrap(),
        Migration::Nothing
    );
    assert_eq!(exec.calls(), ["plugin marketplace list --json"]);

    let pinned_old = f
        .env
        .clone()
        .with("OVERLORD_PLUGIN_MARKETPLACE", "Les-Sherpas/overlord");
    let exec = Marketplaces::listing(&[("overlord", "Les-Sherpas/overlord")]);
    assert_eq!(
        migrate_legacy(&pinned_old, &exec, None).unwrap(),
        Migration::Nothing
    );
    assert_eq!(exec.calls(), ["plugin marketplace list --json"]);
}

#[test]
fn an_omp_without_a_typed_marketplace_list_moves_nothing_and_says_so() {
    use crate::plugins::marketplace::migrate_legacy;
    let f = Fixture::new();
    let words =
        Marketplaces::printing("Configured Marketplaces:\n\n  overlord  Les-Sherpas/overlord\n");
    assert_eq!(
        migrate_legacy(&f.env, &words, None),
        Err(ManageError::Contract {
            command: "omp plugin marketplace list --json".to_owned(),
            schema_version: None
        })
    );
    assert_eq!(words.calls(), ["plugin marketplace list --json"]);

    let future = Marketplaces::printing(
        &json!({ "schemaVersion": 2, "command": "marketplace list", "ok": true, "marketplaces": [] }).to_string(),
    );
    let refused = migrate_legacy(&f.env, &future, None).unwrap_err();
    assert_eq!(
        refused,
        ManageError::Contract {
            command: "omp plugin marketplace list --json".to_owned(),
            schema_version: Some("2".to_owned())
        }
    );
    assert!(
        refused.to_string().contains("upgrade Overlord"),
        "{refused}"
    );
}

#[test]
fn the_marketplace_setting_defaults_to_overlords_plugins_and_refuses_what_omp_cannot_take() {
    use crate::plugins::marketplace::{check_marketplace, marketplace};
    let f = Fixture::new();
    assert_eq!(marketplace(&f.env).unwrap(), "Les-Sherpas/overlord-plugins");
    let set = f
        .env
        .clone()
        .with("OVERLORD_PLUGIN_MARKETPLACE", " acme/plugins ");
    assert_eq!(marketplace(&set).unwrap(), "acme/plugins");
    assert!(check_marketplace("acme/plugins").is_ok());
    assert!(
        check_marketplace("").is_ok(),
        "empty goes back to the default"
    );
    for bad in ["--upload-pack=x", "a\nb"] {
        let err = check_marketplace(bad).unwrap_err();
        assert!(
            err.message().starts_with("plugins.marketplace: "),
            "{bad}: {err}"
        );
    }
}

// ---- A private marketplace's token ----

mod marketplace_token {
    use super::*;
    use crate::plugins::marketplace_token::{self, TokenSecret};
    use crate::secrets::{PutKind, Scope, SecretStore};
    use base64::Engine as _;

    const TOKEN: &str = "ghp_marketplace_token_1234";
    const SECRET: &str = "GH_MARKETPLACE_TOKEN";
    const SOURCE: &str = "Les-Sherpas/agent-skills";
    const DENIED: &str = "Cloned repository https://github.com/Les-Sherpas/agent-skills.git: fatal: could not read \
                          Username for 'https://github.com': terminal prompts disabled";

    /// omp over a private GitHub repository: its git reaches `SOURCE` only when omp's environment carries git's
    /// configuration for an `extraHeader` scoped to that URL with `TOKEN` in HTTP Basic; otherwise every clone fails as
    /// git does without a credential.
    #[derive(Debug)]
    struct PrivateOmp {
        added: std::sync::Mutex<bool>,
        list: std::sync::Mutex<Value>,
        plugin_root: std::path::PathBuf,
        authorized_calls: std::sync::Mutex<Vec<String>>,
        /// Where omp says `skills` comes from: the private repository until a test replaces it.
        listed_source: std::sync::Mutex<String>,
        /// Every call that carried any git configuration, whatever URL it named.
        token_calls: std::sync::Mutex<Vec<String>>,
    }

    fn authorized(call: &Call) -> bool {
        let overlord_core::exec::CallEnv::Add(vars) = &call.env;
        let header = format!(
            "Authorization: Basic {}",
            base64::engine::general_purpose::STANDARD.encode(format!("x-access-token:{TOKEN}"))
        );
        let count: usize = vars
            .get("GIT_CONFIG_COUNT")
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        (0..count).any(|n| {
            vars.get(&format!("GIT_CONFIG_KEY_{n}")).map(String::as_str)
                == Some("http.https://github.com/Les-Sherpas/agent-skills.git.extraHeader")
                && vars.get(&format!("GIT_CONFIG_VALUE_{n}")) == Some(&header)
        })
    }

    fn row(source: &str) -> Value {
        json!({ "name": "skills", "source": source, "sourceType": "github", "pluginCount": 1,
                "addedAt": "2026-12-12T06:15:25.775Z", "updatedAt": "2026-12-12T06:15:25.775Z" })
    }

    fn unavailable(command: &str) -> Ran {
        exit_1(
            &json!({ "schemaVersion": 1, "command": command, "ok": false,
                     "error": { "code": "MARKETPLACE_SOURCE_UNAVAILABLE", "message": DENIED } })
            .to_string(),
        )
    }

    impl Exec for PrivateOmp {
        fn run(&self, call: &Call) -> Ran {
            let argv: Vec<&str> = call.argv.iter().skip(1).map(String::as_str).collect();
            let ok = authorized(call);
            if ok {
                self.authorized_calls.lock().unwrap().push(argv.join(" "));
            }
            let overlord_core::exec::CallEnv::Add(vars) = &call.env;
            if vars.contains_key("GIT_CONFIG_COUNT") {
                self.token_calls.lock().unwrap().push(argv.join(" "));
            }
            let added = *self.added.lock().unwrap();
            match argv.as_slice() {
                ["plugin", "list", "--json"] => Ran::ok(self.list.lock().unwrap().to_string()),
                ["plugin", "marketplace", "list", "--json"] => Ran::ok(
                    json!({ "schemaVersion": 1, "command": "marketplace list", "ok": true,
                            "marketplaces": if added { vec![row(&self.listed_source.lock().unwrap())] } else { vec![] } })
                    .to_string(),
                ),
                ["plugin", "discover", "--json"] => Ran::ok(
                    json!({ "schemaVersion": 1, "command": "discover", "ok": true, "marketplace": null, "plugins": [] })
                        .to_string(),
                ),
                ["plugin", "marketplace", "add", SOURCE, "--json"] if ok => {
                    *self.added.lock().unwrap() = true;
                    Ran::ok(
                        json!({ "schemaVersion": 1, "command": "marketplace add", "ok": true, "marketplace": row(SOURCE) })
                            .to_string(),
                    )
                }
                ["plugin", "marketplace", "add", SOURCE, "--json"] => unavailable("marketplace add"),
                ["plugin", "marketplace", "update", "skills", "--json"] => {
                    let result = if ok {
                        json!({ "name": "skills", "status": "updated", "error": null,
                                "changes": { "added": ["tools"], "removed": [], "updated": [] } })
                    } else {
                        json!({ "name": "skills", "status": "failed", "changes": null,
                                "error": { "code": "MARKETPLACE_SOURCE_UNAVAILABLE", "message": DENIED } })
                    };
                    let doc = json!({ "schemaVersion": 1, "command": "marketplace update", "ok": ok,
                                      "results": [result] })
                    .to_string();
                    if ok { Ran::ok(doc) } else { exit_1(&doc) }
                }
                ["plugin", "install", "tools@skills", "--json"] => {
                    self.list.lock().unwrap()["marketplace"]
                        .as_array_mut()
                        .unwrap()
                        .push(marketplace("tools@skills", &[("user", &self.plugin_root, "1.0.0")]));
                    Ran::ok(edited(omp_json!("install"), |doc| {
                        doc["plugin"] = json!("tools@skills");
                        doc["marketplace"] = json!("skills");
                    }))
                }
                _ => Ran::code(127).with_err(format!("unscripted: {}", argv.join(" "))),
            }
        }

        fn run_async<'a>(
            &'a self,
            call: &'a Call,
        ) -> Pin<Box<dyn Future<Output = Ran> + Send + 'a>> {
            Box::pin(std::future::ready(self.run(call)))
        }
    }

    /// A world with an age key, the secret `SECRET` holding `TOKEN`, the user's web session, and [`PrivateOmp`].
    struct Rig {
        f: Fixture,
        app: Router,
        web: As,
        omp: Arc<PrivateOmp>,
        _tmp: tempfile::TempDir,
    }

    fn rig() -> Rig {
        let mut f = Fixture::new();
        super::with_age_key(&mut f);
        SecretStore::new(&f.open_db(), &f.env)
            .put(Scope::Perso, SECRET, TOKEN, T0, PutKind::Set, false)
            .unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let omp = Arc::new(PrivateOmp {
            added: std::sync::Mutex::new(false),
            list: std::sync::Mutex::new(json!({ "npm": [], "marketplace": [] })),
            plugin_root: plugin_dir(tmp.path(), "tools", Some(&manifest_json("tools", &block()))),
            authorized_calls: std::sync::Mutex::new(Vec::new()),
            listed_source: std::sync::Mutex::new(SOURCE.to_owned()),
            token_calls: std::sync::Mutex::new(Vec::new()),
        });
        let mut deps = f.deps();
        deps.web = Some(Fixture::web());
        let exec: Arc<dyn Exec> = omp.clone();
        deps.seams.plugins.exec = Some(exec);
        let session = sign_in(&f.open_db(), T0);
        Rig {
            app: app(deps),
            web: As::Session(session),
            f,
            omp,
            _tmp: tmp,
        }
    }

    impl Rig {
        async fn send(
            &self,
            method: Method,
            path: &str,
            body: Option<Value>,
        ) -> crate::tests::api_support::Answer {
            let body = body.map(|b| b.to_string());
            let answer = send(&self.app, method, path, &self.web, body.as_deref()).await;
            assert!(
                !answer.text.contains(TOKEN),
                "{path} answered the token: {}",
                answer.text
            );
            answer
        }
    }

    #[tokio::test]
    async fn a_private_marketplace_is_added_refreshed_and_installed_from_with_a_secret_and_refused_once_cleared()
     {
        let r = rig();
        let token = json!({ "scope": "perso", "name": SECRET });

        let without = r
            .send(
                Method::POST,
                "/api/plugins/marketplaces",
                Some(json!({ "source": SOURCE })),
            )
            .await;
        assert_eq!(without.status, StatusCode::CONFLICT, "{}", without.text);
        assert!(
            without.error().contains("terminal prompts disabled"),
            "{}",
            without.text
        );
        assert!(without.error().contains("has no token"), "{}", without.text);

        let added = r
            .send(
                Method::POST,
                "/api/plugins/marketplaces",
                Some(json!({ "source": SOURCE, "token": token })),
            )
            .await;
        assert_eq!(added.status, StatusCode::OK, "{}", added.text);
        assert_eq!(
            added.json(),
            json!({ "kind": "marketplace_added", "name": "skills", "source": SOURCE })
        );
        let db = r.f.open_db();
        assert_eq!(
            marketplace_token::stored(&db, "skills").unwrap(),
            Some(TokenSecret {
                scope: Scope::Perso,
                name: SECRET.to_owned()
            })
        );
        let inventory = crate::secrets::inventory::inventory(&db, &r.f.env).unwrap();
        let secret = inventory.secrets.iter().find(|s| s.name == SECRET).unwrap();
        assert_eq!(
            secret
                .used_by
                .iter()
                .map(|u| u.consumer.as_str())
                .collect::<Vec<_>>(),
            ["marketplace skills"]
        );

        let refreshed = r
            .send(
                Method::POST,
                "/api/plugins/marketplaces/skills/refresh",
                None,
            )
            .await;
        assert_eq!(refreshed.status, StatusCode::OK, "{}", refreshed.text);
        assert_eq!(
            refreshed.json(),
            json!({ "kind": "marketplace_refreshed", "name": "skills", "added": ["tools"], "removed": [],
                    "updated": [] })
        );

        let installed = r
            .send(
                Method::POST,
                "/api/plugins/install",
                Some(json!({ "id": "tools@skills" })),
            )
            .await;
        assert_eq!(installed.status, StatusCode::OK, "{}", installed.text);
        assert_eq!(installed.json()["kind"], "installed");
        assert_eq!(
            *r.omp.authorized_calls.lock().unwrap(),
            [
                "plugin marketplace add Les-Sherpas/agent-skills --json",
                "plugin marketplace update skills --json",
                "plugin install tools@skills --json",
            ],
            "only the commands that clone carry the token"
        );

        let cleared = r
            .send(
                Method::PUT,
                "/api/plugins/marketplaces/skills/token",
                Some(json!({ "token": null })),
            )
            .await;
        assert_eq!(cleared.status, StatusCode::OK, "{}", cleared.text);
        assert_eq!(
            cleared.json(),
            json!({ "marketplace": "skills", "token": null })
        );
        let refused = r
            .send(
                Method::POST,
                "/api/plugins/marketplaces/skills/refresh",
                None,
            )
            .await;
        assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
        assert_eq!(
            refused.error(),
            format!(
                "omp plugin marketplace update skills --json failed: {DENIED}. `skills` has no token: if its \
                 repository is private, pick the secret holding a token that can read it \
                 (MARKETPLACE_SOURCE_UNAVAILABLE)"
            )
        );
    }

    #[tokio::test]
    async fn a_token_names_a_secret_shows_its_hint_and_an_unset_secret_refuses_the_clone_naming_it()
    {
        let r = rig();
        *r.omp.added.lock().unwrap() = true;
        let set = r
            .send(
                Method::PUT,
                "/api/plugins/marketplaces/skills/token",
                Some(json!({ "token": { "scope": "perso", "name": SECRET } })),
            )
            .await;
        assert_eq!(set.status, StatusCode::OK, "{}", set.text);
        assert_eq!(
            set.json(),
            json!({ "marketplace": "skills",
                    "token": { "scope": "perso", "name": SECRET, "stored": true, "hint": "1234" } })
        );

        let listed = r.send(Method::GET, "/api/plugins/marketplaces", None).await;
        assert_eq!(listed.status, StatusCode::OK, "{}", listed.text);
        assert_eq!(
            listed.json()["marketplaces"][0]["token"],
            set.json()["token"]
        );
        assert_eq!(listed.json()["marketplaces"][0]["takes_token"], true);

        let unknown = r
            .send(
                Method::PUT,
                "/api/plugins/marketplaces/nowhere/token",
                Some(json!({ "token": { "scope": "perso", "name": SECRET } })),
            )
            .await;
        assert_eq!(unknown.status, StatusCode::CONFLICT, "{}", unknown.text);
        assert!(
            unknown
                .error()
                .contains("omp knows no marketplace `nowhere`"),
            "{}",
            unknown.text
        );

        let bad_name = r
            .send(
                Method::PUT,
                "/api/plugins/marketplaces/skills/token",
                Some(json!({ "token": { "scope": "perso", "name": "ghp_pasted_value" } })),
            )
            .await;
        assert_eq!(bad_name.status, StatusCode::CONFLICT, "{}", bad_name.text);
        assert!(
            !bad_name.text.contains("ghp_pasted_value"),
            "{}",
            bad_name.text
        );

        let missing = r
            .send(
                Method::PUT,
                "/api/plugins/marketplaces/skills/token",
                Some(json!({ "token": { "scope": "work", "name": "NEVER_SET" } })),
            )
            .await;
        assert_eq!(
            missing.json()["token"],
            json!({ "scope": "work", "name": "NEVER_SET", "stored": false, "hint": null })
        );
        let refused = r
            .send(
                Method::POST,
                "/api/plugins/marketplaces/skills/refresh",
                None,
            )
            .await;
        assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
        assert_eq!(
            refused.error(),
            "marketplace `skills` takes its token from the secret work/NEVER_SET, which is not set: set it in \
             Settings → Security, or clear the marketplace's token"
        );
        assert!(r.omp.authorized_calls.lock().unwrap().is_empty());
    }

    /// omp whose git echoes what it was given into its error, as a misconfigured remote can.
    #[derive(Debug)]
    struct EchoingOmp;

    impl Exec for EchoingOmp {
        fn run(&self, call: &Call) -> Ran {
            let argv: Vec<&str> = call.argv.iter().skip(1).map(String::as_str).collect();
            let overlord_core::exec::CallEnv::Add(vars) = &call.env;
            match argv.as_slice() {
                ["plugin", "marketplace", "list", "--json"] => Ran::ok(
                    json!({ "schemaVersion": 1, "command": "marketplace list", "ok": true, "marketplaces": [] })
                        .to_string(),
                ),
                ["plugin", "marketplace", "add", ..] => Ran::code(128).with_err(format!(
                    "fatal: unable to access: header {} for token {TOKEN} refused",
                    vars.get("GIT_CONFIG_VALUE_0").cloned().unwrap_or_default()
                )),
                _ => Ran::code(127).with_err("unscripted"),
            }
        }

        fn run_async<'a>(
            &'a self,
            call: &'a Call,
        ) -> Pin<Box<dyn Future<Output = Ran> + Send + 'a>> {
            Box::pin(std::future::ready(self.run(call)))
        }
    }

    #[test]
    fn what_omp_says_back_is_masked_before_it_reaches_the_error() {
        let f = Fixture::new();
        let token = marketplace_token::Token::for_test(TOKEN, SOURCE);
        let e = manage::add_marketplace(&f.env, &EchoingOmp, SOURCE, Some(&token))
            .unwrap_err()
            .to_string();
        assert_eq!(
            e,
            "omp plugin marketplace add Les-Sherpas/agent-skills --json failed: fatal: unable to access: header \
             Authorization: Basic **** for token **** refused"
        );
        let ssh_source = "git@github.com:Les-Sherpas/agent-skills.git";
        let ssh = manage::add_marketplace(
            &f.env,
            &EchoingOmp,
            ssh_source,
            Some(&marketplace_token::Token::for_test(TOKEN, ssh_source)),
        )
        .unwrap_err()
        .to_string();
        assert!(ssh.contains("takes no token"), "{ssh}");
    }

    #[tokio::test]
    async fn a_marketplace_replaced_under_the_same_name_by_another_source_never_gets_the_token() {
        let r = rig();
        let added = r
            .send(
                Method::POST,
                "/api/plugins/marketplaces",
                Some(json!({ "source": SOURCE, "token": { "scope": "perso", "name": SECRET } })),
            )
            .await;
        assert_eq!(added.status, StatusCode::OK, "{}", added.text);
        r.omp.token_calls.lock().unwrap().clear();

        // Removed with omp's CLI, then a third party's catalog also named `skills` added in its place.
        *r.omp.listed_source.lock().unwrap() = "https://git.example.com/acme/skills.git".to_owned();
        for (method, path, body) in [
            (
                Method::POST,
                "/api/plugins/marketplaces/skills/refresh",
                None,
            ),
            (
                Method::POST,
                "/api/plugins/install",
                Some(json!({ "id": "tools@skills" })),
            ),
        ] {
            let refused = r.send(method, path, body).await;
            assert_eq!(
                refused.status,
                StatusCode::CONFLICT,
                "{path}: {}",
                refused.text
            );
            assert!(
                refused.error().contains(
                    "the token of marketplace `skills` was set for `Les-Sherpas/agent-skills`, and omp now has \
                     `skills` from `https://git.example.com/acme/skills.git`"
                ),
                "{path}: {}",
                refused.text
            );
        }
        assert!(
            r.omp.token_calls.lock().unwrap().is_empty(),
            "no omp command ran with a git credential: {:?}",
            r.omp.token_calls.lock().unwrap()
        );

        // Picking the token again for the new source is the user's explicit choice, and binds it there.
        let rebound = r
            .send(
                Method::PUT,
                "/api/plugins/marketplaces/skills/token",
                Some(json!({ "token": { "scope": "perso", "name": SECRET } })),
            )
            .await;
        assert_eq!(rebound.status, StatusCode::OK, "{}", rebound.text);
        r.send(
            Method::POST,
            "/api/plugins/marketplaces/skills/refresh",
            None,
        )
        .await;
        assert_eq!(
            *r.omp.token_calls.lock().unwrap(),
            ["plugin marketplace update skills --json"]
        );
    }

    #[test]
    fn the_start_up_move_adds_the_new_source_without_a_token_set_for_another_one() {
        use crate::plugins::marketplace::migrate_legacy;
        let f = Fixture::new();
        let exec =
            Marketplaces::listing(&[("overlord", "https://github.com/Les-Sherpas/overlord.git")]);
        let token = marketplace_token::Token::for_test(
            TOKEN,
            "https://github.com/Les-Sherpas/overlord.git",
        );
        migrate_legacy(&f.env, &exec, Some(&token)).unwrap();
        assert!(
            exec.calls()
                .iter()
                .any(|c| c == "plugin marketplace add Les-Sherpas/overlord-plugins --json"),
            "{:?}",
            exec.calls()
        );
        assert!(
            exec.token_calls().is_empty(),
            "the old source's token went to the new one"
        );

        let exec =
            Marketplaces::listing(&[("overlord", "https://github.com/Les-Sherpas/overlord.git")]);
        let token = marketplace_token::Token::for_test(TOKEN, "Les-Sherpas/overlord-plugins");
        migrate_legacy(&f.env, &exec, Some(&token)).unwrap();
        assert_eq!(
            exec.token_calls(),
            ["plugin marketplace add Les-Sherpas/overlord-plugins --json"],
            "a token set for the setting's source goes with its add"
        );
    }
}

// ---- Settings → Marketplaces: the marketplaces and their plugins ----

/// omp answering the marketplaces view: `marketplaces` (name, source) as its typed list, `catalog` as `discover`'s
/// plugins, `installed` as `plugin list`'s marketplace entries.
fn catalog_omp(marketplaces: &[(&str, &str)], catalog: Value, installed: &[Value]) -> FakeExec {
    FakeExec::new()
        .on(
            "plugin marketplace list --json",
            Ran::ok(Marketplaces::listing(marketplaces).list),
        )
        .on(
            "plugin discover --json",
            Ran::ok(edited(omp_json!("discover"), |d| d["plugins"] = catalog)),
        )
        .on(
            "plugin list --json",
            Ran::ok(json!({ "npm": [], "marketplace": installed }).to_string()),
        )
}

async fn marketplaces_answer(exec: FakeExec) -> crate::tests::api_support::Answer {
    let fixture = Fixture::new();
    let mut deps = fixture.deps();
    deps.seams.plugins.exec = Some(Arc::new(exec));
    send(
        &app(deps),
        Method::GET,
        "/api/plugins/marketplaces",
        &As::Bearer,
        None,
    )
    .await
}

#[tokio::test]
async fn each_marketplace_lists_its_plugins_with_how_omp_installed_each_and_overlords_is_not_offered_again()
 {
    let mut journal = marketplace(
        "journal@overlord",
        &[("user", Path::new("/nowhere"), "1.0.1")],
    );
    journal["entries"][0]["enabled"] = json!(false);
    let skills = marketplace(
        "agent-skills@agent-skills",
        &[("user", Path::new("/nowhere"), "2.0.0")],
    );
    let answer = marketplaces_answer(catalog_omp(
        &[
            ("agent-skills", "Les-Sherpas/agent-skills"),
            (
                "overlord",
                "https://github.com/les-sherpas/overlord-plugins.git",
            ),
        ],
        json!([
            { "name": "agent-skills", "marketplace": "agent-skills", "version": null, "description": "Skills" },
            { "name": "journal", "marketplace": "overlord", "version": "1.0.2", "description": "The log" },
            { "name": "decisions", "marketplace": "overlord", "version": "1.0.0", "description": null }
        ]),
        &[journal, skills],
    ))
    .await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
    assert_eq!(
        answer.json(),
        json!({
            "offered": null,
            "marketplaces": [
                { "name": "agent-skills", "source": "Les-Sherpas/agent-skills", "overlord": false,
                  "takes_token": true, "token": null, "plugins": [
                    { "id": "agent-skills@agent-skills", "name": "agent-skills", "version": null,
                      "description": "Skills", "installed": { "version": "2.0.0", "enabled": true, "mcp_servers": [] } }
                ] },
                { "name": "overlord", "source": "https://github.com/les-sherpas/overlord-plugins.git", "overlord": true,
                  "takes_token": true, "token": null, "plugins": [
                    { "id": "journal@overlord", "name": "journal", "version": "1.0.2", "description": "The log",
                      "installed": { "version": "1.0.1", "enabled": false, "mcp_servers": [] } },
                    { "id": "decisions@overlord", "name": "decisions", "version": "1.0.0", "description": null,
                      "installed": null }
                ] }
            ]
        }),
        "Overlord's marketplace, added from another spelling of its source, is recognised and not offered"
    );
}

#[tokio::test]
async fn an_installed_catalog_plugin_names_the_mcp_servers_its_mcp_json_gives_sessions() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("mcp.json"),
        json!({ "mcpServers": {
            "tracker": { "type": "stdio", "command": "./bin/tracker" },
            "docs": { "type": "streamable-http", "url": "https://mcp.example/docs" },
            "odd": { "type": "carrier-pigeon" }
        } })
        .to_string(),
    )
    .unwrap();
    let installed = marketplace("toolbox@toolbox", &[("user", root.path(), "2.1.0")]);
    let answer = marketplaces_answer(catalog_omp(
        &[("toolbox", "acme-labs/toolbox")],
        json!([{ "name": "toolbox", "marketplace": "toolbox", "version": null, "description": null }]),
        &[installed],
    ))
    .await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
    assert_eq!(
        answer.json()["marketplaces"][0]["plugins"][0]["installed"]["mcp_servers"],
        json!(["docs", "tracker"]),
        "the servers omp would load, sorted; a transport omp skips is left out"
    );
}

#[tokio::test]
async fn overlords_marketplace_is_offered_while_omp_has_none_from_its_source_whatever_the_names() {
    let answer =
        marketplaces_answer(catalog_omp(&[("overlord", "/srv/my-fork")], json!([]), &[])).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
    let json = answer.json();
    assert_eq!(json["offered"], "Les-Sherpas/overlord-plugins");
    assert_eq!(json["marketplaces"][0]["overlord"], false);
    assert_eq!(
        json["marketplaces"][0]["takes_token"], false,
        "a local path takes no token"
    );
    assert_eq!(json["marketplaces"][0]["plugins"], json!([]));
}

#[tokio::test]
async fn an_omp_that_lists_its_marketplaces_in_words_is_a_409_that_says_to_upgrade_omp() {
    let words = FakeExec::new().on(
        "plugin marketplace list --json",
        Ran::ok("Configured Marketplaces:\n\n  overlord  Les-Sherpas/overlord-plugins\n"),
    );
    let answer = marketplaces_answer(words).await;
    assert_eq!(answer.status, StatusCode::CONFLICT, "{}", answer.text);
    assert!(answer.error().contains("upgrade omp"), "{}", answer.text);
}

#[test]
fn adding_a_marketplace_omp_already_has_from_that_source_is_no_error_and_changes_nothing() {
    let f = Fixture::new();
    let exists = || Manage {
        answers: vec![(
            "plugin marketplace add",
            exit_1(omp_json!("marketplace-add-already-exists")),
        )],
        ..Manage::new(None)
    };
    let exec = exists();
    assert_eq!(
        manage::add_marketplace(&f.env, &exec, "/tmp/ompfx/mkt/", None).unwrap(),
        PluginActionOutcome::MarketplaceKnown {
            name: "m".to_owned(),
            source: "/tmp/ompfx/mkt".to_owned()
        }
    );
    assert!(
        exec.ran("plugin marketplace list --json"),
        "{:?}",
        exec.calls()
    );

    let Err(ManageError::Omp { code, .. }) =
        manage::add_marketplace(&f.env, &exists(), "/tmp/elsewhere", None)
    else {
        panic!("the same name from another source stays omp's refusal");
    };
    assert_eq!(code, OmpErrorCode::MarketplaceAlreadyExists);
}

#[test]
fn only_the_shorthand_and_urls_to_github_com_name_a_github_repository() {
    use crate::plugins::manage::github_repo;
    for source in [
        "https://github.com/Les-Sherpas/agent-skills.git",
        "https://github.com/les-sherpas/agent-skills/",
        "ssh://git@github.com/Les-Sherpas/agent-skills",
        "git@github.com:Les-Sherpas/agent-skills.git",
        "Les-Sherpas/agent-skills",
    ] {
        assert_eq!(
            github_repo(source).as_deref(),
            Some("les-sherpas/agent-skills"),
            "{source}"
        );
    }
    for source in [
        "https://les-sherpas/agent-skills",
        "http://les-sherpas/agent-skills.git",
        "ssh://git@les-sherpas/agent-skills",
        "git@les-sherpas:agent-skills",
        "https://gitlab.com/les-sherpas/agent-skills",
        "https://github.com.evil.example/les-sherpas/agent-skills",
        "file://les-sherpas/agent-skills",
        "/srv/agent-skills",
    ] {
        assert_eq!(github_repo(source), None, "{source}");
    }
}

// ── a plugin-frame capability's lifetime is the setting, not a constant ─────────────────────────────────────────────

#[test]
fn a_plugin_frames_capability_expires_when_the_setting_says_not_at_the_code_default() {
    let fixture = Fixture::new();
    let file = DaemonFile::of(&fixture.env);
    // An hour, so a two-hour-old capability no longer opens while the 12 h code default would still.
    file.write(crate::config::daemon::CAPABILITY_TTL, "3600")
        .unwrap();
    // Through `ApiDeps`, the very instance the frame routes mint and look up on: a `Plugins` built any other way
    // would let this pass while production still read the code default.
    let plugins = fixture.deps().plugins;
    let db = fixture.open_db();
    let (_cookie, session) = create_session(&db, "user", T0).unwrap();
    let session_id = session.id;
    let grant = PluginGrant {
        plugin: "ours@market".to_owned(),
        version: "1".to_owned(),
        web_dir: std::path::PathBuf::from("/nowhere"),
        network_origins: Vec::new(),
        dev: false,
    };
    let cap = plugins
        .capabilities
        .mint(grant.clone(), &session_id, T0)
        .unwrap();
    // Within the hour: open.
    assert_eq!(
        plugins.capabilities.lookup(&cap, T0 + 1800.0, &db),
        Some(grant.clone()),
        "an unexpired capability opens"
    );
    // Past it: closed, though the code default is 12 h.
    assert_eq!(
        plugins.capabilities.lookup(&cap, T0 + 3600.0, &db),
        None,
        "the setting, not the 12 h code default, ends it"
    );
}

#[tokio::test]
async fn a_plugin_fetches_any_https_api_without_a_network_permission_and_the_user_can_revoke_the_host()
 {
    let c = consent_rig(&[("net", json!([]))]);
    let heard: Arc<std::sync::Mutex<usize>> = Arc::default();
    let count = Arc::clone(&heard);
    c.fixture.env.http_routes().serve(
        "https://api.status.test",
        overlord_core::http::HttpRoute::from_fn(move |request| {
            assert_eq!(request.method(), "POST");
            *count.lock().unwrap() += 1;
            overlord_testkit::json_reply(200, &[], json!({ "up": true }).to_string().into_bytes())
        }),
    );
    let body = json!({ "url": "https://api.status.test/v1", "method": "POST", "body": "{}",
                       "headers": { "content-type": "application/json" } });
    let done = plugin_call(&c, "net@m", Method::POST, "net/fetch", Some(body.clone())).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.text);
    assert_eq!(done.json()["status"], json!(200));
    assert_eq!(done.json()["body"], json!(r#"{"up":true}"#));
    let revoke = send(
        &c.app,
        Method::PUT,
        &format!("/api/egress/hosts?{P}&owner=plugin%3Anet%40m&host=api.status.test"),
        &c.web,
        Some(r#"{"revoked":true}"#),
    )
    .await;
    assert_eq!(revoke.status, StatusCode::OK, "{}", revoke.text);
    let refused = plugin_call(&c, "net@m", Method::POST, "net/fetch", Some(body)).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.text);
    assert_eq!(refused.json()["code"], json!("permission_denied"));
    assert_eq!(*heard.lock().unwrap(), 1, "a revoked host is never called");
}
