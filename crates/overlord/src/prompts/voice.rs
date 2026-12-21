//! The Voice: what `overlord voice` (the `voice` tool) prints before a session speaks for the user. Two parts: the
//! fixed rules for acting on someone's behalf, then the user's voice text, the `voice` prompt of Settings → Roles → Voice
//! (their override, else [`DEFAULT`]). The text is read from the database on every call, so an edit shows on the next one.

use overlord_core::{Env, Error};
use overlord_db::Db;
use serde_json::Value;

use crate::vigie::client::Caller;

/// The id of the Voice, the prompt of Settings → Roles → Voice.
pub const PROMPT_ID: &str = "voice";

/// Shown to a user who has not written their own: neutral, short, valid for anyone.
pub const DEFAULT: &str = "\
- Write like a careful person, not a chatbot: plain words, short sentences, no filler or flattery, no emojis.
- Write in the language of the conversation you are answering.
- Match the other person's formality; polite and direct by default.
- Sign off with the user's first name only where the channel calls for a signature.
- Never promise, commit, pay, accept or decline anything the task did not state.
";

/// The rules for acting on someone's behalf, whoever the user is.
pub const RULES: &str = "\
You are about to speak in the user's name. Rules:
- Send only when your task asks you to send. Otherwise hand back a draft and stop.
- Speak as them: \"I\", never \"we\", never about yourself or other sessions, even when a session did the work.
- Never state a fact you did not check: a date, a number, a decision, what someone said. Check it, or leave it out.
- Follow the voice below.";

/// The user's voice text alone (their override, else [`DEFAULT`]): what Overlord pushes to Vigie with a draft request.
pub fn text(db: &Db) -> Result<String, Error> {
    super::effective(db, PROMPT_ID)
}

/// What `overlord voice` prints: [`RULES`], then the user's voice text.
pub fn read(db: &Db) -> Result<String, Error> {
    let text = text(db)?;
    Ok(format!("{RULES}\n\nVoice:\n{}\n", text.trim_end()))
}

/// The marker (a `web_meta` key) that the legacy Voice was settled: carried, or none to carry.
const CARRIED_KEY: &str = "voice.legacy-carried";

/// What one try of [`carry_legacy`] settled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Carry {
    /// The user's text is in the Voice setting: carried now, or already there.
    Carried,
    /// Nothing to carry: no legacy override, or settled by an earlier try.
    NothingToCarry,
    /// Vigie, which held the legacy Voice, is off: tried again at the next start.
    VigieOff,
    /// The legacy text could not be read: tried again.
    Unreadable,
}

fn carried(db: &Db) -> Result<bool, Error> {
    use rusqlite::OptionalExtension as _;
    Ok(db
        .conn()
        .query_row(
            "SELECT 1 FROM web_meta WHERE key = ?",
            [CARRIED_KEY],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

fn mark_carried(db: &Db) -> Result<(), Error> {
    db.conn().execute(
        "INSERT OR REPLACE INTO web_meta (key, value) VALUES (?, '1')",
        [CARRIED_KEY],
    )?;
    Ok(())
}

/// Carries once the Voice an install had before it became a setting of Overlord's (an override saved under Vigie's old
/// `voice` prompt) into the Voice setting as the user's own text, so an upgrade never resets it to the neutral default.
/// A text the user already saved in the setting is never overwritten; a fresh install has no legacy text and keeps
/// [`DEFAULT`]. Settled (marker written) once the legacy text was carried or Vigie said there is none; Vigie off or not
/// answering leaves it for the next try.
pub async fn carry_legacy(env: &Env, open_db: &OpenDb<'_>, now: f64) -> Result<Carry, Error> {
    // A `Db` is not `Send`: each step opens its own and drops it before the request awaits.
    {
        let db = open_db()?;
        if carried(&db)? {
            return Ok(Carry::NothingToCarry);
        }
        if super::store::is_overridden(&db, PROMPT_ID)? {
            mark_carried(&db)?;
            tracing::info!(
                "overlordd: nothing to carry: the Voice setting already holds the user's text"
            );
            return Ok(Carry::Carried);
        }
    }
    if !crate::vigie::config::enabled(env).unwrap_or(false) {
        tracing::info!(
            "overlordd: legacy Voice not carried yet: Vigie is off, tried again at the next start"
        );
        return Ok(Carry::VigieOff);
    }
    let legacy = match crate::vigie::verbs::prompt(env, &Caller::Service, PROMPT_ID).await {
        Ok(prompt) => prompt,
        Err(Error::NotFound(_)) => {
            mark_carried(&open_db()?)?;
            tracing::info!("overlordd: nothing to carry: Vigie has no voice prompt (404)");
            return Ok(Carry::NothingToCarry);
        }
        Err(e) => {
            tracing::info!("overlordd: legacy Voice not read: {}", e.message());
            return Ok(Carry::Unreadable);
        }
    };
    let db = open_db()?;
    let text = legacy
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if legacy.get("overridden").and_then(Value::as_bool) != Some(true) || text.trim().is_empty() {
        mark_carried(&db)?;
        tracing::info!(
            "overlordd: nothing to carry: Vigie's voice is its shipped default, not an override of the user's"
        );
        return Ok(Carry::NothingToCarry);
    }
    // The user may have saved a text while Vigie was being asked: theirs stays.
    if super::store::is_overridden(&db, PROMPT_ID)? {
        tracing::info!(
            "overlordd: legacy Voice not carried: the user saved the Voice while Vigie was asked"
        );
    } else if let Err(e) = super::store::set_override(&db, PROMPT_ID, text, now) {
        tracing::warn!("overlordd: legacy Voice not carried: {}", e.message());
        return Ok(Carry::Unreadable);
    }
    mark_carried(&db)?;
    tracing::info!("overlordd: the Voice carried into Settings → Roles → Voice");
    Ok(Carry::Carried)
}

/// How a step opens the database.
pub type OpenDb<'a> = dyn Fn() -> Result<Db, Error> + Send + Sync + 'a;

/// overlordd's start: [`carry_legacy`] until it is settled, every [`RETRY`] while Vigie does not answer, up to
/// [`ATTEMPTS`] times; a Vigie that is off waits for the next start.
pub async fn carry_legacy_at_boot(
    env: Env,
    open_db: std::sync::Arc<OpenDb<'static>>,
    clock: std::sync::Arc<dyn overlord_core::Clock>,
) {
    for _ in 0..ATTEMPTS {
        match carry_legacy(&env, &*open_db, clock.now()).await {
            Ok(Carry::Unreadable) => tokio::time::sleep(RETRY).await,
            Ok(_) => return,
            Err(e) => {
                tracing::warn!("overlordd: legacy Voice not carried: {}", e.message());
                return;
            }
        }
    }
}

const RETRY: std::time::Duration = std::time::Duration::from_secs(30);
const ATTEMPTS: usize = 20;
