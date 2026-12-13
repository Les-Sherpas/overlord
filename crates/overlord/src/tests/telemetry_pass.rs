//! Spans from overlord's records, on in-memory exporters. The light ticket model has no
//! `subject_events` or `pipeline_log`, so only the merge slots' spans are emitted.
//!
//! The SDK is one per process: each test takes `telemetry::otel::test_turn()` and starts it through `TestSdk::start`,
//! the same turn `tests::telemetry` takes.
#![allow(clippy::assert_is_empty)]

use std::sync::Arc;
use std::time::UNIX_EPOCH;

use crate::daemon::boot::Pass as _;
use crate::rpc::fake::FakeHost;
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::swarm::Swarm;
use crate::telemetry::config::TelemetryConfig;
use crate::telemetry::otel::{Exporters, StartOptions, TestSdk, TestTurn, blocking_test_turn};
use crate::telemetry::pass::{TelemetryPass, cursor_now, telemetry_pass};
use opentelemetry::Value;
use opentelemetry_sdk::logs::InMemoryLogExporter;
use opentelemetry_sdk::metrics::InMemoryMetricExporter;
use opentelemetry_sdk::metrics::data::{ResourceMetrics, ScopeMetrics};
use opentelemetry_sdk::trace::{InMemorySpanExporter, SpanData};
use overlord_core::FakeClock;
use overlord_db::{Db, testdb};
use overlord_testkit::World;

const KEY: &str = "/test/telemetry";
const T0: f64 = 1_790_000_000.0;
const REPO: &str = "o/r";

fn config() -> TelemetryConfig {
    TelemetryConfig {
        endpoint: "http://127.0.0.1:1".to_owned(),
        headers: std::collections::BTreeMap::new(),
        logs: false,
        protocol: "http/protobuf".to_owned(),
        sample_ratio: 1.0,
        service_name: "overlord-test".to_owned(),
    }
}

struct Memory {
    /// The process's SDK while this test runs: it holds the turn, so no other test starts one.
    sdk: TestSdk,
    spans: InMemorySpanExporter,
    metrics: InMemoryMetricExporter,
}

/// The SDK on this test's `turn` (`test_turn()`), on in-memory exporters.
fn start(turn: TestTurn) -> Memory {
    let spans = InMemorySpanExporter::default();
    let metrics = InMemoryMetricExporter::default();
    let sdk = TestSdk::start(
        turn,
        &config(),
        Exporters {
            spans: spans.clone(),
            metrics: metrics.clone(),
            logs: InMemoryLogExporter::default(),
        },
        StartOptions::default(),
    )
    .unwrap();
    Memory {
        sdk,
        spans,
        metrics,
    }
}

