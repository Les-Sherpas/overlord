//! The verbs while Vigie is on (design spec §4.3, §4.8, §5, §10.2 items 1 and 3), over the fake Vigie: the
//! leaves of `todo`, `scout`, `notify` and `notify-sync` keep their definitions (checked against the pinned
//! `GET /v1/verbs`) and run one `POST /v1/verb`; each MCP tool of the table does the same through its verb; `todo
//! link|unlink|state` call routes after Overlord's own checks; the schedules and prompts Vigie owns forward and
//! `cron add|rm` refuse them; and while Vigie is off nothing is sent, the verbs refuse and the MCP tools are hidden.

use crate::tests::api_support::{As, Fixture, KEY, app, send};
use crate::vigie::client::VIGIE_USER_CALLER;

use std::sync::Arc;

use crate::caller::Principal;
use crate::cli::tools::{Role, Tool, catalogue, for_role};
use crate::cli::{Inputs, Invocation, access, registry};
use crate::config::daemon::DaemonFile;
use crate::store::tokens::mint_session_token;
use crate::vigie::config;
use axum::http::{Method, StatusCode};
use base64::Engine as _;
use overlord_core::FakeExec;
use overlord_core::cli::argv::{OptKind, flag_of};
use overlord_testkit::fake_vigie::{Answer, FakeVigie, Recorded};
use serde_json::{Value, json};

/// The token overlordd carries to Vigie.
const VIGIE_TOKEN: &str = "vigie-service-token-3";

/// Who runs a verb.
#[derive(Debug, Clone, Copy)]
pub enum Who {
    User,
    /// The workspace's main session (`Lead`).
    Main,
    /// A worker session.
    Ann,
    System,
}

impl Who {
    fn principal(self) -> Principal {
        match self {
            Who::User => Principal::User,
            Who::Main => Principal::Session {
                name: "Lead".to_owned(),
                workspace: KEY.to_owned(),
            },
            Who::Ann => Principal::Session {
                name: "Ann".to_owned(),
                workspace: KEY.to_owned(),
            },
            Who::System => Principal::System,
        }
    }

    /// Its `Vigie-Caller`.
    pub fn header(self) -> String {
        match self {
            Who::User => VIGIE_USER_CALLER.to_owned(),
            Who::Main => format!("main@{KEY}"),
            Who::Ann => format!("session:Ann@{KEY}"),
            Who::System => "service".to_owned(),
        }
    }
}

/// What a verb printed.
#[derive(Debug)]
pub struct Ran {
    pub code: i32,
    pub out: String,
    pub err: String,
}

impl Ran {
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.out).unwrap_or_else(|e| panic!("{e}: {}{}", self.out, self.err))
    }

    pub fn error(&self) -> String {
        self.json()["error"].as_str().unwrap_or_default().to_owned()
    }
}

/// A world with the fake Vigie wired in: `vigie.url`, the service token, `vigie.home` the fixture's workspace.
pub struct World {
    pub f: Fixture,
    pub fake: FakeVigie,
}

impl World {
    /// Vigie on.
    pub fn new() -> World {
        World::wired("on")
    }

    /// Everything wired as for [`World::new`], but `vigie.enabled` off.
    pub fn off() -> World {
        World::wired("off")
    }

    fn wired(enabled: &str) -> World {
        // A verb's log lines reach its client's stderr through the subscriber overlordd's `main` installs.
        crate::telemetry::subscriber::init();
        let f = Fixture::new();
        let fake = FakeVigie::start(&f.env);
        let file = DaemonFile::of(&f.env);
        file.write(config::URL_SETTING, &fake.url()).unwrap();
        file.write(config::HOME_SETTING, KEY).unwrap();
        file.write(config::ENABLED_SETTING, enabled).unwrap();
        config::write_token(&f.env, VIGIE_TOKEN).unwrap();
        fake.require_token(VIGIE_TOKEN);
        World { f, fake }
    }

    pub fn set(&self, name: &str, value: &str) {
        DaemonFile::of(&self.f.env).write(name, value).unwrap();
    }

    /// `argv` as `who`, through the dispatcher overlordd runs a client's verb with.
    pub async fn run(&self, who: Who, argv: &[&str]) -> Ran {
        self.run_with(who, argv, None).await
    }

    pub async fn run_with(&self, who: Who, argv: &[&str], stdin: Option<&[u8]>) -> Ran {
        let env = self.f.env.clone();
        let argv: Vec<String> = argv.iter().map(|w| (*w).to_owned()).collect();
        let invocation = Invocation {
            principal: Some(who.principal()),
            inputs: Inputs {
                remote: true,
                stdin: stdin.map(<[u8]>::to_vec),
                ..Inputs::default()
            },
            rpc: Some(Arc::new(self.f.rpc.clone())),
            hand: if matches!(who, Who::User) {
                crate::approvals::Hand::Panel
            } else {
                crate::approvals::Hand::Token
            },
            ..Invocation::default()
        };
        tokio::task::spawn_blocking(move || {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let code = registry(&env).unwrap().run_as(
                &argv,
                &env,
                Arc::new(FakeExec::new()),
                invocation,
                &mut out,
                &mut err,
            );
            Ran {
                code,
                out: String::from_utf8(out).unwrap(),
                err: String::from_utf8(err).unwrap(),
            }
        })
        .await
        .unwrap()
    }

    /// The one request the fake took, which must be one.
    pub fn only(&self) -> Recorded {
        let mut all = self.fake.requests();
        assert_eq!(all.len(), 1, "{all:#?}");
        all.remove(0)
    }

    /// Vigie answers `/v1/verb` with `run`.
    pub fn verb_answers(&self, code: i32, stdout: &str, stderr: &str) {
        self.fake.route(
            "POST",
            "/v1/verb",
            Answer::json(
                200,
                &json!({"code": code, "stdout": stdout, "stderr": stderr}),
            ),
        );
    }
}

