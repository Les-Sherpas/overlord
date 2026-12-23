//! overlordd's provider fallback. A session whose turn ended on a provider refusal, a content
//! filter, an overload the agent gave up retrying, a spend/quota limit, a key or server error, a stream stall or a
//! DNS/network failure sits idle until someone moves it. This pass moves it to the workspace's `model.fallback`
//! through set-model and tells it to go on (a session restored from its file does not resume a turn that ended on an
//! error). What it did is logged for the main session, never sent: a quiet kind, it would start her turn for nothing she
//! acts on. The agent's own retries come first: only a turn that ended on the error, its pane `idle` or `blocked`, counts.
//!
//! The move is temporary, never a model change: `store::overrides` records it against the session and the ticket it
//! holds, `set_model` switches the session without touching the row's model, and the pass takes the session back to its own
//! model when that ticket ends (closed, deleted, reassigned, or another is now its head), when it has no ticket and
//! the turn it covered finishes, or when a person sets a model by hand. A session with no ticket falls back for the
//! turn it resumes, and goes back when that turn ends.
//!
//! Each refused entry is moved at most once, and a session refused on the fallback itself is never moved again (logged
//! instead). The override outlives an overlordd restart, and the `model_change` set-model writes after the
//! refused entry keeps the restart from moving it twice all the same.
//!
//! Light ticket model: a session's ticket is its head ticket (TS: its latest `assigned` subject), and the way back
//! logged for the main session is always `session set-model`, which takes any session name (the per-role `set-model`
//! verbs are cut).

use overlord_core::json::{js_string, slice_utf16};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};

use overlord_core::state::iso;
use overlord_core::{Env, Error};
use overlord_db::Db;
use regex::Regex;
use serde_json::{Map, Value};

use super::Swarm;
use super::hung::{PaneReader, agent_pane, session_file_now};
use super::models::{check_launch_choice, check_launch_selector, override_back};
use super::set_model::{CatalogSource, LiveCatalog, SetModelOptions, lock_model, set_model_held};
use crate::config::stored::{FALLBACK_DEFAULT, FALLBACK_OFF, FALLBACK_SETTING};
use crate::daemon::boot::Pass;
use crate::future::BoxFuture;
use crate::locks::lock;
use crate::notice::{Notice, Notify, OVERLORD, tell};
use crate::profile::Profile;
use crate::role_models::RoleLaunch;
use crate::session_files::entry::{Entry, as_entry, entry_ts, message_of, object_of, tail_lines};
use crate::session_files::session::SessionModel;
use crate::session_host::{SessionPane, pane_session};
use crate::store::overrides::{ModelOverride, drop_override, move_under_override, override_of};
use crate::store::sessions;
use crate::store::sessions::main_name;
use crate::store::sessions::{
    ListOptions, RecordedModel, list_sessions, recorded_model, standing_sessions,
};
use crate::store::stored::{ModelValue, model_value_of};
use crate::store::tickets::open_of_session;
use crate::store::workspaces::workspace_keys;

/// A refusal older than this is left alone: a person has seen it by now, or overlordd was down.
pub const FRESH_SECONDS: f64 = 3600.0;

/// How much of a refusal's first line, in UTF-16 units, a [`Refusal`] keeps as its message.
const FALLBACK_MESSAGE_UTF16: usize = 200;

