//! The identity and main gates (`crate::caller`): the principal overlordd proved is the caller; with none (a
//! `local` leaf typed in a shell), a spawn-time name is only a claim, and the caller is nobody, while a shell with no
//! such name is the user's.

use crate::tests::verb_support;

use std::sync::Mutex;

use crate::caller::{
    Caller, Gate, Principal, Sender, profile_in, proven_spawned, require_main,
    require_main_or_user, require_main_or_user_at, require_session, require_user, sender_of,
    spawned_session,
};
use crate::profile::Profile;
use crate::store::sessions::{NewSession, add_worker};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use overlord_core::{Env, Error};
use overlord_db::{Db, testdb};

const KEY: &str = "/test/workspace";
const T0: f64 = 1_800_000_000.0;
const GATE: Gate = Gate {
    does: "writes pins",
    instead: "message the main session",
};

/// `name`, as the token minted at its spawn proves it.
fn session(name: &str) -> Caller {
    Caller::new(Env::empty()).with_principal(Some(Principal::Session {
        name: name.to_owned(),
        workspace: KEY.to_owned(),
    }))
}

/// A process with exactly `vars` and no principal: a shell.
fn shell(vars: &[(&str, &str)]) -> Caller {
    Caller::new(
        vars.iter()
            .fold(Env::empty(), |env, (k, v)| env.with(k, *v)),
    )
}

fn user() -> Caller {
    Caller::new(Env::empty()).with_principal(Some(Principal::User))
}

