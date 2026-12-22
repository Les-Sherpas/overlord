//! The light ticket store (layer 10): the TS subjects and asks cases under the design's ticket
//! model, plus the notices, the close seam, `renderTable` and `waitsOf`.
//!
//! Left out of `subjects.test.ts`: the state machine ("is assigned … else queued", "records each change", "a status-only
//! update", "assigned needs a session", "lists open first" by state), `after` and its release, the claim and the step,
//! `onDone` on the first move into done (its seam is `TicketHooks`, tested here), "merged is final" (a closed ticket
//! never reopens at all: the close cases), and the progress/status cells of the table. The `sessions` describe is in
//! `tests/it/store.rs`. Left out of `asks.test.ts`: the coordinator recipient (no coordinator).

use std::sync::{Arc, Mutex};

use crate::future::BoxFuture;
use crate::rpc::fake::FakeHost;
use crate::store::asks::{
    Ask, AskState, add_ask, ask_of, gone_asks, keep_ask, pending_asks, settle_ask, withdraw_ask,
};
use crate::store::notes::{add_note, notes_of};
use crate::store::sessions::{NewSession, add_worker, retire_worker};
use crate::store::tickets::{self, Closed, NewTicket, close, is_head, open_of_session, record_of};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::swarm::Swarm;
use crate::swarm::table::render_table;
use crate::swarm::tickets::{CloseHook, TicketHooks};
use overlord_core::levels::Level;
use overlord_core::{Env, Error, FixedClock};
use overlord_db::{Db, testdb};
use serde_json::json;

const KEY: &str = "/test/workspace";
const OTHER: &str = "/test/other";
const T0: f64 = 1_800_000_000.0;

fn workspace(db: &Db, key: &str) {
    init_workspace(
        db,
        key,
        "Lead",
        T0,
        &WorkspaceFields {
            pane: Some("p0"),
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
}

/// Lead (pane p0), Ann (p1) and Bob (p2).
fn base_db() -> Db {
    let db = testdb();
    workspace(&db, KEY);
    for (name, pane) in [("Ann", "p1"), ("Bob", "p2")] {
        add_worker(
            &db,
            KEY,
            NewSession {
                name,
                pane: Some(pane),
                ..NewSession::default()
            },
            T0,
        )
        .unwrap();
    }
    db
}

fn add(db: &Db, slug: &str, session: Option<&str>, at: f64) -> tickets::Ticket {
    tickets::add(
        db,
        KEY,
        &NewTicket {
            slug,
            title: "T",
            session,
            ..NewTicket::default()
        },
        at,
    )
    .unwrap()
}

fn refusal<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    let e = result.unwrap_err();
    assert!(e.is_refusal(), "{e:?}");
    e.message().to_owned()
}

fn slugs(list: &[tickets::Ticket]) -> Vec<&str> {
    list.iter().map(|t| t.slug.as_str()).collect()
}

#[test]
fn add_prints_the_light_ticket_in_its_key_order() {
    let db = base_db();
    let t = add(&db, "s1", Some("Ann"), T0);
    let printed = serde_json::to_value(&t).unwrap();
    let keys: Vec<&str> = printed
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        [
            "slug", "id", "title", "body", "session", "pane", "home", "tab", "level", "repo",
            "worktree", "branch", "created", "closed", "project", "follows"
        ]
    );
    assert_eq!(
        (t.session.as_deref(), t.pane.as_deref(), t.level, t.closed),
        (Some("Ann"), Some("p1"), Level::None, None)
    );
    assert_eq!(t.created.as_deref(), Some("2027-01-15T08:00:00Z"));
}

