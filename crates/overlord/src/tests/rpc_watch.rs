//! The TS watch suite's "watching a child" (5 cases): the subscription follows the watchers, the frames arrive in
//! order, a restart or a session switch resets them, a resume replays only what follows its cursor. With plan
//! decisions 1–2: the handshake's filter keeps the quiet events, and the last watcher leaving turns the full stream
//! off only after `WATCH_LINGER`, a watcher joining within it continuing the same tail. (The tail's own rules are
//! `watch.rs`'s unit tests.)

use crate::tests::rpc_support as support;

use crate::rpc::supervisor::{COMMAND_TIMEOUT, QUIET_EVENTS, WATCH_LINGER};
use crate::rpc::{Supervisor, WatchCursor, WatchFrame, WatchStream};
use overlord_core::FakeClock;
use overlord_node_proto::session::SpawnSpec;
use rustix::process::Signal;
use serde_json::{Value, json};
use std::time::Duration;
use support::{Fake, T0, filters, recorded, supervisor, until_logged};

const SESSION: &str = "WatchAgent";

fn spec(fake: &Fake) -> SpawnSpec {
    let mut spec = SpawnSpec::blank(SESSION);
    spec.cwd = Some(fake.root().to_string_lossy().into_owned());
    spec.label = Some("watch".to_owned());
    spec
}

/// A supervisor with the session started.
async fn started(fake: &Fake, clock: &FakeClock) -> Supervisor {
    let (sup, _, _) = supervisor(fake, clock, |_| {});
    sup.start(&spec(fake)).await.unwrap();
    sup
}

/// The frame's type: an event's own `type`, else the frame's.
fn kind(frame: &WatchFrame) -> String {
    match frame {
        WatchFrame::Hello { .. } => "hello".to_owned(),
        WatchFrame::Event { event, .. } => event["type"].as_str().unwrap_or("?").to_owned(),
        WatchFrame::Reset { .. } => "reset".to_owned(),
    }
}

fn settled(frame: &WatchFrame) -> bool {
    kind(frame) == "session_settled"
}

/// The stream's frames up to and including the first `pred` accepts.
async fn until(stream: &mut WatchStream, pred: impl Fn(&WatchFrame) -> bool) -> Vec<WatchFrame> {
    let mut frames = Vec::new();
    loop {
        let frame = stream.next().await.expect("the stream ended first");
        let done = pred(&frame);
        frames.push(frame);
        if done {
            return frames;
        }
    }
}

/// Every frame left in the stream, to its end.
async fn rest(stream: &mut WatchStream) -> Vec<WatchFrame> {
    let mut frames = Vec::new();
    while let Some(frame) = stream.next().await {
        frames.push(frame);
    }
    frames
}

fn seqs(frames: &[WatchFrame]) -> Vec<u64> {
    frames
        .iter()
        .filter_map(|f| match f {
            WatchFrame::Event { seq, .. } => Some(*seq),
            _ => None,
        })
        .collect()
}

const TURN: [&str; 11] = [
    "agent_start",
    "message_start",
    "message_update",
    "message_update",
    "message_update",
    "message_end",
    "tool_execution_start",
    "tool_execution_end",
    "agent_end",
    "prompt_result",
    "session_settled",
];

fn quiet() -> Value {
    json!({ "events": QUIET_EVENTS })
}

fn full() -> Value {
    json!({ "events": null, "messageUpdates": "delta" })
}

