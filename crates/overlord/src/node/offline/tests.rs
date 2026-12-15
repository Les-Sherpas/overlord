#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! A node going silent, coming back and being revoked, against an in-process central ([`Links`] on a test db) whose
//! node end the test plays on a [`Wire`], on a fake clock.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use overlord_core::Clock as _;
use overlord_core::clock::FakeClock;
use overlord_db::{Db, testdb};
use overlord_node_proto::session::SessionStatus;
use overlord_node_proto::{
    AckBody, Body, EventBody, Frame, FrameId, HelloBody, HostFacts, LoadBody, MAJOR, NodeCaps,
    NodeId, SessionEvent, StopMode, decode,
};

use super::{
    OfflineChoice, ParkReason, Parked, Sweep, drop_waits, hold_node_waits, settle, sweep,
    wait_on_node,
};
use crate::node::enroll::{issue, redeem};
use crate::node::identity::{NodeIdentity, generate_key, public_key};
use crate::node::link::{LOAD_STALE, Links, LiveNode};
use crate::node::placed::PlacedView;
use crate::node::registry::revoke;
use crate::node::wire::Wire;
use crate::rpc::backend::Backend;
use crate::rpc::remote::RemoteBackend;
use crate::swarm::waits::{declare_wait, parse_fact, waits_of};

const LAPTOP: &str = "laptop-work-fpwffdbk";
const KEY: &str = "/w";

fn enrolled(db: &Db) -> NodeIdentity {
    let code = issue(db, LAPTOP, 100.0).unwrap();
    let pkcs8 = generate_key().unwrap();
    let node = redeem(
        db,
        &code.code,
        &public_key(&pkcs8).unwrap(),
        "hub-instance",
        101.0,
    )
    .unwrap();
    NodeIdentity::new("http://central.test", node, &pkcs8).unwrap()
}

/// An open ticket `slug` held by `session`, in workspace `KEY` (whose main session is `session`: a ticket's session
/// names a session row).
fn ticket(db: &Db, slug: &str, session: &str) {
    let _ = crate::store::workspaces::init_workspace(
        db,
        KEY,
        session,
        1.0,
        &crate::store::workspaces::WorkspaceFields::default(),
    );
    db.conn()
        .execute(
            "INSERT INTO subjects (workspace, slug, id, title, session, created_ts) VALUES (?, ?, ?, 't', ?, 1)",
            rusqlite::params![KEY, slug, slug, session],
        )
        .unwrap();
}

/// `session` placed on a node and parked as silent, as its row reads.
fn parked_row(db: &Db, session: &str) {
    db.conn()
        .execute(
            "INSERT INTO node_placements
               (session, node, node_name, replica, label, events_through,
                parked_since, parked_reason, parked_choice, parked_events_through)
             VALUES (?, 'nd_laptop', ?, 'folders/s', '', 0, 1, 'silent', 'wait', 0)",
            rusqlite::params![session, LAPTOP],
        )
        .unwrap();
}

/// `(kind, target, held)` of `slug`'s waits.
fn waits(db: &Mutex<Db>, slug: &str) -> Vec<(String, String, bool)> {
    waits_of(&db.lock().unwrap(), KEY, slug)
        .unwrap()
        .into_iter()
        .map(|w| (w.kind, w.target, w.held.is_some()))
        .collect()
}

fn node_wait(held: bool) -> (String, String, bool) {
    ("node".to_owned(), LAPTOP.to_owned(), held)
}

fn status(running: bool) -> SessionStatus {
    SessionStatus {
        running,
        ready: running,
        session: None,
        settled: Some(true),
        pid: running.then_some(4242),
        argv: Vec::new(),
        asking: false,
        cwd: None,
        context: None,
        compacting: false,
        composer_predictions: false,
        failed: None,
    }
}

struct Central {
    links: Arc<Links>,
    db: Arc<Mutex<Db>>,
    clock: FakeClock,
    identity: NodeIdentity,
}

impl Central {
    fn new() -> Central {
        let db = testdb();
        let identity = enrolled(&db);
        let clock = FakeClock::new(1_000.0);
        let db = Arc::new(Mutex::new(db));
        Central {
            links: Links::new(
                Arc::new(clock.clone()),
                Arc::clone(&db),
                std::env::temp_dir(),
                Arc::new(crate::node::channel::CentralKey::generate().unwrap()),
            )
            .unwrap(),
            db,
            clock,
            identity,
        }
    }

