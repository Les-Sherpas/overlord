//! How much build work the host takes at once.

use overlord_core::Env;
use sysinfo::{MemoryRefreshKind, RefreshKind, System};

use super::load::Load;
use super::measure::{CPU_TAU_MS, millis, u64_f64};
use crate::config::daemon::daemon_setting;

/// CPU in millicores, RAM in MiB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Res {
    pub cpu: u64,
    pub ram: u64,
}

/// What one live session process keeps resident, building or not.
pub const SESSION: Res = Res { cpu: 250, ram: 768 };
pub const RESERVE_CPU_MIN: u64 = 1000;
pub const RESERVE_CPU_PCT: u64 = 15;
pub const RESERVE_RAM_MIN: u64 = 4096;
pub const RESERVE_RAM_PCT: u64 = 20;

const MIB: u64 = 1_048_576;

/// What a process of this load costs while it runs.
pub const fn cost(load: Load) -> Res {
    match load {
        Load::Heavy => Res {
            cpu: 4000,
            ram: 8192,
        },
        Load::Light => Res {
            cpu: 1000,
            ram: 1024,
        },
        Load::Medium => Res {
            cpu: 2000,
            ram: 3072,
        },
        Load::None => Res { cpu: 0, ram: 512 },
    }
}

/// What stays with the OS out of `total`.
pub fn reserve(total: Res) -> Res {
    Res {
        cpu: RESERVE_CPU_MIN.max((total.cpu * RESERVE_CPU_PCT) / 100),
        ram: RESERVE_RAM_MIN.max((total.ram * RESERVE_RAM_PCT) / 100),
    }
}

/// One pass's view of the pool: what holds it now, and the room left. Per axis, with T the host's total, R macOS's
/// reserve, A the working sessions' baseline, Q the declared price of the queue's running processes, M what the host
/// measures in use and P the part of Q not yet visible in M:
///
/// ```text
/// committed = max(A + Q, M + P)      (A + Q when nothing is measured)
/// left      = max(0, T − R − committed)
/// P         = Σ price · e^(−age / τ)  over the queue's running processes
/// ```
///
/// A running build is in Q and in M: `max` counts it once. Right after its admit it is in Q but not yet in M (the
/// smoothed CPU shows a step of `c` as `c·(1 − e^(−t/τ))`), so P adds back the part M misses, fading with the same τ
/// ([`CPU_TAU_MS`]). On memory the same fade is a heuristic: a build that reaches its peak late (a link) shows less
/// than its price for a while; the declared side stays a floor, so the pool never admits more than declared loads
/// alone would. Whatever else the Mac holds (macOS beyond its reserve, other apps, Docker, work outside the queue, an
/// session above its baseline) is `M + P − A − Q` when positive.
#[derive(Debug, Clone)]
pub struct Pool {
    pub capacity: Res,
    pub reserved: Res,
    pub sessions: Res,
    /// Q: what the queue's running processes are priced at.
    pub builds: Res,
    /// P: the share of `builds` the measure does not show yet.
    pub ramp: Res,
    /// M: what the host uses, `None` when unmeasured.
    pub measured: Option<Res>,
    pub held: usize,
}

impl Pool {
    pub fn new(capacity: Res, sessions: u64, measured: Option<Res>) -> Pool {
        Pool {
            capacity,
            reserved: reserve(capacity),
            sessions: Res {
                cpu: SESSION.cpu.saturating_mul(sessions),
                ram: SESSION.ram.saturating_mul(sessions),
            },
            builds: Res { cpu: 0, ram: 0 },
            ramp: Res { cpu: 0, ram: 0 },
            measured,
            held: 0,
        }
    }

    /// `max(A + Q, M + P)` per axis: what the Mac holds beside the reserve, counted once.
    pub fn committed(&self) -> Res {
        let one = |pick: fn(&Res) -> u64| {
            let declared = pick(&self.sessions).saturating_add(pick(&self.builds));
            self.measured.as_ref().map_or(declared, |m| {
                declared.max(pick(m).saturating_add(pick(&self.ramp)))
            })
        };
        Res {
            cpu: one(|r| r.cpu),
            ram: one(|r| r.ram),
        }
    }

