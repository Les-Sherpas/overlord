//! `test/supervisor/**` under the light ticket model: overlordd's per-minute `supervisor.pass` (provider incidents
//! from a session tail, one notice to the main session per incident, a recovery recorded but never told; the due pushes
//! it tells itself), `supervisor tickets` (the facts as ages and what push is due after its throttles),
//! `seedSupervisor`, and `supervisor show`.
//!
//! Not ported with their facts (see `supervisor::tickets`): the ETA, done and ship pushes, the blocked set, the
//! progress note (`note.test.ts`) and the peer asks (`peers.test.ts`).
#![allow(clippy::assert_is_empty)]

use crate::tests::notice_support::{Told, body, head};
use crate::tests::verb_support;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::jobs::JobDeps;
use crate::processes::tree::NoTrees;
use crate::profile::Profile;
use crate::rpc::fake::{FakeHost, FakeRpc};
use crate::store::blockers;
use crate::store::sessions::{NewSession, add_worker, record_standing};
use crate::store::tickets::{NewTicket, add};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::supervisor::handlers::{seed_supervisor, supervisor_handlers};
use crate::supervisor::incidents::{
    INCIDENT_MIN_RETRIES, INCIDENT_MIN_SECONDS, Incident, incidents,
};
use crate::supervisor::pass::{
    INCIDENT_WINDOW, PassDeps, PassOutcome, StagnationSeams, pass_workspace, sessions_of,
};
use crate::supervisor::push::{PushDeps, send_due};
use crate::supervisor::show::show;
use crate::supervisor::stalls::{DEAD_CONFIRM_SECONDS, DeadSeen, FakeRelaunch, StallSeams};
use crate::supervisor::tickets::{LiveState, Observed, Ticket, tickets};
use overlord_core::exec::{FakeExec, Ran};
use overlord_core::state::{iso, iso_millis, parse_ts};
use overlord_db::{Db, testdb};
use overlord_testkit::World;
use serde_json::{Value, json};

const KEY: &str = "/test/supervisor-pass";
const STUCK: f64 = 15.0 * 60.0;
/// `DarkPine`'s own error line, as its session records it.
const DARKPINE: &str = "claude/cc-opus-5-5: quality validation — streaming openai terminated with empty completion (HTTP 502); claude/cc-sonnet-5-5: quality validation — streaming openai terminated with empty completion (HTTP 502)";

fn t0() -> f64 {
    parse_ts("2026-11-21T11:00:00Z").unwrap()
}

// ── session entries ─────────────────────────────────────────────────────────────────────────────────────────────────

fn stamp(ts: f64) -> String {
    iso_millis(ts).unwrap()
}

fn turn(ts: f64) -> Value {
    json!({
        "type": "message",
        "timestamp": stamp(ts),
        "message": { "role": "assistant", "content": [{ "type": "text", "text": "ok" }], "stopReason": "stop" },
    })
}

fn error_entry(ts: f64, message: &str) -> Value {
    json!({
        "type": "message",
        "timestamp": stamp(ts),
        "message": {
            "role": "assistant",
            "model": "perso/main",
            "content": [],
            "stopReason": "error",
            "errorStatus": 502,
            "errorMessage": message,
        },
    })
}

/// A run of failures past the incident threshold: `INCIDENT_MIN_RETRIES` of `message`, ten seconds apart, from `from`.
fn failing(from: f64, message: &str) -> Vec<Value> {
    (0..INCIDENT_MIN_RETRIES)
        .map(|i| error_entry(from + 10.0 * f64::from(u8::try_from(i).unwrap()), message))
        .collect()
}

fn write_session(path: &Path, entries: &[Value]) {
    let lines: Vec<String> = entries.iter().map(Value::to_string).collect();
    std::fs::write(path, format!("{}\n", lines.join("\n"))).unwrap();
}

// ── the fixture ─────────────────────────────────────────────────────────────────────────────────────────────────────

fn ticket(db: &Db, slug: &str, session: &str, at: f64) {
    add(
        db,
        KEY,
        &NewTicket {
            slug,
            title: &slug.to_uppercase(),
            body: "",
            session: Some(session),
            repo: None,
            worktree: None,
            branch: None,
            opened_by: None,
            project: None,
            follows: None,
        },
        at,
    )
    .unwrap();
}

struct Fixture {
    db: Mutex<Db>,
    told: Told,
    /// Holds `session`'s dir.
    _dir: tempfile::TempDir,
    session: PathBuf,
    rpc: FakeHost,
    relaunch: FakeRelaunch,
    dead: DeadSeen,
}

impl Fixture {
    /// Workspace `KEY` (main session `Lead`), session `SessionA` on session `a.jsonl` holding ticket `a` since T0. No session host
    /// answers.
    fn new() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let db = testdb();
        init_workspace(
            &db,
            KEY,
            "Lead",
            t0(),
            &WorkspaceFields {
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        let session = dir.path().join("a.jsonl");
        db.conn()
            .execute(
                "INSERT INTO sessions (profile, workspace, name, created_ts, session_file) VALUES ('worker', ?, 'AgentA', ?, ?)",
                rusqlite::params![KEY, t0(), session.to_str().unwrap()],
            )
            .unwrap();
        ticket(&db, "a", "AgentA", t0());
        let rpc = FakeHost::down();
        Fixture {
            db: Mutex::new(db),
            told: Told::default(),
            _dir: dir,
            session,
            rpc,
            relaunch: FakeRelaunch::default(),
            dead: DeadSeen::default(),
        }
    }

    /// The session host runs `SessionA` in pane `SessionA`, settled (idle), on its session file.
    fn idle_host(self) -> Fixture {
        let rpc = Arc::new(Mutex::new(FakeRpc::new()));
        rpc.lock().unwrap().child("AgentA").session =
            Some(self.session.to_str().unwrap().to_owned());
        let fx = Fixture {
            rpc: FakeHost::of(rpc),
            ..self
        };
        fx.run("UPDATE sessions SET pane='AgentA' WHERE workspace=? AND name='AgentA'");
        fx
    }

    fn run(&self, sql: &str) {
        self.db.lock().unwrap().conn().execute(sql, [KEY]).unwrap();
    }

    async fn pass(&self, now: f64) -> PassOutcome {
        pass_workspace(&PassDeps {
            db: &self.db,
            key: KEY,
            now,
            notify: &self.told,
            window: INCIDENT_WINDOW,
            rpc: &self.rpc,
            stagnation: StagnationSeams {
                processes: None,
                trees: &NoTrees,
                exec: &FakeExec::new().otherwise(Ran::code(1)),
            },
            stalls: StallSeams {
                relaunch: &self.relaunch,
                dead: &self.dead,
            },
        })
        .await
        .unwrap()
    }

    /// The session's open incident, or none.
    fn live(&self, session: &str) -> Option<Incident> {
        incidents(&self.db.lock().unwrap(), KEY)
            .unwrap()
            .into_iter()
            .find(|i| i.session == session && i.cleared.is_none())
    }

    fn changes(out: &PassOutcome) -> Vec<&str> {
        out.incidents.iter().map(|c| c.change.as_str()).collect()
    }

    /// The `[tag] subject` line of each provider notice told.
    fn alerts(&self) -> Vec<String> {
        self.told
            .sent()
            .iter()
            .map(head)
            .filter(|h| h.contains("provider"))
            .map(str::to_owned)
            .collect()
    }
}

// ── provider incidents ──────────────────────────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn alerts_the_main_once_per_incident_with_the_error_verbatim() {
    let fx = Fixture::new();
    let t0 = t0();
    write_session(
        &fx.session,
        &[
            turn(t0),
            error_entry(t0 + 30.0, DARKPINE),
            error_entry(t0 + 45.0, DARKPINE),
            error_entry(t0 + 60.0, DARKPINE),
        ],
    );
    let first = fx.pass(t0 + 90.0).await;
    assert_eq!(Fixture::changes(&first), ["new"]);
    let sent = fx.told.sent();
    assert_eq!(sent.len(), 1);
    let only = &sent[0];
    assert_eq!(only.0, "Lead");
    assert_eq!(
        head(only),
        "[supervisor] provider incident: AgentA (perso/main)"
    );
    assert_eq!(only.1.lines().nth(1), Some("from overlord"));
    let body = body(only);
    assert!(body.contains(DARKPINE), "{body}");
    assert!(body.contains("failed retries in a row: 3"), "{body}");
    assert_eq!(fx.live("AgentA").unwrap().retries, 3);

    let again = fx.pass(t0 + 150.0).await;
    assert!(again.incidents.is_empty());
    assert_eq!(fx.alerts().len(), 1);
}

/// The open cards of ticket `a`, as `(kind, name)`.
fn cards_of_a(fx: &Fixture) -> Vec<(String, String)> {
    blockers::open_of(&fx.db.lock().unwrap(), KEY, "a")
        .unwrap()
        .into_iter()
        .map(|c| (c.kind.as_str().to_owned(), c.name))
        .collect()
}

#[tokio::test]
async fn an_incident_opens_a_broken_infra_card_on_the_sessions_ticket_and_its_recovery_clears_it() {
    let fx = Fixture::new();
    let t0 = t0();
    let run = failing(t0 + 30.0, "429 rate limit exceeded");
    write_session(&fx.session, &[vec![turn(t0)], run.clone()].concat());
    fx.pass(t0 + 60.0).await;
    assert_eq!(
        cards_of_a(&fx),
        [("broken-infra".to_owned(), "provider-incident".to_owned())]
    );
    // Seen again: still one card.
    fx.pass(t0 + 120.0).await;
    assert_eq!(cards_of_a(&fx).len(), 1);
    write_session(&fx.session, &[run, vec![turn(t0 + 150.0)]].concat());
    fx.pass(t0 + 180.0).await;
    assert!(cards_of_a(&fx).is_empty());
}

