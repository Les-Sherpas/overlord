//! Hibernation (`rpc::supervisor`, `rpc.hibernate-after-minutes`) against `fake-agent`: a child idle past the grace is
//! stopped, its entry and session file kept and marked in the store, its build output trimmed; a form, a watcher, a
//! running tool call, a turn the agent reports, a recent use or the main session keeps it running; anything addressed
//! to a hibernated session resumes it on its session file first, one child for every concurrent use; a boot leaves it
//! hibernated. Time is a `FakeClock` the test moves; the sweep is called directly ([`Supervisor::hibernate_idle`]).

use crate::tests::rpc_support as support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::rpc::agent_commands::AgentCommand;
use crate::rpc::supervisor::store::read_store;
use crate::rpc::supervisor::tmpdir::ROOT_NAME as TMP_ROOT_NAME;
use crate::rpc::{Supervisor, SupervisorOptions};
use crate::tests::fake_agent::script::{Assistant, Block, BlockKind, On, Script, Tool, Turn};
use crate::trim::{CACHEDIR_SIGNATURE, CACHEDIR_TAG};
use overlord_core::FakeClock;
use serde_json::{Value, json};
use support::{
    AskAnswer, Asks, Fake, Logs, SESSION, T0, argvs, from_mode, recorded, spec, supervisor,
    until_logged,
};

/// The grace every test runs with: the setting's default, 10 minutes.
const GRACE: Duration = Duration::from_mins(10);
/// A minute short of [`GRACE`].
const GRACE_LESS_A_MINUTE: Duration = Duration::from_mins(9);
/// What nothing addressed to a session returns.
const NONE: [&str; 0] = [];

/// A supervisor that hibernates after [`GRACE`]; `extra` adjusts the options last.
fn sleepy(
    fake: &Fake,
    clock: &FakeClock,
    extra: impl FnOnce(&mut SupervisorOptions),
) -> (Supervisor, Logs) {
    let (sup, logs, _) = supervisor(fake, clock, |o| {
        o.hibernate_after = Some(GRACE);
        extra(o);
    });
    (sup, logs)
}

/// Until the handshake's own requests are answered (its extension check is sent on a task of its own): a request in
/// flight is activity, and the clock a test moves would time it out.
async fn settle(sup: &Supervisor, fake: &Fake) {
    until_logged(sup, SESSION, fake, |e| {
        e["type"] == "get_available_commands"
    })
    .await;
    sup.status(SESSION).await.unwrap();
}

/// A started session, settled.
async fn started(sup: &Supervisor, fake: &Fake) {
    sup.start(&spec(fake)).await.unwrap();
    settle(sup, fake).await;
}

/// A started session hibernated: its grace passed, then the sweep.
async fn hibernated(sup: &Supervisor, fake: &Fake, clock: &FakeClock) {
    started(sup, fake).await;
    clock.advance(GRACE);
    assert_eq!(sup.hibernate_idle().await, [SESSION]);
}

/// The children the fake ran, each from `--mode` on.
fn launches(fake: &Fake) -> Vec<Vec<String>> {
    argvs(fake)
        .iter()
        .map(|argv| from_mode(argv).to_vec())
        .collect()
}

/// The text of every prompt the fake received, in order.
fn prompts(fake: &Fake) -> Vec<String> {
    recorded(fake)
        .into_iter()
        .filter(|e| e["type"] == "prompt")
        .filter_map(|e| e["message"].as_str().map(str::to_owned))
        .collect()
}

/// A Cargo-like `target` at `dir`: its tag and an artifact.
fn cargo_target(dir: &Path) {
    std::fs::create_dir_all(dir.join("debug/deps")).unwrap();
    std::fs::write(dir.join("debug/deps/libx.rlib"), vec![7u8; 64 * 1024]).unwrap();
    std::fs::write(
        dir.join(CACHEDIR_TAG),
        format!("{CACHEDIR_SIGNATURE}\n# This file is a cache directory tag created by cargo.\n"),
    )
    .unwrap();
}

/// The session's private temp directory under the fake's root.
fn session_tmp(fake: &Fake) -> PathBuf {
    let root = fake.root().join("state").join(TMP_ROOT_NAME);
    std::fs::read_dir(&root)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&format!("{SESSION}.")))
        })
        .unwrap()
}

