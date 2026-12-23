//! The table the main session shows the user, markdown, one row per ticket, then the idle sessions. A ticket's state cell
//! is `open` or `closed`.

use std::collections::HashMap;

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{Transaction, TransactionBehavior};
use serde::Serialize;

use super::alerts::open_alerts;
use super::waiting_on::{WaitingOn, waiting_on};
use crate::merge::train::carrying;
use crate::store::sessions::{ListOptions, SessionLoad, list_sessions, main_name};
use crate::store::tickets::{Ticket, list, ticket_pr_of};
use crate::store::workspaces::{read_workspace, workspace_json};

/// `HH:MM` of an ISO timestamp.
fn hhmm(iso: Option<&str>) -> &str {
    iso.and_then(|t| t.get(11..16)).unwrap_or("")
}

fn dash(cell: Option<&str>) -> &str {
    cell.filter(|c| !c.is_empty()).unwrap_or("—")
}

fn row(t: &Ticket) -> String {
    let state = if t.closed.is_some() { "closed" } else { "open" };
    let since = hhmm(t.closed.as_deref().or(t.created.as_deref()));
    format!(
        "| {} | {} | {} | {state} | {since} |",
        t.slug,
        dash(t.session.as_deref()),
        dash(t.pane.as_deref())
    )
}

/// The table: open tickets (and closed ones with `include_closed`), then the idle sessions.
pub fn render_table(db: &Db, key: &str, include_closed: bool, now: f64) -> Result<String, Error> {
    let workspace = read_workspace(db, key)?;
    let tickets: Vec<Ticket> = list(db, key)?
        .into_iter()
        .filter(|t| include_closed || t.closed.is_none())
        .collect();
    let title = match workspace.name.as_deref() {
        Some(name) if !name.is_empty() => format!("Workspace `{name}` ({key})"),
        _ => format!("Workspace `{key}`"),
    };
    let mut lines = vec![
        format!("{title}, main {}", main_name(db, key)?),
        String::new(),
    ];
    if tickets.is_empty() {
        lines.push("No open subjects.".to_owned());
    } else {
        lines.push("| slug | session | pane | state | since |".to_owned());
        lines.push("|---|---|---|---|---|".to_owned());
        lines.extend(tickets.iter().map(row));
    }
    let idle: Vec<String> = list_sessions(db, key, now, ListOptions::default())?
        .into_iter()
        .filter(|a| a.idle)
        .map(|a| {
            format!(
                "{} ({}{})",
                a.session.name,
                dash(a.session.pane.as_deref()),
                if a.scale_in { ", scale in" } else { "" }
            )
        })
        .collect();
    if !idle.is_empty() {
        lines.push(String::new());
        lines.push(format!("Idle: {}", idle.join(", ")));
    }
    Ok(lines.join("\n"))
}

/// One open alert of a ticket (`subject_alerts`), its slug left out: the row it hangs on names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct TicketAlert {
    pub kind: String,
    /// When the observed fact started, ISO.
    #[schema(required = true)]
    pub since: Option<String>,
    pub detail: String,
}

/// A ticket as `table --json` prints it: its row, then its open alerts, only when it has some, as TS's `tableJson` grew
/// them, and its pull requests (`links`).
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct TableTicket {
    #[serde(flatten)]
    pub ticket: Ticket,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub alerts: Option<Vec<TicketAlert>>,
    /// The watcher's reading (state, last success, last failure, stale); absent for a ticket with no row.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub watcher: Option<crate::watcher::store::WatcherOut>,
    /// What an open ticket waits on (`swarm::waiting_on`); absent on a closed one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub waiting: Option<WaitingOn>,
    /// The merge train that carries the ticket's pull request, `merge_train.id`; absent for a ticket in no train. Its
    /// own pull request being a train is not this: a train is read off what it carries (`merge::train`).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub train: Option<i64>,
    /// The slots its newest live merge slot waits behind through the `depends` its session named, nearest first, each
    /// with its ticket and why it has not merged (`merge::slots::blocked_by_chains`); empty when it waits behind none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[schema(nullable = false)]
    pub blocked_by: Vec<crate::merge::slots::BlockedBy>,
    /// Every pull request of the ticket, in any repository, pending ones included, with its slot and checks
    /// (`swarm::links`).
    pub links: Vec<crate::swarm::links::TaskLink>,
    /// At least one of its links merged and none is pending or open.
    pub all_merged: bool,
    /// The id of the newest entry of the ticket's history (`store::history`): it changes when an entry is appended, so a
    /// panel showing the history knows to read it again. Absent for a ticket with none.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub history_head: Option<i64>,
    /// A project offered to a ticket with none (`store::projects::suggestions`), shown for the user to confirm, never
    /// assigned by itself. Only the panel's read fills it; absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub project_suggestion: Option<crate::store::projects::ProjectSuggestion>,
}

