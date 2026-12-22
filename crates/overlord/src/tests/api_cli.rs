//! `overlord api get` and `overlord panel-read` in this process. `api get` runs on the client and reads from a route
//! on the world's network standing in for overlordd: it records the request and answers as told; the other verbs run
//! on a verb server over the world (`verb_support`).

use crate::tests::verb_support;

use std::sync::{Arc, Mutex};

use crate::rpc::fake::{FakeHost, FakeRpc};
use crate::store::sessions::{NewSession, add_worker};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use overlord_core::http::HttpRoute;
use overlord_db::Db;
use overlord_testkit::{World, fake_origin, json_reply};
use serde_json::{Value, json};

const KEY: &str = "/test/api";
const MAIN: &str = "Q";
const WORKER: &str = "Ann";
/// The client token `api get` sends (any string: the stand-in overlordd only records it).
const TOKEN: &str = "ovl_a_test-token-test-token";

/// Fields drop in order: the host before the world's dir that holds its socket.
struct Suite {
    _host: verb_support::Hosted,
    world: World,
}

struct Ran {
    code: i32,
    out: String,
    err: String,
}

impl Ran {
    fn json(&self) -> Value {
        serde_json::from_str(&self.out)
            .unwrap_or_else(|e| panic!("{e}: {} / {}", self.out, self.err))
    }

    fn error(&self) -> String {
        self.json()["error"].as_str().unwrap().to_owned()
    }
}

/// One request overlordd would have served: its method and target, and its `authorization` header.
#[derive(Debug, PartialEq)]
struct Seen {
    line: String,
    authorization: String,
}

/// A route on `world`'s network that answers every request with `status`, `content_type` and `body`; its origin, and
/// what it saw.
fn overlordd(
    world: &World,
    status: u16,
    content_type: &str,
    body: &str,
) -> (String, Arc<Mutex<Vec<Seen>>>) {
    let origin = fake_origin();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (log, content_type, body) = (
        Arc::clone(&seen),
        content_type.to_owned(),
        body.as_bytes().to_vec(),
    );
    world.env.http_routes().serve(
        &origin,
        HttpRoute::from_fn(move |request| {
            let target = request
                .uri()
                .path_and_query()
                .map_or_else(String::new, ToString::to_string);
            let authorization = request
                .headers()
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_owned();
            log.lock().unwrap().push(Seen {
                line: format!("{} {target}", request.method()),
                authorization,
            });
            json_reply(
                status,
                &[("content-type".to_owned(), content_type.clone())],
                body.clone(),
            )
        }),
    );
    (origin, seen)
}