#[tokio::test]
async fn a_child_idle_past_the_grace_is_stopped_its_session_kept_and_marked_in_the_store() {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    let store = fake.root().join("session-host.json");
    let (sup, logs) = sleepy(&fake, &clock, |o| o.store = Some(store.clone()));
    started(&sup, &fake).await;

    clock.advance(GRACE_LESS_A_MINUTE);
    assert_eq!(sup.hibernate_idle().await, NONE);
    clock.advance(Duration::from_mins(1));
    assert_eq!(sup.hibernate_idle().await, [SESSION]);

    assert!(
        logs.has("rpc: ProbeAgent hibernated after 10 min idle"),
        "{:?}",
        logs.lines()
    );
    // No child runs: no subagent count, and nothing was started again.
    assert_eq!(sup.live_agents().await.unwrap(), BTreeMap::new());
    assert_eq!(argvs(&fake).len(), 1);
    // Its status reads as a settled running session with no pid, its session file kept, and asks no child.
    let status = sup.status(SESSION).await.unwrap().status.unwrap();
    assert_eq!(
        (
            status.running,
            status.ready,
            status.settled,
            status.pid,
            status.session.clone()
        ),
        (true, true, Some(true), None, Some(fake.session_text()))
    );
    assert_eq!(argvs(&fake).len(), 1);
    let stored = read_store(&store, &logs.log_fn());
    assert!(stored[SESSION].hibernated, "{stored:?}");
    assert_eq!(stored[SESSION].session, Some(fake.session_text()));
    assert_eq!(stored[SESSION].pid, None);
    sup.shutdown().await;
}

