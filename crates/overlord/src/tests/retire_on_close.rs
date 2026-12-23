//! A closed ticket's worktree (`swarm::retire_on_close`): once its holder is retired, a clean worktree is removed with
//! `git worktree remove` (its branch kept); a dirty one is kept and its build output trimmed; one whose holder still
//! works on another ticket or whose home closure failed is left alone.

use std::collections::BTreeMap;
use std::future::{Future, poll_fn, ready};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::Duration;

use crate::future::BoxFuture;
use crate::node::channel::CentralKey;
use crate::node::enroll::{issue, redeem};
use crate::node::identity::{NodeIdentity, generate_key, public_key};
use crate::node::link::{CALL_WITHIN, Links};
use crate::node::offline::ParkReason;
use crate::node::placed::AfterStop;
use crate::node::wire::Wire;
use crate::rpc::backend::Backend;
use crate::rpc::fake::FakeHost;
use crate::rpc::remote::{RemoteBackend, Routed};
use crate::session_files::session::SessionModel;
use crate::session_host::{ForegroundProcess, Home, Launch, SessionHost, SessionPane};
use crate::store::sessions::{
    NewSession, RecordedModel, add_node_session, add_worker, node_sessions, read_session,
};
use crate::store::tickets::{self, NewTicket};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::swarm::Swarm;
use crate::swarm::retire_on_close::RetireSession;
use crate::swarm::tickets::CloseHook;
use crate::trim::{CACHEDIR_SIGNATURE, CACHEDIR_TAG};
use overlord_core::clock::FakeClock;
use overlord_core::exec::{Call, Exec, FakeExec, Ran};
use overlord_core::{Env, Error, FixedClock, RealExec};
use overlord_db::{Db, testdb};
use overlord_node_proto::enroll::ChallengeOffer;
use overlord_node_proto::session::SessionStatus;
use overlord_node_proto::{
    AckBody, Body, ErrorBody, ErrorCode, EventBody, Frame, FrameId, NodeId, SessionEvent, decode,
};

const KEY: &str = "/test/workspace";
const T0: f64 = 1_800_000_000.0;

struct Fx {
    _tmp: tempfile::TempDir,
    repo: PathBuf,
    worktree: PathBuf,
    brief: PathBuf,
    exec: Arc<RealExec>,
    swarm: Swarm,
}

fn git(exec: &RealExec, dir: &Path, args: &[&str]) -> String {
    let mut words = vec![
        "git",
        "-C",
        dir.to_str().unwrap(),
        "-c",
        "user.email=t@w",
        "-c",
        "user.name=t",
    ];
    words.extend_from_slice(args);
    let ran = exec.run(&Call::new(words));
    assert_eq!(ran.code, 0, "git {args:?}: {}", ran.err);
    ran.out
}

/// A Cargo-like `target` at `dir`: its tag and an artifact.
fn cargo_target(dir: &Path) {
    std::fs::create_dir_all(dir.join("debug")).unwrap();
    std::fs::write(dir.join("debug/libx.rlib"), vec![7u8; 4096]).unwrap();
    std::fs::write(dir.join(CACHEDIR_TAG), format!("{CACHEDIR_SIGNATURE}\n")).unwrap();
}

