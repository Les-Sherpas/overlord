//! The sweeper: its schedule, the tick that hands it notes (skip while a run goes, abort past the cap, per-note recheck
//! backoff, never a kind 3 note), the close on verified evidence, and the one broadcast that tells the others.

use std::sync::{Arc, Mutex};

use overlord_core::jobs::{JobName, job_spec};
use overlord_core::levels::Level;
use overlord_db::{Db, testdb};

use crate::cron::trigger::trigger;
use crate::notice::RecordingNotify;
use crate::pins::{KeepKind, PinInput, PinView, Store, Until};
use crate::rpc::fake::{FakeHost, FakeRpc};
use crate::sweeper::checks::{Outcome, last_of, recent_runs};
use crate::sweeper::pass::{PassDeps, sweeper_pass, sweeper_seed};

const KEY: &str = "/test/sweep";
const T0: f64 = 1_800_000_000.0;

struct World {
    db: Mutex<Db>,
    rpc: Arc<Mutex<FakeRpc>>,
    host: FakeHost,
    notify: RecordingNotify,
}

fn session(db: &Db, name: &str, profile: &str, main: bool) {
    db.conn()
        .execute(
            "INSERT INTO sessions (workspace, name, profile, main, pane, created_ts) VALUES (?, ?, ?, ?, ?, ?)",
            rusqlite::params![KEY, name, profile, main, format!("p-{name}"), T0],
        )
        .unwrap();
}

fn open_ticket(db: &Db, slug: &str, holder: &str) {
    db.conn()
        .execute(
            "INSERT INTO subjects (workspace, slug, title, created_ts, session) VALUES (?, ?, ?, ?, ?)",
            rusqlite::params![KEY, slug, slug, T0, holder],
        )
        .unwrap();
}

fn world() -> World {
    let db = testdb();
    db.conn()
        .execute(
            "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES (?1, ?2, ?3)",
            rusqlite::params![KEY, T0, T0],
        )
        .unwrap();
    session(&db, "Lead", "lead", true);
    session(&db, "Sweep", "sweeper", false);
    let rpc = Arc::new(Mutex::new(FakeRpc::new()));
    rpc.lock().unwrap().child("Sweep");
    World {
        db: Mutex::new(db),
        host: FakeHost::of(Arc::clone(&rpc)),
        rpc,
        notify: RecordingNotify::default(),
    }
}

impl World {
    fn note(&self, title: &str, kind: Option<KeepKind>) -> PinView {
        let db = self.db.lock().unwrap();
        Store::new(&db, KEY)
            .add_kept(
                T0,
                &PinInput {
                    title: title.into(),
                    text: String::new(),
                    links: Vec::new(),
                    cmd: None,
                    level: Level::High,
                    until: Some(Until::Pr {
                        repo: "o/r".into(),
                        number: 12,
                    }),
                    expires_in: None,
                    doc: None,
                },
                kind,
            )
            .unwrap()
    }

    async fn tick(&self, now: f64) -> crate::sweeper::checks::Run {
        sweeper_pass(&PassDeps {
            db: &self.db,
            key: KEY,
            now,
            notify: &self.notify,
            rpc: &self.host,
        })
        .await
        .unwrap()
    }

    fn sent(&self) -> Vec<(String, String)> {
        self.notify.sent.lock().unwrap().clone()
    }

    fn set_settled(&self, name: &str, settled: bool) {
        self.rpc
            .lock()
            .unwrap()
            .sessions
            .get_mut(name)
            .unwrap()
            .settled = Some(settled);
    }
}

#[test]
fn the_sweeper_runs_every_five_minutes_by_default() {
    let seed = sweeper_seed();
    assert_eq!(
        (seed.name.as_str(), seed.action.as_str()),
        ("sweeper-pass", "sweeper.pass")
    );
    let t = trigger(&seed.schedule).unwrap();
    let first = t.next_epoch(T0, None).unwrap();
    let second = t.next_epoch(first + 1.0, None).unwrap();
    assert!((second - first - 300.0).abs() < 1.0, "{}", second - first);
    assert_eq!(job_spec(JobName::Sweeper).cron, "sweeper-pass");
}