    /// The central restarts: new uplinks on the same db, and the same clock and node.
    fn restarted(self) -> Central {
        Central {
            links: Links::new(
                Arc::new(self.clock.clone()),
                Arc::clone(&self.db),
                std::env::temp_dir(),
                Arc::new(crate::node::channel::CentralKey::generate().unwrap()),
            )
            .unwrap(),
            db: self.db,
            clock: self.clock,
            identity: self.identity,
        }
    }

    fn now(&self) -> f64 {
        self.clock.now()
    }

    async fn settle(&self) -> super::Settled {
        settle(&self.links, &self.db, self.now()).await.unwrap()
    }

    /// The node connects, answers the challenge as `identity`: its end, and the central's first ack.
    async fn connect(&self, identity: &NodeIdentity) -> (NodeEnd, u64) {
        let (mut wire, central) = Wire::pair();
        let (links, db) = (Arc::clone(&self.links), Arc::clone(&self.db));
        tokio::spawn(async move { links.serve(&db, central).await });
        let offer: overlord_node_proto::enroll::ChallengeOffer =
            serde_json::from_str(&wire.rx.recv().await.unwrap()).unwrap();
        wire.send(serde_json::to_string(&identity.answer(&offer.challenge)).unwrap());
        let mut node = NodeEnd {
            wire,
            node: identity.node().clone(),
        };
        let through = node.ack().await;
        (node, through)
    }
}

/// The node's end of a connection, played by the test.
struct NodeEnd {
    wire: Wire,
    node: NodeId,
}

impl NodeEnd {
    fn send(&self, seq: u64, body: Body) {
        let frame = Frame::new(FrameId(format!("n{seq}")), seq, self.node.clone(), body);
        self.wire.send(serde_json::to_string(&frame).unwrap());
    }

    async fn frame(&mut self) -> Frame {
        decode(&self.wire.rx.recv().await.expect("the central answers")).unwrap()
    }

    async fn ack(&mut self) -> u64 {
        match self.frame().await.body {
            Body::Ack(AckBody { through }) => through,
            other => panic!("not an ack: {other:?}"),
        }
    }

    /// Send frame `seq` and wait for the central's ack of it.
    async fn take(&mut self, seq: u64, body: Body) -> u64 {
        self.send(seq, body);
        self.ack().await
    }

    /// Its `hello` as frame `first`, then a `load`: online.
    async fn online(&mut self, first: u64) {
        self.take(first, Body::Hello(hello_body())).await;
        self.take(first + 1, load()).await;
    }
}

fn load() -> Body {
    Body::Load(LoadBody {
        upgrade: None,
        sessions: vec!["S".to_owned()],
        load_average: 0.1,
        memory_free_bytes: 1,
        disk_free_bytes: 1,
        queue_len: 0,
        capabilities: Vec::new(),
        grants: Vec::new(),
        peers: Vec::new(),
        exec_mode: None,
    })
}

fn event(seq: u64, running: bool) -> Body {
    Body::Event(EventBody {
        session: "S".to_owned(),
        seq,
        event: SessionEvent::Status {
            status: status(running),
        },
    })
}

/// Let the central's connection task see what the test did (a dropped wire).
async fn settle_tasks() {
    for _ in 0..100 {
        tokio::task::yield_now().await;
    }
}

fn live(id: &str, online: bool, load_ts: Option<f64>) -> LiveNode {
    LiveNode {
        id: NodeId(id.to_owned()),
        name: id.to_owned(),
        online,
        hello: None,
        load: None,
        load_ts,
        on_central_release: true,
    }
}

fn placed(session: &str, node: &str, parked: Option<ParkReason>) -> PlacedView {
    PlacedView {
        session: session.to_owned(),
        node: NodeId(node.to_owned()),
        node_name: node.to_owned(),
        replica: format!("folders/{session}"),
        cwd: None,
        label: String::new(),
        status: None,
        stopping: None,
        parked: parked.map(|reason| Parked {
            since: 0.0,
            reason,
            choice: OfflineChoice::Wait,
            events_through: 0,
        }),
    }
}

fn ids(names: &[&str]) -> Vec<NodeId> {
    names.iter().map(|n| NodeId((*n).to_owned())).collect()
}

