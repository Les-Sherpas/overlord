#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! Moves between this machine's fake session host and in-process fake nodes ([`crate::rpc::remote::fake_node`]) that
//! run the node's own transfer code against temp sessions roots. No socket, no process, no real home.

use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use overlord_core::clock::FakeClock;
use overlord_core::{Clock, Error};
use overlord_db::{Db, testdb};
use overlord_node_proto::session::{SessionStatus, SpawnSpec};
use overlord_node_proto::{Body, EventBody, NodeId, SessionEvent, SessionFile, SessionOp};
use tokio::sync::mpsc::error::TryRecvError;

use super::{
    Gathered, Launches, MOVES, MoveDeps, Moved, OnMove, Place, Target, move_session, out_of_turn,
    replica_path, stop_and_copy_transcript,
};
use crate::node::lease::{self, Holder};
use crate::node::link::{CALL_WITHIN, Links};
use crate::node::offline::{OfflineChoice, ParkReason};
use crate::node::placed::AfterStop;
use crate::node::transcript::{self, read_of_file};
use crate::processes::files::{Request, write_request};
use crate::profile::Profile;
use crate::rpc::backend::Backend;
use crate::rpc::fake::{FakeHost, FakeRpc};
use crate::rpc::remote::fake_node::{FakeCaps, FakeNode, link_fake_node_to, until};
use crate::rpc::remote::{RemoteBackend, Routed};

const LAPTOP: &str = "laptop-work-fpwffdbk";
const DESK: &str = "desk-home-q2m7";
const REPLICA: &str = "folders/S";

const BUCKET: &str = "--home-folders-S--";
const FILE: &str = "2026-12-13T06-15-12-238Z_01a26e0a.jsonl";

/// A clock whose sleep passes at once, its time moved on by the sleep, and lets every other task run: a move's poll
/// loop runs at the pace of the fake node.
#[derive(Debug, Clone)]
struct Ticking(FakeClock);

impl Clock for Ticking {
    fn now(&self) -> f64 {
        self.0.now()
    }

    fn monotonic(&self) -> Duration {
        self.0.monotonic()
    }

    fn sleep(&self, d: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        self.0.advance(d);
        Box::pin(async {
            for _ in 0..20 {
                tokio::task::yield_now().await;
            }
        })
    }
}

/// The launches a move asked for, each answered with the session's layer.
#[derive(Debug, Default)]
struct Script(Mutex<Vec<(String, String)>>, Mutex<Vec<(Place, String)>>);

impl Launches for Script {
    fn launch(&self, session: &str, on: &Place) -> Result<SpawnSpec, overlord_core::Error> {
        self.0
            .lock()
            .unwrap()
            .push((session.to_owned(), on.name().to_owned()));
        let mut spec = SpawnSpec::blank(session);
        spec.label = Some(session.to_owned());
        spec.env = crate::bind::session_layer(
            session,
            Some(Profile::Worker),
            false,
            "/test/w",
            &format!("ovl_a_{session}"),
        );
        Ok(spec)
    }

    fn retain(&self, _session: &str, on: &Place, file: &str) -> Result<(), Error> {
        self.1.lock().unwrap().push((on.clone(), file.to_owned()));
        Ok(())
    }
}

/// Script a change immediately before the destination is asked to start.
struct HookedLaunch<F> {
    script: Arc<Script>,
    hook: F,
}

impl<F> Launches for HookedLaunch<F>
where
    F: Fn(&Place, &mut SpawnSpec) -> Result<(), Error> + Send + Sync,
{
    fn launch(&self, session: &str, on: &Place) -> Result<SpawnSpec, Error> {
        let mut spec = self.script.launch(session, on)?;
        (self.hook)(on, &mut spec)?;
        Ok(spec)
    }

    fn retain(&self, session: &str, on: &Place, file: &str) -> Result<(), Error> {
        self.script.retain(session, on, file)
    }
}

struct FailingRetain {
    script: Arc<Script>,
    db: Arc<Mutex<Db>>,
}

impl Launches for FailingRetain {
    fn launch(&self, session: &str, on: &Place) -> Result<SpawnSpec, Error> {
        self.script.launch(session, on)
    }

    fn retain(&self, session: &str, _: &Place, _: &str) -> Result<(), Error> {
        self.db
            .lock()
            .unwrap()
            .conn()
            .execute("INSERT INTO retained_move (session) VALUES (?)", [session])?;
        Ok(())
    }
}

/// A clock that can make exactly the next uplink acknowledgement timeout immediately.
#[derive(Debug)]
struct LoseAck {
    clock: FakeClock,
    next: AtomicBool,
}

impl Clock for LoseAck {
    fn now(&self) -> f64 {
        self.clock.now()
    }

    fn monotonic(&self) -> Duration {
        self.clock.monotonic()
    }

    fn sleep(&self, d: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        if d == CALL_WITHIN && self.next.swap(false, Ordering::Relaxed) {
            Box::pin(std::future::ready(()))
        } else {
            self.clock.sleep(d)
        }
    }
}

struct Rig {
    db: Arc<Mutex<Db>>,
    links: Arc<Links>,
    /// This machine's session host.
    local: Arc<Mutex<FakeRpc>>,
    deps: MoveDeps,
    launches: Arc<Script>,
    killed: Arc<Mutex<Vec<u32>>>,
    _dirs: Vec<tempfile::TempDir>,
}

impl Rig {
    fn new() -> Rig {
        Self::with_link_clock(Arc::new(FakeClock::new(1_000.0)))
    }

    fn with_link_clock(clock: Arc<dyn Clock>) -> Rig {
        let db = Arc::new(Mutex::new(testdb()));
        let links = Links::on_testdb(clock);
        let local = Arc::new(Mutex::new(FakeRpc::new()));
        let rpc: Arc<dyn Backend> = Arc::new(Routed::new(
            Arc::new(FakeHost::of(Arc::clone(&local))),
            Arc::clone(&links),
        ));
        let dirs: Vec<tempfile::TempDir> = (0..3).map(|_| tempfile::tempdir().unwrap()).collect();
        let launches = Arc::new(Script::default());
        let launching: Arc<dyn Launches> = launches.clone();
        let killed = Arc::new(Mutex::new(Vec::new()));
        let deps = MoveDeps {
            rpc,
            links: Arc::clone(&links),
            db: Arc::clone(&db),
            sessions_root: dirs[0].path().to_owned(),
            roots: vec![
                (dirs[1].path().join("home"), PathBuf::new()),
                (dirs[1].path().join("worktrees"), PathBuf::from("worktrees")),
            ],
            processes: dirs[2].path().to_owned(),
            launches: launching,
            kill: {
                let killed = Arc::clone(&killed);
                Arc::new(move |pid| killed.lock().unwrap().push(pid))
            },
            clock: Arc::new(Ticking(FakeClock::new(1_000.0))),
        };
        Rig {
            db,
            links,
            local,
            deps,
            launches,
            killed,
            _dirs: dirs,
        }
    }