#[test]
fn add_refuses_a_duplicate_slug_an_unknown_or_retired_session_and_an_unknown_workspace() {
    let db = base_db();
    add(&db, "s1", None, T0);
    let dup = NewTicket {
        slug: "s1",
        ..NewTicket::default()
    };
    assert_eq!(
        refusal(tickets::add(&db, KEY, &dup, T0)),
        "subject 's1' already exists in workspace '/test/workspace'"
    );
    let ghost = NewTicket {
        slug: "s2",
        session: Some("Ghost"),
        ..NewTicket::default()
    };
    assert_eq!(
        refusal(tickets::add(&db, KEY, &ghost, T0)),
        "no session 'Ghost' in workspace '/test/workspace'"
    );
    retire_worker(&db, KEY, "Bob", T0, false).unwrap();
    let retired = NewTicket {
        slug: "s3",
        session: Some("Bob"),
        ..NewTicket::default()
    };
    assert_eq!(
        refusal(tickets::add(&db, KEY, &retired, T0)),
        "session 'Bob' is retired"
    );
    assert!(refusal(tickets::add(&db, "/nowhere", &dup, T0)).contains("/nowhere"));
}

#[test]
fn tickets_take_the_workspaces_next_id_shared_with_todos() {
    let db = base_db();
    let a = add(&db, "a", None, T0);
    let b = add(&db, "b", None, T0);
    assert_eq!((a.id.as_deref(), b.id.as_deref()), (Some("B"), Some("C")));
}

#[test]
fn a_sessions_queue_is_its_open_tickets_oldest_first_then_by_slug() {
    let db = base_db();
    add(&db, "c", Some("Ann"), T0 + 30.0);
    add(&db, "b", Some("Ann"), T0 + 10.0);
    add(&db, "a", Some("Ann"), T0 + 10.0);
    add(&db, "z", Some("Bob"), T0);
    assert_eq!(
        slugs(&open_of_session(&db, KEY, "Ann").unwrap()),
        ["a", "b", "c"]
    );
    assert!(is_head(&db, KEY, "a").unwrap());
    assert!(!is_head(&db, KEY, "b").unwrap());
    let first = close(&db, KEY, "a", "Lead", "closed by Lead", T0 + 40.0).unwrap();
    assert!(first.was_head);
    assert_eq!(first.ticket.closed.as_deref(), Some("2027-01-15T08:00:40Z"));
    assert!(is_head(&db, KEY, "b").unwrap());
    let later = close(&db, KEY, "c", "Ann", "closed by Ann", T0 + 50.0).unwrap();
    assert!(!later.was_head);
    assert_eq!(slugs(&open_of_session(&db, KEY, "Ann").unwrap()), ["b"]);
    // An unheld ticket is nobody's head.
    add(&db, "free", None, T0);
    assert!(
        !close(&db, KEY, "free", "Lead", "closed by Lead", T0)
            .unwrap()
            .was_head
    );
}

#[test]
fn a_closed_ticket_is_never_reopened_nor_moved() {
    let db = base_db();
    add(&db, "s1", Some("Ann"), T0);
    close(&db, KEY, "s1", "Lead", "closed by Lead", T0 + 5.0).unwrap();
    assert_eq!(
        refusal(close(&db, KEY, "s1", "Lead", "again", T0 + 6.0)),
        "s1 is already closed: a closed ticket never reopens; dispatch a new one"
    );
    let moved = "s1 is closed: a closed ticket never reopens; dispatch a new one";
    assert_eq!(refusal(tickets::assign(&db, KEY, "s1", "Bob", T0)), moved);
    assert_eq!(refusal(tickets::unassign(&db, KEY, "s1", T0)), moved);
    assert_eq!(record_of(&db, KEY, "s1").unwrap().closed_ts, Some(T0 + 5.0));
    assert_eq!(
        refusal(close(&db, KEY, "nope", "Lead", "x", T0)),
        "no subject 'nope' in workspace '/test/workspace'"
    );
}

#[test]
fn assign_and_unassign_move_only_the_session() {
    let db = base_db();
    add(&db, "s1", None, T0);
    let t = tickets::assign(&db, KEY, "s1", "Ann", T0).unwrap().ticket;
    assert_eq!(t.session.as_deref(), Some("Ann"));
    let t = tickets::assign(&db, KEY, "s1", "Bob", T0).unwrap().ticket;
    assert_eq!(t.session.as_deref(), Some("Bob"));
    let t = tickets::unassign(&db, KEY, "s1", T0).unwrap();
    assert_eq!((t.session, t.closed), (None, None));
    assert_eq!(
        refusal(tickets::assign(&db, KEY, "s1", "Ghost", T0)),
        "no session 'Ghost' in workspace '/test/workspace'"
    );
}

