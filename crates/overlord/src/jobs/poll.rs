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

    use super::{POLL_INTERVAL, poll_until};
    use overlord_core::{Clock, FakeClock};
    use std::cell::Cell;
    use std::time::{Duration, Instant};

    /// Runs `poll` to its end on a current-thread runtime while a driver advances `clock` by `step` whenever the poll
    /// sleeps.
    fn drive<T>(clock: &FakeClock, step: Duration, poll: impl Future<Output = T>) -> T {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime.block_on(async {
            let driver = async {
                loop {
                    tokio::task::yield_now().await;
                    if clock.sleepers() > 0 {
                        clock.advance(step);
                    }
                }
            };
            tokio::select! {
                got = poll => got,
                () = driver => unreachable!(),
            }
        })
    }

    #[test]
    fn returns_the_third_read_after_two_intervals_with_no_real_wait() {
        let started = Instant::now();
        let clock = FakeClock::new(0.0);
        let reads = Cell::new(0);
        let read = || {
            reads.set(reads.get() + 1);
            (reads.get() == 3).then_some(reads.get())
        };
        let poll = poll_until(&clock, read, Duration::from_secs(10), POLL_INTERVAL, || {
            false
        });
        assert_eq!(drive(&clock, POLL_INTERVAL, poll), Some(3));
        assert_eq!(clock.monotonic(), POLL_INTERVAL * 2);
        assert!(started.elapsed() < Duration::from_millis(50));
    }

    #[test]
    fn returns_none_at_the_deadline() {
        let clock = FakeClock::new(0.0);
        let reads = Cell::new(0);
        let read = || {
            reads.set(reads.get() + 1);
            None::<()>
        };
        let poll = poll_until(&clock, read, Duration::from_secs(1), POLL_INTERVAL, || {
            false
        });
        assert_eq!(drive(&clock, POLL_INTERVAL, poll), None);
        assert_eq!(clock.monotonic(), Duration::from_secs(1));
        assert_eq!(reads.get(), 5);
    }

    #[test]
    fn sleeps_only_what_is_left_of_the_timeout() {
        let clock = FakeClock::new(0.0);
        let poll = poll_until(
            &clock,
            || None::<()>,
            Duration::from_millis(300),
            POLL_INTERVAL,
            || false,
        );
        // A driver stepping 1 ms at a time: the second sleep must end at 300 ms, not 500.
        assert_eq!(drive(&clock, Duration::from_millis(1), poll), None);
        assert_eq!(clock.monotonic(), Duration::from_millis(300));
    }

    #[test]
    fn runs_once_for_timeout_zero_and_stops_when_told() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let clock = FakeClock::new(0.0);
        let reads = Cell::new(0);
        let read = || {
            reads.set(reads.get() + 1);
            None::<()>
        };
        let got = runtime.block_on(poll_until(
            &clock,
            read,
            Duration::ZERO,
            POLL_INTERVAL,
            || false,
        ));
        assert_eq!((got, reads.get()), (None, 1));
        let got = runtime.block_on(poll_until(
            &clock,
            read,
            Duration::from_secs(10),
            POLL_INTERVAL,
            || true,
        ));
        assert_eq!((got, reads.get()), (None, 2));
    }
}
