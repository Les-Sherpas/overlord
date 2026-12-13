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
use crate::store::sessions::{NewSession, add_worker, record_standing};
use crate::store::tickets::{NewTicket, add};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::supervisor::handlers::{seed_supervisor, supervisor_handlers};
use crate::supervisor::incidents::{Incident, incidents};
use crate::supervisor::pass::{
    INCIDENT_WINDOW, PassDeps, PassOutcome, StagnationSeams, pass_workspace, sessions_of,
};
use crate::supervisor::push::{PushDeps, push_text, send_due};
use crate::supervisor::show::show;
use crate::supervisor::tickets::{
    DueKind, IDLE_NUDGE, LiveState, MAIN_WAIT_REMIND, NUDGE_WINDOW, Observed, Ticket, tickets,
};
use crate::swarm::waits::{declare_wait, parse_fact, waits_of};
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

fn write_session(path: &Path, entries: &[Value]) {
    let lines: Vec<String> = entries.iter().map(Value::to_string).collect();
    std::fs::write(path, format!("{}\n", lines.join("\n"))).unwrap();
}

/// Another agent's IRC message as the session records it: `from_label` is the sender's session name, or `overlord`
/// for overlordd's notices.
fn irc(ts: f64, from_label: &str, message: &str) -> Value {
    json!({
        "type": "custom_message",
        "customType": "irc:incoming",
        "display": true,
        "content": "<irc>\nIncoming IRC message from agent `87701`: …",
        "details": { "id": "x", "from": "87701", "fromLabel": from_label, "message": message },
        "timestamp": stamp(ts),
    })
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
    assert!(body.contains("failed retries in a row: 2"), "{body}");
    assert_eq!(fx.live("AgentA").unwrap().retries, 2);

    let again = fx.pass(t0 + 150.0).await;
    assert!(again.incidents.is_empty());
    assert_eq!(fx.alerts().len(), 1);
}

#[tokio::test]
async fn records_a_recovery_once_and_never_tells_it() {
    let fx = Fixture::new();
    let t0 = t0();
    write_session(&fx.session, &[error_entry(t0 + 30.0, DARKPINE)]);
    fx.pass(t0 + 60.0).await;
    write_session(
        &fx.session,
        &[error_entry(t0 + 30.0, DARKPINE), turn(t0 + 120.0)],
    );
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
    write_session(
        &fx.session,
        &[error_entry(t0 + 30.0, "429 rate limit exceeded")],
    );
    fx.pass(t0 + 60.0).await;
    write_session(&fx.session, &[error_entry(t0 + 90.0, DARKPINE)]);
    let out = fx.pass(t0 + 120.0).await;
    assert_eq!(Fixture::changes(&out), ["changed"]);
    assert_eq!(fx.alerts().len(), 2);
}

#[tokio::test]
async fn names_the_stuck_session_s_own_pane() {
    let fx = Fixture::new();
    fx.run("UPDATE sessions SET pane='w3:p2' WHERE workspace=? AND name='AgentA'");
    write_session(&fx.session, &[error_entry(t0() + 30.0, DARKPINE)]);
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
    write_session(&fx.session, &[error_entry(t0 + 30.0, DARKPINE)]);
    fx.pass(t0 + 60.0).await;
    write_session(
        &fx.session,
        &[error_entry(t0 + 30.0, DARKPINE), turn(t0 + 90.0)],
    );
    fx.pass(t0 + 120.0).await;
    write_session(
        &fx.session,
        &[
            turn(t0 + 90.0),
            error_entry(t0 + 300.0, "429 rate limit exceeded"),
        ],
    );
    fx.pass(t0 + 330.0).await;
    write_session(
        &fx.session,
        &[
            error_entry(t0 + 300.0, "429 rate limit exceeded"),
            turn(t0 + 360.0),
        ],
    );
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
    let keepalive = json!({ "type": "custom", "timestamp": stamp(t0 + 40.0) });
    write_session(
        &fx.session,
        &[turn(t0), error_entry(t0 + 30.0, DARKPINE), keepalive],
    );
    let out = fx.pass(t0 + 60.0).await;
    assert_eq!(Fixture::changes(&out), ["new"]);
    assert_eq!(fx.live("AgentA").unwrap().retries, 1);
}