#[test]
fn a_ticket_starts_when_it_becomes_its_sessions_head() {
    let db = base_db();
    add(&db, "head", Some("Ann"), T0);
    add(&db, "queued", Some("Ann"), T0 + 1.0);
    add(&db, "loose", None, T0 + 2.0);
    let started = |slug: &str| record_of(&db, KEY, slug).unwrap().started();
    assert_eq!(started("head"), T0, "the head since its creation");
    assert_eq!(started("queued"), T0 + 1.0);
    // Behind a head, an assign does not start it; a head it becomes does.
    tickets::assign(&db, KEY, "loose", "Ann", T0 + 10.0).unwrap();
    assert_eq!(started("loose"), T0 + 2.0);
    tickets::assign(&db, KEY, "loose", "Bob", T0 + 20.0).unwrap();
    assert_eq!(started("loose"), T0 + 20.0);
    // The head closed or handed back: the next one starts then.
    close(&db, KEY, "head", "Lead", "closed by Lead", T0 + 30.0).unwrap();
    assert_eq!(started("queued"), T0 + 30.0);
    tickets::unassign(&db, KEY, "loose", T0 + 40.0).unwrap();
    add(&db, "next", Some("Ann"), T0 + 41.0);
    tickets::unassign(&db, KEY, "queued", T0 + 50.0).unwrap();
    assert_eq!(started("next"), T0 + 50.0);
    // A ticket behind the head leaving moves no start.
    add(&db, "last", Some("Ann"), T0 + 51.0);
    tickets::remove_deallocating(&db, KEY, "last", T0 + 60.0).unwrap();
    assert_eq!(started("next"), T0 + 50.0);
}

#[test]
fn a_slug_deleted_and_reused_starts_its_history_afresh_on_either_delete() {
    let db = base_db();
    let entries = |slug: &str| -> Vec<(String, f64)> {
        db.conn()
            .prepare("SELECT kind, ts FROM ticket_history WHERE workspace=? AND slug=? ORDER BY ts")
            .unwrap()
            .query_map([KEY, slug], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    for (at, delete) in [(T0, "remove_deallocating"), (T0 + 1000.0, "remove")] {
        add(&db, "reused", None, at);
        close(&db, KEY, "reused", "Lead", "closed by Lead", at + 10.0).unwrap();
        assert_eq!(entries("reused").len(), 2, "created and closed");
        if delete == "remove" {
            tickets::remove(&db, KEY, "reused").unwrap();
        } else {
            tickets::remove_deallocating(&db, KEY, "reused", at + 20.0).unwrap();
        }
        assert!(entries("reused").is_empty(), "{delete} left history behind");
    }
    // The slug made again: its own "created" stands, nothing of the deleted ones.
    add(&db, "reused", None, T0 + 5000.0);
    assert_eq!(entries("reused"), vec![("created".to_owned(), T0 + 5000.0)]);
}

/// A deleted ticket takes every row that names its slug with it, so a slug made again starts empty: a note, a wait, a
/// slot or a link of the deleted ticket would otherwise read as the new one's.
#[test]
fn a_deleted_ticket_takes_the_rows_that_name_its_slug_with_it() {
    let db = base_db();
    add(&db, "reused", Some("Ann"), T0);
    close(&db, KEY, "reused", "Lead", "x", T0 + 1.0).unwrap();
    db.conn()
        .execute_batch(
            "INSERT INTO subject_notes (workspace, slug, session, text, ts) VALUES ('/test/workspace', 'reused', 'Ann', 'old note', 1);
             INSERT INTO subject_alerts (workspace, slug, kind, since_ts, detail, opened_ts) VALUES ('/test/workspace', 'reused', 'stall', 1, '', 1);
             INSERT INTO idle_watches (workspace, session, slug) VALUES ('/test/workspace', 'Ann', 'reused');
             INSERT INTO blockers (workspace, slug, kind, name, prose, raised_by, raised_ts) VALUES ('/test/workspace', 'reused', 'parked', 'parked', 'x', 'Ann', 1);
             INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts) VALUES ('/test/workspace', 'reused', 'o/r', 1, 'open', 'branch', 1);
             INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, state, ordered_ts, updated_ts)
               VALUES ('/test/workspace', 1, 'o/r', 'main', 'reused', 'Ann', 'ordered', 1, 1);",
        )
        .unwrap();
    let rows = |table: &str| -> i64 {
        db.conn()
            .query_row(
                &format!("SELECT count(*) FROM {table} WHERE slug='reused'"),
                [],
                |r| r.get(0),
            )
            .unwrap()
    };
    for table in [
        "subject_notes",
        "subject_alerts",
        "idle_watches",
        "blockers",
        "task_links",
        "merge_slot",
    ] {
        assert_eq!(rows(table), 1, "{table} before the delete");
    }
    tickets::remove(&db, KEY, "reused").unwrap();
    for table in [
        "subject_notes",
        "subject_alerts",
        "idle_watches",
        "blockers",
        "task_links",
        "merge_slot",
    ] {
        assert_eq!(rows(table), 0, "{table} after the delete");
    }
}

