//! `/api/mcp-servers/*` and `/api/skills/*` over an agent dir of the fixture: add, list, disable, remove, and the
//! refusals a caller sees; HTTP servers are asked of a scripted omp, never of a real one.

use crate::tests::api_support;

use api_support::{Answer, As, Fixture, T0, app, get, send, sign_in};
use axum::Router;
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use crate::api::ApiDeps;
use crate::store::tokens::mint_user_token;

fn fixture() -> Fixture {
    let mut f = Fixture::new();
    let agent = f.world.root().join("agent");
    std::fs::create_dir_all(&agent).unwrap();
    f.env = f
        .env
        .clone()
        .with("OVERLORD_AGENT_DIR", agent.to_string_lossy());
    f
}

/// The API over `deps` with the user's web panel signed in, and that panel: the only caller these writes take.
fn signed_in(f: &Fixture, mut deps: ApiDeps) -> (Router, As) {
    deps.web = Some(Fixture::web(true));
    (app(deps), As::Session(sign_in(&f.open_db(), T0)))
}

/// A POST of `body`'s JSON as `who`.
async fn post_as(app: &Router, who: &As, path: &str, body: &Value) -> Answer {
    send(app, Method::POST, path, who, Some(&body.to_string())).await
}

/// The callers that hold only a token a session can read: the bearer and a user's client token.
fn token_holders(f: &Fixture) -> [As; 2] {
    let user = mint_user_token(&f.open_db(), "laptop", T0).unwrap();
    [As::Bearer, As::Header(format!("Bearer {user}"))]
}

fn server<'a>(list: &'a Value, name: &str) -> &'a Value {
    list["servers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == name)
        .unwrap_or_else(|| panic!("no {name} in {list}"))
}

#[tokio::test]
async fn an_mcp_server_is_added_listed_disabled_and_removed() {
    let f = fixture();
    let (app, panel) = signed_in(&f, f.deps());
    let added = post_as(
        &app,
        &panel,
        "/api/mcp-servers",
        &json!({"name": "docs", "transport": "stdio", "command": "npx", "args": ["-y", "pkg"],
                "env": {"KEY": "secret-value"}}),
    )
    .await;
    assert_eq!(added.status, StatusCode::OK, "{}", added.text);
    let listed = get(&app, "/api/mcp-servers").await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.text);
    let listed = listed.json();
    let docs = server(&listed, "docs");
    assert_eq!(docs["state"], "mounted");
    assert_eq!(docs["envNames"], json!(["KEY"]));
    assert!(!listed.to_string().contains("secret-value"));
    assert_eq!(server(&listed, "overlord")["managed"], true);

    let off = post_as(
        &app,
        &panel,
        "/api/mcp-servers/enabled",
        &json!({"name": "docs", "enabled": false}),
    )
    .await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.text);
    let listed = get(&app, "/api/mcp-servers").await.json();
    assert_eq!(server(&listed, "docs")["state"], "disabled");

    let gone = post_as(
        &app,
        &panel,
        "/api/mcp-servers/remove",
        &json!({"name": "docs"}),
    )
    .await;
    assert_eq!(gone.status, StatusCode::OK, "{}", gone.text);
    let listed = get(&app, "/api/mcp-servers").await.json();
    assert!(
        listed["servers"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["name"] != "docs")
    );
}

#[tokio::test]
async fn mcp_server_refusals_say_why() {
    let f = fixture();
    let (app, panel) = signed_in(&f, f.deps());
    let body = json!({"name": "docs", "transport": "stdio", "command": "x"});
    assert_eq!(
        post_as(&app, &panel, "/api/mcp-servers", &body)
            .await
            .status,
        StatusCode::OK
    );
    let twice = post_as(&app, &panel, "/api/mcp-servers", &body).await;
    assert_eq!(twice.status, StatusCode::CONFLICT);
    assert!(twice.error().contains("already"), "{}", twice.text);
    let own = post_as(
        &app,
        &panel,
        "/api/mcp-servers/remove",
        &json!({"name": "overlord"}),
    )
    .await;
    assert_eq!(own.status, StatusCode::CONFLICT);
    let missing = post_as(
        &app,
        &panel,
        "/api/mcp-servers/remove",
        &json!({"name": "nope"}),
    )
    .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    let stray = post_as(
        &app,
        &panel,
        "/api/mcp-servers",
        &json!({"name": "x", "transport": "stdio", "command": "x", "bogus": 1}),
    )
    .await;
    assert_eq!(stray.status, StatusCode::BAD_REQUEST);
}