    async fn node(&self, name: &str) -> FakeNode {
        self.node_with(name, MOVES).await
    }

    async fn node_with(&self, name: &str, session_move: u32) -> FakeNode {
        link_fake_node_to(
            Arc::clone(&self.links),
            Arc::clone(&self.db),
            name,
            &[],
            FakeCaps {
                session_layer: 1,
                ask_approval: 1,
                session_move,
                exec: 1,
                transcript_tail: 1,
            },
        )
        .await
    }

    fn id(&self, name: &str) -> NodeId {
        self.links.node_named(name).unwrap().id
    }

    /// `S` running settled on this machine, in its replica, on a transcript with a subagent's and a spill.
    fn central_session(&self) -> PathBuf {
        let file = write_transcript(&self.deps.sessions_root);
        let cwd = self.deps.roots[0].0.join("folders/S");
        let mut local = self.local.lock().unwrap();
        let child = local.child("S");
        child.session = Some(file.to_string_lossy().into_owned());
        child.cwd = Some(cwd.to_string_lossy().into_owned());
        file
    }

    /// `S` spawned on `node` on a transcript there, settled, the node holding its replica's lease.
    async fn node_session(&self, node: &FakeNode, name: &str) -> PathBuf {
        let file = write_transcript(node.sessions.path());
        let rpc = &self.deps.rpc;
        rpc.place("S", name, REPLICA).await.unwrap();
        rpc.home("S", REPLICA, "S").await.unwrap();
        let mut spec = self.launches.launch("S", &Place::Central).unwrap();
        self.launches.0.lock().unwrap().clear();
        spec.restore = Some(file.to_string_lossy().into_owned());
        rpc.start(&spec).await.unwrap();
        lease::acquire(&self.db.lock().unwrap(), REPLICA, &self.id(name), 1_000.0).unwrap();
        until(|| {
            self.links
                .placed
                .get("S")
                .is_some_and(|p| p.status.as_ref().is_some_and(|s| s.running))
        })
        .await;
        file
    }

    fn lease_holder(&self) -> Option<Holder> {
        lease::current(&self.db.lock().unwrap(), REPLICA)
            .unwrap()
            .map(|l| l.holder)
    }

    fn service(&self, id: &str, session: &str, pid: u32, on_move: Option<&str>) {
        let request = Request {
            session: Some(session.to_owned()),
            at: 1.0,
            command: format!("bun run dev:{pid}"),
            cwd: "/w".to_owned(),
            pid,
            port: None,
            service: true,
            ticket: None,
            workspace: "/test/w".to_owned(),
            on_move: on_move.map(str::to_owned),
        };
        write_request(&self.deps.processes, id, &request).unwrap();
    }
}

/// A transcript under `root`: the session file, a subagent's transcript and a spill in the directory beside it.
fn write_transcript(root: &Path) -> PathBuf {
    let bucket = root.join(BUCKET);
    let beside = bucket.join(FILE.trim_end_matches(".jsonl"));
    std::fs::create_dir_all(beside.join("local")).unwrap();
    std::fs::write(
        bucket.join(FILE),
        "{\"type\":\"session\"}\n{\"type\":\"message\"}\n",
    )
    .unwrap();
    std::fs::write(beside.join("0-Scout.jsonl"), "{\"type\":\"subagent\"}\n").unwrap();
    std::fs::write(beside.join("local/2.log"), "tool output").unwrap();
    bucket.join(FILE)
}

fn digest(root: &Path, file: &str) -> String {
    read_of_file(root, Path::new(file)).unwrap().digest()
}

/// The session file the node's child of `S` runs on, once it runs.
async fn running_on(node: &FakeNode) -> String {
    until(|| {
        node.rpc
            .lock()
            .unwrap()
            .sessions
            .get("S")
            .is_some_and(|c| c.running)
    })
    .await;
    node.rpc.lock().unwrap().sessions["S"]
        .session
        .clone()
        .unwrap()
}

#[tokio::test]
async fn a_move_to_a_node_leaves_the_transcript_and_its_subagent_transcripts_equal_by_digest() {
    let rig = Rig::new();
    let laptop = rig.node(LAPTOP).await;
    let file = rig.central_session();
    let before = digest(&rig.deps.sessions_root, &file.to_string_lossy());

    let moved = move_session(&rig.deps, "S", &Target::Node(LAPTOP.to_owned()))
        .await
        .unwrap();

    assert_eq!(
        (moved.from.as_str(), moved.to.as_str()),
        ("central", LAPTOP)
    );
    assert_eq!((moved.replica.as_str(), moved.files), (REPLICA, 3));
    assert_eq!(moved.digest, before);
    assert_eq!(running_on(&laptop).await, moved.file);
    assert!(
        moved
            .file
            .starts_with(&*laptop.sessions.path().to_string_lossy())
    );
    assert_eq!(digest(laptop.sessions.path(), &moved.file), before);
    let spill = Path::new(&moved.file)
        .with_extension("")
        .join("0-Scout.jsonl");
    assert_eq!(
        std::fs::read_to_string(spill).unwrap(),
        "{\"type\":\"subagent\"}\n"
    );
    assert!(!rig.local.lock().unwrap().sessions.contains_key("S"));
    assert_eq!(rig.links.placed.get("S").unwrap().node_name, LAPTOP);
    assert_eq!(rig.lease_holder(), Some(Holder::Node(rig.id(LAPTOP))));
    let started = rig.launches.0.lock().unwrap().clone();
    assert_eq!(started, [("S".to_owned(), LAPTOP.to_owned())]);
}

#[tokio::test]
async fn a_move_off_a_node_leaves_the_transcript_equal_by_digest_and_gives_the_lease_back() {
    let rig = Rig::new();
    let laptop = rig.node(LAPTOP).await;
    let file = rig.node_session(&laptop, LAPTOP).await;
    let before = digest(laptop.sessions.path(), &file.to_string_lossy());

    let moved = move_session(&rig.deps, "S", &Target::Central)
        .await
        .unwrap();

    assert_eq!(moved.digest, before);
    assert_eq!(digest(&rig.deps.sessions_root, &moved.file), before);
    assert_eq!(
        moved.file,
        rig.deps
            .sessions_root
            .join(BUCKET)
            .join(FILE)
            .to_string_lossy()
    );
    let local = rig.local.lock().unwrap();
    let child = &local.sessions["S"];
    assert!(child.running);
    assert_eq!(child.session.as_deref(), Some(moved.file.as_str()));
    assert_eq!(
        child.cwd.as_deref(),
        Some(&*rig.deps.roots[0].0.join("folders/S").to_string_lossy())
    );
    drop(local);
    assert!(!laptop.rpc.lock().unwrap().sessions.contains_key("S"));
    assert_eq!(rig.links.placed.get("S"), None);
    assert_eq!(rig.lease_holder(), Some(Holder::Central));
}