#[test]
fn list_is_open_oldest_first_then_closed_by_close() {
    let db = base_db();
    add(&db, "late", None, T0 + 20.0);
    add(&db, "early", None, T0 + 10.0);
    add(&db, "done2", None, T0);
    add(&db, "done1", None, T0 + 1.0);
    close(&db, KEY, "done2", "Lead", "x", T0 + 200.0).unwrap();
    close(&db, KEY, "done1", "Lead", "x", T0 + 100.0).unwrap();
    assert_eq!(
        slugs(&tickets::list(&db, KEY).unwrap()),
        ["early", "late", "done1", "done2"]
    );
}

#[test]
fn remove_is_refused_while_its_session_holds_it_open() {
    let db = base_db();
    add(&db, "s1", Some("Ann"), T0);
    add(&db, "s2", Some("Ann"), T0);
    add(&db, "s3", None, T0);
    assert_eq!(
        refusal(tickets::remove(&db, KEY, "s1")),
        "s1 is Ann's open ticket: deallocate or close it first"
    );
    close(&db, KEY, "s2", "Lead", "x", T0).unwrap();
    assert_eq!(
        tickets::remove(&db, KEY, "s2").unwrap(),
        json!({ "removed": "s2" })
    );
    assert_eq!(
        tickets::remove(&db, KEY, "s3").unwrap(),
        json!({ "removed": "s3" })
    );
    assert_eq!(slugs(&tickets::list(&db, KEY).unwrap()), ["s1"]);
}

#[test]
fn set_title_and_set_level_touch_only_their_column() {
    let db = base_db();
    let before = add(&db, "s1", Some("Ann"), T0);
    let t = tickets::set_title(&db, KEY, "s1", "Renamed").unwrap();
    assert_eq!(t.title, "Renamed");
    let t = tickets::set_level(&db, KEY, "s1", Level::High).unwrap();
    assert_eq!(t.level, Level::High);
    assert_eq!(
        (t.created, t.session, t.closed),
        (before.created, before.session, None)
    );
}