#[tokio::test]
async fn no_open_note_skips_the_run_and_a_repeated_skip_writes_one_record() {
    let w = world();
    let run = w.tick(T0).await;
    assert_eq!(
        (run.outcome, run.detail.as_str()),
        (Outcome::Skipped, "no open notes")
    );
    w.tick(T0 + 300.0).await;
    let db = w.db.lock().unwrap();
    assert_eq!(recent_runs(&db, KEY, 10).unwrap().len(), 1);
    assert_eq!(w.sent().len(), 0);
}

#[tokio::test]
async fn a_tick_while_a_run_is_going_is_skipped_and_one_past_the_cap_is_aborted() {
    let w = world();
    let pin = w.note("Sign in to Slack", Some(KeepKind::UserOnly));
    assert_eq!(w.tick(T0).await.outcome, Outcome::Sent);
    w.set_settled("Sweep", false);
    let run = w.tick(T0 + 300.0).await;
    assert_eq!(
        (run.outcome, run.detail.as_str()),
        (Outcome::Skipped, "the previous run is still going")
    );
    assert_eq!(w.sent().len(), 1, "no second hand-over while one runs");
    // Past the 10-minute cap the run is aborted.
    let run = w.tick(T0 + 700.0).await;
    assert_eq!(run.outcome, Outcome::Aborted);
    assert!(
        w.rpc
            .lock()
            .unwrap()
            .calls
            .contains(&"abort Sweep".to_owned())
    );
    assert!(
        w.db.lock()
            .unwrap()
            .conn()
            .query_row(
                "SELECT done_ts IS NULL FROM pins WHERE id=?",
                [&pin.id],
                |r| r.get::<_, bool>(0)
            )
            .unwrap()
    );
}

#[tokio::test]
async fn an_unchanged_note_is_not_handed_over_again_within_its_recheck_time_and_a_changed_one_is() {
    let w = world();
    let pin = w.note("Sign in to Slack", Some(KeepKind::UserOnly));
    assert_eq!(w.tick(T0).await.outcome, Outcome::Sent);
    let run = w.tick(T0 + 300.0).await;
    assert_eq!(run.outcome, Outcome::Skipped, "{run:?}");
    assert_eq!(w.sent().len(), 1);
    // Rewritten: a new question.
    {
        let db = w.db.lock().unwrap();
        Store::new(&db, KEY)
            .edit(
                &pin.id,
                T0 + 400.0,
                &crate::pins::PinChange {
                    text: Some("- now with the new workspace".into()),
                    ..Default::default()
                },
            )
            .unwrap();
    }
    assert_eq!(w.tick(T0 + 600.0).await.outcome, Outcome::Sent);
    assert_eq!(w.sent().len(), 2);
    // Unchanged again, but 15 minutes on: due.
    assert_eq!(w.tick(T0 + 600.0 + 900.0).await.outcome, Outcome::Sent);
    assert_eq!(w.sent().len(), 3);
}

#[tokio::test]
async fn an_irreversible_note_and_one_that_reads_as_waiting_on_the_user_are_never_handed_over_nor_closed()
 {
    let w = world();
    let marked = w.note("Deploy the API", Some(KeepKind::Irreversible));
    let worded = w.note("Waiting on you: release 1.4", None);
    let unclassed = w.note("Rotate the staging token", None);
    let decided = w.note("Retired two sessions", Some(KeepKind::Decision));
    let run = w.tick(T0).await;
    assert_eq!(run.outcome, Outcome::Skipped, "{run:?}");
    assert_eq!(w.sent().len(), 0);
    let db = w.db.lock().unwrap();
    let pins = Store::new(&db, KEY);
    for pin in [&marked, &worded, &decided, &unclassed] {
        let e = pins
            .resolve(&pin.id, T0 + 1.0, "Sweep", "gh pr view 12 says MERGED")
            .unwrap_err();
        assert!(e.is_refusal(), "{pin:?}: {e:?}");
    }
    assert_eq!(pins.list(false).unwrap().len(), 4);
}