#[tokio::test]
async fn turns_the_event_stream_on_for_the_first_watcher_and_off_after_the_last_and_relays_a_turn_in_order()
 {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    let sup = started(&fake, &clock).await;
    let mut a = sup.watch(SESSION, None).await.unwrap();
    let mut b = sup.watch(SESSION, None).await.unwrap();
    sup.prompt(SESSION, "one", None, &[]).await.unwrap();
    let a_frames = until(&mut a, settled).await;
    let b_frames = until(&mut b, settled).await;
    let mut turn = vec!["hello"];
    turn.extend(TURN);
    assert_eq!(a_frames.iter().map(kind).collect::<Vec<_>>(), turn);
    assert_eq!(b_frames.iter().map(kind).collect::<Vec<_>>(), turn);
    assert_eq!(seqs(&a_frames), (1..=11).collect::<Vec<u64>>());
    let deltas: Vec<Value> = a_frames
        .iter()
        .filter_map(|f| match f {
            WatchFrame::Event { event, .. } if event["type"] == "message_update" => Some(
                event["assistantMessageEvent"]
                    .get("delta")
                    .cloned()
                    .unwrap_or(json!("<start>")),
            ),
            _ => None,
        })
        .collect();
    assert_eq!(deltas, [json!("<start>"), json!("re: one"), json!(" done")]);
    drop(a);
    assert_eq!(filters(&fake).last(), Some(&full()));
    drop(b);
    // The child answers in order: once its get_state answer is back, the filter sent before it was received.
    sup.status(SESSION).await.unwrap();
    // The handshake's quiet filter, the first watcher's full one; the last watcher's leaving lingers (decision 1).
    assert_eq!(filters(&fake), [quiet(), full()]);
    let known: Vec<Value> = recorded(&fake)
        .into_iter()
        .filter(|e| e["type"] == "set_event_filter")
        .map(|e| e["id"].clone())
        .collect();
    clock.advance(WATCH_LINGER);
    until_logged(&sup, SESSION, &fake, |e| {
        e["type"] == "set_event_filter" && !known.contains(&e["id"])
    })
    .await;
    assert_eq!(filters(&fake), [quiet(), full(), quiet()]);
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn opens_with_a_hello_naming_the_child_and_resumes_a_cursor_with_only_what_follows_it() {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    let sup = started(&fake, &clock).await;
    let mut first = sup.watch(SESSION, None).await.unwrap();
    sup.prompt(SESSION, "one", None, &[]).await.unwrap();
    let frames = until(&mut first, settled).await;
    let WatchFrame::Hello {
        pid,
        busy,
        resumed,
        session,
        ..
    } = frames[0].clone()
    else {
        panic!("not a hello: {:?}", frames[0]);
    };
    assert!(!busy);
    assert!(!resumed);
    assert_eq!(session, Some(fake.session_text()));
    let mut again = sup
        .watch(SESSION, Some(WatchCursor { pid, seq: 9 }))
        .await
        .unwrap();
    let replayed = until(&mut again, settled).await;
    assert!(matches!(
        replayed[0],
        WatchFrame::Hello { resumed: true, .. }
    ));
    assert_eq!(
        replayed.iter().map(kind).collect::<Vec<_>>(),
        ["hello", "prompt_result", "session_settled"]
    );
    drop(again);
    drop(first);
    sup.stop(SESSION).await.unwrap();
}

/// A watch resuming after `cursor` once turn "one" ran: its frames up to the turn's `session_settled`.
async fn resumed_after(sup: &Supervisor, cursor: impl Fn(u32) -> WatchCursor) -> Vec<WatchFrame> {
    let mut first = sup.watch(SESSION, None).await.unwrap();
    sup.prompt(SESSION, "one", None, &[]).await.unwrap();
    let frames = until(&mut first, settled).await;
    let WatchFrame::Hello { pid, .. } = frames[0] else {
        panic!("not a hello: {:?}", frames[0]);
    };
    let mut resumed = sup.watch(SESSION, Some(cursor(pid))).await.unwrap();
    until(&mut resumed, settled).await
}

#[tokio::test]
async fn a_resume_the_tail_no_longer_holds_gets_the_whole_tail_unresumed_never_a_reset() {
    let fake = Fake::new();
    let sup = started(&fake, &FakeClock::new(T0)).await;
    // From inside the message the turn ended since, from a child that is gone, from past the last event: the hello
    // says the tail did not resume it, and what follows is all the tail holds: the run's ended message, then from its
    // end on.
    let whole = [
        "hello",
        "message_end",
        "agent_end",
        "prompt_result",
        "session_settled",
    ];
    let cursors: [fn(u32) -> WatchCursor; 3] = [
        |pid| WatchCursor { pid, seq: 3 },
        |pid| WatchCursor {
            pid: pid + 1,
            seq: 1,
        },
        |pid| WatchCursor { pid, seq: 1_000 },
    ];
    for cursor in cursors {
        let frames = resumed_after(&sup, cursor).await;
        assert!(
            matches!(frames[0], WatchFrame::Hello { resumed: false, .. }),
            "{frames:?}"
        );
        assert_eq!(frames.iter().map(kind).collect::<Vec<_>>(), whole);
    }
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn resets_every_watcher_and_turns_the_stream_off_when_agent_s_session_changed_so_the_next_join_reads_the_new_file()
 {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    let sup = started(&fake, &clock).await;
    let mut before = sup.watch(SESSION, None).await.unwrap();
    sup.prompt(SESSION, "/new", None, &[]).await.unwrap();
    let mut opening = sup.watch(SESSION, None).await.unwrap();
    let changed = WatchFrame::Reset {
        reason: "the session file changed".to_owned(),
    };
    assert_eq!(rest(&mut before).await.last(), Some(&changed));
    assert_eq!(rest(&mut opening).await, [changed]);
    sup.status(SESSION).await.unwrap();
    assert_eq!(filters(&fake).last(), Some(&quiet()));
    let mut again = sup.watch(SESSION, None).await.unwrap();
    match again.next().await.unwrap() {
        WatchFrame::Hello { session, .. } => {
            assert_eq!(session, Some(format!("{}.new", fake.session_text())));
        }
        other => panic!("not a hello: {other:?}"),
    }
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn resets_every_watcher_when_the_child_exits() {
    let fake = Fake::new();
    let sup = started(&fake, &FakeClock::new(T0)).await;
    let mut w = sup.watch(SESSION, None).await.unwrap();
    sup.stop(SESSION).await.unwrap();
    let frames = rest(&mut w).await;
    assert!(
        matches!(frames.last(), Some(WatchFrame::Reset { .. })),
        "{frames:?}"
    );
}

#[tokio::test]
async fn refuses_to_watch_a_session_that_is_not_running() {
    let fake = Fake::new();
    let (sup, _, _) = supervisor(&fake, &FakeClock::new(T0), |_| {});
    let err = sup.watch(SESSION, None).await.unwrap_err();
    assert!(err.message().contains("not running"), "{err}");
}

#[tokio::test]
async fn a_watcher_within_the_linger_resumes_the_same_tail() {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    let sup = started(&fake, &clock).await;
    let mut first = sup.watch(SESSION, None).await.unwrap();
    sup.prompt(SESSION, "one", None, &[]).await.unwrap();
    let frames = until(&mut first, settled).await;
    let WatchFrame::Hello { pid, .. } = frames[0] else {
        panic!("not a hello: {:?}", frames[0]);
    };
    let last = *seqs(&frames).last().unwrap();
    drop(first);
    let mut again = sup
        .watch(SESSION, Some(WatchCursor { pid, seq: last }))
        .await
        .unwrap();
    sup.prompt(SESSION, "two", None, &[]).await.unwrap();
    let frames = until(&mut again, settled).await;
    let WatchFrame::Hello {
        pid: same, resumed, ..
    } = frames[0]
    else {
        panic!("not a hello: {:?}", frames[0]);
    };
    assert_eq!(same, pid);
    assert!(resumed);
    assert_eq!(frames[1..].iter().map(kind).collect::<Vec<_>>(), TURN);
    assert_eq!(seqs(&frames), (last + 1..=last + 11).collect::<Vec<u64>>());
    // No new filter: the tail and its full stream lingered.
    assert_eq!(filters(&fake), [quiet(), full()]);
    sup.stop(SESSION).await.unwrap();
}

#[tokio::test]
async fn a_watch_dropped_while_it_opens_unwatches_and_the_stream_goes_off_after_the_linger() {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    let sup = started(&fake, &clock).await;
    let mut opening = Box::pin(sup.watch(SESSION, None));
    // Polled once: the watcher is in and its full filter written, the answer not in yet.
    tokio::select! {
        biased;
        _ = &mut opening => panic!("the watch opened without waiting for the agent"),
        () = std::future::ready(()) => {}
    }
    drop(opening);
    // The child answers in order: once its get_state answer is back, the full filter was received.
    sup.status(SESSION).await.unwrap();
    assert_eq!(filters(&fake), [quiet(), full()]);
    let known: Vec<Value> = recorded(&fake)
        .into_iter()
        .filter(|e| e["type"] == "set_event_filter")
        .map(|e| e["id"].clone())
        .collect();
    // The dropped watch was the last watcher: its leaving lingers, then turns the stream off.
    clock.advance(WATCH_LINGER);
    until_logged(&sup, SESSION, &fake, |e| {
        e["type"] == "set_event_filter" && !known.contains(&e["id"])
    })
    .await;
    assert_eq!(filters(&fake), [quiet(), full(), quiet()]);
    sup.stop(SESSION).await.unwrap();
}

/// Polled once: the watcher is in and its request written, the answer not in yet.
async fn polled_once<T>(watch: &mut std::pin::Pin<Box<impl Future<Output = T>>>) {
    tokio::select! {
        biased;
        _ = watch => panic!("the watch opened without waiting for the agent"),
        () = std::future::ready(()) => {}
    }
}

#[tokio::test]
async fn a_full_stream_that_cannot_be_turned_on_fails_the_watch_resets_whoever_joined_it_and_is_asked_again()
 {
    let fake = Fake::new();
    let clock = FakeClock::new(T0);
    let sup = started(&fake, &clock).await;
    let pid = sup.foreground(SESSION).await.unwrap().unwrap().pid;
    // A child that does not answer: the first watcher's full filter times out.
    fake.kill(pid, Signal::STOP);
    let mut first = Box::pin(sup.watch(SESSION, None));
    polled_once(&mut first).await;
    clock.advance(Duration::from_secs(10));
    let mut joined = Box::pin(sup.watch(SESSION, None));
    polled_once(&mut joined).await;
    clock.advance(COMMAND_TIMEOUT.saturating_sub(Duration::from_secs(10)));
    let err = first.await.map(drop).unwrap_err();
    assert!(
        err.message().contains("set_event_filter"),
        "{}",
        err.message()
    );
    fake.kill(pid, Signal::CONT);
    let mut reset = joined.await.unwrap();
    let frames = rest(&mut reset).await;
    assert_eq!(frames.len(), 1, "{frames:?}");
    let WatchFrame::Reset { reason } = &frames[0] else {
        panic!("not a reset: {frames:?}");
    };
    assert!(
        reason.starts_with("the session's event stream could not be turned on: "),
        "{reason}"
    );
    // The tail went with it: the next watcher is the first of a new one and turns the full stream on again.
    let mut next = sup.watch(SESSION, None).await.unwrap();
    assert!(matches!(next.next().await, Some(WatchFrame::Hello { .. })));
    sup.status(SESSION).await.unwrap();
    assert_eq!(filters(&fake), [quiet(), full(), quiet(), full()]);
    drop(next);
    sup.stop(SESSION).await.unwrap();
}