#[test]
fn every_verb_on_one_workspace_leaves_the_other_untouched() {
    let db = base_db();
    workspace(&db, OTHER);
    tickets::add(
        &db,
        OTHER,
        &NewTicket {
            slug: "s1",
            title: "Other",
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
    add(&db, "s1", Some("Ann"), T0);
    tickets::set_title(&db, KEY, "s1", "Mine").unwrap();
    close(&db, KEY, "s1", "Lead", "x", T0).unwrap();
    tickets::remove(&db, KEY, "s1").unwrap();
    let other = tickets::get(&db, OTHER, "s1").unwrap();
    assert_eq!((other.title.as_str(), other.closed), ("Other", None));
    assert_eq!(slugs(&tickets::list(&db, OTHER).unwrap()), ["s1"]);
    assert_eq!(tickets::list(&db, KEY).unwrap().len(), 0);
    assert!(refusal(tickets::list(&db, "/nowhere")).contains("/nowhere"));
}

#[test]
fn notes_are_trimmed_kept_oldest_first_and_an_empty_one_is_refused() {
    let db = base_db();
    add(&db, "s1", Some("Ann"), T0);
    assert_eq!(
        refusal(add_note(&db, KEY, "s1", "Ann", "  ", T0)),
        "the note is empty"
    );
    add_note(&db, KEY, "s1", "Ann", " second ", T0 + 2.0).unwrap();
    add_note(&db, KEY, "s1", "Ann", "first", T0 + 1.0).unwrap();
    let notes = notes_of(&db, KEY, "s1").unwrap();
    assert_eq!(
        notes.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(),
        ["first", "second"]
    );
    assert_eq!(notes[0].at.as_deref(), Some("2027-01-15T08:00:01Z"));
}

fn form<'a>(session: &'a str, pid: i64, request: &'a str) -> Ask<'a> {
    Ask {
        session,
        pid,
        request,
        html: "<form/>",
    }
}

#[test]
fn asks_keeps_a_form_pending_until_it_is_answered_and_answers_it_once() {
    let db = base_db();
    let id = add_ask(&db, &form("Ann", 7, "ui-1"), T0).unwrap();
    let both = ["Ann".to_owned(), "Bob".to_owned()];
    assert_eq!(pending_asks(&db, &both).unwrap()[0].request, "ui-1");
    assert!(
        settle_ask(
            &db,
            id,
            AskState::Answered,
            Some(r#"{"ui-1":"yes"}"#),
            Some("the user"),
            T0 + 1.0
        )
        .unwrap()
    );
    assert!(
        !settle_ask(
            &db,
            id,
            AskState::Cancelled,
            None,
            Some("the user"),
            T0 + 2.0
        )
        .unwrap()
    );
    assert_eq!(ask_of(&db, id).unwrap().unwrap().state, AskState::Answered);
    assert_eq!(pending_asks(&db, &both[..1]).unwrap().len(), 0);
}

#[test]
fn asks_a_withdrawn_form_is_cancelled_and_a_childs_exit_takes_only_its_own() {
    let db = base_db();
    add_ask(&db, &form("Ann", 7, "ui-1"), T0).unwrap();
    add_ask(&db, &form("Ann", 7, "ui-2"), T0).unwrap();
    add_ask(&db, &form("Ann", 8, "ui-3"), T0).unwrap();
    withdraw_ask(&db, "Ann", 7, "ui-1", T0 + 1.0).unwrap();
    gone_asks(&db, T0 + 2.0, Some(("Ann", 7))).unwrap();
    let ann = ["Ann".to_owned()];
    let left: Vec<String> = pending_asks(&db, &ann)
        .unwrap()
        .into_iter()
        .map(|a| a.request)
        .collect();
    assert_eq!(left, ["ui-3"]);
    gone_asks(&db, T0 + 3.0, None).unwrap();
    assert_eq!(pending_asks(&db, &ann).unwrap().len(), 0);
}

#[test]
fn asks_keeps_every_sessions_form() {
    let db = base_db();
    keep_ask(&db, &form("Lead", 7, "ui-1"), T0).unwrap();
    keep_ask(&db, &form("Ann", 8, "ui-2"), T0).unwrap();
    keep_ask(&db, &form("Stranger", 9, "ui-4"), T0).unwrap();
    let all = ["Lead".to_owned(), "Ann".to_owned(), "Stranger".to_owned()];
    let kept: Vec<String> = pending_asks(&db, &all)
        .unwrap()
        .into_iter()
        .map(|a| a.session)
        .collect();
    assert_eq!(kept, ["Lead", "Ann", "Stranger"]);
}

#[test]
fn the_table_shows_open_tickets_and_idle_sessions() {
    let db = base_db();
    add(&db, "s1", Some("Ann"), T0 + 60.0);
    add(&db, "s2", None, T0 + 120.0);
    add(&db, "s3", Some("Ann"), T0);
    close(&db, KEY, "s3", "Lead", "x", T0 + 180.0).unwrap();
    let late = T0 + 3600.0 * 2.0;
    assert_eq!(
        render_table(&db, KEY, false, late).unwrap(),
        "Workspace `/test/workspace`, main Lead\n\n\
         | slug | session | pane | state | since |\n\
         |---|---|---|---|---|\n\
         | s1 | Ann | p1 | open | 08:01 |\n\
         | s2 | — | — | open | 08:02 |\n\
         \n\
         Idle: Bob (p2, scale in)"
    );
    let all = render_table(&db, KEY, true, late).unwrap();
    assert!(all.contains("| s3 | Ann | p1 | closed | 08:03 |"), "{all}");
    let empty = base_db();
    assert_eq!(
        render_table(&empty, KEY, false, T0).unwrap(),
        "Workspace `/test/workspace`, main Lead\n\nNo open subjects.\n\nIdle: Ann (p1), Bob (p2)"
    );
}

/// A hook that fails, or records the slugs it ran on.
#[derive(Debug)]
struct Probe {
    fail: bool,
    ran: Arc<Mutex<Vec<String>>>,
}

impl CloseHook for Probe {
    fn name(&self) -> &'static str {
        "probe"
    }

    fn run<'a>(
        &'a self,
        _swarm: &'a Swarm,
        _key: &'a str,
        closed: &'a Closed,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.ran.lock().unwrap().push(closed.ticket.slug.clone());
            if self.fail {
                Err(Error::internal("boom"))
            } else {
                Ok(())
            }
        })
    }
}

