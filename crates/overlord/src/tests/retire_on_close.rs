//! A closed ticket's worktree (`swarm::retire_on_close`): once its holder is retired, a clean worktree is removed with
//! `git worktree remove` (its branch kept); a dirty one is kept and its build output trimmed; one whose holder still
//! works on another ticket is left alone. Real git, in a temp dir.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::rpc::fake::FakeHost;
use crate::rpc::supervisor::trim::{CACHEDIR_SIGNATURE, CACHEDIR_TAG};
use crate::store::sessions::{NewSession, add_worker, read_session};
use crate::store::tickets::{self, Closed, NewTicket};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::swarm::Swarm;
use crate::swarm::retire_on_close::RetireSession;
use crate::swarm::tickets::CloseHook;
use overlord_core::exec::{Call, Exec};
use overlord_core::{Env, FixedClock, RealExec};
use overlord_db::testdb;

const KEY: &str = "/test/workspace";
const T0: f64 = 1_800_000_000.0;

struct Fx {
    _tmp: tempfile::TempDir,
    repo: PathBuf,
    worktree: PathBuf,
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

impl Fx {
    /// A repository ignoring `target/`, the ticket `fix`'s worktree on `feat/fix` with a built `target`, and Ann, a
    /// worker holding the ticket.
    fn new() -> Fx {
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

        let home = dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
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
        let swarm = Swarm::of(
            db,
            &env,
            Arc::new(FixedClock::new(T0)),
            Arc::new(FakeHost::down()),
        )
        .unwrap();
        Fx {
            _tmp: tmp,
            repo,
            worktree,
            exec,
            swarm,
        }
    }

    /// Close `slug` and run the hook alone.
    async fn close(&self, slug: &str) -> Closed {
        let closed = tickets::close(
            &self.swarm.db(),
            KEY,
            slug,
            "Lead",
            "closed by Lead",
            T0 + 1.0,
        )
        .unwrap();
        let exec: Arc<dyn Exec> = self.exec.clone();
        RetireSession { exec: Some(exec) }
            .run(&self.swarm, KEY, &closed)
            .await
            .unwrap();
        closed
    }

    fn listed(&self) -> bool {
        git(&self.exec, &self.repo, &["worktree", "list", "--porcelain"])
            .contains(self.worktree.to_str().unwrap())
    }

    fn retired(&self) -> bool {
        read_session(&self.swarm.db(), KEY, "Ann")
            .unwrap()
            .unwrap()
            .retired_ts
            .is_some()
    }
}

#[tokio::test]
async fn a_clean_worktree_goes_with_its_retired_holder_and_its_branch_stays() {
    let fx = Fx::new();
    fx.close("fix").await;
    assert!(fx.retired());
    assert!(!fx.worktree.exists());
    assert!(!fx.listed());
    assert_eq!(
        git(&fx.exec, &fx.repo, &["branch", "--list", "feat/fix"]).trim(),
        "feat/fix"
    );
}

#[tokio::test]
async fn a_dirty_worktree_is_kept_and_its_build_output_trimmed() {
    let fx = Fx::new();
    std::fs::write(fx.worktree.join("notes.md"), "not committed\n").unwrap();
    fx.close("fix").await;
    assert!(fx.retired());
    assert!(fx.listed());
    assert!(fx.worktree.join("notes.md").exists());
    assert!(!fx.worktree.join("target").exists());
}

#[tokio::test]
async fn a_worktree_whose_holder_still_works_on_another_ticket_is_left_alone() {
    let fx = Fx::new();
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
    fx.close("fix").await;
    assert!(!fx.retired());
    assert!(fx.listed());
    assert!(fx.worktree.join("target").is_dir());
}
