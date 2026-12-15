//! How a launch becomes a running child: [`Processes`] spawns it, signals it and reads other processes' argv. The
//! supervisor runs [`OsProcesses`] (`omp` as an operating-system process); a test plugs an in-process agent speaking the
//! same line-JSON protocol over the same pipes.

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::io;
use std::pin::Pin;
use std::process::{ExitStatus, Stdio};

use overlord_core::Env;
use rustix::process::{Pid, Signal, kill_process};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::process::Command;

use super::store::{ProcessReader, SystemProcesses};
use crate::omp::OmpLaunch;

/// What a child is started with: its command line, its whole environment and its working directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch<'a> {
    /// The program and its arguments.
    pub argv: &'a [String],
    /// Every variable the child sees, and no other.
    pub env: BTreeMap<String, String>,
    /// The directory the child runs in.
    pub cwd: &'a str,
    /// The Unix user it runs as, through the spawner (session isolation); `None`: overlordd's own.
    pub run_as: Option<String>,
}

impl<'a> Launch<'a> {
    /// The supervisor's environment, the spec's and omp's launch variables added over it, omp's unset ones removed.
    pub fn compose(
        argv: &'a [String],
        base: &Env,
        spec_env: &BTreeMap<String, String>,
        omp: &OmpLaunch,
        cwd: &'a str,
    ) -> Launch<'a> {
        let mut env: BTreeMap<String, String> = base
            .vars()
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect();
        env.extend(spec_env.iter().map(|(k, v)| (k.clone(), v.clone())));
        env.extend(omp.env.iter().map(|(k, v)| (k.clone(), v.clone())));
        for name in &omp.unset {
            env.remove(name);
        }
        Launch {
            argv,
            env,
            cwd,
            run_as: None,
        }
    }
}

/// How a child ended, once its pid is free again.
pub type Exit = Pin<Box<dyn Future<Output = io::Result<ExitStatus>> + Send>>;

/// A spawned child: its pid, its three pipes, and its exit.
pub struct Spawned {
    /// The child's pid, the name [`Processes::signal`] and the IRC notices know it by.
    pub pid: u32,
    /// Lines to the child.
    pub stdin: Box<dyn AsyncWrite + Send + Unpin>,
    /// The child's frames.
    pub stdout: Box<dyn AsyncRead + Send + Unpin>,
    /// What the child says about itself.
    pub stderr: Box<dyn AsyncRead + Send + Unpin>,
    /// Resolves when the child has ended and been waited on.
    pub exit: Exit,
}

impl Debug for Spawned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Spawned")
            .field("pid", &self.pid)
            .finish_non_exhaustive()
    }
}

