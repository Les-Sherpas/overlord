//! A process tree's CPU, as the supervisor's stagnation check reads it (`supervisor::stagnation`): the total CPU time a
//! `run_process` request's runner and every descendant used so far, and the deepest descendant, which a hung run's
//! notice names for its first diagnostic (`sample <pid>`). omp knows nothing of these processes (overlord's runner
//! spawns them), so they are read here, through `sysinfo`.

use std::collections::{BTreeMap, HashMap};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

/// One tree's reading.
#[derive(Debug, Clone, PartialEq)]
pub struct TreeReading {
    /// Total CPU time of the root and every descendant, ms.
    pub cpu_ms: f64,
    /// The deepest descendant (the first at that depth by pid): what actually runs under the shells and launchers.
    pub leaf: Option<Leaf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leaf {
    pub pid: u32,
    pub name: String,
}

/// How the supervisor reads process trees. Replaced in tests.
pub trait ProcessTrees: Send + Sync + std::fmt::Debug {
    /// Each root's tree, read once together; a root that is gone is absent.
    fn read(&self, roots: &[u32]) -> BTreeMap<u32, TreeReading>;
}

/// Reads no tree: a host whose process table is not readable, and a test that has no process to read.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoTrees;

impl ProcessTrees for NoTrees {
    fn read(&self, _roots: &[u32]) -> BTreeMap<u32, TreeReading> {
        BTreeMap::new()
    }
}

/// One process as [`trees_of`] weighs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    pub parent: Option<u32>,
    pub cpu_ms: u64,
    pub name: String,
}

/// Each root's tree out of a process table: the summed CPU and the deepest descendant.
pub fn trees_of(procs: &[Proc], roots: &[u32]) -> BTreeMap<u32, TreeReading> {
    let mut children: HashMap<u32, Vec<&Proc>> = HashMap::new();
    let by_pid: HashMap<u32, &Proc> = procs.iter().map(|p| (p.pid, p)).collect();
    for p in procs {
        if let Some(parent) = p.parent {
            children.entry(parent).or_default().push(p);
        }
    }
    for list in children.values_mut() {
        list.sort_by_key(|p| p.pid);
    }
    let mut out = BTreeMap::new();
    for &root in roots {
        let Some(top) = by_pid.get(&root) else {
            continue;
        };
        let mut cpu: u64 = 0;
        let mut deepest: Option<(usize, &Proc)> = None;
        let mut stack: Vec<(&Proc, usize)> = vec![(top, 0)];
        while let Some((p, depth)) = stack.pop() {
            cpu = cpu.saturating_add(p.cpu_ms);
            if depth > 0 && deepest.is_none_or(|(d, q)| depth > d || (depth == d && p.pid < q.pid))
            {
                deepest = Some((depth, p));
            }
            for c in children.get(&p.pid).into_iter().flatten() {
                stack.push((c, depth + 1));
            }
        }
        #[allow(
            clippy::as_conversions,
            clippy::cast_precision_loss,
            reason = "CPU milliseconds, far below f64's exact range"
        )]
        let cpu_ms = cpu as f64;
        out.insert(
            root,
            TreeReading {
                cpu_ms,
                leaf: deepest.map(|(_, p)| Leaf {
                    pid: p.pid,
                    name: p.name.clone(),
                }),
            },
        );
    }
    out
}

/// The machine's processes, read through `sysinfo`.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemTrees;

impl ProcessTrees for SystemTrees {
    fn read(&self, roots: &[u32]) -> BTreeMap<u32, TreeReading> {
        if roots.is_empty() {
            return BTreeMap::new();
        }
        let Ok(mut system) = System::new() else {
            return BTreeMap::new();
        };
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_cpu().without_tasks(),
        );
        let procs: Vec<Proc> = system
            .processes()
            .iter()
            .map(|(pid, p)| Proc {
                pid: pid.as_u32(),
                parent: p.parent().map(Pid::as_u32),
                cpu_ms: p.accumulated_cpu_time(),
                name: p.name().to_string_lossy().into_owned(),
            })
            .collect();
        trees_of(&procs, roots)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::{Leaf, Proc, trees_of};

    fn p(pid: u32, parent: Option<u32>, cpu_ms: u64, name: &str) -> Proc {
        Proc {
            pid,
            parent,
            cpu_ms,
            name: name.to_owned(),
        }
    }

    #[test]
    fn a_tree_sums_its_descendants_cpu_and_names_the_deepest_one() {
        let procs = [
            p(1, None, 999, "launchd"),
            p(10, Some(1), 5, "overlord"),
            p(11, Some(10), 1, "sh"),
            p(12, Some(11), 40_000, "cargo"),
            p(13, Some(12), 7, "mcp_page-3f2a"),
            p(20, Some(1), 123, "other"),
        ];
        let trees = trees_of(&procs, &[10, 99]);
        assert_eq!(trees.len(), 1);
        let tree = &trees[&10];
        assert!((tree.cpu_ms - 40_013.0).abs() < 1e-9);
        assert_eq!(
            tree.leaf,
            Some(Leaf {
                pid: 13,
                name: "mcp_page-3f2a".to_owned()
            })
        );
        let alone = trees_of(&procs, &[20]);
        assert_eq!(alone[&20].leaf, None);
    }
}
