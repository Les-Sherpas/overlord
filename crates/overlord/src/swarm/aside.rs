//! `overlord subject aside`, the panel's ticket menu. Nothing is typed into a pane.
//!
//! Steer goes into the ticket's session as a steer (`Backend::steer`): it joins the running turn at its next step
//! boundary, or starts one when idle. Rename is a notice to the session, from the user, asking it to retitle its ticket
//! itself. Close, pause and delete are one notice to the main session, from the user, whose first line is the fixed
//! `[panel] <action> <slug>: <title>`, which she parses and acts on. A notice carries no idempotency key: a repeated
//! click tells again.
//!
//! Light ticket model: no coordinator (every aside is the panel's) and no `after` chain, so a delete names no
//! sub-tickets.

use std::sync::{Mutex, PoisonError};

use overlord_core::Error;
use overlord_core::jobs::USER_SENDER;
use overlord_core::json::repr;
use overlord_db::Db;
use serde::Serialize;

use crate::notice::{Notice, Notify, tell};
use crate::rpc::Backend;
use crate::store::sessions::main_name;
use crate::store::tickets::TITLE_MAX;
use crate::store::tickets::record_of;

/// The menu's choices, in the panel's order.
pub const ASIDE_ACTIONS: [&str; 5] = ["steer", "rename", "close", "pause", "delete"];

/// The tag of the main session's notices: `[panel] <action> <slug>: <title>`.
const PANEL_TAG: &str = "panel";

/// What an aside sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AsideOut {
    pub action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    pub slug: String,
    pub to: String,
}

/// The one line a close, pause or delete opens with, which the main session parses: `[panel] delete s: Title`.
pub fn aside_line(action: &str, slug: &str, title: &str) -> String {
    format!("[{PANEL_TAG}] {}", aside_subject(action, slug, title))
}

/// The line's subject, after its `[panel]` tag.
fn aside_subject(action: &str, slug: &str, title: &str) -> String {
    format!("{action} {slug}: {title}")
}

/// Steer's body: the user's words through the panel.
pub fn steer_body(text: &str) -> String {
    format!("**Steer from the user, via the panel:**\n\n{text}")
}

/// Rename's body: self-contained, with the cap, an example, and the tool call naming the ticket's slug.
pub fn rename_body(slug: &str, title: &str) -> String {
    format!(
        "**Rename from the user, via the panel:**\n\n\
         Retitle your ticket `{slug}` (now: \"{title}\") with a title that says what it actually did: at most \
         {TITLE_MAX} characters (aim for 40: a noun phrase naming the thing, no parentheses, menu path or rationale), e.g. \"Week bar 5h gap marker\".\n\n\
         Set it yourself with `subject_set_title` (`slug`: `{slug}`, `title`); the panel writes no title."
    )
}

/// One aside request.
#[derive(Debug, Clone, Copy)]
pub struct AsideRequest<'a> {
    pub key: &'a str,
    pub slug: &'a str,
    pub action: &'a str,
    /// Steer's message; refused empty for steer, refused at all for the others.
    pub text: Option<&'a str>,
}

/// Send the aside: steer through `rpc`, the others as notices through `notify`. `db` is read before, never held across
/// an await.
pub async fn aside(
    db: &Mutex<Db>,
    rpc: &dyn Backend,
    notify: &dyn Notify,
    r: &AsideRequest<'_>,
) -> Result<AsideOut, Error> {
    let (key, slug, action) = (r.key, r.slug, r.action);
    let (subject, main_session) = {
        let db = db.lock().unwrap_or_else(PoisonError::into_inner);
        (record_of(&db, key, slug)?, main_name(&db, key)?)
    };
    let text = r.text.map_or("", str::trim);
    if action == "steer" {
        let Some(session) = subject.session else {
            return Err(Error::refused(format!(
                "{} has no session to steer",
                repr(slug)
            )));
        };
        if text.is_empty() {
            return Err(Error::refused(
                "steer needs --text: what to tell the session",
            ));
        }
        rpc.steer(&session, &steer_body(text), &[]).await?;
        return Ok(AsideOut {
            action: action.to_owned(),
            line: None,
            slug: slug.to_owned(),
            to: session,
        });
    }
    if !text.is_empty() {
        return Err(Error::refused(format!(
            "--text is steer's alone; {action} sends a fixed text"
        )));
    }
    if action == "rename" {
        let Some(session) = subject.session else {
            return Err(Error::refused(format!(
                "{} has no session to rename it",
                repr(slug)
            )));
        };
        let body = rename_body(slug, &subject.title);
        let notice = Notice {
            tag: slug,
            subject: "rename your ticket",
            from: USER_SENDER,
            body: &body,
        };
        tell(notify, &session, &notice).await?;
        return Ok(AsideOut {
            action: action.to_owned(),
            line: None,
            slug: slug.to_owned(),
            to: session,
        });
    }
    let line_subject = aside_subject(action, slug, &subject.title);
    let notice = Notice {
        tag: PANEL_TAG,
        subject: &line_subject,
        from: USER_SENDER,
        body: "",
    };
    tell(notify, &main_session, &notice).await?;
    Ok(AsideOut {
        action: action.to_owned(),
        line: Some(aside_line(action, slug, &subject.title)),
        slug: slug.to_owned(),
        to: main_session,
    })
}