    /// The room left for builds: `T − R − committed`, never below 0.
    pub fn left(&self) -> Res {
        let committed = self.committed();
        Res {
            cpu: self
                .capacity
                .cpu
                .saturating_sub(self.reserved.cpu)
                .saturating_sub(committed.cpu),
            ram: self
                .capacity
                .ram
                .saturating_sub(self.reserved.ram)
                .saturating_sub(committed.ram),
        }
    }

    /// Whether a process of `cost` may start: always when nothing of the queue runs, so neither a small host nor one
    /// kept busy by work outside the queue starves it; else when it fits what is left.
    pub fn fits(&self, c: Res) -> bool {
        let left = self.left();
        self.held == 0 || (c.cpu <= left.cpu && c.ram <= left.ram)
    }

    /// Charge a process of `cost` admitted `age_ms` ago.
    pub fn hold(&mut self, c: Res, age_ms: f64) {
        let unseen = (-age_ms.max(0.0) / CPU_TAU_MS).exp();
        self.builds.cpu = self.builds.cpu.saturating_add(c.cpu);
        self.builds.ram = self.builds.ram.saturating_add(c.ram);
        self.ramp.cpu = self
            .ramp
            .cpu
            .saturating_add(millis(u64_f64(c.cpu) * unseen));
        self.ramp.ram = self
            .ramp
            .ram
            .saturating_add(millis(u64_f64(c.ram) * unseen));
        self.held += 1;
    }
}

/// `<millicores>,<MiB>`: `OVERLORD_PROCESSES_CAPACITY`, which replaces the host's reading.
pub fn parse_capacity(text: &str) -> Option<Res> {
    let (cpu, ram) = text.split_once(',')?;
    let cpu = cpu.trim();
    let ram = ram.trim();
    if cpu.is_empty()
        || ram.is_empty()
        || !cpu.bytes().all(|b| b.is_ascii_digit())
        || !ram.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    Some(Res {
        cpu: cpu.parse().ok()?,
        ram: ram.parse().ok()?,
    })
}

/// The host's RAM in MiB, through `sysinfo`: its cgroup's memory limit where one caps it (Linux), else the machine's.
fn host_ram() -> Option<u64> {
    let system = System::new_with_specifics(
        RefreshKind::nothing().with_memory(MemoryRefreshKind::nothing().with_ram()),
    )
    .ok()?;
    let total = system
        .cgroup_limits()
        .map_or(system.total_memory(), |limits| limits.total_memory);
    (total > 0).then_some(total / MIB)
}

/// `OVERLORD_PROCESSES_CAPACITY` when set and well formed: a capacity that is not this host's, so not measured.
pub fn capacity_override(env: &Env) -> Option<Res> {
    let Ok(Some(override_val)) = daemon_setting(env, "OVERLORD_PROCESSES_CAPACITY") else {
        return None;
    };
    let parsed = parse_capacity(&override_val);
    if parsed.is_none() {
        tracing::info!(
            "processes: OVERLORD_PROCESSES_CAPACITY {} is not <millicores>,<MiB>: ignored",
            overlord_core::json::repr(&override_val)
        );
    }
    parsed
}

/// This host's cores and RAM (a cgroup's limit on Linux), or the override; `None`, logged, when unreadable.
pub fn host_capacity(env: &Env) -> Option<Res> {
    host_capacity_with(capacity_override(env))
}

