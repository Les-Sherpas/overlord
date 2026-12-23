use std::sync::Barrier;

use super::{Db, Edge, Error, KEY, T0, blockers, open_of, params, seed, world};
use crate::idleness::records::{Clearer, clear_entry};
use crate::store::tickets::{self, NewTicket};
use crate::swarm::start::{pending, set_pending};

const WORKER: &str = "Ann";
const OTHER_WORKER: &str = "Bea";
const BRIEF: &str = "Start the ticket";
const NOW: f64 = T0 + 10.0;

fn session(db: &Db, key: &str, name: &str) {
    db.conn()
        .execute(
            "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES (?, ?, 'worker', ?)",
            params![key, name, T0],
        )
        .unwrap();
}

fn add_ticket(db: &Db, key: &str, slug: &str, holder: Option<&str>, created: f64) {
    tickets::add(
        db,
        key,
        &NewTicket {
            slug,
            session: holder,
            ..NewTicket::default()
        },
        created,
    )
    .unwrap();
}

fn cycle(error: &Error, witness: &str) {
    assert!(matches!(error, Error::Refused { .. }), "{error}");
    assert!(error.message().contains(witness), "{error}");
}

fn assert_no_wait(db: &Db, slug: &str) {
    assert_eq!(open_of(db, KEY, slug).unwrap(), []);
    assert_eq!(blockers::open_of(db, KEY, slug).unwrap(), []);
}

fn seed_assignment_cycle(db: &Db, original_holder: Option<&str>) {
    seed(db, KEY, &["bridge"]);
    session(db, KEY, WORKER);
    if let Some(original_holder) = original_holder {
        session(db, KEY, original_holder);
    }
    add_ticket(db, KEY, "head", Some(WORKER), T0);
    add_ticket(db, KEY, "queued", original_holder, T0 + 1.0);
    set_pending(db, KEY, "queued", BRIEF).unwrap();
    Edge::Dep.add(db, KEY, "bridge", "queued").unwrap();
}

#[test]
fn all_wait_kinds_detect_a_fifo_cycle_in_either_declaration_order() {
    for kind in Edge::ALL {
        for original_holder in [None, Some(OTHER_WORKER)] {
            let db = overlord_db::testdb();
            seed_assignment_cycle(&db, original_holder);
            tickets::assign(&db, KEY, "queued", WORKER, NOW).unwrap();
            let error = kind.add(&db, KEY, "head", "bridge").unwrap_err();
            cycle(&error, "bridge → queued → head → bridge");
            assert!(error.message().starts_with("that wait closes a cycle"));
            assert_no_wait(&db, "head");

            let db = overlord_db::testdb();
            seed_assignment_cycle(&db, original_holder);
            let (_, fresh) = kind.add(&db, KEY, "head", "bridge").unwrap();
            assert!(fresh, "{kind:?}");
            let error = tickets::assign(&db, KEY, "queued", WORKER, NOW).unwrap_err();
            cycle(&error, "head → bridge → queued → head");
            assert_eq!(
                tickets::ticket_session_of(&db, KEY, "queued")
                    .unwrap()
                    .as_deref(),
                original_holder
            );
            assert_eq!(pending(&db, KEY, "queued").unwrap().as_deref(), Some(BRIEF));
        }
    }
}

#[test]
fn only_pending_tickets_wait_for_older_or_already_running_siblings() {
    for blocker_created in [T0, T0 + 2.0] {
        let db = world(&["bridge"]);
        session(&db, KEY, WORKER);
        add_ticket(&db, KEY, "queued", Some(WORKER), T0 + 1.0);
        set_pending(&db, KEY, "queued", BRIEF).unwrap();
        // Insert after the pending row exists: a running sibling can also be newer than the queue head.
        add_ticket(&db, KEY, "running", Some(WORKER), blocker_created);
        Edge::Wait.add(&db, KEY, "running", "bridge").unwrap();
        let error = Edge::Park.add(&db, KEY, "bridge", "queued").unwrap_err();
        cycle(&error, "queued → running → bridge → queued");
        assert_no_wait(&db, "bridge");
        // The running ticket does not itself wait for the pending one, even when it sorts later.
        assert!(Edge::Dep.add(&db, KEY, "queued", "running").unwrap().1);
    }

    let db = world(&[]);
    session(&db, KEY, WORKER);
    add_ticket(&db, KEY, "first", Some(WORKER), T0);
    add_ticket(&db, KEY, "second", Some(WORKER), T0 + 1.0);
    assert!(Edge::Wait.add(&db, KEY, "first", "second").unwrap().1);
}

