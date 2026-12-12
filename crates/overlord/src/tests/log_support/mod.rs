//! The log lines overlord writes (`tracing::info!`), kept in memory for the test's thread: the operator reads them, so
//! a test asserts them. A `tokio::test` polls everything on its thread, so one guard covers the whole test.

use std::sync::{Arc, Mutex, PoisonError};

use crate::telemetry::subscriber::subscriber;

#[derive(Clone, Default)]
pub struct Logs(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Logs {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Logs {
    /// Every line written so far, each as `<stamp> <message>`.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap_or_else(PoisonError::into_inner)).into_owned()
    }
}

/// Capture overlord's log lines on this thread until the guard drops.
///
/// tracing caches, per call site, whether any subscriber wants it. A call site first hit by a thread with no
/// subscriber (another test of the same process) is cached as unwanted, and this thread's subscriber would never see
/// it: the cache is rebuilt once this subscriber is in place.
pub fn capture() -> (tracing::subscriber::DefaultGuard, Logs) {
    let logs = Logs::default();
    let writer = logs.clone();
    let guard = tracing::subscriber::set_default(subscriber(move || writer.clone()));
    tracing::callsite::rebuild_interest_cache();
    (guard, logs)
}