#[tokio::test]
async fn provider_refusal_recovers_only_on_a_successful_later_turn() {
    let fx = Fixture::new().idle_host();
    let t0 = t0();
    let error = error_entry(t0 + 30.0, "provider returned error");
    write_session(&fx.session, &[turn(t0), error.clone()]);
    fx.pass(t0 + 60.0).await;
    let open = || {
        blockers::open_of(&fx.db.lock().unwrap(), KEY, "a")
            .unwrap()
            .into_iter()
            .find(|card| card.name == "provider-refusal")
    };
    let id = open().expect("a broken-agent card").id;

    let model_change = json!({
        "type": "model_change", "timestamp": stamp(t0 + 70.0), "modelId": "synthetic/recovery"
    });
    let wake = json!({"type": "custom_message", "timestamp": stamp(t0 + 71.0)});
    let aborted = json!({
        "type": "message", "timestamp": stamp(t0 + 72.0),
        "message": {"role": "assistant", "stopReason": "aborted"},
    });
    let mut entries = vec![error, model_change, wake, aborted];
    write_session(&fx.session, &entries);
    fx.pass(t0 + 80.0).await;
    assert_eq!(open().expect("no successful turn yet").id, id);

    // This turn succeeds after the refusal but before the pass that initially opened its card.
    entries.insert(1, turn(t0 + 50.0));
    write_session(&fx.session, &entries);
    fx.pass(t0 + 110.0).await;
    assert!(
        open().is_none(),
        "a proven successful turn must clear the refusal"
    );

    entries.push(error_entry(t0 + 111.0, "provider returned error"));
    write_session(&fx.session, &entries);
    fx.pass(t0 + 140.0).await;
    assert_ne!(open().expect("there was a distinct later failure").id, id);
}

#[tokio::test]
async fn a_declared_wait_ends_the_refusal_but_not_the_wait_and_does_not_reraise_the_refusal() {
    let fx = Fixture::new();
    let t0 = t0();
    write_session(
        &fx.session,
        &[error_entry(t0 + 1.0, "provider returned error")],
    );
    fx.pass(t0 + 2.0).await;
    assert_eq!(
        cards_of_a(&fx),
        [("broken-agent".to_owned(), "provider-refusal".to_owned())]
    );
    exec(
        &fx,
        "INSERT INTO blockers (workspace, slug, kind, name, prose, owner, raised_by, raised_ts)
         VALUES (?, 'a', 'parked', 'parked', 'waits on Lead', 'Lead', 'AgentA', 0)",
        &[&KEY],
    );
    fx.pass(t0 + 3.0).await;
    assert_eq!(
        cards_of_a(&fx),
        [("parked".to_owned(), "parked".to_owned())]
    );

    fx.run("UPDATE blockers SET cleared_ts=1 WHERE workspace=? AND kind='parked'");
    fx.pass(t0 + 4.0).await;
    assert!(cards_of_a(&fx).is_empty());
}

#[tokio::test]
async fn reassignment_does_not_prevent_a_declared_wait_from_ending_the_old_refusal() {
    let fx = Fixture::new();
    let t0 = t0();
    write_session(
        &fx.session,
        &[error_entry(t0 + 1.0, "provider returned error")],
    );
    fx.pass(t0 + 2.0).await;
    assert_eq!(
        cards_of_a(&fx),
        [("broken-agent".to_owned(), "provider-refusal".to_owned())]
    );
    {
        let db = fx.db.lock().unwrap();
        add_worker(
            &db,
            KEY,
            NewSession {
                name: "AgentB",
                ..NewSession::default()
            },
            t0,
        )
        .unwrap();
        crate::store::tickets::assign(&db, KEY, "a", "AgentB", t0 + 3.0).unwrap();
        let card = crate::idleness::json::blockers_json(&db, KEY, t0 + 3.0)
            .unwrap()
            .into_iter()
            .find(|card| card.name == "provider-refusal")
            .unwrap();
        assert_eq!(card.clears.kind, "declared");
        assert_eq!(card.clears.reference.as_deref(), Some("AgentB"));
    }
    exec(
        &fx,
        "INSERT INTO blockers (workspace, slug, kind, name, prose, owner, raised_by, raised_ts)
         VALUES (?, 'a', 'parked', 'parked', 'waits on Lead', 'Lead', 'AgentB', 0)",
        &[&KEY],
    );
    fx.pass(t0 + 4.0).await;
    assert_eq!(
        cards_of_a(&fx),
        [("parked".to_owned(), "parked".to_owned())]
    );
}

#[tokio::test]
async fn a_legacy_refusal_needs_a_turn_from_the_original_session() {
    let fx = Fixture::new();
    let t0 = t0();
    let other = fx.session.with_file_name("b.jsonl");
    write_session(&fx.session, &[turn(t0 + 5.0)]);
    write_session(&other, &[turn(t0 + 4.0)]);
    {
        let db = fx.db.lock().unwrap();
        add_worker(
            &db,
            KEY,
            NewSession {
                name: "AgentB",
                ..NewSession::default()
            },
            t0,
        )
        .unwrap();
        crate::store::sessions::set_session_file(&db, KEY, "AgentB", other.to_str()).unwrap();
        crate::store::tickets::assign(&db, KEY, "a", "AgentB", t0 + 3.0).unwrap();
    }
    exec(
        &fx,
        "INSERT INTO blockers (workspace, slug, kind, name, prose, detail, raised_by, raised_ts)
         VALUES (?, 'a', 'broken-agent', 'provider-refusal', ?, ?, 'overlord', ?),
                (?, 'a', 'broken-agent', 'provider-refusal', ?, ?, 'overlord', ?)",
        &[
            &KEY,
            &"AgentA ended its turn on a provider refusal (perso/main): provider ended its turn on a provider refusal (example)",
            &"provider ended its turn on a provider refusal (example)",
            &(t0 + 2.0),
            &KEY,
            &"AgentA ended its turn on a provider refusal (old) ended its turn on a provider refusal (perso/main): provider returned error",
            &"provider returned error",
            &(t0 + 2.0),
        ],
    );
    fx.pass(t0 + 5.0).await;
    assert_eq!(cards_of_a(&fx).len(), 2);
    {
        let db = fx.db.lock().unwrap();
        let card = crate::idleness::json::blockers_json(&db, KEY, t0 + 5.0)
            .unwrap()
            .into_iter()
            .find(|card| card.name == "provider-refusal")
            .unwrap();
        assert_eq!(card.clears.kind, "declared");
        crate::store::tickets::assign(&db, KEY, "a", "AgentA", t0 + 6.0).unwrap();
    }
    fx.pass(t0 + 7.0).await;
    let db = fx.db.lock().unwrap();
    let remaining = crate::idleness::json::blockers_json(&db, KEY, t0 + 7.0).unwrap();
    assert_eq!(remaining.len(), 1);
    let ambiguous = remaining.first().unwrap();
    assert!(ambiguous.prose.contains("(old)"));
    assert_eq!(ambiguous.clears.kind, "declared");
}

#[tokio::test]
async fn a_manually_cleared_legacy_refusal_is_not_raised_again_after_upgrade() {
    let fx = Fixture::new();
    let t0 = t0();
    let error = error_entry(t0 + 1.0, "provider returned error");
    write_session(&fx.session, std::slice::from_ref(&error));
    exec(
        &fx,
        "INSERT INTO blockers (workspace, slug, kind, name, prose, detail, raised_by, raised_ts, cleared_ts)
         VALUES (?, 'a', 'broken-agent', 'provider-refusal', ?, 'provider returned error', 'overlord', ?, ?)",
        &[&KEY, &"AgentA ended its turn on a provider refusal (perso/main): provider returned error", &(t0 + 2.0), &(t0 + 3.0)],
    );
    fx.pass(t0 + 4.0).await;
    assert!(cards_of_a(&fx).is_empty());
    let later = error_entry(t0 + 5.0, "provider returned error");
    write_session(&fx.session, &[error, turn(t0 + 4.0), later]);
    fx.pass(t0 + 6.0).await;
    assert_eq!(
        cards_of_a(&fx),
        [("broken-agent".to_owned(), "provider-refusal".to_owned())]
    );
}

#[tokio::test]
async fn records_a_recovery_once_and_never_tells_it() {
    let fx = Fixture::new();
    let t0 = t0();
    let run = failing(t0 + 30.0, DARKPINE);
    write_session(&fx.session, &run);
    fx.pass(t0 + 60.0).await;
    write_session(&fx.session, &[run, vec![turn(t0 + 120.0)]].concat());
    let recovered = fx.pass(t0 + 150.0).await;
    assert_eq!(Fixture::changes(&recovered), ["recovered"]);
    assert_eq!(fx.alerts().len(), 1);
    assert!(fx.live("AgentA").is_none());
    assert!(
        incidents(&fx.db.lock().unwrap(), KEY).unwrap()[0]
            .cleared
            .is_some()
    );
    let again = fx.pass(t0 + 200.0).await;
    assert!(again.incidents.is_empty());
    assert_eq!(fx.alerts().len(), 1);
}

#[tokio::test]
async fn does_not_alert_on_an_error_older_than_the_window() {
    let fx = Fixture::new();
    let t0 = t0();
    write_session(&fx.session, &[error_entry(t0 - 1800.0, DARKPINE)]);
    let out = fx.pass(t0).await;
    assert!(out.incidents.is_empty());
    assert!(fx.alerts().is_empty());
}

#[tokio::test]
async fn alerts_again_when_the_error_changes() {
    let fx = Fixture::new();
    let t0 = t0();
    write_session(&fx.session, &failing(t0 + 30.0, "429 rate limit exceeded"));
    fx.pass(t0 + 60.0).await;
    write_session(&fx.session, &failing(t0 + 90.0, DARKPINE));
    let out = fx.pass(t0 + 120.0).await;
    assert_eq!(Fixture::changes(&out), ["changed"]);
    assert_eq!(fx.alerts().len(), 2);
}

#[tokio::test]
async fn names_the_stuck_session_s_own_pane() {
    let fx = Fixture::new();
    fx.run("UPDATE sessions SET pane='w3:p2' WHERE workspace=? AND name='AgentA'");
    write_session(&fx.session, &failing(t0() + 30.0, DARKPINE));
    fx.pass(t0() + 60.0).await;
    let sent = fx.told.sent();
    let body = body(&sent[0]);
    assert!(body.contains("**AgentA** (session, w3:p2)"), "{body}");
    assert!(body.ends_with(
        "The supervisor does not act on this: you decide (restart the session, switch its model with your tool `session_set_model`, or leave it)."
    ));
}

