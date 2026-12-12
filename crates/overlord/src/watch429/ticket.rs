//! One debugger ticket per 429 episode, on the model the user ordered for it, with the in-repo
//! brief (`ticket.md`) rendered from the episode. The ticket goes out as any dispatch does; what the main session would
//! hear of it is a quiet kind, logged and never sent (the ticket itself is on her table). Nothing here reaches the user.
//!
//! The light ticket model has no session roles: TS's debugger is a session spawned on [`MODEL`], and an idle one already
//! on it is reused; a ticket is open until its `closed_ts`.

use overlord_core::Error;
use overlord_core::state::iso_millis;
use overlord_core::template::{Values, render};
use overlord_db::Db;
use rusqlite::OptionalExtension as _;

use super::episodes::{Episode, settle};
use super::sources::{Kind, SOURCES};
use crate::notice::{Notice, OVERLORD};
use crate::rpc::backend::BoxFuture;
use crate::swarm::models::Catalog;
use crate::swarm::models::validate_model;
use crate::vocab::{Vocabulary, brief_terms, vocabulary};

/// The user's order for these investigations, never the workspace default.
pub const MODEL: &str = "mimic/auto";
pub const SLUG_PREFIX: &str = "anthropic-429-";

const TEMPLATE: &str = include_str!("ticket.md");

/// Whether the mimic source is unavailable, and why.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MacState {
    pub unavailable: bool,
    pub why: String,
}

/// The episode's account: its key after `<kind>|`.
fn account_of(e: &Episode) -> &str {
    e.key.split_once('|').map_or(e.key.as_str(), |(_, a)| a)
}

/// Who the episode is about, in words: the login when known, else the key, else the endpoint.
pub fn account_words(e: &Episode) -> String {
    let account = account_of(e);
    if let Some(email) = &e.email {
        return if account == "unattributed" {
            email.clone()
        } else {
            format!("{email} ({account})")
        };
    }
    if account != "unattributed" {
        return account.to_owned();
    }
    match e.kind {
        Kind::Usage => "the usage endpoint (no account named)".to_owned(),
        Kind::Inference => "an unnamed account".to_owned(),
    }
}

/// The counts as words: `session 2, mimic-request 459`, sources with none left out; "none from current sources" when every count is 0.
pub fn count_words(e: &Episode) -> String {
    let words = SOURCES
        .iter()
        .filter(|s| e.count(**s) > 0)
        .map(|s| format!("{} {}", s.as_str(), e.count(*s)))
        .collect::<Vec<_>>()
        .join(", ");
    if words.is_empty() {
        "none from current sources".to_owned()
    } else {
        words
    }
}

/// A dispatch body must carry no template placeholder: a log line's braces are broken up.
pub(crate) fn plain(text: &str) -> String {
    text.replace("{{", "{ {")
        .replace("}}", "} }")
        .replace("{%", "{ %")
        .replace("{#", "{ #")
}

pub fn ticket_body(e: &Episode, mac: &MacState, vocab: &Vocabulary) -> Result<String, Error> {
    let mut values: Values = brief_terms(vocab)
        .into_iter()
        .map(|(k, v)| (k, v.into()))
        .collect();
    values.insert("account".to_owned(), plain(&account_words(e)).into());
    values.insert("counts".to_owned(), count_words(e).into());
    values.insert("first".to_owned(), iso_millis(e.first_ts)?.into());
    values.insert("kind".to_owned(), e.kind.as_str().into());
    values.insert(
        "kind_words".to_owned(),
        match e.kind {
            Kind::Usage => "Anthropic's usage endpoint",
            Kind::Inference => "an inference request",
        }
        .into(),
    );
    values.insert("last".to_owned(), iso_millis(e.last_ts)?.into());
    values.insert("mac_unavailable".to_owned(), mac.unavailable.into());
    values.insert("mac_why".to_owned(), plain(&mac.why).into());
    values.insert(
        "samples".to_owned(),
        e.samples
            .iter()
            .map(|s| format!("- {}", plain(s)))
            .collect::<Vec<_>>()
            .join("\n")
            .into(),
    );
    render(TEMPLATE, &values, "the anthropic 429 ticket body")
}

/// A short summary for the main session and for a mail into an open ticket.
pub fn summary(e: &Episode) -> Result<String, Error> {
    let mut lines = vec![
        format!(
            "Anthropic 429 episode on {}: {}, {} → {}.",
            account_words(e),
            e.kind.as_str(),
            iso_millis(e.first_ts)?,
            iso_millis(e.last_ts)?
        ),
        format!("Sightings: {}.", count_words(e)),
        String::new(),
    ];
    let skip = e.samples.len().saturating_sub(5);
    lines.extend(e.samples.iter().skip(skip).map(|s| format!("- {s}")));
    Ok(lines.join("\n"))
}

/// A 429 ticket not closed yet: where a later episode is mailed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenTicket {
    pub slug: String,
    pub session: Option<String>,
}

