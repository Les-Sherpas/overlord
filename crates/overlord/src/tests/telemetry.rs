//! The TS otel and privacy tests, on in-memory exporters (no collector, no network): telemetry off records
//! nothing and leaves every wrapped body's answer unchanged; on, a job-shaped span carries its send as a child, its log
//! line (with its trace ids, and as a log record), its histogram and the gauges; a failure is recorded by its type
//! only; and every attribute exported is on the allowlist, never a body, a payload, an error text or a note. Each test
//! runs under the process's subscriber (`telemetry::subscriber`), on this thread, its lines kept.
//!
//! The SDK is one per process, so each test holds `telemetry::otel::test_turn()` from its first line to its last, and
//! starts it through `TestSdk::start`, which takes that turn. A test module that skips the turn cannot start it at
//! all: `otel::start_with` is private to `telemetry::otel`.
#![allow(clippy::assert_is_empty)]

use std::sync::{Arc, Mutex, PoisonError};

use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::telemetry::attributes::ATTR_KEYS;
use crate::telemetry::config::TelemetryConfig;
use crate::telemetry::gauges::{DbReader, register_gauges};
use crate::telemetry::otel::{
    AttrValue, Exporters, Span, SpanKind, StartOptions, TestSdk, TestTurn, count_provider_error,
    fail_span, otlp_exporters, record_job_duration, record_span, set_attrs, start_telemetry,
    telemetry_on, test_turn, with_span,
};
use crate::telemetry::pass::{cursor_now, telemetry_pass};
use crate::telemetry::subscriber::subscriber;
use opentelemetry::trace::Status;
use opentelemetry::{KeyValue, Value};
use opentelemetry_sdk::logs::InMemoryLogExporter;
use opentelemetry_sdk::metrics::InMemoryMetricExporter;
use opentelemetry_sdk::metrics::data::{
    AggregatedMetrics, MetricData, ResourceMetrics, ScopeMetrics,
};
use opentelemetry_sdk::trace::{InMemorySpanExporter, SpanData};
use overlord_core::clock::{Clock, FixedClock};
use overlord_db::{Db, testdb};

