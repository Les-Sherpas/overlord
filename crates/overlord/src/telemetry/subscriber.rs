//! The process's one `tracing` subscriber, installed by `main` for every verb: overlordd's `daemon` and the CLI's
//! alike.
//!
//! A log line is an `info` event (`tracing::info!`) of one of overlord's crates, written to stderr as
//! `2026-12-03T09:00:00+0100 <message>`, local time: the event's `at` field (epoch seconds, a verb's own clock, frozen
//! at `$OVERLORD_NOW` under test) when it has one, else the system clock. Inside a span while telemetry runs the line
//! ends with ` trace_id=… span_id=…`. On a thread with a [`LogSink`] (a verb overlordd
//! runs for a client) the bare message goes to the sink instead. Spans, and with `otel.logs` the lines, also go to the
//! OpenTelemetry SDK (`telemetry::otel`). Other crates' events (the HTTP and gRPC clients') are dropped: overlord
//! writes only its own lines.

use std::fmt::{self, Write as _};
use std::io;
use std::sync::PoisonError;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use overlord_core::state::{LogSink, log_sink, timestamp};
use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::{Event, Subscriber};
use tracing_subscriber::filter::Targets;
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields, MakeWriter};
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::registry::LookupSpan;

use super::otel::{LogRecords, trace_suffix, tracer_layer};

/// The crates whose events are overlord's log lines.
const OURS: [&str; 3] = ["overlord", "overlord_core", "overlord_db"];

/// Install [`subscriber`] on stderr as the process's default. A second call keeps the first.
pub fn init() {
    let _ = tracing::subscriber::set_global_default(subscriber(io::stderr));
}

/// The subscriber [`init`] installs, writing its lines to `writer` instead of stderr.
pub fn subscriber<W>(writer: W) -> impl Subscriber + Send + Sync + 'static
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    build(writer, None)
}

/// [`subscriber`], stamping in `tz` (the system's when `None`).
fn build<W>(writer: W, tz: Option<TimeZone>) -> impl Subscriber + Send + Sync + 'static
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    tracing_subscriber::registry()
        .with(Targets::new().with_targets(OURS.map(|name| (name, LevelFilter::INFO))))
        .with(tracer_layer())
        .with(LogRecords)
        .with(
            tracing_subscriber::fmt::layer()
                .event_format(Line { tz })
                .with_writer(Out(writer))
                // A closed stderr is not worth crashing on, nor worth a complaint on that same stderr.
                .log_internal_errors(false),
        )
}

/// The line format: stamp, message, trace suffix.
struct Line {
    tz: Option<TimeZone>,
}

/// An event's message, its `at` field, and any other field as ` name=value`.
#[derive(Default)]
struct Fields {
    message: String,
    at: Option<f64>,
    rest: String,
}

impl Visit for Fields {
    fn record_f64(&mut self, field: &Field, value: f64) {
        if field.name() == "at" {
            self.at = Some(value);
        } else {
            self.record_debug(field, &value);
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if field.name() == "message" {
            let _ = write!(self.message, "{value:?}");
        } else {
            let _ = write!(self.rest, " {}={value:?}", field.name());
        }
    }
}

impl<S, N> FormatEvent<S, N> for Line
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        _ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let mut fields = Fields::default();
        event.record(&mut fields);
        let Fields { message, at, rest } = fields;
        if log_sink().is_some() {
            return writeln!(writer, "{message}{rest}");
        }
        let tz = self.tz.clone().unwrap_or_else(TimeZone::system);
        let stamp = at
            .and_then(timestamp)
            .unwrap_or_else(Timestamp::now)
            .to_zoned_datetime(tz);
        write!(
            writer,
            "{} {message}{rest}",
            stamp.strftime("%Y-%m-%dT%H:%M:%S%z")
        )?;
        if let Some(suffix) = trace_suffix() {
            write!(writer, " {suffix}")?;
        }
        writeln!(writer)
    }
}

