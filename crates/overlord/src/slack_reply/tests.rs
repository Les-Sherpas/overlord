#![allow(clippy::panic, clippy::unwrap_used)]

use serde_json::{Value, json};

use super::*;
use crate::idleness::engine::fixture::{Fixture, KEY, T0};
use crate::idleness::wake::DispatchPool;
use crate::store::blockers::{BlockerKind, NewBlocker};

pub(super) const APP: &str = "AEXAMPLE";
pub(super) const TARGET: &str = "TEXAMPLE/CEXAMPLE/USENDER/1799999998.000002/1799999998.000001";
const TEXT: &str = "synthetic private conversation text";

pub(super) fn identity() -> Identity {
    Identity {
        team: "TEXAMPLE".to_owned(),
        user: "ULISTENER".to_owned(),
        bot: false,
    }
}

pub(super) fn arm(db: &Db, target: &str, kind: ChannelKind, slug: &str) -> i64 {
    let target = serde_json::to_string(&Watched {
        app: APP.to_owned(),
        identity: identity(),
        kind,
        target: Target::parse(target).unwrap(),
    })
    .unwrap();
    let generation = blockers::wait_generation(db, KEY, slug).unwrap().unwrap();
    blockers::raise_for_generation(
        db,
        KEY,
        &NewBlocker {
            slug,
            name: CASE,
            kind: BlockerKind::Wait,
            target: Some(&target),
            prose: "Waiting for a Slack reply",
            detail: None,
            raised_by: "Lead",
            owner: None,
            every_s: None,
            next_ts: None,
        },
        &generation,
        T0,
    )
    .unwrap()
    .0
}

pub(super) fn envelope() -> Value {
    json!({
        "type": "events_api", "envelope_id": "synthetic-delivery", "payload": {
            "type": "event_callback", "event_id": "EvSYNTHETIC", "api_app_id": APP,
            "team_id": "TEXAMPLE", "token": "synthetic ignored credential",
            "authorizations": [{"team_id":"TEXAMPLE","user_id":"ULISTENER","is_bot":false,"is_enterprise_install":false}],
            "event": {"type":"message","channel":"CEXAMPLE","channel_type":"channel","user":"USENDER",
                "ts":"1799999998.000003","thread_ts":"1799999998.000001","text":TEXT}
        }
    })
}

fn ingest(fx: &Fixture, frame: &Value) {
    let frame = socket::decode(&frame.to_string()).unwrap();
    let identity = identity();
    if let socket::Frame::Envelope { payload, .. } = frame
        && let Some(Inbound::Observed(event)) = Callback::from_source(
            &payload,
            APP,
            &identity,
            &[ChannelKind::Channel, ChannelKind::Im],
        )
    {
        observe(&fx.db(), KEY, APP, &identity, &event, &fx.clock).unwrap();
    }
}

fn row(fx: &Fixture, id: i64) -> BlockerRow {
    blockers::get(&fx.db(), KEY, id).unwrap().unwrap()
}

#[tokio::test]
async fn duplicate_socket_reply_survives_db_reopen_and_wakes_only_the_ticket_owner() {
    let fx = Fixture::persistent();
    let id = arm(&fx.db(), TARGET, ChannelKind::Channel, "a");
    let event = envelope();
    ingest(&fx, &event);
    assert_eq!(row(&fx, id).outcome.as_deref(), Some(REPLY_ARRIVED));
    assert_eq!(fx.sent(), Vec::<(String, String)>::new());

    // No dispatch was running when the callback was accepted. The committed decision must survive reopen.
    fx.reopen_db();
    ingest(&fx, &event);
    DispatchPool::default().tick_and_join(&fx.swarm).await;
    ingest(&fx, &event);
    DispatchPool::default().tick_and_join(&fx.swarm).await;

    let sent = fx.sent();
    let [(who, notice)] = sent.as_slice() else {
        panic!("expected one wake: {sent:?}")
    };
    assert_eq!(who, "Ann");
    assert!(notice.contains("Slack reply arrived"));
    assert!(notice.contains("does not confirm"));
    assert!(!notice.contains(TEXT));
    assert!(!notice.contains("synthetic ignored credential"));
    assert!(row(&fx, id).woken_ts.is_some());
    assert!(!row(&fx, id).target.unwrap().contains(TEXT));
}

