//! `overlord config get|set|unset|models` in-process in a world with the fake
//! session host (`Q`, the main session, and `Ann` both run as this test process, the ancestor of each CLI it spawns); with the
//! config cases of the TS db CLI tests (the merge-gate case's `config set` loop).
//!
//! `config models` is the TS config CLI case "lists the catalog, sorted, `OpenRouter`'s ~ aliases included".
//!
//! Left out: "turns a lane back to its default" and every `merge.enabled.*` case of the TS db CLI tests (the lanes
//! are gone: `merge.auto-merge` replaces them); the `roles.coordinator.enabled` main-only gate expectation of the merge-gate case (the role
//! switches are dropped: the id is refused as unknown, asserted instead); "the main session's name holds only from her own rpc
//! child" (translated on `pin add`, the same gate, in `tests/it/workspace_verbs.rs`).

use crate::tests::verb_support;
use overlord_core::Env;

use std::sync::{Arc, Mutex};

use crate::tests::config_support;

use std::time::{SystemTime, UNIX_EPOCH};

use crate::rpc::fake::{FakeHost, FakeRpc};
use crate::secrets::age::tests::throwaway_recipient;
use crate::secrets::self_service::{self, Action};
use crate::secrets::{Scope, SecretStore};
use crate::store::sessions::{NewSession, add_worker};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use config_support::is_dropped_setting;
use overlord_db::Db;
use overlord_testkit::World;
use serde_json::{Value, json};

const KEY: &str = "/test/config";
const MAIN: &str = "Q";
const SESSION: &str = "Ann";
const T0: f64 = 1.0;

/// Fields drop in order: the host, then the server, both before the world whose dir holds the host's socket and the
/// server's db.
struct Suite {
    _host: verb_support::Hosted,
    server: verb_support::VerbServer,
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

impl Suite {
    fn new() -> Suite {
        let mut world = World::new();
        world.env = world
            .env
            .clone()
            .with("OVERLORD_BACKUP_RECIPIENT", throwaway_recipient());
        let mut rpc = FakeRpc::new();
        for session in [MAIN, SESSION] {
            rpc.child(session).pid = std::process::id();
        }
        let host = verb_support::host(
            &world.state_dir(),
            Arc::new(FakeHost::of(Arc::new(Mutex::new(rpc)))),
        );
        // The world is written before its server starts, and one server answers every command the suite runs: the
        // 44-row sweep below starts it per command otherwise, which takes minutes under coverage and trips nextest's
        // 60 s kill for a test that is slow, not hung.
        {
            let db = Suite::open(&world);
            init_workspace(
                &db,
                KEY,
                MAIN,
                T0,
                &WorkspaceFields {
                    name: Some("config garden"),
                    ..WorkspaceFields::default()
                },
            )
            .unwrap();
            // Ann holds a role here, so overlordd mints her a token.
            add_worker(
                &db,
                KEY,
                NewSession {
                    name: SESSION,
                    ..NewSession::default()
                },
                T0,
            )
            .unwrap();
        }
        let server = verb_support::VerbServer::start(&world.env);
        Suite {
            _host: host,
            server,
            world,
        }
    }

    fn db(&self) -> Db {
        Suite::open(&self.world)
    }

    fn open(world: &World) -> Db {
        std::fs::create_dir_all(world.state_dir()).unwrap();
        Db::open(&overlord_db::path_in(&world.state_dir()), &world.env).unwrap()
    }

    /// `overlord config <verb> --project KEY <args>` as `agent`, with `extra` over the world and `stdin` written.
    fn run_with(
        &self,
        session: &str,
        extra: &[(&str, &str)],
        stdin: Option<&str>,
        verb: &str,
        args: &[&str],
    ) -> Ran {
        self.send(session, extra, stdin, verb, args, true)
    }

    /// The first call of a verb the user must approve: no approval is made.
    fn first_call(&self, session: &str, verb: &str, args: &[&str]) -> Ran {
        self.send(session, &[], None, verb, args, false)
    }

