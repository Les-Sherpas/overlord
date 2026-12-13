//! overlordd's OpenTelemetry, the SDK started from a [`TelemetryConfig`], and the helpers
//! overlord's code calls.
//!
//! Off (the default), [`start_telemetry`] with no config builds nothing, and every helper here records nothing: a
//! wrapped body runs unchanged. On, the SDK's providers export over OTLP until [`Telemetry::shutdown`], which flushes
//! (at most [`SHUTDOWN`]) and puts the no-ops back. One SDK per process: a second start before the shutdown is refused,
//! which is why the in-process tests take one turn each (the `#[cfg(test)]` `TestSdk` below).
//!
//! TS registers the SDK as the API's global providers; here the providers live in this module's one slot, which every
//! helper reads, so nothing outside overlord sees them. Spans are `tracing` spans: the process's subscriber
//! (`telemetry::subscriber`) hands them to the SDK through [`tracer_layer`], and the log lines to it through
//! [`LogRecords`] when `otel.logs` is on. Entering a span makes its context current, so a span started inside its
//! body, and a log line written there, see it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use opentelemetry::logs::Severity;
use opentelemetry::metrics::{Counter, Histogram, Meter, MeterProvider as _};
use opentelemetry::trace::{
    Span as _, SpanBuilder, Status, TraceContextExt as _, Tracer as _, TracerProvider as _,
};
use opentelemetry::{Context, KeyValue, Value};
use opentelemetry_appender_tracing::layer::OpenTelemetryTracingBridge;
use opentelemetry_sdk::Resource;
use opentelemetry_sdk::error::OTelSdkResult;
use opentelemetry_sdk::logs::{LogBatch, LogExporter, SdkLogger, SdkLoggerProvider};
use opentelemetry_sdk::metrics::data::ResourceMetrics;
use opentelemetry_sdk::metrics::exporter::PushMetricExporter;
use opentelemetry_sdk::metrics::{PeriodicReader, SdkMeterProvider, Temporality};
use opentelemetry_sdk::trace::{Sampler, SdkTracer, SdkTracerProvider, SpanData, SpanExporter};
use overlord_core::Error;
use overlord_core::state::log_sink;
use tracing::Subscriber;
use tracing_opentelemetry::OpenTelemetrySpanExt as _;
use tracing_subscriber::Layer;
use tracing_subscriber::registry::LookupSpan;

use super::config::TelemetryConfig;

/// The instrumentation scope of everything overlord records.
pub const SCOPE: &str = "overlord";

/// How long [`Telemetry::shutdown`] waits for the last exports: a collector that is down never holds overlordd's stop.
pub const SHUTDOWN: Duration = Duration::from_secs(5);

/// Second-sized buckets: the SDK's defaults (0…10000) are sized for milliseconds.
const JOB_BUCKETS: [f64; 13] = [
    0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0, 60.0, 120.0, 300.0, 600.0,
];
const MERGE_SLOT_BUCKETS: [f64; 10] = [
    60.0, 300.0, 900.0, 1800.0, 3600.0, 7200.0, 14_400.0, 43_200.0, 86_400.0, 259_200.0,
];

/// A span's kind: the ones overlord starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpanKind {
    #[default]
    Internal,
    Producer,
}

/// One attribute's value.
#[derive(Debug, Clone, PartialEq)]
pub enum AttrValue {
    Str(String),
    Int(i64),
    Float(f64),
}

