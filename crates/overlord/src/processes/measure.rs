//! What this Mac actually uses: CPU busy across every core, smoothed, and memory in use as Activity Monitor counts
//! it. overlordd's pass reads it once a pass and writes it into the heartbeat, which the panel reads: the queue's
//! admission and the panel's forecast share one sample.
//!
//! - CPU: Mach's `host_processor_info` tick deltas between two reads (`sysinfo`'s global usage, % of all cores),
//!   smoothed by an exponential moving average of time constant [`CPU_TAU_MS`], so a spike does not flap admissions.
//! - Memory: `sysinfo`'s used memory, on macOS `internal − purgeable + wired + compressor` pages: Activity Monitor's
//!   "Memory Used" (App Memory + Wired + Compressed). File cache and purgeable memory stay out: macOS hands them to a
//!   build without swapping. Not smoothed: memory is a level, not a rate.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};

use super::pool::Res;

/// The CPU average's time constant: a step of `c` shows as `c·(1 − e^(−t/τ))` after `t`.
pub const CPU_TAU_MS: f64 = 20_000.0;

const MIB: u64 = 1_048_576;

/// The load the pass counted, as the heartbeat carries it to the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "lowercase")]
pub enum HostLoad {
    /// What the host uses: millicores busy (smoothed) and MiB in use.
    Measured { cpu: u64, ram: u64 },
    /// Not measured by design: the capacity is set (`OVERLORD_PROCESSES_CAPACITY`), or the host is not a Mac.
    Declared,
    /// No sample (the read failed, the sampler is warming up, or no fresh pass wrote one): the pool counts declared
    /// loads only. Also what a source this binary does not know reads as.
    #[default]
    #[serde(other)]
    Unsampled,
}

impl HostLoad {
    pub fn measured(self) -> Option<Res> {
        match self {
            HostLoad::Measured { cpu, ram } => Some(Res { cpu, ram }),
            HostLoad::Unsampled | HostLoad::Declared => None,
        }
    }

    pub fn source(self) -> LoadSource {
        match self {
            HostLoad::Unsampled => LoadSource::Unsampled,
            HostLoad::Declared => LoadSource::Declared,
            HostLoad::Measured { .. } => LoadSource::Measured,
        }
    }
}

/// Where the pool's numbers come from, as the panel says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum LoadSource {
    /// The host's measured load beside the declared ones.
    Measured,
    /// Declared loads only, by design (a set capacity, not a Mac).
    Declared,
    /// Declared loads only, because the host could not be read.
    Unsampled,
}

/// One read of the host: millicores busy since the last read, MiB in use now; `None` when there is none to take in
/// (unreadable, or too soon after the last read for a CPU delta worth averaging).
pub trait Sampler: Send {
    fn sample(&mut self) -> Option<Res>;
}

/// The shortest span a CPU reading covers: under it the tick delta (100 Hz) is too coarse, and an empty one reads 0.
const MIN_CPU_SPAN: Duration = Duration::from_millis(500);

/// The host's own reading. A Mach call that fails inside `sysinfo` reads as 0 % CPU rather than as an error; the
/// declared floor of the pool bounds what that costs.
pub struct HostSampler {
    system: System,
    /// When the CPU ticks were last read.
    read_at: Instant,
}

impl std::fmt::Debug for HostSampler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostSampler")
            .field("read_at", &self.read_at)
            .finish_non_exhaustive()
    }
}

impl HostSampler {
    /// Primes the CPU ticks, so the first sample spans the time to the first pass; `None` when the host is unreadable.
    pub fn new() -> Option<HostSampler> {
        let kind = RefreshKind::nothing()
            .with_cpu(CpuRefreshKind::nothing().with_usage())
            .with_memory(MemoryRefreshKind::nothing().with_ram());
        System::new_with_specifics(kind)
            .ok()
            .map(|system| HostSampler {
                system,
                read_at: Instant::now(),
            })
    }
}

impl Sampler for HostSampler {
    fn sample(&mut self) -> Option<Res> {
        if self.read_at.elapsed() < MIN_CPU_SPAN {
            return None;
        }
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        self.read_at = Instant::now();
        let cores = u32::try_from(self.system.cpus().len()).ok()?;
        let total = self.system.total_memory();
        if cores == 0 || total == 0 {
            return None;
        }
        let busy = f64::from(self.system.global_cpu_usage().clamp(0.0, 100.0)) / 100.0;
        Some(Res {
            cpu: millis(busy * f64::from(cores) * 1000.0),
            ram: self.system.used_memory() / MIB,
        })
    }
}

/// A sampler and its CPU average.
pub struct LoadMeter {
    sampler: Box<dyn Sampler>,
    /// Millicores, and the epoch ms of the sample it last took in; `None` before the first sample.
    cpu: Option<(f64, f64)>,
}

impl std::fmt::Debug for LoadMeter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadMeter")
            .field("cpu", &self.cpu)
            .finish_non_exhaustive()
    }
}

