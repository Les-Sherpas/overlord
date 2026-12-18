//! `session restart` of a pool reviewer holding a review: refused without `force`; forced, the running agent is
//! stopped and started again on its session, and its review goes back to the head of the queue.

use super::*;
use crate::config::stored::POOL_SIZE;
use crate::daemon::boot::Pass;
use crate::reviewer::pool::ReviewersPass;
use crate::reviewer::requests::{Ask, MergeAsk, RequestState, open_requests, request_merge};
use crate::store::sessions::{NewSession, add_worker};
use crate::store::stored::store_value;
use crate::store::tickets::{NewTicket, add as add_ticket};
use crate::swarm::set_model::{SetModelOptions, restart_session};
use crate::tests::slot_support::{ReadySlot, ready_slot};

/// A pool of one reviewer, holding the review of `o/r#7 h7`: its name.
async fn reviewer_mid_review(fx: &Fx) -> String {
    store_value(&fx.db(), KEY, POOL_SIZE, "1", T).unwrap();
    ReviewersPass::default().run(&fx.swarm).await.unwrap();
    let name = fx.special(Profile::Reviewer, Some("1")).unwrap().name;
    let db = fx.db();
    add_worker(
        &db,
        KEY,
        NewSession {
            name: "Ann",
            ..NewSession::default()
        },
        T,
    )
    .unwrap();
    add_ticket(
        &db,
        KEY,
        &NewTicket {
            slug: "s7",
            title: "s7",
            body: "",
            session: Some("Ann"),
            ..NewTicket::default()
        },
        T,
    )
    .unwrap();
    ready_slot(
        &db,
        KEY,
        &ReadySlot {
            repo: "o/r",
            base: "main",
            pr: 7,
            slug: "s7",
            session: "Ann",
            head: "h7",
        },
        T,
    );
    let request = request_merge(
        &db,
        KEY,
        MergeAsk {
            slug: "s7",
            repo: "o/r",
            pr: 7,
            sha: "h7",
            author: Some("Ann"),
            pinned: None,
            delta_from: None,
        },
        &Ask {
            subject: "review".to_owned(),
            body: "review".to_owned(),
        },
        T,
    )
    .unwrap();
    db.conn()
        .execute(
            "UPDATE review_requests SET state='assigned', reviewer=?1, assigned_ts=?2 WHERE id=?3",
            rusqlite::params![name, T, request.id],
        )
        .unwrap();
    name
}

fn the_request(fx: &Fx) -> (RequestState, Option<String>) {
    let r = &open_requests(&fx.db(), KEY).unwrap()[0];
    (r.state, r.reviewer.clone())
}

#[tokio::test]
async fn a_reviewer_mid_review_restarts_only_when_forced_and_its_review_goes_back_to_the_queue() {
    let fx = Fx::new();
    let name = reviewer_mid_review(&fx).await;
    let pane = fx
        .special(Profile::Reviewer, Some("1"))
        .unwrap()
        .pane
        .unwrap();
    let before = fx.rpc.lock().unwrap().sessions[&pane].pid;

    let refused = restart_session(&fx.swarm, KEY, &name, None, &SetModelOptions::default())
        .await
        .unwrap_err();
    assert_eq!(
        refused.message(),
        format!("{name} is mid-review of o/r#7 h7; pass --force to relaunch anyway")
    );
    assert_eq!(
        the_request(&fx),
        (RequestState::Assigned, Some(name.clone()))
    );

    let rpc = Arc::clone(&fx.rpc);
    let options = SetModelOptions {
        force: true,
        stop: Some(Arc::new(move |pid| {
            rpc.lock().unwrap().kill(pid).map_err(Error::refused)
        })),
        ..SetModelOptions::default()
    };
    let out = restart_session(&fx.swarm, KEY, &name, None, &options)
        .await
        .unwrap();
    let after = fx.rpc.lock().unwrap().sessions[&pane].clone();
    assert!(after.running && after.pid != before, "{out}");
    assert_eq!(out["pid"], json!(after.pid));
    assert_eq!(the_request(&fx), (RequestState::Waiting, None));
    assert_eq!(
        open_requests(&fx.db(), KEY).unwrap()[0].note,
        format!("{name} was relaunched mid-review")
    );
}

#[test]
fn the_main_session_s_restart_and_set_model_tools_take_force() {
    let world = overlord_testkit::World::new();
    for name in ["session_restart", "session_set_model"] {
        let tool = for_role(tools(&world.env).unwrap(), Role::Main, false)
            .find(|t| t.name == name)
            .unwrap();
        assert_eq!(
            tool.schema()["properties"]["force"]["type"],
            json!("boolean"),
            "{name}: {}",
            tool.schema()
        );
    }
}

#[tokio::test]
async fn a_running_session_restarts_only_when_forced() {
    let fx = Fx::new();
    let name = reviewer_mid_review(&fx).await;
    let pane = fx
        .special(Profile::Reviewer, Some("1"))
        .unwrap()
        .pane
        .unwrap();
    fx.db()
        .conn()
        .execute("DELETE FROM review_requests", [])
        .unwrap();

    let refused = restart_session(&fx.swarm, KEY, &name, None, &SetModelOptions::default())
        .await
        .unwrap_err();
    assert!(
        refused
            .message()
            .ends_with("use set-model, or pass --force to stop and relaunch it"),
        "{}",
        refused.message()
    );
    let before = fx.rpc.lock().unwrap().sessions[&pane].pid;
    let rpc = Arc::clone(&fx.rpc);
    let options = SetModelOptions {
        force: true,
        stop: Some(Arc::new(move |pid| {
            rpc.lock().unwrap().kill(pid).map_err(Error::refused)
        })),
        ..SetModelOptions::default()
    };
    restart_session(&fx.swarm, KEY, &name, None, &options)
        .await
        .unwrap();
    assert_ne!(fx.rpc.lock().unwrap().sessions[&pane].pid, before);
}