/// The model the workspace falls back to, or none when `model.fallback` is `off`.
pub(crate) fn fallback_model(db: &Db, key: &str) -> Result<Option<ModelValue>, Error> {
    if let Some(mut row) = model_value_of(db, key, FALLBACK_SETTING)? {
        let value = row.value.trim();
        if value == FALLBACK_OFF {
            return Ok(None);
        }
        if !value.is_empty() {
            if value.len() != row.value.len() {
                let start = row.value.len() - row.value.trim_start().len();
                let end = start + value.len();
                row.value.truncate(end);
                row.value.replace_range(..start, "");
            }
            return Ok(Some(row));
        }
    }
    Ok(Some(ModelValue {
        value: FALLBACK_DEFAULT.to_owned(),
        choice: None,
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusalKind {
    Refusal,
    ContentFilter,
    Overloaded,
    Quota,
    Server,
    StreamStall,
    Network,
    NoApiKey,
}

impl RefusalKind {
    pub const fn name(self) -> &'static str {
        match self {
            RefusalKind::Refusal => "refusal",
            RefusalKind::ContentFilter => "content_filter",
            RefusalKind::Overloaded => "overloaded",
            RefusalKind::Quota => "quota",
            RefusalKind::Server => "server",
            RefusalKind::StreamStall => "stream_stall",
            RefusalKind::Network => "network",
            RefusalKind::NoApiKey => "no_api_key",
        }
    }

    /// The words the mails name it by.
    pub const fn words(self) -> &'static str {
        match self {
            RefusalKind::ContentFilter => "content filter",
            RefusalKind::Network => "network failure",
            RefusalKind::NoApiKey => "auth error",
            RefusalKind::Overloaded => "overload",
            RefusalKind::Quota => "spend or quota limit",
            RefusalKind::Refusal => "refusal",
            RefusalKind::Server => "server error",
            RefusalKind::StreamStall => "stream stall",
        }
    }
}

/// What ends a turn for good, matched on the assistant entry's `errorMessage`; the first match names it.
static TRIGGERS: LazyLock<Vec<(RefusalKind, Regex)>> = LazyLock::new(|| {
    [
        (RefusalKind::Refusal, r"(?i)^Refusal \("),
        // Before `server`: an OpenRouter 502 carrying Azure's "content policy" sentence is a content filter, not a 5xx.
        (RefusalKind::ContentFilter, r"(?i)content[_\s-]?(?:filter|policy)"),
        (
            RefusalKind::StreamStall,
            r"(?i)thinking loop|stream stall|repeated near-identical",
        ),
        (
            RefusalKind::NoApiKey,
            r"(?i)no api key|missing api key|invalid api key|api key (?:is )?(?:missing|not set|not configured)",
        ),
        (
            RefusalKind::Network,
            r"(?i)getaddrinfo|enotfound|eai_again|econnrefused|econnreset|etimedout|network is unreachable|fetch failed|socket hang ?up|couldn't reach",
        ),
        (RefusalKind::Overloaded, r"(?i)overloaded|\b529\b"),
        (
            RefusalKind::Server,
            r"(?i)\bserver_error\b|\b50[0-5]\b|provider returned error|bad gateway|service unavailable",
        ),
        (
            RefusalKind::Quota,
            r"(?i)usage limits?|credit balance is too low|exceed your available credits|key limit exceeded|insufficient[_ ]quota",
        ),
    ]
    .into_iter()
    .filter_map(|(kind, re)| Regex::new(re).ok().map(|re| (kind, re)))
    .collect()
});

/// The refused turn a session ends on.
#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    /// The assistant entry's id, else its timestamp: one refusal, whatever reads it.
    pub entry: String,
    pub kind: RefusalKind,
    /// The error's first line, at most 200 UTF-16 units.
    pub message: String,
    /// `provider/model` of the refused turn, as the agent records it.
    pub model: String,
    /// A `model_change` follows it: the model was changed after this refusal.
    pub moved: bool,
    pub since: f64,
}

fn str_of(v: Option<&Value>) -> Option<&str> {
    v.and_then(Value::as_str).filter(|s| !s.is_empty())
}

/// The refusal a session ends on, or none. The last `message` or `custom_message` entry decides: it must be an
/// assistant turn that stopped on an error matching a trigger, younger than [`FRESH_SECONDS`]. A later prompt, reply
/// or wake delivery means the session went on. Every other entry (reminders, `provider_refusal` records, side-job
/// `model_usage` such as title generation) is stepped over.
pub fn refusal_at(path: &Path, now: f64) -> Option<Refusal> {
    let mut moved = false;
    for e in tail_lines(path)
        .iter()
        .rev()
        .filter_map(|line| as_entry(line))
    {
        let kind = e.get("type").and_then(Value::as_str);
        if kind == Some("model_change") {
            moved = true;
            continue;
        }
        if kind != Some("message") {
            if kind == Some("custom_message") {
                return None;
            }
            continue;
        }
        return refusal_entry(&e, now, moved);
    }
    None
}

fn refusal_entry(entry: &Entry, now: f64, moved: bool) -> Option<Refusal> {
    let msg = message_of(entry);
    if msg.get("role").and_then(Value::as_str) != Some("assistant")
        || msg.get("stopReason").and_then(Value::as_str) != Some("error")
    {
        return None;
    }
    let text = str_of(msg.get("errorMessage"))?;
    let kind = TRIGGERS
        .iter()
        .find(|(_, re)| re.is_match(text))
        .map(|(kind, _)| *kind)?;
    let since = entry_ts(entry)?;
    if now - since > FRESH_SECONDS {
        return None;
    }
    let provider = str_of(msg.get("provider"));
    let model = str_of(msg.get("model"));
    Some(Refusal {
        entry: str_of(entry.get("id"))
            .map_or_else(|| js_string(entry.get("timestamp")), str::to_owned),
        kind,
        message: slice_utf16(
            text.split('\n').next().unwrap_or(""),
            FALLBACK_MESSAGE_UTF16,
        )
        .to_owned(),
        model: match (provider, model) {
            (Some(p), Some(m)) => format!("{p}/{m}"),
            _ => model.or(provider).unwrap_or("unknown").to_owned(),
        },
        moved,
        since,
    })
}

/// Card evidence is not a fallback trigger: a newer wake, prompt, model switch or aborted stream does not end a
/// provider refusal. Read the outstanding refusal and the latest proven success from the same transcript tail.
pub(crate) fn refusal_card_evidence(path: &Path, now: f64) -> (Option<Refusal>, Option<f64>) {
    let mut refusal = None;
    for entry in tail_lines(path)
        .iter()
        .rev()
        .filter_map(|line| as_entry(line))
    {
        if entry.get("type").and_then(Value::as_str) != Some("message") {
            continue;
        }
        let msg = message_of(&entry);
        if msg.get("role").and_then(Value::as_str) == Some("assistant")
            && msg.get("stopReason").and_then(Value::as_str) == Some("stop")
            && let Some(since) = entry_ts(&entry)
        {
            return (refusal, Some(since));
        }
        if refusal.is_none() {
            refusal = refusal_entry(&entry, now, false);
        }
    }
    (refusal, None)
}

/// Whether the session shows a turn the session finished after `since`: its newest assistant entry is not an error. What
/// tells a session holding no ticket that the turn its override covered is over.
pub fn turned_since(path: &Path, since: f64) -> bool {
    for e in tail_lines(path).iter().filter_map(|l| as_entry(l)).rev() {
        if e.get("type").and_then(Value::as_str) != Some("message") {
            continue;
        }
        let empty = Map::new();
        let msg = e.get("message").and_then(object_of).unwrap_or(&empty);
        if msg.get("role").and_then(Value::as_str) != Some("assistant") {
            continue;
        }
        return entry_ts(&e).is_some_and(|ts| ts > since)
            && msg.get("stopReason").and_then(Value::as_str) != Some("error");
    }
    false
}

/// A session the pass may move: a session or a special session, never the main session.
#[derive(Debug, Clone)]
struct Session {
    name: String,
    profile: Profile,
    pane: String,
    home: Option<String>,
    /// The model recorded on its row, none when it runs its role's.
    model: Option<String>,
    thinking: Option<String>,
    model_exact: bool,
}

/// Every session overlord relaunches, never the main session: the sessions, then the special sessions.
fn sessions_of(db: &Db, key: &str, now: f64, main_session: &str) -> Result<Vec<Session>, Error> {
    let plain = list_sessions(db, key, now, ListOptions::default())?
        .into_iter()
        .map(|w| w.session)
        .map(|w| {
            let profile = w.profile.unwrap_or(Profile::Worker);
            (
                w.name,
                profile,
                w.pane,
                w.home,
                w.model,
                w.model_effort,
                w.model_exact,
            )
        });
    let special = standing_sessions(db, key)?.into_iter().map(|a| {
        let profile = a.profile.unwrap_or(Profile::Worker);
        (
            a.name,
            profile,
            a.pane,
            a.home,
            a.model,
            a.model_effort,
            a.model_exact,
        )
    });
    Ok(plain
        .chain(special)
        .filter_map(
            |(name, profile, pane, home, model, thinking, model_exact)| {
                let pane = pane?;
                (name != main_session).then_some(Session {
                    name,
                    profile,
                    pane,
                    home,
                    model,
                    thinking,
                    model_exact,
                })
            },
        )
        .collect())
}

/// The ticket a session is on: its head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubjectThread {
    pub slug: String,
    pub title: String,
}