/// This thread's [`LogSink`] when it has one, else `W`'s writer.
struct Out<W>(W);

enum Target<W> {
    Sink(LogSink),
    Other(W),
}

impl<'a, W: MakeWriter<'a>> MakeWriter<'a> for Out<W> {
    type Writer = Target<W::Writer>;

    fn make_writer(&'a self) -> Self::Writer {
        log_sink().map_or_else(|| Target::Other(self.0.make_writer()), Target::Sink)
    }
}

impl<W: io::Write> io::Write for Target<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Target::Sink(sink) => {
                sink.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push_str(&String::from_utf8_lossy(buf));
                Ok(buf.len())
            }
            Target::Other(w) => w.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Target::Sink(_) => Ok(()),
            Target::Other(w) => w.flush(),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::io;
    use std::sync::{Arc, Mutex};

    use jiff::tz::{Offset, TimeZone};
    use overlord_core::state::{LogSink, set_log_sink};
    use tracing::Dispatch;

    use super::build;

    /// 2027-01-15T08:00:00Z.
    const T: f64 = 1_800_000_000.0;

    /// The lines a subscriber wrote.
    #[derive(Clone, Default)]
    struct Capture(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Capture {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Capture {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }

    /// A subscriber stamping at the fixed `offset` (seconds), and what it writes.
    fn at_offset(offset: i32) -> (Dispatch, Capture) {
        let capture = Capture::default();
        let writer = capture.clone();
        let tz = TimeZone::fixed(Offset::from_seconds(offset).unwrap());
        (
            Dispatch::new(build(move || writer.clone(), Some(tz))),
            capture,
        )
    }

    #[test]
    fn one_line_per_level_stamped_at_the_event_time_and_no_debug_trace_or_foreign_line() {
        let (dispatch, capture) = at_offset(3600);
        tracing::dispatcher::with_default(&dispatch, || {
            tracing::trace!(at = T, "a trace line");
            tracing::debug!(at = T, "a debug line");
            tracing::info!(at = T, "an info line: {}", 1);
            tracing::warn!(at = T, "a warn line");
            tracing::error!(at = T, "an error line");
            tracing::info!(target: "h2", at = T, "a library's line");
        });
        assert_eq!(
            capture.text(),
            "2027-01-15T09:00:00+0100 an info line: 1\n\
             2027-01-15T09:00:00+0100 a warn line\n\
             2027-01-15T09:00:00+0100 an error line\n"
        );
        let (dispatch, capture) = at_offset(-12_600);
        tracing::dispatcher::with_default(&dispatch, || tracing::info!(at = T, "x y"));
        assert_eq!(capture.text(), "2027-01-15T04:30:00-0330 x y\n");
        let (dispatch, capture) = at_offset(0);
        tracing::dispatcher::with_default(&dispatch, || tracing::info!(at = T + 2.5, "m"));
        assert_eq!(capture.text(), "2027-01-15T08:00:02+0000 m\n");
    }

    #[test]
    fn a_threads_sink_takes_its_log_lines_unstamped_and_other_threads_keep_the_writer() {
        let (dispatch, capture) = at_offset(0);
        let sink = LogSink::default();
        tracing::dispatcher::with_default(&dispatch, || {
            set_log_sink(Some(Arc::clone(&sink)));
            tracing::info!("first");
            tracing::info!(at = T, "second");
            let other = dispatch.clone();
            std::thread::spawn(move || {
                tracing::dispatcher::with_default(&other, || {
                    tracing::info!(at = T, "another thread's line");
                });
            })
            .join()
            .unwrap();
            set_log_sink(None);
            tracing::info!(at = T, "after");
        });
        assert_eq!(*sink.lock().unwrap(), "first\nsecond\n");
        assert_eq!(
            capture.text(),
            "2027-01-15T08:00:00+0000 another thread's line\n2027-01-15T08:00:00+0000 after\n"
        );
    }
}
