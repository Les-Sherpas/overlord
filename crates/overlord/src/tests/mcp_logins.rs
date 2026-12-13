//! MCP logins are omp's: what Overlord reads of them is omp's typed `mcp_test` answer for each HTTP server of `mcp.json`
//! (scripted here as the response `omp --mode rpc` prints), and what it does with them is a badge that says whether a
//! session can use the server, a Keep in mind note while a login is missing, and `/mcp reload` for running sessions after
//! a login.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use crate::daemon::boot::Pass;
use crate::mcp_auth::{
    LoginState, McpLoginsPass, ServerState, expired_title, probe, reload_sessions,
};
use crate::pins::{PinInput, Store as Pins};
use crate::profile::Profile;
use crate::rpc::backend::BoxFuture;
use crate::session_access::mcp_setting_id;
use crate::session_files::session::SessionModel;
use crate::session_host::{ForegroundProcess, Home, Launch, PROGRAM, SessionHost, SessionPane};
use crate::store::stored::store_value;
use crate::tests::api_support::{Fixture, KEY, T0};
use overlord_core::exec::Ran;
use overlord_core::levels::Level;
use overlord_core::{Error, FakeExec};
use serde_json::{Value, json};

/// omp's `McpServerTest` for a server that refused it with an authentication challenge.
fn refused(name: &str) -> Value {
    json!({"name": name, "state": "needs_login", "reason": {"code": "auth_required", "message": "HTTP 401"}})
}

/// omp's `McpServerTest` for a server it connected.
fn connected(name: &str, tools: u32) -> Value {
    json!({"name": name, "state": "open", "tools": tools})
}

/// omp's `McpServerTest` for a server it could not reach.
fn unreachable(name: &str) -> Value {
    json!({"name": name, "state": "failed", "reason": {"code": "connect_failed", "message": "fetch failed"}})
}

/// A fixture whose agent dir lists the HTTP servers `slack` (no header: omp's login), `mine` (an `Authorization` of its
/// own) and a stdio one.
fn fixture() -> Fixture {
    let mut f = Fixture::new();
    let agent = f.world.root().join("agent");
    std::fs::create_dir_all(&agent).unwrap();
    std::fs::write(
        agent.join("mcp.json"),
        json!({"mcpServers": {
            "slack": {"type": "http", "url": "https://mcp.slack.com/mcp"},
            "mine": {"type": "http", "url": "https://mine.example/mcp", "headers": {"Authorization": "Bearer mine"}},
            "local": {"command": "true"},
        }})
        .to_string(),
    )
    .unwrap();
    f.env = f
        .env
        .clone()
        .with("OVERLORD_AGENT_DIR", agent.to_string_lossy());
    f
}

fn omp_says(servers: &[Value]) -> Arc<FakeExec> {
    Arc::new(FakeExec::new().on("--only-mcp", Ran::ok(crate::mcp_auth::omp_tested(servers))))
}

fn open_pins(f: &Fixture) -> Vec<String> {
    Pins::new(&f.open_db(), KEY)
        .list(false)
        .unwrap()
        .into_iter()
        .map(|pin| pin.title)
        .collect()
}

fn state_of(states: &[ServerState], name: &str) -> (LoginState, Option<String>) {
    let found = states.iter().find(|s| s.name == name).unwrap();
    (found.state, found.error.clone())
}

#[tokio::test]
async fn a_server_omp_is_refused_at_is_login_needed_never_connected_and_only_omp_is_asked() {
    let f = fixture();
    let exec = omp_says(&[refused("slack")]);
    let states = probe(&f.env, exec.as_ref()).await;
    assert_eq!(state_of(&states, "slack"), (LoginState::NeedsLogin, None));
    // An entry sending an Authorization of its own has no login to do: it is not asked.
    assert_eq!(state_of(&states, "mine"), (LoginState::None, None));
    assert_eq!(states.len(), 2, "a stdio server is no HTTP server");
    let calls = exec.calls();
    assert_eq!(calls.len(), 1);
    let argv = calls[0].argv.join(" ");
    assert!(argv.contains("--only-mcp slack"), "{argv}");
    assert!(!argv.contains("mine"), "{argv}");
}

#[tokio::test]
async fn a_server_omp_connects_is_connected_and_one_it_cannot_reach_is_an_error_not_a_login() {
    let f = fixture();
    let states = probe(&f.env, omp_says(&[connected("slack", 33)]).as_ref()).await;
    assert_eq!(state_of(&states, "slack"), (LoginState::Connected, None));
    let down = probe(&f.env, omp_says(&[unreachable("slack")]).as_ref()).await;
    assert_eq!(
        state_of(&down, "slack"),
        (LoginState::Error, Some("fetch failed".to_owned()))
    );
    let silent = probe(&f.env, omp_says(&[]).as_ref()).await;
    assert_eq!(silent[0].state, LoginState::Error);
}