/// `table --json`: the workspace, its tickets (open ones, and closed with `include_closed`) with their pull requests
/// and open alerts, and every live worker session. The TS array's pipeline, ship, role and progress fields are not in the
/// light model, so they are not here.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct TableJson {
    /// [`crate::store::workspaces::workspace_json`].
    pub workspace: crate::store::workspaces::WorkspaceView,
    pub subjects: Vec<TableTicket>,
    pub sessions: Vec<SessionLoad>,
}

/// The merge train a ticket is in, by its pull request: the train that carries it, or the train that pull request
/// itself is. None for a ticket in no train, or with no pull request (`store::tickets::ticket_pr_of`).
fn train_of(db: &Db, key: &str, slug: &str) -> Result<Option<i64>, Error> {
    let Some((repo, pr)) = ticket_pr_of(db, key, slug)? else {
        return Ok(None);
    };
    if let Some(train) = carrying(db, key, &repo, pr)? {
        return Ok(Some(train.id));
    }
    Ok(crate::merge::train::train_of_pr(db, key, &repo, pr)?.map(|t| t.id))
}

pub fn table_json(db: &Db, key: &str, include_closed: bool, now: f64) -> Result<TableJson, Error> {
    // Read each ticket, its link identity and its checks from one snapshot even if another DB handle edits them.
    let read = db
        .conn()
        .is_autocommit()
        .then(|| Transaction::new_unchecked(db.conn(), TransactionBehavior::Deferred))
        .transpose()?;
    let mut alerts: HashMap<String, Vec<TicketAlert>> = HashMap::new();
    for a in open_alerts(db, key)? {
        alerts.entry(a.slug).or_default().push(TicketAlert {
            kind: a.kind,
            since: a.since,
            detail: a.detail,
        });
    }
    let subjects: Vec<Ticket> = list(db, key)?
        .into_iter()
        .filter(|t| include_closed || t.closed.is_none())
        .collect();
    let slugs: Vec<String> = subjects.iter().map(|t| t.slug.clone()).collect();
    let mut watchers = crate::watcher::store::for_subjects(db, key, &slugs, now)?;
    let mut waiting = waiting_on(db, key, &subjects, now)?;
    let mut trains: HashMap<String, i64> = HashMap::new();
    for t in &subjects {
        if let Some(id) = train_of(db, key, &t.slug)? {
            trains.insert(t.slug.clone(), id);
        }
    }
    let mut chains = crate::merge::slots::blocked_by_chains(db, key, now)?;
    let mut heads = crate::store::history::heads(db, key)?;
    let mut links = crate::swarm::links::task_links(db, key, &slugs)?;
    let table = TableJson {
        workspace: workspace_json(db, key)?,
        subjects: subjects
            .into_iter()
            .map(|ticket| {
                let crate::swarm::links::TaskLinks { links, all_merged } =
                    links.remove(&ticket.slug).unwrap_or_default();
                TableTicket {
                    alerts: alerts.remove(&ticket.slug),
                    watcher: watchers.remove(&ticket.slug),
                    waiting: waiting.remove(&ticket.slug),
                    train: trains.remove(&ticket.slug),
                    blocked_by: chains.remove(&ticket.slug).unwrap_or_default(),
                    links,
                    all_merged,
                    history_head: heads.remove(&ticket.slug),
                    project_suggestion: None,
                    ticket,
                }
            })
            .collect(),
        sessions: list_sessions(db, key, now, ListOptions::default())?,
    };
    if let Some(read) = read {
        read.commit()?;
    }
    Ok(table)
}