#[tokio::test]
async fn tells_each_incident_and_none_of_their_recoveries() {
    let fx = Fixture::new();
    let t0 = t0();
    let first = failing(t0 + 30.0, DARKPINE);
    write_session(&fx.session, &first);
    fx.pass(t0 + 60.0).await;
    write_session(&fx.session, &[first, vec![turn(t0 + 90.0)]].concat());
    fx.pass(t0 + 120.0).await;
    let second = failing(t0 + 300.0, "429 rate limit exceeded");
    write_session(
        &fx.session,
        &[vec![turn(t0 + 90.0)], second.clone()].concat(),
    );
    fx.pass(t0 + 330.0).await;
    write_session(&fx.session, &[second, vec![turn(t0 + 360.0)]].concat());
    fx.pass(t0 + 390.0).await;
    assert_eq!(
        fx.alerts(),
        [
            "[supervisor] provider incident: AgentA (perso/main)",
            "[supervisor] provider incident: AgentA (perso/main)",
        ]
    );
}

#[tokio::test]
async fn finds_the_error_under_a_keepalive_written_after_it() {
    let fx = Fixture::new();
    let t0 = t0();
    let keepalive = json!({ "type": "custom", "timestamp": stamp(t0 + 55.0) });
    write_session(
        &fx.session,
        &[
            vec![turn(t0)],
            failing(t0 + 30.0, DARKPINE),
            vec![keepalive],
        ]
        .concat(),
    );
    let out = fx.pass(t0 + 60.0).await;
    assert_eq!(Fixture::changes(&out), ["new"]);
    assert_eq!(fx.live("AgentA").unwrap().retries, INCIDENT_MIN_RETRIES);
}

#[tokio::test]
async fn one_transient_error_is_no_incident_no_card_and_no_notice() {
    let fx = Fixture::new();
    let t0 = t0();
    write_session(
        &fx.session,
        &[
            turn(t0),
            error_entry(t0 + 30.0, "stream closed before completion"),
        ],
    );
    let out = fx.pass(t0 + 90.0).await;
    assert!(out.incidents.is_empty());
    assert!(fx.live("AgentA").is_none());
    assert!(
        !cards_of_a(&fx)
            .iter()
            .any(|(_, n)| n == "provider-incident")
    );
    assert!(fx.alerts().is_empty());
}

#[tokio::test]
async fn two_failures_spanning_the_minimum_failing_time_are_an_incident() {
    let fx = Fixture::new();
    let t0 = t0();
    write_session(
        &fx.session,
        &[
            error_entry(t0, DARKPINE),
            error_entry(t0 + INCIDENT_MIN_SECONDS, DARKPINE),
        ],
    );
    let out = fx.pass(t0 + INCIDENT_MIN_SECONDS + 30.0).await;
    assert_eq!(Fixture::changes(&out), ["new"]);
    assert_eq!(fx.live("AgentA").unwrap().retries, 2);
}

#[tokio::test]
async fn a_live_incident_under_the_threshold_recovers_on_the_next_pass_and_its_card_clears() {
    let fx = Fixture::new();
    let t0 = t0();
    write_session(&fx.session, &[error_entry(t0 + 30.0, DARKPINE)]);
    exec(
        &fx,
        "INSERT INTO supervisor_incidents (workspace, session, profile, model, error, retries, since_ts, notified_ts)
         VALUES (?, 'AgentA', 'worker', 'perso/main', ?, 1, ?, ?)",
        &[&KEY, &DARKPINE, &(t0 + 30.0), &(t0 + 40.0)],
    );
    exec(
        &fx,
        "INSERT INTO blockers (workspace, slug, kind, name, prose, owner, raised_by, raised_ts)
         VALUES (?, 'a', 'broken-infra', 'provider-incident', 'AgentA is stuck', NULL, 'overlord', 0)",
        &[&KEY],
    );
    assert!(
        cards_of_a(&fx)
            .iter()
            .any(|(_, n)| n == "provider-incident")
    );
    let out = fx.pass(t0 + 60.0).await;
    assert_eq!(Fixture::changes(&out), ["recovered"]);
    assert!(fx.live("AgentA").is_none());
    assert!(
        !cards_of_a(&fx)
            .iter()
            .any(|(_, n)| n == "provider-incident")
    );
}

#[tokio::test]
async fn records_nothing_when_the_notice_is_refused_so_the_next_pass_tells_it_again() {
    let fx = Fixture::new();
    let t0 = t0();
    write_session(&fx.session, &failing(t0 + 30.0, DARKPINE));
    fx.told.refuse(Some("rpc Lead is not running"));
    let down = fx.pass(t0 + 60.0).await;
    assert!(down.incidents.is_empty());
    assert!(fx.live("AgentA").is_none());
    fx.told.refuse(None);
    let up = fx.pass(t0 + 120.0).await;
    assert_eq!(Fixture::changes(&up), ["new"]);
    assert_eq!(*fx.told.tries.lock().unwrap(), 2);
    assert_eq!(fx.alerts().len(), 1);
    assert_eq!(fx.live("AgentA").unwrap().notified, iso(Some(t0 + 120.0)));
}

// ── the pass record ─────────────────────────────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn tells_no_session_when_a_session_moves_and_records_the_pass_as_job_state() {
    let fx = Fixture::new();
    write_session(&fx.session, &[turn(t0() + 60.0)]);
    let out = fx.pass(t0() + 90.0).await;
    assert!(out.pushed.is_empty());
    assert_eq!(out.summary, "nothing to report");
    assert_eq!(out.pass, iso(Some(t0() + 90.0)));
    assert!(fx.told.sent().is_empty());
    let end: f64 = fx
        .db
        .lock()
        .unwrap()
        .conn()
        .query_row(
            "SELECT last_end_ts FROM job_state WHERE workspace=? AND job='supervisor'",
            [KEY],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(end, t0() + 90.0);
}

// ── the pushes, within the pass ─────────────────────────────────────────────────────────────────────────────────────

/// A READY the main session may call, with no progress: due `stuck` a window after `t0`.
fn stuck_ready(fx: &Fixture) {
    auto_merge(fx, "yes");
    exec(
        fx,
        "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts) VALUES (?, 'a', 'o/r', 9, 'open', 'branch', 0)",
        &[&KEY],
    );
    request(fx, "abc1234", t0(), "");
}

#[tokio::test]
async fn leaves_a_push_that_failed_to_send_due_and_sends_it_on_the_next_pass() {
    let fx = Fixture::new();
    stuck_ready(&fx);
    let now = t0() + STUCK;
    fx.told.refuse(Some("rpc Lead is not running"));
    assert!(fx.pass(now).await.pushed.is_empty());
    fx.told.refuse(None);
    assert_eq!(fx.pass(now + 60.0).await.pushed.len(), 1);
}

#[tokio::test]
async fn tells_only_once_per_change() {
    let fx = Fixture::new();
    write_session(&fx.session, &failing(t0() + 30.0, DARKPINE));
    fx.pass(t0() + 60.0).await;
    fx.pass(t0() + 120.0).await;
    assert_eq!(*fx.told.tries.lock().unwrap(), 1);
}

// ── supervisor tickets: the facts and what is due ───────────────────────────────────────────────────────────────────

/// `tickets` with `SessionA`'s live state as given.
fn ticket_a(fx: &Fixture, now: f64, live: Option<LiveState>) -> Ticket {
    let mut observed = Observed::default();
    if let Some(live) = live {
        observed.states.insert("AgentA".to_owned(), live);
    }
    tickets(&fx.db.lock().unwrap(), KEY, now, &observed)
        .unwrap()
        .tickets
        .into_iter()
        .find(|t| t.slug == "a")
        .unwrap()
}

fn kinds(t: &Ticket) -> Vec<&'static str> {
    t.due.iter().map(|d| d.kind.as_str()).collect()
}

fn exec(fx: &Fixture, sql: &str, params: &[&dyn rusqlite::ToSql]) {
    fx.db.lock().unwrap().conn().execute(sql, params).unwrap();
}

/// `AgentA`'s newest turn, the activity its idle clock starts from.
fn set_turn(fx: &Fixture, ts: f64) {
    write_session(&fx.session, &[turn(ts)]);
}

fn pushed(fx: &Fixture, kind: &str, mark: &str, ts: f64) {
    exec(
        fx,
        "INSERT INTO supervisor_pushes (workspace, kind, slug, session, mark, text, ts) VALUES (?, ?, 'a', 'AgentA', ?, 'x', ?)",
        &[&KEY, &kind, &mark, &ts],
    );
}

/// The workspace's `merge.auto-merge`: `yes` lets the orchestrator call a ready slot (the stuck rule then watches it),
/// `no`/`ask` hold it by policy (never a stall).
fn auto_merge(fx: &Fixture, mode: &str) {
    crate::store::stored::store_value(&fx.db.lock().unwrap(), KEY, "merge.auto-merge", mode, t0())
        .unwrap();
}

fn request(fx: &Fixture, sha: &str, at: f64, note: &str) {
    exec(
        fx,
        "INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha, state, ordered_ts, updated_ts, note)
         VALUES (?, 1, 'o/r', 'main', 9, 'a', 'AgentA', ?, 'ready', ?, ?, ?)",
        &[&KEY, &sha, &at, &at, &note],
    );
}

#[test]
fn the_facts_are_ages_and_a_ready_stops_counting_once_merged() {
    let fx = Fixture::new();
    let t0 = t0();
    set_turn(&fx, t0 + 100.0);
    exec(
        &fx,
        "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts) VALUES (?, 'a', 'o/r', 9, 'open', 'branch', 0)",
        &[&KEY],
    );
    request(&fx, "abc1234", t0 + 300.0, "");
    let a = ticket_a(&fx, t0 + 900.0, Some(LiveState::Working));
    assert_eq!(
        serde_json::to_value(&a).unwrap(),
        json!({
            "due": [],
            "idle_s": null,
            "live": "working",
            "nudges": { "ignored": 0, "last_s": null },
            "pr": { "number": 9 },
            "merge": { "note": "", "state": "ready" },
            "ready": { "age_s": 600, "sha": "abc1234" },
            "id": a.id,
            "slug": "a",
            "title": "A",
            "session": "AgentA",
        })
    );
    exec(
        &fx,
        "UPDATE merge_slot SET state='merged' WHERE workspace=?",
        &[&KEY],
    );
    let merged = ticket_a(&fx, t0 + 900.0, Some(LiveState::Idle));
    assert_eq!((merged.ready, merged.merge), (None, None));
    // A merge sends nothing: autoclose and the end-of-turn gate own what follows.
    assert!(
        ticket_a(&fx, t0 + 90_000.0, Some(LiveState::Idle))
            .due
            .is_empty()
    );
}