/// The lines the subscriber wrote.
#[derive(Clone, Default)]
struct Lines(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Lines {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Lines {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

/// The subscriber, on this thread until the guard drops (a `tokio::test` polls everything here), and its lines.
fn logged() -> (tracing::subscriber::DefaultGuard, Lines) {
    let lines = Lines::default();
    let writer = lines.clone();
    let guard = tracing::subscriber::set_default(subscriber(move || writer.clone()));
    // A call site another thread hit first with no subscriber is cached as unwanted: rebuild with this one in place.
    tracing::callsite::rebuild_interest_cache();
    (guard, lines)
}

const KEY: &str = "/test/telemetry";
const T0: f64 = 1_790_000_000.0;

fn config(logs: bool) -> TelemetryConfig {
    TelemetryConfig {
        endpoint: "http://127.0.0.1:1".to_owned(),
        headers: std::collections::BTreeMap::new(),
        logs,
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
    logs: InMemoryLogExporter,
}

impl Memory {
    /// The SDK on this test's `turn` (`test_turn()`), on in-memory exporters.
    fn start(turn: TestTurn, logs: bool) -> Memory {
        let spans = InMemorySpanExporter::default();
        let metrics = InMemoryMetricExporter::default();
        let log_exporter = InMemoryLogExporter::default();
        let sdk = TestSdk::start(
            turn,
            &config(logs),
            Exporters {
                spans: spans.clone(),
                metrics: metrics.clone(),
                logs: log_exporter.clone(),
            },
            StartOptions::default(),
        )
        .unwrap();
        Memory {
            sdk,
            spans,
            metrics,
            logs: log_exporter,
        }
    }

    fn spans(&self) -> Vec<SpanData> {
        self.sdk.flush();
        self.spans.get_finished_spans().unwrap()
    }

    fn metrics(&self) -> Vec<ResourceMetrics> {
        self.sdk.flush();
        self.metrics.get_finished_metrics().unwrap()
    }
}

fn db() -> Arc<Mutex<Db>> {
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
    // One open ticket, so the subjects gauge has a point: the Rust SDK exports no gauge it observed nothing for.
    db.conn()
        .execute(
            "INSERT INTO subjects (workspace, slug, created_ts) VALUES (?, 's', ?)",
            rusqlite::params![KEY, T0],
        )
        .unwrap();
    Arc::new(Mutex::new(db))
}

fn fixed_clock() -> Arc<dyn Clock> {
    Arc::new(FixedClock::new(T0))
}

fn reader(db: &Arc<Mutex<Db>>) -> DbReader {
    let db = Arc::clone(db);
    Arc::new(move |f| f(&db.lock().unwrap_or_else(PoisonError::into_inner)))
}

fn attr<'a>(s: &'a SpanData, key: &str) -> Option<&'a Value> {
    s.attributes
        .iter()
        .find(|kv| kv.key.as_str() == key)
        .map(|kv| &kv.value)
}

fn metric_names(all: &[ResourceMetrics]) -> Vec<String> {
    all.iter()
        .flat_map(ResourceMetrics::scope_metrics)
        .flat_map(ScopeMetrics::metrics)
        .map(|m| m.name().to_owned())
        .collect()
}

/// Every data point's attributes.
fn point_attrs(all: &[ResourceMetrics]) -> Vec<Vec<KeyValue>> {
    fn of<T>(data: &MetricData<T>) -> Vec<Vec<KeyValue>> {
        match data {
            MetricData::Gauge(g) => g
                .data_points()
                .map(|p| p.attributes().cloned().collect())
                .collect(),
            MetricData::Sum(s) => s
                .data_points()
                .map(|p| p.attributes().cloned().collect())
                .collect(),
            MetricData::Histogram(h) => h
                .data_points()
                .map(|p| p.attributes().cloned().collect())
                .collect(),
            MetricData::ExponentialHistogram(h) => h
                .data_points()
                .map(|p| p.attributes().cloned().collect())
                .collect(),
        }
    }
    all.iter()
        .flat_map(ResourceMetrics::scope_metrics)
        .flat_map(ScopeMetrics::metrics)
        .flat_map(|m| match m.data() {
            AggregatedMetrics::F64(d) => of(d),
            AggregatedMetrics::U64(d) => of(d),
            AggregatedMetrics::I64(d) => of(d),
        })
        .collect()
}

#[derive(Debug)]
struct Boom;

#[tokio::test]
async fn telemetry_off_starts_no_sdk_and_the_helpers_run_their_work_unchanged() {
    let _turn = test_turn().await;
    let (_logging, lines) = logged();
    assert!(start_telemetry(None).unwrap().is_none());
    assert!(!telemetry_on());
    let ok: Result<i64, String> =
        with_span("work", Vec::new(), SpanKind::Internal, |span| async move {
            set_attrs(
                &span,
                vec![("overlord.job.outcome", AttrValue::Str("done".to_owned()))],
            );
            tracing::info!(target: "overlord", "telemetry off");
            Ok(42)
        })
        .await;
    assert_eq!(ok, Ok(42));
    let err: Result<(), String> = with_span("work", Vec::new(), SpanKind::Producer, |_| async {
        Err("boom".to_owned())
    })
    .await;
    assert_eq!(err, Err("boom".to_owned()));
    let span = Span::default();
    fail_span(&span, "Refused");
    record_job_duration(1.5, Vec::new());
    count_provider_error(Vec::new());
    record_span("merge.slot", Vec::new(), T0, T0 + 1.0, &[]);
    // No trace ids on the line: the span samples nothing.
    assert!(
        lines.text().ends_with(" telemetry off\n"),
        "{}",
        lines.text()
    );
}

#[tokio::test]
async fn one_job_run_its_span_its_log_line_a_histogram_and_a_gauge_point() {
    let turn = test_turn().await;
    let (_logging, lines) = logged();
    let db = db();
    let mem = Memory::start(turn, true);
    register_gauges(&reader(&db), &fixed_clock());
    let job = "otel.test";
    let out: Result<&str, String> = with_span(
        job,
        vec![
            ("overlord.job.id", AttrValue::Str("1".to_owned())),
            ("overlord.job.type", AttrValue::Str(job.to_owned())),
            ("overlord.workspace", AttrValue::Str(KEY.to_owned())),
        ],
        SpanKind::Internal,
        |span| async move {
            tracing::info!(target: "overlord", "otel test ran");
            set_attrs(
                &span,
                vec![("overlord.job.outcome", AttrValue::Str("done".to_owned()))],
            );
            record_job_duration(
                0.2,
                vec![("overlord.job.outcome", AttrValue::Str("done".to_owned()))],
            );
            Ok("ok")
        },
    )
    .await;
    assert_eq!(out, Ok("ok"));
    let spans = mem.spans();
    let job_span = spans.iter().find(|s| s.name == job).expect("the job span");
    assert_eq!(attr(job_span, "overlord.job.id"), Some(&Value::from("1")));
    assert_eq!(
        attr(job_span, "overlord.workspace"),
        Some(&Value::from(KEY))
    );
    assert_eq!(
        attr(job_span, "overlord.job.outcome"),
        Some(&Value::from("done"))
    );

    let records = mem.logs.get_emitted_logs().unwrap();
    let line = records
        .iter()
        .find(|l| {
            l.record.body()
                == Some(&opentelemetry::logs::AnyValue::from(
                    "otel test ran".to_owned(),
                ))
        })
        .expect("the log record");
    let cx = line.record.trace_context().expect("its trace context");
    assert_eq!(cx.trace_id, job_span.span_context.trace_id());
    assert_eq!(cx.span_id, job_span.span_context.span_id());
    let suffix = format!(
        " otel test ran trace_id={} span_id={}\n",
        job_span.span_context.trace_id(),
        job_span.span_context.span_id()
    );
    assert!(lines.text().ends_with(&suffix), "{}", lines.text());

    let names = metric_names(&mem.metrics());
    for name in [
        "overlord.job.duration",
        "overlord.jobs.queued",
        "overlord.subjects",
        "overlord.sessions",
    ] {
        assert!(names.iter().any(|n| n == name), "{name}: {names:?}");
    }
    mem.sdk.shutdown();
}

#[tokio::test]
async fn a_failing_body_sets_the_error_status_and_records_the_exception_by_its_type_never_its_message()
 {
    let turn = test_turn().await;
    let (_logging, _) = logged();
    let mem = Memory::start(turn, false);
    let out: Result<(), Boom> = with_span("otel.test", Vec::new(), SpanKind::Internal, |_| async {
        Err(Boom)
    })
    .await;
    assert!(out.is_err());
    let spans = mem.spans();
    let span = spans.iter().find(|s| s.name == "otel.test").unwrap();
    assert_eq!(span.status, Status::error("Boom"));
    assert_eq!(attr(span, "error.type"), Some(&Value::from("Boom")));
    let ex = span.events.iter().find(|e| e.name == "exception").unwrap();
    assert_eq!(ex.attributes, vec![KeyValue::new("exception.type", "Boom")]);
    // A second start while this one runs is refused: the message `telemetry::otel::start_with` gives.
    let refused = TestSdk::second_start_error(
        &config(false),
        Exporters {
            spans: InMemorySpanExporter::default(),
            metrics: InMemoryMetricExporter::default(),
            logs: InMemoryLogExporter::default(),
        },
        StartOptions::default(),
    );
    assert_eq!(
        refused.message(),
        "telemetry already started in this process"
    );
    mem.sdk.shutdown();
    assert!(!telemetry_on());
    mem.sdk.shutdown();
}

const PLANTED_ERROR: &str = "PLANTED-provider-error-text";
const PLANTED_NOTE: &str = "PLANTED-merge-note";

#[tokio::test]
async fn telemetry_exports_allowlisted_keys_only_and_no_error_text_or_note() {
    let turn = test_turn().await;
    let (_logging, _) = logged();
    let db = db();
    let mem = Memory::start(turn, false);
    register_gauges(&reader(&db), &fixed_clock());
    let _: Result<i64, String> = with_span(
        "otel.privacy",
        vec![("overlord.workspace", AttrValue::Str(KEY.to_owned()))],
        SpanKind::Internal,
        |_| async { Ok(1) },
    )
    .await;
    // A failure whose message echoes a secret: its span says only the error's type.
    let failing = |_| async { Err::<(), _>(Boom) };
    let _ = with_span(
        "otel.privacy-fails",
        Vec::new(),
        SpanKind::Internal,
        failing,
    )
    .await;
    tracing::info!(target: "overlord", "upstream said: {PLANTED_ERROR}");
    {
        let db = db.lock().unwrap();
        let cursor = cursor_now(&db).unwrap();
        for (ts, kind) in [
            (T0, "ordered"),
            (T0 + 1.0, "head-moved"),
            (T0 + 2.0, "cancelled"),
        ] {
            db.conn()
                .execute(
                    "INSERT INTO merge_event (workspace, slot_no, ts, kind, detail) VALUES (?,?,?,?,?)",
                    rusqlite::params![KEY, 3, ts, kind, PLANTED_NOTE],
                )
                .unwrap();
        }
        telemetry_pass(&db, cursor).unwrap();
    }
    count_provider_error(vec![
        ("http.response.status_code", AttrValue::Int(429)),
        (
            "gen_ai.request.model",
            AttrValue::Str("anthropic/claude".to_owned()),
        ),
    ]);
    let spans = mem.spans();
    let metrics = mem.metrics();
    // Log lines are free text: with `otel.logs` off (the default) none is exported.
    assert!(mem.logs.get_emitted_logs().unwrap().is_empty());
    let mut names: Vec<String> = spans.iter().map(|s| s.name.to_string()).collect();
    names.sort();
    assert_eq!(names, ["merge.slot", "otel.privacy", "otel.privacy-fails"]);
    let metric = metric_names(&metrics);
    for name in [
        "overlord.merge.slot.duration",
        "overlord.provider.errors",
        "overlord.subjects",
        "overlord.jobs.queued",
        "overlord.sessions",
    ] {
        assert!(metric.iter().any(|n| n == name), "{name}: {metric:?}");
    }
    let mut sets: Vec<Vec<KeyValue>> = point_attrs(&metrics);
    for s in &spans {
        sets.push(s.attributes.clone());
        sets.extend(s.events.iter().map(|e| e.attributes.clone()));
        let status = match &s.status {
            Status::Error { description } => description.to_string(),
            _ => String::new(),
        };
        for planted in [PLANTED_ERROR, PLANTED_NOTE] {
            assert!(!status.contains(planted));
            assert!(!s.name.contains(planted));
        }
    }
    for set in sets {
        for kv in set {
            assert!(
                ATTR_KEYS.contains(&kv.key.as_str()),
                "not allowlisted: {}",
                kv.key
            );
            let value = kv.value.to_string();
            for planted in [PLANTED_ERROR, PLANTED_NOTE] {
                assert!(!value.contains(planted), "{}: {value}", kv.key);
            }
        }
    }
    mem.sdk.shutdown();
}

fn otlp(protocol: &str, headers: &[(&str, &str)]) -> TelemetryConfig {
    TelemetryConfig {
        endpoint: "http://127.0.0.1:4318".to_owned(),
        protocol: protocol.to_owned(),
        headers: headers
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        ..config(false)
    }
}

#[tokio::test]
async fn the_otlp_exporters_build_for_every_protocol_without_reaching_the_collector() {
    let headers = [("authorization", "Bearer t")];
    for protocol in ["http/protobuf", "http/json", "grpc", "anything else"] {
        let built = otlp_exporters(&otlp(protocol, &headers));
        let Ok(built) = built else {
            panic!("{protocol}: {:?}", built.err());
        };
        let client = if protocol == "grpc" { "Tonic" } else { "Http" };
        let spans = format!("{:?}", built.spans);
        assert!(spans.contains(client), "{protocol}: {spans}");
    }
}

#[tokio::test]
async fn a_grpc_header_that_is_no_header_name_or_value_is_the_exporters_error() {
    for headers in [[("bad header", "v")], [("authorization", "line\nbreak")]] {
        let Err(e) = otlp_exporters(&otlp("grpc", &headers)) else {
            panic!("{headers:?} built");
        };
        assert!(e.message().starts_with("otel exporter: "), "{e}");
    }
}