    fn send(
        &self,
        session: &str,
        extra: &[(&str, &str)],
        stdin: Option<&str>,
        verb: &str,
        args: &[&str],
        approved: bool,
    ) -> Ran {
        let mut cli = verb_support::Cli::new(&self.world);
        cli.args(["config", verb, "--project", KEY])
            .args(args)
            .env("OVERLORD_SESSION", session)
            .stdin(stdin.unwrap_or_default());
        if approved {
            cli.approved();
        }
        for (k, v) in extra {
            cli.env(k, v);
        }
        let out = cli.run_over(&self.server);
        Ran {
            code: out.code,
            out: out.stdout,
            err: out.stderr,
        }
    }

    fn run(&self, session: &str, verb: &str, args: &[&str]) -> Ran {
        self.run_with(session, &[], None, verb, args)
    }

    /// Every `web_audit` row, newest first: `(subject, verb, target, outcome, detail)`.
    fn audit(&self) -> Vec<crate::tests::api_support::AuditRow> {
        crate::tests::api_support::audit_rows(&self.db())
    }
}

/// The gap this ticket closes: a `config set|unset` over the CLI changed a setting and left no record of *which*
/// one. `POST /api/verb` writes its `verb.run` row, whose target is the verb (`config set`) and never the id, while
/// the web path writes `setting.set`/`setting.unset` on the id. A CLI write now writes the same row.
///
/// Run against the code before the fix, the `setting.set`/`setting.unset` assertions below find no row at all.
#[test]
fn a_cli_set_and_unset_record_the_setting_the_actor_and_the_outcome() {
    let s = Suite::new();
    let stored = "capacity.scale-in";
    let waiting = s.first_call(MAIN, "set", &["--id", "backup.target", "--value", "h:/x"]);
    assert_eq!(waiting.code, 2, "{} {}", waiting.out, waiting.err);
    assert_eq!(waiting.json()["approval"], json!(1));
    assert!(s.audit().iter().all(|r| r.1 != "setting.set"));
    let set = s.run(MAIN, "set", &["--id", stored, "--value", "7"]);
    assert_eq!(set.code, 0, "{} {}", set.out, set.err);
    let row = |verb: &str| {
        s.audit()
            .into_iter()
            .find(|r| r.1 == verb)
            .unwrap_or_else(|| panic!("no `{verb}` row: {:?}", s.audit()))
    };
    let (subject, verb, target, outcome, detail) = row("setting.set");
    assert_eq!(
        (
            subject.as_deref(),
            verb.as_str(),
            target.as_deref(),
            outcome.as_str(),
            detail.as_deref(),
        ),
        (
            Some("session:Q"),
            "setting.set",
            Some(stored),
            "ok",
            Some("7")
        )
    );
    // The daemon settings are the ones this ticket was filed for: a file-only write an operator later asks about.
    let daemon = "backup.target";
    let set = s.run(
        MAIN,
        "set",
        &["--id", daemon, "--value", "host:/srv/backups"],
    );
    assert_eq!(set.code, 0, "{} {}", set.out, set.err);
    assert_eq!(
        s.audit()
            .into_iter()
            .find(|r| r.1 == "setting.set" && r.2.as_deref() == Some(daemon))
            .map(|r| (r.3, r.4)),
        Some(("ok".to_owned(), Some("host:/srv/backups".to_owned())))
    );
    let unset = s.run(MAIN, "unset", &["--id", stored]);
    assert_eq!(unset.code, 0, "{} {}", unset.out, unset.err);
    let (subject, verb, target, outcome, _) = row("setting.unset");
    assert_eq!(
        (
            subject.as_deref(),
            verb.as_str(),
            target.as_deref(),
            outcome.as_str(),
        ),
        (Some("session:Q"), "setting.unset", Some(stored), "ok")
    );
}

/// A refused write is recorded too, naming the setting and the actor, as the web path records it.
#[test]
fn a_refused_cli_set_is_recorded_as_refused_on_the_id() {
    let s = Suite::new();
    let refused = s.run(MAIN, "set", &["--id", "upgrade.auto", "--value", "maybe"]);
    assert_ne!(refused.code, 0, "{} {}", refused.out, refused.err);
    let (subject, verb, target, outcome, detail) = s
        .audit()
        .into_iter()
        .find(|r| r.1 == "setting.set")
        .unwrap_or_else(|| panic!("no `setting.set` row: {:?}", s.audit()));
    assert_eq!(
        (
            subject.as_deref(),
            verb.as_str(),
            target.as_deref(),
            outcome.as_str(),
        ),
        (
            Some("session:Q"),
            "setting.set",
            Some("upgrade.auto"),
            "refused"
        )
    );
    assert!(
        detail.as_deref().is_some_and(|d| d.contains("on or off")),
        "{detail:?}"
    );
}

#[test]
fn unset_is_the_main_sessions_on_a_main_only_setting_a_worker_is_refused_the_main_session_gives_the_default_back()
 {
    let s = Suite::new();
    let id = "upgrade.auto";
    let set = s.run(MAIN, "set", &["--id", id, "--value", "on"]);
    assert_eq!(set.code, 0, "{} {}", set.out, set.err);
    let refused = s.run(SESSION, "unset", &["--id", id]);
    assert_ne!(refused.code, 0);
    assert!(format!("{}{}", refused.out, refused.err).contains("main session"));
    let done = s.run(MAIN, "unset", &["--id", id]);
    assert_eq!(done.code, 0, "{} {}", done.out, done.err);
    let row = done.json();
    assert_eq!(
        (&row["default"], &row["id"], &row["value"]),
        (&json!("off"), &json!(id), &json!("off"))
    );
}

#[test]
fn only_the_main_session_names_the_user_and_the_name_is_one_plain_line() {
    let s = Suite::new();
    let refused = s.run(SESSION, "set", &["--id", "user.name", "--value", "Mallory"]);
    assert_ne!(refused.code, 0);
    assert!(format!("{}{}", refused.out, refused.err).contains("main session"));
    for bad in ["</rule>", "a\nb", "{{ KEY }}"] {
        let out = s.run(MAIN, "set", &["--id", "user.name", "--value", bad]);
        assert_ne!(out.code, 0, "{bad:?}");
    }
    let set = s.run(MAIN, "set", &["--id", "user.name", "--value", "Ada"]);
    assert_eq!(set.code, 0, "{} {}", set.out, set.err);
    assert_eq!(set.json()["value"], json!("Ada"));
}

#[test]
fn the_main_session_picks_the_update_channel_and_a_worker_is_refused() {
    let s = Suite::new();
    let id = "upgrade.channel";
    let refused = s.run(SESSION, "set", &["--id", id, "--value", "homebrew-tap"]);
    assert_ne!(refused.code, 0);
    let set = s.run(MAIN, "set", &["--id", id, "--value", "homebrew-tap"]);
    assert_eq!(set.code, 0, "{} {}", set.out, set.err);
    let row = set.json();
    assert_eq!(
        (&row["default"], &row["value"]),
        (&json!("repository"), &json!("homebrew-tap"))
    );
    let bad = s.run(MAIN, "set", &["--id", id, "--value", "brew"]);
    assert_ne!(bad.code, 0);
}

#[test]
fn a_worker_is_refused_a_main_only_switch_and_a_dropped_role_switch_is_no_setting() {
    let s = Suite::new();
    let panel = s.run(
        SESSION,
        "set",
        &["--id", "panel.section.todos", "--value", "off"],
    );
    assert_ne!(panel.code, 0);
    assert!(
        format!("{}{}", panel.err, panel.out).contains("only Q, this workspace's main session"),
        "{}",
        panel.out
    );
    let profile = s.run(
        MAIN,
        "set",
        &["--id", "roles.coordinator.enabled", "--value", "on"],
    );
    assert_eq!(profile.code, 1);
    assert_eq!(
        profile.error(),
        "no setting 'roles.coordinator.enabled': overlord config get lists them"
    );
}

#[test]
fn set_takes_exactly_one_of_value_and_stdin() {
    let s = Suite::new();
    for args in [
        &["--id", "footprint.model"][..],
        &["--id", "footprint.model", "--value", "a/b", "--stdin"][..],
    ] {
        let out = s.run(MAIN, "set", args);
        assert_eq!(out.code, 1);
        assert_eq!(
            out.error(),
            "config set takes exactly one of --value and --stdin"
        );
    }
}

#[test]
fn set_refuses_a_secret_in_argv_without_repeating_it_and_takes_it_on_stdin() {
    let s = Suite::new();
    let id = "mimic.key";
    let out = s.run(MAIN, "set", &["--id", id, "--value", "k-leak-1"]);
    assert_eq!(out.code, 1, "{id}: {} {}", out.out, out.err);
    assert_eq!(
        out.error(),
        format!("{id} is a secret: pipe it with --stdin, never in argv")
    );
    assert!(!format!("{}{}", out.out, out.err).contains("k-leak-1"));
    assert_eq!(crate::mimic::config::key(&s.world.env).unwrap(), None);
    let out = s.run_with(
        MAIN,
        &[],
        Some("k-piped-1\n"),
        "set",
        &["--id", "mimic.key", "--stdin"],
    );
    assert_eq!(out.code, 0, "{} {}", out.out, out.err);
    assert_eq!(
        crate::mimic::config::key(&s.world.env).unwrap().as_deref(),
        Some("k-piped-1")
    );
}

const LEAK: &str = "tok-leak-0123456789-abcdef";

fn authorize(s: &Suite, name: &str, action: Action) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();
    self_service::authorize(
        &s.db(),
        &Env::empty(),
        Scope::Perso,
        name,
        action,
        "the user",
        now,
    )
    .unwrap();
}