#[tokio::test]
async fn a_failing_hook_neither_undoes_the_close_nor_skips_the_next_hook() {
    let dir = tempfile::tempdir().unwrap();
    let env = Env::empty()
        .with("HOME", dir.path().to_str().unwrap())
        .with("OVERLORD_STATE_DIR", dir.path().to_str().unwrap())
        .with("OVERLORD_UNDER_TEST", "1");
    let mut swarm = Swarm::of(
        base_db(),
        &env,
        Arc::new(FixedClock::new(T0)),
        Arc::new(FakeHost::down()),
    )
    .unwrap();
    assert_eq!(
        TicketHooks::baseline()
            .on_close
            .iter()
            .map(|h| h.name())
            .collect::<Vec<_>>(),
        [
            "memory retain",
            "linked todos",
            "archive artifacts",
            "retire-session",
            "free build caches"
        ]
    );
    let ran = Arc::new(Mutex::new(Vec::new()));
    swarm.tickets = TicketHooks {
        on_close: vec![
            Arc::new(Probe {
                fail: true,
                ran: Arc::clone(&ran),
            }),
            Arc::new(Probe {
                fail: false,
                ran: Arc::clone(&ran),
            }),
        ],
    };
    let closed = {
        let db = swarm.db();
        add(&db, "s1", Some("Ann"), T0);
        close(&db, KEY, "s1", "Lead", "closed by Lead", T0 + 1.0).unwrap()
    };
    swarm.tickets.closed(&swarm, KEY, &closed).await;
    assert_eq!(*ran.lock().unwrap(), ["s1", "s1"]);
    assert_eq!(
        record_of(&swarm.db(), KEY, "s1").unwrap().closed_ts,
        Some(T0 + 1.0)
    );
}

/// Two handles on one db file (two processes' connections), with Ann and an unassigned ticket `s1` in `KEY`.
fn two_handles() -> (overlord_testkit::World, Db, Db) {
    let world = overlord_testkit::World::new();
    std::fs::create_dir_all(world.state_dir()).unwrap();
    let path = overlord_db::path_in(&world.state_dir());
    let (a, b) = (
        Db::open(&path, &world.env).unwrap(),
        Db::open(&path, &world.env).unwrap(),
    );
    workspace(&a, KEY);
    add_worker(
        &a,
        KEY,
        NewSession {
            name: "Ann",
            pane: Some("p1"),
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    add(&a, "s1", None, T0);
    (world, a, b)
}

/// Run `other` in a write transaction on `b` while `first` runs on this thread: `first` starts once the transaction
/// holds the write lock, and `other` commits only after `first` has had time to read what it checks.
fn interleaved<T, U>(
    b: Db,
    first: impl FnOnce() -> T,
    other: impl FnOnce(&Db) -> Result<U, Error> + Send,
) -> T {
    let (entered, started) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            b.tx(|_| {
                entered.send(()).unwrap();
                std::thread::sleep(std::time::Duration::from_millis(300));
                other(&b)
            })
            .unwrap();
        });
        started.recv().unwrap();
        first()
    })
}