/// A span's attributes, by allowlisted name (`telemetry::attributes::ATTR_KEYS`).
pub type Attrs = Vec<(&'static str, AttrValue)>;

pub(crate) fn key_values(attrs: Attrs) -> Vec<KeyValue> {
    attrs
        .into_iter()
        .map(|(k, v)| {
            let value = match v {
                AttrValue::Str(s) => Value::from(s),
                AttrValue::Int(n) => Value::I64(n),
                AttrValue::Float(f) => Value::F64(f),
            };
            KeyValue::new(k, value)
        })
        .collect()
}

/// The instruments while the SDK runs.
struct Live {
    tracer: SdkTracer,
    meter: Meter,
    /// The log-record bridge, when `otel.logs` is on.
    logs: Option<OpenTelemetryTracingBridge<SdkLoggerProvider, SdkLogger>>,
    job_duration: Histogram<f64>,
    merge_slot_duration: Histogram<f64>,
    provider_errors: Counter<u64>,
    /// The gauges registered on `meter` (`telemetry::gauges`), kept for the SDK's lifetime.
    gauges: Mutex<Vec<Box<dyn std::any::Any + Send + Sync>>>,
}

/// Null when the SDK does not run, which makes every recording helper a no-op.
static LIVE: RwLock<Option<Arc<Live>>> = RwLock::new(None);

fn live() -> Option<Arc<Live>> {
    LIVE.read().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Whether the SDK runs in this process.
pub fn telemetry_on() -> bool {
    live().is_some()
}

/// The meter while the SDK runs (`telemetry::gauges` registers on it), and the slot keeping what it registers.
pub(crate) fn with_meter(f: impl FnOnce(&Meter) -> Vec<Box<dyn std::any::Any + Send + Sync>>) {
    if let Some(live) = live() {
        let kept = f(&live.meter);
        live.gauges
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(kept);
    }
}

/// The three exporters a start builds its pipelines on.
#[derive(Debug)]
pub struct Exporters<S, M, L> {
    pub spans: S,
    pub metrics: M,
    pub logs: L,
}

/// What a start may change: the metric export interval (the SDK's 60 s by default).
#[derive(Debug, Clone, Copy, Default)]
pub struct StartOptions {
    pub export_interval: Option<Duration>,
}

/// The running SDK: flush what is batched, or shut it down.
#[derive(Debug)]
pub struct Telemetry {
    tracer: SdkTracerProvider,
    meter: SdkMeterProvider,
    logger: Option<SdkLoggerProvider>,
    stopped: AtomicBool,
}

impl Telemetry {
    /// Export what is batched now, metrics included. Blocks until the exports answer.
    pub fn flush(&self) {
        let _ = self.tracer.force_flush();
        let _ = self.meter.force_flush();
        if let Some(logger) = &self.logger {
            let _ = logger.force_flush();
        }
    }

    /// Flush (at most [`SHUTDOWN`]), stop the providers and put the no-ops back. A second call does nothing. Blocks.
    pub fn shutdown(&self) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        *LIVE.write().unwrap_or_else(PoisonError::into_inner) = None;
        std::thread::scope(|s| {
            s.spawn(|| self.tracer.shutdown_with_timeout(SHUTDOWN));
            s.spawn(|| self.meter.shutdown_with_timeout(SHUTDOWN));
            if let Some(logger) = &self.logger {
                s.spawn(|| logger.shutdown_with_timeout(SHUTDOWN));
            }
        });
    }
}

/// The target of the SDK's own complaints (a failed export, an unreadable gauge): written to stderr, never exported
/// as a log record (a failing exporter would feed itself).
pub const DIAG: &str = "overlord::otel";

/// An exporter whose failed exports are written to stderr (TS's `diag` logger at `warn`), passed on unchanged.
#[derive(Debug)]
pub struct Reported<E>(pub E);

fn report(r: OTelSdkResult) -> OTelSdkResult {
    if let Err(e) = &r {
        tracing::error!(target: DIAG, "otel error: {e}");
    }
    r
}

impl<E: SpanExporter> SpanExporter for Reported<E> {
    async fn export(&self, batch: Vec<SpanData>) -> OTelSdkResult {
        report(self.0.export(batch).await)
    }

    fn shutdown_with_timeout(&self, timeout: Duration) -> OTelSdkResult {
        self.0.shutdown_with_timeout(timeout)
    }

    fn force_flush(&self) -> OTelSdkResult {
        self.0.force_flush()
    }

    fn set_resource(&mut self, resource: &Resource) {
        self.0.set_resource(resource);
    }
}

impl<E: PushMetricExporter> PushMetricExporter for Reported<E> {
    async fn export(&self, metrics: &ResourceMetrics) -> OTelSdkResult {
        report(self.0.export(metrics).await)
    }

    fn force_flush(&self) -> OTelSdkResult {
        self.0.force_flush()
    }

    fn shutdown_with_timeout(&self, timeout: Duration) -> OTelSdkResult {
        self.0.shutdown_with_timeout(timeout)
    }

    fn temporality(&self) -> Temporality {
        self.0.temporality()
    }
}

impl<E: LogExporter> LogExporter for Reported<E> {
    async fn export(&self, batch: LogBatch<'_>) -> OTelSdkResult {
        report(self.0.export(batch).await)
    }

    fn shutdown_with_timeout(&self, timeout: Duration) -> OTelSdkResult {
        self.0.shutdown_with_timeout(timeout)
    }

    fn event_enabled(&self, level: Severity, target: &str, name: Option<&str>) -> bool {
        self.0.event_enabled(level, target, name)
    }

    fn set_resource(&mut self, resource: &Resource) {
        self.0.set_resource(resource);
    }
}

/// The OTLP exporters of `cfg.protocol`: HTTP posts to `<endpoint>/v1/<signal>` with the headers, gRPC sends them
/// as metadata to the endpoint itself.
pub type OtlpExporters = Exporters<
    opentelemetry_otlp::SpanExporter,
    opentelemetry_otlp::MetricExporter,
    opentelemetry_otlp::LogExporter,
>;

fn build_error(e: &impl std::fmt::Display) -> Error {
    Error::internal(format!("otel exporter: {e}"))
}

/// `otlpExporters`. The gRPC channel is built on the calling tokio runtime, which must outlive it.
pub fn otlp_exporters(cfg: &TelemetryConfig) -> Result<OtlpExporters, Error> {
    use opentelemetry_otlp::{Protocol, WithExportConfig as _, WithHttpConfig as _};
    let headers: HashMap<String, String> = cfg
        .headers
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let http = |protocol: Protocol| -> Result<OtlpExporters, Error> {
        let url = |signal: &str| format!("{}/v1/{signal}", cfg.endpoint);
        Ok(Exporters {
            spans: opentelemetry_otlp::SpanExporter::builder()
                .with_http()
                .with_protocol(protocol)
                .with_endpoint(url("traces"))
                .with_headers(headers.clone())
                .build()
                .map_err(|e| build_error(&e))?,
            metrics: opentelemetry_otlp::MetricExporter::builder()
                .with_http()
                .with_protocol(protocol)
                .with_endpoint(url("metrics"))
                .with_headers(headers.clone())
                .build()
                .map_err(|e| build_error(&e))?,
            logs: opentelemetry_otlp::LogExporter::builder()
                .with_http()
                .with_protocol(protocol)
                .with_endpoint(url("logs"))
                .with_headers(headers.clone())
                .build()
                .map_err(|e| build_error(&e))?,
        })
    };
    match cfg.protocol.as_str() {
        "http/json" => http(Protocol::HttpJson),
        "grpc" => {
            use opentelemetry_otlp::WithTonicConfig as _;
            use opentelemetry_otlp::tonic_types::metadata::MetadataMap;
            let mut map = http::HeaderMap::new();
            for (name, value) in &cfg.headers {
                let name =
                    http::HeaderName::from_bytes(name.as_bytes()).map_err(|e| build_error(&e))?;
                let value = http::HeaderValue::from_str(value).map_err(|e| build_error(&e))?;
                map.insert(name, value);
            }
            let metadata = || MetadataMap::from_headers(map.clone());
            Ok(Exporters {
                spans: opentelemetry_otlp::SpanExporter::builder()
                    .with_tonic()
                    .with_endpoint(cfg.endpoint.clone())
                    .with_metadata(metadata())
                    .build()
                    .map_err(|e| build_error(&e))?,
                metrics: opentelemetry_otlp::MetricExporter::builder()
                    .with_tonic()
                    .with_endpoint(cfg.endpoint.clone())
                    .with_metadata(metadata())
                    .build()
                    .map_err(|e| build_error(&e))?,
                logs: opentelemetry_otlp::LogExporter::builder()
                    .with_tonic()
                    .with_endpoint(cfg.endpoint.clone())
                    .with_metadata(metadata())
                    .build()
                    .map_err(|e| build_error(&e))?,
            })
        }
        _ => http(Protocol::HttpBinary),
    }
}

/// `startTelemetry`: the SDK on OTLP for `cfg`, or `None` for no config, before building any of it.
pub fn start_telemetry(cfg: Option<&TelemetryConfig>) -> Result<Option<Telemetry>, Error> {
    let Some(cfg) = cfg else {
        return Ok(None);
    };
    if telemetry_on() {
        return Err(Error::internal("telemetry already started in this process"));
    }
    let exporters = otlp_exporters(cfg)?;
    start_with(cfg, exporters, StartOptions::default()).map(Some)
}

/// The SDK's tracer while it runs, else one that samples nothing: what [`tracer_layer`] builds spans with, so the
/// process's one subscriber outlives every start and shutdown.
#[derive(Debug, Clone, Copy)]
pub struct LiveTracer;

/// The tracer of a provider with no exporter that samples nothing: spans while telemetry is off.
static OFF: std::sync::LazyLock<(SdkTracerProvider, SdkTracer)> = std::sync::LazyLock::new(|| {
    let provider = SdkTracerProvider::builder()
        .with_sampler(Sampler::AlwaysOff)
        .build();
    let tracer = provider.tracer(SCOPE);
    (provider, tracer)
});

impl opentelemetry::trace::Tracer for LiveTracer {
    type Span = opentelemetry_sdk::trace::Span;

    fn build_with_context(&self, builder: SpanBuilder, parent_cx: &Context) -> Self::Span {
        match live() {
            Some(live) => live.tracer.build_with_context(builder, parent_cx),
            None => OFF.1.build_with_context(builder, parent_cx),
        }
    }
}

/// The subscriber's span layer: `tracing` spans become the SDK's (named by `otel.name`, of kind `otel.kind`), with
/// the attributes overlord sets and nothing more: no code location, thread, target, level or timings, and no event
/// (a log line is free text: [`LogRecords`] decides about those).
pub fn tracer_layer<S>() -> impl Layer<S>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    tracing_opentelemetry::layer()
        .with_tracer(LiveTracer)
        .with_location(false)
        .with_threads(false)
        .with_target(false)
        .with_level(false)
        .with_tracked_inactivity(false)
        .with_filter(tracing_subscriber::filter::filter_fn(spans_only))
}

