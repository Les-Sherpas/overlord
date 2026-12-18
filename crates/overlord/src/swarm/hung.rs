//! overlordd's deterministic hung-session detection. A session whose pane is `working` is hung when
//! its session's current turn holds a tool call with no result, older than that call's own timeout plus
//! [`TOOL_CALL_GRACE`], or, with no call in flight, when the session has not grown for [`STALL_SECONDS`]. The first
//! hang of an episode relaunches the agent on the model it runs; a relaunch that fails, a session still hung
//! [`STALL_SECONDS`] after it, or hung again on a turn the relaunched agent started, is logged once for the main session
//! (a quiet kind: never sent, the episode marked told). A
//! tool with no timeout of its own (a subagent `task`, a `wait`, an `ask`) is never called hung: nothing bounds it, so
//! nothing here may kill it.

use overlord_core::json::js_number;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;

use overlord_core::Error;
use overlord_core::state::iso_millis;
use overlord_db::Db;
use serde_json::Value;

use super::Swarm;
use super::set_model::{SetModelOptions, set_model};
use super::snapshot::pane_own;
use crate::config::stored::{
    STALL_HUNG_SESSION_SECONDS, STALL_HUNG_SESSION_SETTING, TOOL_CALL_GRACE_SECONDS,
    TOOL_CALL_GRACE_SETTING,
};
use crate::daemon::boot::Pass;
use crate::future::BoxFuture;
use crate::idleness::records::{clear_broken, open_broken};
use crate::locks::lock;
use crate::notice::{Notice, OVERLORD};
use crate::profile::Profile;
use crate::reviewer::requests::{held_requests, take_back_from};
use crate::session_files::entry::{Entry, as_entry, entry_ts, message_of, object_of, tail_lines};
use crate::session_host::{PROGRAM, SessionPane, pane_session};
use crate::store::blockers::BlockerKind;
use crate::store::sessions::session_file_of;
use crate::store::sessions::{ListOptions, list_sessions};
use crate::store::sessions::{Session, standing_sessions};
use crate::store::stored::stored_seconds;
use crate::store::tickets::open_of_session;
use crate::store::workspaces::workspace_keys;

/// The two clocks a session's tail is read against (`supervisor.tool-call-grace-seconds`,
/// `supervisor.stall.hung-session-seconds`): the grace past a call's own timeout, and how long a session may go
/// without growing before it is stuck.
#[derive(Debug, Clone, Copy)]
pub struct HungClocks {
    pub tool_call_grace: f64,
    pub stall: f64,
}

impl HungClocks {
    /// The workspace's two, each falling back to its code default.
    pub fn read(db: &Db, key: &str) -> Result<HungClocks, Error> {
        Ok(HungClocks {
            tool_call_grace: stored_seconds(
                db,
                key,
                TOOL_CALL_GRACE_SETTING,
                TOOL_CALL_GRACE_SECONDS,
            )?,
            stall: stored_seconds(
                db,
                key,
                STALL_HUNG_SESSION_SETTING,
                STALL_HUNG_SESSION_SECONDS,
            )?,
        })
    }

    /// The code defaults, for a reader that holds no workspace (a test's fixture).
    pub fn defaults() -> HungClocks {
        HungClocks {
            tool_call_grace: TOOL_CALL_GRACE,
            stall: STALL_SECONDS,
        }
    }
}

/// `supervisor.tool-call-grace-seconds` and `supervisor.stall.hung-session-seconds` at their code defaults, in
/// seconds: what a reader with no workspace reads, and what a test weighs its fixture against.
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a whole number of seconds, far below f64's exact range"
)]
pub const TOOL_CALL_GRACE: f64 = crate::config::stored::TOOL_CALL_GRACE_SECONDS as f64;
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a whole number of seconds, far below f64's exact range"
)]
pub const STALL_SECONDS: f64 = crate::config::stored::STALL_HUNG_SESSION_SECONDS as f64;

/// The bound of a call that names no timeout. `bash`'s default comes from omp's settings, which overlord cannot read:
/// its 3600 s ceiling is the bound that never cuts a call short. `eval`'s is fixed at 30 s. A tool absent here (or a
/// call with `timeout: 0`, omp's "no deadline") has no bound.
pub fn default_timeout(tool: &str) -> Option<f64> {
    match tool {
        "bash" => Some(3600.0),
        "eval" => Some(30.0),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HungKind {
    ToolCall,
    Stalled,
}

impl HungKind {
    pub const fn name(self) -> &'static str {
        match self {
            HungKind::ToolCall => "toolCall",
            HungKind::Stalled => "stalled",
        }
    }
}

/// A hang: its trigger, the stuck call's timeout (none for a stall), and when the evidence starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hung {
    pub kind: HungKind,
    pub timeout: Option<f64>,
    pub since: f64,
}

