//! `overlord status` and the panes helpers: the TS swarm status cases (the standing sessions listed after the
//! workers, each with its profile; the `scouts` section's "next scan" case is here, read from a cron row), with rows inserted
//! directly and the fake session host, whose children say which sessions are bound. The baseline captured no `status`
//! with a bound session (the golden fake host answers no `status`): the first case proves it here.

use std::sync::{Arc, Mutex};

use crate::cron::run::{RunPhase, RunView};
use crate::pins::{PinInput, Store};
use crate::reviewer::show::ReviewerView;
use crate::rpc::BoxFuture;
use crate::rpc::fake::{FakeHost, FakeRpc};
use crate::session_host::RpcHost;
use crate::store::sessions::{NewSession, add_worker};
use crate::store::tokens::issue_session_token;
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::supervisor::incidents::Incident;
use crate::swarm::Swarm;
use crate::swarm::models::CatalogModels;
use crate::swarm::panes::{
    brief_dir, closable_home, close_home, kebab, session_dir, workspace_dir,
};
use crate::swarm::restart::{Resume, resume_main};
use crate::swarm::status::{JobView, ReviewerPool, Sections, StatusSections};
use crate::swarm::tickets::TicketHooks;
use crate::tests::verb_support;
use crate::vigie::merge::ScoutItem;
use overlord_core::levels::Level;
use overlord_core::{Error, FixedClock};
use overlord_db::{Db, testdb};
use overlord_testkit::World;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

const KEY: &str = "/test/workspace";
const T0: f64 = 1_800_000_000.0;

/// A swarm over `testdb()`, the fake session host on the world's socket, and a clock fixed at `T0`. Fields drop in
/// order: the host before the world's dir that holds its socket.
struct Fixture {
    swarm: Swarm,
    rpc: Arc<Mutex<FakeRpc>>,
    _host: verb_support::Hosted,
    world: World,
}