/// A notice the pass owes: `[tag] subject` and its body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owed {
    pub tag: String,
    pub subject: String,
    pub body: String,
}

/// One refused entry's handling: what is still owed. In memory, so an overlordd restart starts over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FallbackEpisode {
    pub entry: String,
    pub main_session: Option<Owed>,
    pub session: Option<Owed>,
}

/// Keyed `<workspace>:<session>`.
pub type FallbackEpisodes = HashMap<String, FallbackEpisode>;

/// What the pass reads and does beyond the db and the notices: production's is [`SwarmFallback`].
pub(crate) trait FallbackOps: PaneReader {
    /// Validate an exact stored choice, or resolve the selector of a legacy setting.
    fn resolve<'a>(
        &'a self,
        selector: &'a str,
        choice: Option<SessionModel>,
    ) -> BoxFuture<'a, SessionModel>;
    /// The pair currently running, when no inherited pair is available to restore.
    fn live_model<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionModel>>;
    /// Switch under the session's model lock, leaving its permanent model row alone.
    fn move_to<'a>(
        &'a self,
        key: &'a str,
        name: &'a str,
        model: RecordedModel<'a>,
    ) -> BoxFuture<'a, ()>;
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FallbackOutcome {
    pub moved: Vec<String>,
    pub told: Vec<String>,
}

