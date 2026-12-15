//! The node's own confirm of what the central asks it to run (security findings NODE-1 and NODE-5): a dialog on the
//! node's screen holding the full text of the command, then Touch ID or the Mac password. The central's word alone
//! runs nothing on a node but `node exec`'s read-only allowlist ([`super::node_exec`]): every other `node exec` and
//! every approved machine change ([`super::approval`]) waits for this confirm, and runs only when the user approves it
//! here.
//!
//! - [`LocalConfirm`]: the dialog. On a Mac with `overlord-vault-helper` beside the node's executable, [`MacHelper`]
//!   runs `overlord-vault-helper confirm`, the full text on its stdin (never its argv); elsewhere, and in every test
//!   process, [`NoConfirm`] answers [`Confirmed::Unavailable`].
//! - [`LocalApprover`]: one dialog at a time, each within its caller's time, the wait for an earlier one included.
//! - [`NodeLocal`]: what the node daemon gives its sessions: the approver and the `node exec` audit log's path.

use std::fmt;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use overlord_core::Env;
use overlord_core::state::TEST_MARK;

use super::node_exec::EXEC_AUDIT;
use super::node_vault::platform::{MacHelper, Pending};

/// The helper's own ceiling on `--timeout`, in seconds.
const HELPER_TIMEOUT_MAX_S: u64 = 600;
/// The shortest dialog worth drawing: less time left than this is answered [`Confirmed::TimedOut`] without one.
const CONFIRM_MIN: Duration = Duration::from_secs(1);

/// The user's answer to a local confirm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confirmed {
    /// Approved in the dialog, then by Touch ID or the Mac password.
    Approved,
    /// Denied in the dialog, or the authentication failed.
    Denied,
    /// The dialog or the authentication was cancelled.
    Cancelled,
    /// Nobody answered in time.
    TimedOut,
    /// No confirm can be drawn here: not macOS, no helper, no Touch ID nor Mac password, a test process.
    Unavailable,
}

impl Confirmed {
    pub const fn as_str(self) -> &'static str {
        match self {
            Confirmed::Approved => "approved",
            Confirmed::Denied => "denied",
            Confirmed::Cancelled => "cancelled",
            Confirmed::TimedOut => "timed_out",
            Confirmed::Unavailable => "unavailable",
        }
    }
}

/// The node's dialog: `title`, the full `text` shown whole (scrollable, selectable, never cut), at most `timeout`.
pub trait LocalConfirm: Send + Sync + fmt::Debug {
    fn confirm<'a>(
        &'a self,
        title: &'a str,
        text: &'a str,
        timeout: Duration,
    ) -> Pending<'a, Confirmed>;
}

/// No dialog can be drawn: off macOS, a build without the helper, a test process.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoConfirm;

impl LocalConfirm for NoConfirm {
    fn confirm<'a>(&'a self, _: &'a str, _: &'a str, _: Duration) -> Pending<'a, Confirmed> {
        Box::pin(std::future::ready(Confirmed::Unavailable))
    }
}

impl LocalConfirm for MacHelper {
    fn confirm<'a>(
        &'a self,
        title: &'a str,
        text: &'a str,
        timeout: Duration,
    ) -> Pending<'a, Confirmed> {
        Box::pin(async move {
            let seconds = timeout.as_secs().clamp(1, HELPER_TIMEOUT_MAX_S).to_string();
            let args = ["confirm", "--title", title, "--timeout", &seconds];
            match self.run(&args, Some(text.as_bytes()), timeout).await {
                Some(run) => from_exit(run.code, &run.stderr),
                None => Confirmed::TimedOut,
            }
        })
    }
}

/// `overlord-vault-helper confirm`'s answer from its exit: 0 approved; 1 denied, or cancelled when its stderr says
/// so; 2 timed out; 4 unavailable, as is 64 (a helper that does not know `confirm`). Anything else is denied: nothing
/// runs on an answer the node cannot read.
fn from_exit(code: Option<i32>, stderr: &str) -> Confirmed {
    match code {
        Some(0) => Confirmed::Approved,
        Some(1) if stderr.contains("cancelled") => Confirmed::Cancelled,
        Some(2) => Confirmed::TimedOut,
        Some(4 | 64) => Confirmed::Unavailable,
        _ => Confirmed::Denied,
    }
}

