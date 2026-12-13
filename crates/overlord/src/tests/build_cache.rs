//! A closed ticket's build caches (`swarm::build_cache`): freed on close, off the close, and by the boot sweep; only
//! inside a linked worktree a closed ticket records, only an ignored and untracked cache, never through a link, never
//! while an open ticket works in that worktree.

use std::os::unix::fs::{MetadataExt as _, symlink};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};

use crate::rpc::fake::FakeHost;
use crate::store::tickets::{self, Closed, NewTicket};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::swarm::Swarm;
use crate::swarm::build_cache::{FreeBuildCaches, closed_worktrees, sweep};
use crate::swarm::tickets::CloseHook;
use overlord_core::exec::{Call, Exec, FakeExec, Ran};
use overlord_core::physical_path::physical_path;
use overlord_core::{Env, FixedClock};
use overlord_db::{Db, testdb};

const KEY: &str = "/test/workspace";
const T0: f64 = 1_800_000_000.0;

fn db() -> Db {
    let db = testdb();
    init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
    db
}

fn swarm(dir: &Path) -> Swarm {
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let env = Env::empty()
        .with("HOME", home.to_str().unwrap())
        .with("OVERLORD_STATE_DIR", home.to_str().unwrap())
        .with("OVERLORD_UNDER_TEST", "1");
    Swarm::of(
        db(),
        &env,
        Arc::new(FixedClock::new(T0)),
        Arc::new(FakeHost::down()),
    )
    .unwrap()
}

/// A checkout at `<dir>/<name>`: `.git` a file, a source file, a `target/` and a `node_modules/` with a cache.
fn worktree(dir: &Path, name: &str) -> PathBuf {
    let wt = dir.join(name);
    for sub in [
        "src",
        "target/debug/deps",
        "node_modules/pkg",
        "node_modules/.cache/x",
    ] {
        std::fs::create_dir_all(wt.join(sub)).unwrap();
    }
    std::fs::write(wt.join(".git"), "gitdir: /elsewhere/.git/worktrees/x\n").unwrap();
    std::fs::write(wt.join("src/lib.rs"), "fn main() {}\n").unwrap();
    std::fs::write(wt.join("target/debug/deps/libx.rlib"), vec![7u8; 64 * 1024]).unwrap();
    std::fs::write(wt.join("node_modules/pkg/index.js"), "1\n").unwrap();
    std::fs::write(wt.join("node_modules/.cache/x/blob"), "cache\n").unwrap();
    wt
}

/// Git's answers for `wt`, a linked worktree whose caches are ignored and untracked.
fn linked(exec: FakeExec, wt: &Path) -> FakeExec {
    let at = physical_path(wt).display().to_string();
    exec.on(
        &format!("{at} rev-parse"),
        Ran::ok(format!("/repo/.git/worktrees/{at}\n/repo/.git\n")),
    )
    .on(&format!("{at} check-ignore"), Ran::ok(""))
    .on(&format!("{at} ls-files"), Ran::ok(""))
}

/// Git's answers for `wt`, a clone's own checkout: its git dir is its common dir.
fn clone_checkout(exec: FakeExec, wt: &Path) -> FakeExec {
    let at = physical_path(wt).display().to_string();
    exec.on(
        &format!("{at} rev-parse"),
        Ran::ok(format!("{at}/.git\n{at}/.git\n")),
    )
    .otherwise(Ran::ok(""))
}

