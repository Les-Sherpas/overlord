//! The one blocking read over SQLite. There is no BLPOP and no pub/sub, so a reader that waits for
//! a row runs its claim again every [`POLL_INTERVAL`] until it returns one or the time is up. Every claim it repeats
//! is one indexed statement.

use std::time::Duration;

use overlord_core::Clock;

/// `POLL_MS`.
pub const POLL_INTERVAL: Duration = Duration::from_millis(250);

/// `read()` until it returns `Some`, for at most `timeout` on `clock`'s monotonic time (it runs at least once, so
/// zero is one try), or until `stopped()` says to give up; `None` when nothing came. Sleeps `min(interval, left)`
/// through `clock.sleep` between tries.
pub async fn poll_until<T>(
    clock: &dyn Clock,
    mut read: impl FnMut() -> Option<T>,
    timeout: Duration,
    interval: Duration,
    mut stopped: impl FnMut() -> bool,
) -> Option<T> {
    let deadline = clock.monotonic().saturating_add(timeout);
    loop {
        if let Some(got) = read() {
            return Some(got);
        }
        let left = deadline.saturating_sub(clock.monotonic());
        if left.is_zero() || stopped() {
            return None;
        }
        clock.sleep(interval.min(left)).await;
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    //! New tests (`poll.ts` has no TS test of its own): `poll_until` on a `FakeClock`, no real wait.
}