/// [`host_capacity`] with the override already read.
pub fn host_capacity_with(override_val: Option<Res>) -> Option<Res> {
    if override_val.is_some() {
        return override_val;
    }
    let Some(ram) = host_ram() else {
        tracing::info!("processes: host RAM unknown: the queue is off");
        return None;
    };
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let cpu = u64::try_from(cores).unwrap_or(1).saturating_mul(1000);
    Some(Res { cpu, ram })
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use super::*;

    #[test]
    fn parse_capacity_and_the_reserve_budget_match_ts() {
        assert_eq!(
            parse_capacity("16000, 32768"),
            Some(Res {
                cpu: 16000,
                ram: 32768
            })
        );
        let cap = Res {
            cpu: 16_000,
            ram: 65_536,
        };
        let mut p = Pool::new(cap, 0, None);
        assert!(p.fits(cost(Load::Heavy)));
        p.hold(cost(Load::Heavy), 0.0);
        assert!(p.fits(cost(Load::Heavy)));
    }

    const MAC: Res = Res {
        cpu: 14_000,
        ram: 49_152,
    };

    #[test]
    fn unmeasured_the_pool_counts_declared_loads_only() {
        // R = (2100, 9830), A = 2 sessions (500, 1536), Q = one heavy (4000, 8192).
        let mut p = Pool::new(MAC, 2, None);
        p.hold(cost(Load::Heavy), 60_000.0);
        assert_eq!(
            p.committed(),
            Res {
                cpu: 4500,
                ram: 9728
            }
        );
        assert_eq!(
            p.left(),
            Res {
                cpu: 7400,
                ram: 29_594
            }
        );
    }

    #[test]
    fn a_running_build_is_counted_once() {
        // The heavy build ran long enough to show fully in M, beside 1 core and 2 GiB of everything else.
        let mut p = Pool::new(
            MAC,
            0,
            Some(Res {
                cpu: 5000,
                ram: 10_240,
            }),
        );
        p.hold(cost(Load::Heavy), 600_000.0);
        assert_eq!(
            p.committed(),
            Res {
                cpu: 5000,
                ram: 10_240
            }
        );
        assert_eq!(
            p.left(),
            Res {
                cpu: 6900,
                ram: 29_082
            }
        );
    }

    #[test]
    fn a_build_admitted_now_counts_in_full_until_the_measure_shows_it() {
        let idle = Res {
            cpu: 1000,
            ram: 8192,
        };
        let mut now = Pool::new(MAC, 0, Some(idle));
        now.hold(cost(Load::Heavy), 0.0);
        assert_eq!(
            now.committed(),
            Res {
                cpu: 5000,
                ram: 16_384
            }
        );
        // 20 s later (one τ) the measure shows 63 % of it and the ramp keeps the other 37 %.
        let shown = Res {
            cpu: 1000 + 2528,
            ram: 8192 + 5178,
        };
        let mut later = Pool::new(MAC, 0, Some(shown));
        later.hold(cost(Load::Heavy), 20_000.0);
        let c = later.committed();
        assert!((4990..=5010).contains(&c.cpu), "{c:?}");
        assert!((16_370..=16_400).contains(&c.ram), "{c:?}");
    }

    #[test]
    fn a_busy_mac_leaves_less_room_than_declared_loads_say() {
        // Docker and a browser hold 9 cores and 30 GiB: declared alone would leave room for two heavies.
        let busy = Res {
            cpu: 9000,
            ram: 30_720,
        };
        let mut p = Pool::new(MAC, 1, Some(busy));
        assert_eq!(
            p.left(),
            Res {
                cpu: 2900,
                ram: 8602
            }
        );
        p.hold(cost(Load::Light), 0.0);
        assert!(!p.fits(cost(Load::Heavy)));
        assert!(p.fits(cost(Load::Light)));
    }

    #[test]
    fn a_mac_busy_outside_the_queue_still_runs_one_of_its_processes() {
        let full = Res {
            cpu: 14_000,
            ram: 49_000,
        };
        let mut p = Pool::new(MAC, 0, Some(full));
        assert_eq!(p.left(), Res { cpu: 0, ram: 0 });
        assert!(p.fits(cost(Load::Heavy)));
        p.hold(cost(Load::Heavy), 0.0);
        assert!(!p.fits(cost(Load::None)));
    }
}