#[tokio::test]
async fn a_move_between_nodes_hands_the_lease_from_one_to_the_other() {
    let rig = Rig::new();
    let laptop = rig.node(LAPTOP).await;
    let desk = rig.node(DESK).await;
    let file = rig.node_session(&laptop, LAPTOP).await;
    let before = digest(laptop.sessions.path(), &file.to_string_lossy());

    let moved = move_session(&rig.deps, "S", &Target::Node(DESK.to_owned()))
        .await
        .unwrap();

    assert_eq!(running_on(&desk).await, moved.file);
    assert_eq!(digest(desk.sessions.path(), &moved.file), before);
    assert!(!laptop.rpc.lock().unwrap().sessions.contains_key("S"));
    assert_eq!(rig.links.placed.get("S").unwrap().node_name, DESK);
    assert_eq!(rig.lease_holder(), Some(Holder::Node(rig.id(DESK))));
}

#[tokio::test]
async fn a_move_asked_mid_turn_waits_for_the_quiet_point() {
    let rig = Rig::new();
    let _laptop = rig.node(LAPTOP).await;
    rig.central_session();
    rig.local
        .lock()
        .unwrap()
        .sessions
        .get_mut("S")
        .unwrap()
        .settled = Some(false);

    let deps = rig.deps.clone();
    let moving =
        tokio::spawn(
            async move { move_session(&deps, "S", &Target::Node(LAPTOP.to_owned())).await },
        );
    until(|| rig.local.lock().unwrap().status_reads >= 4).await;
    assert!(
        !rig.local
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|c| c.starts_with("stop")),
        "nothing stops mid-turn"
    );
    rig.local
        .lock()
        .unwrap()
        .sessions
        .get_mut("S")
        .unwrap()
        .settled = Some(true);

    let moved: Moved = moving.await.unwrap().unwrap();
    assert!(moved.waited_s >= 1.0, "{moved:?}");
    let calls = rig.local.lock().unwrap().calls.clone();
    assert!(
        calls.iter().any(|c| c == "stopForRelaunch S"),
        "the session resumes on its transcript, and on its temp directory: {calls:?}"
    );
    assert!(
        !calls.iter().any(|c| c == "stop S"),
        "a plain stop removes the temp directory the resumed conversation reads: {calls:?}"
    );
}

#[tokio::test]
async fn a_turn_that_never_ends_is_never_cut() {
    let rig = Rig::new();
    let _laptop = rig.node(LAPTOP).await;
    rig.central_session();
    rig.local
        .lock()
        .unwrap()
        .sessions
        .get_mut("S")
        .unwrap()
        .asking = true;

    let refused = move_session(&rig.deps, "S", &Target::Node(LAPTOP.to_owned()))
        .await
        .unwrap_err();

    assert!(refused.message().contains("still in a turn"), "{refused:?}");
    assert!(rig.local.lock().unwrap().sessions["S"].running);
    assert!(
        !rig.local
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|c| c.starts_with("stop"))
    );
}

#[tokio::test]
async fn a_service_with_on_move_stop_is_stopped_not_restarted() {
    let rig = Rig::new();
    let _laptop = rig.node(LAPTOP).await;
    rig.central_session();
    rig.service("a.r1", "S", 4242, Some("stop"));
    rig.service("a.r2", "S", 4343, Some("none"));
    rig.service("a.r3", "S", 4444, None);
    rig.service("b.r1", "Other", 4545, Some("stop"));

    let moved = move_session(&rig.deps, "S", &Target::Node(LAPTOP.to_owned()))
        .await
        .unwrap();

    assert_eq!(moved.stopped, ["bun run dev:4242"]);
    assert_eq!(moved.kept, ["bun run dev:4343"]);
    assert_eq!(moved.restart, ["bun run dev:4444"]);
    let mut killed = rig.killed.lock().unwrap().clone();
    killed.sort_unstable();
    assert_eq!(killed, [4242, 4444]);
}

#[tokio::test]
async fn a_confirmed_move_settles_services_even_when_its_row_write_fails() {
    let mut rig = Rig::new();
    let laptop = rig.node(LAPTOP).await;
    rig.central_session();
    rig.service("a.r1", "S", 4242, Some("stop"));
    rig.service("a.r2", "S", 4343, Some("none"));
    rig.service("a.r3", "S", 4444, None);
    rig.db
        .lock()
        .unwrap()
        .conn()
        .execute_batch("CREATE TABLE retained_move (session TEXT NOT NULL CHECK (session <> 'S'));")
        .unwrap();
    rig.deps.launches = Arc::new(FailingRetain {
        script: Arc::clone(&rig.launches),
        db: Arc::clone(&rig.db),
    });

    let err = move_session(&rig.deps, "S", &Target::Node(LAPTOP.to_owned()))
        .await
        .unwrap_err();

    assert!(err.message().contains("row could not be updated"), "{err}");
    assert!(err.message().contains("CHECK constraint failed"), "{err}");
    assert!(!rig.local.lock().unwrap().sessions.contains_key("S"));
    assert_eq!(rig.lease_holder(), Some(Holder::Node(rig.id(LAPTOP))));
    let mut killed = rig.killed.lock().unwrap().clone();
    killed.sort_unstable();
    assert_eq!(killed, [4242, 4444]);
    until(|| {
        laptop.rpc.lock().unwrap().calls.iter().any(|call| {
            call.starts_with("prompt S This session moved to") && call.contains("bun run dev:4444")
        })
    })
    .await;
    assert_eq!(
        laptop
            .rpc
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter(|call| call.starts_with("prompt S This session moved to"))
            .count(),
        1
    );
}