/// The Voice is the host's: any workspace reads the same.
const VOICE_ANY_WORKSPACE: &str = "/any";

/// An option as `GET /v1/verbs` lists it.
fn viewed(opt: &overlord_core::cli::argv::Opt) -> Value {
    let (kind, required, choices) = match &opt.kind {
        OptKind::String {
            required, choices, ..
        } => ("string", *required, choices.clone()),
        OptKind::Strings { required, choices } => ("strings", *required, choices.clone()),
        OptKind::Int { required, .. } => ("int", *required, None),
        OptKind::Flag => ("flag", false, None),
        OptKind::Bool => ("bool", false, None),
        OptKind::Positional {
            optional, choices, ..
        } => ("positional", !*optional, choices.clone()),
    };
    json!({
        "key": opt.key,
        "flag": flag_of(opt),
        "kind": kind,
        "required": required,
        "choices": choices,
        "help": opt.help,
    })
}

/// Overlord's options of `path`, as `GET /v1/verbs` lists them, and Vigie's.
fn options_of(
    ours: &crate::cli::Registry,
    pinned: &[Value],
    path: &str,
) -> (Vec<Value>, Vec<Value>) {
    let mine = ours
        .leaf(path)
        .unwrap()
        .opts
        .iter()
        .filter(|opt| opt.key != "project")
        .map(viewed)
        .collect();
    let theirs = pinned.iter().find(|l| l["path"] == path).unwrap()["options"]
        .as_array()
        .unwrap()
        .clone();
    (mine, theirs)
}

fn named_in(pinned: &[Value], path: &str) -> bool {
    pinned.iter().any(|l| l["path"] == path)
}

/// What differs between Overlord's leaves `ours` and Vigie's `GET /v1/verbs` answer `pinned`: a leaf missing, its
/// options, its help, its access class, or a leaf forwarded that Vigie does not list.
fn leaves_differ(ours: &crate::cli::Registry, pinned: &[Value]) -> Vec<String> {
    let mut wrong = Vec::new();
    for leaf in pinned {
        let path = leaf["path"].as_str().unwrap();
        let Some(mine) = ours.leaf(path) else {
            wrong.push(format!("{path}: no such leaf"));
            continue;
        };
        let (options, theirs) = options_of(ours, pinned, path);
        if options != theirs {
            wrong.push(format!(
                "{path}: options\n  ours:   {}\n  vigie:  {}",
                Value::Array(options),
                Value::Array(theirs)
            ));
        }
        if mine.help != leaf["help"].as_str().unwrap() {
            wrong.push(format!(
                "{path}: help\n  ours:   {}\n  vigie:  {}",
                mine.help, leaf["help"]
            ));
        }
        let class = leaf["access"].as_str().and_then(access::of_vigie);
        if class.is_none() || class != access::access_of(path) {
            wrong.push(format!(
                "{path}: access\n  ours:   {:?}\n  vigie:  {}",
                access::access_of(path),
                leaf["access"]
            ));
        }
        if !crate::vigie::verbs::forwarded(path) {
            wrong.push(format!("{path}: not forwarded"));
        }
    }
    let named: Vec<&str> = pinned.iter().map(|l| l["path"].as_str().unwrap()).collect();
    for path in crate::vigie::verbs::FORWARDED {
        if !named.contains(&path) {
            wrong.push(format!("{path}: forwarded but not Vigie's"));
        }
    }
    wrong
}