/// What one read of a session says: its hang, if any, and its newest entry's time.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SessionState {
    pub hung: Option<Hung>,
    pub newest: Option<f64>,
}

/// A tool call in an assistant message: its id, and its bound in seconds (none: the tool has none).
struct Call {
    id: String,
    timeout: Option<f64>,
}

fn calls_of(e: &Entry) -> Vec<Call> {
    let Some(content) = message_of(e).get("content").and_then(Value::as_array) else {
        return Vec::new();
    };
    content
        .iter()
        .filter_map(object_of)
        .filter(|it| it.get("type").and_then(Value::as_str) == Some("toolCall"))
        .filter_map(|it| {
            let id = it.get("id").and_then(Value::as_str)?.to_owned();
            let name = it.get("name").and_then(Value::as_str).unwrap_or("");
            let own = it
                .get("arguments")
                .and_then(object_of)
                .and_then(|a| a.get("timeout"))
                .and_then(Value::as_f64);
            let timeout = match own {
                Some(t) => (t > 0.0).then_some(t),
                None => default_timeout(name),
            };
            Some(Call { id, timeout })
        })
        .collect()
}

/// Whether a `toolResult` after index `from` answered `id`.
fn answered(entries: &[Entry], from: usize, id: &str) -> bool {
    entries.iter().skip(from + 1).any(|e| {
        let f = message_of(e);
        f.get("role").and_then(Value::as_str) == Some("toolResult")
            && f.get("toolCallId").and_then(Value::as_str) == Some(id)
    })
}

/// Read a session's tail against `clocks`: its newest entry's time and its hang. Only the current turn counts: the last assistant
/// message's calls without a result. A call in flight decides alone (hung past its bound plus grace, otherwise not
/// hung, since a long call is not a stalled session). Trailing entries without a role (session reminders) are
/// stepped over.
pub fn session_state(path: &Path, now: f64, clocks: HungClocks) -> SessionState {
    let entries: Vec<Entry> = tail_lines(path)
        .iter()
        .filter_map(|l| as_entry(l))
        .collect();
    let newest = entries.iter().rev().find_map(entry_ts);
    for (i, e) in entries.iter().enumerate().rev() {
        if e.get("type").and_then(Value::as_str) != Some("message")
            || message_of(e).get("role").and_then(Value::as_str) != Some("assistant")
        {
            continue;
        }
        let open: Vec<Call> = calls_of(e)
            .into_iter()
            .filter(|c| !answered(&entries, i, &c.id))
            .collect();
        if open.is_empty() {
            break;
        }
        // An unbounded call (an exclusive `wait` or `ask`) holds back every later call of its message: until it
        // answers, nothing in the turn has started its clock.
        let Some(since) = entry_ts(e) else {
            return SessionState { hung: None, newest };
        };
        if open.iter().any(|c| c.timeout.is_none()) {
            return SessionState { hung: None, newest };
        }
        let hung = open
            .iter()
            .filter_map(|c| c.timeout)
            .find(|t| now - since > t + clocks.tool_call_grace)
            .map(|t| Hung {
                kind: HungKind::ToolCall,
                since,
                timeout: Some(t),
            });
        return SessionState { hung, newest };
    }
    if let Some(n) = newest
        && now - n > clocks.stall
    {
        return SessionState {
            hung: Some(Hung {
                kind: HungKind::Stalled,
                since: n,
                timeout: None,
            }),
            newest,
        };
    }
    SessionState { hung: None, newest }
}

/// One session's hung episode: when overlordd tried its one relaunch, why that relaunch failed (none: it did not), and
/// whether the main session was told.
#[derive(Debug, Clone, PartialEq)]
pub struct HungEpisode {
    pub restarted_at: f64,
    pub failure: Option<String>,
    pub told: bool,
}

/// Keyed `<workspace>:<session>`; in memory, so an overlordd restart begins new episodes.
pub type HungEpisodes = HashMap<String, HungEpisode>;

/// What the hung and the fallback passes read of a session's pane: production's is the [`Swarm`]'s host and recorded
/// sessions.
pub trait PaneReader: Send + Sync {
    fn status<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionPane>>;
    /// The session `snapshot` recorded, for a pane that reports none.
    fn recorded(&self, db: &Db, key: &str, name: &str) -> Option<String>;
}