#[test]
fn a_node_is_silent_past_three_missed_loads_and_back_once_linked_with_a_fresh_one() {
    let now = 1_000.0;
    let stale = now - LOAD_STALE.as_secs_f64() - 1.0;
    let fresh = now - 1.0;
    let long_ago = 0.0;
    let nodes = [
        live("up", true, Some(fresh)),
        // Its uplink dropped a moment ago: a reconnect within LOAD_STALE parks nothing.
        live("blip", false, Some(fresh)),
        live("stale", false, Some(stale)),
        live("quiet", false, None),
        live("back", true, Some(fresh)),
    ];
    let sessions = [
        placed("A", "up", None),
        placed("B", "blip", None),
        placed("C", "stale", None),
        placed("D", "quiet", None),
        placed("E", "back", Some(ParkReason::Silent)),
        // Parked already: nothing more to park; revoked: never resumed, linked or not.
        placed("F", "stale", Some(ParkReason::Silent)),
        placed("G", "gone", Some(ParkReason::Revoked)),
        // Its node never linked since the central started.
        placed("J", "unseen", None),
    ];
    let abandoned = [
        ("H".to_owned(), NodeId("back".to_owned())),
        ("I".to_owned(), NodeId("stale".to_owned())),
    ];
    assert_eq!(
        sweep(now, long_ago, &nodes, &sessions, &abandoned),
        Sweep {
            park: ids(&["quiet", "stale", "unseen"]),
            resume: ids(&["back"]),
            stop_abandoned: vec![(NodeId("back".to_owned()), "H".to_owned())],
        }
    );
    // A node whose sessions are all parked as silent is not parked again.
    let parked_only = [placed("F", "stale", Some(ParkReason::Silent))];
    assert_eq!(
        sweep(now, long_ago, &nodes, &parked_only, &[]),
        Sweep::default()
    );
    // A central that just started gives the nodes it has not heard from their time to link; a load older than its
    // start still counts.
    assert_eq!(
        sweep(now, now - 1.0, &nodes, &sessions, &abandoned).park,
        ids(&["stale"])
    );
}

#[tokio::test]
async fn a_silent_node_parks_its_sessions_and_its_tickets_wait_then_it_resumes_from_the_last_seq() {
    let central = Central::new();
    ticket(&central.db.lock().unwrap(), "t", "S");
    let identity = &central.identity;
    let (mut node, through) = central.connect(identity).await;
    assert_eq!(through, 0);
    node.online(1).await;
    central
        .links
        .placed
        .place("S", identity.node(), LAPTOP, "folders/S")
        .unwrap();
    assert_eq!(node.take(3, event(1, true)).await, 3);
    assert_eq!(node.take(4, event(2, true)).await, 4);
    assert_eq!(central.settle().await, super::Settled::default());

    // The laptop sleeps: its uplink drops, and three loads go missing.
    drop(node);
    settle_tasks().await;
    central.clock.advance(Duration::from_secs(10));
    assert!(
        central.settle().await.parked.is_empty(),
        "a drop within LOAD_STALE parks nothing"
    );
    central.clock.advance(LOAD_STALE);
    let out = central.settle().await;
    assert_eq!(out.parked, ["S"]);
    assert_eq!(out.waiting, ["t"]);
    let parked = central.links.placed.get("S").unwrap().parked.unwrap();
    assert_eq!(
        (parked.reason, parked.choice, parked.events_through),
        (ParkReason::Silent, OfflineChoice::Wait, 2)
    );
    assert_eq!(waits(&central.db, "t"), [node_wait(false)]);
    // Parked: no frame leaves for it, and the refusal names the choice.
    let remote = RemoteBackend::new(Arc::clone(&central.links));
    let refused = remote.notify("S", "hi").await.unwrap_err();
    assert!(
        refused.message().contains("node_unavailable") && refused.message().contains("parked"),
        "{refused:?}"
    );
    assert_eq!(remote.parked("S"), Some(parked));
    // Another look changes nothing, and declares nothing twice.
    let again = central.settle().await;
    assert!(again.parked.is_empty() && again.waiting.is_empty() && again.held.is_empty());

    // It wakes: the central's ack names the last frame it took, so the node replays only what came after.
    let (mut node, through) = central.connect(identity).await;
    assert_eq!(through, 4);
    node.take(5, Body::Hello(hello_body())).await;
    // A replayed frame the central took already is dropped; so is a session event at or below the last seq taken.
    assert_eq!(node.take(4, event(2, false)).await, 5);
    assert_eq!(node.take(6, event(2, false)).await, 6);
    assert!(
        central
            .links
            .placed
            .get("S")
            .unwrap()
            .status
            .unwrap()
            .running
    );
    assert_eq!(node.take(7, event(3, true)).await, 7);
    // Linked, but no fresh load yet: not back.
    assert_eq!(central.settle().await.resumed, Vec::<String>::new());
    node.take(8, load()).await;
    let out = central.settle().await;
    assert_eq!(out.resumed, ["S"]);
    assert_eq!(out.held, ["t"]);
    let view = central.links.placed.get("S").unwrap();
    assert_eq!(view.parked, None);
    assert_eq!(waits(&central.db, "t"), [node_wait(true)]);
    let evidence = waits_of(&central.db.lock().unwrap(), KEY, "t").unwrap()[0]
        .evidence
        .clone();
    assert_eq!(
        evidence.as_deref(),
        Some("node laptop-work-fpwffdbk is back")
    );
}