/// Whether `meta` is a span's (not an event's).
fn spans_only(meta: &tracing::Metadata<'_>) -> bool {
    meta.is_span()
}

/// The subscriber's log-record layer: with `otel.logs` on, each log line becomes an OTLP log record, in the trace of
/// the span it was written in. Not the SDK's own complaints ([`DIAG`]), nor a line a client's verb sends its client.
#[derive(Debug, Clone, Copy)]
pub struct LogRecords;

impl<S> Layer<S> for LogRecords
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_event(&self, event: &tracing::Event<'_>, ctx: tracing_subscriber::layer::Context<'_, S>) {
        if event.metadata().target() == DIAG || log_sink().is_some() {
            return;
        }
        if let Some(bridge) = live().as_ref().and_then(|live| live.logs.as_ref()) {
            bridge.on_event(event, ctx);
        }
    }
}

/// What the subscriber appends to a log line written inside a span while telemetry runs: `trace_id=… span_id=…`.
pub fn trace_suffix() -> Option<String> {
    live()?;
    let cx = Context::current();
    let span = cx.span();
    let sc = span.span_context();
    sc.is_valid()
        .then(|| format!("trace_id={} span_id={}", sc.trace_id(), sc.span_id()))
}

/// The process's one in-process SDK turn: the SDK is one per process, so the tests that start it take turns here. One
/// static, in the module that starts it, and the only lock any test module takes.
#[cfg(test)]
static TEST_TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Whether a [`TestTurn`] is alive. [`start_with`] and [`start_telemetry`] start nothing without one, so a test
/// module cannot reach the SDK behind the turn's back.
#[cfg(test)]
static TEST_TURN_HELD: AtomicBool = AtomicBool::new(false);