#[test]
fn assigning_a_later_running_ticket_cannot_block_a_pending_head_waited_on_by_that_ticket() {
    let db = world(&["bridge"]);
    session(&db, KEY, WORKER);
    session(&db, KEY, OTHER_WORKER);
    add_ticket(&db, KEY, "queued", Some(WORKER), T0);
    set_pending(&db, KEY, "queued", BRIEF).unwrap();
    add_ticket(&db, KEY, "running", Some(OTHER_WORKER), T0 + 1.0);
    Edge::Dep.add(&db, KEY, "running", "bridge").unwrap();
    Edge::Park.add(&db, KEY, "bridge", "queued").unwrap();

    let error = tickets::assign(&db, KEY, "running", WORKER, NOW).unwrap_err();
    cycle(&error, "running → bridge → queued → running");
    assert_eq!(
        tickets::ticket_session_of(&db, KEY, "running")
            .unwrap()
            .as_deref(),
        Some(OTHER_WORKER)
    );
}

#[test]
fn fifo_is_local_even_when_both_ticket_slugs_and_the_session_name_match() {
    const OTHER_KEY: &str = "/test/fifo-other";
    let db = world(&[]);
    seed(&db, OTHER_KEY, &[]);
    for key in [KEY, OTHER_KEY] {
        session(&db, key, WORKER);
        add_ticket(&db, key, "queued", Some(WORKER), T0 + 1.0);
        set_pending(&db, key, "queued", BRIEF).unwrap();
    }
    add_ticket(&db, OTHER_KEY, "head", Some(WORKER), T0);
    add_ticket(&db, KEY, "head", None, T0);

    let error = Edge::Dep.add(&db, OTHER_KEY, "head", "queued").unwrap_err();
    cycle(&error, "queued → head → queued");
    assert!(Edge::Dep.add(&db, KEY, "head", "queued").unwrap().1);
    let error = tickets::assign(&db, KEY, "head", WORKER, NOW).unwrap_err();
    cycle(&error, "head → queued → head");
}

#[test]
fn closing_an_earlier_pending_sibling_removes_its_fifo_connections() {
    let db = world(&["bridge"]);
    session(&db, KEY, WORKER);
    add_ticket(&db, KEY, "head", Some(WORKER), T0);
    set_pending(&db, KEY, "head", BRIEF).unwrap();
    add_ticket(&db, KEY, "queued", Some(WORKER), T0 + 1.0);
    set_pending(&db, KEY, "queued", BRIEF).unwrap();
    Edge::Park.add(&db, KEY, "head", "bridge").unwrap();
    let error = Edge::Wait.add(&db, KEY, "bridge", "queued").unwrap_err();
    cycle(&error, "queued → head → bridge → queued");

    tickets::close(&db, KEY, "head", "user", "closed by user", NOW).unwrap();
    for kind in Edge::ALL {
        for (from, to) in [("head", "queued"), ("bridge", "head")] {
            let error = kind.add(&db, KEY, from, to).unwrap_err();
            assert!(error.message().contains("head is closed"), "{error}");
        }
    }
    assert!(Edge::Wait.add(&db, KEY, "bridge", "queued").unwrap().1);
}

#[test]
fn three_pending_tickets_depend_on_every_older_one_until_transfer_or_removal() {
    let db = world(&["bridge"]);
    session(&db, KEY, WORKER);
    session(&db, KEY, OTHER_WORKER);
    // The first two tie on time; the last slug sorts first lexically but is newer.
    for (slug, created) in [("head", T0), ("middle", T0), ("a-tail", T0 + 1.0)] {
        add_ticket(&db, KEY, slug, Some(WORKER), created);
        set_pending(&db, KEY, slug, BRIEF).unwrap();
    }
    for (from, to, witness) in [
        ("head", "middle", "middle → head → middle"),
        ("middle", "a-tail", "a-tail → middle → a-tail"),
        ("head", "a-tail", "a-tail → middle → head → a-tail"),
    ] {
        let error = Edge::Dep.add(&db, KEY, from, to).unwrap_err();
        cycle(&error, witness);
    }

    tickets::assign(&db, KEY, "head", OTHER_WORKER, NOW).unwrap();
    assert!(Edge::Dep.add(&db, KEY, "head", "a-tail").unwrap().1);
    Edge::Wait.add(&db, KEY, "middle", "bridge").unwrap();
    let error = Edge::Park.add(&db, KEY, "bridge", "a-tail").unwrap_err();
    cycle(&error, "a-tail → middle → bridge → a-tail");

    tickets::remove_deallocating(&db, KEY, "middle", NOW + 1.0).unwrap();
    assert!(Edge::Park.add(&db, KEY, "bridge", "a-tail").unwrap().1);
    assert_eq!(pending(&db, KEY, "a-tail").unwrap().as_deref(), Some(BRIEF));
}