#[tokio::test]
async fn a_revoked_node_s_sessions_are_parked_and_never_resume_until_the_user_fails_them() {
    let central = Central::new();
    ticket(&central.db.lock().unwrap(), "t", "S");
    let identity = &central.identity;
    let (mut node, _) = central.connect(identity).await;
    node.online(1).await;
    central
        .links
        .placed
        .place("S", identity.node(), LAPTOP, "folders/S")
        .unwrap();
    node.take(3, event(1, true)).await;
    revoke(&central.db.lock().unwrap(), LAPTOP, 1_000.0).unwrap();
    central.links.unlink(identity.node());
    let parked = central.links.placed.get("S").unwrap().parked.unwrap();
    assert_eq!(
        (parked.reason, parked.events_through),
        (ParkReason::Revoked, 1)
    );
    assert_eq!(central.settle().await.waiting, ["t"]);

    // The name enrolls again on a new key and comes online: the revoked node's session stays parked.
    let again = enrolled(&central.db.lock().unwrap());
    let (mut fresh, _) = central.connect(&again).await;
    fresh.online(1).await;
    let out = central.settle().await;
    assert!(out.resumed.is_empty() && out.held.is_empty(), "{out:?}");
    assert_eq!(waits(&central.db, "t"), [node_wait(false)]);

    let refused = central
        .links
        .placed
        .choose("S", OfflineChoice::Wait)
        .unwrap_err();
    assert!(refused.message().contains("never resumes"), "{refused:?}");
    let view = central
        .links
        .placed
        .choose("S", OfflineChoice::Fail)
        .unwrap();
    assert_eq!(view.parked.unwrap().choice, OfflineChoice::Fail);
    assert_eq!(central.links.placed.get("S"), None);
    assert_eq!(
        central.links.placed.abandoned(),
        [],
        "a revoked node never comes back to stop it"
    );
    assert_eq!(
        drop_waits(&central.db.lock().unwrap(), "S", LAPTOP, central.now()).unwrap(),
        1
    );
    assert_eq!(waits(&central.db, "t"), []);
}

#[tokio::test]
async fn a_session_failed_while_its_node_sleeps_is_stopped_there_once_it_is_back() {
    let central = Central::new();
    let identity = &central.identity;
    let (mut node, _) = central.connect(identity).await;
    node.online(1).await;
    central
        .links
        .placed
        .place("S", identity.node(), LAPTOP, "folders/S")
        .unwrap();
    node.take(3, event(1, true)).await;
    drop(node);
    settle_tasks().await;
    central.clock.advance(LOAD_STALE + Duration::from_secs(1));
    assert_eq!(central.settle().await.parked, ["S"]);
    let refused = central
        .links
        .placed
        .choose("S", OfflineChoice::Move)
        .unwrap_err();
    assert!(
        refused.message().contains("while it is away"),
        "{refused:?}"
    );
    central
        .links
        .placed
        .choose("S", OfflineChoice::Fail)
        .unwrap();
    assert_eq!(central.links.placed.get("S"), None);
    let refused = central
        .links
        .placed
        .place("S", identity.node(), LAPTOP, "folders/S")
        .unwrap_err();
    assert!(refused.message().contains("stopped once"), "{refused:?}");

    let (mut node, through) = central.connect(identity).await;
    assert_eq!(through, 3);
    node.take(4, Body::Hello(hello_body())).await;
    node.take(5, load()).await;
    let settling = {
        let links = Arc::clone(&central.links);
        let db = Arc::clone(&central.db);
        let now = central.now();
        tokio::spawn(async move { settle(&links, &db, now).await.unwrap() })
    };
    let stop = node.frame().await;
    let Body::Stop(body) = stop.body else {
        panic!("the central stops the failed session: {stop:?}");
    };
    assert_eq!((body.session.as_str(), body.mode), ("S", StopMode::Kill));
    node.take(6, Body::Ack(AckBody { through: stop.seq })).await;
    assert_eq!(settling.await.unwrap().stopped, ["S"]);
    assert_eq!(central.links.placed.abandoned(), []);
    central
        .links
        .placed
        .place("S", identity.node(), LAPTOP, "folders/S")
        .unwrap();
}