/// One test's turn on `TEST_TURN`, held until it drops: while it lives, no other test starts the SDK or reads
/// [`telemetry_on`].
#[cfg(test)]
#[derive(Debug)]
pub(crate) struct TestTurn {
    /// The lock itself: held, never read.
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

#[cfg(test)]
impl Drop for TestTurn {
    fn drop(&mut self) {
        TEST_TURN_HELD.store(false, Ordering::SeqCst);
    }
}

/// Take the process's SDK turn, waiting for the test that holds it: what a test does before it starts the SDK, and
/// before it asserts that none runs.
#[cfg(test)]
pub(crate) async fn test_turn() -> TestTurn {
    let guard = TEST_TURN.lock().await;
    TEST_TURN_HELD.store(true, Ordering::SeqCst);
    TestTurn { _guard: guard }
}

/// [`test_turn`] for a `#[test]` with no runtime of its own, which blocks its thread until the turn is free.
///
/// # Panics
///
/// Inside a runtime: take [`test_turn`] there instead.
#[cfg(test)]
pub(crate) fn blocking_test_turn() -> TestTurn {
    let guard = TEST_TURN.blocking_lock();
    TEST_TURN_HELD.store(true, Ordering::SeqCst);
    TestTurn { _guard: guard }
}

/// The turn a start under `cfg(test)` must hold: the only way a test reaches [`start_with`] is [`TestSdk::start`],
/// which takes it, so a new test module cannot start the SDK without it.
#[cfg(test)]
fn assert_test_turn_held() {
    assert!(
        TEST_TURN_HELD.load(Ordering::SeqCst),
        "the telemetry SDK is one per process: a test starts it through \
         `telemetry::otel::TestSdk::start` (or, driving a start by hand, after `telemetry::otel::test_turn`)"
    );
}

/// The SDK one test runs, with the turn it holds. The only way a test starts the SDK, so no test module can start
/// one without the guard. Dropping it shuts the SDK down (`telemetry_on` false again) and then frees the turn for
/// the next test, in that order.
#[cfg(test)]
#[derive(Debug)]
pub(crate) struct TestSdk {
    telemetry: Telemetry,
    _turn: TestTurn,
}

#[cfg(test)]
impl TestSdk {
    /// The SDK on `exporters`, on `turn` — the process's one turn, from [`test_turn`].
    pub(crate) fn start<S, M, L>(
        turn: TestTurn,
        cfg: &TelemetryConfig,
        exporters: Exporters<S, M, L>,
        opts: StartOptions,
    ) -> Result<TestSdk, Error>
    where
        S: SpanExporter + 'static,
        M: PushMetricExporter,
        L: LogExporter + 'static,
    {
        let telemetry = start_with(cfg, exporters, opts)?;
        Ok(TestSdk {
            telemetry,
            _turn: turn,
        })
    }

