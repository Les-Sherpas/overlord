//! The crate's one way to take a std mutex.

use std::sync::{Mutex, MutexGuard, PoisonError};

/// Lock `mutex`, taking it back when poisoned: a holder that panicked must not stop every later user of the value.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