#[test]
fn tells_the_main_of_a_ready_only_once_it_made_no_progress_for_the_stuck_window_once_per_ready() {
    let fx = Fixture::new();
    let t0 = t0();
    auto_merge(&fx, "yes");
    request(&fx, "abc1234", t0, "");
    assert!(ticket_a(&fx, t0 + STUCK - 1.0, None).due.is_empty());
    let due = ticket_a(&fx, t0 + STUCK, None).due;
    assert_eq!(kinds(&ticket_a(&fx, t0 + STUCK, None)), ["stuck"]);
    assert!(due[0].mark.starts_with("a@abc1234@"), "{}", due[0].mark);
    pushed(&fx, "stuck", &due[0].mark, t0 + STUCK);
    assert!(ticket_a(&fx, t0 + STUCK + 60.0, None).due.is_empty());
    // A new head requested again is a new READY.
    exec(
        &fx,
        "UPDATE merge_slot SET head_sha='def5678', ordered_ts=? WHERE workspace=?",
        &[&(t0 + 400.0), &KEY],
    );
    let marks: Vec<String> = ticket_a(&fx, t0 + 400.0 + STUCK, None)
        .due
        .into_iter()
        .map(|d| d.mark)
        .collect();
    assert_eq!(marks.len(), 1);
    assert!(marks[0].starts_with("a@def5678@"), "{marks:?}");
}

/// A ready slot `merge.auto-merge` holds by policy is blocked by design, never a stall: `no` holds any slot, `ask` one
/// the user has not approved. The same slot under `yes`, or one `ask` the user approved, is watched and stuck.
#[test]
fn a_ready_slot_held_by_auto_merge_policy_is_never_stuck() {
    let fx = Fixture::new();
    let t0 = t0();
    request(&fx, "abc1234", t0, "");
    for mode in ["no", "ask"] {
        auto_merge(&fx, mode);
        assert!(
            ticket_a(&fx, t0 + STUCK, None).due.is_empty(),
            "auto-merge {mode} holds the slot: no stuck"
        );
    }
    // `ask` with the user's approval on this head: the call is allowed, so the stuck rule watches it again.
    exec(
        &fx,
        "INSERT INTO merge_event (workspace, slot_no, ts, kind, detail) VALUES (?, 1, ?, 'approved', 'abc1234')",
        &[&KEY, &t0],
    );
    assert_eq!(kinds(&ticket_a(&fx, t0 + STUCK, None)), ["stuck"]);
    // `yes` calls any ready slot: stuck past the window.
    auto_merge(&fx, "yes");
    assert_eq!(kinds(&ticket_a(&fx, t0 + STUCK, None)), ["stuck"]);
}

#[tokio::test]
async fn stays_quiet_on_a_ticket_that_progresses_and_names_what_holds_a_ticket_that_stopped() {
    let fx = Fixture::new();
    let t0 = t0();
    auto_merge(&fx, "yes");
    request(&fx, "abc1234", t0, "waiting for the orchestrator");
    // A rewrite of the row is no progress. A call or a self-review is.
    let progress = |ts: f64, kind: &str| {
        exec(
            &fx,
            "UPDATE merge_slot SET updated_ts=? WHERE workspace=?",
            &[&ts, &KEY],
        );
        exec(
            &fx,
            "INSERT INTO merge_event (workspace, slot_no, ts, kind, detail) VALUES (?, 1, ?, ?, 'abc1234')",
            &[&KEY, &ts, &kind],
        );
    };
    progress(t0 + STUCK - 600.0, "attached");
    progress(t0 + STUCK - 60.0, "self-review");
    assert!(ticket_a(&fx, t0 + STUCK + 60.0, None).due.is_empty());
    exec(
        &fx,
        "UPDATE merge_slot SET updated_ts=? WHERE workspace=?",
        &[&(t0 + 2.0 * STUCK), &KEY],
    );
    let now = t0 + 2.0 * STUCK;
    let a = ticket_a(&fx, now, None);
    assert_eq!(kinds(&a), ["stuck"]);
    let observed = Observed::default();
    send_due(&PushDeps {
        db: &fx.db,
        key: KEY,
        now,
        notify: &fx.told,
        observed: &observed,
    })
    .await
    .unwrap();
    let id = a.id.unwrap();
    assert_eq!(
        fx.told.sent(),
        [(
            "Lead".to_owned(),
            format!(
                "[supervisor] stuck: {id} a\nfrom overlord\n\n{id} a: READY abc1234, no progress for 16m: its merge slot is ready (waiting for the orchestrator)."
            )
        )]
    );
}

#[test]
fn counts_a_ready_or_called_merge_slot_as_the_ready_until_it_is_merged() {
    let fx = Fixture::new();
    let t0 = t0();
    request(&fx, "fff0000", t0 + 100.0, "");
    let ready = ticket_a(&fx, t0 + 200.0, None).ready.unwrap();
    assert_eq!((ready.age_s, ready.sha.as_deref()), (100, Some("fff0000")));
    exec(
        &fx,
        "UPDATE merge_slot SET state='merged' WHERE workspace=?",
        &[&KEY],
    );
    assert!(ticket_a(&fx, t0 + 200.0, None).ready.is_none());
}

#[test]
fn an_ordered_or_preparing_merge_slot_is_not_the_ready() {
    let fx = Fixture::new();
    let t0 = t0();
    request(&fx, "abc1234", t0, "");
    for state in ["ordered", "preparing", "cancelled"] {
        exec(
            &fx,
            "UPDATE merge_slot SET state=? WHERE workspace=?",
            &[&state, &KEY],
        );
        let a = ticket_a(&fx, t0 + STUCK, None);
        assert!(a.ready.is_none() && a.merge.is_none(), "{state}");
        assert!(a.due.is_empty(), "{state}");
    }
    exec(
        &fx,
        "UPDATE merge_slot SET state='called' WHERE workspace=?",
        &[&KEY],
    );
    assert_eq!(
        ticket_a(&fx, t0 + STUCK, None).merge.map(|m| m.state),
        Some("called".to_owned())
    );
}

// ── a red head left alone ───────────────────────────────────────────────────────────────────────────────────────────

/// A check on link 1's head `abc1234` saying `state` since `since`.
fn link_check(fx: &Fixture, name: &str, url: &str, state: &str, since: f64) {
    exec(
        fx,
        "INSERT INTO task_link_checks (workspace, link_id, head, name, state, url, since) VALUES (?, 1, 'abc1234', ?, ?, ?, ?)",
        &[&KEY, &name, &state, &url, &since],
    );
}

/// A preparing slot of `a` whose head the slot pass read red since `since` (`linux-rust`), `pending` checks still
/// running.
fn red_slot(fx: &Fixture, since: f64, pending: i64) {
    exec(
        fx,
        "INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha, state, ordered_ts, updated_ts)
         VALUES (?, 1, 'o/r', 'main', 9, 'a', 'AgentA', 'abc1234', 'preparing', ?, ?)",
        &[&KEY, &since, &since],
    );
    exec(
        fx,
        "INSERT INTO task_links (link_id, workspace, slug, repo, base, pr, state, how, slot_no, seen_ts)
         VALUES (1, ?, 'a', 'o/r', 'main', 9, 'open', 'merge-slot', 1, ?)",
        &[&KEY, &since],
    );
    link_check(
        fx,
        "linux-rust",
        "https://ci.example/repos/1/pipeline/9/linux-rust",
        "fail",
        since,
    );
    for n in 0..pending {
        link_check(fx, &format!("still-running-{n}"), "", "pending", since);
    }
}

fn ci_red_kinds(t: &Ticket) -> Vec<&'static str> {
    kinds(t)
        .into_iter()
        .filter(|k| k.starts_with("ci-red"))
        .collect()
}

#[test]
fn a_red_head_nudges_its_idle_session_after_the_window_then_tells_the_main_session_once() {
    let fx = Fixture::new();
    let t0 = t0();
    set_turn(&fx, t0);
    red_slot(&fx, t0, 0);
    let window = 10.0 * 60.0;
    assert!(ci_red_kinds(&ticket_a(&fx, t0 + window - 1.0, Some(LiveState::Idle))).is_empty());
    // A session that works on it, or an unknown state, is left alone.
    assert!(ci_red_kinds(&ticket_a(&fx, t0 + window, Some(LiveState::Working))).is_empty());
    assert!(ci_red_kinds(&ticket_a(&fx, t0 + window, None)).is_empty());

    let due = ticket_a(&fx, t0 + window, Some(LiveState::Idle)).due;
    assert_eq!(due[0].kind.as_str(), "ci-red-nudge", "{due:?}");
    let nudge_mark = due[0].mark.clone();
    assert!(nudge_mark.starts_with("ci-red:a@abc1234@"), "{nudge_mark}");

    // Nudged: nothing more until as long again has passed with the head still red.
    pushed(&fx, "nudge", &nudge_mark, t0 + window);
    assert!(
        ci_red_kinds(&ticket_a(
            &fx,
            t0 + 2.0 * window - 1.0,
            Some(LiveState::Idle)
        ))
        .is_empty()
    );
    let due = ticket_a(&fx, t0 + 2.0 * window, Some(LiveState::Idle)).due;
    let escalate = due.iter().find(|d| d.kind.as_str() == "ci-red").unwrap();
    assert!(!escalate.mark.starts_with("ci-red:"), "{escalate:?}");
    pushed(&fx, "ci-red", &escalate.mark.clone(), t0 + 2.0 * window);
    assert!(ci_red_kinds(&ticket_a(&fx, t0 + 9.0 * window, Some(LiveState::Idle))).is_empty());
}