#[test]
fn the_sweeper_brief_pins_the_refusal_rule_for_unclassed_and_irreversible_notes() {
    let brief = include_str!("../../templates/sweeper.toml")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for rule in [
        "Kind `kind not set` (unclassed)",
        "leave it alone and write nothing",
        "ALL hold",
        "it states a checkable end condition",
        "you verified that condition yourself in this run",
        "(never `irreversible`:",
    ] {
        assert!(brief.contains(rule), "sweeper brief lost: {rule}");
    }
}

#[tokio::test]
async fn a_note_closes_only_with_evidence_which_the_note_records() {
    let w = world();
    let pin = w.note("Sign in to Slack", Some(KeepKind::UserOnly));
    let db = w.db.lock().unwrap();
    let pins = Store::new(&db, KEY);
    let e = pins.resolve(&pin.id, T0 + 1.0, "Sweep", "   ").unwrap_err();
    assert!(
        e.message().contains("--evidence is required"),
        "{}",
        e.message()
    );
    assert_eq!(pins.list(false).unwrap().len(), 1);
    let done = pins
        .resolve(
            &pin.id,
            T0 + 2.0,
            "Sweep",
            "`overlord mcp-auth status` lists no expired login",
        )
        .unwrap();
    assert_eq!(done.resolved_by.as_deref(), Some("Sweep"));
    assert_eq!(
        done.evidence.as_deref(),
        Some("`overlord mcp-auth status` lists no expired login")
    );
    assert!(done.done.is_some());
    assert!(pins.resolve(&pin.id, T0 + 3.0, "Sweep", "again").is_err());
}

#[tokio::test]
async fn the_notes_that_ended_lately_are_listed_newest_first_with_why_until_reopened() {
    let w = world();
    let swept = w.note("Sign in to Slack", Some(KeepKind::UserOnly));
    let by_user = w.note("Pick a name", Some(KeepKind::Decision));
    let old = w.note("Old sign in", Some(KeepKind::UserOnly));
    let db = w.db.lock().unwrap();
    let pins = Store::new(&db, KEY);
    pins.resolve(&old.id, T0 + 1.0, "Sweep", "long ago")
        .unwrap();
    pins.resolve(&swept.id, T0 + 90_000.0, "Sweep", "login is live")
        .unwrap();
    pins.done(&by_user.id, T0 + 90_001.0).unwrap();
    let now = T0 + 90_002.0;
    let why = |now: f64| -> Vec<(String, &'static str, Option<String>)> {
        pins.ended_since(now, 86_400.0, 10)
            .unwrap()
            .into_iter()
            .map(|e| (e.pin.id, e.ended.as_str(), e.pin.evidence))
            .collect()
    };
    assert_eq!(
        why(now),
        [
            (by_user.id.clone(), "done", None),
            (swept.id.clone(), "swept", Some("login is live".to_owned())),
        ]
    );
    assert_eq!(pins.ended_since(now, 86_400.0, 0).unwrap().len(), 0);
    pins.undone(&swept.id, now).unwrap();
    assert_eq!(why(now), [(by_user.id.clone(), "done", None)]);
    pins.done(&swept.id, now + 1.0).unwrap();
    assert_eq!(
        why(now + 1.0)[0],
        (swept.id, "done", None),
        "a note the user closed after a reopening is the user's"
    );
}