/// mcp.json is what every session mounts: the bearer and a client token, which a session can read off the host, are
/// refused every write; the user's signed-in panel adds.
#[tokio::test]
async fn only_the_users_signed_in_panel_adds_removes_or_turns_off_an_mcp_server() {
    let f = fixture();
    let (app, panel) = signed_in(&f, f.deps());
    let add = json!({"name": "docs", "transport": "stdio", "command": "x"});
    for who in token_holders(&f) {
        for (path, body) in [
            ("/api/mcp-servers", &add),
            ("/api/mcp-servers/remove", &json!({"name": "docs"})),
            (
                "/api/mcp-servers/enabled",
                &json!({"name": "docs", "enabled": false}),
            ),
        ] {
            let refused = post_as(&app, &who, path, body).await;
            assert_eq!(
                refused.status,
                StatusCode::CONFLICT,
                "{path}: {}",
                refused.text
            );
            assert!(
                refused.error().contains("signed-in panel"),
                "{path}: {}",
                refused.text
            );
        }
    }
    let listed = get(&app, "/api/mcp-servers").await.json();
    assert!(
        listed["servers"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["name"] != "docs")
    );
    let added = post_as(&app, &panel, "/api/mcp-servers", &add).await;
    assert_eq!(added.status, StatusCode::OK, "{}", added.text);
}

/// omp as scripted for the skill routes: its listing has one skill of a marketplace plugin, one of `~/.agents/skills`
/// and one built-in; `disabledExtensions` lives in memory, and `skill list` leaves the skills it turns off out, except
/// in the settings-free catalog agent dir.
#[derive(Debug, Default)]
struct FakeOmp {
    disabled: std::sync::Mutex<Vec<String>>,
}

impl overlord_core::Exec for FakeOmp {
    fn run(&self, call: &overlord_core::exec::Call) -> overlord_core::exec::Ran {
        use overlord_core::exec::Ran;
        let args: Vec<&str> = call.argv.iter().skip(1).map(String::as_str).collect();
        let mut disabled = self.disabled.lock().unwrap();
        let overlord_core::exec::CallEnv::Add(vars) = &call.env;
        let in_catalog = vars
            .get("PI_CODING_AGENT_DIR")
            .is_some_and(|dir| dir.ends_with("skill-catalog"));
        match args.as_slice() {
            ["config", "get", "disabledExtensions", "--json"] => {
                Ran::ok(json!({"key": "disabledExtensions", "value": *disabled}).to_string())
            }
            ["config", "set", "disabledExtensions", value] => {
                *disabled = serde_json::from_str(value).unwrap();
                Ran::ok("✓ Set")
            }
            ["skill", "list", "--json"] => {
                let all = vec![
                    json!({"name": "from-pack", "description": "d",
                           "baseDir": "/c/plugins/cache/plugins/pack___extras___1/skills/x",
                           "source": "claude-plugins:user"}),
                    json!({"name": "npx-only", "description": "Installed by npx skills add",
                           "baseDir": "/h/.agents/skills/npx-only", "source": "agents:user"}),
                    json!({"name": "lint-fix", "description": "Fix lint",
                           "baseDir": "/agent/skills/lint-fix", "source": "native:user"}),
                ];
                let listed: Vec<Value> = all
                    .into_iter()
                    .filter(|s| {
                        in_catalog
                            || !disabled.contains(&format!("skill:{}", s["name"].as_str().unwrap()))
                    })
                    .collect();
                Ran::ok(json!({ "skills": listed }).to_string())
            }
            other => Ran::code(2).with_err(format!("unscripted: {other:?}")),
        }
    }

    fn run_async<'a>(
        &'a self,
        call: &'a overlord_core::exec::Call,
    ) -> std::pin::Pin<Box<dyn Future<Output = overlord_core::exec::Ran> + Send + 'a>> {
        Box::pin(std::future::ready(self.run(call)))
    }
}

fn skills_app(f: &Fixture) -> (Router, As) {
    let mut deps = f.deps();
    deps.seams.skills.exec = Some(std::sync::Arc::new(FakeOmp::default()));
    signed_in(f, deps)
}

fn skill_named<'a>(listed: &'a Value, name: &str) -> &'a Value {
    listed["skills"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == name)
        .unwrap_or_else(|| panic!("{name} not listed: {listed}"))
}