/// The operating-system side of the supervisor.
pub trait Processes: Send + Sync + Debug + ProcessReader {
    /// Start the child.
    fn spawn(&self, launch: &Launch<'_>) -> io::Result<Spawned>;
    /// `kill(pid, signal)`; false when there is no such process (or no right to signal it).
    fn signal(&self, pid: u32, signal: Signal) -> bool;
}

/// The machine's processes: `tokio::process`, `kill(2)`, `sysinfo`.
#[derive(Debug, Clone, Copy, Default)]
pub struct OsProcesses;

impl ProcessReader for OsProcesses {
    fn argv(&self, pid: u32) -> Option<Vec<String>> {
        SystemProcesses.argv(pid)
    }
}

impl Processes for OsProcesses {
    fn spawn(&self, launch: &Launch<'_>) -> io::Result<Spawned> {
        let Some((program, rest)) = launch.argv.split_first() else {
            return Err(io::Error::other("rpc: no agent command to run"));
        };
        let mut child = Command::new(program)
            .args(rest)
            .env_clear()
            .envs(&launch.env)
            .current_dir(launch.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let pipes = (
            child.stdin.take(),
            child.stdout.take(),
            child.stderr.take(),
            child.id(),
        );
        match pipes {
            (Some(stdin), Some(stdout), Some(stderr), Some(pid)) => Ok(Spawned {
                pid,
                stdin: Box::new(stdin),
                stdout: Box::new(stdout),
                stderr: Box::new(stderr),
                exit: Box::pin(async move { child.wait().await }),
            }),
            _ => Err(io::Error::other("the child has no pipes or no pid")),
        }
    }

    fn signal(&self, pid: u32, signal: Signal) -> bool {
        i32::try_from(pid)
            .ok()
            .and_then(Pid::from_raw)
            .is_some_and(|pid| kill_process(pid, signal).is_ok())
    }
}

/// The machine's processes under session isolation: a launch with a `run_as` user starts through the spawner, which
/// alone may switch users and signal another user's process; anything else is [`OsProcesses`]'.
#[cfg(target_os = "linux")]
#[derive(Debug, Clone)]
pub struct SpawnerProcesses {
    pub client: crate::isolation::client::SpawnerClient,
}

#[cfg(target_os = "linux")]
impl ProcessReader for SpawnerProcesses {
    fn argv(&self, pid: u32) -> Option<Vec<String>> {
        SystemProcesses.argv(pid)
    }
}

#[cfg(target_os = "linux")]
impl Processes for SpawnerProcesses {
    fn spawn(&self, launch: &Launch<'_>) -> io::Result<Spawned> {
        let Some(user) = &launch.run_as else {
            return OsProcesses.spawn(launch);
        };
        let (stdin_r, stdin_w) = std::io::pipe()?;
        let (stdout_r, stdout_w) = std::io::pipe()?;
        let (stderr_r, stderr_w) = std::io::pipe()?;
        let started = self.client.spawn(
            user,
            launch.argv,
            &launch.env,
            launch.cwd,
            false,
            [stdin_r.into(), stdout_w.into(), stderr_w.into()],
        )?;
        let pid = started.pid;
        Ok(Spawned {
            pid,
            stdin: Box::new(tokio::net::unix::pipe::Sender::from_owned_fd(
                stdin_w.into(),
            )?),
            stdout: Box::new(tokio::net::unix::pipe::Receiver::from_owned_fd(
                stdout_r.into(),
            )?),
            stderr: Box::new(tokio::net::unix::pipe::Receiver::from_owned_fd(
                stderr_r.into(),
            )?),
            exit: Box::pin(started.exited()),
        })
    }

    fn signal(&self, pid: u32, signal: Signal) -> bool {
        OsProcesses.signal(pid, signal) || self.client.signal(pid, signal, false)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// Past every kernel's pid limit.
    const NO_SUCH_PID: u32 = 2_147_483_647;

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn a_launch_layers_the_spec_then_omp_over_the_base_environment_and_drops_omps_unset_ones() {
        let base = Env::empty()
            .with("A", "base")
            .with("B", "base")
            .with("C", "base")
            .with("DROP", "base");
        let omp = OmpLaunch {
            argv: Vec::new(),
            env: map(&[("C", "omp"), ("D", "omp")]),
            unset: vec!["DROP".to_owned(), "ABSENT".to_owned()],
        };
        let argv = vec!["omp".to_owned()];
        let launch = Launch::compose(
            &argv,
            &base,
            &map(&[("B", "spec"), ("C", "spec")]),
            &omp,
            "/w",
        );
        assert_eq!(
            launch.env,
            map(&[("A", "base"), ("B", "spec"), ("C", "omp"), ("D", "omp")])
        );
        assert_eq!((launch.argv, launch.cwd), (&argv[..], "/w"));
    }

    #[test]
    fn a_signal_reaches_no_pid_that_does_not_exist_or_does_not_fit_a_pid() {
        assert!(!OsProcesses.signal(NO_SUCH_PID, Signal::TERM));
        assert!(!OsProcesses.signal(u32::MAX, Signal::TERM));
        assert!(!OsProcesses.signal(0, Signal::TERM));
    }

    #[test]
    fn a_running_processs_argv_is_read_and_a_missing_ones_is_not() {
        let own = OsProcesses.argv(std::process::id()).unwrap();
        assert!(own.first().is_some_and(|program| !program.is_empty()));
        assert_eq!(OsProcesses.argv(NO_SUCH_PID), None);
    }
}
