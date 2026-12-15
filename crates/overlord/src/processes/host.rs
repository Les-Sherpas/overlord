//! What the pass reads of this host and of overlord's records: the switch, which runners are
//! alive, which sessions a workspace knows, how many sessions run. overlordd's loop and the API's view share them.

use overlord_core::{Env, Error};
use overlord_db::Db;
use rustix::io::Errno;
use rustix::process::{Pid, Signal, getpgid, kill_process_group, test_kill_process};

use crate::config::daemon::daemon_setting;
use crate::rpc::backend::Backend;
use crate::store::sessions::read_session;

/// `processes.enabled`: off unless set on.
pub fn processes_enabled(env: &Env) -> bool {
    daemon_setting(env, "OVERLORD_PROCESSES")
        .ok()
        .flatten()
        .as_deref()
        == Some("on")
}

/// A `u32` pid (as std and tokio give it) as rustix's [`Pid`]; `None` for 0 or a pid past `i32`.
pub fn pid_of(pid: u32) -> Option<Pid> {
    i32::try_from(pid).ok().and_then(Pid::from_raw)
}

/// Whether `pid` leads a process group of its own that is neither init's nor this process's: the only pid whose
/// group a service's reap may signal. Anything else (pid 1, a pid that shares a group, a dead one) is not a service.
pub fn leads_group(pid: u32) -> bool {
    let Some(pid) = pid_of(pid) else {
        return false;
    };
    !pid.is_init() && getpgid(Some(pid)) == Ok(pid) && getpgid(None) != Ok(pid)
}

/// SIGKILL the process group `pid` leads (a service's own group). A dead group is nothing to kill; a pid that leads no
/// group of its own is no service's, and kills nothing.
pub fn kill_group(pid: u32) {
    let Some(group) = pid_of(pid) else {
        return;
    };
    if leads_group(pid) {
        let _ = kill_process_group(group, Signal::KILL);
    }
}

/// Whether `pid` runs: a signal 0 that reaches it, or one it refuses (another user's process, alive all the same).
pub fn alive(pid: u32) -> bool {
    let Some(pid) = pid_of(pid) else {
        return false;
    };
    match test_kill_process(pid) {
        Ok(()) => true,
        Err(e) => e == Errno::PERM,
    }
}

/// Whether `workspace` knows `agent`: its main session, one of its sessions not retired, a special session. No
/// such workspace: nothing it ran will be admitted. A read that fails is an error, never an unknown session.
pub fn known_session(db: &Db, workspace: &str, session: &str) -> Result<bool, Error> {
    Ok(read_session(db, workspace, session)?.is_some_and(|s| s.main || s.retired_ts.is_none()))
}

/// The sessions that cost the pool their baseline: those whose agent runs and is in a turn. An idle session (most of a
/// workspace's, between tickets or scaled in) takes no CPU worth reserving; one whose state the session host cannot read
/// (`settled` null) counts as working. The session host's homes list stopped children too.
pub async fn working_sessions(rpc: &dyn Backend) -> Result<usize, overlord_core::Error> {
    let homes = rpc.homes().await?;
    let mut working = 0;
    for session in homes.keys() {
        let reply = rpc.status(session).await?;
        if reply
            .status
            .is_some_and(|s| s.running && s.settled != Some(true))
        {
            working += 1;
        }
    }
    Ok(working)
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use super::{alive, kill_group, working_sessions};
    use crate::processes::pool::{Pool, Res};
    use crate::rpc::fake::FakeHost;

    #[tokio::test]
    async fn only_sessions_in_a_turn_cost_the_pool() {
        let host = FakeHost::new();
        {
            let mut rpc = host.rpc();
            rpc.child("busy").settled = Some(false);
            rpc.child("idle").settled = Some(true);
            rpc.child("stopped").running = false;
            rpc.child("unknown").settled = None;
        }
        assert_eq!(working_sessions(&host).await.unwrap(), 2);
        assert_eq!(working_sessions(&FakeHost::new()).await.unwrap(), 0);
        assert!(working_sessions(&FakeHost::down()).await.is_err());
    }

    #[test]
    fn on_a_14_core_48_gib_mac_idle_sessions_no_longer_hold_the_pool_to_one_heavy() {
        let mac = Res {
            cpu: 14_000,
            ram: 49_152,
        };
        let heavy = Res {
            cpu: 4000,
            ram: 8192,
        };
        let fit = |mut pool: Pool| {
            let mut n = 0;
            while pool.fits(heavy) {
                pool.hold(heavy, 0.0);
                n += 1;
            }
            n
        };
        assert_eq!(fit(Pool::new(mac, 27, None)), 1);
        assert_eq!(fit(Pool::new(mac, 7, None)), 2);
    }

    #[test]
    fn a_process_is_alive_unless_it_is_gone_or_no_pid() {
        assert!(alive(std::process::id()));
        assert!(!alive(u32::MAX), "not a pid");
        assert!(!alive(0), "pid 0 is no process");
        assert!(!alive(2_000_000_000), "no such process");
        kill_group(u32::MAX);
        kill_group(2_000_000_000);
    }
}
