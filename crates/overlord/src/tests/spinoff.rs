//! The spin-off manager against the fake session host: what an open starts, who may address it, and every way it ends
//! (a second open, a close, silence, the boot's wipe) leaving no directory and no child behind.

use std::sync::Arc;
use std::time::Duration;

use crate::rpc::Backend;
use crate::rpc::fake::FakeHost;
use crate::spinoff::{SILENCE, Spinoffs};
use overlord_core::{Error, FakeClock};
use tempfile::TempDir;

use super::rpc_support::T0;

const PARENT: &str = "Parent";
/// A second short of the silence that closes a spin-off.
const ALMOST_SILENT: Duration = Duration::from_secs(SILENCE.as_secs() - 1);
const OWNER: &str = "user@example.com";

struct Rig {
    host: FakeHost,
    clock: FakeClock,
    spinoffs: Arc<Spinoffs>,
    dir: TempDir,
}

impl Rig {
    /// A running `PARENT` with a session file on disk, a working directory and the model `p/m`.
    fn new() -> Rig {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("parent.jsonl");
        std::fs::write(&file, "").unwrap();
        let host = FakeHost::new();
        {
            let mut rpc = host.rpc();
            let child = rpc.child(PARENT);
            child.session = Some(file.to_string_lossy().into_owned());
            child.cwd = Some(dir.path().to_string_lossy().into_owned());
            child.model = Some("p/m".to_owned());
        }
        let clock = FakeClock::new(T0);
        let backend: Arc<dyn Backend> = Arc::new(host.clone());
        let spinoffs = Arc::new(Spinoffs::new(
            backend,
            Arc::new(clock.clone()),
            dir.path().join("spinoffs"),
        ));
        spinoffs.wipe().unwrap();
        Rig {
            host,
            clock,
            spinoffs,
            dir,
        }
    }

    fn root(&self) -> std::path::PathBuf {
        self.dir.path().join("spinoffs")
    }

    fn dirs(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.root())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn running(&self, id: &str) -> bool {
        self.host
            .rpc()
            .sessions
            .contains_key(&format!("spinoff-{id}"))
    }
}

#[tokio::test]
async fn an_open_forks_the_parents_session_file_on_its_model_with_the_documentalist_env_and_its_own_files()
 {
    let rig = Rig::new();
    let id = rig.spinoffs.open(OWNER, PARENT).await.unwrap();

    let spec = rig.host.rpc().specs[0].clone();
    assert_eq!(spec["session"], format!("spinoff-{id}"));
    assert_eq!(spec["model"], "p/m");
    assert_eq!(spec["cwd"], rig.dir.path().to_str().unwrap());
    assert_eq!(
        spec["fork"]["source"],
        rig.dir.path().join("parent.jsonl").to_str().unwrap()
    );
    let own = rig.root().join(&id);
    assert_eq!(
        spec["fork"]["sessionDir"],
        own.join("sessions").to_str().unwrap()
    );
    assert_eq!(
        spec["env"],
        serde_json::json!({ "OVERLORD_PROFILE": "documentalist", "OVERLORD_MAIN": "0" })
    );
    assert_eq!(spec["config"], serde_json::json!([own.join("config.yml")]));
    assert_eq!(
        spec["appendSystemPrompt"],
        serde_json::json!([own.join("prompt.md")])
    );
    let overlay = std::fs::read_to_string(own.join("config.yml")).unwrap();
    assert!(
        overlay.contains("allowedServers: [\"spinoff-none\"]"),
        "{overlay}"
    );
    assert!(overlay.contains("crossInstance: false"), "{overlay}");
    assert!(own.join("sessions").is_dir());
    assert!(rig.running(&id));
}

#[tokio::test]
async fn a_prompt_and_an_abort_reach_the_fork_and_never_the_parent() {
    let rig = Rig::new();
    let id = rig.spinoffs.open(OWNER, PARENT).await.unwrap();
    rig.spinoffs.prompt(OWNER, &id, "what is X?").await.unwrap();
    rig.spinoffs.abort(OWNER, &id).await.unwrap();
    let calls = rig.host.rpc().calls.clone();
    assert!(
        calls.contains(&format!("prompt spinoff-{id} what is X?")),
        "{calls:?}"
    );
    assert!(calls.contains(&format!("abort spinoff-{id}")), "{calls:?}");
    assert!(
        !calls.iter().any(|c| c.starts_with("prompt Parent")),
        "{calls:?}"
    );
}

#[tokio::test]
async fn opening_another_closes_the_owners_previous_one_with_its_directory() {
    let rig = Rig::new();
    let first = rig.spinoffs.open(OWNER, PARENT).await.unwrap();
    let second = rig.spinoffs.open(OWNER, PARENT).await.unwrap();
    assert_ne!(first, second);
    assert!(!rig.running(&first));
    assert!(rig.running(&second));
    assert_eq!(rig.dirs(), std::slice::from_ref(&second));
    assert!(matches!(
        rig.spinoffs.prompt(OWNER, &first, "x").await,
        Err(Error::NotFound(_))
    ));
}