    /// The error a second start gives while a test's SDK runs: the refusal the tests pin by message. The error says
    /// the second start was accepted when it should not have been, so a broken refusal fails the test that reads it.
    pub(crate) fn second_start_error<S, M, L>(
        cfg: &TelemetryConfig,
        exporters: Exporters<S, M, L>,
        opts: StartOptions,
    ) -> Error
    where
        S: SpanExporter + 'static,
        M: PushMetricExporter,
        L: LogExporter + 'static,
    {
        match start_with(cfg, exporters, opts) {
            Err(e) => e,
            Ok(second) => {
                second.shutdown();
                Error::internal("a second start was accepted while one ran")
            }
        }
    }

    /// Export what this SDK has batched now.
    pub(crate) fn flush(&self) {
        self.telemetry.flush();
    }

    /// Stop this SDK before the test ends: `telemetry_on` false again, the turn held until this drops.
    pub(crate) fn shutdown(&self) {
        self.telemetry.shutdown();
    }
}

#[cfg(test)]
impl Drop for TestSdk {
    fn drop(&mut self) {
        self.telemetry.shutdown();
    }
}

/// The SDK on the given exporters (the tests' in-memory ones; production's [`otlp_exporters`]). Refused while one
/// already runs in this process. Private: production starts it through [`start_telemetry`], a test through
/// `TestSdk::start`, which holds the process's one turn.
fn start_with<S, M, L>(
    cfg: &TelemetryConfig,
    exporters: Exporters<S, M, L>,
    opts: StartOptions,
) -> Result<Telemetry, Error>
where
    S: SpanExporter + 'static,
    M: PushMetricExporter,
    L: LogExporter + 'static,
{
    #[cfg(test)]
    assert_test_turn_held();
    let mut slot = LIVE.write().unwrap_or_else(PoisonError::into_inner);
    if slot.is_some() {
        return Err(Error::internal("telemetry already started in this process"));
    }
    // `OTEL_RESOURCE_ATTRIBUTES` (e.g. `deployment.environment.name`) first, overlord's own attributes over it.
    let resource = Resource::builder()
        .with_service_name(cfg.service_name.clone())
        .with_attributes([
            KeyValue::new("service.instance.id", crate::daemon::loops::hostname()),
            KeyValue::new("service.version", env!("CARGO_PKG_VERSION")),
        ])
        .build();
    let tracer_provider = SdkTracerProvider::builder()
        .with_resource(resource.clone())
        .with_sampler(Sampler::ParentBased(Box::new(Sampler::TraceIdRatioBased(
            cfg.sample_ratio,
        ))))
        .with_batch_exporter(Reported(exporters.spans))
        .build();
    let mut reader = PeriodicReader::builder(Reported(exporters.metrics));
    if let Some(interval) = opts.export_interval {
        reader = reader.with_interval(interval);
    }
    let meter_provider = SdkMeterProvider::builder()
        .with_resource(resource.clone())
        .with_reader(reader.build())
        .build();
    // Log lines are free text (error messages, paths): exported only when `otel.logs` opts in.
    let logger_provider = cfg.logs.then(|| {
        SdkLoggerProvider::builder()
            .with_resource(resource)
            .with_batch_exporter(Reported(exporters.logs))
            .build()
    });
    let meter = meter_provider.meter(SCOPE);
    let live = Live {
        tracer: tracer_provider.tracer(SCOPE),
        logs: logger_provider
            .as_ref()
            .map(OpenTelemetryTracingBridge::new),
        job_duration: meter
            .f64_histogram("overlord.job.duration")
            .with_description("One job run, from its handler's start to its outcome.")
            .with_unit("s")
            .with_boundaries(JOB_BUCKETS.to_vec())
            .build(),
        merge_slot_duration: meter
            .f64_histogram("overlord.merge.slot.duration")
            .with_description(
                "A merge slot, from its order to its end (merged, closed or cancelled).",
            )
            .with_unit("s")
            .with_boundaries(MERGE_SLOT_BUCKETS.to_vec())
            .build(),
        provider_errors: meter
            .u64_counter("overlord.provider.errors")
            .with_description("New provider errors read from sessions by the supervisor.")
            .with_unit("{error}")
            .build(),
        meter,
        gauges: Mutex::new(Vec::new()),
    };
    *slot = Some(Arc::new(live));
    drop(slot);
    Ok(Telemetry {
        tracer: tracer_provider,
        meter: meter_provider,
        logger: logger_provider,
        stopped: AtomicBool::new(false),
    })
}

/// The active span a body runs in; a default one records nothing.
#[derive(Debug, Default, Clone)]
pub struct Span(Option<tracing::Span>);

/// The last path segment of `E`'s type name: the class name TS's `failSpan` reads off an error.
fn type_word<E>() -> &'static str {
    let name = std::any::type_name::<E>();
    let base = name.split('<').next().unwrap_or(name);
    base.rsplit("::").next().unwrap_or(base)
}