fn worker_swarm(
    home: &Path,
    repo: &Path,
    worktree: &Path,
    host: impl Backend + 'static,
) -> (Swarm, PathBuf) {
    std::fs::create_dir_all(home).unwrap();
    let brief = home.join("ann.md");
    std::fs::write(&brief, "synthetic brief\n").unwrap();
    let env = Env::empty()
        .with("HOME", home.to_str().unwrap())
        .with("OVERLORD_STATE_DIR", home.to_str().unwrap())
        .with("OVERLORD_UNDER_TEST", "1");
    let db = testdb();
    init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
    add_worker(
        &db,
        KEY,
        NewSession {
            name: "Ann",
            pane: Some("Ann"),
            brief: brief.to_str(),
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    tickets::add(
        &db,
        KEY,
        &NewTicket {
            slug: "fix",
            title: "T",
            session: Some("Ann"),
            repo: repo.to_str(),
            worktree: worktree.to_str(),
            branch: Some("feat/fix"),
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
    let swarm = Swarm::of(db, &env, Arc::new(FixedClock::new(T0)), Arc::new(host)).unwrap();
    (swarm, brief)
}

async fn close(swarm: &Swarm, exec: Arc<dyn Exec>) -> Result<(), Error> {
    let closed =
        tickets::close(&swarm.db(), KEY, "fix", "Lead", "closed by Lead", T0 + 1.0).unwrap();
    RetireSession { exec: Some(exec) }
        .run(swarm, KEY, &closed)
        .await
}

fn retired(swarm: &Swarm) -> bool {
    read_session(&swarm.db(), KEY, "Ann")
        .unwrap()
        .unwrap()
        .retired_ts
        .is_some()
}

impl Fx {
    /// An isolated git repository ignoring `target/`, with a built `target` in the ticket's linked worktree.
    fn new(listed: bool) -> Fx {
        let tmp = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(tmp.path()).unwrap();
        let exec = Arc::new(RealExec::new(Env::for_tests()));
        let repo = dir.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        git(&exec, &repo, &["init", "-q", "-b", "main"]);
        std::fs::write(repo.join(".gitignore"), "target/\n").unwrap();
        git(&exec, &repo, &["add", ".gitignore"]);
        git(&exec, &repo, &["commit", "-q", "-m", "init"]);
        let worktree = dir.join("worktrees/repo/fix");
        git(
            &exec,
            &repo,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "feat/fix",
                worktree.to_str().unwrap(),
            ],
        );
        cargo_target(&worktree.join("target"));

        let host = FakeHost::new();
        if listed {
            host.rpc().child("Ann");
        }
        let (swarm, brief) = worker_swarm(&dir.join("home"), &repo, &worktree, host);
        Fx {
            _tmp: tmp,
            repo,
            worktree,
            brief,
            exec,
            swarm,
        }
    }

    fn listed(&self) -> bool {
        git(&self.exec, &self.repo, &["worktree", "list", "--porcelain"])
            .contains(self.worktree.to_str().unwrap())
    }
}

#[tokio::test]
async fn a_clean_worktree_goes_with_its_retired_holder_and_its_branch_stays() {
    let fx = Fx::new(true);
    close(&fx.swarm, fx.exec.clone()).await.unwrap();
    assert!(retired(&fx.swarm));
    assert!(!fx.swarm.host.homes().await.unwrap().contains_key("Ann"));
    assert!(!fx.brief.exists());
    assert!(!fx.worktree.exists());
    assert!(!fx.listed());
    assert_eq!(
        git(&fx.exec, &fx.repo, &["branch", "--list", "feat/fix"]).trim(),
        "feat/fix"
    );
}

#[tokio::test]
async fn an_absent_home_allows_retirement_and_trimming_a_dirty_worktree() {
    let fx = Fx::new(false);
    std::fs::write(fx.worktree.join("notes.md"), "not committed\n").unwrap();
    close(&fx.swarm, fx.exec.clone()).await.unwrap();
    assert!(retired(&fx.swarm));
    assert!(!fx.brief.exists());
    assert!(fx.listed());
    assert!(fx.worktree.join("notes.md").exists());
    assert!(!fx.worktree.join("target").exists());
}

#[tokio::test]
async fn a_worktree_whose_holder_still_works_on_another_ticket_is_left_alone() {
    let fx = Fx::new(true);
    tickets::add(
        &fx.swarm.db(),
        KEY,
        &NewTicket {
            slug: "next",
            title: "T",
            session: Some("Ann"),
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
    close(&fx.swarm, fx.exec.clone()).await.unwrap();
    assert!(!retired(&fx.swarm));
    assert!(fx.swarm.host.homes().await.unwrap().contains_key("Ann"));
    assert!(fx.brief.exists());
    assert!(fx.listed());
    assert!(fx.worktree.join("target").is_dir());
}

/// An authenticated, in-memory node whose admission ACK and child status are driven independently.
struct RemoteRetirement {
    _tmp: tempfile::TempDir,
    swarm: Swarm,
    brief: PathBuf,
    target: PathBuf,
    exec: Arc<FakeExec>,
    links: Arc<Links>,
    link_db: Arc<Mutex<Db>>,
    clock: FakeClock,
    node: NodeId,
    wire: Wire,
}

const SYNTHETIC_REPLY: Duration = Duration::from_secs(3);

impl RemoteRetirement {
    async fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(tmp.path()).unwrap();
        let worktree = dir.join("worktrees/repo/fix");
        let target = worktree.join("target");
        cargo_target(&target);
        let exec = Arc::new(
            FakeExec::new()
                .on(
                    "worktree list --porcelain",
                    Ran::ok(format!("worktree {}\n", worktree.display())),
                )
                .on("status --porcelain", Ran::ok("?? notes.txt\n")),
        );

        let registry = testdb();
        let key = generate_key().unwrap();
        let code = issue(&registry, "test-node", 100.0).unwrap();
        let node = redeem(
            &registry,
            &code.code,
            &public_key(&key).unwrap(),
            "hub-instance",
            101.0,
        )
        .unwrap();
        let identity = NodeIdentity::new("http://central.test", node.clone(), &key).unwrap();
        let link_db = testdb();
        init_workspace(&link_db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
        add_node_session(
            &link_db,
            KEY,
            "Ann",
            "test-node",
            Some(RecordedModel::Legacy("test/model")),
            T0,
        )
        .unwrap();
        let link_db = Arc::new(Mutex::new(link_db));
        let clock = FakeClock::new(1_000.0);
        let links = Links::new(
            Arc::new(clock.clone()),
            Arc::clone(&link_db),
            dir.join("mirrors"),
            Arc::new(CentralKey::generate().unwrap()),
        )
        .unwrap();
        let (mut wire, central) = Wire::pair();
        let registry = Arc::new(Mutex::new(registry));
        let served = Arc::clone(&links);
        tokio::spawn(async move { served.serve(&registry, central).await });

        let offer: ChallengeOffer = serde_json::from_str(
            &tokio::time::timeout(SYNTHETIC_REPLY, wire.rx.recv())
                .await
                .unwrap()
                .unwrap(),
        )
        .unwrap();
        assert!(wire.send(serde_json::to_string(&identity.answer(&offer.challenge)).unwrap()));
        links
            .placed
            .place("Ann", &node, "test-node", "repo")
            .unwrap();
        let (swarm, brief) = worker_swarm(
            &dir.join("home"),
            &dir.join("repo"),
            &worktree,
            Routed::new(Arc::new(FakeHost::new()), Arc::clone(&links)),
        );
        let mut fixture = Self {
            _tmp: tmp,
            swarm,
            brief,
            target,
            exec,
            links,
            link_db,
            clock,
            node,
            wire,
        };
        assert_eq!(
            fixture.frame().await.body,
            Body::Ack(AckBody { through: 0 })
        );
        fixture.status(1, true).await;
        fixture
    }

    async fn frame(&mut self) -> Frame {
        decode(
            &tokio::time::timeout(SYNTHETIC_REPLY, self.wire.rx.recv())
                .await
                .unwrap()
                .unwrap(),
        )
        .unwrap()
    }

    fn send(&self, seq: u64, body: Body) {
        let frame = Frame::new(FrameId(format!("n{seq}")), seq, self.node.clone(), body);
        assert!(self.wire.send(serde_json::to_string(&frame).unwrap()));
    }

    async fn status(&mut self, seq: u64, running: bool) {
        let mut status = SessionStatus::not_running(None);
        status.running = running;
        status.pid = running.then_some(501);
        self.send(
            seq,
            Body::Event(EventBody {
                session: "Ann".to_owned(),
                seq,
                event: SessionEvent::Status { status },
            }),
        );
        assert_eq!(self.frame().await.body, Body::Ack(AckBody { through: seq }));
    }

    async fn stop_frame(
        &mut self,
        stopping: Pin<&mut impl Future<Output = Result<(), Error>>>,
    ) -> Frame {
        let frame = tokio::select! {
            result = stopping => panic!("stop returned before delivery: {result:?}"),
            frame = self.frame() => frame,
        };
        assert!(matches!(&frame.body, Body::Stop(stop) if stop.session == "Ann"));
        frame
    }

    async fn ack(&mut self, seq: u64, through: u64) {
        self.send(seq, Body::Ack(AckBody { through }));
        assert_eq!(self.frame().await.body, Body::Ack(AckBody { through: seq }));
    }

    fn has_node_membership(&self) -> bool {
        node_sessions(&self.link_db.lock().unwrap(), KEY)
            .unwrap()
            .contains_key("Ann")
    }

    fn assert_no_outgoing(&mut self) {
        assert!(matches!(
            self.wire.rx.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Empty)
        ));
    }

    async fn assert_waiting(closing: Pin<&mut impl Future<Output = Result<(), Error>>>) {
        let mut closing = closing;
        assert!(
            poll_fn(|cx| Poll::Ready(closing.as_mut().poll(cx)))
                .await
                .is_pending()
        );
    }

    fn assert_preserved(&self) {
        assert!(!retired(&self.swarm));
        assert!(self.brief.is_file());
        assert!(self.target.join("debug/libx.rlib").is_file());
        assert!(self.exec.calls().is_empty());
    }
}

#[tokio::test]
async fn exact_retirement_refuses_running_stopped_and_parked_node_placements_without_a_stop_frame()
{
    for parked in [None, Some(false), Some(true)] {
        let mut fx = RemoteRetirement::new().await;
        let (claim, _) = fx.links.placed.claimed("Ann").unwrap();

        if let Some(parked) = parked {
            fx.status(2, false).await;
            if parked {
                fx.links.placed.park_node(&fx.node, ParkReason::Silent, T0);
            }
        }
        let error = close(&fx.swarm, fx.exec.clone()).await.unwrap_err();
        assert_eq!(
            error,
            Error::refused("Ann: node home closure cannot be confirmed for retirement")
        );
        assert!(fx.links.placed.has_claim("Ann", Some(claim)));
        assert!(fx.has_node_membership());
        fx.assert_preserved();
        fx.assert_no_outgoing();
    }
}

#[tokio::test]
async fn legacy_node_stop_retires_membership_only_after_its_own_admission_even_if_status_arrives_first()
 {
    for lose_ack in [false, true] {
        let mut fx = RemoteRetirement::new().await;
        let (claim, _) = fx.links.placed.claimed("Ann").unwrap();
        let remote = RemoteBackend::new(Arc::clone(&fx.links));
        let stopping = remote.stop_node_member("Ann", claim, KEY, T0);
        tokio::pin!(stopping);
        let first = fx.stop_frame(stopping.as_mut()).await;
        fx.status(2, false).await;
        assert!(fx.links.placed.has_claim("Ann", Some(claim)));
        assert!(fx.has_node_membership());

        if lose_ack {
            fx.clock.advance(CALL_WITHIN);
            let error = stopping.await.unwrap_err();
            assert!(matches!(error, Error::Unanswered(_)), "{error}");
            assert!(fx.links.placed.has_claim("Ann", Some(claim)));
            assert!(fx.has_node_membership());

            let retry = remote.stop_node_member("Ann", claim, KEY, T0);
            tokio::pin!(retry);
            let second = fx.stop_frame(retry.as_mut()).await;
            fx.ack(3, first.seq).await;
            RemoteRetirement::assert_waiting(retry.as_mut()).await;
            assert!(fx.has_node_membership());
            fx.status(4, false).await;
            fx.ack(5, second.seq).await;
            retry.await.unwrap();
        } else {
            fx.ack(3, first.seq).await;
            stopping.await.unwrap();
        }

        assert!(!fx.has_node_membership());
        assert!(fx.links.placed.get("Ann").is_none());
        fx.assert_preserved();
    }
}

#[tokio::test]
async fn a_move_stop_without_child_exit_keeps_an_explicit_stop_retryable() {
    for move_admitted in [false, true] {
        let mut fx = RemoteRetirement::new().await;
        let (claim, _) = fx.links.placed.claimed("Ann").unwrap();
        let remote = RemoteBackend::new(Arc::clone(&fx.links));
        let moving = remote.stop_claimed("Ann", claim, AfterStop::Keep);
        tokio::pin!(moving);
        let first = fx.stop_frame(moving.as_mut()).await;
        if move_admitted {
            fx.ack(2, first.seq).await;
            moving.await.unwrap();
        } else {
            fx.clock.advance(CALL_WITHIN);
            assert!(matches!(moving.await, Err(Error::Unanswered(_))));
        }
        assert!(fx.has_node_membership());
        assert!(fx.links.placed.get("Ann").unwrap().status.unwrap().running);

        let stopping = remote.stop_node_member("Ann", claim, KEY, T0);
        tokio::pin!(stopping);
        let second = fx.stop_frame(stopping.as_mut()).await;
        if !move_admitted {
            fx.ack(2, first.seq).await;
        }
        RemoteRetirement::assert_waiting(stopping.as_mut()).await;
        assert!(fx.has_node_membership());
        fx.status(3, false).await;
        fx.ack(4, second.seq).await;
        stopping.await.unwrap();
        assert!(!fx.has_node_membership());
        assert!(fx.links.placed.get("Ann").is_none());
        fx.assert_preserved();
    }
}

#[tokio::test]
async fn a_refusal_releases_the_node_stop_but_an_ack_cannot_retire_a_replacement() {
    let mut fx = RemoteRetirement::new().await;
    let (claim, _) = fx.links.placed.claimed("Ann").unwrap();
    let remote = RemoteBackend::new(Arc::clone(&fx.links));
    let stopping = remote.stop_node_member("Ann", claim, KEY, T0);
    tokio::pin!(stopping);
    let first = fx.stop_frame(stopping.as_mut()).await;
    fx.send(
        2,
        Body::Error(ErrorBody {
            code: ErrorCode::NodeUnavailable,
            of: Some(first.id),
            majors: Vec::new(),
            detail: "node is stopping".to_owned(),
        }),
    );
    assert_eq!(fx.frame().await.body, Body::Ack(AckBody { through: 2 }));
    assert!(
        stopping
            .await
            .unwrap_err()
            .message()
            .contains("node is stopping")
    );

    let retry = remote.stop_node_member("Ann", claim, KEY, T0);
    tokio::pin!(retry);
    let second = fx.stop_frame(retry.as_mut()).await;
    fx.links.placed.forget("Ann");
    fx.links
        .placed
        .place("Ann", &fx.node, "test-node", "replacement")
        .unwrap();
    fx.ack(3, second.seq).await;
    let error = retry.await.unwrap_err();
    assert_eq!(
        error,
        Error::refused("Ann: placement changed during the node stop")
    );
    assert_eq!(fx.links.placed.get("Ann").unwrap().replica, "replacement");
    assert!(fx.has_node_membership());
}

#[derive(Debug, Clone, Copy)]
enum FailedClose {
    Refused,
    StillListed,
    UnknownBeforeStop,
    UnknownAfterStop,
}

#[derive(Debug)]
struct UnclosedHome {
    outcome: FailedClose,
    stop_requested: AtomicBool,
}

fn unexpected_host_call<T: Send + 'static>() -> BoxFuture<'static, T> {
    Box::pin(ready(Err(Error::refused("unexpected test host call"))))
}

impl SessionHost for UnclosedHome {
    fn homes(&self) -> BoxFuture<'_, BTreeMap<String, String>> {
        let unavailable = match self.outcome {
            FailedClose::UnknownBeforeStop => true,
            FailedClose::UnknownAfterStop => self.stop_requested.load(Ordering::Relaxed),
            FailedClose::Refused | FailedClose::StillListed => false,
        };
        Box::pin(ready(if unavailable {
            Err(Error::Unavailable("synthetic host unavailable".into()))
        } else {
            Ok(BTreeMap::from([("Ann".into(), "worker".into())]))
        }))
    }

    fn stop<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<String>> {
        assert_eq!(pane, "Ann");
        self.stop_requested.store(true, Ordering::Relaxed);
        Box::pin(ready(Ok(match self.outcome {
            FailedClose::Refused => Some("synthetic worker did not exit".into()),
            _ => None,
        })))
    }

    fn open_home<'a>(&'a self, _: &'a str, _: &'a str, _: &'a str) -> BoxFuture<'a, Home> {
        unexpected_host_call()
    }

    fn start<'a>(&'a self, _: &'a str, _: &'a Launch) -> BoxFuture<'a, ()> {
        unexpected_host_call()
    }

    fn stop_for_relaunch<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Option<String>> {
        unexpected_host_call()
    }

    fn prompt<'a>(&'a self, _: &'a str, _: &'a str) -> BoxFuture<'a, ()> {
        unexpected_host_call()
    }

    fn status<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Option<SessionPane>> {
        unexpected_host_call()
    }

    fn session_path(&self, _: Option<&SessionPane>) -> Option<String> {
        None
    }

    fn foreground<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Vec<ForegroundProcess>> {
        unexpected_host_call()
    }

    fn is_main<'a>(&'a self, _: &'a SessionPane) -> BoxFuture<'a, bool> {
        unexpected_host_call()
    }

    fn switch_model<'a>(&'a self, _: &'a str, _: &'a SessionModel) -> BoxFuture<'a, SessionModel> {
        unexpected_host_call()
    }

    fn fresh_session<'a>(&'a self, _: &'a str) -> BoxFuture<'a, String> {
        unexpected_host_call()
    }
}