/// The newest 429 ticket not closed, or none.
pub fn open_ticket(db: &Db, workspace: &str) -> Result<Option<OpenTicket>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT slug, session FROM subjects WHERE workspace=? AND slug LIKE ? AND closed_ts IS NULL
             ORDER BY created_ts DESC LIMIT 1",
            [workspace, &format!("{SLUG_PREFIX}%")],
            |r| {
                Ok(OpenTicket {
                    slug: r.get(0)?,
                    session: r.get(1)?,
                })
            },
        )
        .optional()?)
}

/// What a 429 ticket's dispatch sends: to a fresh session the dispatch spawns on `model`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicketDispatch {
    pub model: String,
    pub slug: String,
    pub title: String,
    pub body: String,
}

/// What the watch asks of the swarm: the agent's enabled catalog, a ticket's dispatch checked, a ticket dispatched. The
/// real one is `pass::SwarmHost` (`set_model`'s live catalog, `validate_dispatch`, `dispatch`).
pub trait WatchHost: Send + Sync + std::fmt::Debug {
    fn catalog(&self) -> BoxFuture<'_, Catalog>;
    /// The refusal the dispatch of `d` would meet before it spawns anything (a workspace that names no repository).
    fn check(&self, key: &str, d: &TicketDispatch) -> Result<(), Error>;
    /// Dispatch `d` to a session it spawns on `d.model`; that session's name. A failed dispatch leaves no session.
    fn dispatch<'a>(&'a self, key: &'a str, d: &'a TicketDispatch) -> BoxFuture<'a, String>;
}

/// The ticket's slug: the minute, then the account in eight characters. A mimic account is `mimic:<key>`; an episode
/// stored before mimic was the only source may still be `<accountId>|<orgId>`, whose short form takes four of each.
pub fn slug_of(e: &Episode, now: f64) -> Result<String, Error> {
    let iso = iso_millis(now)?;
    let stamp = iso
        .get(..16)
        .unwrap_or(&iso)
        .replace(['-', ':'], "")
        .replacen('T', "-", 1);
    let account = account_of(e);
    let alnum = |part: &str, n: usize| -> String {
        part.chars()
            .filter(char::is_ascii_alphanumeric)
            .take(n)
            .collect::<String>()
            .to_lowercase()
    };
    let short = if let Some(rest) = account.strip_prefix("mimic:") {
        alnum(rest.strip_prefix("acct-").unwrap_or(rest), 8)
    } else if account == "unattributed" {
        e.kind.as_str().to_owned()
    } else {
        let mut parts = account.split('|');
        let id = parts.next().unwrap_or("");
        let org = parts.next().unwrap_or("");
        format!("{}{}", alnum(id, 4), alnum(org, 4))
    };
    let short = if short.is_empty() {
        e.kind.as_str().to_owned()
    } else {
        short
    };
    Ok(format!("{SLUG_PREFIX}{stamp}-{short}"))
}

/// What a launch reads and acts through.
#[derive(Debug, Clone, Copy)]
pub struct LaunchDeps<'a> {
    pub db: &'a std::sync::Mutex<Db>,
    pub key: &'a str,
    /// Epoch seconds.
    pub now: f64,
    pub host: &'a dyn WatchHost,
}

fn lock(db: &std::sync::Mutex<Db>) -> std::sync::MutexGuard<'_, Db> {
    db.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What overlord would tell the workspace's main session of an episode: a quiet kind, logged and never sent; the
/// episode settles as if told.
pub(crate) fn tell_main(key: &str, tag: &str, subject: &str, body: &str) {
    let notice = Notice {
        tag,
        subject,
        from: OVERLORD,
        body,
    };
    tracing::info!(
        "overlordd: anthropic429 {key}: main session not told (quiet): {}",
        notice.text()
    );
}

/// The episode's ticket: the dispatch checked, the model checked against the agent's catalog, the ticket dispatched to
/// a session spawned on it, and the episode settled (the main session's notice logged, quiet). Returns the slug. An
/// error leaves the episode pending, and nothing spawned: the dispatch is checked before the catalog read (an `omp`
/// process) and the spawn (an agent), so a refusal that holds every minute (a workspace with no repository) costs
/// neither.
pub async fn launch(deps: &LaunchDeps<'_>, e: &Episode, mac: &MacState) -> Result<String, Error> {
    let slug = slug_of(e, deps.now)?;
    let body = {
        let db = lock(deps.db);
        ticket_body(e, mac, &vocabulary(&db, deps.key)?)?
    };
    let ticket = TicketDispatch {
        model: MODEL.to_owned(),
        body,
        slug: slug.clone(),
        title: format!("Why Anthropic refused {} with 429", account_words(e)),
    };
    deps.host.check(deps.key, &ticket)?;
    validate_model(MODEL, &deps.host.catalog().await?)?;
    let to = deps.host.dispatch(deps.key, &ticket).await?;
    settle(&lock(deps.db), e.id, &slug, deps.now)?;
    tell_main(
        deps.key,
        &slug,
        &format!("Anthropic 429 on {}", account_words(e)),
        &format!(
            "{}\n\nTicket `{slug}` dispatched to {to} ({MODEL}).",
            summary(e)?
        ),
    );
    Ok(slug)
}
