//! Where an edit of a prompt is kept. A part of a session's stack (`Reach::Briefs`: the common prompt, the merge
//! procedure, the roles' prompts) is edited per workspace: its text is the workspace's layer over the shipped part
//! (`swarm::parts`), `overlord prompt set` writing the layer that reads as the text saved (Settings → Roles edits the same
//! layer part by part, through `/api/parts`). Every other prompt (Voice, the
//! task prompts) is host-wide: `prompt_overrides`, one row per prompt the user edited, holding the text that runs instead
//! and the hash of the default it was written against. The shipped default is never written.
//!
//! An override of a ruled prompt the parser refuses, left in `prompt_overrides` by step 87 (it could not read it into a
//! layer), never stops a session's prompt from rendering: the shipped part runs in its place, [`unreadable`] lists it for
//! the host alert that says so (`prompts::unreadable`), and Settings → Roles shows its text above the roles until a save
//! or a revert replaces it.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};
use serde::Serialize;

use super::{DEFS, PromptDef, Reach, def};
use crate::swarm::parts::{
    Kind as PartKind, base_moved, effective_doc, effective_prose, last_set, layer_for, load_layer,
    prose_layer_for, repo_part, save_layer,
};
use crate::swarm::rules::digest;
use crate::swarm::stack::{PartChange, check_part_change};
use overlord_core::prompt_doc::{PromptDoc, RuleCount};
use overlord_core::prompt_layer::Layer;

/// Whether a prompt runs its shipped default or the user's override.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Default,
    Overridden,
}

/// One prompt as Settings and `overlord prompt` show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptState {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub kind: super::Kind,
    pub state: State,
    /// The text Settings edits: the override (even one the parser refuses), else the default.
    pub text: String,
    /// The shipped default, as this release has it.
    pub default: String,
    /// An override written against an older default than this release ships.
    pub default_changed: bool,
    /// Whole seconds, as the settings rows count them.
    pub set_ts: Option<i64>,
    pub reach: super::Reach,
    /// A ruled prompt's rule count, read from `text`; none for any other prompt, or a text that does not read.
    pub rules: Option<RuleCount>,
    /// Why the parser refuses the override, its line included: the shipped default runs until it is fixed or reset.
    pub unreadable: Option<String>,
    pub placeholders: Vec<PlaceholderOut>,
    /// The workspace's words a template may also read (`t_main_session`, `a_ticket`, …).
    pub words: Vec<String>,
    pub required: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlaceholderOut {
    pub name: String,
    pub what: String,
}

struct Stored {
    text: String,
    default_sha: String,
    set_ts: i64,
}

fn stored(db: &Db, id: &str) -> Result<Option<Stored>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT text, default_sha, CAST(set_ts AS INTEGER) FROM prompt_overrides WHERE id=?",
            [id],
            |r| {
                Ok(Stored {
                    text: r.get(0)?,
                    default_sha: r.get(1)?,
                    set_ts: r.get(2)?,
                })
            },
        )
        .optional()?)
}

/// Whether the user saved their own text for prompt `id`.
pub fn is_overridden(db: &Db, id: &str) -> Result<bool, Error> {
    Ok(stored(db, id)?.is_some())
}

/// Why the parser refuses `text` as prompt `definition`: none for a text that reads, or a prompt that is no ruled one.
fn refusal(definition: &PromptDef, text: &str) -> Option<String> {
    if !definition.ruled {
        return None;
    }
    PromptDoc::parse(text).err().map(|e| e.to_string())
}

/// What runs for prompt `id`, a prompt read at each use (not a part of a session's stack, which is per workspace:
/// `swarm::parts`): the user's override, else the shipped default.
pub fn effective(db: &Db, id: &str) -> Result<String, Error> {
    let definition = def(id)?;
    if definition.reach == Reach::Briefs {
        return Err(Error::internal(format!(
            "prompt {id} is a part of a session's stack: each workspace reads its own (`swarm::parts`)"
        )));
    }
    Ok(match stored(db, id)? {
        Some(saved) if refusal(definition, &saved.text).is_none() => saved.text,
        _ => definition.default.to_owned(),
    })
}

/// An override the parser refuses, in place of which the shipped default runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable {
    pub id: &'static str,
    pub title: &'static str,
    /// The refusal, its line included.
    pub error: String,
}

/// Every override the parser refuses, in the order Settings lists the prompts.
pub fn unreadable(db: &Db) -> Result<Vec<Unreadable>, Error> {
    let mut out = Vec::new();
    for definition in DEFS.iter().filter(|definition| definition.ruled) {
        if let Some(error) =
            stored(db, definition.id)?.and_then(|saved| refusal(definition, &saved.text))
        {
            out.push(Unreadable {
                id: definition.id,
                title: definition.title,
                error,
            });
        }
    }
    Ok(out)
}