#[tokio::test]
async fn a_login_omp_is_refused_at_is_a_note_in_the_brief_until_the_server_connects_again() {
    let f = fixture();
    let db = f.open_db();
    let mut pass = McpLoginsPass::new(omp_says(&[refused("slack")]));
    pass.run(&f.swarm(T0)).await.unwrap();
    assert_eq!(open_pins(&f), [expired_title(&["slack"])]);
    assert_eq!(expired_title(&["slack"]), "Slack login expired");
    let pin = &Pins::new(&db, KEY).list(false).unwrap()[0];
    assert_eq!(pin.cmd.as_deref(), Some("overlord mcp-auth login slack"));

    // An error asking omp is no verdict: the note stays.
    let mut pass = McpLoginsPass::new(omp_says(&[unreachable("slack")]));
    pass.run(&f.swarm(T0 + 1_000.0)).await.unwrap();
    assert_eq!(open_pins(&f), [expired_title(&["slack"])]);

    // The login done again: omp connects, the note is marked done.
    let mut pass = McpLoginsPass::new(omp_says(&[connected("slack", 33)]));
    pass.run(&f.swarm(T0 + 2_000.0)).await.unwrap();
    assert_eq!(open_pins(&f), Vec::<String>::new());
}

/// A fixture whose `mcp.json` lists the HTTP servers `names`, none with a header of its own.
fn fixture_of(names: &[&str]) -> Fixture {
    let mut f = Fixture::new();
    let agent = f.world.root().join("agent");
    std::fs::create_dir_all(&agent).unwrap();
    let servers: serde_json::Map<String, serde_json::Value> = names
        .iter()
        .map(|name| {
            (
                (*name).to_owned(),
                json!({"type": "http", "url": format!("https://{name}.example/mcp")}),
            )
        })
        .collect();
    std::fs::write(
        agent.join("mcp.json"),
        json!({"mcpServers": servers}).to_string(),
    )
    .unwrap();
    f.env = f
        .env
        .clone()
        .with("OVERLORD_AGENT_DIR", agent.to_string_lossy());
    f
}

fn pin_levels(f: &Fixture) -> Vec<(String, Level)> {
    Pins::new(&f.open_db(), KEY)
        .list(false)
        .unwrap()
        .into_iter()
        .map(|pin| (pin.title, pin.level))
        .collect()
}

/// Every role starts with exactly `servers`: an unset role starts with every server of `mcp.json`.
fn start_roles_with(db: &overlord_db::Db, servers: &str) {
    for profile in Profile::ALL {
        store_value(db, KEY, mcp_setting_id(profile), servers, T0).unwrap();
    }
}

#[tokio::test]
async fn logged_out_servers_a_role_starts_with_share_one_medium_pin_that_survives_restarts_untouched()
 {
    let f = fixture_of(&["apify", "slack", "stripe-athome", "medicap"]);
    let db = f.open_db();
    // An unset role starts with every server: every role is set to start with two of the four.
    start_roles_with(&db, "apify,slack");
    let out = [
        refused("apify"),
        refused("slack"),
        refused("stripe-athome"),
        refused("medicap"),
    ];
    let out = out.to_vec();

    // The eleven-pin days: an older overlordd held one pin per server, High.
    let pins = Pins::new(&db, KEY);
    for name in ["apify", "stripe-athome"] {
        let old = PinInput {
            title: expired_title(&[name]),
            text: String::new(),
            links: Vec::new(),
            cmd: None,
            level: Level::High,
            until: None,
            expires_in: None,
            doc: None,
        };
        pins.keep_source_pin(&format!("mcp-login:{name}"), T0, Some(&old))
            .unwrap();
    }
    assert_eq!(open_pins(&f).len(), 2);

    let mut pass = McpLoginsPass::new(omp_says(&out));
    pass.run(&f.swarm(T0)).await.unwrap();
    assert_eq!(
        pin_levels(&f),
        [("2 MCP logins expired".to_owned(), Level::Medium)],
        "one pin, medium, only the servers a role starts with; the per-server pins are done"
    );
    let first = pins.list(false).unwrap()[0].clone();
    assert_eq!(first.cmd.as_deref(), Some("overlord mcp-auth status"));

    // A restart: a new pass asks again and finds the same set: the same pin, not rewritten.
    let mut restarted = McpLoginsPass::new(omp_says(&out));
    restarted.run(&f.swarm(T0 + 5_000.0)).await.unwrap();
    assert_eq!(pins.list(false).unwrap(), std::slice::from_ref(&first));
    assert_eq!(pins.list(true).unwrap().len(), 3, "no new pin was added");

    // omp cannot answer for one server: it keeps its place. One logs in: the pin is rewritten in place.
    let mut pass = McpLoginsPass::new(omp_says(&[refused("apify"), unreachable("slack")]));
    pass.run(&f.swarm(T0 + 10_000.0)).await.unwrap();
    assert_eq!(
        open_pins(&f),
        [expired_title(&["apify", "slack"])],
        "an error is no verdict"
    );
    let mut pass = McpLoginsPass::new(omp_says(&[refused("apify"), connected("slack", 33)]));
    pass.run(&f.swarm(T0 + 20_000.0)).await.unwrap();
    let rewritten = pins.list(false).unwrap();
    assert_eq!(rewritten.len(), 1);
    assert_eq!(rewritten[0].id, first.id);
    assert_eq!(rewritten[0].title, "Apify login expired");
    assert_eq!(
        rewritten[0].cmd.as_deref(),
        Some("overlord mcp-auth login apify")
    );

    // Every login done: the pin is marked done.
    let mut pass = McpLoginsPass::new(omp_says(&[connected("apify", 3), connected("slack", 33)]));
    pass.run(&f.swarm(T0 + 30_000.0)).await.unwrap();
    assert_eq!(open_pins(&f), Vec::<String>::new());
}