#[test]
fn a_red_check_an_override_covers_nudges_nobody_but_another_red_one_does() {
    let fx = Fixture::new();
    let t0 = t0();
    set_turn(&fx, t0);
    red_slot(&fx, t0, 0);
    exec(
        &fx,
        "UPDATE merge_slot SET ci_override_head='abc1234', ci_override_checks='[\"linux-rust\"]' WHERE workspace=?",
        &[&KEY],
    );
    let late = t0 + 3600.0;
    assert!(ci_red_kinds(&ticket_a(&fx, late, Some(LiveState::Idle))).is_empty());
    link_check(&fx, "linux-web", "https://ci.example/web", "fail", t0);
    let ticket = ticket_a(&fx, late, Some(LiveState::Idle));
    assert_eq!(ci_red_kinds(&ticket), ["ci-red-nudge"]);
    let checks = ticket.ci_red.unwrap().checks;
    assert_eq!(checks.len(), 1, "{checks:?}");
    assert_eq!(checks[0].name, "linux-web");
}

#[test]
fn a_check_still_running_holds_the_nudge_back_and_a_working_session_is_left_alone() {
    let fx = Fixture::new();
    let t0 = t0();
    set_turn(&fx, t0);
    red_slot(&fx, t0, 1);
    let late = t0 + 3600.0;
    assert!(
        ci_red_kinds(&ticket_a(&fx, late, Some(LiveState::Idle))).is_empty(),
        "a run still going may turn it green"
    );
    exec(
        &fx,
        "DELETE FROM task_link_checks WHERE workspace=? AND state='pending'",
        &[&KEY],
    );
    assert_eq!(
        ci_red_kinds(&ticket_a(&fx, late, Some(LiveState::Idle))),
        ["ci-red-nudge"]
    );
    assert!(
        ci_red_kinds(&ticket_a(&fx, late, Some(LiveState::Working))).is_empty(),
        "a working session is on the red head"
    );
}

#[test]
fn a_head_that_was_red_only_on_an_older_commit_or_in_a_called_slot_nudges_nobody() {
    let fx = Fixture::new();
    let t0 = t0();
    set_turn(&fx, t0);
    red_slot(&fx, t0, 0);
    let late = t0 + 3600.0;
    exec(
        &fx,
        "UPDATE task_link_checks SET head='older' WHERE workspace=?",
        &[&KEY],
    );
    assert!(ci_red_kinds(&ticket_a(&fx, late, Some(LiveState::Idle))).is_empty());
    exec(
        &fx,
        "UPDATE task_link_checks SET head='abc1234' WHERE workspace=?",
        &[&KEY],
    );
    exec(
        &fx,
        "UPDATE merge_slot SET state='called' WHERE workspace=?",
        &[&KEY],
    );
    assert!(ci_red_kinds(&ticket_a(&fx, late, Some(LiveState::Idle))).is_empty());
}

#[tokio::test]
async fn the_pass_nudges_the_session_naming_the_failed_checks_then_tells_the_main_session_once() {
    let fx = Fixture::new().idle_host();
    let t0 = t0();
    write_session(&fx.session, &[turn(t0)]);
    red_slot(&fx, t0, 0);
    let now = t0 + 10.0 * 60.0 + 1.0;
    fx.pass(now).await;
    let sent = fx.told.sent();
    assert_eq!(
        sent.len(),
        1,
        "one nudge per session, the CI one first: {sent:?}"
    );
    assert_eq!(sent[0].0, "AgentA");
    assert!(
        body(&sent[0]).contains("CI has been red on #9 abc1234 for 10m")
            && body(&sent[0])
                .contains("linux-rust (https://ci.example/repos/1/pipeline/9/linux-rust)"),
        "{sent:?}"
    );

    fx.pass(now + 60.0).await;
    assert_eq!(fx.told.sent().len(), 1, "told once");

    fx.pass(now + 10.0 * 60.0).await;
    let sent = fx.told.sent();
    let main: Vec<_> = sent.iter().filter(|(to, _)| to == "Lead").collect();
    assert_eq!(main.len(), 1, "{sent:?}");
    assert!(
        body(main[0]).contains("did not act on the CI-red nudge"),
        "{main:?}"
    );
    fx.pass(now + 30.0 * 60.0).await;
    let again = fx.told.sent();
    assert_eq!(again.iter().filter(|(to, _)| to == "Lead").count(), 1);
}

#[test]
fn a_closed_ticket_or_one_with_no_session_is_not_listed() {
    let fx = Fixture::new();
    exec(
        &fx,
        "UPDATE subjects SET closed_ts=? WHERE workspace=? AND slug='a'",
        &[&t0(), &KEY],
    );
    let all = tickets(
        &fx.db.lock().unwrap(),
        KEY,
        t0() + 60.0,
        &Observed::default(),
    )
    .unwrap();
    assert!(all.tickets.is_empty());
    assert_eq!(
        serde_json::to_value(&all).unwrap(),
        json!({ "tickets": [] })
    );
}

// ── sending what is due ─────────────────────────────────────────────────────────────────────────────────────────────