#[test]
fn remove_refuses_a_ticket_assigned_while_it_checks() {
    let (_world, a, b) = two_handles();
    let result = interleaved(
        b,
        || tickets::remove(&a, KEY, "s1"),
        |b| tickets::assign(b, KEY, "s1", "Ann", T0 + 1.0),
    );
    assert_eq!(
        refusal(result),
        "s1 is Ann's open ticket: deallocate or close it first"
    );
    assert_eq!(
        record_of(&a, KEY, "s1").unwrap().session.as_deref(),
        Some("Ann")
    );
}

#[test]
fn retire_refuses_a_worker_assigned_a_ticket_while_it_checks() {
    let (_world, a, b) = two_handles();
    let result = interleaved(
        b,
        || retire_worker(&a, KEY, "Ann", T0 + 1.0, false),
        |b| tickets::assign(b, KEY, "s1", "Ann", T0 + 1.0),
    );
    assert_eq!(
        refusal(result),
        "Ann still holds s1: reassign or close them first"
    );
    assert_eq!(
        record_of(&a, KEY, "s1").unwrap().session.as_deref(),
        Some("Ann")
    );
}

fn retire_ann_in(db: &Db) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE sessions SET retired_ts=? WHERE workspace=? AND name='Ann'",
        rusqlite::params![T0 + 1.0, KEY],
    )?;
    Ok(())
}

#[test]
fn assign_refuses_a_session_retired_while_it_checks() {
    let (_world, a, b) = two_handles();
    let result = interleaved(
        b,
        || tickets::assign(&a, KEY, "s1", "Ann", T0 + 1.0),
        retire_ann_in,
    );
    assert_eq!(refusal(result), "session 'Ann' is retired");
    assert_eq!(record_of(&a, KEY, "s1").unwrap().session, None);
}

#[test]
fn add_refuses_a_session_retired_before_the_insert_can_take_its_write_lock() {
    let (_world, a, b) = two_handles();
    let result = interleaved(
        b,
        || {
            tickets::add(
                &a,
                KEY,
                &NewTicket {
                    slug: "s2",
                    title: "Assigned ticket",
                    session: Some("Ann"),
                    ..NewTicket::default()
                },
                T0 + 2.0,
            )
        },
        retire_ann_in,
    );
    assert_eq!(refusal(result), "session 'Ann' is retired");
    assert_eq!(
        refusal(record_of(&a, KEY, "s2")),
        "no subject 's2' in workspace '/test/workspace'"
    );
}

#[test]
fn add_refuses_the_same_slug_added_before_the_insert_can_take_its_write_lock() {
    let (_world, a, b) = two_handles();
    let ticket = NewTicket {
        slug: "s2",
        title: "Second writer",
        ..NewTicket::default()
    };
    let result = interleaved(
        b,
        || tickets::add(&a, KEY, &ticket, T0 + 2.0),
        |b| {
            b.conn().execute(
                "INSERT INTO subjects (workspace, slug, id, title, created_ts) VALUES (?, ?, ?, ?, ?)",
                rusqlite::params![KEY, "s2", 2, "First writer", T0 + 1.0],
            )?;
            Ok(())
        },
    );
    assert_eq!(
        refusal(result),
        "subject 's2' already exists in workspace '/test/workspace'"
    );
    assert_eq!(record_of(&a, KEY, "s2").unwrap().title, "First writer");
}

