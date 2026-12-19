//! `POST /sessions/{id}/ticket-from-message`: a chat message spun off as a new ticket, dispatched as `overlord dispatch`
//! does, from the user's panel. The ticket follows the one the source session holds, and its body quotes the message.

use std::fmt::Write as _;

use overlord_core::Error;
use overlord_core::time::iso_millis;
use serde_json::Value;

use crate::api::extract::{Json, Path, Query};
use crate::api::http::{ApiError, Call, Reply, ok};
use crate::api::schema::{self, Project, TicketFromMessageProfile};
use crate::cron::user::slugify;
use crate::profile::Profile;
use crate::store::sessions::read_session;
use crate::store::tickets;
use crate::swarm::dispatch::{Dispatch, dispatch};
use overlord_core::placement::NO_PLACEMENT_INPUTS;

const USER_ONLY: &str = "only the user's signed-in panel starts a ticket from a message";

/// Epoch milliseconds as epoch seconds; a millisecond count past 2^53 is not a date anyone sent.
#[allow(
    clippy::cast_precision_loss,
    clippy::as_conversions,
    reason = "epoch milliseconds are far below 2^53"
)]
fn seconds_of(ms: i64) -> f64 {
    ms as f64 / 1000.0
}

/// The ticket's body: its title, the message quoted with its author and time, and where it came from.
pub(crate) fn ticket_body_from_message(
    title: &str,
    author: &str,
    said_ms: Option<i64>,
    text: &str,
    source: &MessageSource<'_>,
) -> String {
    let when = said_ms
        .and_then(|ms| iso_millis(seconds_of(ms)).ok())
        .map_or_else(String::new, |iso| format!(", {iso}"));
    let quote: Vec<String> = text
        .trim()
        .lines()
        .map(|line| {
            if line.trim().is_empty() {
                ">".to_owned()
            } else {
                format!("> {line}")
            }
        })
        .collect();
    let mut out = format!(
        "# {title}\n\n> **{author}**{when}:\n>\n{}\n\n## Context\n\n",
        quote.join("\n")
    );
    let _ = writeln!(
        out,
        "- Source session: `{}`, message `{}`",
        source.session, source.entry_key
    );
    match source.session_file {
        Some(file) => {
            let _ = writeln!(out, "- Session file: `{file}`");
        }
        None => out.push_str("- Session file: none recorded\n"),
    }
    if let Some(slug) = source.ticket {
        let _ = writeln!(out, "- Follows ticket: `{slug}`");
    }
    out
}

/// Where a message came from.
pub(crate) struct MessageSource<'a> {
    pub session: &'a str,
    pub entry_key: &'a str,
    pub session_file: Option<&'a str>,
    pub ticket: Option<&'a str>,
}

/// `slug`, else `title` as a slug, with `-2`, `-3`… until no ticket of the workspace holds it.
fn free_slug(db: &overlord_db::Db, key: &str, title: &str) -> String {
    let base = match slugify(title) {
        s if s.is_empty() => "ticket".to_owned(),
        s => s,
    };
    let mut candidate = base.clone();
    let mut n = 2;
    while tickets::record_of(db, key, &candidate).is_ok() {
        let suffix = format!("-{n}");
        let room = crate::cron::user::NAME_MAX - suffix.len();
        let head: String = base.chars().take(room).collect();
        candidate = format!("{}{suffix}", head.trim_end_matches('-'));
        n += 1;
    }
    candidate
}

#[utoipa::path(
    post,
    path = "/sessions/{id}/ticket-from-message",
    tag = "panel",
    params(("id" = String, Path, min_length = 1), Project),
    request_body(content = schema::TicketFromMessageBody),
    responses(
        (status = 200, description = "The ticket is dispatched: its row, whether its session was started, and that session", body = schema::TicketFromMessageStarted),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such session", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel, or the dispatch refused it, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
pub(super) async fn ticket_from_message(
    call: Call,
    Query(Project { project: key }): Query<Project>,
    Path(id): Path<String>,
    Json(body): Json<schema::TicketFromMessageBody>,
) -> Result<Reply, ApiError> {
    call.user_only(USER_ONLY)?;
    let title = body.title.trim();
    if title.is_empty() {
        return Err(Error::refused("a ticket needs a title: one line of plain text").into());
    }
    if title.contains(['\r', '\n']) {
        return Err(Error::refused("the title is one line: no newline").into());
    }
    let title = tickets::checked_title(title)?;
    let swarm = &call.deps.swarm;
    let (slug, text, held) = {
        let db = swarm.db();
        let source = read_session(&db, &key, &id)?
            .ok_or_else(|| Error::NotFound(format!("no session {id} in workspace {key}")))?;
        let held = tickets::open_of_session(&db, &key, &id)?
            .into_iter()
            .next()
            .map(|t| t.slug);
        let slug = match body.slug.as_deref() {
            Some(given) => given.to_owned(),
            None => free_slug(&db, &key, title),
        };
        let text = ticket_body_from_message(
            title,
            &body.author,
            body.said_ts,
            &body.text,
            &MessageSource {
                session: &id,
                entry_key: &body.entry_key,
                session_file: source.session_file.as_deref(),
                ticket: held.as_deref(),
            },
        );
        (slug, text, held)
    };
    let profile = match body.profile {
        Some(TicketFromMessageProfile::Documentalist) => Profile::Documentalist,
        Some(TicketFromMessageProfile::Worker) | None => Profile::Worker,
    };
    let exec = call.deps.seams.panel.exec(&call.deps.env);
    let d = Dispatch {
        to: None,
        slug: &slug,
        title,
        body: &text,
        repo: None,
        todos: &[],
        opened_by: None,
        follows: held.as_deref(),
        project: None,
        profile,
        custom: None,
        model: None,
        placement: &NO_PLACEMENT_INPUTS,
    };
    let answer = dispatch(swarm, exec.as_ref(), &key, &d).await?;
    let subject = tickets::get(&swarm.db(), &key, &slug)?;
    ok(schema::TicketFromMessageStarted {
        subject,
        started: answer
            .get("started")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        session: answer
            .get("session")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_body_quotes_the_message_and_names_its_origin() {
        let body = ticket_body_from_message(
            "Fix it",
            "user",
            Some(1_800_000_000_123),
            "first\n\nsecond",
            &MessageSource {
                session: "Ann",
                entry_key: "assistant:7",
                session_file: Some("/s/ann.jsonl"),
                ticket: Some("fix-x"),
            },
        );
        assert_eq!(
            body,
            "# Fix it\n\n> **user**, 2027-01-15T08:00:00.123Z:\n>\n> first\n>\n> second\n\n## Context\n\n- Source session: `Ann`, message `assistant:7`\n- Session file: `/s/ann.jsonl`\n- Follows ticket: `fix-x`\n"
        );
    }
}