#[tokio::test]
async fn a_resolved_note_is_told_once_to_the_lead_and_the_workers_it_concerns_but_never_an_idle_spare()
 {
    let w = world();
    {
        let db = w.db.lock().unwrap();
        session(&db, "Busy", "worker", false);
        session(&db, "Blocked", "worker", false);
        session(&db, "Spare", "worker", false);
        session(&db, "Other", "worker", false);
        open_ticket(&db, "slack-sync", "Busy");
        open_ticket(&db, "unrelated", "Other");
        open_ticket(&db, "blocked-on-it", "Blocked");
    }
    let pin = {
        let db = w.db.lock().unwrap();
        Store::new(&db, KEY)
            .add_kept(
                T0,
                &PinInput {
                    title: "Slack sign-in for slack-sync; Spare named too".into(),
                    text: "blocked-on-it waits for it".into(),
                    links: Vec::new(),
                    cmd: None,
                    level: Level::High,
                    until: None,
                    expires_in: Some(86_400),
                    doc: None,
                },
                Some(KeepKind::UserOnly),
            )
            .unwrap()
    };
    // The sweeper closes it in its run.
    {
        let db = w.db.lock().unwrap();
        Store::new(&db, KEY)
            .resolve(
                &pin.id,
                T0 + 10.0,
                "Sweep",
                "the sign-in completed: slack status reads ok",
            )
            .unwrap();
    }
    w.tick(T0 + 300.0).await;
    let mut to: Vec<String> = w.sent().into_iter().map(|(who, _)| who).collect();
    to.sort();
    assert_eq!(to, ["Blocked", "Busy", "Lead"], "{:?}", w.sent());
    let text = &w.sent()[0].1;
    assert!(
        text.contains("Slack sign-in") && text.contains("slack status reads ok"),
        "{text}"
    );
    // The header's `[sweeper]` tag aside, the message is at most 30 words (rule `quiet`).
    let subject = text
        .lines()
        .next()
        .unwrap()
        .trim_start_matches("[sweeper] ");
    assert!(subject.split_whitespace().count() <= 30, "{text}");
    // Told once: the next tick sends nothing more.
    w.tick(T0 + 600.0).await;
    assert_eq!(w.sent().len(), 3);
    let db = w.db.lock().unwrap();
    assert!(
        Store::new(&db, KEY).resolved_untold().unwrap().is_empty(),
        "a told note stays told"
    );
}

#[tokio::test]
async fn a_resolved_note_on_an_unassigned_ticket_is_told_to_the_lead_and_does_not_stop_the_others()
{
    let w = world();
    {
        let db = w.db.lock().unwrap();
        session(&db, "Busy", "worker", false);
        open_ticket(&db, "slack-sync", "Busy");
        db.conn()
            .execute(
                "INSERT INTO subjects (workspace, slug, title, created_ts, session) VALUES (?, ?, ?, ?, NULL)",
                rusqlite::params![KEY, "nobody-yet", "nobody-yet", T0],
            )
            .unwrap();
    }
    let resolve = |title: &str, until: Until| {
        let db = w.db.lock().unwrap();
        let store = Store::new(&db, KEY);
        let pin = store
            .add_kept(
                T0,
                &PinInput {
                    title: title.into(),
                    text: String::new(),
                    links: Vec::new(),
                    cmd: None,
                    level: Level::High,
                    until: Some(until),
                    expires_in: None,
                    doc: None,
                },
                Some(KeepKind::UserOnly),
            )
            .unwrap();
        store
            .resolve(&pin.id, T0 + 10.0, "Sweep", "verified done")
            .unwrap();
    };
    resolve("Unassigned work", Until::Ticket("nobody-yet".into()));
    resolve("Assigned work", Until::Ticket("slack-sync".into()));
    w.tick(T0 + 300.0).await;
    let mut to: Vec<String> = w.sent().into_iter().map(|(who, _)| who).collect();
    to.sort();
    assert_eq!(to, ["Busy", "Lead"], "{:?}", w.sent());
}

#[tokio::test]
async fn a_failure_to_hand_notes_over_pins_one_note_an_hour_at_most() {
    let w = world();
    w.note("Sign in to Slack", Some(KeepKind::UserOnly));
    *w.notify.refuse.lock().unwrap() = Some("the session is stopped".into());
    assert_eq!(w.tick(T0).await.outcome, Outcome::Error);
    let titles = |w: &World| {
        let db = w.db.lock().unwrap();
        Store::new(&db, KEY)
            .list(false)
            .unwrap()
            .into_iter()
            .filter(|p| p.source.as_deref() == Some("sweeper"))
            .count()
    };
    assert_eq!(titles(&w), 1);
    // A second failure within the hour raises nothing more; the one pin stands.
    assert_eq!(w.tick(T0 + 300.0).await.outcome, Outcome::Error);
    assert_eq!(titles(&w), 1);
    let db = w.db.lock().unwrap();
    assert_eq!(last_of(&db, KEY, Outcome::Error).unwrap(), Some(T0 + 300.0));
}