#[tokio::test]
async fn skills_of_a_marketplace_and_of_the_agents_folder_are_listed_with_their_source_and_roles_may_name_them()
 {
    let f = fixture();
    let (app, _) = skills_app(&f);
    let listed = get(&app, "/api/skills").await.json();
    assert_eq!(
        skill_named(&listed, "npx-only"),
        &json!({"name": "npx-only", "description": "Installed by npx skills add", "source": "~/.agents/skills", "enabled": true})
    );
    assert_eq!(skill_named(&listed, "from-pack")["source"], "extras");
    assert_eq!(skill_named(&listed, "lint-fix")["source"], Value::Null);
    assert!(listed.get("sources").is_none());

    let access = get(
        &app,
        &format!(
            "/api/role-access?project={}",
            api_support::KEY.replace('/', "%2F")
        ),
    )
    .await;
    assert_eq!(access.status, StatusCode::OK, "{}", access.text);
    let access = access.json();
    assert_eq!(
        access["skills"],
        json!(["from-pack", "lint-fix", "npx-only"])
    );
    assert!(access.get("skillSources").is_none());
}

#[tokio::test]
async fn a_skill_turned_off_stays_listed_off_until_turned_on() {
    let f = fixture();
    let (app, panel) = skills_app(&f);
    let off = post_as(
        &app,
        &panel,
        "/api/skills/enabled",
        &json!({"names": ["npx-only"], "enabled": false}),
    )
    .await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.text);
    let listed = get(&app, "/api/skills").await.json();
    assert_eq!(
        skill_named(&listed, "npx-only"),
        &json!({"name": "npx-only", "description": "Installed by npx skills add", "source": "~/.agents/skills", "enabled": false}),
        "listed off, with what the catalog says of it"
    );
    assert_eq!(skill_named(&listed, "from-pack")["enabled"], true);
    let access = get(
        &app,
        &format!(
            "/api/role-access?project={}",
            api_support::KEY.replace('/', "%2F")
        ),
    )
    .await
    .json();
    assert_eq!(
        access["skills"],
        json!(["from-pack", "lint-fix", "npx-only"]),
        "a role may still name it"
    );
    assert_eq!(access["skillsOff"], json!(["npx-only"]));

    let unknown = post_as(
        &app,
        &panel,
        "/api/skills/enabled",
        &json!({"names": ["nope"], "enabled": false}),
    )
    .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND, "{}", unknown.text);
    let none = post_as(
        &app,
        &panel,
        "/api/skills/enabled",
        &json!({"names": [], "enabled": true}),
    )
    .await;
    assert_eq!(none.status, StatusCode::CONFLICT, "{}", none.text);

    let on = post_as(
        &app,
        &panel,
        "/api/skills/enabled",
        &json!({"names": ["npx-only"], "enabled": true}),
    )
    .await;
    assert_eq!(on.status, StatusCode::OK, "{}", on.text);
    let listed = get(&app, "/api/skills").await.json();
    assert_eq!(skill_named(&listed, "npx-only")["enabled"], true);
}

/// Turning a skill off changes what every session loads: the bearer and a client token are refused, the user's
/// signed-in panel turns it off.
#[tokio::test]
async fn only_the_users_signed_in_panel_turns_a_skill_on_or_off() {
    let f = fixture();
    let (app, panel) = skills_app(&f);
    let off = json!({"names": ["npx-only"], "enabled": false});
    for who in token_holders(&f) {
        let refused = post_as(&app, &who, "/api/skills/enabled", &off).await;
        assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    }
    let listed = get(&app, "/api/skills").await.json();
    assert_eq!(skill_named(&listed, "npx-only")["enabled"], true);
    let done = post_as(&app, &panel, "/api/skills/enabled", &off).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.text);
}

#[tokio::test]
async fn role_access_still_answers_when_omp_cannot_list_the_skills() {
    let f = fixture();
    let mut deps = f.deps();
    deps.seams.skills.exec = Some(std::sync::Arc::new(overlord_core::exec::FakeExec::new()));
    let app = app(deps);
    let access = get(
        &app,
        &format!(
            "/api/role-access?project={}",
            api_support::KEY.replace('/', "%2F")
        ),
    )
    .await;
    assert_eq!(access.status, StatusCode::OK, "{}", access.text);
    assert_eq!(access.json()["skills"], json!([]));
}

