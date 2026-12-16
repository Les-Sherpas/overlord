//! What a queue measured, from its event log: the numbers the depth rule (designs/merge-queue-service.md §2.3) and
//! the phase 0 report rest on. All durations in seconds.
//!
//! - `queue_to_land`: an entry's `entry.queued` to its `entry.landed`, for entries that landed;
//! - `build`: a build's `entry.building` to its `entry.passed`, for green builds;
//! - `pass_to_land`: `entry.passed` to `entry.landed`;
//! - `builds_per_landing`: every build started (first builds and rebuilds) over the landings;
//! - `red_rate`: builds ejected red (`checks_failed`, `timeout`) over builds that finished.

use std::collections::HashMap;

use serde::Serialize;

use crate::store::{Event, kind};

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Percentiles {
    pub n: usize,
    pub p50: Option<i64>,
    pub p90: Option<i64>,
    pub max: Option<i64>,
}

impl Percentiles {
    fn of(mut v: Vec<i64>) -> Percentiles {
        v.sort_unstable();
        let at = |q: usize| {
            if v.is_empty() {
                None
            } else {
                // Nearest rank: the smallest value with at least q% of the sample at or below it.
                let rank = (q * v.len()).div_ceil(100).max(1);
                v.get(rank - 1).copied()
            }
        };
        Percentiles {
            n: v.len(),
            p50: at(50),
            p90: at(90),
            max: v.last().copied(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Metrics {
    pub queued: usize,
    pub landed: usize,
    pub ejected: HashMap<String, usize>,
    pub builds: usize,
    pub rebuilds: usize,
    pub builds_per_landing: Option<f64>,
    pub red_rate: Option<f64>,
    pub halts: usize,
    pub queue_to_land: Percentiles,
    pub build: Percentiles,
    pub pass_to_land: Percentiles,
}

/// The metrics of `events` (one queue's, oldest first).
pub fn of(events: &[Event]) -> Metrics {
    let mut m = Metrics::default();
    let mut queued_at: HashMap<i64, i64> = HashMap::new();
    let mut building_at: HashMap<i64, i64> = HashMap::new();
    let mut passed_at: HashMap<i64, i64> = HashMap::new();
    let (mut to_land, mut build, mut pass_to_land) = (Vec::new(), Vec::new(), Vec::new());
    let mut green_builds = 0usize;
    let mut red_builds = 0usize;
    for e in events {
        let id = e.entry;
        match e.kind.as_str() {
            kind::QUEUED => {
                m.queued += 1;
                if let Some(id) = id {
                    queued_at.insert(id, e.ts);
                }
            }
            kind::BUILDING => {
                m.builds += 1;
                if let Some(id) = id {
                    building_at.insert(id, e.ts);
                }
            }
            kind::REBUILD => m.rebuilds += 1,
            kind::PASSED => {
                green_builds += 1;
                if let Some(id) = id {
                    if let Some(t) = building_at.get(&id) {
                        build.push(e.ts - t);
                    }
                    passed_at.insert(id, e.ts);
                }
            }
            kind::LANDED => {
                m.landed += 1;
                if let Some(id) = id {
                    if let Some(t) = queued_at.get(&id) {
                        to_land.push(e.ts - t);
                    }
                    if let Some(t) = passed_at.get(&id) {
                        pass_to_land.push(e.ts - t);
                    }
                }
            }
            kind::EJECTED => {
                let reason = e
                    .detail
                    .split_whitespace()
                    .next()
                    .unwrap_or_default()
                    .to_owned();
                if matches!(reason.as_str(), "checks_failed" | "timeout") {
                    red_builds += 1;
                }
                *m.ejected.entry(reason).or_default() += 1;
            }
            kind::HALTED => m.halts += 1,
            _ => {}
        }
    }
    let ratio = |a: usize, b: usize| {
        (b > 0).then(|| {
            let (a, b) = (
                u32::try_from(a).unwrap_or(u32::MAX),
                u32::try_from(b).unwrap_or(u32::MAX),
            );
            (f64::from(a) / f64::from(b) * 100.0).round() / 100.0
        })
    };
    m.builds_per_landing = ratio(m.builds, m.landed);
    m.red_rate = ratio(red_builds, red_builds + green_builds);
    m.queue_to_land = Percentiles::of(to_land);
    m.build = Percentiles::of(build);
    m.pass_to_land = Percentiles::of(pass_to_land);
    m
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn ev(ts: i64, entry: i64, kind: &str, detail: &str) -> Event {
        Event {
            ts,
            repo: "o/r".into(),
            base: "main".into(),
            entry: Some(entry),
            kind: kind.into(),
            detail: detail.into(),
        }
    }

    #[test]
    fn a_red_build_and_its_rebuild_count_against_the_landings() {
        let events = [
            ev(0, 1, kind::QUEUED, ""),
            ev(0, 2, kind::QUEUED, ""),
            ev(10, 1, kind::BUILDING, ""),
            ev(10, 2, kind::BUILDING, ""),
            ev(100, 1, kind::EJECTED, "checks_failed lint"),
            ev(100, 2, kind::REBUILD, ""),
            ev(100, 2, kind::BUILDING, ""),
            ev(160, 2, kind::PASSED, ""),
            ev(170, 2, kind::LANDED, "sha"),
        ];
        let m = of(&events);
        assert_eq!((m.queued, m.landed, m.builds, m.rebuilds), (2, 1, 3, 1));
        assert_eq!(m.builds_per_landing, Some(3.0));
        assert_eq!(m.red_rate, Some(0.5));
        assert_eq!(m.ejected.get("checks_failed"), Some(&1));
        assert_eq!(
            m.build.p50,
            Some(60),
            "measured from the rebuild that passed"
        );
        assert_eq!(m.queue_to_land.p50, Some(170));
        assert_eq!(m.pass_to_land.max, Some(10));
    }

    #[test]
    fn percentiles_are_nearest_rank() {
        let p = Percentiles::of((1..=10).collect());
        assert_eq!((p.n, p.p50, p.p90, p.max), (10, Some(5), Some(9), Some(10)));
        assert_eq!(Percentiles::of(vec![]).p50, None);
        assert_eq!(Percentiles::of(vec![7]).p90, Some(7));
    }
}