/// The node's confirm: [`MacHelper`] on macOS when the helper sits next to the executable, else [`NoConfirm`]. Never
/// the helper in a test process (`$OVERLORD_UNDER_TEST`, or a unit test): a test never draws a dialog.
pub fn for_node(env: &Env) -> Arc<dyn LocalConfirm> {
    if cfg!(test) || env.get(TEST_MARK).is_some() || !cfg!(target_os = "macos") {
        return Arc::new(NoConfirm);
    }
    match MacHelper::next_to_executable(env) {
        Some(helper) => Arc::new(helper),
        None => Arc::new(NoConfirm),
    }
}

/// The node's confirms, one dialog at a time: a second waits for the first, within its own time.
#[derive(Debug)]
pub struct LocalApprover {
    confirm: Arc<dyn LocalConfirm>,
    showing: tokio::sync::Mutex<()>,
}

impl LocalApprover {
    pub fn new(confirm: Arc<dyn LocalConfirm>) -> LocalApprover {
        LocalApprover {
            confirm,
            showing: tokio::sync::Mutex::new(()),
        }
    }

    /// Draw the dialog `title` with `text` once no other is showing, the whole within `within`: what the user
    /// answered, or [`Confirmed::TimedOut`] when the wait for an earlier dialog left less than a second.
    pub async fn confirm(&self, title: &str, text: &str, within: Duration) -> Confirmed {
        let started = Instant::now();
        let Ok(_showing) = tokio::time::timeout(within, self.showing.lock()).await else {
            return Confirmed::TimedOut;
        };
        let left = within.saturating_sub(started.elapsed());
        if left < CONFIRM_MIN {
            return Confirmed::TimedOut;
        }
        self.confirm.confirm(title, text, left).await
    }
}

/// `text` as the dialog shows it: every character [`super::approval`] counts as hiding what it is (a control, an
/// invisible or look-alike space, a bidirectional override) written as `<U+XXXX>`, so what the user reads is what runs.
pub fn visible(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    for c in text.chars() {
        if super::approval::hides(c) {
            let _ = write!(shown, "<U+{:04X}>", u32::from(c));
        } else {
            shown.push(c);
        }
    }
    shown
}

/// What the node daemon gives its sessions for the node's own decisions: its one [`LocalApprover`], and where it
/// records each `node exec` ([`EXEC_AUDIT`] in its state directory).
#[derive(Debug, Clone)]
pub struct NodeLocal {
    pub approver: Arc<LocalApprover>,
    pub exec_audit: PathBuf,
}

impl NodeLocal {
    /// The node daemon's: its platform's confirm ([`for_node`]), its audit log in `state_dir`.
    pub fn for_node(env: &Env, state_dir: &Path) -> NodeLocal {
        NodeLocal {
            approver: Arc::new(LocalApprover::new(for_node(env))),
            exec_audit: state_dir.join(EXEC_AUDIT),
        }
    }

    /// A test node's: `confirm` answers, its audit log in `dir`.
    #[cfg(test)]
    pub fn with(confirm: Arc<dyn LocalConfirm>, dir: &Path) -> NodeLocal {
        NodeLocal {
            approver: Arc::new(LocalApprover::new(confirm)),
            exec_audit: dir.join(EXEC_AUDIT),
        }
    }
}

/// What a [`FakeConfirm`] was shown.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub title: String,
    pub text: String,
}

/// A test's confirm: records what it was shown, answers `answer` after `delay`.
#[cfg(test)]
#[derive(Debug)]
pub struct FakeConfirm {
    answer: Confirmed,
    delay: Duration,
    shown: std::sync::Mutex<Vec<Shown>>,
}

#[cfg(test)]
impl FakeConfirm {
    pub fn answering(answer: Confirmed) -> Arc<FakeConfirm> {
        Arc::new(FakeConfirm {
            answer,
            delay: Duration::ZERO,
            shown: std::sync::Mutex::default(),
        })
    }

    pub fn slow(answer: Confirmed, delay: Duration) -> Arc<FakeConfirm> {
        Arc::new(FakeConfirm {
            answer,
            delay,
            shown: std::sync::Mutex::default(),
        })
    }

    /// Every dialog drawn, in order.
    pub fn shown(&self) -> Vec<Shown> {
        self.shown
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

#[cfg(test)]
impl LocalConfirm for FakeConfirm {
    fn confirm<'a>(
        &'a self,
        title: &'a str,
        text: &'a str,
        timeout: Duration,
    ) -> Pending<'a, Confirmed> {
        Box::pin(async move {
            self.shown
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(Shown {
                    title: title.to_owned(),
                    text: text.to_owned(),
                });
            if self.delay > timeout {
                tokio::time::sleep(timeout).await;
                return Confirmed::TimedOut;
            }
            tokio::time::sleep(self.delay).await;
            self.answer
        })
    }
}

#[cfg(test)]
mod tests;