#[tokio::test]
async fn refused_or_unconfirmed_close_keeps_the_worker_brief_and_worktree() {
    for outcome in [
        FailedClose::Refused,
        FailedClose::StillListed,
        FailedClose::UnknownBeforeStop,
        FailedClose::UnknownAfterStop,
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let worktree = tmp.path().join("worktrees/repo/fix");
        let notes = worktree.join("notes.txt");
        let target = worktree.join("target");
        cargo_target(&target);
        std::fs::write(&notes, "synthetic uncommitted notes\n").unwrap();
        let (mut swarm, brief) = worker_swarm(
            &tmp.path().join("home"),
            &tmp.path().join("repo"),
            &worktree,
            FakeHost::new(),
        );
        let host = Arc::new(UnclosedHome {
            outcome,
            stop_requested: AtomicBool::new(false),
        });
        swarm.host = host.clone();
        let exec = Arc::new(
            FakeExec::new()
                .on(
                    "worktree list --porcelain",
                    Ran::ok(format!("worktree {}\n", worktree.display())),
                )
                .on("status --porcelain", Ran::ok("?? notes.txt\n")),
        );
        let error = close(&swarm, exec.clone()).await.unwrap_err();
        let expected = match outcome {
            FailedClose::Refused => {
                Error::refused("Ann: stop refused: synthetic worker did not exit")
            }
            FailedClose::StillListed => Error::refused("Ann: home still open after stop"),
            FailedClose::UnknownBeforeStop | FailedClose::UnknownAfterStop => {
                Error::Unavailable("synthetic host unavailable".into())
            }
        };
        assert_eq!(error, expected, "{outcome:?}");
        assert_eq!(
            host.stop_requested.load(Ordering::Relaxed),
            !matches!(outcome, FailedClose::UnknownBeforeStop),
            "{outcome:?}"
        );
        assert!(!retired(&swarm), "{outcome:?}");
        assert_eq!(
            std::fs::read_to_string(&brief).unwrap(),
            "synthetic brief\n"
        );
        assert_eq!(
            std::fs::read_to_string(&notes).unwrap(),
            "synthetic uncommitted notes\n"
        );
        assert_eq!(
            std::fs::read(target.join("debug/libx.rlib")).unwrap(),
            vec![7u8; 4096]
        );
        assert!(exec.calls().is_empty(), "{outcome:?}");
    }
}