#[tokio::test]
async fn records_nothing_when_the_notice_is_refused_so_the_next_pass_tells_it_again() {
    let fx = Fixture::new();
    let t0 = t0();
    write_session(&fx.session, &[error_entry(t0 + 30.0, DARKPINE)]);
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

#[tokio::test]
async fn sends_a_due_nudge_from_its_template_within_one_pass_and_not_again_inside_the_window() {
    let fx = Fixture::new().idle_host();
    write_session(&fx.session, &[turn(t0())]);
    let now = t0() + IDLE_NUDGE + 60.0;
    let id = tickets(&fx.db.lock().unwrap(), KEY, now, &Observed::default())
        .unwrap()
        .tickets[0]
        .id
        .clone()
        .unwrap();
    let out = fx.pass(now).await;
    assert_eq!(out.pushed, [format!("nudge {id} a")]);
    assert_eq!(out.summary, format!("pushed: nudge {id} a"));
    assert_eq!(
        fx.told.sent(),
        [(
            "AgentA".to_owned(),
            format!(
                "[a] supervisor nudge: {id} a\nfrom overlord\n\n{id} a: idle 11m. Your next step, or a new ETA."
            )
        )]
    );
    assert!(fx.pass(now + 60.0).await.pushed.is_empty());
}

#[tokio::test]
async fn leaves_a_push_that_failed_to_send_due_and_sends_it_on_the_next_pass() {
    let fx = Fixture::new().idle_host();
    write_session(&fx.session, &[turn(t0())]);
    let now = t0() + IDLE_NUDGE + 60.0;
    fx.told.refuse(Some("rpc AgentA is not running"));
    assert!(fx.pass(now).await.pushed.is_empty());
    fx.told.refuse(None);
    assert_eq!(fx.pass(now + 60.0).await.pushed.len(), 1);
}

#[tokio::test]
async fn tells_only_once_per_change() {
    let fx = Fixture::new();
    write_session(&fx.session, &[error_entry(t0() + 30.0, DARKPINE)]);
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
            "waiting": false,
            "main_wait_s": null,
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
    // A merge never silences the idle nudge: the ticket stays its session's to go on with or close.
    assert_eq!(
        kinds(&ticket_a(
            &fx,
            t0 + 900.0 + IDLE_NUDGE,
            Some(LiveState::Idle)
        )),
        ["nudge-idle"]
    );
}

#[test]
fn once_every_pull_request_merged_the_idle_nudge_names_subject_close_and_an_open_one_keeps_the_plain_nudge()
 {
    let fx = Fixture::new();
    let t0 = t0();
    set_turn(&fx, t0);
    exec(
        &fx,
        "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts) VALUES (?, 'a', 'o/r', 9, 'open', 'branch', 0)",
        &[&KEY],
    );
    exec(
        &fx,
        "INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha, state, ordered_ts, updated_ts)
         VALUES (?1, 1, 'o/r', 'main', 9, 'a', 'AgentA', 'h', 'merged', ?2, ?2)",
        &[&KEY, &t0],
    );
    exec(
        &fx,
        "INSERT INTO merge_event (workspace, slot_no, ts, kind, detail) VALUES (?, 1, ?, 'merged', 'abc')",
        &[&KEY, &t0],
    );
    let done = ticket_a(&fx, t0 + IDLE_NUDGE, Some(LiveState::Idle));
    assert_eq!(kinds(&done), ["nudge-idle"]);
    let text = push_text(&done, DueKind::NudgeIdle);
    assert!(
        text.contains("every pull request of it merged") && text.contains("`subject_close`"),
        "{text}"
    );
    // A second pull request of the ticket, still open: its merge leaves work in flight.
    exec(
        &fx,
        "INSERT INTO task_links (workspace, slug, repo, pr, state, branch, how, seen_ts)
         VALUES (?, 'a', 'o/r', 10, 'open', 'feat/a', 'branch', ?)",
        &[&KEY, &t0],
    );
    let open = ticket_a(&fx, t0 + IDLE_NUDGE, Some(LiveState::Idle));
    assert_eq!(kinds(&open), ["nudge-idle"]);
    assert!(
        push_text(&open, DueKind::NudgeIdle).ends_with("Your next step, or a new ETA."),
        "{}",
        push_text(&open, DueKind::NudgeIdle)
    );
}

#[test]
fn nudges_an_idle_session_once_idle_long_enough_never_while_working_or_its_ready_waits() {
    let fx = Fixture::new();
    let t0 = t0();
    set_turn(&fx, t0);
    assert!(
        ticket_a(&fx, t0 + IDLE_NUDGE - 1.0, Some(LiveState::Idle))
            .due
            .is_empty()
    );
    let due = ticket_a(&fx, t0 + IDLE_NUDGE, Some(LiveState::Idle)).due;
    assert_eq!(
        serde_json::to_value(&due).unwrap(),
        json!([{ "kind": "nudge-idle", "mark": "AgentA" }])
    );
    assert!(
        ticket_a(&fx, t0 + IDLE_NUDGE, Some(LiveState::Working))
            .due
            .is_empty()
    );
    assert!(ticket_a(&fx, t0 + IDLE_NUDGE, None).due.is_empty());
    request(&fx, "abc1234", t0, "");
    assert!(
        ticket_a(&fx, t0 + IDLE_NUDGE, Some(LiveState::Idle))
            .due
            .is_empty()
    );
}

#[test]
fn a_documentalists_idle_ticket_is_never_nudged_toward_a_pull_request() {
    let fx = Fixture::new();
    let t0 = t0();
    set_turn(&fx, t0);
    exec(
        &fx,
        "UPDATE sessions SET profile='documentalist' WHERE workspace=? AND name='AgentA'",
        &[&KEY],
    );
    assert!(
        ticket_a(&fx, t0 + IDLE_NUDGE * 20.0, Some(LiveState::Idle))
            .due
            .is_empty(),
        "it idles while the user reads and answers"
    );
}

#[test]
fn an_open_wait_silences_the_idle_nudge_and_a_release_restarts_its_clock() {
    let fx = Fixture::new();
    let t0 = t0();
    set_turn(&fx, t0);
    exec(
        &fx,
        "INSERT INTO waits (workspace, slug, session, kind, target, declared_ts) VALUES (?, 'a', 'AgentA', 'merged', 'https://github.com/o/r/pull/1', ?)",
        &[&KEY, &t0],
    );
    let held = ticket_a(&fx, t0 + IDLE_NUDGE + 600.0, Some(LiveState::Idle));
    assert!(held.waiting);
    assert!(held.due.is_empty());
    exec(
        &fx,
        "UPDATE waits SET released_ts=? WHERE workspace=?",
        &[&(t0 + 4000.0), &KEY],
    );
    assert!(
        ticket_a(&fx, t0 + 4000.0 + IDLE_NUDGE - 1.0, Some(LiveState::Idle))
            .due
            .is_empty()
    );
    assert_eq!(
        kinds(&ticket_a(
            &fx,
            t0 + 4000.0 + IDLE_NUDGE,
            Some(LiveState::Idle)
        )),
        ["nudge-idle"]
    );
}

/// `AgentA` declares a wait on the main session's answer on ticket `a` at `at`.
fn wait_on_main(fx: &Fixture, at: f64) {
    let main = parse_fact("main", None).unwrap();
    declare_wait(
        &fx.db.lock().unwrap(),
        KEY,
        "a",
        "AgentA",
        &[main],
        at,
        &|_| true,
    )
    .unwrap();
}

#[tokio::test]
async fn a_wait_on_the_main_session_holds_off_idle_nudges_until_the_main_session_messages() {
    let fx = Fixture::new().idle_host();
    let t0 = t0();
    write_session(&fx.session, &[turn(t0)]);
    wait_on_main(&fx, t0 + 1.0);
    // Idle on that wait past the idle nudge: no nudge, and neither another session's message nor the main session's
    // progress note (`?progress`: the answer is still to come) ends it.
    let late = t0 + MAIN_WAIT_REMIND - 60.0;
    let mut progress = irc(t0 + 650.0, "Lead", "on it");
    progress["details"]["progress"] = json!(true);
    let mut entries = vec![
        turn(t0),
        irc(t0 + 600.0, "Bob", "hi"),
        progress,
        turn(t0 + 651.0),
    ];
    write_session(&fx.session, &entries);
    for now in [t0 + IDLE_NUDGE + 60.0, late] {
        assert!(fx.pass(now).await.pushed.is_empty(), "at {now}");
    }
    assert!(ticket_a(&fx, late, Some(LiveState::Idle)).waiting);
    // The main session answers: its message ends the wait, and starts the session's turn by itself.
    let answer = late + 60.0;
    entries.extend([irc(answer, "Lead", "go ahead"), turn(answer + 30.0)]);
    write_session(&fx.session, &entries);
    assert!(fx.pass(answer + 60.0).await.pushed.is_empty());
    let waits = waits_of(&fx.db.lock().unwrap(), KEY, "a").unwrap();
    assert_eq!(waits.len(), 1);
    assert_eq!(waits[0].kind, "main");
    assert_eq!(waits[0].released, iso(Some(answer)));
    assert_eq!(waits[0].woken, iso(Some(answer)));
    assert_eq!(waits[0].evidence.as_deref(), Some("Lead answered"));
    assert!(!ticket_a(&fx, answer + 60.0, Some(LiveState::Idle)).waiting);
    // Idle again long enough, the nudge comes back; nothing told the session its wait ended.
    let id = ticket_a(&fx, answer, None).id.unwrap();
    let out = fx.pass(answer + 30.0 + IDLE_NUDGE).await;
    assert_eq!(out.pushed, [format!("nudge {id} a")]);
    assert_eq!(fx.told.sent().len(), 1);
}

#[tokio::test]
async fn the_users_notice_ends_a_wait_on_the_main_session_and_overlords_own_notices_do_not() {
    let fx = Fixture::new().idle_host();
    let t0 = t0();
    wait_on_main(&fx, t0);
    let mut entries = vec![
        turn(t0),
        irc(t0 + 60.0, "overlord", "[merge] s\nfrom overlord\n\ncalled"),
    ];
    write_session(&fx.session, &entries);
    fx.pass(t0 + 120.0).await;
    assert!(ticket_a(&fx, t0 + 120.0, Some(LiveState::Idle)).waiting);
    entries.push(irc(
        t0 + 180.0,
        "overlord",
        "[a] design\nfrom the user\n\nthe second one",
    ));
    write_session(&fx.session, &entries);
    fx.pass(t0 + 240.0).await;
    let waits = waits_of(&fx.db.lock().unwrap(), KEY, "a").unwrap();
    assert_eq!(waits[0].released, iso(Some(t0 + 180.0)));
    assert_eq!(waits[0].evidence.as_deref(), Some("the user answered"));
}

#[tokio::test]
async fn a_wait_on_the_main_session_reminds_the_main_session_once_past_the_ceiling() {
    let fx = Fixture::new().idle_host();
    let t0 = t0();
    write_session(&fx.session, &[turn(t0)]);
    wait_on_main(&fx, t0);
    assert!(
        fx.pass(t0 + MAIN_WAIT_REMIND - 60.0)
            .await
            .pushed
            .is_empty()
    );
    let id = ticket_a(&fx, t0, None).id.unwrap();
    let out = fx.pass(t0 + MAIN_WAIT_REMIND).await;
    assert_eq!(out.pushed, [format!("blocked {id} a")]);
    let sent = fx.told.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, "Lead");
    assert_eq!(head(&sent[0]), format!("[supervisor] blocked: {id} a"));
    assert_eq!(
        body(&sent[0]),
        format!(
            "{id} a: AgentA has waited 15m on your answer. Answer it (your message ends its wait), or clear its wait."
        )
    );
    assert!(
        fx.pass(t0 + MAIN_WAIT_REMIND + 3600.0)
            .await
            .pushed
            .is_empty()
    );
    assert!(ticket_a(&fx, t0 + 2.0 * MAIN_WAIT_REMIND, Some(LiveState::Idle)).waiting);
}