/// Run `f` inside an active span named `name`, timed from its start to its answer; an error fails the span (by its
/// type's name) and propagates. With telemetry off the span samples nothing and `f`'s answer comes back unchanged.
#[tracing::instrument(
    name = "span",
    skip_all,
    fields(otel.name = name, otel.kind = kind.as_str())
)]
pub async fn with_span<T, E, F, Fut>(name: &str, attrs: Attrs, kind: SpanKind, f: F) -> Result<T, E>
where
    F: FnOnce(Span) -> Fut,
    Fut: Future<Output = Result<T, E>>,
{
    let handle = Span(Some(tracing::Span::current()));
    set_attrs(&handle, attrs);
    let out = f(handle.clone()).await;
    if out.is_err() {
        fail_span(&handle, type_word::<E>());
    }
    out
}

impl SpanKind {
    /// The kind as `otel.kind` names it.
    fn as_str(self) -> &'static str {
        match self {
            SpanKind::Internal => "internal",
            SpanKind::Producer => "producer",
        }
    }
}

/// Set attributes from the allowlist only.
pub fn set_attrs(span: &Span, attrs: Attrs) {
    if let Some(span) = &span.0 {
        for kv in key_values(attrs) {
            span.set_attribute(kv.key, kv.value);
        }
    }
}