fn stored(s: &Suite, name: &str) -> bool {
    let db = s.db();
    SecretStore::new(&db, &s.world.env)
        .stored_one(Scope::Perso, name)
        .unwrap()
        .is_some()
}

#[test]
fn the_main_session_sets_an_own_secret_only_with_the_users_authorization_and_never_sees_it_back() {
    let s = Suite::new();
    let id = "secret.perso.NTFY_TOKEN";
    let refused = s.run(MAIN, "set", &["--id", id, "--value", LEAK]);
    assert_eq!(refused.code, 1, "{} {}", refused.out, refused.err);
    assert!(
        refused.error().contains("has not authorized"),
        "{}",
        refused.error()
    );
    assert!(!stored(&s, "NTFY_TOKEN"));
    authorize(&s, "NTFY_TOKEN", Action::Set);
    let done = s.run(MAIN, "set", &["--id", id, "--value", LEAK]);
    assert_eq!(done.code, 0, "{} {}", done.out, done.err);
    assert_eq!(done.json()["value"], Value::Null);
    assert_eq!(done.json()["sealed"]["stored"], json!(true));
    assert!(stored(&s, "NTFY_TOKEN"));
    let log = s.run(MAIN, "get", &[]).out;
    assert!(!log.contains(LEAK));
    let audit = self_service::audit(&s.db()).unwrap();
    assert_eq!(
        audit
            .iter()
            .map(|e| (e.outcome.as_str(), e.by.as_str()))
            .collect::<Vec<_>>(),
        [("applied", MAIN), ("refused", MAIN)]
    );
    assert!(!format!("{audit:?}").contains(LEAK));
}

