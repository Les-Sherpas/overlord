//! The spawn path over enrolled nodes (docs/design/distributed-overlord README section 5): a dispatch whose ticket
//! asks for a tool only a node reports spawns its session on that node through the remote backend, in the ticket's
//! replica, and starts it there without moving it; a named node that is offline refuses the dispatch before anything
//! spawns. The node is the in-process fake (`rpc::remote::fake_node`), enrolled in the swarm's own registry.

use super::*;
use crate::rpc::remote::Routed;
use crate::rpc::remote::fake_node::{FakeNode, link_fake_node, until};
use crate::store::tickets::record_of;
use crate::swarm::start::settle_sessions;
use overlord_core::placement::{PlacementInputs, Target};

const NODE: &str = "laptop";

/// A swarm whose session host routes a placed session to the fake node `laptop`, which reports `brew`.
async fn with_node() -> (Fx, FakeNode) {
    let db = Arc::new(Mutex::new(testdb()));
    let node = link_fake_node(Arc::clone(&db), NODE, &["brew"]).await;
    let links = Arc::clone(&node.links);
    let fx = Fx::over(db, move |local| Arc::new(Routed::new(local, links)));
    (fx, node)
}

fn asking<'a>(slug: &'a str, placement: &'a PlacementInputs) -> Dispatch<'a> {
    Dispatch {
        placement,
        ..documentalist_dispatch(slug, None)
    }
}

#[tokio::test]
async fn a_ticket_needing_a_tool_only_a_node_reports_runs_on_that_node_in_its_replica() {
    let (fx, node) = with_node().await;
    let placement = PlacementInputs {
        needs: vec!["brew".to_owned()],
        ..PlacementInputs::default()
    };
    let exec = overlord_core::exec::FakeExec::new();
    let out = dispatch(&fx.swarm, &exec, KEY, &asking("brew-audit", &placement))
        .await
        .unwrap();
    let session = out["session"].as_str().unwrap().to_owned();
    let pane = fx.swarm.host.status(&session).await.unwrap().unwrap();
    assert_eq!(pane.node.as_deref(), Some(NODE));
    assert_eq!(
        record_of(&fx.db(), KEY, "brew-audit").unwrap().placement,
        placement,
        "the ticket records what it asked"
    );
    assert_eq!(out["subject"]["placement"]["needs"], json!(["brew"]));

    // Started at once on the node: the node's first status came with the spawn's answer, and nothing moved it.
    assert_eq!(out["started"], json!(true));
    let rpc = Arc::clone(&node.rpc);
    let prompted = format!("prompt {session} [brew-audit] ");
    until(|| {
        rpc.lock()
            .unwrap()
            .calls
            .iter()
            .any(|c| c.starts_with(&prompted))
    })
    .await;
    {
        let node_rpc = node.rpc.lock().unwrap();
        assert_eq!(
            node_rpc.calls[..2],
            [format!("home {session}"), format!("start {session}")]
        );
        assert_eq!(
            node_rpc.specs[0]["cwd"],
            json!("/node/home/folders/brew-audit"),
            "the ticket's replica under the node's home"
        );
        let prompt = node_rpc
            .calls
            .iter()
            .find(|c| c.starts_with(&prompted))
            .unwrap();
        assert!(
            prompt.contains("`folders/brew-audit` under the home of node `laptop`"),
            "{prompt}"
        );
    }

    // A start that waits (a prompt refused, a session busy at the dispatch) is the minute pass's: it starts on the
    // node in place, where a move would be refused and the ticket never start.
    crate::swarm::start::set_pending(&fx.db(), KEY, "brew-audit", "[brew-audit] again").unwrap();
    let steps = settle_sessions(
        fx.swarm.host.as_ref(),
        &fx.swarm.db,
        KEY,
        &fx.world.state_dir(),
        T,
    )
    .await
    .unwrap();
    assert_eq!(steps, [format!("{session} started brew-audit")]);
    let again = format!("prompt {session} [brew-audit] again");
    until(|| rpc.lock().unwrap().calls.contains(&again)).await;
    assert!(
        !fx.rpc
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|c| c.ends_with(&session) || c.contains(&format!(" {session} "))),
        "nothing of the session reached this machine: {:?}",
        fx.rpc.lock().unwrap().calls
    );
    node.task.abort();
}

#[tokio::test]
async fn a_named_node_that_is_offline_refuses_the_dispatch_and_nothing_spawns() {
    let (fx, node) = with_node().await;
    let sessions_before = fx.count("SELECT COUNT(*) FROM sessions", []);
    let placement = PlacementInputs {
        target: Some(Target::named("tablet")),
        ..PlacementInputs::default()
    };
    let exec = overlord_core::exec::FakeExec::new();
    let refused = dispatch(&fx.swarm, &exec, KEY, &asking("tablet-audit", &placement))
        .await
        .unwrap_err();
    assert!(refused.is_refusal(), "{refused:?}");
    assert!(
        refused
            .message()
            .contains("node tablet is offline or not enrolled"),
        "{refused}"
    );
    assert_eq!(
        fx.count("SELECT COUNT(*) FROM sessions", []),
        sessions_before
    );
    assert_eq!(fx.count("SELECT COUNT(*) FROM subjects", []), 0);
    assert!(node.rpc.lock().unwrap().calls.is_empty());
    assert!(fx.rpc.lock().unwrap().calls.is_empty());
    node.task.abort();
}

#[tokio::test]
async fn placement_is_refused_for_a_dispatch_to_an_existing_session() {
    let (fx, node) = with_node().await;
    let placement = PlacementInputs {
        target: Some(Target::named(NODE)),
        ..PlacementInputs::default()
    };
    let exec = overlord_core::exec::FakeExec::new();
    let to = Dispatch {
        to: Some("Lead"),
        ..asking("to-audit", &placement)
    };
    let refused = dispatch(&fx.swarm, &exec, KEY, &to).await.unwrap_err();
    assert!(
        refused.message().contains("dispatch with no --to"),
        "{refused}"
    );
    assert!(node.rpc.lock().unwrap().calls.is_empty());
    node.task.abort();
}