/// The ticket a session is on: its head.
fn thread_of(db: &Db, key: &str, session: &str) -> Result<Option<SubjectThread>, Error> {
    Ok(open_of_session(db, key, session)?
        .into_iter()
        .next()
        .map(|t| SubjectThread {
            slug: t.slug,
            title: t.title,
        }))
}

/// The command line that moves `a` back to `model`.
fn back_argv(key: &str, agent: &Session, model: &str) -> String {
    let words = [
        "overlord",
        "session",
        "set-model",
        "--project",
        key,
        "--name",
        &agent.name,
        "--model",
        model,
    ];
    // `allow_nul`: the one refusal `Quoter` has is off.
    shlex::Quoter::new()
        .allow_nul(true)
        .join(words)
        .unwrap_or_default()
}

impl FallbackEpisode {
    /// The episode of a refusal that moved nothing: at most the main session is owed a notice.
    fn unmoved(r: &Refusal, main_session: Option<Owed>) -> Self {
        Self {
            entry: r.entry.clone(),
            main_session,
            session: None,
        }
    }

    /// Not moved, and the main session told why: its notice's `subject` and its one `why` line.
    fn not_moved(agent: &Session, r: &Refusal, subject: &str, why: String) -> Self {
        Self::unmoved(r, Some(main_notice(agent, r, subject, &[why])))
    }
}

/// The refusal's first line in a code span, which a backtick inside it would end early.
fn answered(r: &Refusal) -> String {
    format!("`{}` answered `{}`", r.model, r.message.replace('`', "'"))
}

/// The main session's notice about `a`'s refusal `r`: the refusal, then `lines`.
fn main_notice(agent: &Session, r: &Refusal, subject: &str, lines: &[String]) -> Owed {
    let at = iso(Some(r.since)).unwrap_or_default();
    let mut body = vec![format!(
        "**{}** (pane `{}`) stopped on a provider {}: {} at {at}.",
        agent.name,
        agent.pane,
        r.kind.words(),
        answered(r)
    )];
    body.extend(lines.iter().cloned());
    Owed {
        tag: "provider-fallback".to_owned(),
        subject: format!("{} {subject}", agent.name),
        body: body.join("\n\n"),
    }
}

/// What a move's notices say about how long it lasts: the ticket the session is on, or else the turn it resumes.
struct Wording {
    /// `, with` the ticket, closing the session's "go on".
    with: String,
    /// ` in` the ticket, closing the main session's "told it to go on".
    in_thread: String,
    /// How long the fallback holds.
    scope: String,
    /// What ends it.
    ends: &'static str,
    /// The session notice's tag.
    tag: String,
    /// The session notice's subject.
    subject: String,
}

impl Wording {
    fn of(thread: Option<&SubjectThread>, fallback: &str) -> Self {
        match thread {
            Some(t) => Wording {
                with: format!(", with `{}`", t.slug),
                in_thread: format!(" in `{}`", t.slug),
                scope: format!("for the rest of `{}`", t.slug),
                ends: "ticket ends",
                tag: t.slug.clone(),
                subject: if t.title.is_empty() {
                    t.slug.clone()
                } else {
                    t.title.clone()
                },
            },
            None => Wording {
                with: String::new(),
                in_thread: String::new(),
                scope: "for the turn it resumes".to_owned(),
                ends: "turn ends",
                tag: "provider-fallback".to_owned(),
                subject: format!("go on, now on {fallback}"),
            },
        }
    }
}

/// The episode of a move to `fallback` that took: the session is told to go on, the main session how to move it
/// `back`.
fn moved_episode(
    key: &str,
    agent: &Session,
    r: &Refusal,
    fallback: &str,
    back: &str,
    words: &Wording,
) -> FallbackEpisode {
    let Wording {
        with,
        in_thread,
        scope,
        ends,
        tag,
        subject,
    } = words;
    FallbackEpisode {
        entry: r.entry.clone(),
        session: Some(Owed {
            body: [
                format!(
                    "Your last turn ended on a provider {}: {}.",
                    r.kind.words(),
                    answered(r)
                ),
                format!(
                    "You now run `{fallback}` {scope}, same session. This is temporary: your own model `{back}` is untouched, and you go back to it when that {ends}."
                ),
                format!("This is not a new ticket: go on where you stopped{with}."),
            ]
            .join("\n\n"),
            tag: tag.clone(),
            subject: subject.clone(),
        }),
        main_session: Some(main_notice(
            agent,
            r,
            &format!("moved to {fallback}"),
            &[
                format!(
                    "overlordd moved it to `{fallback}` {scope} and told it to go on{in_thread}. This is temporary: its own model `{back}` is untouched, and it goes back when that {ends}."
                ),
                format!("Back to its recorded model now: `{}`", back_argv(key, agent, back)),
            ],
        )),
    }
}

