//! Where one thread's log lines go instead of stderr: the lines of a verb overlordd runs for a client, which are that
//! client's to print (its stderr), unstamped. The subscriber (`overlord::telemetry::subscriber`) reads the sink.

/// A thread's log lines, gathered for the client that asked for the work.
pub type LogSink = std::sync::Arc<std::sync::Mutex<String>>;

thread_local! {
    static LOG_SINK: std::cell::RefCell<Option<LogSink>> = const { std::cell::RefCell::new(None) };
}

/// Sends this thread's log lines to `sink` (`None`: back to stderr).
pub fn set_log_sink(sink: Option<LogSink>) {
    LOG_SINK.with(|current| *current.borrow_mut() = sink);
}

/// This thread's [`LogSink`], if it has one.
pub fn log_sink() -> Option<LogSink> {
    LOG_SINK.with(|current| current.borrow().clone())
}