impl PaneReader for Swarm {
    fn status<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionPane>> {
        self.host.status(pane)
    }

    fn recorded(&self, db: &Db, key: &str, name: &str) -> Option<String> {
        session_file_of(db, key, name).ok().flatten()
    }
}

/// `pane` as the agent's own: it runs the agent, in the home the row records (`home`); `None` when gone, unread,
/// between agents or another session's.
pub(crate) async fn agent_pane<O: PaneReader + ?Sized>(
    ops: &O,
    pane: &str,
    home: Option<&str>,
) -> Option<SessionPane> {
    ops.status(pane)
        .await
        .ok()
        .flatten()
        .filter(|p| p.session.as_deref() == Some(PROGRAM) && pane_own(Some(p), home))
}

/// The session file `name`'s agent pane runs: what the pane reports, else what `snapshot` recorded.
pub(crate) fn session_file_now<O: PaneReader + ?Sized>(
    ops: &O,
    db: &Mutex<Db>,
    key: &str,
    name: &str,
    pane: &SessionPane,
) -> Option<String> {
    pane_session(Some(pane)).or_else(|| ops.recorded(&lock(db), key, name))
}

/// What the pass reads and does beyond the db and the mail: production's is [`SwarmHung`].
pub trait HungOps: PaneReader {
    /// Relaunch the agent on the model it runs. An error tells the main session; nothing relaunches it again.
    fn restart<'a>(&'a self, key: &'a str, name: &'a str) -> BoxFuture<'a, ()>;
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HungOutcome {
    pub restarted: Vec<String>,
    pub told: Vec<String>,
}

/// What a hang looks like, in a line the main session can act on.
fn what_hung(hung: &Hung) -> Result<String, Error> {
    let at = iso_millis(hung.since)?;
    Ok(match hung.kind {
        HungKind::ToolCall => format!(
            "a tool call open since {at}, past its {}s timeout",
            hung.timeout.map_or_else(|| "null".to_owned(), js_number)
        ),
        HungKind::Stalled => format!("no session entry since {at}"),
    })
}

/// One pass's shared inputs.
struct HungRun<'a> {
    key: &'a str,
}

impl HungRun<'_> {
    /// The main session's notice for this episode, once: a quiet kind, logged and never sent, the episode marked told.
    fn notify(
        &self,
        name: &str,
        pane: &str,
        hung: &Hung,
        ep: HungEpisode,
        episodes: &mut HungEpisodes,
        told: &mut Vec<String>,
    ) -> Result<(), Error> {
        let key = self.key;
        let id = format!("{key}:{name}");
        let what = match &ep.failure {
            None => format!(
                "is still hung after overlordd relaunched its agent once: {}",
                what_hung(hung)?
            ),
            Some(failure) => format!(
                "is hung ({}) and overlordd's relaunch failed: {failure}",
                what_hung(hung)?
            ),
        };
        let subject = format!("{name} still hung");
        let body = format!(
            "**{name}** (pane `{pane}`) {what}. Not relaunched again; a different model or a new session is yours to decide."
        );
        let notice = Notice {
            tag: "hung-session",
            subject: &subject,
            from: OVERLORD,
            body: &body,
        };
        tracing::info!(
            "hung: {key} {name}: main session not told (quiet): {}",
            notice.text()
        );
        episodes.insert(id, HungEpisode { told: true, ..ep });
        told.push(name.to_owned());
        Ok(())
    }
}

/// The 4b card a relaunch leaves on the ticket `name` holds (its head): `hung`, cleared when the session recovers or
/// next declares. A session holding no ticket (a reviewer) has none.
fn hung_card(
    db: &Mutex<Db>,
    key: &str,
    name: &str,
    hung: Option<&Hung>,
    now: f64,
) -> Result<(), Error> {
    let db = lock(db);
    let Some(head) = open_of_session(&db, key, name)?.into_iter().next() else {
        return Ok(());
    };
    match hung {
        Some(hung) => {
            open_broken(
                &db,
                key,
                &head.slug,
                BlockerKind::BrokenAgent,
                "hung",
                &format!("{name} hung and was relaunched"),
                Some(&what_hung(hung)?),
                now,
            )?;
        }
        None => {
            clear_broken(&db, key, &head.slug, "hung", now)?;
        }
    }
    Ok(())
}

