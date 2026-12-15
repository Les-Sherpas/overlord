//! The personal plugin workspace (`plugins::personal`): its seeding at overlordd's start, its plugin folders as dev
//! folders, and the consent an agent-built plugin still waits for.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::http::{Method, StatusCode};
use overlord_core::exec::{FakeExec, Ran, RealExec};
use serde_json::{Value, json};

use crate::plugins::dev::dev_dirs;
use crate::plugins::grants;
use crate::plugins::personal::{
    AUTHORING_DIR, personal_root, rendered_template, seed, seed_at, session_plugin_dirs,
};
use crate::tests::api_support::{As, Fixture, T0, app, send, sign_in};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.email=t@w",
            "-c",
            "user.name=t",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn commits(root: &Path) -> usize {
    git(root, &["rev-list", "--count", "HEAD"])
        .trim()
        .parse()
        .unwrap()
}

/// A plugin folder `name` in `root` with one screen and these permissions.
fn plugin(root: &Path, name: &str, permissions: &Value) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(dir.join("web")).unwrap();
    std::fs::write(
        dir.join("web/index.html"),
        "<html><head></head><body>hi</body></html>",
    )
    .unwrap();
    let json = json!({
        "$schema": "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json",
        "name": name, "version": "1.0.0", "description": format!("{name} plugin"),
        "extensions": { "com.les-sherpas.overlord": {
            "contract": { "major": 1, "minor": 0 },
            "screens": [{ "id": "hello", "title": "Hello", "icon": "puzzle", "entry": "web/index.html",
                "placement": "resident" }],
            "permissions": permissions, "settings": []
        } }
    });
    std::fs::write(dir.join("plugin.json"), json.to_string()).unwrap();
    dir
}

fn exec(f: &Fixture) -> RealExec {
    RealExec::new(f.env.clone())
}

#[test]
fn seeding_makes_a_repository_whose_one_commit_is_the_template_and_seeding_again_changes_nothing() {
    let f = Fixture::new();
    let root = personal_root(&f.env).unwrap();
    assert_eq!(root, f.world.state_dir().join("plugins/personal"));
    seed_at(&root, &exec(&f)).unwrap();
    for (relative, want) in rendered_template(&root) {
        assert_eq!(
            std::fs::read_to_string(root.join(relative)).unwrap(),
            want,
            "{relative}"
        );
    }
    assert_eq!(commits(&root), 1);
    assert_eq!(
        git(&root, &["log", "-1", "--format=%an <%ae>"]).trim(),
        "Overlord <overlord@localhost>"
    );
    assert_eq!(
        git(&root, &["config", "core.sharedRepository"]).trim(),
        "1",
        "sessions running as other users of the group write here too"
    );

    seed_at(&root, &exec(&f)).unwrap();
    assert_eq!(commits(&root), 1);
    assert_eq!(git(&root, &["status", "--porcelain"]), "");
}

#[test]
fn seeding_again_rewrites_the_template_and_keeps_the_users_plugins_and_history() {
    let f = Fixture::new();
    let root = personal_root(&f.env).unwrap();
    seed_at(&root, &exec(&f)).unwrap();
    plugin(&root, "mine", &json!([]));
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "mine: first"]);
    std::fs::write(root.join("AGENTS.md"), "edited").unwrap();
    let skill = root
        .join(AUTHORING_DIR)
        .join("skills/overlord-plugin/SKILL.md");
    std::fs::remove_file(&skill).unwrap();
    let foreign = root.join(AUTHORING_DIR).join("mcp.json");
    std::fs::write(&foreign, "{}").unwrap();

    seed_at(&root, &exec(&f)).unwrap();
    for (relative, want) in rendered_template(&root) {
        assert_eq!(
            std::fs::read_to_string(root.join(relative)).unwrap(),
            want,
            "{relative}"
        );
    }
    assert!(
        !foreign.exists(),
        "omp loads the authoring folder unreviewed: nothing of another's stays in it"
    );
    assert!(root.join("mine/plugin.json").is_file());
    assert_eq!(commits(&root), 2);
    assert_eq!(
        git(&root, &["log", "-1", "--format=%s"]).trim(),
        "mine: first"
    );
}

#[test]
fn a_workspace_that_cannot_be_written_is_not_seeded_and_overlordd_goes_on() {
    let f = Fixture::new();
    std::fs::write(f.world.state_dir().join("plugins"), "a file").unwrap();
    let root = personal_root(&f.env).unwrap();
    assert!(seed_at(&root, &exec(&f)).is_err());
    seed(&f.env, &exec(&f));
    assert!(!root.exists());
}