/// Mark `span` failed: error status, an `exception` event and `error.type`, all carrying the error's class name
/// only. Its message is free text (a provider's answer, a payload echoed back) and never exported.
pub fn fail_span(span: &Span, error_type: &str) {
    if let Some(s) = &span.0 {
        s.add_event(
            "exception",
            vec![KeyValue::new("exception.type", error_type.to_owned())],
        );
        s.set_status(Status::error(error_type.to_owned()));
        s.set_attribute("error.type", error_type.to_owned());
    }
}

/// An event inside a recorded span, at its record's time (epoch seconds).
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedEvent {
    pub name: String,
    pub ts: f64,
}

/// Epoch seconds as a `SystemTime`; one before the epoch is the epoch.
fn at(ts: f64) -> SystemTime {
    UNIX_EPOCH + Duration::try_from_secs_f64(ts).unwrap_or_default()
}

/// A span that already happened, timed from overlord's records (epoch seconds): a root span, ended at once.
pub fn record_span(name: &str, attrs: Attrs, start: f64, end: f64, events: &[RecordedEvent]) {
    let Some(live) = live() else {
        return;
    };
    let mut span = live
        .tracer
        .span_builder(name.to_owned())
        .with_attributes(key_values(attrs))
        .with_start_time(at(start))
        .start_with_context(&live.tracer, &Context::new());
    for ev in events {
        span.add_event_with_timestamp(ev.name.clone(), at(ev.ts), Vec::new());
    }
    span.end_with_timestamp(at(end));
}

/// Record one job run's duration.
pub fn record_job_duration(seconds: f64, attrs: Attrs) {
    if let Some(live) = live() {
        live.job_duration.record(seconds, &key_values(attrs));
    }
}

/// Record one merge slot's duration, from its order to its end.
pub fn record_merge_slot_duration(seconds: f64, attrs: Attrs) {
    if let Some(live) = live() {
        live.merge_slot_duration.record(seconds, &key_values(attrs));
    }
}

/// Count one provider error.
pub fn count_provider_error(attrs: Attrs) {
    if let Some(live) = live() {
        live.provider_errors.add(1, &key_values(attrs));
    }
}