/// The relaunch of a hung session, its `hung` card first.
async fn relaunch(
    db: &Mutex<Db>,
    ops: &dyn HungOps,
    key: &str,
    name: &str,
    hung: &Hung,
    now: f64,
) -> Result<(), Error> {
    if let Err(e) = hung_card(db, key, name, Some(hung), now) {
        tracing::info!("hung: {key} {name}: card not opened: {}", e.message());
    }
    ops.restart(key, name).await
}

/// One watched agent: its name, recorded pane and home.
struct Watched {
    name: String,
    pane: Option<String>,
    home: Option<String>,
}

impl From<Session> for Watched {
    fn from(a: Session) -> Self {
        Watched {
            name: a.name,
            pane: a.pane,
            home: a.home,
        }
    }
}

/// What a pass does with one session its pane shows running the agent in its own home.
#[derive(Debug, Clone, PartialEq)]
enum Step {
    /// Nothing: not hung and not recovered, or its episode already told (or not yet due).
    Leave,
    /// Its episode ends: the session moved on after the relaunch.
    Recover,
    /// A hang with no episode: relaunch it, once.
    Relaunch(Hung),
    /// Still hung after its relaunch, or its relaunch failed: tell the main session, once.
    Tell(Hung, HungEpisode),
}

/// The step for one session: its `episode`, its pane's `status`, and what its session file says (`state`). A hang
/// counts only while the pane is `working`; recovery is moving for [`STALL_SECONDS`] after the relaunch, or idle after
/// work of its own.
fn decide(
    episode: Option<HungEpisode>,
    status: Option<&str>,
    state: SessionState,
    clocks: HungClocks,
    now: f64,
) -> Step {
    let hung = if status == Some("working") {
        state.hung
    } else {
        None
    };
    let Some(hung) = hung else {
        let newest = state.newest.unwrap_or(0.0);
        let healthy = episode.as_ref().is_some_and(|ep| {
            newest > ep.restarted_at + clocks.stall
                || (status == Some("idle") && newest > ep.restarted_at)
        });
        return if healthy { Step::Recover } else { Step::Leave };
    };
    let Some(episode) = episode else {
        return Step::Relaunch(hung);
    };
    let again = episode.failure.is_some()
        || hung.since >= episode.restarted_at
        || now - episode.restarted_at >= clocks.stall;
    if !episode.told && again {
        Step::Tell(hung, episode)
    } else {
        Step::Leave
    }
}

/// One pass over one workspace. A session with no episode and a hang is relaunched. The episode ends on recovery: the
/// session healthy and moving for [`STALL_SECONDS`] after the relaunch, or idle after work of its own. A relaunched
/// the agent that hangs again inside that window, or a relaunch that failed, is logged once for the main session instead
/// of looping; a pane between agents keeps its episode.
pub async fn hung_idle(
    db: &Mutex<Db>,
    key: &str,
    now: f64,
    ops: &dyn HungOps,
    episodes: &mut HungEpisodes,
) -> Result<HungOutcome, Error> {
    let run = HungRun { key };
    let mut out = HungOutcome::default();
    let clocks = HungClocks::read(&lock(db), key)?;
    let watched: Vec<Watched> = {
        let db = lock(db);
        let sessions = list_sessions(&db, key, now, ListOptions::default())?
            .into_iter()
            .map(|a| a.session);
        // The pool's reviewers too: a hung one is relaunched like a session, and its relaunch takes its review back.
        let reviewers = standing_sessions(&db, key)?
            .into_iter()
            .filter(|a| a.profile == Some(Profile::Reviewer));
        sessions.chain(reviewers).map(Watched::from).collect()
    };
    forget_unwatched(&lock(db), key, &watched, episodes);
    for w in watched {
        let Some(pane_id) = w.pane.filter(|p| !p.is_empty()) else {
            continue;
        };
        let id = format!("{key}:{}", w.name);
        let episode = episodes.get(&id).cloned();
        // Gone, between agents, or not this session's: an open episode waits for the pane to settle.
        let Some(pane) = agent_pane(ops, &pane_id, w.home.as_deref()).await else {
            continue;
        };
        let path = session_file_now(ops, db, key, &w.name, &pane);
        let mut state = path.map_or_else(SessionState::default, |p| {
            session_state(Path::new(&p), now, clocks)
        });
        // A session that ended its turn on its own sub-agents or background jobs (`wait-local-jobs-done`) reads
        // working while they run and its file does not grow: it waits, it is not stalled. A stuck tool call is still one.
        if state.hung.is_some_and(|h| h.kind == HungKind::Stalled)
            && crate::idleness::local_jobs::waits_on_local_jobs(&lock(db), key, &w.name)?
        {
            state.hung = None;
        }
        match decide(episode, pane.status.as_deref(), state, clocks, now) {
            Step::Leave => {}
            Step::Recover => {
                episodes.remove(&id);
                if let Err(e) = hung_card(db, key, &w.name, None, now) {
                    tracing::info!("hung: {key} {}: card not cleared: {}", w.name, e.message());
                }
            }
            Step::Relaunch(hung) => match relaunch(db, ops, key, &w.name, &hung, now).await {
                Ok(()) => {
                    episodes.insert(
                        id,
                        HungEpisode {
                            restarted_at: now,
                            failure: None,
                            told: false,
                        },
                    );
                    out.restarted.push(w.name.clone());
                    tracing::info!("hung: {key} {}: {}, relaunched", w.name, hung.kind.name());
                }
                Err(e) => {
                    let failure = e.message().to_owned();
                    tracing::info!("hung: {key} {}: relaunch failed: {failure}", w.name);
                    let ep = HungEpisode {
                        restarted_at: now,
                        failure: Some(failure),
                        told: false,
                    };
                    run.notify(&w.name, &pane_id, &hung, ep, episodes, &mut out.told)?;
                }
            },
            Step::Tell(hung, episode) => {
                run.notify(&w.name, &pane_id, &hung, episode, episodes, &mut out.told)?;
            }
        }
    }
    Ok(out)
}