fn db() -> Mutex<Db> {
    let db = testdb();
    init_workspace(
        &db,
        KEY,
        "Lead",
        T0,
        &WorkspaceFields {
            pane: Some("p0"),
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    for name in ["Ann", "Mallory"] {
        add_worker(
            &db,
            KEY,
            NewSession {
                name,
                ..NewSession::default()
            },
            T0,
        )
        .unwrap();
    }
    db.conn()
        .execute(
            "INSERT INTO sessions (profile, workspace, name, created_ts) VALUES ('orchestrator', ?, 'Tia', ?)",
            rusqlite::params![KEY, T0],
        )
        .unwrap();
    Mutex::new(db)
}

fn refusal<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    let e = result.unwrap_err();
    assert!(e.is_refusal(), "{e:?}");
    e.message().to_owned()
}

#[test]
fn only_a_principal_proves_a_session() {
    assert_eq!(proven_spawned(&session("Ann")).as_deref(), Some("Ann"));
    // The environment claims Ann, with every variable an rpc child is started with: nothing proves it.
    let claimed = shell(&[("OVERLORD_SESSION", "Ann"), ("OVERLORD_KEY", KEY)]);
    assert_eq!(proven_spawned(&claimed), None);
    assert_eq!(claimed.claimed_session().as_deref(), Some("Ann"));
    assert_eq!(proven_spawned(&shell(&[])), None);
    assert_eq!(proven_spawned(&user()), None);
    assert_eq!(
        spawned_session(&Env::empty().with("OVERLORD_SESSION", "  Ann ")).as_deref(),
        Some("Ann")
    );
    assert_eq!(
        spawned_session(&Env::empty().with("OVERLORD_SESSION", " ")),
        None
    );
}

#[test]
fn require_main_passes_the_proven_main_session_only() {
    let db = db();
    assert_eq!(
        require_main(&db, KEY, &GATE, &session("Lead")).unwrap(),
        "Lead"
    );
    assert_eq!(
        refusal(require_main(&db, KEY, &GATE, &session("Ann"))),
        "only Lead, this workspace's main session, writes pins (you are Ann): message the main session"
    );
    // A claim, or no name at all: nobody, so no `(you are …)`.
    for caller in [shell(&[("OVERLORD_SESSION", "Lead")]), shell(&[]), user()] {
        assert_eq!(
            refusal(require_main(&db, KEY, &GATE, &caller)),
            "only Lead, this workspace's main session, writes pins: message the main session"
        );
    }
    assert_eq!(
        refusal(require_main(&db, "/nope", &GATE, &session("Lead"))),
        "no workspace '/nope' in the db: run `overlord init` first"
    );
}

#[test]
fn require_session_needs_a_principal() {
    let db = db();
    assert_eq!(
        require_session(&db, KEY, &GATE, &session("Ann")).unwrap(),
        "Ann"
    );
    assert_eq!(
        refusal(require_session(&db, KEY, &GATE, &shell(&[]))),
        "no session identity here: message the main session"
    );
    assert!(
        refusal(require_session(
            &db,
            KEY,
            &GATE,
            &shell(&[("OVERLORD_SESSION", "Mallory")])
        ))
        .starts_with("Mallory is not proven here")
    );
}

#[test]
fn the_main_or_the_user_passes_the_user_and_the_main_and_refuses_a_session_or_a_claim() {
    let db = db();
    for caller in [shell(&[]), user()] {
        assert_eq!(
            require_main_or_user(&db, KEY, &GATE, &caller).unwrap(),
            None
        );
    }
    assert_eq!(
        require_main_or_user(&db, KEY, &GATE, &session("Lead"))
            .unwrap()
            .as_deref(),
        Some("Lead")
    );
    assert_eq!(
        refusal(require_main_or_user(&db, KEY, &GATE, &session("Ann"))),
        "only Lead, this workspace's main session, writes pins (you are Ann): message the main session"
    );
    // A shell claiming the main session is no the user and no proven main session.
    assert_eq!(
        refusal(require_main_or_user(
            &db,
            KEY,
            &GATE,
            &shell(&[("OVERLORD_SESSION", "Lead")])
        )),
        "only Lead, this workspace's main session, writes pins: message the main session"
    );
    // An unrecorded key: only the user, as `create` needs.
    assert_eq!(
        require_main_or_user_at(&db, "/new", &GATE, &user()).unwrap(),
        None
    );
    assert_eq!(
        refusal(require_main_or_user_at(
            &db,
            "/new",
            &GATE,
            &session("Lead")
        )),
        "no workspace /new is recorded, so only the user writes pins (you are Lead): message the main session"
    );
    assert_eq!(
        require_main_or_user_at(&db, KEY, &GATE, &session("Lead"))
            .unwrap()
            .as_deref(),
        Some("Lead")
    );
}

#[test]
fn user_alone() {
    let db = db();
    require_user(&db.lock().unwrap(), KEY, &GATE, &user()).unwrap();
    require_user(&db.lock().unwrap(), KEY, &GATE, &shell(&[])).unwrap();
    for caller in [session("Lead"), shell(&[("OVERLORD_SESSION", "Lead")])] {
        assert_eq!(
            refusal(require_user(&db.lock().unwrap(), KEY, &GATE, &caller)),
            "only the user writes pins, from the panel (you are Lead): message the main session"
        );
    }
}

#[test]
fn role_in_names_each_role() {
    let db = db();
    let db = db.lock().unwrap();
    assert_eq!(
        profile_in(&db, KEY, "Lead").unwrap(),
        Some((Profile::Lead, true))
    );
    assert_eq!(
        profile_in(&db, KEY, "Ann").unwrap(),
        Some((Profile::Worker, false))
    );
    assert_eq!(
        profile_in(&db, KEY, "Tia").unwrap(),
        Some((Profile::Orchestrator, false))
    );
    assert_eq!(profile_in(&db, KEY, "Nobody").unwrap(), None);
}

#[test]
fn sender_of_is_the_principal_s_session_and_workspace_only() {
    assert_eq!(
        sender_of(&session("Ann")).unwrap(),
        Sender {
            session: "Ann".to_owned(),
            project: KEY.to_owned(),
        }
    );
    for caller in [
        shell(&[("OVERLORD_SESSION", "Ann"), ("OVERLORD_KEY", KEY)]),
        shell(&[]),
        user(),
    ] {
        assert!(refusal(sender_of(&caller)).starts_with("no sender"));
    }
}

#[test]
fn a_principal_is_the_caller_whatever_the_environment_says() {
    let db = db();
    let ann = Caller::new(
        Env::empty()
            .with("OVERLORD_SESSION", "Mallory")
            .with("OVERLORD_KEY", KEY),
    )
    .with_principal(Some(Principal::Session {
        name: "Ann".to_owned(),
        workspace: KEY.to_owned(),
    }));
    assert_eq!(require_session(&db, KEY, &GATE, &ann).unwrap(), "Ann");
    assert_eq!(proven_spawned(&ann).as_deref(), Some("Ann"));
    let system = Caller::new(Env::empty().with("OVERLORD_SESSION", "Mallory"))
        .with_principal(Some(Principal::System));
    require_user(&db.lock().unwrap(), KEY, &GATE, &system).unwrap();
    assert_eq!(
        require_main_or_user(&db, KEY, &GATE, &system).unwrap(),
        None
    );
}

/// `overlord config set --id <id>` as `session`, in a world whose workspace has `Lead` for its main
/// session and `Ann` for a worker: exit code and stdout.
fn config_set_as(session: &str, id: &str) -> (i32, String) {
    let world = overlord_testkit::World::new();
    std::fs::create_dir_all(world.state_dir()).unwrap();
    {
        let db = Db::open(&overlord_db::path_in(&world.state_dir()), &world.env).unwrap();
        init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
        add_worker(
            &db,
            KEY,
            NewSession {
                name: "Ann",
                ..NewSession::default()
            },
            T0,
        )
        .unwrap();
    }
    let out = verb_support::Cli::new(&world)
        .args([
            "config",
            "set",
            "--project",
            KEY,
            "--id",
            id,
            "--value",
            "on",
        ])
        .env("OVERLORD_SESSION", session)
        .approved()
        .run();
    (out.code, out.stdout)
}

#[test]
fn a_main_only_setting_is_refused_to_a_worker_with_its_main_only_reason_and_the_main_session_sets_it()
 {
    assert!(overlord_core::main_only::main_only("panel.section.todos").is_some());
    let (code, out) = config_set_as("Ann", "panel.section.todos");
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains(
            "only Lead, this workspace's main session, runs `overlord config set` (you are Ann)"
        ),
        "{out}"
    );
    let (code, out) = config_set_as("Lead", "panel.section.todos");
    assert_eq!(code, 0, "{out}");
    let row: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(row["value"], "on", "{out}");
}