/// `pinned` as a Vigie carrying spare-cycles/vigie#30 answers it: the user's access class is `user`, no longer `loup`.
pub fn with_user_access(pinned: &[Value]) -> Vec<Value> {
    pinned
        .iter()
        .map(|leaf| {
            let mut leaf = leaf.clone();
            if leaf["access"] == "loup" {
                leaf["access"] = json!("user");
            }
            leaf
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn leaves_match_vigie() {
    let w = World::new();
    let pinned: Vec<Value> =
        serde_json::from_str(include_str!("../../tests/fixtures/vigie-verbs.json")).unwrap();
    assert_eq!(
        pinned.len(),
        27,
        "the pinned catalogue is Vigie's 27 leaves"
    );
    let ours = registry(&w.f.env).unwrap();
    let wrong = leaves_differ(&ours, &pinned);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // `todo hand-off` is Overlord's own, not Vigie's: it tells the main session, then moves the to-do in Vigie.
    assert!(ours.leaf("todo hand-off").is_some());
    assert!(!crate::vigie::verbs::forwarded("todo hand-off"));
    assert!(!named_in(&pinned, "todo hand-off"));
}

#[tokio::test(flavor = "multi_thread")]
async fn leaves_match_vigie_whether_it_names_the_user_s_class_loup_or_user() {
    let w = World::new();
    let pinned: Vec<Value> =
        serde_json::from_str(include_str!("../../tests/fixtures/vigie-verbs.json")).unwrap();
    let renamed = with_user_access(&pinned);
    let classes = |leaves: &[Value]| -> Vec<String> {
        leaves
            .iter()
            .map(|l| l["access"].as_str().unwrap().to_owned())
            .collect()
    };
    assert!(classes(&pinned).contains(&"loup".to_owned()));
    assert!(classes(&renamed).contains(&"user".to_owned()));
    assert!(!classes(&renamed).contains(&"loup".to_owned()));
    let ours = registry(&w.f.env).unwrap();
    let (before, after) = (
        leaves_differ(&ours, &pinned),
        leaves_differ(&ours, &renamed),
    );
    assert!(before.is_empty(), "{}", before.join("\n"));
    assert!(after.is_empty(), "{}", after.join("\n"));
}

#[tokio::test(flavor = "multi_thread")]
async fn scout_adopt_is_no_verb_whether_vigie_is_on_or_off() {
    let on = World::new();
    assert!(registry(&on.f.env).unwrap().leaf("scout adopt").is_none());
    let off = World::off();
    assert!(registry(&off.f.env).unwrap().leaf("scout adopt").is_none());
}

/// The ten tools of §4.3 with the arguments of one call and the argv it builds (without `--project`).
fn calls() -> Vec<(&'static str, Value, Vec<&'static str>)> {
    vec![
        (
            "todo_list",
            json!({"all": true, "json": true}),
            vec!["todo", "list", "--all", "--json"],
        ),
        (
            "todo_set_level",
            json!({"id": "todo:Ab", "level": "HIGH"}),
            vec!["todo", "set-level", "--id=Ab", "--level=HIGH"],
        ),
        (
            "todo_add",
            json!({"title": "Pay", "text": "Pay the bill", "from": ["channel=slack;id=C1:1.2"]}),
            vec![
                "todo",
                "add",
                "--title=Pay",
                "--text=Pay the bill",
                "--from=channel=slack;id=C1:1.2",
            ],
        ),
        (
            "scout_show",
            json!({"source": "slack"}),
            vec!["scout", "show", "--source=slack"],
        ),
        (
            "scout_enable",
            json!({"source": "slack"}),
            vec!["scout", "enable", "--source=slack"],
        ),
        (
            "scout_disable",
            json!({"source": "slack"}),
            vec!["scout", "disable", "--source=slack"],
        ),
        (
            "notify",
            json!({"title": "T", "message": "M"}),
            vec!["notify", "--title=T", "--message=M"],
        ),
    ]
}

fn tool(tools: &[Tool], name: &str) -> Tool {
    tools.iter().find(|t| t.name == name).unwrap().clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn every_mcp_tool_runs_its_verb_on_vigie() {
    let w = World::new();
    let tools = catalogue(&registry(&w.f.env).unwrap()).unwrap();
    for (name, args, words) in calls() {
        let built = tool(&tools, name)
            .build(args.as_object().unwrap(), "Lead")
            .unwrap();
        // The tool builds the verb's argv; the id's prefix is Overlord's to take off before Vigie reads it.
        let argv: Vec<&str> = built.argv.iter().map(String::as_str).collect();
        let vigie = format!("{name} printed\n");
        w.verb_answers(0, &vigie, &format!("{name} said\n"));
        let before = w.fake.requests().len();
        let ran = w.run(Who::Main, &argv).await;
        let sent = w.fake.requests().split_off(before);
        assert_eq!(sent.len(), 1, "{name}: {sent:?}");
        let sent = &sent[0];
        assert_eq!(
            (sent.method.as_str(), sent.path.as_str()),
            ("POST", "/v1/verb"),
            "{name}"
        );
        assert_eq!(
            sent.header("authorization"),
            Some(format!("Bearer {VIGIE_TOKEN}").as_str())
        );
        assert_eq!(
            sent.header("vigie-caller"),
            Some(Who::Main.header().as_str()),
            "{name}"
        );
        assert_eq!(sent.json(), json!({"argv": words, "stdin": null}), "{name}");
        assert_eq!(
            (ran.code, ran.out.as_str(), ran.err.as_str()),
            (0, vigie.as_str(), format!("{name} said\n").as_str()),
            "{name}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn stdout_stderr_and_the_exit_code_print_as_vigie_returned_them() {
    let w = World::new();
    w.verb_answers(3, "{\"error\": \"no such todo\"}\n", "a note\n");
    let ran = w
        .run(
            Who::User,
            &["todo", "undo", "--project", KEY, "--id", "todo:Zz"],
        )
        .await;
    assert_eq!(
        (ran.code, ran.out.as_str(), ran.err.as_str()),
        (3, "{\"error\": \"no such todo\"}\n", "a note\n")
    );
    let sent = w.only();
    // `--project` and its value are dropped, `todo:` is taken off the to-do's id, the caller is the user.
    assert_eq!(
        sent.json(),
        json!({"argv": ["todo", "undo", "--id", "Zz"], "stdin": null})
    );
    assert_eq!(sent.header("vigie-caller"), Some(VIGIE_USER_CALLER));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_s_stdin_rides_as_base64_and_a_model_verb_waits_long() {
    let w = World::new();
    w.verb_answers(0, "ok\n", "");
    let ran = w
        .run_with(
            Who::User,
            &[
                "todo",
                "followup-draft",
                "--project",
                KEY,
                "--id",
                "7",
                "--answer",
                "yes",
            ],
            Some(b"typed"),
        )
        .await;
    assert_eq!(ran.code, 0, "{}", ran.err);
    let sent = w.only();
    let stdin = base64::engine::general_purpose::STANDARD.encode(b"typed");
    assert_eq!(
        sent.json(),
        json!({
            "argv": ["todo", "followup-draft", "--id", "7", "--answer", "yes"],
            "stdin": stdin,
            "voice": crate::prompts::voice::DEFAULT,
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_draft_verbs_send_the_voice_text_as_it_is_now_and_no_other_verb_does() {
    let w = World::new();
    w.verb_answers(0, "ok\n", "");
    let db = w.f.open_db();
    for (verb, more) in [
        ("reply-draft", &[][..]),
        ("followup-draft", &["--answer", "yes"][..]),
        ("followup-accept", &[][..]),
    ] {
        let before = w.fake.requests().len();
        let mut argv = vec!["todo", verb, "--project", KEY, "--id", "7"];
        argv.extend_from_slice(more);
        let ran = w.run(Who::User, &argv).await;
        assert_eq!(ran.code, 0, "{verb}: {}", ran.err);
        assert_eq!(
            w.fake.requests().split_off(before)[0].json()["voice"],
            crate::prompts::voice::DEFAULT,
            "{verb}"
        );
    }
    // An edit is what the very next draft carries.
    crate::prompts::store::set_override(&db, "voice", "Dry. Lowercase.", 1.0).unwrap();
    let before = w.fake.requests().len();
    let ran = w
        .run(
            Who::User,
            &["todo", "reply-draft", "--project", KEY, "--id", "7"],
        )
        .await;
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(
        w.fake.requests().split_off(before)[0].json()["voice"],
        "Dry. Lowercase."
    );
    // A verb that drafts nothing carries none.
    let before = w.fake.requests().len();
    let ran = w.run(Who::User, &["todo", "list", "--project", KEY]).await;
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert!(
        w.fake.requests().split_off(before)[0]
            .json()
            .get("voice")
            .is_none()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_caller_is_who_overlordd_proved() {
    let w = World::new();
    w.verb_answers(0, "[]\n", "");
    for who in [Who::User, Who::Main, Who::Ann, Who::System] {
        // A worker session reads the inbox of its own workspace, the home workspace here.
        let argv: Vec<&str> = match who {
            Who::User | Who::System => vec!["todo", "list", "--project", KEY],
            _ => vec!["todo", "list"],
        };
        let before = w.fake.requests().len();
        let ran = w.run(who, &argv).await;
        assert_eq!(ran.code, 0, "{who:?}: {}{}", ran.out, ran.err);
        let sent = w.fake.requests().split_off(before);
        assert_eq!(
            sent[0].header("vigie-caller"),
            Some(who.header().as_str()),
            "{who:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn overlord_s_own_gates_run_before_anything_is_sent() {
    let w = World::new();
    w.verb_answers(0, "ok\n", "");
    // A worker is no main session: the access class refuses it.
    let ran = w
        .run(
            Who::Ann,
            &[
                "todo",
                "add",
                "--title",
                "t",
                "--text",
                "x",
                "--from",
                "channel=slack;id=C:1",
            ],
        )
        .await;
    assert_ne!(ran.code, 0);
    assert!(ran.error().contains("only Lead"), "{}", ran.out);
    // Changing a to-do's level is the main session's: the refusal names it.
    for argv in [vec!["todo", "set-level", "--id", "Ab", "--level", "HIGH"]] {
        let ran = w.run(Who::Ann, &argv).await;
        assert_eq!(ran.code, 1, "{argv:?}");
        assert_eq!(
            ran.error(),
            "only Lead, this workspace's main session, sets todo levels (you are Ann): a finding worth a todo goes to the main session, which adds it with its `todo_add` tool",
            "{argv:?}"
        );
    }
    let ran = w
        .run(Who::Ann, &["scout", "add", "--source", "slack"])
        .await;
    assert_eq!(ran.code, 1);
    // A session records no todo with no message; a bare `panel` source is the user's own hand.
    let ran = w
        .run(
            Who::Main,
            &[
                "todo", "add", "--title", "t", "--text", "x", "--source", "panel",
            ],
        )
        .await;
    assert_eq!(ran.code, 1);
    assert!(
        ran.error().contains("records a todo with no message"),
        "{}",
        ran.out
    );
    assert_eq!(w.fake.requests(), Vec::<Recorded>::new());
    // A session of another workspace than the home one reads no inbox.
    w.set(config::HOME_SETTING, "/elsewhere");
    for argv in [["todo", "list"]] {
        let ran = w.run(Who::Main, &argv).await;
        assert_eq!(ran.code, 1, "{argv:?}");
        assert_eq!(
            ran.error(),
            "the inbox belongs to /elsewhere's sessions",
            "{argv:?}"
        );
    }
    // the user reads it from any workspace.
    assert_eq!(
        w.run(Who::User, &["todo", "list", "--project", KEY])
            .await
            .code,
        0
    );
    assert_eq!(w.fake.requests().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn vigie_not_answering_is_the_503_text() {
    let w = World::new();
    w.set(config::URL_SETTING, "http://127.0.0.1:1");
    let ran = w.run(Who::Main, &["scout", "sources"]).await;
    assert_eq!(ran.code, 1);
    assert!(
        ran.error()
            .starts_with("Vigie unreachable at http://127.0.0.1:1: "),
        "{}",
        ran.out
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn while_vigie_is_off_every_to_do_scout_and_notify_verb_refuses_and_nothing_is_sent() {
    let w = World::off();
    for argv in [
        vec!["todo", "list", "--project", KEY],
        vec!["todo", "undo", "--project", KEY, "--id", "todo:zz"],
        vec!["todo", "hand-off", "--project", KEY, "--id", "zz"],
        vec!["scout", "sources", "--project", KEY],
        vec!["notify", "--title", "T", "--message", "M"],
        vec!["prompt", "show", "--project", KEY, "--id", "reply-draft"],
        vec!["cron", "run", "--project", KEY, "--name", "notify-sync"],
    ] {
        let ran = w.run(Who::User, &argv).await;
        assert_eq!(ran.code, 1, "{argv:?}: {}{}", ran.out, ran.err);
        assert!(
            ran.error().starts_with("to-dos are off"),
            "{argv:?}: {}",
            ran.out
        );
    }
    assert_eq!(w.fake.requests(), Vec::<Recorded>::new());
    // What is Overlord's own still answers.
    let ran = w
        .run(Who::User, &["id", "--project", KEY, "--id", "nothing"])
        .await;
    assert_eq!(ran.code, 1, "{}", ran.out);
    assert!(!ran.error().starts_with("to-dos are off"), "{}", ran.out);
    let worker = w
        .run(Who::Main, &["prompt", "show", "--id", "worker"])
        .await;
    assert_eq!(worker.code, 0, "{}", worker.out);
    assert_eq!(w.fake.requests(), Vec::<Recorded>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_to_do_tools_are_listed_only_while_vigie_is_on_and_only_to_the_main_session() {
    let w = World::new();
    let names: Vec<String> = calls()
        .into_iter()
        .map(|(name, ..)| name.to_owned())
        .collect();
    let tools = catalogue(&registry(&w.f.env).unwrap()).unwrap();
    for (name, args, _) in calls() {
        let listed = serde_json::to_value(tool(&tools, name).listed()).unwrap();
        assert_eq!(listed["name"], name);
        assert!(
            !listed["description"].as_str().unwrap().is_empty(),
            "{name}"
        );
        let properties = listed["inputSchema"]["properties"].as_object().unwrap();
        for key in args.as_object().unwrap().keys() {
            assert!(
                properties.contains_key(key),
                "{name}: {key} in {properties:?}"
            );
        }
        assert!(!properties.contains_key("project"), "{name}");
    }
    let seen = |role, vigie| -> Vec<&str> {
        for_role(&tools, role, vigie)
            .map(|t| t.name.as_str())
            .collect()
    };
    let on = seen(Role::Main, true);
    assert!(names.iter().all(|name| on.contains(&name.as_str())));
    // Off: none of the to-do, scout or notify tools, the main session's other tools stay.
    let off = seen(Role::Main, false);
    assert!(
        off.iter().all(|n| !n.starts_with("todo_")
            && !n.starts_with("scout_")
            && !n.starts_with("notify")),
        "{off:?}"
    );
    assert!(off.contains(&"dispatch"));
    for role in [Role::Builder, Role::Orchestrator] {
        for vigie in [true, false] {
            assert!(
                seen(role, vigie)
                    .iter()
                    .all(|n| !n.starts_with("todo_") && !n.starts_with("scout_")),
                "{role:?}"
            );
        }
    }
}

/// `method` as the session `Lead` over `POST /api/mcp`.
async fn mcp(w: &World, method: &str, params: Value) -> Value {
    let token = mint_session_token(&w.f.open_db(), KEY, "Lead", 1.0).unwrap();
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    let res = send(
        &app(w.f.deps()),
        Method::POST,
        "/api/mcp",
        &As::Header(format!("Bearer {token}")),
        Some(&body.to_string()),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    res.json()
}

#[tokio::test(flavor = "multi_thread")]
async fn while_vigie_is_off_tools_list_hides_the_to_do_tools_and_tools_call_refuses_them() {
    let w = World::off();
    let listed = mcp(&w, "tools/list", json!({})).await;
    let names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"dispatch"), "{names:?}");
    assert!(
        names.iter().all(|n| !n.starts_with("todo_")
            && !n.starts_with("scout_")
            && !n.starts_with("notify")),
        "{names:?}"
    );
    for (name, args, _) in calls() {
        let answer = mcp(&w, "tools/call", json!({"name": name, "arguments": args})).await;
        let result = &answer["result"];
        assert_eq!(result["isError"], true, "{name}: {answer}");
        assert_eq!(
            result["content"][0]["text"],
            format!("no tool `{name}`"),
            "{name}"
        );
    }
    assert_eq!(w.fake.requests(), Vec::<Recorded>::new());
    // On, the same call runs its verb on Vigie and the tool is listed.
    w.set(config::ENABLED_SETTING, "on");
    w.verb_answers(0, "[]\n", "");
    let listed = mcp(&w, "tools/list", json!({})).await;
    assert!(
        listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "todo_list")
    );
    let answer = mcp(
        &w,
        "tools/call",
        json!({"name": "todo_list", "arguments": {}}),
    )
    .await;
    assert_ne!(answer["result"]["isError"], true, "{answer}");
    assert_eq!(w.fake.requests_to("POST", "/v1/verb").len(), 1);
}

fn todo_json(id: &str) -> Value {
    json!({"id": id, "title": "Pay", "state": "new", "recorded_by": "Lead", "subjects": [], "tickets": [
        {"workspace": KEY, "slug": "fix-it", "closed": false}]})
}

fn seed_ticket(w: &World, slug: &str, closed: Option<f64>) {
    let db = w.f.open_db();
    db.conn()
        .execute(
            "INSERT INTO subjects (workspace, slug, title, created_ts, closed_ts) VALUES (?, ?, '', 1, ?)",
            rusqlite::params![KEY, slug, closed],
        )
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn todo_link_and_unlink_call_routes_after_the_ticket_is_checked() {
    let w = World::new();
    seed_ticket(&w, "fix-it", Some(7.5));
    w.fake.route(
        "POST",
        "/v1/todos/Ab/link",
        Answer::json(200, &todo_json("Ab")),
    );
    w.fake.route(
        "POST",
        "/v1/todos/Ab/unlink",
        Answer::json(200, &todo_json("Ab")),
    );
    let linked = w
        .run(
            Who::Main,
            &["todo", "link", "--id", "todo:Ab", "--slug", "fix-it"],
        )
        .await;
    assert_eq!(linked.code, 0, "{}{}", linked.out, linked.err);
    // The to-do prints as the route's answer, `tickets` removed.
    let mut expected = todo_json("Ab");
    expected.as_object_mut().unwrap().remove("tickets");
    assert_eq!(linked.json(), expected);
    let sent = w.only();
    assert_eq!(
        (sent.method.as_str(), sent.path.as_str()),
        ("POST", "/v1/todos/Ab/link")
    );
    assert_eq!(sent.query_pairs(), [("viewer".to_owned(), KEY.to_owned())]);
    assert_eq!(
        sent.json(),
        json!({"workspace": KEY, "slug": "fix-it", "closed_ts": 7.5})
    );
    assert_eq!(
        sent.header("vigie-caller"),
        Some(Who::Main.header().as_str())
    );

    let unlinked = w
        .run(
            Who::Main,
            &["todo", "unlink", "--id", "Ab", "--slug", "fix-it"],
        )
        .await;
    assert_eq!(unlinked.json(), expected);
    let sent = w.fake.requests().pop().unwrap();
    assert_eq!(sent.path, "/v1/todos/Ab/unlink");
    assert_eq!(sent.json(), json!({"workspace": KEY, "slug": "fix-it"}));

    // An unknown slug is refused here, as today, and nothing more is sent.
    let before = w.fake.requests().len();
    let unknown = w
        .run(Who::Main, &["todo", "link", "--id", "Ab", "--slug", "nope"])
        .await;
    assert_eq!(unknown.code, 1);
    assert!(unknown.error().contains("nope"), "{}", unknown.out);
    assert_eq!(w.fake.requests().len(), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn todo_state_closes_only_what_the_main_session_recorded() {
    let w = World::new();
    w.fake
        .route("GET", "/v1/todos/Ab", Answer::json(200, &todo_json("Ab")));
    let mut closed = todo_json("Ab");
    closed["state"] = json!("done");
    w.fake
        .route("POST", "/v1/todos/Ab/state", Answer::json(200, &closed));
    let ran = w
        .run(
            Who::Main,
            &[
                "todo", "state", "--id", "todo:Ab", "--state", "done", "--note", "paid",
            ],
        )
        .await;
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert_eq!(ran.json()["state"], "done");
    let sent = w.fake.requests();
    assert_eq!(
        sent.iter()
            .map(|r| (r.method.as_str(), r.path.as_str()))
            .collect::<Vec<_>>(),
        [("GET", "/v1/todos/Ab"), ("POST", "/v1/todos/Ab/state")]
    );
    assert_eq!(sent[1].json(), json!({"state": "done", "note": "paid"}));

    // A todo another caller recorded is the user's to close.
    let mut theirs = todo_json("Cd");
    theirs["recorded_by"] = json!("Ann");
    w.fake
        .route("GET", "/v1/todos/Cd", Answer::json(200, &theirs));
    let before = w.fake.requests().len();
    let refused = w
        .run(
            Who::Main,
            &[
                "todo", "state", "--id", "Cd", "--state", "done", "--note", "n",
            ],
        )
        .await;
    assert_eq!(refused.code, 1);
    assert!(
        refused
            .error()
            .contains("was recorded by Ann, not by you (Lead)"),
        "{}",
        refused.out
    );
    assert_eq!(w.fake.requests().len(), before + 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn cron_run_vigie_row() {
    let w = World::new();
    let row = json!({"name": "scout-scan:slack", "schedule": "0 9 * * *", "action": "scout.scan",
        "args": {"source": "slack"}, "enabled": true, "created": null, "updated": null,
        "last_run": null, "last_status": "woke: scan started", "next_run": null});
    for action in ["run", "enable", "disable"] {
        w.fake.route(
            "POST",
            &format!("/v1/schedules/scout-scan%3Aslack/{action}"),
            Answer::json(200, &row),
        );
    }
    for action in ["run", "enable", "disable"] {
        let before = w.fake.requests().len();
        let ran = w
            .run(
                Who::User,
                &[
                    "cron",
                    action,
                    "--project",
                    KEY,
                    "--name",
                    "scout-scan:slack",
                ],
            )
            .await;
        assert_eq!(ran.code, 0, "{action}: {}{}", ran.out, ran.err);
        assert_eq!(ran.json(), row, "{action}");
        let sent = w.fake.requests().split_off(before);
        assert_eq!(sent.len(), 1, "{action}");
        assert_eq!(sent[0].method, "POST");
        assert_eq!(
            sent[0].path,
            format!("/v1/schedules/scout-scan%3Aslack/{action}")
        );
        assert_eq!(sent[0].header("vigie-caller"), Some(VIGIE_USER_CALLER));
    }
    // Vigie's refusal and its 404 are the verb's.
    w.fake.route(
        "POST",
        "/v1/schedules/notify-sync/run",
        Answer::json(
            409,
            &json!({"error": "schedule \"notify-sync\" is disabled"}),
        ),
    );
    let refused = w
        .run(
            Who::User,
            &["cron", "run", "--project", KEY, "--name", "notify-sync"],
        )
        .await;
    assert_eq!(refused.code, 1);
    assert_eq!(refused.error(), "schedule \"notify-sync\" is disabled");
}

#[tokio::test(flavor = "multi_thread")]
async fn cron_add_and_rm_refuse_what_belongs_to_vigie() {
    let w = World::new();
    for name in ["scout-scan:slack", "notify-sync"] {
        for argv in [
            vec![
                "cron",
                "add",
                "--project",
                KEY,
                "--name",
                name,
                "--schedule",
                "* * * * *",
                "--action",
                "scout.scan",
            ],
            vec!["cron", "rm", "--project", KEY, "--name", name],
        ] {
            let ran = w.run(Who::User, &argv).await;
            assert_eq!(ran.code, 1, "{argv:?}");
            assert_eq!(ran.error(), format!("{name} belongs to Vigie"), "{argv:?}");
        }
    }
    assert_eq!(w.fake.requests(), Vec::<Recorded>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn cron_list_adds_vigie_s_schedules_to_overlord_s_own_while_vigie_is_on() {
    let w = World::off();
    for name in ["mine", "also-mine"] {
        let ran = w
            .run(
                Who::User,
                &[
                    "cron",
                    "add",
                    "--project",
                    KEY,
                    "--name",
                    name,
                    "--schedule",
                    "0 * * * *",
                    "--action",
                    "supervisor.pass",
                ],
            )
            .await;
        assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    }
    let names = |ran: &Ran| -> Vec<String> {
        ran.json()
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["name"].as_str().unwrap().to_owned())
            .collect()
    };
    // Off: Overlord's own rows, and Vigie is not asked.
    let local = w.run(Who::Main, &["cron", "list"]).await;
    assert_eq!(names(&local), ["also-mine", "mine"]);
    assert_eq!(w.fake.requests(), Vec::<Recorded>::new());

    w.set(config::ENABLED_SETTING, "on");
    let schedule = |name: &str| {
        json!({"name": name, "schedule": "*/5 * * * *", "action": "notify.sync", "args": {},
            "enabled": true, "created": null, "updated": null, "last_run": null, "last_status": null, "next_run": null})
    };
    w.fake.route(
        "GET",
        "/v1/schedules",
        Answer::json(
            200,
            &json!([
                schedule("notify-sync"),
                schedule("scout-scan:slack"),
                schedule("vigie.backup")
            ]),
        ),
    );
    let merged = w.run(Who::Main, &["cron", "list"]).await;
    assert_eq!(merged.code, 0, "{}{}", merged.out, merged.err);
    assert_eq!(
        names(&merged),
        [
            "also-mine",
            "mine",
            "notify-sync",
            "scout-scan:slack",
            "vigie.backup"
        ]
    );
    let sent = w.fake.requests();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0].header("vigie-caller"),
        Some(Who::Main.header().as_str())
    );

    // Vigie down: Overlord's own rows alone, and a note.
    w.set(config::URL_SETTING, "http://127.0.0.1:1");
    let down = w.run(Who::Main, &["cron", "list"]).await;
    assert_eq!(names(&down), ["also-mine", "mine"]);
    assert!(
        down.err.contains("Vigie's schedules not listed"),
        "{}",
        down.err
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn prompt_show_a_vigie_prompt() {
    let w = World::new();
    let draft = json!({"id": "reply-draft", "text": "Short. Dry. No exclamation marks.\n", "default_sha": "abc", "overridden": true});
    w.fake
        .route("GET", "/v1/prompts/reply-draft", Answer::json(200, &draft));
    for who in [Who::Main, Who::Ann, Who::User] {
        let before = w.fake.requests().len();
        let argv: Vec<&str> = if matches!(who, Who::User) {
            vec!["prompt", "show", "--project", KEY, "--id", "reply-draft"]
        } else {
            vec!["prompt", "show", "--id", "reply-draft"]
        };
        let ran = w.run(who, &argv).await;
        assert_eq!(ran.code, 0, "{who:?}: {}{}", ran.out, ran.err);
        // The text that runs, as `prompt show` prints a text: whole, one newline at the end.
        assert_eq!(ran.out, "Short. Dry. No exclamation marks.\n\n", "{who:?}");
        let sent = w.fake.requests().split_off(before);
        assert_eq!(
            (sent[0].method.as_str(), sent[0].path.as_str()),
            ("GET", "/v1/prompts/reply-draft")
        );
        assert_eq!(sent[0].header("vigie-caller"), Some(who.header().as_str()));
    }
    // Its shipped default is Vigie's, and an override hides it.
    let default = w
        .run(
            Who::Main,
            &["prompt", "show", "--id", "reply-draft", "--default"],
        )
        .await;
    assert_eq!(default.code, 1);
    // A prompt Overlord keeps is Overlord's.
    let before = w.fake.requests().len();
    let worker = w
        .run(Who::Main, &["prompt", "show", "--id", "worker"])
        .await;
    assert_eq!(worker.code, 0, "{}", worker.out);
    assert_eq!(w.fake.requests().len(), before);
    // Vigie answers 404 for a prompt it has not: the verb refuses.
    w.fake.route(
        "GET",
        "/v1/prompts/calendar-order",
        Answer::json(404, &json!({"error": "no such prompt"})),
    );
    let missing = w
        .run(Who::Main, &["prompt", "show", "--id", "calendar-order"])
        .await;
    assert_eq!(
        (missing.code, missing.error().as_str()),
        (1, "no such prompt")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn prompt_set_and_unset_write_vigie_s_prompt_for_the_user_alone() {
    let w = World::new();
    let after = |overridden: bool| json!({"id": "reply-draft", "text": "T", "default_sha": "abc", "overridden": overridden});
    w.fake.route(
        "PUT",
        "/v1/prompts/reply-draft",
        Answer::json(200, &after(true)),
    );
    w.fake.route(
        "DELETE",
        "/v1/prompts/reply-draft",
        Answer::json(200, &after(false)),
    );
    let written = w
        .run(
            Who::User,
            &[
                "prompt",
                "set",
                "--project",
                KEY,
                "--id",
                "reply-draft",
                "--text",
                "New text",
            ],
        )
        .await;
    assert_eq!(written.code, 0, "{}{}", written.out, written.err);
    assert_eq!(written.json(), after(true));
    let sent = w.only();
    assert_eq!(sent.method, "PUT");
    assert_eq!(
        sent.header("content-type"),
        Some("text/plain; charset=utf-8")
    );
    assert_eq!(sent.body, "New text");
    assert_eq!(sent.header("vigie-caller"), Some(VIGIE_USER_CALLER));

    let via_stdin = w
        .run_with(
            Who::User,
            &[
                "prompt",
                "set",
                "--project",
                KEY,
                "--id",
                "reply-draft",
                "--stdin",
            ],
            Some(b"From stdin"),
        )
        .await;
    assert_eq!(via_stdin.code, 0, "{}{}", via_stdin.out, via_stdin.err);
    assert_eq!(w.fake.requests().pop().unwrap().body, "From stdin");

    let unset = w
        .run(
            Who::User,
            &["prompt", "unset", "--project", KEY, "--id", "reply-draft"],
        )
        .await;
    assert_eq!(unset.json(), after(false));
    let sent = w.fake.requests().pop().unwrap();
    assert_eq!(
        (sent.method.as_str(), sent.path.as_str()),
        ("DELETE", "/v1/prompts/reply-draft")
    );

    // A session edits no prompt: Overlord's gate refuses it first.
    let before = w.fake.requests().len();
    let refused = w
        .run(
            Who::Main,
            &["prompt", "set", "--id", "reply-draft", "--text", "x"],
        )
        .await;
    assert_eq!(refused.code, 1);
    assert_eq!(w.fake.requests().len(), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_to_do_id_may_be_written_with_its_kind_and_is_read_bare() {
    let w = World::new();
    w.fake.route(
        "GET",
        "/v1/todos/zz",
        Answer::json(404, &json!({"error": "no todo zz"})),
    );
    let ran = w
        .run(
            Who::User,
            &["todo", "hand-off", "--project", KEY, "--id", "todo:zz"],
        )
        .await;
    assert_eq!(ran.code, 1, "{}", ran.out);
    assert_eq!(ran.error(), "no todo zz");
    assert_eq!(w.only().path, "/v1/todos/zz");
}

fn legacy_voice(text: &str, overridden: bool) -> Answer {
    Answer::json(
        200,
        &json!({"id": "voice", "text": text, "default_sha": "abc", "overridden": overridden}),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn a_legacy_voice_override_is_carried_once_into_the_voice_setting_and_a_reset_gives_the_default()
 {
    use crate::prompts::voice::{Carry, carry_legacy};
    let w = World::new();
    let db = w.f.open_db();
    w.fake.route(
        "GET",
        "/v1/prompts/voice",
        legacy_voice("Dry. Lowercase.\nSign: z.\n", true),
    );
    assert_eq!(
        carry_legacy(&w.f.env, &|| Ok(w.f.open_db()), 1_800_000_000.0)
            .await
            .unwrap(),
        Carry::Carried
    );
    // Exactly the legacy text, as the user's own: the setting reads overridden and `overlord voice` prints it.
    let state = crate::prompts::state_of(&db, VOICE_ANY_WORKSPACE, "voice").unwrap();
    assert_eq!(state.state, crate::prompts::State::Overridden);
    assert_eq!(state.text, "Dry. Lowercase.\nSign: z.\n");
    assert!(
        crate::prompts::voice::read(&db)
            .unwrap()
            .ends_with("Voice:\nDry. Lowercase.\nSign: z.\n")
    );
    // A reset returns the default, and the carry never runs again: the reset stays.
    crate::prompts::unset(&db, VOICE_ANY_WORKSPACE, "voice", 1.0).unwrap();
    assert_eq!(
        crate::prompts::effective(&db, "voice").unwrap(),
        crate::prompts::voice::DEFAULT
    );
    let asked = w.fake.requests().len();
    assert_eq!(
        carry_legacy(&w.f.env, &|| Ok(w.f.open_db()), 1_800_000_001.0)
            .await
            .unwrap(),
        Carry::NothingToCarry
    );
    assert_eq!(
        w.fake.requests().len(),
        asked,
        "settled: Vigie is not asked again"
    );
    assert_eq!(
        crate::prompts::effective(&db, "voice").unwrap(),
        crate::prompts::voice::DEFAULT
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn no_legacy_voice_override_leaves_the_neutral_default() {
    use crate::prompts::voice::{Carry, carry_legacy};
    let w = World::new();
    let db = w.f.open_db();
    w.fake.route(
        "GET",
        "/v1/prompts/voice",
        legacy_voice("Vigie's shipped default.", false),
    );
    assert_eq!(
        carry_legacy(&w.f.env, &|| Ok(w.f.open_db()), 1.0)
            .await
            .unwrap(),
        Carry::NothingToCarry
    );
    let state = crate::prompts::state_of(&db, VOICE_ANY_WORKSPACE, "voice").unwrap();
    assert_eq!(state.state, crate::prompts::State::Default);
    assert_eq!(state.text, crate::prompts::voice::DEFAULT);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_voice_the_user_already_saved_is_never_overwritten_by_the_carry() {
    use crate::prompts::voice::{Carry, carry_legacy};
    let w = World::new();
    let db = w.f.open_db();
    crate::prompts::store::set_override(&db, "voice", "Mine, saved after the upgrade.", 1.0)
        .unwrap();
    w.fake.route(
        "GET",
        "/v1/prompts/voice",
        legacy_voice("The old one.", true),
    );
    assert_eq!(
        carry_legacy(&w.f.env, &|| Ok(w.f.open_db()), 2.0)
            .await
            .unwrap(),
        Carry::Carried
    );
    assert_eq!(
        crate::prompts::effective(&db, "voice").unwrap(),
        "Mine, saved after the upgrade."
    );
    assert_eq!(w.fake.requests(), Vec::<Recorded>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_carry_waits_while_vigie_is_off_or_unreachable_and_settles_when_it_answers() {
    use crate::prompts::voice::{Carry, carry_legacy};
    let off = World::off();
    assert_eq!(
        carry_legacy(&off.f.env, &|| Ok(off.f.open_db()), 1.0)
            .await
            .unwrap(),
        Carry::VigieOff
    );
    assert_eq!(off.fake.requests(), Vec::<Recorded>::new());

    let w = World::new();
    let db = w.f.open_db();
    w.set(config::URL_SETTING, "http://127.0.0.1:1");
    assert_eq!(
        carry_legacy(&w.f.env, &|| Ok(w.f.open_db()), 1.0)
            .await
            .unwrap(),
        Carry::Unreadable
    );
    assert_eq!(
        crate::prompts::state_of(&db, VOICE_ANY_WORKSPACE, "voice")
            .unwrap()
            .state,
        crate::prompts::State::Default
    );
    w.set(config::URL_SETTING, &w.fake.url());
    w.fake
        .route("GET", "/v1/prompts/voice", legacy_voice("Later.", true));
    assert_eq!(
        carry_legacy(&w.f.env, &|| Ok(w.f.open_db()), 2.0)
            .await
            .unwrap(),
        Carry::Carried
    );
    assert_eq!(crate::prompts::effective(&db, "voice").unwrap(), "Later.");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_vigie_without_a_voice_prompt_settles_the_carry_with_nothing_carried() {
    use crate::prompts::voice::{Carry, carry_legacy};
    let w = World::new();
    let db = w.f.open_db();
    w.fake.route(
        "GET",
        "/v1/prompts/voice",
        Answer::json(404, &json!({"error": "no prompt voice"})),
    );
    assert_eq!(
        carry_legacy(&w.f.env, &|| Ok(w.f.open_db()), 1.0)
            .await
            .unwrap(),
        Carry::NothingToCarry
    );
    assert_eq!(
        crate::prompts::state_of(&db, VOICE_ANY_WORKSPACE, "voice")
            .unwrap()
            .state,
        crate::prompts::State::Default
    );
    let asked = w.fake.requests().len();
    carry_legacy(&w.f.env, &|| Ok(w.f.open_db()), 2.0)
        .await
        .unwrap();
    assert_eq!(w.fake.requests().len(), asked, "settled: not asked again");
}