#[tokio::test]
async fn another_owner_s_spinoff_is_not_found_to_everyone_else_and_survives_them() {
    let rig = Rig::new();
    let id = rig.spinoffs.open(OWNER, PARENT).await.unwrap();
    let other = "someone@example.com";
    assert!(matches!(
        rig.spinoffs.prompt(other, &id, "x").await,
        Err(Error::NotFound(_))
    ));
    assert!(matches!(
        rig.spinoffs.abort(other, &id).await,
        Err(Error::NotFound(_))
    ));
    assert!(matches!(
        rig.spinoffs.ping(other, &id),
        Err(Error::NotFound(_))
    ));
    assert!(matches!(
        rig.spinoffs.session_of(other, &id),
        Err(Error::NotFound(_))
    ));
    assert!(matches!(
        rig.spinoffs.close(other, &id).await,
        Err(Error::NotFound(_))
    ));
    assert!(rig.running(&id));
    assert_eq!(rig.dirs(), std::slice::from_ref(&id));
    // Each owner has a spin-off of their own: the other's open leaves this one alone.
    let theirs = rig.spinoffs.open(other, PARENT).await.unwrap();
    assert!(rig.running(&id) && rig.running(&theirs));
}

#[tokio::test]
async fn a_close_stops_the_child_removes_the_directory_and_is_idempotent() {
    let rig = Rig::new();
    let id = rig.spinoffs.open(OWNER, PARENT).await.unwrap();
    rig.spinoffs.close(OWNER, &id).await.unwrap();
    assert!(!rig.running(&id));
    assert_eq!(rig.dirs(), Vec::<String>::new());
    assert!(matches!(
        rig.spinoffs.session_of(OWNER, &id),
        Err(Error::NotFound(_))
    ));
    rig.spinoffs.close(OWNER, &id).await.unwrap();
    rig.spinoffs.close(OWNER, "never-opened").await.unwrap();
}

#[tokio::test]
async fn a_silent_spinoff_is_closed_by_the_sweep_and_a_ping_keeps_one() {
    let rig = Rig::new();
    let kept = rig.spinoffs.open(OWNER, PARENT).await.unwrap();
    rig.clock.advance(ALMOST_SILENT);
    rig.spinoffs.sweep().await;
    assert!(rig.running(&kept));

    rig.spinoffs.ping(OWNER, &kept).unwrap();
    rig.clock.advance(ALMOST_SILENT);
    rig.spinoffs.sweep().await;
    assert!(rig.running(&kept), "the ping restarted the silence");

    rig.clock.advance(Duration::from_secs(1));
    rig.spinoffs.sweep().await;
    assert!(!rig.running(&kept));
    assert_eq!(rig.dirs(), Vec::<String>::new());
}

#[tokio::test]
async fn the_sweeper_task_closes_a_silent_spinoff_on_its_own() {
    let rig = Rig::new();
    let id = rig.spinoffs.open(OWNER, PARENT).await.unwrap();
    for _ in 0..200 {
        if rig.clock.sleepers() == 1 {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(
        rig.clock.sleepers(),
        1,
        "the sweeper sleeps between its looks"
    );
    rig.clock.advance(SILENCE);
    for _ in 0..200 {
        if !rig.running(&id) {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(!rig.running(&id), "the sweeper never closed it");
}

#[tokio::test]
async fn the_boot_wipe_removes_what_a_crash_left_and_leaves_an_empty_root() {
    let rig = Rig::new();
    std::fs::create_dir_all(rig.root().join("leftover/sessions")).unwrap();
    std::fs::write(rig.root().join("leftover/config.yml"), "x").unwrap();
    rig.spinoffs.wipe().unwrap();
    assert!(rig.root().is_dir());
    assert_eq!(rig.dirs(), Vec::<String>::new());
}

#[tokio::test]
async fn close_all_ends_every_spinoff_as_overlordd_stops() {
    let rig = Rig::new();
    let a = rig.spinoffs.open(OWNER, PARENT).await.unwrap();
    let b = rig
        .spinoffs
        .open("someone@example.com", PARENT)
        .await
        .unwrap();
    rig.spinoffs.close_all().await;
    assert!(!rig.running(&a) && !rig.running(&b));
    assert_eq!(rig.dirs(), Vec::<String>::new());
}

#[tokio::test]
async fn a_parent_on_a_node_not_running_or_without_a_session_file_is_refused_and_starts_nothing() {
    let rig = Rig::new();
    rig.host.rpc().placed.insert(PARENT.to_owned());
    let placed = rig.spinoffs.open(OWNER, PARENT).await.unwrap_err();
    assert!(
        placed.message().contains("runs on a node"),
        "{}",
        placed.message()
    );

    let rig = Rig::new();
    assert!(rig.spinoffs.open(OWNER, "Nobody").await.is_err());
    rig.host.rpc().sessions.get_mut(PARENT).unwrap().session =
        Some("/nonexistent/session.jsonl".to_owned());
    let unwritten = rig.spinoffs.open(OWNER, PARENT).await.unwrap_err();
    assert!(
        unwritten.message().contains("no session file yet"),
        "{}",
        unwritten.message()
    );
    assert_eq!(rig.host.rpc().specs.len(), 0);
    assert_eq!(rig.dirs(), Vec::<String>::new());
}

#[tokio::test]
async fn a_start_the_host_refuses_leaves_no_directory_behind() {
    let rig = Rig::new();
    rig.host.rpc().refuse_start = true;
    assert!(rig.spinoffs.open(OWNER, PARENT).await.is_err());
    assert_eq!(rig.dirs(), Vec::<String>::new());
}

#[tokio::test]
async fn the_fork_runs_on_the_parents_current_model_and_thinking_level() {
    let rig = Rig::new();
    {
        let mut rpc = rig.host.rpc();
        let child = rpc.sessions.get_mut(PARENT).unwrap();
        child.model = Some("p/m2".to_owned());
        child.thinking = Some("high".to_owned());
    }
    let id = rig.spinoffs.open(OWNER, PARENT).await.unwrap();
    assert_eq!(rig.host.rpc().specs[0]["model"], "p/m2:high");
    rig.spinoffs.close(OWNER, &id).await.unwrap();
}
