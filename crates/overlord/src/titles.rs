//! The chat navigator's titles: a few words per message, written once by a model and kept in `chat_titles`.
//!
//! The web asks for the titles of the messages its navigator lists (`POST /sessions/{id}/titles`). Each message is keyed
//! by the SHA-256 of its entry key and its text, so the same message is titled once whatever chat shows it, and an
//! edited text is a new message. What the table holds answers at once; what it lacks is titled in the background, a
//! batch of [`BATCH`] messages per model call, and read on the web's next ask. A batch that fails is not asked again
//! for [`RETRY_AFTER`]: the navigator keeps its own heuristic title meanwhile, so a failure costs nothing but the call.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use overlord_core::json::{js_trim, slice_utf16};
use overlord_core::template::{TemplateValue, Values, render};
use overlord_core::{Env, Error};
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tokio::sync::Semaphore;

use crate::config::stored::{TITLES_ENABLED, TITLES_MODEL, TITLES_MODEL_DEFAULT};
use crate::model::{OneShot, json_reply, model_failed};
use crate::prompts;
use crate::store::stored::{stored_choice, stored_text};

/// The prompt a batch renders.
pub const PROMPT: &str = "chat-titles";
/// The longest title kept, in characters; a longer answer is cut on a word.
pub const TITLE_MAX: usize = 48;
/// Messages per model call.
pub const BATCH: usize = 25;
/// The most of one message's text the model reads (UTF-16 units): a title needs the start.
pub const TEXT_MAX: usize = 600;
/// How long one call may take.
pub const MODEL_TIMEOUT: Duration = Duration::from_secs(90);
/// How long a message whose batch failed waits before it is asked again, in seconds.
pub const RETRY_AFTER: f64 = 600.0;
/// Batches running at once, across every chat.
const RUNNING_MAX: usize = 2;

/// Who wrote a message, as the prompt says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    User,
    Session,
}

impl Who {
    fn as_str(self) -> &'static str {
        match self {
            Who::User => "user",
            Who::Session => "agent",
        }
    }
}

/// One message to title: its entry key (what the web names it by), who wrote it and its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub key: String,
    pub who: Who,
    pub text: String,
}

impl Wanted {
    /// The row's key: SHA-256 of the entry key and the text, hex.
    pub fn hash(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.key.as_bytes());
        h.update([0]);
        h.update(self.text.as_bytes());
        h.finalize()
            .iter()
            .fold(String::with_capacity(64), |mut s, b| {
                use std::fmt::Write as _;
                let _ = write!(s, "{b:02x}");
                s
            })
    }
}

/// Whether the workspace titles its chats with a model (`navigator.titles`, on by default).
pub fn enabled(db: &Db, key: &str) -> Result<bool, Error> {
    Ok(stored_choice(db, key, TITLES_ENABLED, &["on", "off"], "on")? == "on")
}

/// The model the row names, else the cheap default.
pub fn model_of(db: &Db, key: &str) -> Result<String, Error> {
    let stored = stored_text(db, key, TITLES_MODEL, TITLES_MODEL_DEFAULT)?;
    Ok(if stored.is_empty() {
        TITLES_MODEL_DEFAULT.to_owned()
    } else {
        stored
    })
}

/// The titles the table holds for `wanted`, by entry key.
pub fn titled(db: &Db, wanted: &[Wanted]) -> Result<BTreeMap<String, String>, Error> {
    let conn = db.conn();
    let mut stmt = conn.prepare_cached("SELECT title FROM chat_titles WHERE hash = ?")?;
    let mut out = BTreeMap::new();
    for w in wanted {
        let title: Option<String> = stmt.query_row([w.hash()], |r| r.get(0)).optional()?;
        if let Some(title) = title {
            out.insert(w.key.clone(), title);
        }
    }
    Ok(out)
}

/// Keep one title; a row already there stays as it is.
pub fn record(db: &Db, hash: &str, title: &str, model: &str, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "INSERT OR IGNORE INTO chat_titles (hash, title, model, created_ts) VALUES (?, ?, ?, ?)",
        rusqlite::params![hash, title, model, now],
    )?;
    Ok(())
}

/// A title as kept: one line, no surrounding quotes or ending stop, at most [`TITLE_MAX`] characters cut on a word
/// with `…`; `None` when nothing is left.
pub fn clean(raw: &str) -> Option<String> {
    let line: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let line = js_trim(&line)
        .trim_matches(|c| matches!(c, '"' | '\'' | '`' | '“' | '”' | '«' | '»'))
        .trim_end_matches(['.', ';', ':', ','])
        .trim();
    if line.is_empty() {
        return None;
    }
    if line.chars().count() <= TITLE_MAX {
        return Some(line.to_owned());
    }
    let head: String = line.chars().take(TITLE_MAX - 1).collect();
    let cut = head
        .rfind(' ')
        .filter(|at| *at > TITLE_MAX / 2)
        .map_or(head.as_str(), |at| &head[..at]);
    Some(format!(
        "{}…",
        cut.trim_end_matches([' ', ',', ':', ';', '-', '('])
    ))
}