#[test]
fn a_second_secret_change_within_fifteen_minutes_is_refused_with_the_time_left() {
    let s = Suite::new();
    authorize(&s, "NTFY_TOKEN", Action::Set);
    authorize(&s, "SCOUT_SLACK_USER_TOKEN", Action::Set);
    let first = s.run(
        MAIN,
        "set",
        &["--id", "secret.perso.NTFY_TOKEN", "--value", LEAK],
    );
    assert_eq!(first.code, 0, "{} {}", first.out, first.err);
    let second = s.run(
        MAIN,
        "set",
        &[
            "--id",
            "secret.perso.SCOUT_SLACK_USER_TOKEN",
            "--value",
            LEAK,
        ],
    );
    assert_eq!(second.code, 1, "{} {}", second.out, second.err);
    assert!(
        second.error().contains("minutes ago: wait 1"),
        "{}",
        second.error()
    );
    assert!(!format!("{}{}", second.out, second.err).contains(LEAK));
    assert!(!stored(&s, "SCOUT_SLACK_USER_TOKEN"));
    let cleared = s.run(MAIN, "unset", &["--id", "secret.perso.NTFY_TOKEN"]);
    assert!(
        cleared.error().contains("has not authorized"),
        "{}",
        cleared.error()
    );
    assert!(stored(&s, "NTFY_TOKEN"));
}