impl Fixture {
    fn new(seed: impl FnOnce(&Db)) -> Fixture {
        let world = World::new();
        let db = testdb();
        init_workspace(
            &db,
            KEY,
            "Lead",
            T0,
            &WorkspaceFields {
                pane: Some("Lead"),
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        seed(&db);
        let rpc = Arc::new(Mutex::new(FakeRpc::new()));
        let host = verb_support::host(&world.state_dir(), Arc::new(FakeHost::of(Arc::clone(&rpc))));
        let db = Arc::new(Mutex::new(db));
        let swarm = Swarm {
            host: Arc::new(RpcHost::new(
                Arc::new(FakeHost::of(Arc::clone(&rpc))),
                Arc::clone(&db),
            )),
            notify: Arc::new(crate::notice::RecordingNotify::default()),
            random: Arc::new(|| 0.0),
            db,
            models: Arc::new(CatalogModels {
                env: world.env.clone(),
            }),
            clock: Arc::new(FixedClock::new(T0)),
            env: world.env.clone(),
            tickets: TicketHooks::baseline(),
            pause_cron: Arc::new(crate::cron::index::SetEnabled),
            hooks: Arc::new(crate::swarm::hooks::NoHooks),
            github: Arc::new(crate::github_app::daemon::DaemonGithub::none()),
        };
        Fixture {
            swarm,
            rpc,
            _host: host,
            world,
        }
    }
}

fn session(db: &Db, name: &str, pane: Option<&str>) {
    add_worker(
        db,
        KEY,
        NewSession {
            name,
            pane,
            home: pane,
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
}

#[tokio::test]
async fn a_session_is_bound_while_its_child_runs_and_a_gone_pane_is_not() {
    let f = Fixture::new(|db| {
        session(db, "Ann", Some("Ann"));
        session(db, "Bob", Some("Bob"));
        session(db, "Cid", None);
        db.conn()
            .execute(
                "INSERT INTO subjects (workspace, slug, title, session, created_ts) VALUES (?, 's1', '', 'Ann', ?)",
                rusqlite::params![KEY, T0],
            )
            .unwrap();
        Store::new(db, KEY)
            .add(
                T0,
                &PinInput {
                    title: "keep".into(),
                    text: String::new(),
                    links: Vec::new(),
                    cmd: None,
                    level: Level::Low,
                    until: None,
                    expires_in: None,
                    doc: None,
                },
            )
            .unwrap();
    });
    {
        let mut rpc = f.rpc.lock().unwrap();
        rpc.child("Ann").settled = Some(false);
        // A home whose child stopped: known to the host, bound to nothing.
        rpc.child("Bob").running = false;
        rpc.child("Lead");
    }

    let mut out = status(&f.swarm, KEY, &Sections).await.unwrap();
    // `merge.auto-merge` is on the board, `no` until the user sets it; no lanes were migrated, so no change line.
    assert_eq!(out["auto_merge"], json!("no"));
    assert_eq!(out["auto_merge_change"], Value::Null);
    // Nothing stored: the watchers run, every 30 s, on the built-in model.
    assert_eq!(
        out["watchers"],
        json!({ "model": "mimic/claude-sonnet-5-5:low", "enabled": true, "interval": 30 })
    );
    out.as_object_mut().unwrap().remove("auto_merge");
    out.as_object_mut().unwrap().remove("auto_merge_change");
    out.as_object_mut().unwrap().remove("watchers");
    let expected = json!({
        "workspace": KEY,
        "main": "Lead",
        "main_pane": "Lead",
        "main_bound": true,
        "sessions": [
            { "name": "Ann", "profile": "worker", "instance": null, "pane": "Ann", "home": "Ann", "tab": null, "idle": false, "joined": "2027-01-15T08:00:00Z",
              "bound": true, "agent": "overlord", "status": "working", "pane_gone": false },
            { "name": "Bob", "profile": "worker", "instance": null, "pane": "Bob", "home": "Bob", "tab": null, "idle": true, "joined": "2027-01-15T08:00:00Z",
              "bound": false, "agent": null, "status": null, "pane_gone": false },
            { "name": "Cid", "profile": "worker", "instance": null, "pane": null, "home": null, "tab": null, "idle": true, "joined": "2027-01-15T08:00:00Z",
              "bound": false, "agent": null, "status": null, "pane_gone": true },
        ],
        "scouts": null,
        "merge_slots": [],
        "merge_trains": [],
        "pins_done": [],
        "pins": [{ "cmd": null, "created": "2027-01-15T08:00:00Z", "done": null,
                   "evidence": null, "expires": "2027-01-16T08:00:00Z", "id": "B", "keep_kind": null,
                   "kind": "note", "level": "LOW", "links": [], "path": null, "resolved_by": null, "source": null, "text": "", "title": "keep", "until": null,
                   "updated": "2027-01-15T08:00:00Z" }],
    });
    assert_eq!(
        serde_json::to_string(&out).unwrap(),
        serde_json::to_string(&expected).unwrap()
    );
}

#[tokio::test]
async fn the_main_is_unbound_while_its_child_is_stopped_or_unknown() {
    let f = Fixture::new(|_| {});
    let main_bound =
        || async { status(&f.swarm, KEY, &Sections).await.unwrap()["main_bound"].clone() };
    assert_eq!(main_bound().await, json!(false));
    f.rpc.lock().unwrap().child("Lead").running = false;
    assert_eq!(main_bound().await, json!(false));
    f.rpc.lock().unwrap().child("Lead");
    assert_eq!(main_bound().await, json!(true));
}

#[tokio::test]
async fn the_standing_sessions_follow_the_workers_each_with_its_profile_and_the_scouts_section_is_null_while_vigie_is_off()
 {
    let f = Fixture::new(|db| {
        session(db, "Ann", None);
        db.conn()
            .execute(
                "INSERT INTO sessions (profile, workspace, name, pane, home, model, last_activity_ts, created_ts) VALUES ('orchestrator', ?, 'Tia', 'Tia', 'Tia', 'anthropic/claude-opus-5-5', ?, ?)",
                rusqlite::params![KEY, T0 - 60.0, T0],
            )
            .unwrap();
    });
    let out = status(&f.swarm, KEY, &Sections).await.unwrap();
    let names: Vec<&str> = out["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Ann", "Tia"]);
    assert_eq!(
        serde_json::to_string(&out["sessions"][1]).unwrap(),
        serde_json::to_string(&json!({
            "name": "Tia", "profile": "orchestrator", "instance": null, "pane": "Tia", "home": "Tia",
            "model": "anthropic/claude-opus-5-5", "last_activity": "2027-01-15T07:59:00Z",
            "bound": false, "agent": null, "status": null, "pane_gone": true,
        }))
        .unwrap()
    );
    // `scouts` are Vigie's: none to list while it is off.
    assert_eq!(out["scouts"], Value::Null);
}

#[tokio::test]
async fn the_watchers_say_the_model_switch_and_interval_the_workspace_stored() {
    let f = Fixture::new(|db| {
        let store = |id: &str, value: &str| {
            crate::store::stored::store_value(db, KEY, id, value, T0).unwrap();
        };
        store("watchers.model", "mimic/claude-haiku-5-5:minimal");
        store("watchers.enabled", "off");
        // Below the 10 s floor: a run never reads it lower, and neither does the status.
        store("watchers.interval", "5");
    });
    let out = status(&f.swarm, KEY, &Sections).await.unwrap();
    assert_eq!(
        out["watchers"],
        json!({ "model": "mimic/claude-haiku-5-5:minimal", "enabled": false, "interval": 10 })
    );
}

#[tokio::test]
async fn the_live_merge_slots_are_listed_and_a_settled_one_is_not() {
    let f = Fixture::new(|db| {
        crate::store::stored::store_value(db, KEY, "merge.auto-merge", "yes", T0).unwrap();
        // A slot is a ticket's work (`merge_slot` names it): each slug the loop below slots, unassigned.
        let ticket =
            "INSERT INTO subjects (workspace, slug, title, created_ts) VALUES (?1, ?2, '', ?3)";
        let slot = "INSERT INTO merge_slot (workspace, slot_no, repo, pr, base, slug, session, head_sha, state, ordered_ts, expires_ts, updated_ts)
                    VALUES (?1, ?2, 'o/r', ?3, 'main', ?4, 'Ann', ?5, ?6, ?7, ?8, ?7)";
        for (no, pr, slug, head, state, expires) in [
            (1, Some(1), "a", "abc", "called", Some(T0 + 600.0)),
            (2, Some(2), "b", "abc", "ready", None),
            (3, Some(3), "c", "abc", "merged", None),
            (4, None, "d", "", "ordered", None),
            (5, Some(5), "e", "abc", "cancelled", None),
        ] {
            db.conn()
                .execute(ticket, rusqlite::params![KEY, slug, T0])
                .unwrap();
            db.conn()
                .execute(
                    slot,
                    rusqlite::params![KEY, no, pr, slug, head, state, T0, expires],
                )
                .unwrap();
        }
    });
    let out = status(&f.swarm, KEY, &Sections).await.unwrap();
    let rows = out["merge_slots"].as_array().unwrap();
    let pick = |row: &Value| -> Value {
        let mut kept = Map::new();
        for field in [
            "slot",
            "repo",
            "pr",
            "base",
            "slug",
            "session",
            "state",
            "head",
            "review",
            "expires",
            "carries",
            "carried_by",
            "train",
            "train_state",
            "landed",
            "age_seconds",
        ] {
            kept.insert(field.to_owned(), row[field].clone());
        }
        Value::Object(kept)
    };
    assert_eq!(
        rows.iter().map(pick).collect::<Vec<_>>(),
        [
            json!({ "slot": 1, "repo": "o/r", "pr": 1, "base": "main", "slug": "a", "session": "Ann", "state": "called",
                    "head": "abc", "review": "waiting for a reviewer", "expires": "2027-01-15T08:10:00Z", "carries": [],
                    "carried_by": null, "train": null, "train_state": null, "landed": null, "age_seconds": 0.0 }),
            json!({ "slot": 2, "repo": "o/r", "pr": 2, "base": "main", "slug": "b", "session": "Ann", "state": "ready",
                    "head": "abc", "review": "waiting for a reviewer", "expires": null, "carries": [],
                    "carried_by": null, "train": null, "train_state": null, "landed": null, "age_seconds": 0.0 }),
            json!({ "slot": 4, "repo": "o/r", "pr": null, "base": "main", "slug": "d", "session": "Ann", "state": "ordered",
                    "head": "", "review": rows[2]["review"], "expires": null, "carries": [],
                    "carried_by": null, "train": null, "train_state": null, "landed": null, "age_seconds": 0.0 }),
        ]
    );
    // The plan's reading of each: the called one first, then the ready one, and the order itself is on the board.
    assert_eq!(
        rows.iter()
            .map(|r| r["position"].clone())
            .collect::<Vec<_>>(),
        [json!(1), json!(2), json!(3)]
    );
}

/// Two ready slots of `o/r` carried by a train `Ann` declared before its pull request exists; `retired`
/// retires `Ann`'s session.
fn declared_train(retired: bool) -> Fixture {
    Fixture::new(move |db| {
        session(db, "Ann", Some("Ann"));
        // A slot is a ticket's work (`merge_slot` names it): each slug the train below carries.
        let ticket =
            "INSERT INTO subjects (workspace, slug, title, created_ts) VALUES (?1, ?2, '', ?3)";
        let slot = "INSERT INTO merge_slot (workspace, slot_no, repo, pr, base, slug, session, head_sha, state, ordered_ts, updated_ts)
                    VALUES (?1, ?2, 'o/r', ?2, 'main', ?3, 'Bob', 'abc', 'ready', ?4, ?4)";
        for (no, slug) in [(1, "a"), (2, "b")] {
            db.conn()
                .execute(ticket, rusqlite::params![KEY, slug, T0])
                .unwrap();
            db.conn()
                .execute(slot, rusqlite::params![KEY, no, slug, T0])
                .unwrap();
        }
        crate::merge::train::declare_train(
            db,
            KEY,
            &crate::merge::train::NewTrain {
                repo: "o/r",
                base: "main",
                driver: "Ann",
                slots: &[1, 2],
                note: None,
            },
            T0,
        )
        .unwrap();
        if retired {
            db.conn()
                .execute("UPDATE sessions SET retired_ts=?1 WHERE name='Ann'", [T0])
                .unwrap();
        }
    })
}

#[tokio::test]
async fn a_declared_train_is_listed_assembling_with_its_carriages_and_flagged_stale_once_its_driver_is_gone()
 {
    let f = declared_train(false);
    let out = status(&f.swarm, KEY, &Sections).await.unwrap();
    let train = &out["merge_trains"][0];
    assert_eq!(
        (
            &train["state"],
            &train["pr"],
            &train["driver"],
            &train["carries"],
            &train["stale"]
        ),
        (
            &json!("assembling"),
            &Value::Null,
            &json!("Ann"),
            &json!([1, 2]),
            &json!(false)
        )
    );
    assert_eq!(train["waiting"], "the train's pull request from Ann");
    // The carried slots are rows of their own, saying which train they ride; their state stays `ready`.
    let carried: Vec<(&Value, &Value, &Value)> = out["merge_slots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (&t["state"], &t["train"], &t["train_state"]))
        .collect();
    assert_eq!(
        carried,
        [(&json!("ready"), &train["id"], &json!("assembling")); 2]
    );

    let stale = declared_train(true);
    let out = status(&stale.swarm, KEY, &Sections).await.unwrap();
    let train = &out["merge_trains"][0];
    assert_eq!(train["stale"], true);
    assert!(
        train["waiting"]
            .as_str()
            .unwrap()
            .contains("`merge_train_end` it (`id`"),
        "{train}"
    );
}

/// The parts layers 11, 13, 14 and 17 fill, as they will.
/// `status` as the wire carries it.
async fn status(swarm: &Swarm, key: &str, sections: &dyn StatusSections) -> Result<Value, Error> {
    let read = crate::swarm::status::status(swarm, key, sections).await?;
    Ok(serde_json::to_value(read).unwrap())
}

#[derive(Debug)]
struct Later;

impl StatusSections for Later {
    fn upgrade_behind<'a>(&'a self, s: &'a Swarm) -> BoxFuture<'a, Option<String>> {
        // The swarm reaches the environment the note reads.
        assert!(s.env.get("OVERLORD_STATE_DIR").is_some());
        Box::pin(async { Ok(Some("3 commits behind".to_owned())) })
    }

    fn scouts<'a>(&'a self, _: &'a Swarm) -> BoxFuture<'a, Option<Vec<ScoutItem>>> {
        Box::pin(async {
            Ok(Some(vec![ScoutItem {
                source: "slack".into(),
                next_scan: None,
                run: RunView {
                    at: None,
                    detail: None,
                    phase: RunPhase::Never,
                },
                scan_start_iso: None,
                scan_end_iso: None,
            }]))
        })
    }

    fn reviewers(&self, _: &Db, _: &str, _: f64) -> Result<Option<ReviewerPool>, Error> {
        Ok(Some(ReviewerPool {
            reviewers: vec![ReviewerView {
                session: "Rev".into(),
                idle_since: None,
                model: None,
                pane: Some("Rev".into()),
                reviewing: None,
                held_minutes: None,
                slot: "1".into(),
                state: "idle",
                home: Some("Rev".into()),
            }],
            waiting: 2,
        }))
    }

    fn jobs(&self, _: &Db, _: &str, _: f64) -> Result<BTreeMap<String, JobView>, Error> {
        Ok(BTreeMap::from([(
            "supervisor".to_owned(),
            JobView {
                cron: "supervisor".into(),
                last_end: None,
                run: RunView {
                    at: None,
                    detail: None,
                    phase: RunPhase::Never,
                },
                runs: None,
            },
        )]))
    }

    fn incidents(&self, _: &Db, _: &str) -> Result<Vec<Incident>, Error> {
        Ok(vec![Incident {
            session: "Ann".into(),
            cleared: None,
            error: "boom".into(),
            model: None,
            notified: None,
            retries: 1,
            profile: "worker".into(),
            since: None,
        }])
    }
}

#[tokio::test]
async fn later_layers_parts_land_in_ts_key_order() {
    let f = Fixture::new(|db| {
        db.conn()
            .execute("UPDATE workspaces SET name='garden'", [])
            .unwrap();
    });
    let out = status(&f.swarm, KEY, &Later).await.unwrap();
    let keys: Vec<&String> = out.as_object().unwrap().keys().collect();
    assert_eq!(
        keys,
        [
            "workspace",
            "upgrade_behind",
            "main",
            "main_pane",
            "main_bound",
            "sessions",
            "scouts",
            "review_waiting",
            "merge_slots",
            "merge_trains",
            "auto_merge",
            "auto_merge_change",
            "jobs",
            "watchers",
            "incidents",
            "pins",
            "pins_done"
        ]
    );
    assert_eq!(out["workspace"], "garden");
    assert_eq!(out["scouts"][0]["source"], "slack");
    assert_eq!(out["review_waiting"], 2);
    let profiles: Vec<&Value> = out["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| &s["profile"])
        .collect();
    assert_eq!(profiles, [&json!("reviewer")]);
    let reviewer: Vec<&String> = out["sessions"][0].as_object().unwrap().keys().collect();
    assert_eq!(
        reviewer,
        [
            "name",
            "profile",
            "instance",
            "pane",
            "home",
            "slot",
            "state",
            "reviewing",
            "held_minutes",
            "idle_since",
            "model",
            "last_activity",
            "bound",
            "agent",
            "status",
            "pane_gone"
        ]
    );
    assert_eq!(out["incidents"][0]["error"], "boom");
}

#[tokio::test]
async fn an_unknown_workspace_is_refused() {
    let f = Fixture::new(|_| {});
    let e = status(&f.swarm, "/nope", &Sections).await.unwrap_err();
    assert_eq!(
        e.message(),
        "no workspace '/nope' in the db: run `overlord init` first"
    );
}

#[test]
fn panes_paths_names_and_homes() {
    assert_eq!(kebab("SapphireSwan"), "sapphire-swan");
    assert_eq!(kebab("AgentAOX"), "agent-a-o-x");
    assert_eq!(kebab("ann"), "ann");
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        brief_dir("/perso/overlord", dir.path()),
        dir.path().join("briefs/perso-overlord")
    );
    assert_eq!(
        workspace_dir("//", dir.path()),
        dir.path().join("workspaces/root")
    );
    assert_eq!(
        workspace_dir("/a b/c--d/", dir.path()),
        dir.path().join("workspaces/a-b-c-d")
    );
    let made = session_dir("SapphireSwan", dir.path()).unwrap();
    assert!(made.is_dir() && made.ends_with("sessions/sapphire-swan"));
    std::fs::create_dir_all(dir.path().join("agents/old-owl")).unwrap();
    assert!(
        session_dir("OldOwl", dir.path())
            .unwrap()
            .ends_with("agents/old-owl")
    );
    assert!(closable_home(Some("Ann"), Some("Lead")));
    assert!(!closable_home(Some("Lead"), Some("Lead")));
    assert!(!closable_home(None, None));
    assert!(!closable_home(Some(""), None));
}

#[tokio::test]
async fn close_home_never_closes_the_mains_and_says_what_happened() {
    let f = Fixture::new(|_| {});
    {
        let mut rpc = f.rpc.lock().unwrap();
        rpc.child("Ann");
        rpc.child("Lead");
    }
    let host = f.swarm.host.as_ref();
    assert_eq!(
        close_home(host, None, Some("Lead")).await.unwrap(),
        "already gone"
    );
    assert_eq!(
        close_home(host, Some("Nobody"), Some("Lead"))
            .await
            .unwrap(),
        "already gone"
    );
    assert_eq!(
        close_home(host, Some("Lead"), Some("Lead")).await.unwrap(),
        "refused: main session home"
    );
    assert_eq!(
        close_home(host, Some("Ann"), Some("Lead")).await.unwrap(),
        "ok"
    );
    assert_eq!(f.rpc.lock().unwrap().calls, ["stop Ann"]);
}

/// The main session's restart on its own conversation stops its child for a relaunch, which keeps its temp directory
/// (never the stop of a close), and starts it again on the same session file.
#[tokio::test]
async fn a_main_restart_on_its_conversation_stops_for_a_relaunch_never_for_good() {
    let f = Fixture::new(|_| {});
    let file = f.world.root().join("lead-session.jsonl");
    std::fs::write(&file, "{}\n").unwrap();
    let file = file.to_string_lossy().into_owned();
    f.rpc.lock().unwrap().child("Lead").session = Some(file.clone());
    let out = resume_main(&f.swarm, KEY, Resume::Restart).await.unwrap();
    assert_eq!(out["session"], file);
    let rpc = f.rpc.lock().unwrap();
    let stops: Vec<&String> = rpc.calls.iter().filter(|c| c.starts_with("stop")).collect();
    assert_eq!(stops, ["stopForRelaunch Lead"]);
    assert_eq!(rpc.calls.last().map(String::as_str), Some("start Lead"));
    assert_eq!(rpc.specs.last().unwrap()["restore"], file);
}

/// The `jobs` section: a `supervisor-pass` row prints `{cron, last_end, run}` (with `incidents`, since the supervisor
/// runs), and no row prints no section.
#[tokio::test]
async fn the_jobs_section_prints_a_supervisor_row_with_its_last_end_and_run() {
    let f = Fixture::new(|_| {});
    let out = status(&f.swarm, KEY, &Sections).await.unwrap();
    assert!(out.get("jobs").is_none() && out.get("incidents").is_none());

    f.swarm
        .db()
        .conn()
        .execute(
            "INSERT INTO crons (workspace, name, schedule, action, args, enabled, created_ts, updated_ts) VALUES (?, 'supervisor-pass', '* * * * *', 'supervisor.pass', '{}', 1, ?, ?)",
            rusqlite::params![KEY, T0, T0],
        )
        .unwrap();
    crate::store::job_state::mark_end(
        &f.swarm.db(),
        KEY,
        overlord_core::jobs::JobName::Supervisor,
        T0 - 30.0,
    )
    .unwrap();
    let out = status(&f.swarm, KEY, &Sections).await.unwrap();
    assert_eq!(
        serde_json::to_string(&out["jobs"]).unwrap(),
        serde_json::to_string(&json!({
            "supervisor": {
                "cron": "supervisor-pass",
                "last_end": "2027-01-15T07:59:30Z",
                "run": { "at": "2027-01-15T07:59:30Z", "detail": null, "phase": "done" },
            }
        }))
        .unwrap()
    );
    assert_eq!(out["incidents"], json!([]));

    // Two periods without an end: stale.
    f.swarm
        .db()
        .conn()
        .execute("UPDATE job_state SET last_end_ts=?", [T0 - 3600.0])
        .unwrap();
    let out = status(&f.swarm, KEY, &Sections).await.unwrap();
    assert_eq!(out["jobs"]["supervisor"]["run"]["phase"], "stale");
}

/// The scouts are Vigie's (`GET /v1/scouts`), none of Overlord's own rows; while Vigie is off, silent or refusing the
/// section prints `null`, where an install with no scout prints `[]`.
#[tokio::test]
async fn status_scouts_are_vigie_s_and_null_while_it_is_off_or_does_not_answer() {
    use crate::config::daemon::DaemonFile;
    use crate::vigie::config;
    use overlord_testkit::fake_vigie::{Answer, FakeVigie};

    let f = Fixture::new(|_| {});
    let fake = FakeVigie::start(&f.world.env);
    let file = DaemonFile::of(&f.swarm.env);
    file.write(config::URL_SETTING, &fake.url()).unwrap();
    config::write_token(&f.swarm.env, "vigie-service-token-6").unwrap();
    let theirs = json!([{
        "source": "gmail-work",
        "next_scan": "2027-01-15T09:00:00Z",
        "run": { "at": null, "detail": null, "phase": "never" },
        "scan_start_ts": null,
        "scan_end_ts": null,
    }]);
    fake.route("GET", "/v1/scouts", Answer::json(200, &theirs));

    let out = status(&f.swarm, KEY, &Sections).await.unwrap();
    assert_eq!(out["scouts"], Value::Null, "off: Vigie is not asked");
    assert_eq!(fake.requests().len(), 0);

    file.write(config::ENABLED_SETTING, "on").unwrap();
    let out = status(&f.swarm, KEY, &Sections).await.unwrap();
    assert_eq!(out["scouts"], theirs);

    fake.route(
        "GET",
        "/v1/scouts",
        Answer::json(503, &json!({"error": "no"})),
    );
    let out = status(&f.swarm, KEY, &Sections).await.unwrap();
    assert_eq!(out["scouts"], Value::Null);
    let keys: Vec<&String> = out.as_object().unwrap().keys().collect();
    assert!(
        keys.iter().any(|k| *k == "scouts"),
        "the key stays, in its place"
    );

    let gone = FakeVigie::start(&f.world.env);
    file.write(config::URL_SETTING, &gone.url()).unwrap();
    drop(gone);
    let out = status(&f.swarm, KEY, &Sections).await.unwrap();
    assert_eq!(out["scouts"], Value::Null, "Vigie unreachable");
}

/// A home the host holds whose `sessions` row is gone while a session token was issued for it: `status` names it in
/// `unrecorded`, with the reason and the host's view, so the ghost is visible without reading the db.
#[tokio::test]
async fn a_home_with_no_sessions_row_is_listed_as_unrecorded() {
    let f = Fixture::new(|db| {
        session(db, "Ann", Some("Ann"));
        // A worker that was renamed in place (or retired) while its child kept running: its row is gone, its token is
        // not.
        session(db, "Ghost", Some("Ghost"));
        db.conn()
            .execute(
                "DELETE FROM sessions WHERE workspace=? AND name='Ghost'",
                rusqlite::params![KEY],
            )
            .unwrap();
        issue_session_token(db, KEY, "Ghost", T0).unwrap();
        // A home the host holds that never had a row: a form the user opened and never started. No token: not a ghost.
        issue_session_token(db, KEY, "Ann", T0).unwrap();
    });
    {
        let mut rpc = f.rpc.lock().unwrap();
        rpc.child("Ghost");
        rpc.child("NeverStarted");
        rpc.child("Lead");
    }
    let out = status(&f.swarm, KEY, &Sections).await.unwrap();
    let unrecorded = out["unrecorded"].as_array().expect("unrecorded");
    assert_eq!(
        unrecorded
            .iter()
            .map(|u| (u["name"].as_str().unwrap(), u["reason"].as_str().unwrap()))
            .collect::<Vec<_>>(),
        [("Ghost", "absent")]
    );
    assert_eq!(unrecorded[0]["bound"], json!(true));
    assert_eq!(unrecorded[0]["pane_gone"], json!(false));
    // Every live row is still in the session map, and the ghost is not.
    let names: Vec<&str> = out["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Ann"]);
    // Nothing unrecorded: the key is left out, so a client that never saw it sees no change.
    let clean = Fixture::new(|db| session(db, "Ann", Some("Ann")));
    clean.rpc.lock().unwrap().child("Ann");
    let out = status(&clean.swarm, KEY, &Sections).await.unwrap();
    assert!(out.get("unrecorded").is_none(), "{out}");
}
