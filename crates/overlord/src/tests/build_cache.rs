//! A closed ticket's build caches (`swarm::build_cache`): freed on close and by the boot sweep, inside the worktree a
//! closed ticket records only, never through a link, never while an open ticket works in that worktree.

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::rpc::fake::FakeHost;
use crate::store::tickets::{self, Closed, NewTicket};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::swarm::Swarm;
use crate::swarm::build_cache::{FreeBuildCaches, closed_worktrees, sweep};
use crate::swarm::tickets::CloseHook;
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

/// A linked worktree at `<dir>/<name>`: `.git` a file, a source file, a `target/` and a `node_modules/` with a cache.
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

#[tokio::test]
async fn closing_a_ticket_frees_its_worktrees_build_caches_and_keeps_the_worktree() {
    let dir = tempfile::tempdir().unwrap();
    let swarm = swarm(dir.path());
    let wt = worktree(dir.path(), "wt");
    let closed = {
        let db = swarm.db();
        add(&db, "done", &wt);
        close(&db, "done")
    };
    FreeBuildCaches.run(&swarm, KEY, &closed).await.unwrap();
    // The hook returns before the delete: wait for it, condition-based, bounded.
    for _ in 0..500 {
        if !wt.join("node_modules/.cache").exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(!wt.join("target").exists());
    assert!(!wt.join("node_modules/.cache").exists());
    assert!(wt.join("src/lib.rs").is_file());
    assert!(wt.join(".git").is_file());
    assert!(wt.join("node_modules/pkg/index.js").is_file());
}

#[tokio::test]
async fn a_worktree_an_open_ticket_still_records_is_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let swarm = swarm(dir.path());
    let wt = worktree(dir.path(), "shared");
    let closed = {
        let db = swarm.db();
        add(&db, "done", &wt);
        add(&db, "open", &wt);
        close(&db, "done")
    };
    let freed = FreeBuildCaches::queue(&swarm, &closed)
        .unwrap()
        .await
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
    let linked = worktree(dir.path(), "linked");
    std::fs::remove_dir_all(linked.join("target")).unwrap();
    std::fs::remove_dir_all(linked.join("node_modules")).unwrap();
    symlink(&outside, linked.join("target")).unwrap();
    symlink(&outside, linked.join("node_modules")).unwrap();
    // A link inside a real `target`: the link goes with it, what it points at stays.
    let inner = worktree(dir.path(), "inner");
    symlink(&outside, inner.join("target/escape")).unwrap();

    let db = db();
    add(&db, "linked", &linked);
    add(&db, "inner", &inner);
    close(&db, "linked");
    close(&db, "inner");
    let freed = sweep(&db).unwrap();

    let real = physical_path(&inner);
    assert_eq!(
        freed.iter().map(|f| f.path.clone()).collect::<Vec<_>>(),
        [real.join("target"), real.join("node_modules/.cache")]
    );
    assert!(
        std::fs::symlink_metadata(linked.join("target"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(
        std::fs::symlink_metadata(linked.join("node_modules"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(!inner.join("target").exists());
    assert!(outside.join("keep").is_file());
    assert!(outside.join(".cache/keep").is_file());
}

#[test]
fn the_boot_sweep_frees_closed_tickets_worktrees_only() {
    let dir = tempfile::tempdir().unwrap();
    let closed = worktree(dir.path(), "closed");
    let open = worktree(dir.path(), "open");
    // A clone's own checkout (`.git` a directory) recorded by a closed ticket: never a linked worktree, never swept.
    let clone = worktree(dir.path(), "clone");
    std::fs::remove_file(clone.join(".git")).unwrap();
    std::fs::create_dir(clone.join(".git")).unwrap();
    let db = db();
    add(&db, "closed", &closed);
    add(&db, "open", &open);
    add(&db, "clone", &clone);
    add(&db, "no-worktree", Path::new(""));
    for slug in ["closed", "clone", "no-worktree"] {
        close(&db, slug);
    }

    assert_eq!(
        closed_worktrees(&db).unwrap(),
        [physical_path(&clone), physical_path(&closed)]
    );
    let freed = sweep(&db).unwrap();
    let real = physical_path(&closed);
    assert_eq!(
        freed.iter().map(|f| f.path.clone()).collect::<Vec<_>>(),
        [real.join("target"), real.join("node_modules/.cache")]
    );
    assert!(
        freed[0].bytes >= 64 * 1024,
        "target counted {} bytes",
        freed[0].bytes
    );
    assert!(!closed.join("target").exists());
    assert!(open.join("target/debug/deps/libx.rlib").is_file());
    assert!(clone.join("target/debug/deps/libx.rlib").is_file());
}