#[test]
fn a_secret_overlord_does_not_read_itself_and_a_worker_are_refused_even_with_a_grant() {
    let s = Suite::new();
    authorize(&s, "NTFY_TOKEN", Action::Set);
    let worker = s.run(
        SESSION,
        "set",
        &["--id", "secret.perso.NTFY_TOKEN", "--value", LEAK],
    );
    assert_eq!(worker.code, 1, "{} {}", worker.out, worker.err);
    assert!(
        worker.error().contains("main session"),
        "{}",
        worker.error()
    );
    assert!(!stored(&s, "NTFY_TOKEN"));
    let unknown = s.run(
        MAIN,
        "set",
        &["--id", "secret.perso.WHATSAPP_MCP_TOKEN", "--value", LEAK],
    );
    assert!(
        unknown
            .error()
            .contains("not a secret overlord reads itself"),
        "{}",
        unknown.error()
    );
    assert!(!format!("{}{}", unknown.out, unknown.err).contains(LEAK));
}

#[test]
fn only_the_user_authorizes_a_secret_change() {
    let s = Suite::new();
    let mut cli = verb_support::Cli::new(&s.world);
    cli.args(["secret", "authorize", "--scope", "perso", "NTFY_TOKEN"])
        .env("OVERLORD_SESSION", MAIN)
        .approved();
    let by_main = cli.run();
    assert_ne!(by_main.code, 0, "{} {}", by_main.stdout, by_main.stderr);
    let mut cli = verb_support::Cli::new(&s.world);
    cli.args(["secret", "authorize", "--scope", "perso", "NTFY_TOKEN"])
        .approved();
    let by_user = cli.run();
    assert_eq!(by_user.code, 0, "{} {}", by_user.stdout, by_user.stderr);
    let done = s.run(
        MAIN,
        "set",
        &["--id", "secret.perso.NTFY_TOKEN", "--value", LEAK],
    );
    assert_eq!(done.code, 0, "{} {}", done.out, done.err);
}

#[test]
fn set_reads_stdin_with_its_one_trailing_newline_dropped() {
    let s = Suite::new();
    let out = s.run_with(
        MAIN,
        &[],
        Some("anthropic/claude-opus-5.5:med\r\n"),
        "set",
        &["--id", "footprint.model", "--stdin"],
    );
    assert_eq!(out.code, 0, "{} {}", out.out, out.err);
    assert_eq!(out.json()["value"], json!("anthropic/claude-opus-5.5:med"));
}

#[test]
fn get_lists_every_kept_setting_and_none_the_reduced_product_dropped() {
    let s = Suite::new();
    let out = s.run(MAIN, "get", &[]);
    assert_eq!(out.code, 0, "{}", out.err);
    let ids: Vec<String> = out
        .json()
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap().to_owned())
        .collect();
    assert!(ids.iter().any(|id| id == "workspace.name"));
    assert!(ids.iter().any(|id| id == "capacity.scale-in"));
    assert!(ids.iter().all(|id| !is_dropped_setting(id)), "{ids:?}");
}

#[test]
fn models_lists_the_catalog_sorted_with_openrouters_aliases() {
    let s = Suite::new();
    let catalog = s.world.root().join("catalog.json");
    std::fs::write(
        &catalog,
        r#"{"models":[{"id":"y","provider":"b"},{"id":"x","provider":"a"},{"id":"~deepseek/deepseek-flash-latest","provider":"openrouter"}]}"#,
    )
    .unwrap();
    let out = s.run_with(
        MAIN,
        &[("OVERLORD_MODEL_CATALOG", catalog.to_str().unwrap())],
        None,
        "models",
        &[],
    );
    assert_eq!(out.code, 0, "{} {}", out.out, out.err);
    assert_eq!(
        out.json(),
        json!(["a/x", "b/y", "openrouter/~deepseek/deepseek-flash-latest"])
    );
}