/// `template` filled with `batch`, its messages numbered from 1 in order.
pub fn prompt(
    template: &str,
    batch: &[Wanted],
    nonce_given: Option<&str>,
) -> Result<String, Error> {
    let nonce = nonce_given.map_or_else(|| crate::swarm::names::random_hex(6), str::to_owned);
    let lines: Vec<String> = batch
        .iter()
        .enumerate()
        .map(|(i, w)| {
            json!({ "id": (i + 1).to_string(), "who": w.who.as_str(), "text": slice_utf16(&w.text, TEXT_MAX) })
                .to_string()
        })
        .collect();
    let values: Values = [
        ("OPEN", format!("<<<MESSAGES-{nonce}")),
        ("CLOSE", format!("MESSAGES-{nonce}>>>")),
        ("TITLE_MAX", TITLE_MAX.to_string()),
        ("MESSAGES", lines.join("\n")),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), TemplateValue::Text(v)))
    .collect();
    render(template, &values, "the Chat navigator titles prompt")
}

/// The titles a reply gives, by position in the batch (0-based); an id it skips or a title that cleans to nothing is
/// left out.
pub fn parse_reply(stdout: &str, size: usize) -> Result<BTreeMap<usize, String>, Error> {
    let value = json_reply(stdout)?;
    let Value::Object(map) = value else {
        return Err(model_failed(
            "the model did not answer a JSON object".to_owned(),
        ));
    };
    Ok(map
        .iter()
        .filter_map(|(id, title)| {
            let at = id.trim().parse::<usize>().ok()?.checked_sub(1)?;
            (at < size).then_some(())?;
            Some((at, clean(title.as_str()?)?))
        })
        .collect())
}

#[derive(Debug, Default)]
struct State {
    /// Hashes a batch is titling now.
    running: HashSet<String>,
    /// Hashes whose batch failed, and until when they are not asked again.
    failed: HashMap<String, f64>,
    /// Batches ended (titled or failed) per `(workspace, session)`: the change stream's `titles:<session>` fingerprint.
    generations: HashMap<(String, String), u64>,
}

/// What titles messages in the background: the model call and which messages are on their way. Cloned handles share
/// one state.
#[derive(Clone)]
pub struct Titler {
    model: Arc<dyn OneShot>,
    env: Env,
    clock: Arc<dyn overlord_core::Clock>,
    state: Arc<Mutex<State>>,
    slots: Arc<Semaphore>,
}