/// One pass's shared inputs.
struct Run<'a> {
    db: &'a Mutex<Db>,
    env: &'a Env,
    key: &'a str,
    now: f64,
    notify: &'a dyn Notify,
    ops: &'a dyn FallbackOps,
}

impl Run<'_> {
    /// What one refusal leaves owed, once the move is tried or found pointless.
    async fn handle(
        &self,
        agent: &Session,
        r: &Refusal,
        fallback: ModelValue,
        previous: Option<&ModelOverride>,
    ) -> Result<FallbackEpisode, Error> {
        let key = self.key;
        let ModelValue { value, choice } = fallback;
        let fallback = value.as_str();
        let target = match self.ops.resolve(fallback, choice).await {
            Ok(t) => t,
            Err(e) => {
                let why = e.message().to_owned();
                tracing::info!(
                    "provider-fallback: {key} {}: cannot resolve {fallback}: {why}",
                    agent.name
                );
                return Ok(FallbackEpisode::not_moved(
                    agent,
                    r,
                    "not moved",
                    format!(
                        "`model.fallback` (`{fallback}`) does not resolve: {why}. Not retried."
                    ),
                ));
            }
        };
        if target.model == r.model {
            return Ok(FallbackEpisode::not_moved(
                agent,
                r,
                "refused on the fallback",
                "That is `model.fallback` itself, so overlordd did not move it again. A different model or a new session is yours to decide.".to_owned(),
            ));
        }
        if previous.is_some_and(|o| o.unconfirmed() || r.since <= o.since || r.model == o.model) {
            return Ok(FallbackEpisode::unmoved(r, None));
        }
        let saved = previous.map(ModelOverride::rollback).or_else(|| {
            agent.model.as_deref().map(|model| {
                if agent.model_exact || agent.thinking.is_some() {
                    RecordedModel::Exact {
                        model,
                        effort: agent.thinking.as_deref(),
                    }
                } else {
                    RecordedModel::Legacy(model)
                }
            })
        });
        let live = async {
            if previous.is_some() {
                // A temporary model is not evidence of the original choice.
                Ok(None)
            } else {
                self.ops.live_model(&agent.pane).await
            }
        };
        let back = match override_back(
            saved,
            || RoleLaunch::read(&lock(self.db), key, agent.profile),
            self.env,
            live,
        )
        .await
        {
            Ok(Some(choice)) => choice,
            Ok(None) => {
                return Ok(FallbackEpisode::not_moved(
                    agent,
                    r,
                    "not moved",
                    "No model to return to. Not retried.".to_owned(),
                ));
            }
            Err(e @ Error::Refused { .. }) => {
                return Ok(FallbackEpisode::not_moved(
                    agent,
                    r,
                    "not moved",
                    format!("No model to return to: {}. Not retried.", e.message()),
                ));
            }
            Err(e) => return Err(e),
        };
        let thread = if agent.profile.is_ticket_session() {
            thread_of(&lock(self.db), key, &agent.name)?
        } else {
            None
        };
        let back_label = back.label();
        let moved = move_under_override(
            self.db,
            key,
            ModelOverride {
                session: agent.name.clone(),
                slug: thread.as_ref().map(|t| t.slug.clone()),
                configured: previous.map_or_else(|| agent.model.clone(), |o| o.configured.clone()),
                back: back.model,
                back_effort: back.thinking,
                back_exact: true,
                model: fallback.to_owned(),
                reason: format!("{}: {}", r.kind.words(), r.message),
                since: self.now,
            },
            previous,
            async { self.ops.move_to(key, &agent.name, (&target).into()).await },
        )
        .await?;
        if let Err(e) = moved {
            let (subject, what) = if matches!(e, Error::Unanswered(_)) {
                (
                    "move unconfirmed",
                    "was not confirmed; rollback is still recorded",
                )
            } else {
                ("not moved", "failed")
            };
            return Ok(FallbackEpisode::not_moved(
                agent,
                r,
                subject,
                format!(
                    "overlordd's move to `{fallback}` {what}: {}. Not retried.",
                    e.message()
                ),
            ));
        }
        tracing::warn!(
            "provider-fallback: {key} {} moved to {fallback} for {} after {} on {}",
            agent.name,
            thread.as_ref().map_or("its turn", |t| t.slug.as_str()),
            r.kind.name(),
            r.model
        );
        let words = Wording::of(thread.as_ref(), fallback);
        Ok(moved_episode(key, agent, r, fallback, &back_label, &words))
    }

    /// Settle what an episode owes. The main session's notice is a quiet kind: logged, never sent, and settled as if
    /// told. The session's is sent; one that fails stays owed for the next tick.
    async fn settle(&self, agent: &Session, ep: FallbackEpisode) -> FallbackEpisode {
        let key = self.key;
        let mut next = ep;
        if let Some(owed) = next.main_session.take() {
            let notice = Notice {
                tag: &owed.tag,
                subject: &owed.subject,
                from: OVERLORD,
                body: &owed.body,
            };
            tracing::info!(
                "provider-fallback: {key} {}: main session not told (quiet): {}",
                agent.name,
                notice.text()
            );
        }
        if let Some(owed) = &next.session {
            let notice = Notice {
                tag: &owed.tag,
                subject: &owed.subject,
                from: OVERLORD,
                body: &owed.body,
            };
            match tell(self.notify, &agent.name, &notice).await {
                Ok(()) => next.session = None,
                Err(e) => tracing::warn!(
                    "provider-fallback: {key} {}: not told to go on: {}",
                    agent.name,
                    e.message()
                ),
            }
        }
        next
    }

    /// Whether the ticket an override covers is over, and so the session goes back to its own model: the ticket ended
    /// (closed, deleted, reassigned, or another is now its head), work arrived for a session that held none, or the
    /// turn a session with no ticket resumed on it finished. An unconfirmed move returns at the next settled pane,
    /// even if it never took a turn. Returns that attempt's timestamp so its refusal is not retried.
    async fn restore(
        &self,
        agent: &Session,
        live: Option<&SessionPane>,
    ) -> Result<Option<f64>, Error> {
        let Some(over) = override_of(&lock(self.db), self.key, &agent.name)? else {
            return Ok(None);
        };
        let settled = matches!(
            live.and_then(|p| p.status.as_deref()),
            Some("idle" | "blocked")
        );
        let over_now = if over.unconfirmed() {
            settled
        } else {
            let head = thread_of(&lock(self.db), self.key, &agent.name)?;
            match over.slug.as_deref() {
                Some(slug) => head.as_ref().is_none_or(|h| h.slug != slug),
                None => {
                    head.is_some()
                        || (settled
                            && live
                                .and_then(|p| pane_session(Some(p)))
                                .or_else(|| {
                                    self.ops.recorded(&lock(self.db), self.key, &agent.name)
                                })
                                .as_deref()
                                .is_some_and(|p| turned_since(Path::new(p), over.since)))
                }
            }
        };
        if !over_now {
            return Ok(None);
        }
        let _guard = lock_model(self.env, self.key, &agent.name).await?;
        if override_of(&lock(self.db), self.key, &agent.name)?.as_ref() != Some(&over) {
            return Ok(None);
        }
        let live = agent_pane(self.ops, &agent.pane, agent.home.as_deref()).await;
        if over.unconfirmed()
            && !live
                .as_ref()
                .is_some_and(|p| matches!(p.status.as_deref(), Some("idle" | "blocked")))
        {
            return Ok(None);
        }
        let back = if over.back_exact
            || over.back_effort.is_some()
            || (agent.model_exact && agent.model.as_deref() == Some(over.back.as_str()))
        {
            RecordedModel::Exact {
                model: &over.back,
                effort: over.back_effort.as_deref(),
            }
        } else {
            RecordedModel::Legacy(&over.back)
        };
        if live.is_some()
            && let Err(e) = self.ops.move_to(self.key, &agent.name, back).await
        {
            // It still runs the fallback: keep the override, and try again on the next tick.
            tracing::info!(
                "provider-fallback: {} {}: back to {} failed: {}",
                self.key,
                agent.name,
                over.back,
                e.message()
            );
            return Ok(None);
        }
        let db = lock(self.db);
        // Only repair a legacy row whose model the old fallback rewrote (migration 20's backfill).
        // An exact model ID can happen to equal the fallback's legacy label without being the same choice.
        if !agent.model_exact
            && agent.thinking.is_none()
            && over.configured.as_deref() != Some(over.model.as_str())
            && recorded_model(&db, self.key, &agent.name)?.as_deref() == Some(over.model.as_str())
        {
            sessions::set_model(&db, self.key, &agent.name, over.configured.as_deref())?;
        }
        drop_override(&db, self.key, &agent.name)?;
        tracing::info!(
            "provider-fallback: {} {} back on {} ({} is over)",
            self.key,
            agent.name,
            over.back,
            over.slug
                .as_deref()
                .map_or_else(|| "the turn it resumed".to_owned(), |s| format!("`{s}`"))
        );
        Ok(over.unconfirmed().then_some(over.since))
    }

    /// One session's turn of the pass: owed notices first, whatever its pane says, then its refusal, if any.
    async fn step(
        &self,
        agent: &Session,
        episodes: &mut FallbackEpisodes,
        out: &mut FallbackOutcome,
    ) -> Result<(), Error> {
        let id = format!("{}:{}", self.key, agent.name);
        let mut ep = episodes.get(&id).cloned();
        if let Some(owing) = ep.take() {
            if owing.main_session.is_some() || owing.session.is_some() {
                let had_main = owing.main_session.is_some();
                let settled = self.settle(agent, owing).await;
                episodes.insert(id.clone(), settled.clone());
                if had_main && settled.main_session.is_none() {
                    out.told.push(agent.name.clone());
                }
                ep = Some(settled);
            } else {
                ep = Some(owing);
            }
        }
        let live = agent_pane(self.ops, &agent.pane, agent.home.as_deref()).await;
        // The override first: a session whose ticket is over goes back to its own model before anything else happens to
        // it, and one that is gone needs nothing but the row dropped.
        let recovered = self.restore(agent, live.as_ref()).await?;
        let Some(pane) = live else {
            return Ok(());
        };
        if !matches!(pane.status.as_deref(), Some("idle" | "blocked")) {
            return Ok(());
        }
        let path = session_file_now(self.ops, self.db, self.key, &agent.name, &pane);
        let r = path.and_then(|p| refusal_at(Path::new(&p), self.now));
        if let Some(ep) = &ep {
            if r.as_ref().is_some_and(|r| r.entry == ep.entry)
                || ep.main_session.is_some()
                || ep.session.is_some()
            {
                return Ok(()); // handled, or still owing a notice for an earlier refusal
            }
            episodes.remove(&id);
        }
        let Some(r) = r.filter(|refusal| !refusal.moved) else {
            return Ok(());
        };
        if recovered.is_some_and(|since| r.since <= since) {
            episodes.insert(id, FallbackEpisode::unmoved(&r, None));
            return Ok(());
        }
        let Some(fallback) = fallback_model(&lock(self.db), self.key)? else {
            return Ok(());
        };
        let previous = override_of(&lock(self.db), self.key, &agent.name)?;
        let handled = {
            let _guard = lock_model(self.env, self.key, &agent.name).await?;
            // A permanent switch or restart may have completed while we were reading the refusal or waiting.
            // Neither the old row nor the old pane proves the current rollback in that case.
            {
                let db = lock(self.db);
                if override_of(&db, self.key, &agent.name)? != previous
                    || !sessions::read_session(&db, self.key, &agent.name)?.is_some_and(|row| {
                        row.pane.as_deref() == Some(agent.pane.as_str())
                            && row.model == agent.model
                            && row.model_effort == agent.thinking
                            && row.model_exact == agent.model_exact
                    })
                {
                    return Ok(());
                }
            }
            let Some(current) = agent_pane(self.ops, &agent.pane, agent.home.as_deref())
                .await
                .filter(|p| matches!(p.status.as_deref(), Some("idle" | "blocked")))
            else {
                return Ok(());
            };
            let current = session_file_now(self.ops, self.db, self.key, &agent.name, &current)
                .and_then(|path| refusal_at(Path::new(&path), self.now));
            if !current.is_some_and(|current| current == r) {
                return Ok(());
            }
            self.handle(agent, &r, fallback, previous.as_ref()).await?
        };
        if handled.session.is_some() {
            out.moved.push(agent.name.clone());
        }
        let owed_main = handled.main_session.is_some();
        let settled = self.settle(agent, handled).await;
        if owed_main && settled.main_session.is_none() {
            out.told.push(agent.name.clone());
        }
        episodes.insert(id, settled);
        Ok(())
    }
}