#[test]
fn holds_one_nudge_per_session_per_window_and_escalates_after_two_ignored_ones_until_the_session_moves()
 {
    let fx = Fixture::new();
    let idle = Some(LiveState::Idle);
    let t0 = t0();
    set_turn(&fx, t0);
    let first = t0 + IDLE_NUDGE;
    pushed(&fx, "nudge", "AgentA", first);
    assert!(
        ticket_a(&fx, first + NUDGE_WINDOW - 1.0, idle)
            .due
            .is_empty()
    );
    assert_eq!(
        kinds(&ticket_a(&fx, first + NUDGE_WINDOW, idle)),
        ["nudge-idle"]
    );
    pushed(&fx, "nudge", "AgentA", first + NUDGE_WINDOW);
    let later = first + 2.0 * NUDGE_WINDOW;
    let escalate = ticket_a(&fx, later, idle).due;
    assert_eq!(escalate.len(), 1);
    assert_eq!(escalate[0].kind.as_str(), "escalate");
    assert_eq!(
        escalate[0].mark,
        format!("AgentA@{}", iso(Some(t0)).unwrap())
    );
    pushed(&fx, "escalate", &escalate[0].mark, later);
    assert!(ticket_a(&fx, later + 60.0, idle).due.is_empty());
    // A turn after the nudges: none of them is ignored any more, and the next nudge waits for a new idle stretch.
    set_turn(&fx, later + 120.0);
    assert_eq!(ticket_a(&fx, later + 180.0, idle).nudges.ignored, 0);
    assert_eq!(
        kinds(&ticket_a(&fx, later + 120.0 + IDLE_NUDGE, idle)),
        ["nudge-idle"]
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

/// Reviews are exempt from the supervisor's waits: a ready slot is never stuck while its review is queued or under way,
/// however long it takes, and the verdict is progress the stuck window counts from.
#[test]
fn a_ready_is_never_stuck_while_its_review_runs_and_its_verdict_restarts_the_window() {
    let fx = Fixture::new();
    let t0 = t0();
    auto_merge(&fx, "yes");
    request(&fx, "abc1234", t0, "");
    let review = |state: &str, closed: Option<f64>| {
        exec(
            &fx,
            "DELETE FROM review_requests WHERE workspace=?",
            &[&KEY],
        );
        exec(
            &fx,
            "INSERT INTO review_requests (workspace, kind, slug, repo, pr, sha, author, seq, state, subject, body,
                                          created_ts, closed_ts)
             VALUES (?, 'merge', 'a', 'o/r', 9, 'abc1234', 'AgentA', 1, ?, '', '', ?, ?)",
            &[&KEY, &state, &t0, &closed],
        );
    };
    for state in ["waiting", "assigned"] {
        review(state, None);
        assert!(
            ticket_a(&fx, t0 + 3.0 * STUCK, None).due.is_empty(),
            "a {state} review holds no stuck notice"
        );
    }
    // The verdict came at t0 + 2 windows: the slot is stuck one window after it, not one after it went ready.
    let verdict = t0 + 2.0 * STUCK;
    review("closed", Some(verdict));
    assert!(ticket_a(&fx, verdict + STUCK - 1.0, None).due.is_empty());
    assert_eq!(kinds(&ticket_a(&fx, verdict + STUCK, None)), ["stuck"]);
}

#[tokio::test]
async fn stays_quiet_on_a_ticket_that_progresses_and_names_what_holds_a_ticket_that_stopped() {
    let fx = Fixture::new();
    let t0 = t0();
    auto_merge(&fx, "yes");
    request(&fx, "abc1234", t0, "review: pending (Rev)");
    // A rewrite of the row is no progress. A call or a review asked is.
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
    progress(t0 + STUCK - 600.0, "reviewer");
    progress(t0 + STUCK - 60.0, "review-asked");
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
                "[supervisor] stuck: {id} a\nfrom overlord\n\n{id} a: READY abc1234, no progress for 16m: its merge slot is ready (review: pending (Rev))."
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
fn a_declared_wait_counts_as_waiting_and_a_check_still_running_holds_the_nudge_back() {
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
    wait_on_main(&fx, t0 + 60.0);
    assert_eq!(
        ci_red_kinds(&ticket_a(&fx, late, Some(LiveState::Working))),
        ["ci-red-nudge"],
        "a session waiting on an answer is not working on the red head"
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
async fn sends_nothing_before_it_is_due_sends_and_records_it_once_due_then_not_again_inside_the_window()
 {
    let fx = Fixture::new();
    let t0 = t0();
    set_turn(&fx, t0);
    assert!(send(&fx, t0 + 60.0).await.is_empty());
    let out = send(&fx, t0 + IDLE_NUDGE).await;
    let id = ticket_a(&fx, t0, None).id;
    assert_eq!(
        serde_json::to_value(&out).unwrap(),
        json!([{
            "at": iso(Some(t0 + IDLE_NUDGE)),
            "id": id,
            "kind": "nudge",
            "mark": "AgentA",
            "slug": "a",
            "text": format!("{} a: idle 10m. Your next step, or a new ETA.", id.clone().unwrap()),
            "to": "AgentA",
        }])
    );
    let sent = fx.told.sent();
    assert_eq!(sent[0].0, "AgentA");
    assert_eq!(
        sent[0].1.lines().take(2).collect::<Vec<_>>(),
        [
            format!("[a] supervisor nudge: {} a", id.unwrap()),
            "from overlord".to_owned()
        ]
    );
    let stored: (String, String) = fx
        .db
        .lock()
        .unwrap()
        .conn()
        .query_row(
            "SELECT kind, session FROM supervisor_pushes WHERE workspace=?",
            [KEY],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(stored, ("nudge".to_owned(), "AgentA".to_owned()));
    assert!(send(&fx, t0 + IDLE_NUDGE + 60.0).await.is_empty());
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

#[tokio::test]
async fn nudges_a_session_idle_on_two_tickets_once_not_once_per_ticket() {
    let fx = Fixture::new();
    let t0 = t0();
    ticket(&fx.db.lock().unwrap(), "b", "AgentA", t0);
    set_turn(&fx, t0);
    let slugs: Vec<String> = send(&fx, t0 + IDLE_NUDGE)
        .await
        .into_iter()
        .map(|p| p.slug)
        .collect();
    assert_eq!(slugs, ["a"]);
    assert!(send(&fx, t0 + IDLE_NUDGE + 60.0).await.is_empty());
}

/// The pushes' `[tag] subject` lines, in send order.
fn push_heads(fx: &Fixture) -> Vec<String> {
    fx.told.sent().iter().map(|n| head(n).to_owned()).collect()
}

#[tokio::test]
async fn a_push_sent_but_not_recorded_goes_out_again() {
    // An idle nudge, then a stuck tell: each send lands, then its record fails once, so it is still due next pass.
    for (tell, prefix) in [
        (false, "[a] supervisor nudge: "),
        (true, "[supervisor] stuck: "),
    ] {
        let fx = Fixture::new();
        let t0 = t0();
        let now = if tell {
            auto_merge(&fx, "yes");
            exec(
                &fx,
                "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts) VALUES (?, 'a', 'o/r', 9, 'open', 'branch', 0)",
                &[&KEY],
            );
            request(&fx, "abc1234", t0, "");
            t0 + STUCK
        } else {
            set_turn(&fx, t0);
            t0 + IDLE_NUDGE
        };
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
        assert_eq!(all[first.len()..], first[..], "{prefix}");
        assert!(first.iter().any(|t| t.starts_with(prefix)), "{first:?}");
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
        let (_, run) = supervisor_handlers(Arc::new(FakeHost::down())).remove(0);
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
            Profile::Reviewer,
            Some("1"),
            &NewSession {
                name: "Rex",
                profile: Some(Profile::Reviewer),
                instance: Some("1"),
                model: Some("m-rex"),
                pane: Some("p-rex"),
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
        got.contains(&("Rex", "reviewer", Some("m-rex"), Some("p-rex"))),
        "{got:?}"
    );
}