#[tokio::test]
async fn a_form_a_watcher_a_running_call_a_reported_turn_a_recent_use_or_the_main_session_keeps_it_running()
 {
    // A form nobody answered.
    {
        let fake = Fake::new();
        let clock = FakeClock::new(T0);
        let (asks, mut raised) = Asks::new(AskAnswer::Keep);
        let (sup, _) = sleepy(&fake, &clock, |o| {
            o.env = o
                .env
                .clone()
                .with("FAKE_AGENT_DIALOG", "form:<form></form>");
            o.asks = Some(asks);
        });
        started(&sup, &fake).await;
        sup.prompt(SESSION, "go", None, &[]).await.unwrap();
        raised.recv().await.unwrap();
        clock.advance(GRACE * 2);
        assert_eq!(sup.hibernate_idle().await, NONE, "a form");
        sup.stop(SESSION).await.unwrap();
    }
    // A watcher.
    {
        let fake = Fake::new();
        let clock = FakeClock::new(T0);
        let (sup, _) = sleepy(&fake, &clock, |_| {});
        started(&sup, &fake).await;
        let stream = sup.watch(SESSION, None).await.unwrap();
        clock.advance(GRACE * 2);
        assert_eq!(sup.hibernate_idle().await, NONE, "a watcher");
        drop(stream);
        sup.stop(SESSION).await.unwrap();
    }
    // A tool call still running, nobody watching.
    {
        let fake = Fake::new();
        let release = fake.release("release");
        fake.script(&held(&release));
        let clock = FakeClock::new(T0);
        let (sup, _) = sleepy(&fake, &clock, |_| {});
        started(&sup, &fake).await;
        sup.prompt(SESSION, "go", None, &[]).await.unwrap();
        for _ in 0..2000 {
            if !sup.running_calls().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        assert_eq!(sup.running_calls().len(), 1);
        clock.advance(GRACE * 2);
        assert_eq!(sup.hibernate_idle().await, NONE, "a running call");
        std::fs::write(&release, "").unwrap();
        sup.stop(SESSION).await.unwrap();
    }
    // A turn the agent itself reports (one a peer started over IRC shows nowhere else): its idle time starts again.
    {
        let fake = Fake::new().with("FAKE_AGENT_SETTLED", "false");
        let clock = FakeClock::new(T0);
        let (sup, _) = sleepy(&fake, &clock, |_| {});
        started(&sup, &fake).await;
        clock.advance(GRACE);
        assert_eq!(sup.hibernate_idle().await, NONE, "a reported turn");
        assert_eq!(sup.live_agents().await.unwrap().len(), 1);
        sup.stop(SESSION).await.unwrap();
    }
    // A use a moment ago: the grace counts from it.
    {
        let fake = Fake::new();
        let clock = FakeClock::new(T0);
        let (sup, _) = sleepy(&fake, &clock, |_| {});
        started(&sup, &fake).await;
        clock.advance(GRACE_LESS_A_MINUTE);
        sup.command(SESSION, &AgentCommand::GetState).await.unwrap();
        clock.advance(Duration::from_secs(120));
        assert_eq!(sup.hibernate_idle().await, NONE, "a recent use");
        clock.advance(GRACE);
        assert_eq!(sup.hibernate_idle().await, [SESSION]);
    }
    // The workspace's main session.
    {
        let fake = Fake::new();
        let clock = FakeClock::new(T0);
        let (sup, _) = sleepy(&fake, &clock, |_| {});
        let mut main = spec(&fake);
        main.env.insert("OVERLORD_MAIN".to_owned(), "1".to_owned());
        sup.start(&main).await.unwrap();
        settle(&sup, &fake).await;
        clock.advance(GRACE * 6);
        assert_eq!(sup.hibernate_idle().await, NONE, "the main session");
        sup.stop(SESSION).await.unwrap();
    }
}

/// A compacting child (nobody watching): the sweep asks it before stopping it, reads `isCompacting`, and leaves it
/// running; once the pass ends a grace from there hibernates it.
#[tokio::test]
async fn a_compacting_child_is_not_hibernated_until_the_pass_ends() {
    let fake = Fake::new().with("FAKE_AGENT_COMPACTING", "1");
    let clock = FakeClock::new(T0);
    let (sup, _) = sleepy(&fake, &clock, |_| {});
    started(&sup, &fake).await;
    assert!(
        sup.status(SESSION)
            .await
            .unwrap()
            .status
            .unwrap()
            .compacting
    );
    clock.advance(GRACE * 2);
    assert_eq!(sup.hibernate_idle().await, NONE, "a compaction");
    // The process is the same: nothing restarted it.
    assert_eq!(argvs(&fake).len(), 1);
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn a_prompt_to_a_hibernated_session_resumes_it_on_its_session_file_then_delivers() {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    let (sup, logs) = sleepy(&fake, &clock, |_| {});
    hibernated(&sup, &fake, &clock).await;

    sup.prompt(SESSION, "after the nap", None, &[])
        .await
        .unwrap();

    let launched = launches(&fake);
    assert_eq!(launched.len(), 2, "{launched:?}");
    let resumed = &launched[1];
    let at = resumed.iter().position(|a| a == "--resume").unwrap();
    assert_eq!(resumed[at + 1], fake.session_text());
    // Delivered to the child that resumed, after it started.
    let lines = recorded(&fake);
    let second = lines
        .iter()
        .enumerate()
        .filter(|(_, e)| e["argv"].is_array())
        .nth(1)
        .unwrap()
        .0;
    let delivered = lines
        .iter()
        .position(|e| e["type"] == "prompt" && e["message"] == "after the nap")
        .unwrap();
    assert!(delivered > second, "{lines:?}");
    assert!(
        logs.has("rpc: ProbeAgent woke for a prompt"),
        "{:?}",
        logs.lines()
    );
    let status = sup.status(SESSION).await.unwrap().status.unwrap();
    assert!(status.pid.is_some());
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn concurrent_uses_of_a_hibernated_session_start_one_child_and_each_is_delivered() {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    let (sup, logs) = sleepy(&fake, &clock, |_| {});
    hibernated(&sup, &fake, &clock).await;

    let (prompted, notified, state, watched) = tokio::join!(
        sup.prompt(SESSION, "one", None, &[]),
        sup.notify(SESSION, "two"),
        sup.command(SESSION, &AgentCommand::GetState),
        sup.watch(SESSION, None),
    );
    prompted.unwrap();
    notified.unwrap();
    assert_eq!(
        state.unwrap()["sessionFile"],
        Value::from(fake.session_text())
    );
    drop(watched.unwrap());

    assert_eq!(argvs(&fake).len(), 2, "{:?}", launches(&fake));
    let mut got = prompts(&fake);
    got.sort();
    assert_eq!(got, ["one", "two"]);
    let woke: Vec<String> = logs
        .lines()
        .into_iter()
        .filter(|l| l.starts_with("rpc: ProbeAgent woke for"))
        .collect();
    assert_eq!(woke.len(), 1, "{woke:?}");
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn a_boot_leaves_a_hibernated_session_stopped_and_its_first_use_resumes_it() {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    let store = fake.root().join("session-host.json");
    let (before, _) = sleepy(&fake, &clock, |o| o.store = Some(store.clone()));
    hibernated(&before, &fake, &clock).await;
    before.shutdown().await;
    assert!(read_store(&store, &Logs::default().log_fn())[SESSION].hibernated);

    let (after, logs) = sleepy(&fake, &clock, |o| o.store = Some(store.clone()));
    let to_start = after.load_stored().await;
    assert_eq!(to_start, Vec::<String>::new());
    after.resume(&to_start).await;
    after.tick().await;
    assert!(
        logs.has("rpc: ProbeAgent stays hibernated: its first use resumes it"),
        "{:?}",
        logs.lines()
    );
    assert_eq!(argvs(&fake).len(), 1);
    assert_eq!(
        after.homes().await.unwrap().keys().collect::<Vec<_>>(),
        [SESSION]
    );

    after
        .prompt(SESSION, "good morning", None, &[])
        .await
        .unwrap();
    let launched = launches(&fake);
    assert_eq!(launched.len(), 2);
    assert!(launched[1].contains(&fake.session_text()), "{launched:?}");
    assert!(!read_store(&store, &logs.log_fn())[SESSION].hibernated);
    after.shutdown().await;
}

#[tokio::test]
async fn waking_refuses_an_unavailable_saved_effort_without_launching_another_child() {
    let model = "prov/m2:high";
    let fake = Fake::new().with_picker(&json!({ "prov/m2:high": ["high"] }));
    let clock = FakeClock::new(T0);
    let store = fake.root().join("session-host.json");
    let (sup, logs) = sleepy(&fake, &clock, |options| {
        options.store = Some(store.clone());
    });
    started(&sup, &fake).await;
    sup.set_model(SESSION, model, Some("high"), None)
        .await
        .unwrap();
    clock.advance(GRACE);
    assert_eq!(sup.hibernate_idle().await, [SESSION]);

    fake.set_picker(&json!({ "prov/m2": ["high"], "prov/m2:high": ["low"] }));
    let cmd = AgentCommand::GetState;
    let (prompt, state) = tokio::join!(
        sup.prompt(SESSION, "must not run", None, &[]),
        sup.command(SESSION, &cmd),
    );
    let refused = prompt.unwrap_err();
    assert!(refused.message().contains("saved model choice unavailable"));
    assert!(refused.message().contains("does not offer effort"));
    assert_eq!(state.unwrap_err().message(), refused.message());
    let status = sup.status(SESSION).await.unwrap().status.unwrap();
    assert!(!status.running);
    assert!(status.failed.unwrap().contains(model));
    assert_eq!(argvs(&fake).len(), 1);
    assert_eq!(prompts(&fake), Vec::<String>::new());
    assert_eq!(
        logs.lines()
            .iter()
            .filter(|line| line.contains("saved model choice unavailable"))
            .count(),
        1,
    );

    let persisted = read_store(&store, &logs.log_fn());
    assert!(persisted[SESSION].hibernated);
    assert_eq!(persisted[SESSION].spec.model.as_deref(), Some(model));
    assert_eq!(persisted[SESSION].spec.thinking.as_deref(), Some("high"));
}

#[tokio::test]
async fn hibernating_trims_the_signed_build_dirs_of_its_tmpdir_and_home_and_follows_no_link_out() {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    let (sup, logs) = sleepy(&fake, &clock, |_| {});
    started(&sup, &fake).await;
    let tmp = session_tmp(&fake);
    let outside = tempfile::tempdir().unwrap();
    cargo_target(&outside.path().join("target"));
    cargo_target(&tmp.join("pr-41/target"));
    std::fs::create_dir_all(tmp.join("pr-41/src")).unwrap();
    std::fs::write(tmp.join("pr-41/src/lib.rs"), "fn x() {}\n").unwrap();
    std::os::unix::fs::symlink(outside.path(), tmp.join("escape")).unwrap();
    std::os::unix::fs::symlink(outside.path().join("target"), tmp.join("target")).unwrap();
    // The home (its cwd, the fake's root): a signed dir is trimmed, an unsigned `target` is not.
    cargo_target(&fake.root().join("work/target"));
    std::fs::create_dir_all(fake.root().join("work/plain/target")).unwrap();

    clock.advance(GRACE);
    assert_eq!(sup.hibernate_idle().await, [SESSION]);

    assert!(!tmp.join("pr-41/target").exists());
    assert!(tmp.join("pr-41/src/lib.rs").exists());
    assert!(!fake.root().join("work/target").exists());
    assert!(fake.root().join("work/plain/target").is_dir());
    assert!(outside.path().join("target/debug/deps/libx.rlib").exists());
    assert!(outside.path().join("target").join(CACHEDIR_TAG).exists());
    let trimmed: Vec<String> = logs
        .lines()
        .into_iter()
        .filter(|l| l.starts_with("rpc: ProbeAgent hibernated: trimmed 2 build dirs"))
        .collect();
    assert_eq!(trimmed.len(), 1, "{:?}", logs.lines());
    sup.shutdown().await;
}

#[tokio::test]
async fn a_close_trims_the_home_of_its_session_alone_never_the_main_sessions_nor_a_shared_one() {
    // The session's own home: trimmed on its close.
    {
        let fake = Fake::new();
        let clock = FakeClock::new(T0);
        let (sup, logs) = sleepy(&fake, &clock, |_| {});
        started(&sup, &fake).await;
        cargo_target(&fake.root().join("work/target"));
        assert_eq!(sup.stop(SESSION).await.unwrap(), None);
        assert!(!fake.root().join("work/target").exists());
        assert!(
            logs.lines()
                .iter()
                .any(|l| l.starts_with("rpc: ProbeAgent closed: trimmed 1 build dirs")),
            "{:?}",
            logs.lines()
        );
    }
    // The main session's: kept.
    {
        let fake = Fake::new();
        let clock = FakeClock::new(T0);
        let (sup, _) = sleepy(&fake, &clock, |_| {});
        let mut main = spec(&fake);
        main.env.insert("OVERLORD_MAIN".to_owned(), "1".to_owned());
        sup.start(&main).await.unwrap();
        cargo_target(&fake.root().join("work/target"));
        sup.stop(SESSION).await.unwrap();
        assert!(fake.root().join("work/target").is_dir());
    }
    // A home another session works in: kept.
    {
        let fake = Fake::new();
        let clock = FakeClock::new(T0);
        let (sup, _) = sleepy(&fake, &clock, |_| {});
        started(&sup, &fake).await;
        sup.home(
            "Other",
            &fake.root().join("work").to_string_lossy(),
            "other",
        )
        .await
        .unwrap();
        cargo_target(&fake.root().join("work/target"));
        sup.stop(SESSION).await.unwrap();
        assert!(fake.root().join("work/target").is_dir());
    }
}

/// One turn whose tool call runs until `release` exists, played on each prompt.
fn held(release: &Path) -> Script {
    let mut script = Script::new(vec![Turn {
        user: "go".to_owned(),
        messages: vec![Assistant {
            blocks: vec![Block {
                kind: BlockKind::Text,
                text: "on it".to_owned(),
            }],
            tools: vec![Tool {
                name: "bash".to_owned(),
                args: json!({ "command": "true" }).as_object().unwrap().clone(),
                result: "ok".to_owned(),
                release: Some(release.to_path_buf()),
                untyped_end: false,
            }],
        }],
    }]);
    script.on = On::Prompt;
    script.every_ms = 0;
    script
}

#[tokio::test]
async fn an_idle_spinoff_is_never_hibernated_while_an_idle_session_beside_it_is() {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    let (sup, _) = sleepy(&fake, &clock, |_| {});
    started(&sup, &fake).await;
    let mut fork = spec(&fake);
    fork.session = "spinoff-a".to_owned();
    fork.fork = Some(overlord_node_proto::session::Fork {
        source: fake.session_text(),
        session_dir: fake.root().join("fork").to_string_lossy().into_owned(),
    });
    sup.start(&fork).await.unwrap();
    // The spin-off's handshake requests are answered before the clock moves: a request in flight is activity.
    for _ in 0..200 {
        let asked = recorded(&fake)
            .iter()
            .filter(|e| e["type"] == "get_available_commands")
            .count();
        if asked >= 2 {
            break;
        }
        sup.status("spinoff-a").await.unwrap();
        tokio::task::yield_now().await;
    }
    sup.status("spinoff-a").await.unwrap();
    sup.status(SESSION).await.unwrap();

    clock.advance(GRACE);
    assert_eq!(sup.hibernate_idle().await, [SESSION]);
    assert!(sup.status("spinoff-a").await.unwrap().known);
    assert_eq!(argvs(&fake).len(), 2);
    sup.shutdown().await;
}