/// One pass over one workspace. A session whose handling fails is logged and skipped: the pass never fails on one.
pub(crate) async fn fallback_idle(
    db: &Mutex<Db>,
    env: &Env,
    key: &str,
    now: f64,
    notify: &dyn Notify,
    ops: &dyn FallbackOps,
    episodes: &mut FallbackEpisodes,
) -> Result<FallbackOutcome, Error> {
    let mut out = FallbackOutcome::default();
    let sessions = {
        let db = lock(db);
        let main_session = main_name(&db, key)?;
        sessions_of(&db, key, now, &main_session)?
    };
    let run = Run {
        db,
        env,
        key,
        now,
        notify,
        ops,
    };
    for a in &sessions {
        if let Err(e) = run.step(a, episodes, &mut out).await {
            tracing::info!("provider-fallback: {key} {}: {}", a.name, e.message());
        }
    }
    Ok(out)
}

/// Every workspace's turn, in `hung_all`'s order: overlordd runs it right after the hung-session pass.
async fn fallback_all(
    db: &Mutex<Db>,
    env: &Env,
    now: &(dyn Fn() -> f64 + Send + Sync),
    notify: &dyn Notify,
    ops: &dyn FallbackOps,
    episodes: &mut FallbackEpisodes,
) -> Result<FallbackOutcome, Error> {
    let mut all = FallbackOutcome::default();
    let keys = workspace_keys(&lock(db))?;
    for key in keys {
        let out = fallback_idle(db, env, &key, now(), notify, ops, episodes).await?;
        all.moved
            .extend(out.moved.iter().map(|n| format!("{key}:{n}")));
        all.told
            .extend(out.told.iter().map(|n| format!("{key}:{n}")));
    }
    Ok(all)
}

