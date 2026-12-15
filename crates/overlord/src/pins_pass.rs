//! The boot loop's `pins` pass: every workspace's open main pins that are due end, as [`crate::pins::end_due_with`] judges
//! them. A pull request whose merge slot has not settled is asked of GitHub ([`crate::pins::pr_reads_due`]), each
//! read on a blocking thread with no db lock held, as the `prs` pass reads. While Vigie is on, the to-dos a
//! pin waits on are asked of Vigie (`GET /v1/todos/{id}`, [`crate::pins::todo_reads_due`]): a closed one, or one Vigie
//! does not know, ends its pin as "todo closed"; Vigie not answering leaves the pin for the next pass.

use std::collections::HashMap;
use std::sync::Arc;

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::github::PrState;

use crate::daemon::boot::Pass;
use crate::github_app::daemon::DaemonGithub;
use crate::pins::{PrRead, TodoReads, end_due_with, pr_reads_due, todo_reads_due};
use crate::rpc::backend::BoxFuture;
use crate::store::workspaces::list_workspaces;
use crate::swarm::Swarm;
use crate::vigie::client::Caller;
use crate::vigie::verbs::CLOSED_STATES;

/// Whether `read`'s pull request is merged or closed; None when GitHub could not say, logged.
async fn finished(
    github: &DaemonGithub,
    exec: &Arc<dyn Exec>,
    key: &str,
    read: &PrRead,
) -> Option<bool> {
    let url = format!("https://github.com/{}/pull/{}", read.repo, read.number);
    match github.url_pr(exec, &url).await {
        Ok(pr) => Some(pr.state != PrState::Open),
        Err(e) => {
            tracing::info!(
                "overlordd: pins {key}: can't read {}#{}: {}",
                read.repo,
                read.number,
                e.message()
            );
            None
        }
    }
}

/// Whether Vigie holds to-do `id` closed (done, cancelled, noise or stale); one it does not know counts as closed, as a
/// refusal does for a ticket. Any other failure, Vigie unreachable included, is the error.
pub async fn todo_closed(s: &Swarm, key: &str, id: &str) -> Result<bool, Error> {
    match crate::vigie::verbs::todo(&s.env, &Caller::Service, key, id).await {
        Ok(todo) => Ok(todo
            .get("state")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|state| CLOSED_STATES.contains(&state))),
        Err(Error::NotFound(_)) => Ok(true),
        Err(e) => Err(e),
    }
}

/// The boot loop's `pins` pass.
#[derive(Debug)]
pub struct PinsPass {
    exec: Arc<dyn Exec>,
}

impl PinsPass {
    pub fn new(exec: Arc<dyn Exec>) -> PinsPass {
        PinsPass { exec }
    }

    /// GitHub's word on each of `key`'s pins whose pull request is due a read ([`pr_reads_due`]), by pin.
    async fn read_prs(
        &self,
        s: &Swarm,
        key: &str,
        now: f64,
    ) -> Result<HashMap<String, Option<bool>>, Error> {
        let due = pr_reads_due(&s.db(), key, now)?;
        let mut reads = HashMap::new();
        for read in &due {
            reads.insert(
                read.id.clone(),
                finished(&s.github, &self.exec, key, read).await,
            );
        }
        Ok(reads)
    }
}

/// Ask Vigie of each to-do `key`'s pins wait on ([`todo_reads_due`]) that `todos` does not hold yet, into `todos`.
/// `down` is shared by every workspace of the pass: once Vigie answered unavailable, no to-do is asked again.
async fn read_todos(
    s: &Swarm,
    key: &str,
    now: f64,
    todos: &mut TodoReads,
    down: &mut bool,
) -> Result<(), Error> {
    let waiting = todo_reads_due(&s.db(), key, now)?;
    for id in waiting {
        if *down || todos.contains_key(&id) {
            continue;
        }
        match todo_closed(s, key, &id).await {
            Ok(closed) => {
                todos.insert(id, closed);
            }
            Err(e) => {
                tracing::info!(
                    "overlordd: pins {key}: can't read to-do {id}: {}",
                    e.message()
                );
                *down = matches!(e, Error::Unavailable(_));
            }
        }
    }
    Ok(())
}

impl Pass for PinsPass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let now = s.now();
            let vigie = crate::vigie::config::enabled(&s.env).unwrap_or(false);
            let workspaces = list_workspaces(&s.db())?;
            let mut todos = TodoReads::new();
            let mut down = false;
            for w in workspaces {
                let reads = self.read_prs(s, &w.key, now).await?;
                if vigie {
                    read_todos(s, &w.key, now, &mut todos, &mut down).await?;
                }
                let ended = end_due_with(&s.db(), &w.key, now, &reads, &todos)?;
                if !ended.is_empty() {
                    let lines: Vec<String> = ended
                        .iter()
                        .map(|d| format!("{} ({})", d.id, d.why))
                        .collect();
                    tracing::info!("overlordd: pins {}: ended {}", w.key, lines.join(", "));
                }
            }
            Ok(())
        })
    }
}
