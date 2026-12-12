//! Token buckets in memory, per key (a subject, a client address), the map capped so keys
//! from the outside evict the least recently used instead of growing without bound.

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, PoisonError};

#[derive(Debug, Clone, Copy)]
struct Bucket {
    tokens: f64,
    at: f64,
}

#[derive(Debug, Default)]
struct Buckets {
    map: HashMap<String, Bucket>,
    /// Keys, least recently used first.
    order: VecDeque<String>,
}

/// `capacity` tokens, one back every `1 / per_second` seconds, never more than `capacity`, at most `max_keys` keys.
#[derive(Debug)]
pub struct Limiter {
    capacity: f64,
    per_second: f64,
    max_keys: usize,
    buckets: Mutex<Buckets>,
}

impl Limiter {
    pub fn new(capacity: f64, per_second: f64) -> Limiter {
        Limiter::with_max_keys(capacity, per_second, 10_000)
    }

    pub fn with_max_keys(capacity: f64, per_second: f64, max_keys: usize) -> Limiter {
        Limiter {
            capacity,
            per_second,
            max_keys,
            buckets: Mutex::new(Buckets::default()),
        }
    }

    /// Spend one token for `key`; false when the bucket is empty, and the refusal costs nothing.
    pub fn take(&self, key: &str, now: f64) -> bool {
        let mut b = self.buckets.lock().unwrap_or_else(PoisonError::into_inner);
        let bucket = b.map.remove(key).unwrap_or(Bucket {
            tokens: self.capacity,
            at: now,
        });
        b.order.retain(|k| k != key);
        let refilled = self
            .capacity
            .min(bucket.tokens + (now - bucket.at) * self.per_second);
        let tokens = if refilled < 1.0 {
            refilled
        } else {
            refilled - 1.0
        };
        b.map.insert(key.to_owned(), Bucket { tokens, at: now });
        b.order.push_back(key.to_owned());
        if b.map.len() > self.max_keys
            && let Some(oldest) = b.order.pop_front()
        {
            b.map.remove(&oldest);
        }
        refilled >= 1.0
    }

    /// How many keys stand now.
    pub fn size(&self) -> usize {
        self.buckets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .map
            .len()
    }
}

#[cfg(test)]
mod tests {
    use super::Limiter;

    #[test]
    fn a_bucket_empties_refills_and_evicts_the_oldest_key() {
        let l = Limiter::with_max_keys(2.0, 1.0, 2);
        assert!(l.take("a", 0.0));
        assert!(l.take("a", 0.0));
        assert!(!l.take("a", 0.0));
        assert!(l.take("a", 1.0));
        assert!(l.take("b", 1.0));
        assert!(l.take("c", 1.0));
        assert_eq!(l.size(), 2);
    }
}