/// Drops the episodes of workspace `key`'s sessions this pass no longer watches (retired or gone), so the map does not
/// outlive them. A told one stays while its reviewer still holds a review: [`hung_all`] takes it back on every pass
/// its episode stands (and one whose holdings cannot be read stays until they can).
fn forget_unwatched(db: &Db, key: &str, watched: &[Watched], episodes: &mut HungEpisodes) {
    let prefix = format!("{key}:");
    let names: HashSet<&str> = watched.iter().map(|w| w.name.as_str()).collect();
    episodes.retain(|id, episode| {
        let Some(name) = id.strip_prefix(&prefix).filter(|n| !names.contains(n)) else {
            return true;
        };
        episode.told && !held_requests(db, key, name).is_ok_and(|held| held.is_empty())
    });
}

/// Every workspace's turn, in `wake_all`'s order: overlordd runs it after its wake pass. A reviewer overlordd could
/// not bring back (its episode told) holds no review: it goes back to the pool's queue, on every pass its episode
/// stands, so a take-back that failed is tried again and never stops the next reviewer or workspace.
pub async fn hung_all(
    db: &Mutex<Db>,
    now: &(dyn Fn() -> f64 + Send + Sync),
    ops: &dyn HungOps,
    episodes: &mut HungEpisodes,
) -> Result<HungOutcome, Error> {
    let mut all = HungOutcome::default();
    let keys = workspace_keys(&lock(db))?;
    for key in keys {
        let out = hung_idle(db, &key, now(), ops, episodes).await?;
        all.restarted
            .extend(out.restarted.iter().map(|n| format!("{key}:{n}")));
        all.told
            .extend(out.told.iter().map(|n| format!("{key}:{n}")));
        let prefix = format!("{key}:");
        let mut told: Vec<&str> = episodes
            .iter()
            .filter(|(_, episode)| episode.told)
            .filter_map(|(id, _)| id.strip_prefix(&prefix))
            .collect();
        told.sort_unstable();
        for name in told {
            if let Err(e) = take_back_from(&lock(db), &key, name, now(), &format!("{name} is hung"))
            {
                tracing::info!("hung: {key} {name}: review not taken back: {}", e.message());
            }
        }
    }
    Ok(all)
}

/// The production ops: the swarm's host, the recorded sessions, and a forced relaunch on the model the running agent
/// was started with (`keep`): a hung reviewer's relaunch cuts its review, which goes back to the head of the pool's
/// queue.
#[derive(Debug, Clone, Copy)]
pub struct SwarmHung<'s>(pub &'s Swarm);

impl PaneReader for SwarmHung<'_> {
    fn status<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionPane>> {
        PaneReader::status(self.0, pane)
    }

    fn recorded(&self, db: &Db, key: &str, name: &str) -> Option<String> {
        PaneReader::recorded(self.0, db, key, name)
    }
}