/// `vigie.` is main-only: a session that is not the main session is refused setting or unsetting `vigie.url`, and the main
/// session sets it (a changed address redirects every to-do write).
#[test]
fn a_worker_is_refused_vigie_url_and_enabled_and_the_main_session_sets_them() {
    let s = Suite::new();
    for verb in ["set", "unset"] {
        let args: &[&str] = if verb == "set" {
            &["--id", "vigie.url", "--value", "http://localhost:7381"]
        } else {
            &["--id", "vigie.url"]
        };
        let refused = s.run(SESSION, verb, args);
        assert_ne!(refused.code, 0, "{verb}");
        assert!(
            format!("{}{}", refused.err, refused.out)
                .contains("only Q, this workspace's main session"),
            "{verb}: {} {}",
            refused.out,
            refused.err
        );
    }
    assert_eq!(crate::vigie::config::url(&s.world.env).unwrap(), None);
    let set = s.run(
        MAIN,
        "set",
        &["--id", "vigie.url", "--value", "http://localhost:7381"],
    );
    assert_eq!(set.code, 0, "{} {}", set.out, set.err);
    assert_eq!(
        crate::vigie::config::url(&s.world.env).unwrap().as_deref(),
        Some("http://localhost:7381")
    );
    // The switch is main-only too: a worker cannot turn the to-dos on, and the main session can.
    let refused = s.run(SESSION, "set", &["--id", "vigie.enabled", "--value", "on"]);
    assert_ne!(refused.code, 0);
    assert!(!crate::vigie::config::enabled(&s.world.env).unwrap());
    let on = s.run(MAIN, "set", &["--id", "vigie.enabled", "--value", "on"]);
    assert_eq!(on.code, 0, "{} {}", on.out, on.err);
    assert!(crate::vigie::config::enabled(&s.world.env).unwrap());
    // `todos.backend` is no setting any more: Vigie is the only store.
    let backend = s.run(MAIN, "set", &["--id", "todos.backend", "--value", "vigie"]);
    assert_ne!(backend.code, 0);
    assert!(backend.error().contains("no setting"), "{}", backend.out);
}

// ── the timeout policy, through the CLI the ticket names ────────────────────────────────────────────────────────────

/// `overlord config get --id <id>` as the main session, which may write every one of them.
fn timeout_ids() -> Vec<&'static str> {
    crate::tests::config_settings::TIMEOUT_STORED
        .iter()
        .chain(crate::tests::config_settings::TIMEOUT_DAEMON.iter())
        .map(|(id, _)| *id)
        .collect()
}

#[test]
fn every_timeout_row_is_readable_and_writable_through_the_config_verb() {
    let s = Suite::new();
    let ids = timeout_ids();
    assert_eq!(ids.len(), 44, "{ids:?}");
    // `config get` lists every row; each of the 44 must be one of them, with the default it documents.
    let all = s.run(MAIN, "get", &[]);
    assert_eq!(all.code, 0, "config get: {}", all.err);
    let listed: Vec<(String, Option<String>)> = all
        .json()
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["id"].as_str().unwrap().to_owned(),
                r["default"].as_str().map(str::to_owned),
            )
        })
        .collect();
    for id in &ids {
        assert!(
            listed.iter().any(|(i, _)| i == id),
            "config get does not list {id}"
        );
        let default = listed
            .iter()
            .find(|(i, _)| i == id)
            .unwrap()
            .1
            .clone()
            .unwrap_or_else(|| panic!("{id} lists no default"));
        let set = s.run(MAIN, "set", &["--id", id, "--value", &default]);
        assert_eq!(set.code, 0, "config set --id {id}: {}", set.err);
        assert_eq!(
            set.json()["value"].as_str(),
            Some(default.as_str()),
            "{id} after config set"
        );
        let cleared = s.run(MAIN, "unset", &["--id", id]);
        assert_eq!(cleared.code, 0, "config unset --id {id}: {}", cleared.err);
        // Unset, the row reads its code default again, not null: the store holds no value for it.
        assert_eq!(
            cleared.json()["value"].as_str(),
            Some(default.as_str()),
            "{id} after unset"
        );
    }
}