/// The production ops: the swarm's host, the recorded sessions, the catalog's resolution, and a forced, temporary
/// set-model validated against the live catalog (a refusal already ended the scout's scan: nothing is left to cut).
#[derive(Debug, Clone)]
pub struct SwarmFallback<'s> {
    pub swarm: &'s Swarm,
}

impl PaneReader for SwarmFallback<'_> {
    fn status<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionPane>> {
        PaneReader::status(self.swarm, pane)
    }

    fn recorded(&self, db: &Db, key: &str, name: &str) -> Option<String> {
        PaneReader::recorded(self.swarm, db, key, name)
    }
}

impl FallbackOps for SwarmFallback<'_> {
    fn resolve<'a>(
        &'a self,
        selector: &'a str,
        choice: Option<SessionModel>,
    ) -> BoxFuture<'a, SessionModel> {
        Box::pin(async move {
            if let Some(choice) = choice {
                check_launch_choice(&self.swarm.env, &choice).await?;
                Ok(choice)
            } else {
                check_launch_selector(&self.swarm.env, selector).await
            }
        })
    }

    fn live_model<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionModel>> {
        self.swarm.host.live_model(pane)
    }

    fn move_to<'a>(
        &'a self,
        key: &'a str,
        name: &'a str,
        model: RecordedModel<'a>,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let (model, exact_effort, catalog): (_, _, Option<Arc<dyn CatalogSource>>) = match model
            {
                // Omitting thinkingLevel in OMP is not a request to clear the temporary effort.
                RecordedModel::Exact { model, effort } => {
                    (model, Some(effort.unwrap_or("inherit").to_owned()), None)
                }
                RecordedModel::Legacy(selector) => (
                    selector,
                    None,
                    Some(Arc::new(LiveCatalog {
                        env: self.swarm.env.clone(),
                    })),
                ),
            };
            let options = SetModelOptions {
                temporary: true,
                exact_effort,
                catalog,
                ..SetModelOptions::default()
            };
            set_model_held(self.swarm, key, name, model, &options).await?;
            Ok(())
        })
    }
}