async fn send(fx: &Fixture, now: f64) -> Vec<crate::supervisor::push::Push> {
    let mut observed = Observed::default();
    observed.states.insert("AgentA".to_owned(), LiveState::Idle);
    send_due(&PushDeps {
        db: &fx.db,
        key: KEY,
        now,
        notify: &fx.told,
        observed: &observed,
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn tells_the_main_of_one_ticket_by_its_id_then_its_slug() {
    let fx = Fixture::new();
    let t0 = t0();
    auto_merge(&fx, "yes");
    exec(
        &fx,
        "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts) VALUES (?, 'a', 'o/r', 9, 'open', 'branch', 0)",
        &[&KEY],
    );
    request(&fx, "abc1234", t0, "");
    let now = t0 + STUCK;
    send(&fx, now).await;
    let id = ticket_a(&fx, now, None).id.unwrap();
    let sent = fx.told.sent();
    assert_eq!(
        body(&sent[0]),
        format!("{id} a: READY #9 abc1234, no progress for 15m: its merge slot is ready.")
    );
    assert_eq!(head(&sent[0]), format!("[supervisor] stuck: {id} a"));
    assert_eq!(sent[0].0, "Lead");
}

/// The pushes' `[tag] subject` lines, in send order.
fn push_heads(fx: &Fixture) -> Vec<String> {
    fx.told.sent().iter().map(|n| head(n).to_owned()).collect()
}

#[tokio::test]
async fn a_push_sent_but_not_recorded_goes_out_again() {
    // A stuck tell: the send lands, then its record fails once, so it is still due next pass.
    let fx = Fixture::new();
    stuck_ready(&fx);
    let now = t0() + STUCK;
    exec(
        &fx,
        "CREATE TEMP TRIGGER busy BEFORE INSERT ON supervisor_pushes BEGIN SELECT RAISE(ABORT, 'database is locked'); END",
        &[],
    );
    assert!(send(&fx, now).await.is_empty());
    let first = push_heads(&fx);
    exec(&fx, "DROP TRIGGER busy", &[]);
    send(&fx, now + 60.0).await;
    let all = push_heads(&fx);
    assert_eq!(all[first.len()..], first[..]);
    assert!(
        first.iter().any(|t| t.starts_with("[supervisor] stuck: ")),
        "{first:?}"
    );
}

/// A parked card on ticket `a`, raised by its session; its id.
fn park(fx: &Fixture) -> i64 {
    use crate::store::blockers::{BlockerKind, NewBlocker, raise};
    raise(
        &fx.db.lock().unwrap(),
        KEY,
        &NewBlocker {
            slug: "a",
            kind: BlockerKind::Parked,
            name: "parked",
            target: None,
            prose: "waiting for the user",
            detail: None,
            owner: Some("user"),
            raised_by: "AgentA",
            next_ts: None,
            every_s: None,
        },
        t0(),
    )
    .unwrap()
    .0
}

#[test]
fn a_ticket_whose_stop_a_card_or_a_task_link_records_is_never_stuck_or_ci_red() {
    let late = t0() + 3600.0;
    let idle = Some(LiveState::Idle);
    let red: fn(&Fixture) = |fx| red_slot(fx, t0(), 0);
    let stuck: fn(&Fixture) = stuck_ready;
    for (setup, kind) in [(stuck, "stuck"), (red, "ci-red-nudge")] {
        let fx = Fixture::new();
        set_turn(&fx, t0());
        setup(&fx);
        assert_eq!(kinds(&ticket_a(&fx, late, idle)), [kind]);
        // A parked card records the stop: silent.
        let card = park(&fx);
        assert!(ticket_a(&fx, late, idle).due.is_empty(), "{kind}");
        // Cleared, it is due again.
        blockers::clear(&fx.db.lock().unwrap(), KEY, card, "Lead", "cleared", late).unwrap();
        assert_eq!(kinds(&ticket_a(&fx, late, idle)), [kind]);
        // An open task link does the same.
        ticket(&fx.db.lock().unwrap(), "b", "AgentA", t0());
        exec(
            &fx,
            "INSERT INTO task_deps (workspace, slug, on_slug, reason, declared_by, declared_ts, card_id) VALUES (?, 'a', 'b', 'r', 'AgentA', ?, 900)",
            &[&KEY, &t0()],
        );
        assert!(ticket_a(&fx, late, idle).due.is_empty(), "{kind}");
    }
}

// ── seedSupervisor ──────────────────────────────────────────────────────────────────────────────────────────────────

const LIVE: &str = "/test/supervisor-live";
const STOPPED: &str = "/test/supervisor-stopped";
const T: f64 = 1_800_000_000.0;

fn seed_db() -> Db {
    let db = testdb();
    for key in [LIVE, STOPPED] {
        init_workspace(
            &db,
            key,
            "Lead",
            T,
            &WorkspaceFields {
                home: Some("w"),
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
    }
    db.conn()
        .execute(
            "UPDATE workspaces SET stopped_ts=? WHERE key=?",
            rusqlite::params![T, STOPPED],
        )
        .unwrap();
    db
}

fn pass_row(db: &Db, key: &str) -> Option<(String, i64, String)> {
    db.conn()
        .query_row(
            "SELECT action, enabled, schedule FROM crons WHERE workspace=? AND name='supervisor-pass'",
            [key],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok()
}

#[test]
fn seed_gives_a_live_workspace_the_per_minute_pass_and_a_stopped_one_nothing() {
    let db = seed_db();
    assert_eq!(seed_supervisor(&db, T).unwrap(), json!({ LIVE: "added" }));
    assert_eq!(
        pass_row(&db, LIVE),
        Some(("supervisor.pass".to_owned(), 1, "* * * * *".to_owned()))
    );
    assert_eq!(pass_row(&db, STOPPED), None);
}

#[test]
fn seed_leaves_a_row_already_there_as_it_is_disabled_included() {
    let db = seed_db();
    seed_supervisor(&db, T).unwrap();
    db.conn()
        .execute(
            "UPDATE crons SET enabled=0, schedule='*/5 * * * *' WHERE workspace=? AND name='supervisor-pass'",
            [LIVE],
        )
        .unwrap();
    assert_eq!(seed_supervisor(&db, T).unwrap(), json!({ LIVE: "present" }));
    assert_eq!(
        pass_row(&db, LIVE),
        Some(("supervisor.pass".to_owned(), 0, "*/5 * * * *".to_owned()))
    );
}

#[test]
fn seed_seeds_a_stopped_workspace_once_it_is_recorded_again() {
    let db = seed_db();
    init_workspace(
        &db,
        STOPPED,
        "Lead",
        T + 1.0,
        &WorkspaceFields {
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    assert_eq!(
        seed_supervisor(&db, T).unwrap(),
        json!({ LIVE: "added", STOPPED: "added" })
    );
}

// ── supervisor show ─────────────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn show_refuses_a_workspace_without_the_job_then_reads_the_row_and_the_last_pass() {
    let db = seed_db();
    let e = show(&db, LIVE, T).unwrap_err();
    assert!(
        e.message()
            .contains("runs no supervisor job (no supervisor-pass row): overlord cron add"),
        "{}",
        e.message()
    );
    seed_supervisor(&db, T).unwrap();
    assert_eq!(
        show(&db, LIVE, T).unwrap(),
        json!({ "last_fire": { "at": null, "status": null }, "last_pass": null, "pass_age_s": null })
    );
    crate::store::job_state::mark_end(&db, LIVE, overlord_core::jobs::JobName::Supervisor, T)
        .unwrap();
    assert_eq!(
        show(&db, LIVE, T + 90.0).unwrap(),
        json!({ "last_fire": { "at": null, "status": null }, "last_pass": iso(Some(T)), "pass_age_s": 90 })
    );
}

// ── the CLI ─────────────────────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn the_cli_shows_the_job_and_lists_the_tickets_with_the_session_host_s_live_state() {
    let world = World::new();
    std::fs::create_dir_all(world.state_dir()).unwrap();
    let rpc = Arc::new(Mutex::new(FakeRpc::new()));
    rpc.lock().unwrap().child("AgentA");
    let _host = verb_support::host(&world.state_dir(), Arc::new(FakeHost::of(rpc)));
    {
        let db = Db::open(&overlord_db::path_in(&world.state_dir()), &world.env).unwrap();
        init_workspace(
            &db,
            LIVE,
            "Lead",
            T,
            &WorkspaceFields {
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        db.conn()
            .execute(
                "INSERT INTO sessions (profile, workspace, name, created_ts, pane) VALUES ('worker', ?, 'AgentA', ?, 'AgentA')",
                rusqlite::params![LIVE, T],
            )
            .unwrap();
        add(
            &db,
            LIVE,
            &NewTicket {
                slug: "a",
                title: "A",
                body: "",
                session: Some("AgentA"),
                repo: None,
                worktree: None,
                branch: None,
                opened_by: None,
                project: None,
                follows: None,
            },
            T,
        )
        .unwrap();
    }
    let run = |args: &[&str]| {
        let out = verb_support::Cli::new(&world).args(args).run();
        (out.code, out.stdout, out.stderr)
    };
    let (code, out, _) = run(&["supervisor", "show", "--project", LIVE]);
    assert_ne!(code, 0);
    assert!(out.contains("runs no supervisor job"), "{out}");
    let (code, out, err) = run(&["supervisor", "tickets", "--project", LIVE]);
    assert_eq!(code, 0, "{err}");
    let listed: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(listed["tickets"][0]["slug"], "a");
    assert_eq!(listed["tickets"][0]["live"], "idle");
}

// ── the job ─────────────────────────────────────────────────────────────────────────────────────────────────────────

/// `supervisor.pass` as the consumer runs it, for workspace `KEY` on a session host that does not answer: the pass's
/// outcome with the steps the settle took; a settle that cannot run is logged, never the job's failure.
#[tokio::test]
async fn the_pass_job_answers_the_pass_with_its_settle_steps_and_a_settle_that_cannot_run_never_fails_it()
 {
    for env in [World::new().env, overlord_core::Env::empty()] {
        let db = Arc::new(Mutex::new(testdb()));
        init_workspace(
            &db.lock().unwrap(),
            KEY,
            "Lead",
            t0(),
            &WorkspaceFields::default(),
        )
        .unwrap();
        let deps = JobDeps {
            db,
            notify: Arc::new(crate::notice::RecordingNotify::default()),
            env,
            clock: Arc::new(overlord_core::clock::FakeClock::new(t0())),
            rpc: Arc::new(FakeHost::down()),
        };
        let (_, run) = supervisor_handlers(
            Arc::new(FakeHost::down()),
            Arc::new(FakeRelaunch::default()),
        )
        .remove(0);
        let mut payload = crate::jobs::JobPayload::new();
        payload.insert("key".to_owned(), json!(KEY));
        let out = run(payload, deps).await.unwrap();
        assert_eq!(out["settled"], json!([]));
        assert_eq!(out["workspace"], KEY);
        assert_eq!(out["incidents"], json!([]));
    }
}

/// The sessions the pass watches: the main session, each worker, each standing profile, every one once.
#[test]
fn the_pass_watches_the_main_each_worker_and_each_standing_session_exactly_once() {
    let db = testdb();
    init_workspace(
        &db,
        KEY,
        "Lead",
        t0(),
        &WorkspaceFields {
            model: Some("m-main"),
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    add_worker(
        &db,
        KEY,
        NewSession {
            name: "Ann",
            model: Some("m-ann"),
            pane: Some("p-ann"),
            ..NewSession::default()
        },
        t0(),
    )
    .unwrap();
    db.tx(|conn| {
        record_standing(
            conn,
            KEY,
            Profile::Orchestrator,
            &NewSession {
                name: "Orc",
                profile: Some(Profile::Orchestrator),
                model: Some("m-orc"),
                pane: Some("p-orc"),
                ..NewSession::default()
            },
            t0(),
        )
    })
    .unwrap();
    let seen = sessions_of(&db, KEY, t0(), &std::collections::BTreeMap::new()).unwrap();
    let got: Vec<(&str, &str, Option<&str>, Option<&str>)> = seen
        .iter()
        .map(|s| {
            (
                s.name.as_str(),
                s.profile.as_str(),
                s.model.as_deref(),
                s.pane.as_deref(),
            )
        })
        .collect();
    assert_eq!(got.len(), 3, "{got:?}");
    assert!(
        got.contains(&("Lead", "lead", Some("m-main"), None)),
        "{got:?}"
    );
    assert!(
        got.contains(&("Ann", "worker", Some("m-ann"), Some("p-ann"))),
        "{got:?}"
    );
    assert!(
        got.contains(&("Orc", "orchestrator", Some("m-orc"), Some("p-orc"))),
        "{got:?}"
    );
}

// ── stalls: dead holders, timeout audits, merged but not delivered ─────────────────────────────────────────────────

/// The commit ticket `a`'s pull request merged as.
const MERGE_SHA: &str = "feedface00000000000000000000000000000000";

impl Fixture {
    /// [`Fixture::idle_host`] whose `AgentA` child no longer runs: the host knows its pane, its agent exited.
    fn dead_host(self) -> Fixture {
        let fx = self.idle_host();
        fx.rpc.rpc().child("AgentA").running = false;
        fx
    }

    /// `AgentA`'s child runs again.
    fn revive(&self) {
        let session = self.session.to_str().unwrap().to_owned();
        self.rpc.rpc().child("AgentA").session = Some(session);
    }

    /// The `[tag] subject` lines told to `session`.
    fn heads_to(&self, session: &str) -> Vec<String> {
        self.told
            .sent()
            .iter()
            .filter(|n| n.0 == session)
            .map(|n| head(n).to_owned())
            .collect()
    }
}

/// A wait card `name` (target `target`) on ticket `a`, raised at `at`.
fn wait_card(fx: &Fixture, name: &str, target: Option<&str>, at: f64) -> i64 {
    use crate::store::blockers::{BlockerKind, NewBlocker, raise};
    raise(
        &fx.db.lock().unwrap(),
        KEY,
        &NewBlocker {
            slug: "a",
            kind: BlockerKind::Wait,
            name,
            target,
            prose: "waits",
            detail: None,
            owner: None,
            raised_by: "AgentA",
            next_ts: Some(at + 1800.0),
            every_s: None,
        },
        at,
    )
    .unwrap()
    .0
}

/// Ticket `a`'s pull request o/r#9 merged into main as [`MERGE_SHA`] at `at` through slot 1, and the push pipeline on
/// that commit red: `ci/woodpecker/push/coverage`, its failed step `coverage/test` read.
fn merged_with_red_push(fx: &Fixture, at: f64) {
    exec(
        fx,
        "INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha, state, ordered_ts, updated_ts)
         VALUES (?, 1, 'o/r', 'main', 9, 'a', 'AgentA', 'abc1234', 'merged', ?, ?)",
        &[&KEY, &at, &at],
    );
    exec(
        fx,
        "INSERT INTO task_links (link_id, workspace, slug, repo, base, pr, state, how, slot_no, seen_ts, merge_sha)
         VALUES (1, ?, 'a', 'o/r', 'main', 9, 'merged', 'merge-slot', 1, ?, ?)",
        &[&KEY, &at, &MERGE_SHA],
    );
    exec(
        fx,
        "INSERT INTO merge_event (workspace, slot_no, ts, kind, detail) VALUES (?, 1, ?, 'merged', 'abc1234')",
        &[&KEY, &at],
    );
    exec(
        fx,
        "INSERT INTO task_link_trunk_checks (workspace, link_id, kind, sha, name, state, url, since, step)
         VALUES (?, 1, 'main', ?, 'ci/woodpecker/push/coverage', 'fail', 'https://ci.example/repos/1/pipeline/42', ?,
                 'coverage/test')",
        &[&KEY, &MERGE_SHA, &at],
    );
}

#[tokio::test]
async fn a_dead_holder_is_relaunched_once_its_death_is_confirmed_and_told_so_in_its_own_chat() {
    let fx = Fixture::new().dead_host();
    let t0 = t0();
    // First sighting: a start under way or the host's own restart may still bring it back.
    fx.pass(t0 + 60.0).await;
    assert!(fx.relaunch.calls().is_empty());
    let out = fx.pass(t0 + 60.0 + DEAD_CONFIRM_SECONDS).await;
    assert_eq!(fx.relaunch.calls(), [format!("{KEY} AgentA")]);
    assert!(
        out.pushed.iter().any(|p| p.starts_with("relaunch ")),
        "{:?}",
        out.pushed
    );
    assert_eq!(
        fx.heads_to("AgentA"),
        ["[a] relaunched: your agent had died"]
    );
    let sent = fx.told.sent();
    let told = sent.iter().find(|n| n.0 == "AgentA").unwrap();
    assert!(
        body(told).contains("its agent process exited"),
        "{}",
        body(told)
    );
}

#[tokio::test]
async fn a_holder_dead_again_within_the_window_gets_one_broken_agent_card_and_no_second_relaunch() {
    let mut fx = Fixture::new().dead_host();
    let t0 = t0();
    fx.pass(t0).await;
    let relaunched = t0 + DEAD_CONFIRM_SECONDS;
    fx.pass(relaunched).await;
    assert_eq!(fx.relaunch.calls().len(), 1);
    // It dies again ten minutes later: confirmed, inside the 30-minute window.
    fx.pass(relaunched + 600.0).await;
    fx.pass(relaunched + 600.0 + DEAD_CONFIRM_SECONDS).await;
    assert_eq!(fx.relaunch.calls().len(), 1, "no second relaunch");
    let died_again = |fx: &Fixture| {
        cards_of_a(fx)
            .into_iter()
            .filter(|(kind, name)| kind == "broken-agent" && name == "agent-died-again")
            .count()
    };
    assert_eq!(died_again(&fx), 1);
    // Past the window, the open card still holds the relaunches back, and stays one card.
    fx.pass(relaunched + 3600.0).await;
    fx.pass(relaunched + 3600.0 + DEAD_CONFIRM_SECONDS).await;
    assert_eq!(fx.relaunch.calls().len(), 1);
    assert_eq!(died_again(&fx), 1);
    // A host that does not answer says nothing: the card stays.
    let up = std::mem::replace(&mut fx.rpc, FakeHost::down());
    fx.pass(relaunched + 5400.0).await;
    assert_eq!(died_again(&fx), 1);
    fx.rpc = up;
    // Someone restarts it: the card ends.
    fx.revive();
    fx.pass(relaunched + 7200.0).await;
    assert_eq!(died_again(&fx), 0);
}

#[tokio::test]
async fn the_relaunch_window_counts_from_the_death_not_from_its_confirmation() {
    let fx = Fixture::new().dead_host();
    let t0 = t0();
    fx.pass(t0).await;
    let relaunched = t0 + DEAD_CONFIRM_SECONDS;
    fx.pass(relaunched).await;
    assert_eq!(fx.relaunch.calls().len(), 1);
    // Seen dead again a minute inside the 30-minute window, confirmed only past it.
    fx.pass(relaunched + 1740.0).await;
    fx.pass(relaunched + 1740.0 + DEAD_CONFIRM_SECONDS).await;
    assert_eq!(fx.relaunch.calls().len(), 1);
    assert!(
        cards_of_a(&fx).contains(&("broken-agent".to_owned(), "agent-died-again".to_owned())),
        "{:?}",
        cards_of_a(&fx)
    );
}

#[tokio::test]
async fn a_failed_relaunch_counts_so_the_next_death_opens_the_card() {
    let mut fx = Fixture::new().dead_host();
    fx.relaunch.refuse = true;
    let t0 = t0();
    fx.pass(t0).await;
    fx.pass(t0 + DEAD_CONFIRM_SECONDS).await;
    assert_eq!(fx.relaunch.calls().len(), 1);
    assert!(
        fx.heads_to("AgentA").is_empty(),
        "nothing relaunched, nothing told"
    );
    fx.pass(t0 + DEAD_CONFIRM_SECONDS + 60.0).await;
    fx.pass(t0 + 2.0 * DEAD_CONFIRM_SECONDS + 60.0).await;
    assert_eq!(fx.relaunch.calls().len(), 1);
    assert!(
        cards_of_a(&fx).contains(&("broken-agent".to_owned(), "agent-died-again".to_owned())),
        "{:?}",
        cards_of_a(&fx)
    );
}

#[tokio::test]
async fn a_parked_holder_a_live_one_and_one_the_host_cannot_read_are_never_relaunched() {
    let t0 = t0();
    let parked = Fixture::new().dead_host();
    park(&parked);
    let live = Fixture::new().idle_host();
    let unread = Fixture::new();
    unread.run("UPDATE sessions SET pane='AgentA' WHERE workspace=? AND name='AgentA'");
    for fx in [&parked, &live, &unread] {
        fx.pass(t0).await;
        fx.pass(t0 + DEAD_CONFIRM_SECONDS).await;
        fx.pass(t0 + 2.0 * DEAD_CONFIRM_SECONDS).await;
        assert!(fx.relaunch.calls().is_empty());
    }
}

#[tokio::test]
async fn a_timeout_only_wait_ends_on_a_red_push_pipeline_and_wakes_its_holder_once_per_red() {
    let fx = Fixture::new();
    let t0 = t0();
    merged_with_red_push(&fx, t0);
    let id = wait_card(&fx, "timeout", Some("30m"), t0 + 30.0);
    fx.pass(t0 + 60.0).await;
    let card = blockers::get(&fx.db.lock().unwrap(), KEY, id)
        .unwrap()
        .unwrap();
    assert_eq!(card.cleared_by.as_deref(), Some("overlord"));
    assert!(
        card.outcome
            .unwrap()
            .starts_with("red: push pipeline on o/r@main")
    );
    assert!(card.woken_ts.is_some());
    assert_eq!(
        fx.heads_to("AgentA"),
        [format!("[a] B{id} timeout ended: red")]
    );
    let sent = fx.told.sent();
    let text = body(sent.iter().find(|n| n.0 == "AgentA").unwrap());
    assert!(
        text.contains("`ci/woodpecker/push/coverage` red, failed step `coverage/test`"),
        "{text}"
    );
    // The holder sets another timeout on the same red: it stands, told once.
    let again = wait_card(&fx, "timeout", Some("30m"), t0 + 120.0);
    fx.pass(t0 + 180.0).await;
    let card = blockers::get(&fx.db.lock().unwrap(), KEY, again)
        .unwrap()
        .unwrap();
    assert!(card.cleared_ts.is_none());
    assert_eq!(fx.heads_to("AgentA").len(), 1);
}

#[tokio::test]
async fn a_timeout_beside_a_real_wait_or_with_nothing_red_is_left_to_run() {
    let t0 = t0();
    // Beside a real wait: the ticket watches a signal already.
    let beside = Fixture::new();
    merged_with_red_push(&beside, t0);
    let timeout = wait_card(&beside, "timeout", Some("30m"), t0);
    wait_card(&beside, "pr-merged", None, t0);
    beside.pass(t0 + 60.0).await;
    let card = blockers::get(&beside.db.lock().unwrap(), KEY, timeout)
        .unwrap()
        .unwrap();
    assert!(card.cleared_ts.is_none());
    // Nothing red: the push pipeline passed.
    let green = Fixture::new();
    merged_with_red_push(&green, t0);
    exec(
        &green,
        "UPDATE task_link_trunk_checks SET state='pass' WHERE workspace=?",
        &[&KEY],
    );
    let timeout = wait_card(&green, "timeout", Some("30m"), t0);
    green.pass(t0 + 60.0).await;
    let card = blockers::get(&green.db.lock().unwrap(), KEY, timeout)
        .unwrap()
        .unwrap();
    assert!(card.cleared_ts.is_none());
    assert!(green.heads_to("AgentA").is_empty());
}

#[tokio::test]
async fn a_timeout_ends_on_a_red_check_of_its_open_pull_request() {
    let fx = Fixture::new();
    let t0 = t0();
    red_slot(&fx, t0, 0);
    let id = wait_card(&fx, "timeout", Some("30m"), t0);
    fx.pass(t0 + 60.0).await;
    let card = blockers::get(&fx.db.lock().unwrap(), KEY, id)
        .unwrap()
        .unwrap();
    assert!(
        card.outcome
            .as_deref()
            .unwrap_or_default()
            .starts_with("red: pull request o/r#9 (abc1234): `linux-rust` red"),
        "{card:?}"
    );
}

#[tokio::test]
async fn a_merged_ticket_left_open_with_a_red_push_pipeline_wakes_its_session_and_the_main_once() {
    let fx = Fixture::new();
    let t0 = t0();
    merged_with_red_push(&fx, t0);
    // Inside the 30 minutes: delivery may still be under way.
    fx.pass(t0 + 600.0).await;
    assert!(fx.heads_to("AgentA").is_empty());
    let out = fx.pass(t0 + 1860.0).await;
    assert_eq!(
        fx.heads_to("AgentA"),
        ["[a] merged, not delivered: push pipeline red"]
    );
    assert_eq!(fx.heads_to("Lead"), ["[supervisor] undelivered: B a"]);
    let sent = fx.told.sent();
    let text = body(sent.iter().find(|n| n.0 == "AgentA").unwrap());
    assert!(
        text.contains("`ci/woodpecker/push/coverage` red, failed step `coverage/test`"),
        "{text}"
    );
    assert!(
        text.contains("https://ci.example/repos/1/pipeline/42"),
        "{text}"
    );
    assert!(out.pushed.iter().any(|p| p.starts_with("undelivered ")));
    fx.pass(t0 + 1920.0).await;
    assert_eq!(fx.heads_to("AgentA").len(), 1);
    assert_eq!(fx.heads_to("Lead").len(), 1);
}

#[tokio::test]
async fn a_merged_ticket_the_main_session_holds_is_told_to_it_once() {
    let fx = Fixture::new();
    let t0 = t0();
    merged_with_red_push(&fx, t0);
    fx.run("UPDATE subjects SET session='Lead' WHERE workspace=? AND slug='a'");
    fx.pass(t0 + 1860.0).await;
    assert_eq!(
        fx.heads_to("Lead"),
        ["[a] merged, not delivered: push pipeline red"]
    );
}

#[tokio::test]
async fn an_unchecked_wait_past_threshold_opens_broken_infra_and_alerts_main_once() {
    use crate::supervisor::stalls::{UNCHECKED_WAIT_CAUSE, UNCHECKED_WAIT_SECONDS};
    let fx = Fixture::new();
    let t0 = t0();
    // Simulate a polled wait card stuck at checks=0 (never evaluated).
    let id = {
        use crate::store::blockers::{BlockerKind, NewBlocker, raise};
        raise(
            &fx.db.lock().unwrap(),
            KEY,
            &NewBlocker {
                slug: "a",
                kind: BlockerKind::Wait,
                name: "pr-checks-done",
                target: Some("https://github.com/les-sherpas/overlord/pull/439"),
                prose: "waits on checks",
                detail: None,
                owner: None,
                raised_by: "AgentA",
                next_ts: None,
                every_s: None,
            },
            t0,
        )
        .unwrap()
        .0
    };
    // Before threshold: no alert yet.
    fx.pass(t0 + UNCHECKED_WAIT_SECONDS - 1.0).await;
    assert!(
        cards_of_a(&fx)
            .iter()
            .all(|(_, name)| name != UNCHECKED_WAIT_CAUSE),
        "grace period before flagging"
    );
    // Past threshold: broken-infra card opens and Lead is notified once.
    fx.pass(t0 + UNCHECKED_WAIT_SECONDS).await;
    assert!(
        cards_of_a(&fx).contains(&("broken-infra".to_owned(), UNCHECKED_WAIT_CAUSE.to_owned())),
        "{:?}",
        cards_of_a(&fx)
    );
    assert_eq!(
        fx.heads_to("Lead"),
        [format!("[supervisor] unchecked wait: B a B{id}")]
    );
    // Second pass still stuck: not told again.
    fx.pass(t0 + UNCHECKED_WAIT_SECONDS + 60.0).await;
    assert_eq!(fx.heads_to("Lead").len(), 1);
    // Once the wait is evaluated (checks > 0), the broken-infra card clears automatically.
    blockers::record_check(
        &fx.db.lock().unwrap(),
        KEY,
        id,
        1,
        Some(t0 + UNCHECKED_WAIT_SECONDS + 120.0),
        t0 + UNCHECKED_WAIT_SECONDS + 60.0,
    )
    .unwrap();
    fx.pass(t0 + UNCHECKED_WAIT_SECONDS + 120.0).await;
    assert!(
        cards_of_a(&fx)
            .iter()
            .all(|(_, name)| name != UNCHECKED_WAIT_CAUSE),
        "cleared once wait runs: {:?}",
        cards_of_a(&fx)
    );
}

#[tokio::test]
async fn an_event_driven_slack_wait_is_not_an_unrun_probe() {
    use crate::supervisor::stalls::{UNCHECKED_WAIT_CAUSE, UNCHECKED_WAIT_SECONDS};
    let fx = Fixture::new();
    let t0 = t0();
    blockers::raise(
        &fx.db.lock().unwrap(),
        KEY,
        &blockers::NewBlocker {
            slug: "a",
            kind: blockers::BlockerKind::Wait,
            name: crate::slack_reply::CASE,
            target: Some("synthetic event-backed target"),
            prose: "Waits for a Slack reply",
            detail: Some("Watching live Slack events."),
            owner: None,
            raised_by: "AgentA",
            next_ts: None,
            every_s: None,
        },
        t0,
    )
    .unwrap();

    fx.pass(t0 + UNCHECKED_WAIT_SECONDS + 1.0).await;
    assert!(
        cards_of_a(&fx)
            .iter()
            .all(|(_, name)| name != UNCHECKED_WAIT_CAUSE)
    );
    assert!(fx.heads_to("Lead").is_empty());
}

#[tokio::test]
async fn a_scheduled_wait_with_null_next_ts_is_caught_immediately_while_a_valid_future_timeout_is_not()
 {
    use crate::supervisor::stalls::{UNCHECKED_WAIT_CAUSE, UNCHECKED_WAIT_SECONDS};
    let fx = Fixture::new();
    let t0 = t0();
    // Valid future timeout: has next_ts set, checks=0 is normal until it elapses.
    let ok_id = wait_card(&fx, "timeout", Some("30m"), t0);
    fx.pass(t0 + UNCHECKED_WAIT_SECONDS + 60.0).await;
    assert!(
        cards_of_a(&fx)
            .iter()
            .all(|(_, name)| name != UNCHECKED_WAIT_CAUSE),
        "valid scheduled timeout is not flagged: {:?}",
        cards_of_a(&fx)
    );
    assert!(fx.heads_to("Lead").is_empty());
    // Clear the valid timeout and insert a broken timeout with next_ts = NULL.
    blockers::clear(
        &fx.db.lock().unwrap(),
        KEY,
        ok_id,
        "overlord",
        "cleared",
        t0,
    )
    .unwrap();
    let bad_id = {
        use crate::store::blockers::{BlockerKind, NewBlocker, raise};
        raise(
            &fx.db.lock().unwrap(),
            KEY,
            &NewBlocker {
                slug: "a",
                kind: BlockerKind::Wait,
                name: "timeout",
                target: Some("30m"),
                prose: "waits",
                detail: None,
                owner: None,
                raised_by: "AgentA",
                next_ts: None,
                every_s: None,
            },
            t0 + 400.0,
        )
        .unwrap()
        .0
    };
    fx.pass(t0 + 401.0).await;
    assert!(
        cards_of_a(&fx).contains(&("broken-infra".to_owned(), UNCHECKED_WAIT_CAUSE.to_owned())),
        "null next_ts on timeout is caught immediately"
    );
    assert_eq!(
        fx.heads_to("Lead"),
        [format!("[supervisor] unchecked wait: B a B{bad_id}")]
    );
}

#[tokio::test]
async fn an_overdue_unassigned_wait_is_reported_then_its_incident_clears_with_the_wait() {
    use crate::supervisor::stalls::{UNCHECKED_WAIT_CAUSE, UNCHECKED_WAIT_SECONDS};
    let fx = Fixture::new();
    let t0 = t0();
    let id = wait_card(&fx, "timeout", Some("30m"), t0);
    exec(
        &fx,
        "UPDATE subjects SET session=NULL WHERE workspace=? AND slug='a'",
        &[&KEY],
    );

    let overdue = t0 + 1800.0 + UNCHECKED_WAIT_SECONDS;
    fx.pass(overdue - 1.0).await;
    assert!(
        fx.heads_to("Lead").is_empty(),
        "the scheduled wait has a grace period"
    );
    fx.pass(overdue).await;
    assert_eq!(
        fx.heads_to("Lead"),
        [format!("[supervisor] unchecked wait: B a B{id}")]
    );
    assert!(
        cards_of_a(&fx).contains(&("broken-infra".to_owned(), UNCHECKED_WAIT_CAUSE.to_owned()))
    );

    blockers::clear(
        &fx.db.lock().unwrap(),
        KEY,
        id,
        "overlord",
        "elapsed",
        overdue,
    )
    .unwrap();
    fx.pass(overdue + 1.0).await;
    assert!(
        cards_of_a(&fx)
            .iter()
            .all(|(_, name)| name != UNCHECKED_WAIT_CAUSE)
    );
}

#[tokio::test]
async fn a_timeout_cleared_on_red_checks_is_not_reported_as_unchecked() {
    let fx = Fixture::new();
    let t0 = t0();
    red_slot(&fx, t0, 0);
    let id = wait_card(&fx, "timeout", Some("30m"), t0);
    exec(
        &fx,
        "UPDATE blockers SET next_ts=NULL WHERE workspace=? AND id=?",
        &[&KEY, &id],
    );
    fx.pass(t0 + 60.0).await;
    assert!(
        blockers::get(&fx.db.lock().unwrap(), KEY, id)
            .unwrap()
            .unwrap()
            .cleared_ts
            .is_some()
    );
    assert!(
        fx.heads_to("Lead").is_empty(),
        "the audit must see the wait already ended"
    );
}

#[tokio::test]
async fn accepting_a_pending_probe_schedules_its_cards_immediately_without_false_positive() {
    use crate::supervisor::stalls::UNCHECKED_WAIT_CAUSE;
    let fx = Fixture::new();
    let t0 = t0();
    {
        let db = fx.db.lock().unwrap();
        blockers::put_probe(
            &db,
            KEY,
            &blockers::NewProbe {
                name: "release-ready",
                title: "Release ready",
                description: "release tag exists",
                script: "#!/bin/sh\nexit 1",
                params: &[],
            },
            "AgentA",
            t0,
        )
        .unwrap();
        // Parked card watching the pending probe (starts with next_ts = NULL).
        blockers::raise(
            &db,
            KEY,
            &blockers::NewBlocker {
                slug: "a",
                kind: blockers::BlockerKind::Parked,
                name: "probe:release-ready",
                target: None,
                prose: "waits on release",
                detail: None,
                owner: Some("Lead"),
                raised_by: "Lead",
                next_ts: None,
                every_s: Some(300.0),
            },
            t0,
        )
        .unwrap();
        // Accepting schedules next_ts atomically before the supervisor pass runs.
        assert!(
            blockers::review_probe(&db, KEY, "release-ready", true, None, "Lead", t0 + 10.0)
                .unwrap()
        );
    }
    fx.pass(t0 + 15.0).await;
    assert!(
        cards_of_a(&fx)
            .iter()
            .all(|(_, name)| name != UNCHECKED_WAIT_CAUSE),
        "no false positive right after review_probe: {:?}",
        cards_of_a(&fx)
    );
    // If the parked probe card still has checks == 0 past UNCHECKED_WAIT_SECONDS after next_ts, it IS caught.
    fx.pass(t0 + 10.0 + crate::supervisor::stalls::UNCHECKED_WAIT_SECONDS)
        .await;
    assert!(
        cards_of_a(&fx).contains(&("broken-infra".to_owned(), UNCHECKED_WAIT_CAUSE.to_owned())),
        "parked probe card stuck at checks=0 is caught: {:?}",
        cards_of_a(&fx)
    );
}
