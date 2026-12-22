//! A closed ticket's worktree (`swarm::retire_on_close`): once its holder is retired, a clean worktree is removed with
//! `git worktree remove` (its branch kept); a dirty one is kept and its build output trimmed; one whose holder still
//! works on another ticket or whose home closure failed is left alone.

use std::collections::BTreeMap;
use std::future::ready;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::future::BoxFuture;
use crate::rpc::fake::FakeHost;
use crate::session_files::session::SessionModel;
use crate::session_host::{ForegroundProcess, Home, Launch, SessionHost, SessionPane};
use crate::store::sessions::{NewSession, add_worker, read_session};
use crate::store::tickets::{self, NewTicket};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::swarm::Swarm;
use crate::swarm::retire_on_close::RetireSession;
use crate::swarm::tickets::CloseHook;
use crate::trim::{CACHEDIR_SIGNATURE, CACHEDIR_TAG};
use overlord_core::exec::{Call, Exec, FakeExec, Ran};
use overlord_core::{Env, Error, FixedClock, RealExec};
use overlord_db::testdb;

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

fn worker_swarm(home: &Path, repo: &Path, worktree: &Path, host: FakeHost) -> (Swarm, PathBuf) {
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

    fn switch_model<'a>(&'a self, _: &'a str, _: &'a SessionModel) -> BoxFuture<'a, ()> {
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
