//! The handoff a ticket carries when it names the one it follows (`dispatch --follows <slug>`): that ticket's last
//! watcher summary, its notes, its pull requests (its links) and the path of the session file that holds its
//! conversation. A new ticket never reuses a session, so this is the only continuity between two tickets.

use overlord_core::Error;
use overlord_db::Db;

use crate::store::notes::notes_of;
use crate::store::sessions::read_session;
use crate::store::task_links::links_of;
use crate::store::tickets::record_of;
use crate::watcher::store::view;

/// The handoff block for `follows`, to follow the new ticket's body. Refused when no such ticket exists.
pub fn handoff(db: &Db, key: &str, follows: &str, now: f64) -> Result<String, Error> {
    let ticket = record_of(db, key, follows)?;
    let mut lines = vec![format!(
        "\n\n## Handoff from `{}` ({}), the ticket this one follows\n",
        ticket.slug,
        if ticket.is_open() { "open" } else { "closed" }
    )];
    lines.push(format!("Title: {}", ticket.title));
    let state = view(db, key, follows, now)?.and_then(|w| w.state);
    match state {
        Some(state) => {
            lines.push(format!(
                "Last watcher summary ({}, {}): {}",
                state.updated_at, state.current_status, state.summary
            ));
        }
        None => lines.push("Last watcher summary: none recorded.".to_owned()),
    }
    let pull_requests: Vec<String> = links_of(db, key, follows)?
        .into_iter()
        .filter_map(|l| {
            l.pr.map(|pr| {
                format!(
                    "https://github.com/{}/pull/{pr} ({})",
                    l.repo,
                    l.state.as_str()
                )
            })
        })
        .collect();
    if pull_requests.is_empty() {
        lines.push("Pull requests: none.".to_owned());
    } else {
        lines.push(format!("Pull requests: {}", pull_requests.join(", ")));
    }
    let notes = notes_of(db, key, follows)?;
    if notes.is_empty() {
        lines.push("Notes: none.".to_owned());
    } else {
        lines.push("Notes:".to_owned());
        for n in notes {
            lines.push(format!(
                "- {} ({}): {}",
                n.session,
                n.at.as_deref().unwrap_or("?"),
                n.text
            ));
        }
    }
    let file = ticket
        .session
        .as_deref()
        .map(|name| read_session(db, key, name))
        .transpose()?
        .flatten()
        .and_then(|s| s.session_file);
    match file {
        Some(path) => lines.push(format!(
            "Session history: `{path}` (the previous session's file; read it only when the summary and notes fall short)"
        )),
        None => lines.push("Session history: no session file recorded.".to_owned()),
    }
    Ok(lines.join("\n"))
}
