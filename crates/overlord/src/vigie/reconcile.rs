//! What keeps Vigie's ticket links current: the close hook that queues `ticket.closed` ([`LinkEvents`]) and the link
//! reconcile pass ([`LinksPass`]). Both do nothing while Vigie is off.
//!
//! The pass, at boot and on every round:
//! 1. reads `GET /v1/links?open=1`;
//! 2. checks each `(workspace, slug)` against its own `subjects.closed_ts`;
//! 3. queues `ticket.closed` for the closed ones.
//!
//! A lost or never-sent `ticket.closed` is repaired by the next pass. A ticket deleted from Overlord counts as closed,
//! as a refusal does in `pins.rs`. The pass also sends the home workspace's pause state once after the daemon starts
//! ([`sync_pauses`]), whether Vigie is on or not.

use std::collections::BTreeSet;

use overlord_core::{Env, Error};
use overlord_db::Db;
use rusqlite::{Connection, OptionalExtension as _};
use serde::Deserialize;

use super::client::{Caller, Request, Vigie};
use super::config;
use super::forward::Forwarded;
use super::outbox::{scouts_paused, ticket_closed};
use super::verbs::failure;
use crate::config::panel::section_on;
use crate::config::row::PanelFlag;
use crate::daemon::boot::Pass;
use crate::rpc::backend::BoxFuture;
use crate::store::tickets::{Closed, record_of};
use crate::store::workspaces::{is_stopped, list_workspaces};
use crate::swarm::Swarm;
use crate::swarm::tickets::{CloseHook, HookFuture};

/// The close hook: `ticket.closed` queued while Vigie is on.
#[derive(Debug)]
pub struct LinkEvents;

impl CloseHook for LinkEvents {
    fn name(&self) -> &'static str {
        "linked todos"
    }

    fn run<'a>(&'a self, swarm: &'a Swarm, key: &'a str, closed: &'a Closed) -> HookFuture<'a> {
        Box::pin(async move {
            let slug = &closed.ticket.slug;
            let now = swarm.now();
            let closed_ts = record_of(&swarm.db(), key, slug)?.closed_ts.unwrap_or(now);
            ticket_closed(swarm.db().conn(), &swarm.env, now, key, slug, closed_ts)?;
            Ok(())
        })
    }
}

/// One row of `GET /v1/links`.
#[derive(Debug, Deserialize)]
struct Link {
    workspace: String,
    slug: String,
}

/// When ticket `slug` of `workspace` closed, by Overlord's own record: its `closed_ts`, `now` for one that was deleted,
/// none while it is open.
fn closed_at(
    conn: &Connection,
    workspace: &str,
    slug: &str,
    now: f64,
) -> Result<Option<f64>, Error> {
    let row: Option<Option<f64>> = conn
        .query_row(
            "SELECT closed_ts FROM subjects WHERE workspace=? AND slug=?",
            [workspace, slug],
            |r| r.get(0),
        )
        .optional()?;
    Ok(match row {
        None => Some(now),
        Some(closed_ts) => closed_ts,
    })
}

/// The links Vigie holds open, from `GET /v1/links?open=1`.
async fn open_links(env: &Env) -> Result<Vec<Link>, Error> {
    let vigie = Vigie::load(env)?;
    let query = [("open", "1")];
    let request = Request {
        query: &query,
        caller: Some(&Caller::Service),
        ..Request::get("/links")
    };
    let answer = vigie.send(&request).await?;
    let forwarded = Forwarded {
        status: answer.status,
        body: answer.body,
    };
    if !forwarded.ok() {
        return Err(failure(&forwarded));
    }
    serde_json::from_str(&forwarded.body)
        .map_err(|e| Error::internal(format!("Vigie's links: {e}")))
}

/// One reconcile: `ticket.closed` queued for every link Vigie holds open whose ticket Overlord has closed or lost,
/// once per ticket. The number of tickets queued.
pub async fn reconcile(s: &Swarm) -> Result<usize, Error> {
    let links = open_links(&s.env).await?;
    let now = s.now();
    let tickets: BTreeSet<(String, String)> =
        links.into_iter().map(|l| (l.workspace, l.slug)).collect();
    s.db().tx(|conn| -> Result<usize, Error> {
        let mut queued = 0;
        for (workspace, slug) in &tickets {
            if let Some(closed_ts) = closed_at(conn, workspace, slug, now)? {
                ticket_closed(conn, &s.env, now, workspace, slug, closed_ts)?;
                queued += 1;
            }
        }
        Ok(queued)
    })
}

/// The home workspace's pause state, as `scouts.paused {section}` and `{stopped}`: what Vigie's scouts must follow
/// (§4.2). Nothing when the home workspace is not recorded.
pub fn sync_pauses(db: &Db, env: &Env, now: f64) -> Result<(), Error> {
    let home = config::home(db, env)?;
    if !list_workspaces(db)?.iter().any(|w| w.key == home) {
        return Ok(());
    }
    let section = !section_on(db, &home, PanelFlag::Todos)?;
    let stopped = is_stopped(db, &home)?;
    db.tx(|conn| -> Result<(), Error> {
        scouts_paused(conn, now, "section", section)?;
        scouts_paused(conn, now, "stopped", stopped)?;
        Ok(())
    })
}

/// The boot loop's `todos` pass: the link [`reconcile`] while Vigie is on. The first round also queues the home
/// workspace's pause state ([`sync_pauses`]).
#[derive(Debug, Default)]
pub struct LinksPass {
    synced: bool,
}

impl Pass for LinksPass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if !self.synced {
                let synced = sync_pauses(&s.db(), &s.env, s.now());
                match synced {
                    Ok(()) => self.synced = true,
                    Err(e) => {
                        tracing::info!("overlordd: scouts.paused not queued: {}", e.message());
                    }
                }
            }
            if !config::enabled(&s.env).unwrap_or(false) {
                return Ok(());
            }
            // Vigie down must not end the round: the other passes still run, and the next one retries.
            match reconcile(s).await {
                Ok(0) => {}
                Ok(queued) => tracing::info!("overlordd: links: {queued} ticket close(s) queued"),
                Err(e) => tracing::info!("overlordd: links: {}", e.message()),
            }
            Ok(())
        })
    }
}