#[test]
fn dev_folders_add_each_personal_plugin_once_and_no_dot_folder_or_folder_without_plugin_json() {
    let f = Fixture::new();
    let root = personal_root(&f.env).unwrap();
    let b = plugin(&root, "b-panel", &json!([]));
    let a = plugin(&root, "a-panel", &json!([]));
    plugin(&root, ".hidden", &json!([]));
    std::fs::create_dir_all(root.join(AUTHORING_DIR)).unwrap();
    std::fs::write(root.join(AUTHORING_DIR).join("plugin.json"), "{}").unwrap();
    std::fs::create_dir_all(root.join("notes")).unwrap();
    std::fs::write(root.join("README.md"), "x").unwrap();
    let other = f.world.state_dir().join("elsewhere");
    let env = f.env.clone().with(
        "OVERLORD_PLUGIN_DEV_DIRS",
        format!("{}, {}", other.display(), b.display()),
    );
    assert_eq!(dev_dirs(&env).unwrap(), [other, b, a]);
}

#[test]
fn sessions_load_the_authoring_skill_and_a_personal_plugin_only_once_the_user_allowed_it() {
    let f = Fixture::new();
    let root = personal_root(&f.env).unwrap();
    seed_at(&root, &exec(&f)).unwrap();
    let bare = plugin(&root, "bare", &json!([]));
    let asks = plugin(&root, "asks", &json!([{ "kind": "pins.read" }]));
    let db = f.open_db();
    let authoring = root.join(AUTHORING_DIR);
    assert_eq!(
        session_plugin_dirs(&f.env, &db),
        [authoring.clone(), bare.clone()]
    );

    let key = grants::grant_key(
        &[serde_json::from_value(json!({ "kind": "pins.read" })).unwrap()],
        &grants::Components::default(),
    );
    grants::allow(&db, "asks@dev", &key, T0).unwrap();
    assert_eq!(session_plugin_dirs(&f.env, &db), [authoring, asks, bare]);
}

#[tokio::test]
async fn a_personal_plugin_with_permissions_opens_only_once_the_web_user_allows_its_exact_grant() {
    let f = Fixture::new();
    let root = personal_root(&f.env).unwrap();
    plugin(&root, "asks", &json!([{ "kind": "pins.read" }]));
    let mut deps = f.deps();
    deps.web = Some(Fixture::web(true));
    deps.seams.plugins.exec = Some(Arc::new(FakeExec::new().on(
        "plugin list --json",
        Ran::ok(json!({ "npm": [], "marketplace": [] }).to_string()),
    )));
    let app = app(deps);
    let web = As::Session(sign_in(&f.open_db(), T0));
    let listed = send(&app, Method::GET, "/api/plugins", &As::Bearer, None).await;
    let view = listed.json()["plugins"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "asks@dev")
        .cloned()
        .unwrap_or_else(|| panic!("asks@dev not listed: {}", listed.text));
    assert_eq!(view["grant"], "needs_review");
    let key = view["grant_key"].as_str().unwrap().to_owned();
    let frame = |who: As| {
        let app = app.clone();
        async move {
            send(
                &app,
                Method::POST,
                "/api/plugins/asks@dev/frame",
                &who,
                Some(&json!({ "screen": "hello" }).to_string()),
            )
            .await
        }
    };
    let allow = |who: As, key: String| {
        let app = app.clone();
        async move {
            send(
                &app,
                Method::POST,
                "/api/plugins/asks@dev/allow",
                &who,
                Some(&json!({ "grant_key": key }).to_string()),
            )
            .await
        }
    };

    let refused = frame(web.clone()).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    assert_eq!(
        allow(As::Bearer, key.clone()).await.status,
        StatusCode::CONFLICT,
        "a token, as an agent holds, never allows"
    );
    assert_eq!(
        allow(web.clone(), "0".repeat(64)).await.status,
        StatusCode::CONFLICT,
        "only the key the user was shown"
    );
    assert_eq!(frame(web.clone()).await.status, StatusCode::CONFLICT);

    let allowed = allow(web.clone(), key).await;
    assert_eq!(allowed.status, StatusCode::OK, "{}", allowed.text);
    assert_eq!(frame(web).await.status, StatusCode::OK);
}

#[test]
fn the_seeded_skill_names_itself_and_the_three_check_verbs() {
    let root = Path::new("/state/plugins/personal");
    let skill = rendered_template(root)
        .find(|(relative, _)| relative.ends_with("SKILL.md"))
        .unwrap()
        .1;
    let front = skill
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n"))
        .unwrap()
        .0;
    assert!(
        front.lines().any(|l| l == "name: overlord-plugin"),
        "{front}"
    );
    assert!(
        front
            .lines()
            .any(|l| l.starts_with("description: ") && l.len() > 40),
        "{front}"
    );
    for verb in [
        "overlord plugin check <dir>",
        "overlord plugin lint <dir>",
        "overlord plugin screenshot <dir>",
        "`card`",
        "/state/plugins/personal",
    ] {
        assert!(skill.contains(verb), "the skill names {verb}");
    }
    assert!(!skill.contains("{{"), "every placeholder is filled");
}
