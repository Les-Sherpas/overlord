//! The real PTY: `pty-process` opens the pair and starts the shell as the session leader of a new session with the PTY
//! as its controlling terminal; its process group is the shell's pid, which [`PtyChild::hangup`] signals.

use std::pin::Pin;

use overlord_core::Error;
use rustix::process::{Pid, Signal, kill_process_group};

use super::{PtyChild, PtyInput, ShellSpec, Spawn, Spawned};

/// Starts shells on real PTYs.
#[derive(Debug, Default, Clone, Copy)]
pub struct RealPty;

impl PtyInput for pty_process::OwnedWritePty {
    fn resize(&self, cols: u16, rows: u16) -> std::io::Result<()> {
        pty_process::OwnedWritePty::resize(self, pty_process::Size::new(rows, cols))
            .map_err(std::io::Error::other)
    }
}

struct Shell {
    child: tokio::process::Child,
    group: Option<Pid>,
}

impl PtyChild for Shell {
    fn pid(&self) -> Option<u32> {
        self.child.id()
    }

    fn hangup(&mut self) {
        if let Some(group) = self.group {
            let _ = kill_process_group(group, Signal::HUP);
        }
    }

    fn kill(&mut self) {
        if let Some(group) = self.group {
            let _ = kill_process_group(group, Signal::KILL);
        }
        let _ = self.child.start_kill();
    }

    fn wait(&mut self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(async move {
            let _ = self.child.wait().await;
        })
    }
}

impl Spawn for RealPty {
    fn spawn(&self, spec: &ShellSpec) -> Result<Spawned, Error> {
        let failed = |what: &str, e: &dyn std::fmt::Display| {
            Error::refused(format!("the terminal's {what} failed: {e}"))
        };
        let (pty, pts) = pty_process::open().map_err(|e| failed("PTY", &e))?;
        pty.resize(pty_process::Size::new(spec.rows, spec.cols))
            .map_err(|e| failed("window size", &e))?;
        let child = pty_process::Command::new(&spec.program)
            .args(&spec.args)
            .current_dir(&spec.cwd)
            .env_clear()
            .envs(spec.env.iter().map(|(k, v)| (k, v)))
            .kill_on_drop(true)
            .spawn(pts)
            .map_err(|e| failed(&format!("shell {}", spec.program), &e))?;
        let group = child
            .id()
            .and_then(|id| i32::try_from(id).ok())
            .and_then(Pid::from_raw);
        let (output, input) = pty.into_split();
        Ok(Spawned {
            output: Box::new(output),
            input: Box::new(input),
            child: Box::new(Shell { child, group }),
        })
    }
}