#[test]
fn the_node_fact_joins_an_open_wait_set_and_replaces_a_released_one_once_told() {
    let db = testdb();
    ticket(&db, "open", "S");
    ticket(&db, "done", "S");
    ticket(&db, "untold", "S");
    ticket(&db, "closed", "S");
    parked_row(&db, "S");
    db.conn()
        .execute("UPDATE subjects SET closed_ts=2 WHERE slug='closed'", [])
        .unwrap();
    let merged = |slug: &str, released: Option<f64>, woken: Option<f64>| {
        db.conn()
            .execute(
                "INSERT INTO waits (workspace, slug, session, kind, target, declared_ts, held_ts, released_ts, woken_ts)
                 VALUES (?1, ?2, 'S', 'merged', 'https://github.com/o/r/pull/7', 1, ?3, ?3, ?4)",
                rusqlite::params![KEY, slug, released, woken],
            )
            .unwrap();
    };
    merged("open", None, None);
    merged("done", Some(5.0), Some(5.0));
    // Released, its notice not delivered yet: the waits pass tells it again, so it stays as it is.
    merged("untold", Some(5.0), None);
    let mut declared = wait_on_node(&db, "S", LAPTOP, 10.0).unwrap();
    declared.sort();
    assert_eq!(declared, ["done", "open"]);
    let kinds = |slug: &str| -> Vec<String> {
        waits_of(&db, KEY, slug)
            .unwrap()
            .into_iter()
            .map(|w| w.kind)
            .collect()
    };
    assert_eq!(kinds("open"), ["merged", "node"]);
    assert_eq!(kinds("done"), ["node"]);
    assert_eq!(kinds("untold"), ["merged"]);
    assert_eq!(kinds("closed"), Vec::<String>::new());
    // Held once, then the node goes silent again: the fact is unheld, not declared twice.
    assert_eq!(hold_node_waits(&db, 11.0, |_, _| true).unwrap().len(), 2);
    assert_eq!(
        wait_on_node(&db, "S", LAPTOP, 12.0).unwrap(),
        Vec::<String>::new()
    );
    assert!(
        waits_of(&db, KEY, "done").unwrap()[0].held.is_none(),
        "unheld while its node is silent again"
    );
    // A node that is not back holds nothing.
    assert_eq!(
        hold_node_waits(&db, 13.0, |_, _| false).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn a_session_may_wait_on_an_enrolled_node_only() {
    let db = testdb();
    enrolled(&db);
    ticket(&db, "t", "S");
    let fact = parse_fact(&format!("node:{LAPTOP}"), None).unwrap();
    assert_eq!((fact.kind, fact.target.as_str()), ("node", LAPTOP));
    assert!(parse_fact("node:Not A Host", None).is_err());
    let no_sha = |_: &str| false;
    let waits = declare_wait(&db, KEY, "t", "S", &[fact], 5.0, &no_sha).unwrap();
    assert_eq!(waits[0].kind, "node");
    let unknown = parse_fact("node:build-box", None).unwrap();
    let refused = declare_wait(&db, KEY, "t", "S", &[unknown], 6.0, &no_sha).unwrap_err();
    assert!(
        refused.message().contains("no node of that name"),
        "{refused:?}"
    );
}

#[test]
fn a_choice_is_typed_and_names_its_three_values() {
    for (text, choice) in [
        ("wait", OfflineChoice::Wait),
        ("move", OfflineChoice::Move),
        ("fail", OfflineChoice::Fail),
    ] {
        assert_eq!(OfflineChoice::parse(text).unwrap(), choice);
        assert_eq!(choice.as_str(), text);
        assert_eq!(serde_json::to_value(choice).unwrap(), text);
    }
    let refused = OfflineChoice::parse("retry").unwrap_err();
    assert!(
        refused.message().contains("wait, move or fail"),
        "{refused:?}"
    );
}

fn worker(db: &Db, name: &str) {
    crate::store::sessions::add_worker(
        db,
        KEY,
        crate::store::sessions::NewSession {
            name,
            pane: Some(name),
            home: Some(name),
            ..crate::store::sessions::NewSession::default()
        },
        1.0,
    )
    .unwrap();
}

/// `(session, kind, target)` of `slug`'s waits.
fn wait_holders(db: &Mutex<Db>, slug: &str) -> Vec<(String, String, String)> {
    let db = db.lock().unwrap();
    let mut stmt = db
        .conn()
        .prepare(
            "SELECT session, kind, target FROM waits WHERE workspace=? AND slug=? ORDER BY kind",
        )
        .unwrap();
    stmt.query_map(rusqlite::params![KEY, slug], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

/// A ticket that changes hands keeps the nodes pass running: a wait row its earlier holder left on the same node fact
/// (a parked session's, or a local holder's own `node:<name>`) gives way to the new holder's.
#[tokio::test]
async fn a_ticket_handed_to_another_parked_session_waits_for_its_new_holder_and_the_pass_goes_on() {
    let central = Central::new();
    {
        let db = central.db.lock().unwrap();
        ticket(&db, "t", "Lead");
        ticket(&db, "u", "Lead");
        worker(&db, "A");
        worker(&db, "B");
        crate::store::tickets::assign(&db, KEY, "t", "A", 2.0).unwrap();
        db.conn()
            .execute(
                "INSERT INTO waits (workspace, slug, session, kind, target, declared_ts) VALUES (?, 'u', 'Lead', 'node', ?, 2)",
                rusqlite::params![KEY, LAPTOP],
            )
            .unwrap();
    }
    let identity = &central.identity;
    let (mut node, _) = central.connect(identity).await;
    node.online(1).await;
    for session in ["A", "B"] {
        central
            .links
            .placed
            .place(
                session,
                identity.node(),
                LAPTOP,
                &format!("folders/{session}"),
            )
            .unwrap();
    }
    drop(node);
    settle_tasks().await;
    central.clock.advance(LOAD_STALE + Duration::from_secs(1));
    let out = central.settle().await;
    assert_eq!(out.parked, ["A", "B"]);
    assert_eq!(out.waiting, ["t"]);
    {
        let db = central.db.lock().unwrap();
        crate::store::tickets::assign(&db, KEY, "t", "B", 3.0).unwrap();
        crate::store::tickets::assign(&db, KEY, "u", "B", 3.0).unwrap();
    }
    let out = settle(&central.links, &central.db, central.now())
        .await
        .expect("a row an earlier holder left never fails the pass");
    assert_eq!(out.waiting, ["t", "u"]);
    let laptop_wait =
        |session: &str| vec![(session.to_owned(), "node".to_owned(), LAPTOP.to_owned())];
    assert_eq!(wait_holders(&central.db, "t"), laptop_wait("B"));
    assert_eq!(wait_holders(&central.db, "u"), laptop_wait("B"));
}

/// `node revoke` run where overlordd's session host is not at hand, while the node is away: the uplink that would cut it
/// is down, so the next look at the nodes reads the registry and parks its sessions for good.
#[tokio::test]
async fn a_node_revoked_while_away_has_its_sessions_parked_for_good_at_the_next_look() {
    let central = Central::new();
    let identity = &central.identity;
    let (mut node, _) = central.connect(identity).await;
    node.online(1).await;
    central
        .links
        .placed
        .place("S", identity.node(), LAPTOP, "folders/S")
        .unwrap();
    drop(node);
    settle_tasks().await;
    central.clock.advance(LOAD_STALE + Duration::from_secs(1));
    assert_eq!(central.settle().await.parked, ["S"]);
    revoke(&central.db.lock().unwrap(), LAPTOP, 1_100.0).unwrap();
    central.settle().await;
    let parked = central.links.placed.get("S").unwrap().parked.unwrap();
    assert_eq!(parked.reason, ParkReason::Revoked);
    let refused = central
        .links
        .placed
        .choose("S", OfflineChoice::Wait)
        .unwrap_err();
    assert!(refused.message().contains("never resumes"), "{refused:?}");
}

/// The central restarts while its node sleeps: the new uplinks on the same db still hold the node's session placed and
/// parked, with the `seq` of its last event, and park nothing more at their start; once the node links again, the first
/// ack names the last frame taken before the restart, a replayed event is dropped, the next one taken, and the session
/// resumes.
#[tokio::test]
async fn a_restarted_central_still_holds_its_node_s_session_parked_and_takes_its_events_after_the_last_seq()
 {
    let central = Central::new();
    ticket(&central.db.lock().unwrap(), "t", "S");
    let (mut node, _) = central.connect(&central.identity).await;
    node.online(1).await;
    central
        .links
        .placed
        .place("S", central.identity.node(), LAPTOP, "folders/S")
        .unwrap();
    node.take(3, event(1, true)).await;
    node.take(4, event(2, true)).await;
    drop(node);
    settle_tasks().await;
    central.clock.advance(LOAD_STALE + Duration::from_secs(1));
    let out = central.settle().await;
    assert_eq!(
        (out.parked, out.waiting),
        (vec!["S".to_owned()], vec!["t".to_owned()])
    );

    let central = central.restarted();
    let view = central.links.placed.get("S").unwrap();
    let parked = view.parked.unwrap();
    assert_eq!(
        (parked.reason, parked.choice, parked.events_through),
        (ParkReason::Silent, OfflineChoice::Wait, 2)
    );
    assert_eq!(view.status.unwrap().pid, Some(4242));
    assert_eq!(view.node, *central.identity.node());
    assert_eq!(central.settle().await, super::Settled::default());
    assert_eq!(waits(&central.db, "t"), [node_wait(false)]);

    let (mut node, through) = central.connect(&central.identity).await;
    assert_eq!(
        through, 4,
        "the first ack names the last frame taken before the restart"
    );
    node.take(5, Body::Hello(hello_body())).await;
    let running = |central: &Central| {
        central
            .links
            .placed
            .get("S")
            .unwrap()
            .status
            .unwrap()
            .running
    };
    node.take(6, event(2, false)).await;
    assert!(
        running(&central),
        "event 2 was taken before the restart: dropped"
    );
    node.take(7, event(3, false)).await;
    assert!(!running(&central), "event 3 is new: taken");
    node.take(8, load()).await;
    let out = central.settle().await;
    assert_eq!(
        (out.resumed, out.held),
        (vec!["S".to_owned()], vec!["t".to_owned()])
    );
    assert_eq!(central.links.placed.get("S").unwrap().parked, None);
}

/// The user fails a parked session after a nodes pass read the placements and before it wrote the waits: the pass
/// reads the session's row again inside its write and gives the ticket no wait back.
#[tokio::test]
async fn a_fail_made_while_the_nodes_pass_runs_never_gets_its_wait_back() {
    let central = Central::new();
    ticket(&central.db.lock().unwrap(), "t", "S");
    let (mut node, _) = central.connect(&central.identity).await;
    node.online(1).await;
    central
        .links
        .placed
        .place("S", central.identity.node(), LAPTOP, "folders/S")
        .unwrap();
    drop(node);
    settle_tasks().await;
    central.clock.advance(LOAD_STALE + Duration::from_secs(1));
    assert_eq!(central.settle().await.waiting, ["t"]);

    let read_by_the_pass = central.links.placed.all();
    central
        .links
        .placed
        .choose("S", OfflineChoice::Fail)
        .unwrap();
    let db = central.db.lock().unwrap();
    assert_eq!(drop_waits(&db, "S", LAPTOP, central.now()).unwrap(), 1);
    for view in read_by_the_pass.iter().filter(|p| p.parked.is_some()) {
        assert_eq!(
            wait_on_node(&db, &view.session, &view.node_name, central.now()).unwrap(),
            Vec::<String>::new()
        );
    }
    drop(db);
    assert_eq!(waits(&central.db, "t"), []);
}

fn hello_body() -> HelloBody {
    HelloBody {
        version: None,
        majors: vec![MAJOR],
        caps: NodeCaps {
            self_upgrade: 0,
            nodes: 1,
            session_layer: 1,
            ask_approval: 1,
            exec: 1,
            session_move: 2,
            transcript_tail: 0,
            mesh_bridge: 0,
            exec_mode: 0,
        },
        host: HostFacts {
            os: "macos".to_owned(),
            arch: "aarch64".to_owned(),
            cpus: 8,
            memory_total_bytes: 1,
            disk_free_bytes: 1,
            tools: Vec::new(),
        },
    }
}