fn db() -> Db {
    let db = testdb();
    init_workspace(
        &db,
        KEY,
        "Lead",
        T0 - 86_400.0,
        &WorkspaceFields {
            pane: Some("q:p1"),
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    db
}

fn merge(db: &Db, slot_no: i64, ts: f64, kind: &str, detail: &str) {
    db.conn()
        .execute(
            "INSERT INTO merge_event (workspace, slot_no, ts, kind, detail) VALUES (?,?,?,?,?)",
            rusqlite::params![KEY, slot_no, ts, kind, detail],
        )
        .unwrap();
}

fn secs(t: std::time::SystemTime) -> f64 {
    t.duration_since(UNIX_EPOCH).unwrap().as_secs_f64()
}

fn spans(mem: &Memory) -> Vec<SpanData> {
    mem.sdk.flush();
    mem.spans.get_finished_spans().unwrap()
}

fn attrs(s: &SpanData) -> Vec<(String, Value)> {
    let mut out: Vec<(String, Value)> = s
        .attributes
        .iter()
        .map(|kv| (kv.key.to_string(), kv.value.clone()))
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[test]
fn emits_rows_written_after_the_first_cursor_at_their_recorded_times_and_never_the_ones_before() {
    let turn = blocking_test_turn();
    let db = db();
    let mem = start(turn);
    merge(&db, 1, T0, "ordered", "");
    merge(&db, 1, T0 + 10.0, "merged", "");
    let cursor = cursor_now(&db).unwrap();

    // A slot is a ticket's work (`merge_slot` names it): the ticket it carries here.
    db.conn()
        .execute(
            "INSERT INTO subjects (workspace, slug, title, created_ts) VALUES (?, 'm1', '', ?)",
            rusqlite::params![KEY, T0],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha, state, ordered_ts, updated_ts)
             VALUES (?,?,?,?,?,?,?,?,?,?,?)",
            rusqlite::params![KEY, 7, REPO, "main", 7, "m1", "Ann", "abc", "merged", T0 + 400.0, T0 + 700.0],
        )
        .unwrap();
    merge(&db, 7, T0 + 400.0, "ordered", "");
    merge(&db, 7, T0 + 450.0, "attached", "o/r#7 abc");
    merge(&db, 7, T0 + 500.0, "review-asked", "");
    merge(&db, 7, T0 + 550.0, "ready", "abd");
    merge(&db, 7, T0 + 600.0, "called", "");
    merge(&db, 7, T0 + 700.0, "merged", "def");

    let next = telemetry_pass(&db, cursor).unwrap();
    let all = spans(&mem);
    assert_eq!(
        all.iter().map(|s| s.name.to_string()).collect::<Vec<_>>(),
        ["merge.slot"]
    );
    let row = &all[0];
    assert_eq!(
        attrs(row),
        vec![
            ("overlord.merge.outcome".to_owned(), Value::from("merged")),
            ("overlord.merge.pr".to_owned(), Value::I64(7)),
            ("overlord.merge.repo".to_owned(), Value::from(REPO)),
            ("overlord.merge.slot".to_owned(), Value::I64(7)),
            ("overlord.ticket.slug".to_owned(), Value::from("m1")),
            ("overlord.workspace".to_owned(), Value::from(KEY)),
        ]
    );
    assert!((secs(row.start_time) - (T0 + 400.0)).abs() < 1e-3);
    assert!((secs(row.end_time) - (T0 + 700.0)).abs() < 1e-3);
    let events: Vec<(String, f64)> = row
        .events
        .iter()
        .map(|e| (e.name.to_string(), secs(e.timestamp)))
        .collect();
    // From its order, since the slot last ended: every event after it is an event of the same span.
    assert_eq!(
        events.iter().map(|e| e.0.as_str()).collect::<Vec<_>>(),
        ["attached", "review-asked", "ready", "called"]
    );
    assert!((events[0].1 - (T0 + 450.0)).abs() < 1e-3);
    assert!((events[3].1 - (T0 + 600.0)).abs() < 1e-3);
    assert_eq!(row.parent_span_id, opentelemetry::trace::SpanId::INVALID);

    let metrics = mem.metrics.get_finished_metrics().unwrap();
    let duration = metrics
        .iter()
        .flat_map(ResourceMetrics::scope_metrics)
        .flat_map(ScopeMetrics::metrics)
        .filter(|m| m.name() == "overlord.merge.slot.duration")
        .last()
        .expect("the merge slot's duration");
    let points = match duration.data() {
        opentelemetry_sdk::metrics::data::AggregatedMetrics::F64(
            opentelemetry_sdk::metrics::data::MetricData::Histogram(h),
        ) => h.data_points().count(),
        other => panic!("not an f64 histogram: {other:?}"),
    };
    assert_eq!(points, 1);

    // A second pass with the returned cursor emits nothing new.
    mem.spans.reset();
    telemetry_pass(&db, next).unwrap();
    assert!(spans(&mem).is_empty());
    mem.sdk.shutdown();
}

#[test]
fn a_pass_with_telemetry_off_moves_its_cursor_and_records_nothing() {
    let turn = blocking_test_turn();
    let db = db();
    let cursor = cursor_now(&db).unwrap();
    merge(&db, 3, T0, "ordered", "");
    merge(&db, 3, T0 + 5.0, "cancelled", "");
    let next = telemetry_pass(&db, cursor).unwrap();
    assert_eq!(next.merges, cursor.merges + 2);
    // Then started: the rows the earlier pass read stay read.
    let mem = start(turn);
    telemetry_pass(&db, next).unwrap();
    assert!(spans(&mem).is_empty());
    mem.sdk.shutdown();
}

#[test]
fn the_daemons_pass_skips_what_was_written_before_its_first_round_then_follows_its_cursor() {
    let turn = blocking_test_turn();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let world = World::new();
    let swarm = Swarm::of(
        db(),
        &world.env,
        Arc::new(FakeClock::new(T0)),
        Arc::new(FakeHost::down()),
    )
    .unwrap();
    let mem = start(turn);
    merge(&swarm.db(), 1, T0, "ordered", "");
    merge(&swarm.db(), 1, T0 + 10.0, "merged", "");
    let mut pass = TelemetryPass::default();
    rt.block_on(pass.run(&swarm)).unwrap();
    assert!(spans(&mem).is_empty());
    merge(&swarm.db(), 2, T0 + 20.0, "ordered", "");
    merge(&swarm.db(), 2, T0 + 30.0, "merged", "");
    rt.block_on(pass.run(&swarm)).unwrap();
    let names: Vec<String> = spans(&mem).iter().map(|s| s.name.to_string()).collect();
    assert_eq!(names, ["merge.slot"]);
    rt.block_on(pass.run(&swarm)).unwrap();
    assert_eq!(spans(&mem).len(), 1);
    mem.sdk.shutdown();
}