/// One prompt's state, as workspace `key` has it.
pub fn state_of(db: &Db, key: &str, id: &str) -> Result<PromptState, Error> {
    let definition = def(id)?;
    let saved = stored(db, id)?;
    let (state, text, set_ts, default_changed, unreadable) = if definition.reach == Reach::Briefs {
        let part =
            repo_part(id).ok_or_else(|| Error::internal(format!("prompt {id} is no part")))?;
        let layer = load_layer(db, key, id)?;
        match saved.and_then(|saved| refusal(definition, &saved.text).map(|e| (saved, e))) {
            Some((saved, error)) => (
                State::Overridden,
                saved.text,
                Some(saved.set_ts),
                saved.default_sha != digest(definition.default),
                Some(error),
            ),
            None if layer.is_empty() => (
                State::Default,
                definition.default.to_owned(),
                None,
                false,
                None,
            ),
            None => (
                State::Overridden,
                match part.kind {
                    PartKind::Ruled => effective_doc(db, key, &part)?.to_toml()?,
                    PartKind::Prose => effective_prose(db, key, &part)?,
                },
                last_set(&layer).map(whole_seconds),
                base_moved(&part, &layer)?,
                None,
            ),
        }
    } else {
        let default_changed = saved
            .as_ref()
            .is_some_and(|saved| saved.default_sha != digest(definition.default));
        let state = if saved.is_some() {
            State::Overridden
        } else {
            State::Default
        };
        let set_ts = saved.as_ref().map(|saved| saved.set_ts);
        let text = saved.map_or_else(|| definition.default.to_owned(), |saved| saved.text);
        let unreadable = refusal(definition, &text);
        (state, text, set_ts, default_changed, unreadable)
    };
    Ok(PromptState {
        id: definition.id.to_owned(),
        title: definition.title.to_owned(),
        summary: definition.summary.to_owned(),
        kind: definition.kind,
        state,
        default_changed,
        set_ts,
        rules: definition.rule_count(&text),
        unreadable,
        text,
        default: definition.default.to_owned(),
        reach: definition.reach,
        placeholders: definition
            .placeholders
            .iter()
            .map(|p| PlaceholderOut {
                name: p.name.to_owned(),
                what: p.what.to_owned(),
            })
            .collect(),
        words: definition.words_list(),
        required: definition
            .required
            .iter()
            .map(|n| (*n).to_owned())
            .collect(),
    })
}

/// A time stored as REAL, in whole seconds as the overrides' `CAST(set_ts AS INTEGER)` reads it.
#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "seconds since 1970 fit an i64; the fraction is dropped as SQLite's CAST drops it"
)]
fn whole_seconds(ts: f64) -> i64 {
    ts as i64
}

/// Every prompt as workspace `key` has it, in the order Settings lists them.
pub fn list(db: &Db, key: &str) -> Result<Vec<PromptState>, Error> {
    DEFS.iter()
        .map(|definition| state_of(db, key, definition.id))
        .collect()
}

/// Who saves a prompt's text: `overlord prompt set|unset` are the user's alone.
const BY_USER: &str = "user";

/// Set prompt `id` to `text`, after `check`: for a part of a session's stack, workspace `key`'s layer that reads as
/// `text` (refused when it would break the stack of a role reading the part), replacing an override step 87 left; for
/// any other prompt, the host's override. Text equal to the default is no edit: it reverts. Answers the prompt's state.
pub fn set(db: &Db, key: &str, id: &str, text: &str, now: f64) -> Result<PromptState, Error> {
    let definition = def(id)?;
    definition.check(text)?;
    if definition.reach == Reach::Briefs {
        let part =
            repo_part(id).ok_or_else(|| Error::internal(format!("prompt {id} is no part")))?;
        let old = load_layer(db, key, id)?;
        let layer = match part.kind {
            PartKind::Ruled => {
                let doc = PromptDoc::parse(text)?;
                check_part_change(db, key, id, PartChange::Ruled(&doc))?;
                layer_for(&part, &old, &doc, now)?
            }
            PartKind::Prose => {
                check_part_change(db, key, id, PartChange::Prose(text))?;
                prose_layer_for(&part, &old, text, now)
            }
        };
        if layer != old {
            save_layer(db, key, id, &layer, BY_USER, None, now)?;
        }
        db.conn()
            .execute("DELETE FROM prompt_overrides WHERE id=?", [id])?;
    } else {
        set_override(db, id, text, now)?;
    }
    state_of(db, key, id)
}

/// Override prompt `id`, a prompt read at each use, with `text` for the whole host, after `check`; text equal to the
/// default deletes the override.
pub fn set_override(db: &Db, id: &str, text: &str, now: f64) -> Result<(), Error> {
    let definition = def(id)?;
    if definition.reach == Reach::Briefs {
        return Err(Error::internal(format!(
            "prompt {id} is a part of a session's stack: each workspace sets its own (`prompts::set`)"
        )));
    }
    definition.check(text)?;
    if text == definition.default {
        db.conn()
            .execute("DELETE FROM prompt_overrides WHERE id=?", [id])?;
    } else {
        db.conn().execute(
            "INSERT INTO prompt_overrides (id, text, default_sha, set_ts) VALUES (?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET text=excluded.text, default_sha=excluded.default_sha, set_ts=excluded.set_ts",
            params![id, text, digest(definition.default), now],
        )?;
    }
    Ok(())
}

/// Revert prompt `id` to its shipped default: workspace `key`'s layer over a part of a session's stack is emptied (a
/// revision, so its history keeps what it was) and an override step 87 left goes; any other prompt's override is
/// deleted. Whether there was an edit.
pub fn unset(db: &Db, key: &str, id: &str, now: f64) -> Result<bool, Error> {
    let definition = def(id)?;
    let mut had = false;
    if definition.reach == Reach::Briefs && !load_layer(db, key, id)?.is_empty() {
        save_layer(
            db,
            key,
            id,
            &Layer::default(),
            BY_USER,
            Some("reset to shipped"),
            now,
        )?;
        had = true;
    }
    let deleted = db
        .conn()
        .execute("DELETE FROM prompt_overrides WHERE id=?", [id])?
        > 0;
    Ok(had || deleted)
}