/// The boot loop's `fallback` pass, holding its episodes for the daemon's life.
#[derive(Debug, Default)]
pub struct FallbackPass {
    episodes: FallbackEpisodes,
}

impl Pass for FallbackPass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let now = || s.now();
            let ops = SwarmFallback { swarm: s };
            fallback_all(
                &s.db,
                &s.env,
                &now,
                s.notify.as_ref(),
                &ops,
                &mut self.episodes,
            )
            .await?;
            Ok(())
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test fails by panicking")]
mod tests {
    use super::{Profile, Refusal, RefusalKind, Session, SubjectThread, Wording, moved_episode};

    const KEY: &str = "/test/fallback";

    fn session() -> Session {
        Session {
            name: "BeeOne".to_owned(),
            profile: Profile::Worker,
            pane: "%3".to_owned(),
            home: None,
            model: None,
            thinking: None,
            model_exact: false,
        }
    }

    fn refusal() -> Refusal {
        Refusal {
            entry: "e1".to_owned(),
            kind: RefusalKind::Overloaded,
            message: "529 `overloaded`".to_owned(),
            model: "anthropic/opus".to_owned(),
            moved: false,
            since: 1_800_000_000.0,
        }
    }

    #[test]
    fn a_move_with_no_ticket_lasts_the_turn_it_resumes() {
        let (a, r) = (session(), refusal());
        let words = Wording::of(None, "deepseek/v4");
        let ep = moved_episode(KEY, &a, &r, "deepseek/v4", "anthropic/opus", &words);
        let owed = ep.session.unwrap();
        assert_eq!(owed.tag, "provider-fallback");
        assert_eq!(owed.subject, "go on, now on deepseek/v4");
        assert!(
            owed.body
                .contains("`deepseek/v4` for the turn it resumes, same session")
        );
        assert!(owed.body.ends_with(
            "when that turn ends.\n\nThis is not a new ticket: go on where you stopped."
        ));
        let main = ep.main_session.unwrap().body;
        assert!(
            main.contains("and told it to go on. This is temporary"),
            "{main}"
        );
        // A ticket with no title is named by its slug.
        let untitled = SubjectThread {
            slug: "fix-it".to_owned(),
            title: String::new(),
        };
        assert_eq!(
            Wording::of(Some(&untitled), "deepseek/v4").subject,
            "fix-it"
        );
    }
}