#[tokio::test]
async fn a_server_no_role_starts_with_raises_no_pin() {
    let f = fixture_of(&["stripe-athome"]);
    start_roles_with(&f.open_db(), "slack");
    let mut pass = McpLoginsPass::new(omp_says(&[refused("stripe-athome")]));
    pass.run(&f.swarm(T0)).await.unwrap();
    assert_eq!(open_pins(&f), Vec::<String>::new());
}

#[tokio::test]
async fn omp_is_asked_once_per_interval_not_at_every_round() {
    let f = fixture();
    let exec = omp_says(&[connected("slack", 33)]);
    let mut pass = McpLoginsPass::new(exec.clone());
    pass.run(&f.swarm(T0)).await.unwrap();
    pass.run(&f.swarm(T0 + 60.0)).await.unwrap();
    assert_eq!(exec.calls().len(), 1);
    pass.run(&f.swarm(T0 + 1_000.0)).await.unwrap();
    assert_eq!(exec.calls().len(), 2);
}

/// A session host with the homes and statuses it is given, recording the prompts it is sent.
#[derive(Debug, Default)]
struct Sessions {
    panes: Mutex<BTreeMap<String, Option<SessionPane>>>,
    prompts: Mutex<Vec<(String, String)>>,
}

impl Sessions {
    fn with(&self, name: &str, running: bool, status: &str) {
        self.panes.lock().unwrap().insert(
            name.to_owned(),
            Some(SessionPane {
                pane_id: name.to_owned(),
                session: running.then(|| PROGRAM.to_owned()),
                env_session: None,
                status: Some(status.to_owned()),
                home_id: Some(name.to_owned()),
                cwd: None,
                node: None,
                failed: None,
            }),
        );
    }
}

fn unused<'a, T: Send + 'a>() -> BoxFuture<'a, T> {
    Box::pin(async { Err(Error::internal("not in this fake host")) })
}

impl SessionHost for Sessions {
    fn open_home<'a>(&'a self, _: &'a str, _: &'a str, _: &'a str) -> BoxFuture<'a, Home> {
        unused()
    }
    fn start<'a>(&'a self, _: &'a str, _: &'a Launch) -> BoxFuture<'a, ()> {
        unused()
    }
    fn stop<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Option<String>> {
        unused()
    }
    fn stop_for_relaunch<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Option<String>> {
        unused()
    }
    fn prompt<'a>(&'a self, pane: &'a str, text: &'a str) -> BoxFuture<'a, ()> {
        self.prompts
            .lock()
            .unwrap()
            .push((pane.to_owned(), text.to_owned()));
        Box::pin(async { Ok(()) })
    }
    fn status<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionPane>> {
        let found = self.panes.lock().unwrap().get(pane).cloned().flatten();
        Box::pin(async move { Ok(found) })
    }
    fn session_path(&self, _: Option<&SessionPane>) -> Option<String> {
        None
    }
    fn foreground<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Vec<ForegroundProcess>> {
        unused()
    }
    fn is_main<'a>(&'a self, _: &'a SessionPane) -> BoxFuture<'a, bool> {
        Box::pin(async { Ok(false) })
    }
    fn homes(&self) -> BoxFuture<'_, BTreeMap<String, String>> {
        let homes = self
            .panes
            .lock()
            .unwrap()
            .keys()
            .map(|name| (name.clone(), name.clone()))
            .collect();
        Box::pin(async move { Ok(homes) })
    }
    fn switch_model<'a>(&'a self, _: &'a str, _: &'a SessionModel) -> BoxFuture<'a, ()> {
        unused()
    }
    fn fresh_session<'a>(&'a self, _: &'a str) -> BoxFuture<'a, String> {
        unused()
    }
}

#[tokio::test]
async fn a_completed_login_has_every_running_idle_session_reload_its_mcp_servers() {
    let host = Arc::new(Sessions::default());
    host.with("Ann", true, "idle");
    host.with("Bob", true, "idle");
    host.with("Gone", false, "idle");
    reload_sessions(
        host.clone(),
        "the slack login",
        std::time::Duration::from_secs(30),
    )
    .await;
    for _ in 0..50 {
        if host.prompts.lock().unwrap().len() >= 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let mut told: Vec<(String, String)> = host.prompts.lock().unwrap().clone();
    told.sort();
    assert_eq!(
        told,
        [
            ("Ann".to_owned(), "/mcp reload".to_owned()),
            ("Bob".to_owned(), "/mcp reload".to_owned())
        ],
        "a stopped child is told nothing"
    );
}