/// Turning skills off changes what every session loads: never a session's own token, whatever its role.
#[tokio::test]
async fn a_sessions_token_may_not_turn_a_skill_on_or_off() {
    use crate::store::tokens::mint_session_token;
    use api_support::KEY;
    let f = fixture();
    let omp = std::sync::Arc::new(overlord_core::exec::FakeExec::new());
    let mut deps = f.deps();
    deps.seams.skills.exec = Some(omp.clone());
    let app = app(deps);
    for session in ["Ann", "Lead"] {
        let token = mint_session_token(&f.open_db(), KEY, session, T0).unwrap();
        let who = As::Header(format!("Bearer {token}"));
        let sent = send(
            &app,
            axum::http::Method::POST,
            "/api/skills/enabled",
            &who,
            Some(&json!({"names": ["x"], "enabled": false}).to_string()),
        )
        .await;
        assert_eq!(
            sent.status,
            StatusCode::FORBIDDEN,
            "{session}: {}",
            sent.text
        );
        let read = send(&app, axum::http::Method::GET, "/api/skills", &who, None).await;
        assert_eq!(
            read.status,
            StatusCode::FORBIDDEN,
            "{session}: {}",
            read.text
        );
    }
    assert!(
        omp.calls().is_empty(),
        "omp ran for a session: {:?}",
        omp.calls()
    );
}

/// omp as scripted: `open` connects with 3 tools, `hung` is never answered.
#[derive(Debug)]
struct HungAndOpen;

impl overlord_core::Exec for HungAndOpen {
    fn run(&self, _call: &overlord_core::exec::Call) -> overlord_core::exec::Ran {
        overlord_core::exec::Ran::ok(crate::mcp_auth::omp_tested(&[
            json!({"name": "open", "state": "open", "tools": 3}),
        ]))
    }

    fn run_async<'a>(
        &'a self,
        call: &'a overlord_core::exec::Call,
    ) -> std::pin::Pin<Box<dyn Future<Output = overlord_core::exec::Ran> + Send + 'a>> {
        if call.argv.iter().any(|arg| arg == "hung") {
            Box::pin(std::future::pending())
        } else {
            Box::pin(std::future::ready(self.run(call)))
        }
    }
}

async fn let_probes_run() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn the_mcp_list_answers_at_once_while_a_hung_server_is_asked_and_its_row_fails_when_the_probe_times_out()
 {
    let f = fixture();
    let agent = f.world.root().join("agent");
    std::fs::write(
        agent.join("mcp.json"),
        json!({"mcpServers": {
            "open": {"type": "http", "url": "http://127.0.0.1:1/open"},
            "hung": {"type": "http", "url": "http://127.0.0.1:1/hung"},
            "local": {"command": "true"},
        }})
        .to_string(),
    )
    .unwrap();
    let clock = overlord_core::clock::FakeClock::new(1_000.0);
    let mut deps = f.deps();
    deps.mcp_probes = std::sync::Arc::new(crate::mcp_auth::McpProbes::new(
        std::sync::Arc::new(HungAndOpen),
        std::sync::Arc::new(clock.clone()),
    ));
    let probes = std::sync::Arc::clone(&deps.mcp_probes);
    let app = app(deps);

    let first = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        get(&app, "/api/mcp-servers"),
    )
    .await
    .expect("the list waited on omp");
    assert_eq!(first.status, StatusCode::OK, "{}", first.text);
    let first = first.json();
    assert_eq!(server(&first, "open")["state"], "checking");
    assert_eq!(server(&first, "open")["checking"], true);
    assert_eq!(server(&first, "hung")["state"], "checking");
    assert_eq!(server(&first, "local")["state"], "mounted");

    let_probes_run().await;
    let second = get(&app, "/api/mcp-servers").await.json();
    assert_eq!(server(&second, "open")["state"], "mounted");
    assert_eq!(server(&second, "open")["tools"], 3);
    assert_eq!(server(&second, "open")["checking"], false);
    assert_eq!(server(&second, "hung")["state"], "checking", "{second}");
    assert!(
        probes.generation() > 0,
        "the open row's answer moves the change topic"
    );

    clock.advance(crate::mcp_auth::PROBE_BOUND);
    let_probes_run().await;
    let third = get(&app, "/api/mcp-servers").await.json();
    let hung = server(&third, "hung");
    assert_eq!(hung["state"], "error");
    assert_eq!(hung["checking"], false);
    assert!(
        hung["error"].as_str().unwrap().contains("did not answer"),
        "{hung}"
    );
    assert_eq!(
        server(&third, "open")["state"],
        "mounted",
        "one row's failure leaves the others"
    );
}