#[tokio::test]
async fn chat_edits_self_messages_bots_wrong_grants_or_conversations_never_end_the_wait() {
    let fx = Fixture::new();
    let id = arm(&fx.db(), TARGET, ChannelKind::Channel, "a");
    for (field, wrong) in [
        ("/payload/team_id", json!("TOTHER")),
        ("/payload/api_app_id", json!("AOTHER")),
        ("/payload/authorizations/0/user_id", json!("UOTHER")),
        ("/payload/authorizations/0/team_id", json!("TOTHER")),
        ("/payload/authorizations/0/is_bot", json!(true)),
        ("/payload/event/channel", json!("COTHER")),
        ("/payload/event/channel_type", json!("group")),
        ("/payload/event/user", json!("UOTHER")),
        ("/payload/event/user", json!("ULISTENER")),
        ("/payload/event/ts", json!("1799999997.999999")),
        ("/payload/event/ts", json!("1799999998.000002")),
        ("/payload/event/thread_ts", json!("1799999998.000000")),
        ("/payload/event/thread_ts", Value::Null),
    ] {
        let mut frame = envelope();
        *frame.pointer_mut(field).unwrap() = wrong;
        ingest(&fx, &frame);
        assert!(row(&fx, id).cleared_ts.is_none(), "closed on {field}");
    }
    for (field, value) in [
        ("bot_id", json!("BBOT")),
        ("edited", json!({"ts":"1799999999.000001"})),
        ("subtype", json!("message_changed")),
        ("subtype", json!("message_deleted")),
        ("subtype", json!("channel_join")),
    ] {
        let mut frame = envelope();
        frame
            .pointer_mut("/payload/event")
            .unwrap()
            .as_object_mut()
            .unwrap()
            .insert(field.to_owned(), value);
        ingest(&fx, &frame);
        assert!(row(&fx, id).cleared_ts.is_none(), "closed on {field}");
    }
    DispatchPool::default().tick_and_join(&fx.swarm).await;
    assert_eq!(fx.sent(), Vec::<(String, String)>::new());
}

#[tokio::test]
async fn socket_reply_does_not_override_a_manual_clear_or_wake_a_successor() {
    let fx = Fixture::new();
    let manual = arm(&fx.db(), TARGET, ChannelKind::Channel, "a");
    assert!(blockers::clear(&fx.db(), KEY, manual, "Lead", "cleared", T0).unwrap());
    ingest(&fx, &envelope());
    assert_eq!(row(&fx, manual).outcome.as_deref(), Some("cleared"));

    let id = arm(&fx.db(), TARGET, ChannelKind::Channel, "a");
    ingest(&fx, &envelope());
    assert_eq!(row(&fx, id).outcome.as_deref(), Some(REPLY_ARRIVED));
    fx.db()
        .conn()
        .execute(
            "UPDATE subjects SET session='Bob' WHERE workspace=? AND slug='a'",
            [KEY],
        )
        .unwrap();
    DispatchPool::default().tick_and_join(&fx.swarm).await;
    assert_eq!(fx.sent(), Vec::<(String, String)>::new());
    assert!(row(&fx, id).woken_ts.is_none());
}

#[test]
fn a_threadless_dm_observes_only_a_new_unthreaded_message_from_the_counterparty() {
    let fx = Fixture::new();
    let id = arm(
        &fx.db(),
        "TEXAMPLE/DEXAMPLE/USENDER/1799999998.000002",
        ChannelKind::Im,
        "a",
    );
    let mut frame = envelope();
    let message = frame
        .pointer_mut("/payload/event")
        .unwrap()
        .as_object_mut()
        .unwrap();
    message.insert("channel".to_owned(), json!("DEXAMPLE"));
    message.insert("channel_type".to_owned(), json!("im"));
    ingest(&fx, &frame);
    assert!(
        row(&fx, id).cleared_ts.is_none(),
        "a threaded reply is not a DM reply"
    );

    let message = frame
        .pointer_mut("/payload/event")
        .unwrap()
        .as_object_mut()
        .unwrap();
    message.remove("thread_ts");
    ingest(&fx, &frame);
    assert_eq!(row(&fx, id).outcome.as_deref(), Some(REPLY_ARRIVED));
}

#[test]
fn a_results_snapshot_is_not_authority_to_clear_after_reassignment() {
    let fx = Fixture::new();
    let id = arm(&fx.db(), TARGET, ChannelKind::Channel, "a");
    let evaluated = blockers::wait_generation(&fx.db(), KEY, "a")
        .unwrap()
        .unwrap();
    let observed = row(&fx, id);
    fx.db()
        .conn()
        .execute(
            "UPDATE subjects SET session='Bob' WHERE workspace=? AND slug='a'",
            [KEY],
        )
        .unwrap();
    assert!(!settle(&fx.db(), KEY, &observed, &evaluated, &fx.clock).unwrap());
    assert!(row(&fx, id).cleared_ts.is_none());
}