impl Suite {
    fn new() -> Suite {
        let world = World::new();
        let mut rpc = FakeRpc::new();
        for session in [MAIN, WORKER] {
            rpc.child(session).pid = std::process::id();
        }
        let host = verb_support::host(
            &world.state_dir(),
            Arc::new(FakeHost::of(Arc::new(Mutex::new(rpc)))),
        );
        let s = Suite { _host: host, world };
        init_workspace(
            &s.db(),
            KEY,
            MAIN,
            1.0,
            &WorkspaceFields {
                name: Some("api garden"),
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        add_worker(
            &s.db(),
            KEY,
            NewSession {
                name: WORKER,
                ..NewSession::default()
            },
            1.0,
        )
        .unwrap();
        s
    }

    fn db(&self) -> Db {
        std::fs::create_dir_all(self.world.state_dir()).unwrap();
        Db::open(
            &overlord_db::path_in(&self.world.state_dir()),
            &self.world.env,
        )
        .unwrap()
    }

    /// `overlord <args>` as `session` (the user's shell when `None`), with `extra` over the world.
    fn run(&self, session: Option<&str>, extra: &[(&str, &str)], args: &[&str]) -> Ran {
        let mut cli = verb_support::Cli::new(&self.world);
        cli.args(args);
        if let Some(session) = session {
            cli.env("OVERLORD_SESSION", session);
        }
        for (k, v) in extra {
            cli.env(k, v);
        }
        let out = cli.run();
        Ran {
            code: out.code,
            out: out.stdout,
            err: out.stderr,
        }
    }

    /// `overlord api get --project KEY <path>`: it runs on the client, against `origin` with `token`, no verb server.
    fn get(&self, token: &str, origin: &str, path: &str) -> Ran {
        let out = verb_support::Cli::new(&self.world)
            .args(["api", "get", "--project", KEY, path])
            .env("OVERLORD_URL", origin)
            .env("OVERLORD_TOKEN", token)
            .run_local();
        Ran {
            code: out.code,
            out: out.stdout,
            err: out.stderr,
        }
    }
}

#[test]
fn api_get_needs_an_overlordd_to_reach_and_a_path_from_the_root() {
    let s = Suite::new();
    let out = verb_support::Cli::new(&s.world)
        .args(["api", "get", "--project", KEY, "/snapshot"])
        .run_local();
    let nowhere = Ran {
        code: out.code,
        out: out.stdout,
        err: out.stderr,
    };
    assert_eq!(nowhere.code, 1, "{}", nowhere.err);
    // The test world's state dir is its own: the client refuses rather than fall back to a client file.
    assert!(
        nowhere.error().contains("not the live state dir")
            && nowhere
                .error()
                .contains("never falls back to the client file"),
        "{}",
        nowhere.out
    );
    let relative = s.get(TOKEN, "http://127.0.0.1:9", "api/snapshot");
    assert_eq!(relative.code, 1, "{}", relative.err);
    assert_eq!(relative.error(), "the path starts with /: api/snapshot");
}

#[test]
fn api_get_sends_the_clients_token_and_prints_a_json_answer() {
    let s = Suite::new();
    let (origin, seen) = overlordd(&s.world, 200, "application/json", r#"{"ok":true}"#);
    let ran = s.get(TOKEN, &origin, "/snapshot");
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(ran.json(), json!({ "ok": true }));
    assert_eq!(
        *seen.lock().unwrap(),
        [Seen {
            line: "GET /api/snapshot?project=%2Ftest%2Fapi".into(),
            authorization: format!("Bearer {TOKEN}"),
        }]
    );
}

#[test]
fn api_get_routes_queries_without_replacing_their_explicit_project() {
    let s = Suite::new();
    for (path, target) in [
        (
            "/snapshot?limit=1",
            "/api/snapshot?limit=1&project=%2Ftest%2Fapi",
        ),
        (
            "/api/snapshot?limit=1&",
            "/api/snapshot?limit=1&project=%2Ftest%2Fapi",
        ),
        (
            "/api/snapshot?%70roject=other&limit=1",
            "/api/snapshot?%70roject=other&limit=1",
        ),
        ("/healthz?", "/healthz?project=%2Ftest%2Fapi"),
    ] {
        let (origin, seen) = overlordd(&s.world, 200, "application/json", "{}");
        let ran = s.get(TOKEN, &origin, path);
        assert_eq!(ran.code, 0, "{}", ran.err);
        assert_eq!(seen.lock().unwrap()[0].line, format!("GET {target}"));
    }
}

#[test]
fn api_get_prints_a_text_answer_as_text_and_refuses_a_non_2xx_in_its_words() {
    let s = Suite::new();
    let (origin, _) = overlordd(&s.world, 200, "text/plain", "ok");
    let text = s.get(TOKEN, &origin, "/healthz");
    assert_eq!((text.code, text.out.as_str()), (0, "ok\n"), "{}", text.err);
    let (origin, _) = overlordd(&s.world, 403, "text/plain", "not yours");
    let denied = s.get(TOKEN, &origin, "/api/sessions/Q/transcript?x=1");
    assert_eq!(denied.code, 1, "{}", denied.err);
    assert_eq!(
        denied.error(),
        "GET /api/sessions/Q/transcript?x=1: 403 not yours"
    );
}

#[test]
fn panel_read_answers_the_panels_whole_read_for_the_workspace() {
    let s = Suite::new();
    let ran = s.run(None, &[], &["panel-read", "--project", KEY]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    let read = ran.json();
    for part in ["asks", "sections", "main_now", "status"] {
        assert!(read.get(part).is_some(), "{part}: {read}");
    }
}
