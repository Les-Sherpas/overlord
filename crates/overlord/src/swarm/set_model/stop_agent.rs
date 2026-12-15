//! Stopping a session's agent process: the SIGTERM seam ([`StopFn`], [`sigterm`]) and the wait for its pane to empty
//! ([`stop_and_wait`]). A relaunch, a reassignment and `ticket` close all stop an agent this way.

use std::time::Duration;

use overlord_core::Error;

use crate::swarm::Swarm;

/// The seam replacing `kill(2)`: SIGTERM one pid.
pub type StopFn = dyn Fn(u32) -> Result<(), Error> + Send + Sync;

/// The production stop: `kill(2)` with SIGTERM.
pub fn sigterm(pid: u32) -> Result<(), Error> {
    let raw = i32::try_from(pid).map_err(|_| Error::internal(format!("pid {pid} out of range")))?;
    let pid = rustix::process::Pid::from_raw(raw)
        .ok_or_else(|| Error::internal(format!("pid {pid} is no process")))?;
    rustix::process::kill_process(pid, rustix::process::Signal::TERM)
        .map_err(|e| Error::refused(format!("kill {raw}: {e}")))
}

/// [`STOP_TIMEOUT`](crate::rpc::supervisor::STOP_TIMEOUT) in seconds: how long a relaunch waits for the old agent to
/// exit and the new one to come back.
pub fn stop_timeout() -> f64 {
    crate::rpc::supervisor::STOP_TIMEOUT.as_secs_f64()
}

/// SIGTERM `pid`, then wait until the host reports no session in `pane`: true once it is gone, false when it is still
/// there `timeout` seconds later. The caller words the refusal.
pub async fn stop_and_wait(
    s: &Swarm,
    pane: &str,
    pid: u32,
    timeout: f64,
    stop: &StopFn,
) -> Result<bool, Error> {
    stop(pid)?;
    let deadline = s.now() + timeout;
    while s
        .host
        .status(pane)
        .await?
        .is_some_and(|p| p.session.is_some())
    {
        if s.now() >= deadline {
            return Ok(false);
        }
        s.clock.sleep(Duration::from_secs(1)).await;
    }
    Ok(true)
}