#[tokio::test]
async fn a_service_whose_on_move_is_no_policy_refuses_the_move_before_anything_stops() {
    let rig = Rig::new();
    let _laptop = rig.node(LAPTOP).await;
    rig.central_session();
    rig.service("a.r1", "S", 4242, Some("migrate"));

    let refused = move_session(&rig.deps, "S", &Target::Node(LAPTOP.to_owned()))
        .await
        .unwrap_err();

    assert!(
        refused.message().contains("restart, stop or none"),
        "{refused:?}"
    );
    assert!(rig.local.lock().unwrap().sessions["S"].running);
    assert!(rig.killed.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_offline_or_older_target_is_refused_with_its_reason_before_anything_stops() {
    let rig = Rig::new();
    let _old = rig.node_with(DESK, 0).await;
    rig.central_session();

    let offline = move_session(&rig.deps, "S", &Target::Node("ghost".to_owned()))
        .await
        .unwrap_err();
    assert!(
        offline
            .message()
            .starts_with("node_unavailable: node ghost is not online"),
        "{offline:?}"
    );
    let older = move_session(&rig.deps, "S", &Target::Node(DESK.to_owned()))
        .await
        .unwrap_err();
    assert!(
        older.message().contains("session move level 0 (2 needed)"),
        "a node below this central's level is refused before anything stops: {older:?}"
    );
    let same = move_session(&rig.deps, "S", &Target::Central)
        .await
        .unwrap_err();
    assert!(
        same.message().contains("runs on central already"),
        "{same:?}"
    );

    assert!(rig.local.lock().unwrap().sessions["S"].running);
    assert!(
        !rig.local
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|c| c.starts_with("stop"))
    );
}

#[tokio::test]
async fn an_unsupported_source_is_refused_without_stopping_it() {
    let rig = Rig::new();
    let laptop = rig.node_with(LAPTOP, MOVES - 1).await;
    rig.node_session(&laptop, LAPTOP).await;

    let err = move_session(&rig.deps, "S", &Target::Central)
        .await
        .unwrap_err();

    assert!(err.message().contains("session move level 1"), "{err}");
    let calls = laptop.rpc.lock().unwrap();
    assert!(calls.sessions["S"].running);
    assert!(!calls.calls.iter().any(|c| c.starts_with("stop")));
}

#[tokio::test]
async fn a_release_incompatible_endpoint_is_refused_without_stopping_the_source() {
    let rig = Rig::new();
    let laptop = rig.node(LAPTOP).await;
    let desk = rig.node(DESK).await;
    rig.node_session(&laptop, LAPTOP).await;

    for (node, name) in [(&desk, DESK), (&laptop, LAPTOP)] {
        let mut hello = rig.links.node_named(name).unwrap().hello.unwrap();
        hello.version = Some("0.0.0".to_owned());
        node.sender.send(Body::Hello(hello)).unwrap();
        until(|| !rig.links.node_named(name).unwrap().on_central_release).await;

        let target = if name == DESK {
            Target::Node(DESK.to_owned())
        } else {
            Target::Central
        };
        let err = move_session(&rig.deps, "S", &target).await.unwrap_err();
        assert!(
            err.message().contains(name) && err.message().contains("release"),
            "{err}"
        );
        let calls = laptop.rpc.lock().unwrap();
        assert!(calls.sessions["S"].running);
        assert!(!calls.calls.iter().any(|c| c.starts_with("stop")));
    }
}

#[tokio::test]
async fn a_destination_placement_refusal_restarts_the_source() {
    let rig = Rig::new();
    let laptop = rig.node(LAPTOP).await;
    let id = rig.id(LAPTOP);
    rig.links.placed.place("S", &id, LAPTOP, REPLICA).unwrap();
    rig.links.placed.park_node(&id, ParkReason::Silent, 1_000.0);
    rig.links.placed.choose("S", OfflineChoice::Fail).unwrap();
    let file = rig.central_session();

    let err = move_session(&rig.deps, "S", &Target::Node(LAPTOP.to_owned()))
        .await
        .unwrap_err();

    assert!(err.message().contains("was failed while"), "{err}");
    assert!(err.message().contains("runs on central again"), "{err}");
    let local = rig.local.lock().unwrap();
    assert!(local.sessions["S"].running);
    assert_eq!(local.sessions["S"].session.as_deref(), file.to_str());
    assert!(!laptop.rpc.lock().unwrap().sessions.contains_key("S"));
    assert_eq!(rig.lease_holder(), None);
}

#[tokio::test]
async fn a_definite_destination_start_refusal_rolls_back_its_placement_and_lease() {
    let mut rig = Rig::new();
    let laptop = rig.node(LAPTOP).await;
    let desk = rig.node(DESK).await;
    let file = rig.node_session(&laptop, LAPTOP).await;
    rig.deps.launches = Arc::new(HookedLaunch {
        script: Arc::clone(&rig.launches),
        hook: |on: &Place, spec: &mut SpawnSpec| {
            if on.name() == DESK {
                spec.env.clear();
            }
            Ok(())
        },
    });

    let err = move_session(&rig.deps, "S", &Target::Node(DESK.to_owned()))
        .await
        .unwrap_err();

    assert!(err.message().contains("runs on laptop-work-"), "{err}");
    assert_eq!(rig.links.placed.get("S").unwrap().node, rig.id(LAPTOP));
    assert_eq!(rig.lease_holder(), Some(Holder::Node(rig.id(LAPTOP))));
    assert_eq!(running_on(&laptop).await, file.to_string_lossy());
    assert!(!desk.rpc.lock().unwrap().sessions.contains_key("S"));
}

#[tokio::test]
async fn a_definite_start_refusal_does_not_remove_a_replacement_placement() {
    let mut rig = Rig::new();
    let laptop = rig.node(LAPTOP).await;
    rig.central_session();
    let links = Arc::clone(&rig.links);
    let id = rig.id(LAPTOP);
    rig.deps.launches = Arc::new(HookedLaunch {
        script: Arc::clone(&rig.launches),
        hook: move |on: &Place, _: &mut SpawnSpec| {
            assert_eq!(on.name(), LAPTOP);
            // The same names and replica do not make a replacement this move's placement.
            links.placed.unplace("S").unwrap();
            links.placed.place("S", &id, LAPTOP, REPLICA).unwrap();
            assert!(links.placed.rename("S", "replacement"));
            Err(Error::refused("scripted refusal"))
        },
    });

    let err = move_session(&rig.deps, "S", &Target::Node(LAPTOP.to_owned()))
        .await
        .unwrap_err();

    assert!(err.message().contains("scripted refusal"), "{err}");
    assert_eq!(rig.links.placed.get("S").unwrap().label, "replacement");
    assert!(!rig.local.lock().unwrap().sessions.contains_key("S"));
    assert!(!laptop.rpc.lock().unwrap().sessions.contains_key("S"));
}

#[tokio::test]
async fn rollback_never_releases_a_newer_lease_even_on_the_same_node() {
    let mut rig = Rig::new();
    let _laptop = rig.node(LAPTOP).await;
    rig.central_session();
    let db = Arc::clone(&rig.db);
    let id = rig.id(LAPTOP);
    let newer = Arc::new(Mutex::new(None));
    let observed = Arc::clone(&newer);
    rig.deps.launches = Arc::new(HookedLaunch {
        script: Arc::clone(&rig.launches),
        hook: move |on: &Place, _: &mut SpawnSpec| {
            assert_eq!(on.name(), LAPTOP);
            let db = db.lock().unwrap();
            let held = lease::current(&db, REPLICA).unwrap().unwrap();
            lease::release(&db, REPLICA, &id, held.epoch, 1_001.0).unwrap();
            let epoch = lease::acquire(&db, REPLICA, &id, 1_001.0).unwrap();
            *observed.lock().unwrap() = Some(epoch);
            Err(Error::refused("scripted refusal"))
        },
    });

    let err = move_session(&rig.deps, "S", &Target::Node(LAPTOP.to_owned()))
        .await
        .unwrap_err();

    assert!(err.message().contains("lease changed"), "{err}");
    let held = lease::current(&rig.db.lock().unwrap(), REPLICA)
        .unwrap()
        .unwrap();
    assert_eq!(held.holder, Holder::Node(rig.id(LAPTOP)));
    assert_eq!(Some(held.epoch), *newer.lock().unwrap());
    assert!(!rig.local.lock().unwrap().sessions.contains_key("S"));
}

#[tokio::test]
async fn an_unanswered_spawn_keeps_the_destination_and_does_not_restart_the_source() {
    let clock = Arc::new(LoseAck {
        clock: FakeClock::new(1_000.0),
        next: AtomicBool::new(false),
    });
    let mut rig = Rig::with_link_clock(clock.clone());
    let laptop = rig.node(LAPTOP).await;
    rig.central_session();
    rig.service("a.r1", "S", 4242, Some("stop"));
    rig.deps.launches = Arc::new(HookedLaunch {
        script: Arc::clone(&rig.launches),
        hook: move |on: &Place, _: &mut SpawnSpec| {
            assert_eq!(on.name(), LAPTOP);
            clock.next.store(true, Ordering::Relaxed);
            Ok(())
        },
    });

    let err = move_session(&rig.deps, "S", &Target::Node(LAPTOP.to_owned()))
        .await
        .unwrap_err();

    assert!(matches!(err, Error::Unanswered(_)), "{err}");
    running_on(&laptop).await;
    assert!(!rig.local.lock().unwrap().sessions.contains_key("S"));
    assert_eq!(rig.links.placed.get("S").unwrap().node, rig.id(LAPTOP));
    assert_eq!(rig.lease_holder(), Some(Holder::Node(rig.id(LAPTOP))));
    assert!(rig.killed.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_unanswered_stop_does_not_restart_the_source_or_start_the_destination() {
    let clock = Arc::new(LoseAck {
        clock: FakeClock::new(1_000.0),
        next: AtomicBool::new(false),
    });
    let rig = Rig::with_link_clock(clock.clone());
    let laptop = rig.node(LAPTOP).await;
    rig.node_session(&laptop, LAPTOP).await;
    clock.next.store(true, Ordering::Relaxed);

    let err = move_session(&rig.deps, "S", &Target::Central)
        .await
        .unwrap_err();

    assert!(matches!(err, Error::Unanswered(_)), "{err}");
    until(|| !laptop.rpc.lock().unwrap().sessions.contains_key("S")).await;
    assert!(!rig.local.lock().unwrap().sessions.contains_key("S"));
    assert_eq!(rig.links.placed.get("S").unwrap().node, rig.id(LAPTOP));
    assert_eq!(rig.lease_holder(), Some(Holder::Node(rig.id(LAPTOP))));
    assert!(rig.launches.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_parked_session_or_a_replica_leased_to_a_third_node_is_refused() {
    let rig = Rig::new();
    let laptop = rig.node(LAPTOP).await;
    let _desk = rig.node(DESK).await;
    rig.node_session(&laptop, LAPTOP).await;
    rig.links
        .placed
        .park_node(&rig.id(LAPTOP), ParkReason::Silent, 2_000.0);
    let parked = move_session(&rig.deps, "S", &Target::Central)
        .await
        .unwrap_err();
    assert!(parked.message().contains("is parked"), "{parked:?}");

    let central = Rig::new();
    let _laptop = central.node(LAPTOP).await;
    central.central_session();
    lease::acquire(
        &central.db.lock().unwrap(),
        REPLICA,
        &central.id(LAPTOP),
        1_000.0,
    )
    .unwrap();
    let leased = move_session(&central.deps, "S", &Target::Node(LAPTOP.to_owned()))
        .await
        .unwrap_err();
    assert!(leased.message().contains("is leased to node"), "{leased:?}");
    assert!(central.local.lock().unwrap().sessions["S"].running);
}

#[tokio::test]
async fn a_restore_that_fails_on_the_new_holder_leaves_the_session_running_where_it_was() {
    let rig = Rig::new();
    let laptop = rig.node(LAPTOP).await;
    let file = rig.central_session();
    // The node cannot write the bucket: a file stands where its directory goes.
    std::fs::write(laptop.sessions.path().join(BUCKET), "in the way").unwrap();

    let refused = move_session(&rig.deps, "S", &Target::Node(LAPTOP.to_owned()))
        .await
        .unwrap_err();

    assert!(refused.message().contains("did not move"), "{refused:?}");
    assert!(
        refused.message().contains("runs on central again"),
        "{refused:?}"
    );
    let local = rig.local.lock().unwrap();
    let child = &local.sessions["S"];
    assert!(child.running);
    assert_eq!(child.session.as_deref(), Some(&*file.to_string_lossy()));
    drop(local);
    assert!(!laptop.rpc.lock().unwrap().sessions.contains_key("S"));
    assert_eq!(rig.links.placed.get("S"), None);
    assert_eq!(rig.lease_holder(), None);
}

#[tokio::test]
async fn a_node_is_stopped_before_its_transcript_is_read_and_a_read_that_fails_restarts_it() {
    let rig = Rig::new();
    let laptop = rig.node(LAPTOP).await;
    let file = rig.node_session(&laptop, LAPTOP).await;
    // The transcript the node's status names is gone by the time the read arrives: the node must answer that, not
    // read a live child's file while the child still writes it.
    std::fs::remove_file(&file).unwrap();

    let refused = move_session(&rig.deps, "S", &Target::Central)
        .await
        .unwrap_err();

    assert!(refused.message().contains("did not move"), "{refused:?}");
    assert!(
        refused.message().contains("runs on laptop-work-"),
        "the session runs on the node it was already placed on: {refused:?}"
    );
    assert_eq!(running_on(&laptop).await, file.to_string_lossy());
    assert_eq!(rig.links.placed.get("S").unwrap().node, rig.id(LAPTOP));
    assert_eq!(rig.lease_holder(), Some(Holder::Node(rig.id(LAPTOP))));
}

#[tokio::test]
async fn a_recovering_spawn_blocks_replacement_before_and_after_a_missing_receipt() {
    let clock = Arc::new(FakeClock::new(1_000.0));
    let mut rig = Rig::with_link_clock(clock.clone());
    let laptop = rig.node(LAPTOP).await;
    let desk = rig.node(DESK).await;
    let file = rig.node_session(&laptop, LAPTOP).await;
    std::fs::remove_file(file).unwrap();
    let starting = Arc::new(tokio::sync::Notify::new());
    let signal = Arc::clone(&starting);
    rig.deps.launches = Arc::new(HookedLaunch {
        script: Arc::clone(&rig.launches),
        hook: move |on: &Place, _: &mut SpawnSpec| {
            assert_eq!(on.name(), LAPTOP);
            signal.notify_one();
            Ok(())
        },
    });
    let mut moving = std::pin::pin!(move_session(&rig.deps, "S", &Target::Central));
    tokio::select! {
        biased;
        outcome = &mut moving => panic!("recovery did not wait for the spawn: {outcome:?}"),
        () = starting.notified() => {}
    }
    let source = rig.id(LAPTOP);
    let destination = rig.id(DESK);
    let placed = &rig.links.placed;
    let old_report = |seq| EventBody {
        session: "S".to_owned(),
        seq,
        event: SessionEvent::Status {
            status: SessionStatus::not_running(None),
        },
    };

    placed.event(&source, LAPTOP, old_report(1));
    assert!(placed.place("S", &destination, DESK, REPLICA).is_err());
    assert!(placed.unplace("S").is_err());
    clock.advance(CALL_WITHIN);

    let err = moving.await.unwrap_err();
    assert!(matches!(err, Error::Unanswered(_)), "{err}");
    assert!(placed.stopping("S", AfterStop::Forget));
    placed.event(&source, LAPTOP, old_report(99));
    assert!(placed.place("S", &destination, DESK, REPLICA).is_err());
    assert_eq!(placed.get("S").unwrap().node, source);
    assert_eq!(rig.lease_holder(), Some(Holder::Node(source)));
    assert_eq!(
        desk.rpc.lock().unwrap().specs,
        Vec::<serde_json::Value>::new()
    );
    until(|| {
        placed
            .get("S")
            .and_then(|view| view.status)
            .is_some_and(|status| status.running)
    })
    .await;
}

#[tokio::test]
async fn a_spawn_that_cannot_be_sent_restores_its_claims_stopped_status() {
    let rig = Rig::new();
    let source = NodeId("disconnected".to_owned());
    let placement = &rig.links.placed;
    placement.place("S", &source, LAPTOP, REPLICA).unwrap();
    let stopped = SessionStatus::not_running(None);
    placement.event(
        &source,
        LAPTOP,
        EventBody {
            session: "S".to_owned(),
            seq: 1,
            event: SessionEvent::Status {
                status: stopped.clone(),
            },
        },
    );
    let (claim, _) = placement.claimed("S").unwrap();
    let spec = rig.launches.launch("S", &Place::Central).unwrap();

    let err = RemoteBackend::new(Arc::clone(&rig.links))
        .start_claimed(&spec, claim)
        .await
        .unwrap_err();

    assert!(matches!(err, Error::Unavailable(_)), "{err}");
    let (after, view) = placement.claimed("S").unwrap();
    assert_eq!(after, claim);
    assert_eq!(view.status, Some(stopped));
    placement
        .place("S", &NodeId("other".to_owned()), DESK, REPLICA)
        .unwrap();
}

#[tokio::test]
async fn a_second_transfer_of_a_moving_session_is_refused_rather_than_taking_its_frames() {
    let rig = Rig::new();
    let _laptop = rig.node(LAPTOP).await;
    let id = rig.id(LAPTOP);
    let mut first = rig
        .links
        .transfer_inbox("S", &id)
        .expect("the first transfer registers");

    let refused = rig.links.transfer_inbox("S", &id).unwrap_err();
    assert!(
        refused.message().contains("S is already moving"),
        "a second move would take the frames the first waits on: {refused:?}"
    );

    // The refused caller released nothing: the first move's channel is still open, so its next answer arrives
    // instead of looking like the node's connection ending.
    assert!(
        matches!(first.try_recv(), Err(TryRecvError::Empty)),
        "the refused second transfer must not close the first's inbox"
    );

    rig.links.transfer_done("S");
    assert!(
        matches!(first.try_recv(), Err(TryRecvError::Disconnected)),
        "the first's own release closes it"
    );
    rig.links
        .transfer_inbox("S", &id)
        .expect("once the first is over, the next registers");
}

#[tokio::test]
async fn a_node_to_central_move_whose_start_fails_restarts_it_on_the_node_it_left() {
    let rig = Rig::new();
    let laptop = rig.node(LAPTOP).await;
    let file = rig.node_session(&laptop, LAPTOP).await;
    // This machine cannot start it again: the restart after a failed start is what is under test.
    rig.local.lock().unwrap().refuse_start = true;

    let refused = move_session(&rig.deps, "S", &Target::Central)
        .await
        .unwrap_err();

    // Starting the landed copy failed; the move restores the source placement and resumes its own copy.
    assert!(refused.message().contains("did not move"), "{refused:?}");
    assert!(
        refused.message().contains("runs on laptop-work-"),
        "{refused:?}"
    );
    let placed = rig.links.placed.get("S").expect("placed on the node again");
    assert_eq!(placed.node_name, LAPTOP);
    assert_eq!(running_on(&laptop).await, file.to_string_lossy());
}

#[test]
fn an_answer_out_of_turn_names_what_came() {
    let refused = out_of_turn(
        "desk",
        &SessionOp::Piece {
            path: "a.jsonl".to_owned(),
            sha256: crate::node::replica::sha256(b"x"),
            total_bytes: 1,
            offset: 0,
            data: "eA==".to_owned(),
        },
    );
    assert_eq!(
        refused.message(),
        "node desk answered a transfer with a piece out of turn"
    );
}

#[test]
fn a_gathered_transcript_is_refused_unless_every_byte_matches_its_manifest() {
    let good = b"{\"type\":\"session\"}\n";
    let file = |bytes: &[u8]| SessionFile {
        path: "a.jsonl".to_owned(),
        size: u64::try_from(bytes.len()).unwrap(),
        sha256: crate::node::replica::sha256(bytes),
    };
    let files = vec![file(good)];
    let mut gathered = Gathered::new(BUCKET, files.clone()).unwrap();
    gathered
        .piece("a.jsonl", 0, &STANDARD.encode(good))
        .unwrap();
    let copy = gathered.finish().unwrap();
    assert_eq!(copy.bytes, [good.to_vec()]);

    let mut lying = Gathered::new(BUCKET, files).unwrap();
    lying
        .piece("a.jsonl", 0, &STANDARD.encode(b"{\"type\":\"other\"}!!\n"))
        .unwrap();
    let refused = lying.finish().unwrap_err();
    assert!(
        refused.message().contains("not the manifest's"),
        "{refused:?}"
    );
}

#[test]
fn a_gathered_transcript_is_bounded_by_the_sizes_its_manifest_declares() {
    let good = b"{\"type\":\"session\"}\n";
    let file = SessionFile {
        path: "a.jsonl".to_owned(),
        size: u64::try_from(good.len()).unwrap(),
        sha256: crate::node::replica::sha256(good),
    };
    let mut gathered = Gathered::new(BUCKET, vec![file]).unwrap();

    // A piece past the size its manifest named is refused as it arrives, not when the transfer ends: the caller's
    // copy is in memory, so the node's own claim bounds what it may make the central hold.
    let past = gathered
        .piece(
            "a.jsonl",
            0,
            &STANDARD.encode(b"{\"type\":\"session\"}\nand more\n"),
        )
        .unwrap_err();
    assert!(
        past.message().contains("past the 19 its manifest named"),
        "{past:?}"
    );
    assert_eq!(gathered.bytes[0].len(), 0, "nothing was kept");

    // A manifest past what a move carries is refused before a byte travels.
    let huge = SessionFile {
        path: "a.jsonl".to_owned(),
        size: transcript::TRANSCRIPT_MAX_BYTES + 1,
        sha256: crate::node::replica::sha256(good),
    };
    let refused = Gathered::new(BUCKET, vec![huge]).unwrap_err();
    assert!(refused.message().contains("past the"), "{refused:?}");
}

#[tokio::test]
async fn a_second_move_of_the_same_session_is_refused_before_anything_stops() {
    let rig = Rig::new();
    let laptop = rig.node(LAPTOP).await;
    rig.central_session();
    // The first move holds the session's claim, as it does from `move_session`'s first line to its last.
    let moving = rig.deps.links.begin_move("S").unwrap();

    let refused = move_session(&rig.deps, "S", &Target::Node(LAPTOP.to_owned()))
        .await
        .unwrap_err();
    assert!(
        refused
            .message()
            .contains("S is already moving: one move of a session runs at a time"),
        "a second move would stop a child the first is carrying: {refused:?}"
    );
    assert!(rig.local.lock().unwrap().sessions["S"].running);
    assert!(!laptop.rpc.lock().unwrap().sessions.contains_key("S"));

    drop(moving);
    move_session(&rig.deps, "S", &Target::Node(LAPTOP.to_owned()))
        .await
        .expect("once the first is over, the next moves it");
}

#[tokio::test]
async fn a_move_refused_a_node_transfer_stops_nothing_and_restarts_nothing() {
    let rig = Rig::new();
    let laptop = rig.node(LAPTOP).await;
    let file = rig.node_session(&laptop, LAPTOP).await;
    let id = rig.id(LAPTOP);
    let place = Place::Node {
        id: id.clone(),
        name: LAPTOP.to_owned(),
    };
    // Another move holds this session's transfer, as one does from its first frame to its last.
    let _held = rig
        .links
        .transfer_inbox("S", &id)
        .expect("the first move registers");

    let (claim, _) = rig.links.placed.claimed("S").unwrap();
    let refused = stop_and_copy_transcript(
        &rig.deps,
        "S",
        &place,
        REPLICA,
        &file.to_string_lossy(),
        Some(claim),
    )
    .await
    .unwrap_err();

    assert!(
        refused.message().contains("S is already moving"),
        "{refused:?}"
    );
    // The stop sits after the registration: a move refused the transfer stopped nothing, so `back` is never
    // reached and no second child is spawned on a transcript the first move is landing on the target.
    let calls = laptop.rpc.lock().unwrap().calls.clone();
    assert!(
        !calls.iter().any(|c| c.starts_with("stop")),
        "a refused transfer stops nothing: {calls:?}"
    );
    let running = rig
        .links
        .placed
        .get("S")
        .and_then(|p| p.status)
        .is_some_and(|s| s.running);
    assert!(
        running,
        "the session still runs on the node the first move holds it on"
    );
}

impl Rig {
    /// `S` moved to `LAPTOP` from `cwd`: where it lands on the node, or why it does not move. Refreshes `S`, which
    /// an earlier move left on the node.
    async fn move_from(&self, cwd: &Path, laptop: &FakeNode) -> Result<Moved, String> {
        let file = write_transcript(&self.deps.sessions_root);
        {
            let mut local = self.local.lock().unwrap();
            let child = local.child("S");
            child.cwd = Some(cwd.to_string_lossy().into_owned());
            child.session = Some(file.to_string_lossy().into_owned());
        }
        self.links.placed.forget("S");
        laptop.rpc.lock().unwrap().sessions.clear();
        move_session(&self.deps, "S", &Target::Node(LAPTOP.to_owned()))
            .await
            .map_err(|e| e.message().to_owned())
    }
}

#[tokio::test]
async fn a_central_session_s_cwd_is_a_replica_under_one_of_this_machine_s_roots() {
    let rig = Rig::new();
    let laptop = rig.node(LAPTOP).await;
    let worktrees = rig.deps.roots[1].0.clone();
    let moved = rig
        .move_from(&worktrees.join("dist-t9-session-move"), &laptop)
        .await
        .unwrap();
    assert_eq!(moved.replica, "worktrees/dist-t9-session-move");
    let home = rig.deps.roots[0].0.clone();
    let moved = rig
        .move_from(&home.join("folders/notes"), &laptop)
        .await
        .unwrap();
    assert_eq!(moved.replica, "folders/notes");

    let refused = rig
        .move_from(Path::new("/srv/elsewhere"), &laptop)
        .await
        .unwrap_err();
    assert!(
        refused.contains("is in no replica of this machine"),
        "{refused}"
    );
    let refused = rig
        .move_from(&rig.deps.roots[0].0, &laptop)
        .await
        .unwrap_err();
    assert!(
        refused.contains("is in no replica of this machine"),
        "{refused}"
    );
}

#[test]
fn a_replica_lands_where_its_prefix_puts_it() {
    let root = tempfile::tempdir().unwrap();
    let deps = |roots: Vec<(PathBuf, PathBuf)>| MoveDeps {
        rpc: Arc::new(FakeHost::new()),
        links: Links::on_testdb(Arc::new(FakeClock::new(1_000.0))),
        db: Arc::new(Mutex::new(testdb())),
        sessions_root: PathBuf::from("/agent/sessions"),
        roots,
        processes: PathBuf::from("/state/processes"),
        launches: Arc::new(Script::default()),
        kill: Arc::new(|_| {}),
        clock: Arc::new(FakeClock::new(1_000.0)),
    };
    let both = || {
        deps(vec![
            (root.path().join("home"), PathBuf::new()),
            (root.path().join("worktrees"), PathBuf::from("worktrees")),
        ])
    };
    let at = both();
    assert_eq!(
        replica_path(&at, "folders/notes"),
        root.path().join("home/folders/notes")
    );
    assert_eq!(
        replica_path(&at, "worktrees/dist-t9"),
        root.path().join("worktrees/dist-t9"),
        "a worktree, under the worktrees root"
    );
    assert_eq!(
        replica_path(
            &deps(vec![(root.path().join("worktrees"), PathBuf::new())]),
            "notes"
        ),
        root.path().join("worktrees/notes"),
        "the root with no prefix when none carries it"
    );
    assert_eq!(replica_path(&deps(Vec::new()), "notes"), Path::new("notes"));
}

#[test]
fn a_target_and_a_policy_read_as_the_verb_writes_them() {
    assert_eq!(Target::parse("central").unwrap(), Target::Central);
    assert_eq!(
        Target::parse(LAPTOP).unwrap(),
        Target::Node(LAPTOP.to_owned())
    );
    assert!(Target::parse("").is_err());
    assert_eq!(OnMove::of(None).unwrap(), OnMove::Restart);
    for policy in [OnMove::Restart, OnMove::Stop, OnMove::None] {
        assert_eq!(OnMove::of(Some(policy.as_str())).unwrap(), policy);
    }
    assert!(OnMove::of(Some("migrate")).is_err());
}

#[tokio::test]
async fn a_local_home_reopened_during_copy_is_neither_bounced_nor_placed_remotely() {
    let rig = Rig::new();
    let laptop = rig.node(LAPTOP).await;
    rig.central_session();

    let target = Target::Node(LAPTOP.to_owned());
    let mut moving = std::pin::pin!(move_session(&rig.deps, "S", &target));
    // The local fake completes synchronously. The first pending poll is the remote transfer, after the source stop.
    std::future::poll_fn(|cx| {
        assert!(moving.as_mut().poll(cx).is_pending());
        std::task::Poll::Ready(())
    })
    .await;
    assert!(!rig.local.lock().unwrap().sessions.contains_key("S"));
    let host = crate::session_host::RpcHost::new(Arc::clone(&rig.deps.rpc), Arc::clone(&rig.db));
    crate::session_host::SessionHost::open_home(&host, "/reopened", "reopened", "S")
        .await
        .unwrap();

    let err = moving.await.unwrap_err();
    assert!(
        err.message().contains("has a home on this machine already"),
        "{err}"
    );
    let local = rig.local.lock().unwrap();
    let reopened = &local.sessions["S"];
    assert_eq!(reopened.cwd.as_deref(), Some("/reopened"));
    assert_eq!(reopened.label, "reopened");
    assert!(
        !reopened.running,
        "the move must not start a child in the new home"
    );
    assert!(
        local.specs.is_empty(),
        "the move must not recover into the new home"
    );
    assert_eq!(
        laptop.rpc.lock().unwrap().specs,
        Vec::<serde_json::Value>::new()
    );
    assert_eq!(rig.links.placed.get("S"), None);
    assert_eq!(rig.lease_holder(), None);
}

#[tokio::test]
async fn an_unanswered_move_records_the_retained_node_instead_of_the_central_transcript() {
    let clock = Arc::new(LoseAck {
        clock: FakeClock::new(1_000.0),
        next: AtomicBool::new(false),
    });
    let mut rig = Rig::with_link_clock(clock.clone());
    let laptop = rig.node(LAPTOP).await;
    rig.central_session();
    rig.deps.launches = Arc::new(HookedLaunch {
        script: Arc::clone(&rig.launches),
        hook: move |_: &Place, _: &mut SpawnSpec| {
            clock.next.store(true, Ordering::Relaxed);
            Ok(())
        },
    });

    let err = move_session(&rig.deps, "S", &Target::Node(LAPTOP.to_owned()))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Unanswered(_)), "{err}");
    let file = running_on(&laptop).await;
    let retry = move_session(&rig.deps, "S", &Target::Node(LAPTOP.to_owned()))
        .await
        .unwrap_err();
    assert!(retry.message().contains("already"), "{retry}");
    assert_eq!(
        *rig.launches.1.lock().unwrap(),
        [(
            Place::Node {
                id: rig.id(LAPTOP),
                name: LAPTOP.to_owned(),
            },
            file
        )]
    );
}

#[tokio::test]
async fn a_replacement_placement_does_not_inherit_the_moved_transcript_policy() {
    let mut rig = Rig::new();
    let laptop = rig.node(LAPTOP).await;
    rig.central_session();
    rig.service("a.r1", "S", 4242, Some("stop"));
    let starting = Arc::new(tokio::sync::Notify::new());
    let signal = Arc::clone(&starting);
    rig.deps.launches = Arc::new(HookedLaunch {
        script: Arc::clone(&rig.launches),
        hook: move |_: &Place, _: &mut SpawnSpec| {
            signal.notify_one();
            Ok(())
        },
    });
    let target = Target::Node(LAPTOP.to_owned());
    let mut moving = std::pin::pin!(move_session(&rig.deps, "S", &target));
    tokio::select! {
        biased;
        outcome = &mut moving => panic!("the move finished before the placement was replaced: {outcome:?}"),
        () = starting.notified() => {}
    }
    // Simulate an explicit collision-driven removal, not a normal unplace (which the spawn now fences).
    let placed = &rig.links.placed;
    placed.forget("S");
    placed.place("S", &rig.id(LAPTOP), LAPTOP, REPLICA).unwrap();
    assert!(placed.rename("S", "replacement"));

    let err = moving.await.unwrap_err();
    assert!(err.message().contains("placement changed"), "{err}");
    assert_eq!(placed.get("S").unwrap().label, "replacement");
    running_on(&laptop).await;
    assert!(rig.launches.1.lock().unwrap().is_empty());
    assert!(rig.killed.lock().unwrap().is_empty());
}
