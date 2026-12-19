//! The idle session's nudge, level-triggered. A ticket that lands while its session is mid-turn may sit unstarted on a
//! session with nothing left running and no prompt to come; each pass reads every session's pane, and a session that is
//! idle with a ticket it never started is told that ticket again, once per idle episode; between tickets, its session
//! is rolled first (`swarm::fresh`), once per episode too.
//!
//! Light ticket model: a session runs its head ticket (`store::capacity`), so only the head is told, and "never
//! started" is `reconcile::started_sql` false (TS: never claimed, no fact of work since the assignment).

use std::collections::HashMap;

use overlord_core::Error;
use overlord_core::state::iso;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;

use super::Swarm;
use super::fresh::fresh_for_ticket;
use super::reconcile::started_sql;
use super::snapshot::pane_own;
use crate::daemon::boot::Pass;
use crate::future::BoxFuture;
use crate::notice::{Notice, OVERLORD, tell};
use crate::session_host::PROGRAM;
use crate::store::sessions::{ListOptions, list_sessions};
use crate::store::tickets::OPEN_TICKET_SQL;
use crate::store::workspaces::workspace_keys;
use crate::vocab::{StateKind, Vocabulary, state_word, vocabulary};

/// A ticket its session holds at the head of its queue and never started.
#[derive(Debug, Clone, PartialEq)]
pub struct Unstarted {
    pub slug: String,
    pub title: String,
    pub worktree: Option<String>,
    pub created_ts: f64,
}

/// `agent`'s head ticket when it never started it; none when it holds none, started it, or it waits on its start
/// (`pending_brief`: the minute pass starts it in its worktree, `swarm::start`).
pub fn unstarted(db: &Db, key: &str, session: &str) -> Result<Option<Unstarted>, Error> {
    let sql = format!(
        "SELECT s.slug, s.title, s.worktree, s.created_ts,
                NOT {started} AND s.pending_brief IS NULL FROM subjects s
          WHERE s.workspace=? AND s.session=? AND {OPEN_TICKET_SQL}
          ORDER BY s.created_ts, s.slug LIMIT 1",
        started = started_sql()
    );
    let head = db
        .conn()
        .query_row(&sql, [key, session], |r| {
            Ok((
                Unstarted {
                    slug: r.get(0)?,
                    title: r.get(1)?,
                    worktree: r.get(2)?,
                    created_ts: r.get(3)?,
                },
                r.get::<_, bool>(4)?,
            ))
        })
        .optional()?;
    Ok(head.and_then(|(t, fresh)| fresh.then_some(t)))
}

/// One session's idle episode: whether the last tick saw it working, whether this episode already told it, and whether
/// it already tried a fresh session (a notice that failed is retried next pass; its roll is not).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Episode {
    pub working: bool,
    pub woke_up: bool,
    pub rolled: bool,
}

/// The episodes of the daemon's life, keyed `<workspace>:<session>`: a restart begins a new episode.
pub type Episodes = HashMap<String, Episode>;

fn wake_body(t: &Unstarted, v: &Vocabulary) -> String {
    let mut lines = vec![
        format!(
            "`{}` has been {} since {} and you have not started it.",
            t.slug,
            state_word(v, StateKind::Ticket, "assigned", None),
            iso(Some(t.created_ts)).unwrap_or_default()
        ),
        String::new(),
    ];
    if !t.title.is_empty() {
        lines.push(format!("- title: {}", t.title));
    }
    if let Some(worktree) = &t.worktree {
        lines.push(format!("- directory: `{worktree}`"));
    }
    lines.push(format!(
        "- state: your tool `subject_show` with `slug` `{}`",
        t.slug
    ));
    lines.push(String::new());
    lines.push(
        "Start it now. Anything only the user can decide is a `question`; every stop leaves one record (brief rule \
         `ticket`); Overlord reads when it is done."
            .to_owned(),
    );
    lines.join("\n")
}

/// The nudge itself: `[<slug>] <title>` from overlord.
async fn wake(s: &Swarm, key: &str, session: &str, t: &Unstarted) -> Result<(), Error> {
    let body = wake_body(t, &vocabulary(&s.db(), key)?);
    let notice = Notice {
        tag: &t.slug,
        subject: if t.title.is_empty() {
            &t.slug
        } else {
            &t.title
        },
        from: OVERLORD,
        body: &body,
    };
    tell(s.notify.as_ref(), session, &notice).await
}

/// One pass over one workspace: tell each idle session holding an unstarted head ticket, at most once per idle
/// episode. A notice that fails leaves the episode untold, so the next pass tries again; a session mid-turn is
/// never told (its episode resets on the next idle). Returns the told slugs.
pub async fn wake_idle(
    s: &Swarm,
    key: &str,
    episodes: &mut Episodes,
) -> Result<Vec<String>, Error> {
    let mut woken = Vec::new();
    let sessions = list_sessions(&s.db(), key, s.now(), ListOptions::default())?;
    for w in sessions {
        let Some(pane_id) = w.pane.clone().filter(|p| !p.is_empty()) else {
            continue;
        };
        let id = format!("{key}:{}", w.name);
        let pane = match s.host.status(&pane_id).await {
            Ok(pane) => pane,
            Err(e) => {
                // The host did not answer: nothing is known of the pane, so its episode stands.
                tracing::info!("wake: {key} {}: {}", w.name, e.message());
                continue;
            }
        };
        let Some(pane) = pane.filter(|p| {
            p.session.as_deref() == Some(PROGRAM) && pane_own(Some(p), w.home.as_deref())
        }) else {
            // The pane is gone, recycled, or not this session's: its episode ended with it.
            episodes.remove(&id);
            continue;
        };
        match pane.status.as_deref() {
            Some("working") => {
                episodes.insert(
                    id,
                    Episode {
                        working: true,
                        ..Episode::default()
                    },
                );
                continue;
            }
            Some("idle") => {}
            _ => {
                // No settled agent to wake: a new episode begins when one answers.
                episodes.remove(&id);
                continue;
            }
        }
        let mut episode = episodes
            .get(&id)
            .copied()
            .filter(|e| !e.working)
            .unwrap_or_default();
        episodes.insert(id.clone(), episode);
        if episode.woke_up {
            continue;
        }
        let Some(next) = unstarted(&s.db(), key, &w.name)? else {
            continue;
        };
        if !episode.rolled {
            fresh_for_ticket(s, key, &w.name, Some(&pane_id), &next.slug).await;
            episode.rolled = true;
            episodes.insert(id.clone(), episode);
        }
        match wake(s, key, &w.name, &next).await {
            Ok(()) => {
                episode.woke_up = true;
                episodes.insert(id, episode);
                tracing::info!("wake: {key} {}: {}", w.name, next.slug);
                woken.push(next.slug);
            }
            Err(e) => tracing::info!("wake: {key} {}: {}: {}", w.name, next.slug, e.message()),
        }
    }
    Ok(woken)
}

/// Every workspace's turn, in the boot loop's order.
pub async fn wake_all(s: &Swarm, episodes: &mut Episodes) -> Result<Vec<String>, Error> {
    let mut woken = Vec::new();
    let keys = workspace_keys(&s.db())?;
    for key in keys {
        woken.extend(wake_idle(s, &key, episodes).await?);
    }
    Ok(woken)
}

/// The boot loop's `wake` pass, holding its episodes for the daemon's life.
#[derive(Debug, Default)]
pub struct WakePass {
    episodes: Episodes,
}

impl Pass for WakePass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            wake_all(s, &mut self.episodes).await?;
            Ok(())
        })
    }
}