impl LoadMeter {
    pub fn new(sampler: Box<dyn Sampler>) -> LoadMeter {
        LoadMeter { sampler, cpu: None }
    }

    /// Sample at `now_ms`: the CPU average taken in (seeded by the first sample, so a restart does not read an idle
    /// host), memory as read. A failed read is [`HostLoad::Unsampled`] and leaves the average as it was.
    pub fn read(&mut self, now_ms: f64) -> HostLoad {
        let Some(now) = self.sampler.sample() else {
            return HostLoad::Unsampled;
        };
        let instant = u64_f64(now.cpu);
        let cpu = match self.cpu {
            Some((avg, at)) if now_ms > at => {
                let weight = 1.0 - (-(now_ms - at) / CPU_TAU_MS).exp();
                avg + (instant - avg) * weight
            }
            Some((avg, _)) => avg,
            None => instant,
        };
        self.cpu = Some((cpu, now_ms));
        HostLoad::Measured {
            cpu: millis(cpu),
            ram: now.ram,
        }
    }
}

/// `n` rounded to a whole count, 0 when negative or not a number.
pub fn millis(n: f64) -> u64 {
    #[allow(
        clippy::as_conversions,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "rounded, clamped at 0 and far below u64::MAX: millicores and MiB of one host"
    )]
    let whole = if n.is_finite() && n > 0.0 {
        n.round() as u64
    } else {
        0
    };
    whole
}

/// `n` as a float: exact for any host's millicores and MiB.
pub fn u64_f64(n: u64) -> f64 {
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "millicores and MiB of one host: far below 2^52"
    )]
    let f = n as f64;
    f
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use std::collections::VecDeque;

    use super::*;

    struct Fake(VecDeque<Option<Res>>);

    impl Sampler for Fake {
        fn sample(&mut self) -> Option<Res> {
            self.0.pop_front().flatten()
        }
    }

    fn meter(samples: &[Option<(u64, u64)>]) -> LoadMeter {
        LoadMeter::new(Box::new(Fake(
            samples
                .iter()
                .map(|s| s.map(|(cpu, ram)| Res { cpu, ram }))
                .collect(),
        )))
    }

    #[test]
    fn the_first_sample_seeds_the_average() {
        let mut m = meter(&[Some((6000, 30_000))]);
        assert_eq!(
            m.read(1000.0),
            HostLoad::Measured {
                cpu: 6000,
                ram: 30_000
            }
        );
    }

    #[test]
    fn a_one_second_spike_barely_moves_the_cpu_and_memory_is_as_read() {
        let mut m = meter(&[
            Some((2000, 20_000)),
            Some((14_000, 21_000)),
            Some((2000, 20_000)),
        ]);
        m.read(0.0);
        // 12 cores more for one second: 12000·(1 − e^(−1/20)) ≈ 585.
        assert_eq!(
            m.read(1000.0),
            HostLoad::Measured {
                cpu: 2585,
                ram: 21_000
            }
        );
        let back = m.read(2000.0).measured().unwrap();
        assert!(back.cpu < 2585 && back.cpu > 2000, "{back:?}");
        assert_eq!(back.ram, 20_000);
    }

    #[test]
    fn a_sustained_load_shows_within_a_few_time_constants() {
        let mut samples = vec![Some((0, 1000))];
        samples.extend(std::iter::repeat_n(Some((8000, 1000)), 60));
        let mut m = meter(&samples);
        m.read(0.0);
        let mut last = HostLoad::Unsampled;
        for s in 1..=60 {
            last = m.read(f64::from(s) * 1000.0);
        }
        // 60 s = 3τ: 95 % of the step.
        let cpu = last.measured().unwrap().cpu;
        assert!((7550..=7650).contains(&cpu), "{cpu}");
    }

    #[test]
    fn a_failed_read_is_unsampled_and_keeps_the_average() {
        let mut m = meter(&[Some((4000, 9000)), None, Some((4000, 9000))]);
        m.read(0.0);
        assert_eq!(m.read(1000.0), HostLoad::Unsampled);
        assert_eq!(m.read(2000.0).measured().unwrap().cpu, 4000);
    }

    #[test]
    fn the_heartbeat_form_names_its_source() {
        let m = HostLoad::Measured { cpu: 1, ram: 2 };
        assert_eq!(
            serde_json::to_value(m).unwrap(),
            serde_json::json!({ "source": "measured", "cpu": 1, "ram": 2 })
        );
        assert_eq!(
            serde_json::to_value(HostLoad::Declared).unwrap(),
            serde_json::json!({ "source": "declared" })
        );
        // A source a later overlordd writes reads as unsampled here, not as an unreadable heartbeat.
        let later: HostLoad =
            serde_json::from_value(serde_json::json!({ "source": "estimated", "cpu": 1 })).unwrap();
        assert_eq!(later, HostLoad::Unsampled);
    }
}