impl std::fmt::Debug for Titler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Titler").finish_non_exhaustive()
    }
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Titler {
    pub fn new(model: Arc<dyn OneShot>, env: Env, clock: Arc<dyn overlord_core::Clock>) -> Titler {
        Titler {
            model,
            env,
            clock,
            state: Arc::new(Mutex::new(State::default())),
            slots: Arc::new(Semaphore::new(RUNNING_MAX)),
        }
    }

    /// Start titling `missing` (messages the table lacks) of `session` in workspace `key`, but those already on their
    /// way and those still waiting out a failure. Answers how many of `missing` are on their way now, these included:
    /// the web asks again when the session's generation ([`Titler::generation`]) moves.
    pub fn want(
        &self,
        db: &Arc<Mutex<Db>>,
        key: &str,
        session: &str,
        missing: Vec<Wanted>,
    ) -> usize {
        let now = self.clock.now();
        let mut fresh = Vec::new();
        let mut pending = 0;
        {
            let mut state = locked(&self.state);
            state.failed.retain(|_, until| *until > now);
            for w in missing {
                let hash = w.hash();
                if state.running.contains(&hash) {
                    pending += 1;
                } else if !state.failed.contains_key(&hash) {
                    state.running.insert(hash);
                    pending += 1;
                    fresh.push(w);
                }
            }
        }
        for batch in fresh.chunks(BATCH) {
            let me = self.clone();
            let db = Arc::clone(db);
            let key = key.to_owned();
            let session = session.to_owned();
            let batch = batch.to_vec();
            tokio::spawn(async move { me.title(&db, &key, &session, batch).await });
        }
        pending
    }

    /// One batch: the call, the rows, the batch off the running set whatever happened, and the session's generation
    /// moved once the rows are in.
    async fn title(&self, db: &Arc<Mutex<Db>>, key: &str, session: &str, batch: Vec<Wanted>) {
        let Ok(_slot) = self.slots.acquire().await else {
            return;
        };
        let titled = self.run_batch(db, key, &batch).await;
        let now = self.clock.now();
        let mut state = locked(&self.state);
        let done = match titled {
            Ok(done) => done,
            Err(e) => {
                tracing::info!(
                    "navigator: {} titles not written: {}",
                    batch.len(),
                    e.message()
                );
                HashSet::new()
            }
        };
        for (at, w) in batch.iter().enumerate() {
            let hash = w.hash();
            state.running.remove(&hash);
            if !done.contains(&at) {
                state.failed.insert(hash, now + RETRY_AFTER);
            }
        }
        *state
            .generations
            .entry((key.to_owned(), session.to_owned()))
            .or_default() += 1;
    }

    /// The model's titles for `batch`, kept; answers the positions it titled.
    async fn run_batch(
        &self,
        db: &Arc<Mutex<Db>>,
        key: &str,
        batch: &[Wanted],
    ) -> Result<HashSet<usize>, Error> {
        let (model, template) = {
            let db = locked(db);
            (model_of(&db, key)?, prompts::effective(&db, PROMPT)?)
        };
        let text = prompt(&template, batch, None)?;
        let stdout = self
            .model
            .complete(&model, &text, MODEL_TIMEOUT, &self.env)
            .await?;
        let titles = parse_reply(&stdout, batch.len())?;
        let now = self.clock.now();
        let db = locked(db);
        for (at, title) in &titles {
            if let Some(w) = batch.get(*at) {
                record(&db, &w.hash(), title, &model, now)?;
            }
        }
        Ok(titles.into_keys().collect())
    }

    /// Whether nothing is being titled (tests wait on it).
    pub fn idle(&self) -> bool {
        locked(&self.state).running.is_empty()
    }

    /// Forgets the generations of workspace `key`'s sessions that are not among `live`: a session that left the
    /// roster keeps no entry, and one that comes back counts from zero.
    pub fn retain_sessions<'a>(&self, key: &str, live: impl IntoIterator<Item = &'a str>) {
        let live: HashSet<&str> = live.into_iter().collect();
        locked(&self.state)
            .generations
            .retain(|(workspace, session), _| workspace != key || live.contains(session.as_str()));
    }

    /// How many batches of `session` in workspace `key` have ended: the change stream's `titles:<session>`
    /// fingerprint, which moves each time that session's titles land or fail.
    pub fn generation(&self, key: &str, session: &str) -> u64 {
        locked(&self.state)
            .generations
            .get(&(key.to_owned(), session.to_owned()))
            .copied()
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;

    fn wanted(key: &str, text: &str) -> Wanted {
        Wanted {
            key: key.to_owned(),
            who: Who::User,
            text: text.to_owned(),
        }
    }

    #[test]
    fn a_hash_changes_with_the_key_and_the_text() {
        let a = wanted("user:1", "hello");
        assert_eq!(a.hash().len(), 64);
        assert_ne!(a.hash(), wanted("user:2", "hello").hash());
        assert_ne!(a.hash(), wanted("user:1", "hello!").hash());
        // The separator keeps `ab|c` apart from `a|bc`.
        assert_ne!(wanted("ab", "c").hash(), wanted("a", "bc").hash());
    }

    #[test]
    fn a_title_is_one_line_unquoted_and_cut_on_a_word() {
        assert_eq!(
            clean("  \"PR #747 merged.\"\n").as_deref(),
            Some("PR #747 merged")
        );
        assert_eq!(
            clean("Can the TOC\nwork on mobile?").as_deref(),
            Some("Can the TOC work on mobile?")
        );
        assert_eq!(clean(" ... "), None);
        let long = "Approve the chat navigator plan with model written titles and a minimap";
        let cut = clean(long).unwrap();
        assert!(cut.chars().count() <= TITLE_MAX, "{cut}");
        assert_eq!(cut, "Approve the chat navigator plan with model…");
    }

    #[test]
    fn a_reply_maps_ids_to_positions_and_drops_the_rest() {
        let got = parse_reply(
            "```json\n{\"1\": \"First\", \"3\": \"Third\", \"9\": \"Nope\", \"x\": \"No\", \"2\": \"\"}\n```",
            3,
        )
        .unwrap();
        assert_eq!(
            got.into_iter().collect::<Vec<_>>(),
            vec![(0, "First".to_owned()), (2, "Third".to_owned())]
        );
        assert!(parse_reply("[\"First\"]", 1).is_err());
    }

    #[test]
    fn the_prompt_numbers_the_batch_and_cuts_long_texts() {
        let long = "x".repeat(TEXT_MAX + 50);
        let text = prompt(
            "{{ OPEN }}\n{{ MESSAGES }}\n{{ CLOSE }} {{ TITLE_MAX }}",
            &[
                wanted("a", "Hi"),
                Wanted {
                    who: Who::Session,
                    ..wanted("b", &long)
                },
            ],
            Some("n0"),
        )
        .unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "<<<MESSAGES-n0");
        assert_eq!(lines[1], r#"{"id":"1","who":"user","text":"Hi"}"#);
        assert!(lines[2].starts_with(r#"{"id":"2","who":"agent","text":"xxx"#));
        assert!(lines[2].contains(&"x".repeat(TEXT_MAX)));
        assert!(!lines[2].contains(&"x".repeat(TEXT_MAX + 1)));
        assert_eq!(lines[3], "MESSAGES-n0>>> 48");
    }
}