#[test]
fn renaming_main_cannot_combine_queues_into_a_fifo_cycle() {
    use crate::store::{
        sessions::recorded_main_name,
        workspaces::{WorkspaceFields, init_workspace},
    };

    let db = world(&["legacy-left", "legacy-right"]);
    session(&db, KEY, WORKER);
    db.conn()
        .execute(
            "INSERT INTO subjects (workspace, slug, session, created_ts) VALUES (?, 'head', 'Lead', ?)",
            params![KEY, T0],
        )
        .unwrap();
    add_ticket(&db, KEY, "queued", Some(WORKER), T0 + 1.0);
    set_pending(&db, KEY, "queued", BRIEF).unwrap();
    Edge::Dep.add(&db, KEY, "head", "queued").unwrap();

    let rename = || init_workspace(&db, KEY, WORKER, NOW, &WorkspaceFields::default());
    let error = rename().unwrap_err();
    cycle(&error, "head → queued → head");
    assert_eq!(
        recorded_main_name(&db, KEY).unwrap().as_deref(),
        Some("Lead")
    );
    assert_eq!(
        tickets::ticket_session_of(&db, KEY, "head")
            .unwrap()
            .as_deref(),
        Some("Lead")
    );

    super::super::resolve(&db, KEY, "head", "queued", "user", NOW).unwrap();
    Edge::Dep
        .add(&db, KEY, "legacy-left", "legacy-right")
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO blockers (workspace, slug, kind, name, target, prose, raised_by, raised_ts)
             VALUES (?, 'legacy-right', 'parked', 'probe:ticket-closed', ?, 'legacy', 'Lead', ?)",
            params![KEY, r#"{"ticket":"legacy-left"}"#, T0],
        )
        .unwrap();
    // An unrelated legacy cycle must not veto an otherwise acyclic queue combination.
    rename().unwrap();
    assert_eq!(
        recorded_main_name(&db, KEY).unwrap().as_deref(),
        Some(WORKER)
    );
    let error = Edge::Dep.add(&db, KEY, "head", "queued").unwrap_err();
    cycle(&error, "queued → head → queued");
}

#[test]
fn manually_clearing_any_hard_wait_allows_the_previously_refused_assignment() {
    for kind in Edge::ALL {
        let db = overlord_db::testdb();
        seed_assignment_cycle(&db, None);
        let (id, fresh) = kind.add(&db, KEY, "head", "bridge").unwrap();
        assert!(fresh, "{kind:?}");
        let error = tickets::assign(&db, KEY, "queued", WORKER, NOW).unwrap_err();
        cycle(&error, "head → bridge → queued → head");

        clear_entry(&db, KEY, id, Clearer::User, "user", "cleared", NOW).unwrap();
        assert_no_wait(&db, "head");
        tickets::assign(&db, KEY, "queued", WORKER, NOW + 1.0).unwrap();
        let error = kind.add(&db, KEY, "head", "bridge").unwrap_err();
        cycle(&error, "bridge → queued → head → bridge");
    }
}

#[test]
fn concurrent_wait_and_fifo_assignment_cannot_both_commit() {
    for kind in Edge::ALL {
        let world = overlord_testkit::World::new();
        let path = overlord_db::path_in(&world.state_dir());
        let open = || Db::open(&path, &world.env).unwrap();
        let db = open();
        seed_assignment_cycle(&db, None);
        let (wait_db, assign_db) = (open(), open());
        let start = Barrier::new(2);
        let (wait, assignment) = std::thread::scope(|scope| {
            let wait = scope.spawn(|| {
                let db = wait_db;
                start.wait();
                kind.add(&db, KEY, "head", "bridge")
            });
            let assignment = scope.spawn(|| {
                let db = assign_db;
                start.wait();
                tickets::assign(&db, KEY, "queued", WORKER, NOW)
            });
            (wait.join().unwrap(), assignment.join().unwrap())
        });
        let holder = tickets::ticket_session_of(&db, KEY, "queued").unwrap();
        match (wait, assignment) {
            (Ok((_, true)), Err(error)) => {
                cycle(&error, "head → bridge → queued → head");
                assert_eq!(holder, None);
                assert_eq!(
                    open_of(&db, KEY, "head").unwrap().len()
                        + blockers::open_of(&db, KEY, "head").unwrap().len(),
                    1
                );
            }
            (Err(error), Ok(_)) => {
                cycle(&error, "bridge → queued → head → bridge");
                assert_eq!(holder.as_deref(), Some(WORKER));
                assert_no_wait(&db, "head");
            }
            other => panic!("expected exactly one committed mutation for {kind:?}: {other:?}"),
        }
    }
}