#[test]
fn set_project_round_trips_creates_only_with_a_title_and_refuses_a_closed_project() {
    use crate::store::projects::{self, ProjectPick};
    let db = base_db();
    add(&db, "graph-api", Some("Ann"), T0);
    let pick = |key, title| Some(ProjectPick { key, title });
    assert!(
        refusal(projects::set_ticket_project(
            &db,
            KEY,
            "graph-api",
            pick("graph", None),
            T0
        ))
        .contains("no project graph ")
    );
    let t = projects::set_ticket_project(
        &db,
        KEY,
        "graph-api",
        pick("graph", Some("Tasks graph")),
        T0,
    )
    .unwrap();
    assert_eq!(t.project.as_deref(), Some("graph"));
    assert_eq!(
        tickets::get(&db, KEY, "graph-api")
            .unwrap()
            .project
            .as_deref(),
        Some("graph")
    );
    assert!(
        refusal(projects::set_ticket_project(
            &db,
            KEY,
            "graph-api",
            pick("graph", Some("Else")),
            T0
        ))
        .contains("is titled"),
        "an existing key with another title"
    );
    assert!(
        refusal(projects::set_ticket_project(
            &db,
            KEY,
            "graph-api",
            pick("Bad Key", Some("x")),
            T0
        ))
        .contains("project key")
    );
    let listed = projects::list(&db, KEY).unwrap();
    assert_eq!(
        (
            listed[0].key.as_str(),
            listed[0].title.as_str(),
            listed[0].open
        ),
        ("graph", "Tasks graph", 1)
    );
    assert_eq!(
        projects::rename(&db, KEY, "graph", "Graph view")
            .unwrap()
            .title,
        "Graph view"
    );
    let none = projects::set_ticket_project(&db, KEY, "graph-api", None, T0).unwrap();
    assert_eq!(none.project, None);
    projects::close(&db, KEY, "graph", T0 + 1.0).unwrap();
    assert!(
        refusal(projects::set_ticket_project(
            &db,
            KEY,
            "graph-api",
            pick("graph", None),
            T0
        ))
        .contains("is closed")
    );
    assert!(refusal(projects::close(&db, KEY, "graph", T0 + 2.0)).contains("already closed"));
}

#[test]
fn a_ticket_with_no_project_is_offered_its_chantier_then_its_slug_kins_never_a_closed_one() {
    use crate::chantiers::{Chantier, ChantierStep, ChantierStepState};
    use crate::store::projects::{self, ProjectPick, SuggestionWhy};
    let db = base_db();
    for slug in ["graph-api", "graph-api-web", "lens-frame", "plain"] {
        add(&db, slug, None, T0);
    }
    projects::set_ticket_project(
        &db,
        KEY,
        "graph-api",
        Some(ProjectPick {
            key: "graph",
            title: Some("Tasks graph"),
        }),
        T0,
    )
    .unwrap();
    let step = |slug: &str| ChantierStep {
        text: format!("do it [ticket:{slug}]"),
        ticket: Some(slug.to_owned()),
        line: String::new(),
        position: 0,
        state: ChantierStepState::Todo,
        percent: None,
    };
    let chantiers = [Chantier {
        title: "Lens polish".to_owned(),
        steps: vec![step("lens-frame")],
    }];
    let all = tickets::list(&db, KEY).unwrap();
    let refs: Vec<&tickets::Ticket> = all.iter().collect();
    let offered = projects::suggestions(&projects::list(&db, KEY).unwrap(), &refs, &chantiers);
    let of = |slug: &str| offered.get(slug).map(|s| (s.key.as_str(), s.why));
    assert_eq!(of("graph-api-web"), Some(("graph", SuggestionWhy::Slug)));
    assert_eq!(
        of("lens-frame"),
        Some(("lens-polish", SuggestionWhy::Chantier)),
        "a new project the confirm creates"
    );
    assert_eq!(of("plain"), None);
    assert_eq!(of("graph-api"), None, "it has one");
    projects::close(&db, KEY, "graph", T0).unwrap();
    let offered = projects::suggestions(&projects::list(&db, KEY).unwrap(), &refs, &chantiers);
    assert!(
        !offered.contains_key("graph-api-web"),
        "a closed project is never offered"
    );
}