impl HungOps for SwarmHung<'_> {
    fn restart<'a>(&'a self, key: &'a str, name: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let options = SetModelOptions {
                force: true,
                keep: true,
                ..SetModelOptions::default()
            };
            set_model(self.0, key, name, "", &options).await?;
            Ok(())
        })
    }
}

/// The boot loop's `hung` pass, holding its episodes for the daemon's life.
#[derive(Debug, Default)]
pub struct HungPass {
    episodes: HungEpisodes,
}

impl Pass for HungPass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let now = || s.now();
            hung_all(&s.db, &now, &SwarmHung(s), &mut self.episodes).await?;
            Ok(())
        })
    }
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a test fails by panicking")]
mod tests {
    use super::{
        Hung, HungClocks, HungEpisode, HungKind, SessionState, Step, decide, default_timeout,
    };

    #[test]
    fn bounds_a_bash_and_an_eval_call_that_name_no_timeout() {
        assert_eq!(default_timeout("bash"), Some(3600.0));
        assert_eq!(default_timeout("eval"), Some(30.0));
        assert_eq!(default_timeout("task"), None);
    }

    const T0: f64 = 1_000_000.0;

    fn clocks() -> HungClocks {
        HungClocks {
            tool_call_grace: 60.0,
            stall: 300.0,
        }
    }

    fn hung_since(since: f64) -> SessionState {
        SessionState {
            hung: Some(Hung {
                kind: HungKind::Stalled,
                timeout: None,
                since,
            }),
            newest: Some(since),
        }
    }

    fn episode(told: bool, failure: Option<&str>) -> HungEpisode {
        HungEpisode {
            restarted_at: T0,
            failure: failure.map(str::to_owned),
            told,
        }
    }

    #[test]
    fn relaunch_a_working_hang_with_no_episode_and_ignore_one_not_working() {
        let state = hung_since(T0 - 400.0);
        let Step::Relaunch(hung) = decide(None, Some("working"), state, clocks(), T0) else {
            panic!("a first hang relaunches");
        };
        assert_eq!(Some(hung), state.hung);
        assert_eq!(decide(None, Some("idle"), state, clocks(), T0), Step::Leave);
    }

    #[test]
    fn tell_once_a_hang_after_the_relaunch_or_its_failure() {
        let again = hung_since(T0 + 10.0);
        assert!(matches!(
            decide(
                Some(episode(false, None)),
                Some("working"),
                again,
                clocks(),
                T0 + 20.0
            ),
            Step::Tell(_, _)
        ));
        assert_eq!(
            decide(
                Some(episode(true, None)),
                Some("working"),
                again,
                clocks(),
                T0 + 20.0
            ),
            Step::Leave
        );
        // An older hang, inside the stall window after the relaunch: not yet due, unless the relaunch failed.
        let older = hung_since(T0 - 10.0);
        assert_eq!(
            decide(
                Some(episode(false, None)),
                Some("working"),
                older,
                clocks(),
                T0 + 20.0
            ),
            Step::Leave
        );
        assert!(matches!(
            decide(
                Some(episode(false, Some("no pane"))),
                Some("working"),
                older,
                clocks(),
                T0 + 20.0
            ),
            Step::Tell(_, _)
        ));
        assert!(matches!(
            decide(
                Some(episode(false, None)),
                Some("working"),
                older,
                clocks(),
                T0 + 300.0
            ),
            Step::Tell(_, _)
        ));
    }

    #[test]
    fn recover_when_moving_past_the_stall_window_or_idle_after_new_work() {
        let moved = |newest: f64| SessionState {
            hung: None,
            newest: Some(newest),
        };
        let ep = || Some(episode(true, None));
        assert_eq!(
            decide(
                ep(),
                Some("working"),
                moved(T0 + 301.0),
                clocks(),
                T0 + 400.0
            ),
            Step::Recover
        );
        assert_eq!(
            decide(
                ep(),
                Some("working"),
                moved(T0 + 10.0),
                clocks(),
                T0 + 400.0
            ),
            Step::Leave
        );
        assert_eq!(
            decide(ep(), Some("idle"), moved(T0 + 10.0), clocks(), T0 + 400.0),
            Step::Recover
        );
        assert_eq!(
            decide(ep(), Some("idle"), moved(T0), clocks(), T0 + 400.0),
            Step::Leave
        );
        assert_eq!(
            decide(None, Some("idle"), moved(T0 + 10.0), clocks(), T0 + 400.0),
            Step::Leave
        );
    }
}