fn add(db: &Db, slug: &str, worktree: &Path) {
    tickets::add(
        db,
        KEY,
        &NewTicket {
            slug,
            title: "T",
            worktree: Some(worktree.to_str().unwrap()),
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
}

fn close(db: &Db, slug: &str) -> Closed {
    tickets::close(db, KEY, slug, "Lead", "closed by Lead", T0 + 1.0).unwrap()
}

fn paths(freed: &[crate::swarm::build_cache::FreedCache]) -> Vec<PathBuf> {
    freed.iter().map(|f| f.path.clone()).collect()
}

fn caches(wt: &Path) -> [PathBuf; 2] {
    let real = physical_path(wt);
    [real.join("target"), real.join("node_modules/.cache")]
}

/// An `Exec` whose every call waits until the test drops the sender: a delete held in progress.
#[derive(Debug)]
struct Gated {
    release: Mutex<Receiver<()>>,
    then: FakeExec,
}

impl Exec for Gated {
    fn run(&self, call: &Call) -> Ran {
        let _ = self.release.lock().unwrap().recv();
        self.then.run(call)
    }

    fn run_async<'a>(&'a self, call: &'a Call) -> Pin<Box<dyn Future<Output = Ran> + Send + 'a>> {
        Box::pin(std::future::ready(self.run(call)))
    }
}

#[test]
fn closing_returns_and_its_runtime_drops_before_the_delete_which_then_frees_the_caches() {
    let dir = tempfile::tempdir().unwrap();
    let swarm = swarm(dir.path());
    let wt = worktree(dir.path(), "wt");
    let closed = {
        let db = swarm.db();
        add(&db, "done", &wt);
        close(&db, "done")
    };
    let (hold, release) = channel::<()>();
    let hook = FreeBuildCaches {
        exec: Some(Arc::new(Gated {
            release: Mutex::new(release),
            then: linked(FakeExec::new(), &wt),
        })),
    };
    // As a verb runs: its own runtime, blocked on, then dropped; the drop must not wait for the delete.
    let verb = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    verb.block_on(hook.run(&swarm, KEY, &closed)).unwrap();
    drop(verb);
    assert!(wt.join("target/debug/deps/libx.rlib").is_file());

    drop(hold);
    for _ in 0..500 {
        if !wt.join("node_modules/.cache").exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(!wt.join("target").exists());
    assert!(!wt.join("node_modules/.cache").exists());
    assert!(wt.join("src/lib.rs").is_file());
    assert!(wt.join(".git").is_file());
    assert!(wt.join("node_modules/pkg/index.js").is_file());
}

#[test]
fn a_worktree_an_open_ticket_records_under_another_spelling_is_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let swarm = swarm(dir.path());
    let wt = worktree(dir.path(), "shared");
    let alias = dir.path().join("alias");
    symlink(&wt, &alias).unwrap();
    let closed = {
        let db = swarm.db();
        add(&db, "done", &wt);
        add(&db, "open", Path::new(&format!("{}/", alias.display())));
        close(&db, "done")
    };
    assert_eq!(
        closed_worktrees(&swarm.db()).unwrap(),
        Vec::<PathBuf>::new()
    );
    let hook = FreeBuildCaches {
        exec: Some(Arc::new(linked(FakeExec::new(), &wt))),
    };
    let freed = hook
        .queue(&swarm, &closed)
        .unwrap()
        .join()
        .unwrap()
        .unwrap();
    assert_eq!(freed, []);
    assert!(wt.join("target/debug/deps/libx.rlib").is_file());
    assert!(wt.join("node_modules/.cache/x/blob").is_file());
}

#[test]
fn a_symlinked_cache_is_never_followed() {
    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(outside.join(".cache")).unwrap();
    std::fs::write(outside.join("keep"), "keep\n").unwrap();
    std::fs::write(outside.join(".cache/keep"), "keep\n").unwrap();

    // `target` and `node_modules` are links: neither is removed, nor anything they point at.
    let linked_caches = worktree(dir.path(), "links");
    std::fs::remove_dir_all(linked_caches.join("target")).unwrap();
    std::fs::remove_dir_all(linked_caches.join("node_modules")).unwrap();
    symlink(&outside, linked_caches.join("target")).unwrap();
    symlink(&outside, linked_caches.join("node_modules")).unwrap();
    // A link inside a real `target`: the link goes with it, what it points at stays.
    let inner = worktree(dir.path(), "inner");
    symlink(&outside, inner.join("target/escape")).unwrap();

    let db = db();
    add(&db, "links", &linked_caches);
    add(&db, "inner", &inner);
    close(&db, "links");
    close(&db, "inner");
    let exec = linked(linked(FakeExec::new(), &linked_caches), &inner);
    let freed = sweep(&db, &exec).unwrap();

    assert_eq!(paths(&freed), caches(&inner));
    let kind = |p: PathBuf| std::fs::symlink_metadata(p).unwrap().file_type();
    assert!(kind(linked_caches.join("target")).is_symlink());
    assert!(kind(linked_caches.join("node_modules")).is_symlink());
    assert!(!inner.join("target").exists());
    assert!(outside.join("keep").is_file());
    assert!(outside.join(".cache/keep").is_file());
}

#[test]
fn a_cache_git_tracks_or_does_not_ignore_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let wt = worktree(dir.path(), "wt");
    let at = physical_path(&wt).display().to_string();
    let exec = linked(
        FakeExec::new()
            .on(
                &format!("{at} ls-files -- target"),
                Ran::ok("target/kept.rs\n"),
            )
            .on(
                &format!("{at} check-ignore -q node_modules/.cache"),
                Ran::code(1),
            ),
        &wt,
    );
    let db = db();
    add(&db, "done", &wt);
    close(&db, "done");
    assert_eq!(sweep(&db, &exec).unwrap(), []);
    assert!(wt.join("target/debug/deps/libx.rlib").is_file());
    assert!(wt.join("node_modules/.cache/x/blob").is_file());
}

#[test]
fn the_boot_sweep_frees_closed_tickets_linked_worktrees_only() {
    let dir = tempfile::tempdir().unwrap();
    let closed = worktree(dir.path(), "closed");
    let open = worktree(dir.path(), "open");
    // A clone's own checkout (or a submodule): its git dir is its common dir, never swept.
    let clone = worktree(dir.path(), "clone");
    let db = db();
    add(&db, "closed", &closed);
    add(&db, "open", &open);
    add(&db, "clone", &clone);
    add(&db, "no-worktree", Path::new(""));
    add(&db, "relative", Path::new("closed"));
    for slug in ["closed", "clone", "no-worktree", "relative"] {
        close(&db, slug);
    }

    assert_eq!(
        closed_worktrees(&db).unwrap(),
        [physical_path(&clone), physical_path(&closed)]
    );
    let exec = clone_checkout(linked(linked(FakeExec::new(), &closed), &open), &clone);
    let freed = sweep(&db, &exec).unwrap();
    assert_eq!(paths(&freed), caches(&closed));
    assert!(!closed.join("target").exists());
    assert!(open.join("target/debug/deps/libx.rlib").is_file());
    assert!(clone.join("target/debug/deps/libx.rlib").is_file());
}

#[test]
fn a_hard_linked_file_counts_once_and_only_when_every_link_goes() {
    let dir = tempfile::tempdir().unwrap();
    let plain = worktree(dir.path(), "plain");
    let twice = worktree(dir.path(), "twice");
    std::fs::hard_link(
        twice.join("target/debug/deps/libx.rlib"),
        twice.join("target/debug/libx.rlib"),
    )
    .unwrap();
    let shared = worktree(dir.path(), "shared");
    std::fs::hard_link(
        shared.join("target/debug/deps/libx.rlib"),
        dir.path().join("kept.rlib"),
    )
    .unwrap();
    let db = db();
    for (slug, wt) in [("plain", &plain), ("twice", &twice), ("shared", &shared)] {
        add(&db, slug, wt);
        close(&db, slug);
    }
    let exec = linked(linked(linked(FakeExec::new(), &plain), &twice), &shared);
    let freed = sweep(&db, &exec).unwrap();
    let target = |wt: &Path| {
        freed
            .iter()
            .find(|f| f.path == physical_path(wt).join("target"))
            .unwrap()
            .bytes
    };
    let file = std::fs::metadata(dir.path().join("kept.rlib"))
        .unwrap()
        .blocks()
        * 512;
    assert!(file >= 64 * 1024, "file holds {file} bytes");
    assert_eq!(target(&twice), target(&plain));
    assert_eq!(target(&shared), target(&plain) - file);
    assert!(dir.path().join("kept.rlib").is_file());
}
