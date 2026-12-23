//! One dedicated Slack Socket Mode consumer, scoped to one Overlord workspace. Web API reads run on admission or
//! reconnect only. The existing blocker outbox, not this connection, owns durable owner notification.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use overlord_core::state::StateDir;
use overlord_core::{Clock, Env, Error};
use overlord_db::Db;

use super::socket::{Frame, Socket};
use super::web::{CatchUp, ReadError, Web};
use super::{
    CASE, ChannelKind, Identity, SlackTs, Target, Watched, check_target, observe, settle, slack_id,
};
use crate::daemon::compose::Runtime;
use crate::daemon::{Loop, Stop};
use crate::locks::lock;
use crate::secrets::{OVERLORD_SECRETS, read_secret};
use crate::store::blockers::{self, BlockerKind, BlockerRow, NewBlocker, WaitGeneration};

const OFFLINE: &str =
    "Slack reply wait unavailable: no connected authorized source for this target.";
const CHECKING: &str = "Watching live Slack events. Checking the bounded history window.";
const LIVE: &str = "Watching live Slack events.";
const GAP: &str =
    "Watching live Slack events. History catch-up was incomplete; a reply may have been missed.";
const LIVE_ONLY: &str =
    "Watching live Slack events. This source cannot read the history needed for catch-up.";
const LOOKBACK_MICROS: u64 = 15 * 60 * 1_000_000;
const RECONNECT_CATCH_UP: Duration = Duration::from_secs(30);
const MAX_RECONNECT_READS: usize = 16;
const FIRST_RETRY: Duration = Duration::from_secs(1);
const MAX_RETRY: Duration = Duration::from_secs(60);
const DISABLED_INTERVAL: Duration = Duration::from_hours(24);

fn unavailable() -> Error {
    Error::Unavailable(OFFLINE.to_owned())
}

/// Enabled only by an operator who already owns a dedicated app and has verified its actual event subscriptions.
/// Slack provides no scope-free subscription introspection. OAuth read scopes alone do not enable event delivery.
struct Settings {
    workspace: String,
    app: String,
    subscriptions: Vec<ChannelKind>,
}

impl Settings {
    fn read(env: &Env) -> Result<Option<Self>, Error> {
        let setting = |name| crate::config::daemon::daemon_setting(env, name);
        match (
            setting(super::WORKSPACE_SETTING)?,
            setting(super::APP_SETTING)?,
            setting(super::EVENTS_SETTING)?,
        ) {
            (None, None, None) => Ok(None),
            (Some(workspace), Some(app), Some(events)) if slack_id(&app, b"A") => {
                let subscriptions = events
                    .split(',')
                    .map(|kind| ChannelKind::from_wire(kind.trim()))
                    .collect::<Option<Vec<_>>>();
                let Some(subscriptions) = subscriptions else {
                    return Err(unavailable());
                };
                Ok(Some(Self {
                    workspace,
                    app,
                    subscriptions,
                }))
            }
            _ => Err(unavailable()),
        }
    }
}

struct Connected {
    identity: Identity,
    web: Arc<Web>,
}

struct Source {
    settings: Settings,
    online: Mutex<Option<Arc<Connected>>>,
    // Serializes bounded historical reads with other catch-up operations, never the live event/ACK path.
    history: tokio::sync::Semaphore,
}

// A daemon-side service only. A CLI process opening the same DB cannot pretend its own Slack source is listening.
static SOURCES: Mutex<BTreeMap<PathBuf, Weak<Source>>> = Mutex::new(BTreeMap::new());

fn source(env: &Env, workspace: &str) -> Result<Arc<Source>, Error> {
    let state = StateDir::resolve(env)?;
    lock(&SOURCES)
        .get(state.path())
        .and_then(Weak::upgrade)
        .filter(|source| source.settings.workspace == workspace)
        .ok_or_else(unavailable)
}

pub(crate) struct Admission {
    source: Arc<Source>,
    connected: Arc<Connected>,
    watched: Watched,
}

/// Admission requires a live connection *and* current access to the exact conversation on the same installation.
pub(crate) async fn preflight(
    env: &Env,
    workspace: &str,
    input: &str,
    now: f64,
) -> Result<Admission, Error> {
    check_target(input, now)?;
    let target = Target::parse(input).ok_or_else(unavailable)?;
    let source = source(env, workspace)?;
    let connected = lock(&source.online).clone().ok_or_else(unavailable)?;
    if connected.identity.team != target.team {
        return Err(unavailable());
    }
    let kind = connected
        .web
        .access(&target, &connected.identity)
        .await
        .map_err(|_| unavailable())?;
    if !source.settings.subscriptions.contains(&kind) {
        return Err(unavailable());
    }
    let watched = Watched {
        target,
        app: source.settings.app.clone(),
        identity: connected.identity.clone(),
        kind,
    };
    Ok(Admission {
        source,
        connected,
        watched,
    })
}

impl Admission {
    pub(crate) fn raise(
        &self,
        db: &Db,
        slug: &str,
        by: &str,
        generation: &WaitGeneration,
        now: f64,
    ) -> Result<(i64, bool), Error> {
        let online = lock(&self.source.online);
        if !online
            .as_ref()
            .is_some_and(|connected| Arc::ptr_eq(connected, &self.connected))
        {
            return Err(unavailable());
        }
        let target = serde_json::to_string(&self.watched)?;
        let prose = format!(
            "Waits for a Slack reply from {} in {}/{}{}",
            self.watched.target.sender,
            self.watched.target.team,
            self.watched.target.channel,
            self.watched
                .target
                .thread
                .map_or_else(String::new, |root| format!(" thread {root}"))
        );
        blockers::raise_for_generation(
            db,
            &self.source.settings.workspace,
            &NewBlocker {
                slug,
                kind: BlockerKind::Wait,
                name: CASE,
                target: Some(&target),
                prose: &prose,
                detail: Some(CHECKING),
                owner: None,
                raised_by: by,
                next_ts: None,
                every_s: None,
            },
            generation,
            now,
        )
    }

    /// Run once after inserting the card. This closes the declaration race between access preflight and the live
    /// listener seeing a newly armed wait. A crash here leaves the card for reconnect catch-up.
    pub(crate) async fn history(&self, now: f64) -> Result<History, Error> {
        Ok(history(
            &self.source,
            &self.connected,
            &self.watched,
            SlackTs::at(now)?,
        )
        .await)
    }

    pub(crate) fn apply_history(
        &self,
        db: &Db,
        id: i64,
        generation: &WaitGeneration,
        history: History,
        clock: &dyn Clock,
    ) -> Result<(), Error> {
        let online = lock(&self.source.online);
        if history != History::Matched
            && !online
                .as_ref()
                .is_some_and(|connected| Arc::ptr_eq(connected, &self.connected))
        {
            return Ok(());
        }
        let key = &self.source.settings.workspace;
        if let Some(row) = blockers::get(db, key, id)? {
            apply_history(db, key, &row, generation, history, clock)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum History {
    Matched,
    Complete,
    Incomplete,
    Unsupported,
    Unavailable,
}

async fn history(
    source: &Source,
    connected: &Connected,
    watched: &Watched,
    latest: SlackTs,
) -> History {
    let Ok(Ok(_permit)) =
        tokio::time::timeout(Duration::from_secs(5), source.history.acquire()).await
    else {
        return History::Incomplete;
    };
    let oldest = watched
        .target
        .after
        .max(SlackTs(latest.0.saturating_sub(LOOKBACK_MICROS)));
    if oldest >= latest {
        return History::Complete;
    }
    match connected
        .web
        .catch_up(&watched.target, &connected.identity, oldest, latest)
        .await
    {
        Ok(CatchUp::Matched) => History::Matched,
        Ok(CatchUp::Complete) if oldest == watched.target.after => History::Complete,
        Ok(CatchUp::Complete | CatchUp::Incomplete) | Err(ReadError::Transient) => {
            History::Incomplete
        }
        Err(ReadError::Unsupported) => History::Unsupported,
        Err(ReadError::Denied) => History::Unavailable,
    }
}

fn apply_history(
    db: &Db,
    key: &str,
    row: &BlockerRow,
    generation: &WaitGeneration,
    history: History,
    clock: &dyn Clock,
) -> Result<(), Error> {
    let detail = match history {
        History::Matched => {
            settle(db, key, row, generation, clock)?;
            return Ok(());
        }
        History::Complete => LIVE,
        History::Incomplete => GAP,
        History::Unsupported => LIVE_ONLY,
        History::Unavailable => OFFLINE,
    };
    if blockers::wait_generation(db, key, &row.slug)?.as_ref() == Some(generation) {
        blockers::set_text(db, key, row.id, &row.prose, Some(detail))?;
    }
    Ok(())
}

async fn recover(
    source: &Source,
    connected: &Connected,
    db: &Mutex<Db>,
    clock: &dyn Clock,
) -> Result<(), Error> {
    let key = &source.settings.workspace;
    let rows = blockers::open_named_waits(&lock(db), key, CASE)?;
    let latest = SlackTs::at(clock.now())?;
    let mut reads = 0;
    for row in rows {
        let watched = Watched::from_row(&row)?;
        let generation = blockers::wait_generation(&lock(db), key, &row.slug)?;
        let Some(generation) = generation else {
            continue;
        };
        let result = if !watched.same_source(&source.settings.app, &connected.identity)
            || !source.settings.subscriptions.contains(&watched.kind)
        {
            History::Unavailable
        } else if reads == MAX_RECONNECT_READS {
            History::Incomplete
        } else {
            reads += 1;
            match connected
                .web
                .access(&watched.target, &connected.identity)
                .await
            {
                Ok(kind) if kind == watched.kind => {
                    history(source, connected, &watched, latest).await
                }
                Err(ReadError::Transient) => History::Incomplete,
                _ => History::Unavailable,
            }
        };
        apply_history(&lock(db), key, &row, &generation, result, clock)?;
    }
    Ok(())
}

pub(crate) struct SlackReplyLoop {
    db: Mutex<Db>,
    source: Option<Arc<Source>>,
    credentials: Option<Credentials>,
    clock: Arc<dyn Clock>,
    stop: Option<Stop>,
    retry: Duration,
    interval: Duration,
}

// Deliberately neither Debug nor Serialize. These read-only credentials are held by the daemon only.
struct Credentials {
    app_token: String,
    web: Arc<Web>,
}

impl SlackReplyLoop {
    pub(crate) fn new(rt: &Runtime) -> Result<Self, Error> {
        let db = (rt.open_db)()?;
        let source = match Settings::read(&rt.env) {
            Ok(Some(settings))
                if crate::store::workspaces::assert_workspace(&db, &settings.workspace).is_ok() =>
            {
                let source = Arc::new(Source {
                    settings,
                    online: Mutex::default(),
                    history: tokio::sync::Semaphore::new(1),
                });
                lock(&SOURCES).insert(
                    StateDir::resolve(&rt.env)?.path().to_path_buf(),
                    Arc::downgrade(&source),
                );
                Some(source)
            }
            Ok(None) => None,
            Ok(Some(_)) | Err(_) => {
                tracing::warn!("Slack reply waits unavailable: invalid daemon source settings");
                None
            }
        };
        // Clear an optimistic live detail left by a crash, restart, or disabled/reassigned configuration.
        for key in crate::store::workspaces::workspace_keys(&db)? {
            mark_open(&db, &key, OFFLINE)?;
        }
        let credentials = source
            .as_ref()
            .and_then(|_| credentials(&rt.env, rt.clock.now()));
        Ok(Self {
            db: Mutex::new(db),
            source,
            credentials,
            clock: Arc::clone(&rt.clock),
            stop: None,
            retry: FIRST_RETRY,
            interval: DISABLED_INTERVAL,
        })
    }
}

fn credentials(env: &Env, now: f64) -> Option<Credentials> {
    if env.http_routes().is_sealed() || env.get("OVERLORD_UNDER_TEST").is_some() {
        return None;
    }
    let secrets = &OVERLORD_SECRETS;
    let result = (|| {
        let app_token = read_secret(env, &secrets.slack_reply_app_token, now).ok()??;
        let read_token = read_secret(env, &secrets.slack_reply_read_token, now).ok()??;
        Some(Credentials {
            app_token,
            web: Arc::new(Web::new(env, &read_token).ok()?),
        })
    })();
    if result.is_none() {
        tracing::warn!(
            "Slack reply waits unavailable: daemon needs its own authorized Slack app and read credentials"
        );
    }
    result
}

fn mark_open(db: &Db, key: &str, detail: &str) -> Result<(), Error> {
    for row in blockers::open_named_waits(db, key, CASE)? {
        blockers::set_text(db, key, row.id, &row.prose, Some(detail))?;
    }
    Ok(())
}

#[derive(Debug, Clone, Copy)]
enum ConnectionEnd {
    Retry,
    Reconnect,
    Disabled,
    Stopped,
}

impl Loop for SlackReplyLoop {
    fn name(&self) -> &'static str {
        "slack-reply"
    }
    fn interval(&self) -> Duration {
        self.interval
    }
    fn started(&mut self, stop: Stop) {
        self.stop = Some(stop);
    }

    fn pass(&mut self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(async move {
            let (Some(source), Some(credentials), Some(stop)) =
                (&self.source, &self.credentials, &self.stop)
            else {
                return;
            };
            let end = tokio::select! {
                () = stop.stopped() => ConnectionEnd::Stopped,
                end = listen(source, credentials, &self.db, self.clock.as_ref()) => end,
            };
            *lock(&source.online) = None;
            if mark_open(&lock(&self.db), &source.settings.workspace, OFFLINE).is_err() {
                tracing::warn!("Slack reply wait availability was not recorded");
            }
            match end {
                ConnectionEnd::Retry => {
                    self.interval = self.retry;
                    self.retry = self.retry.saturating_mul(2).min(MAX_RETRY);
                }
                ConnectionEnd::Reconnect => {
                    self.interval = FIRST_RETRY;
                    self.retry = FIRST_RETRY;
                }
                ConnectionEnd::Disabled => {
                    self.credentials = None;
                    self.interval = DISABLED_INTERVAL;
                    tracing::warn!(
                        "Slack reply waits unavailable: Slack refused the source or it is not dedicated to Overlord"
                    );
                }
                ConnectionEnd::Stopped => {}
            }
        })
    }
}

async fn listen(
    source: &Source,
    credentials: &Credentials,
    db: &Mutex<Db>,
    clock: &dyn Clock,
) -> ConnectionEnd {
    let identity = match credentials.web.identify().await {
        Ok(identity) if slack_id(&identity.team, b"T") && slack_id(&identity.user, b"UW") => {
            identity
        }
        Ok(_) | Err(ReadError::Denied | ReadError::Unsupported) => return ConnectionEnd::Disabled,
        Err(ReadError::Transient) => return ConnectionEnd::Retry,
    };
    let mut socket = match Socket::connect(&credentials.app_token).await {
        Ok(socket) => socket,
        Err(error) if error.is_retryable() => return ConnectionEnd::Retry,
        Err(_) => return ConnectionEnd::Disabled,
    };
    let ready = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match socket.next().await {
                Ok(Frame::Hello { app_id, .. }) if app_id != source.settings.app => {
                    break Err(ConnectionEnd::Disabled);
                }
                Ok(Frame::Hello { connections: 1, .. }) => break Ok(()),
                Ok(Frame::Hello { .. } | Frame::Envelope { .. } | Frame::Disconnect) => {
                    break Err(ConnectionEnd::Retry);
                }
                Ok(Frame::Ignored) => {}
                Err(error) if error.is_retryable() => break Err(ConnectionEnd::Retry),
                Err(_) => break Err(ConnectionEnd::Disabled),
            }
        }
    })
    .await;
    match ready {
        Ok(Ok(())) => {}
        Ok(Err(end)) => return end,
        Err(_) => return ConnectionEnd::Retry,
    }
    let connected = Arc::new(Connected {
        identity,
        web: Arc::clone(&credentials.web),
    });
    *lock(&source.online) = Some(Arc::clone(&connected));
    let recovery = async {
        if !matches!(
            tokio::time::timeout(RECONNECT_CATCH_UP, recover(source, &connected, db, clock)).await,
            Ok(Ok(()))
        ) {
            tracing::warn!("Slack reply wait reconnect catch-up did not complete");
        }
    };
    tokio::pin!(recovery);
    let mut recovering = true;
    loop {
        let frame = tokio::select! {
            frame = socket.next() => frame,
            () = &mut recovery, if recovering => { recovering = false; continue; }
        };
        match frame {
            Ok(Frame::Envelope { id, payload }) => {
                // ACK only once every matching B is committed. A partial batch can be redelivered safely.
                if !payload.is_empty()
                    && observe(
                        &lock(db),
                        &source.settings.workspace,
                        &source.settings.app,
                        &connected.identity,
                        &payload,
                        clock,
                    )
                    .is_err()
                {
                    tracing::warn!(
                        "Slack reply wait settlement failed; Socket Mode envelope not acknowledged"
                    );
                    return ConnectionEnd::Retry;
                }
                if socket.ack(&id).await.is_err() {
                    return ConnectionEnd::Retry;
                }
            }
            Ok(Frame::Disconnect) => return ConnectionEnd::Reconnect,
            Ok(Frame::Hello {
                app_id,
                connections,
            }) => {
                if app_id != source.settings.app {
                    return ConnectionEnd::Disabled;
                }
                if connections != 1 {
                    return ConnectionEnd::Retry;
                }
            }
            Ok(Frame::Ignored) => {}
            Err(error) if error.is_retryable() => return ConnectionEnd::Retry,
            Err(_) => return ConnectionEnd::Disabled,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::panic, clippy::unwrap_used)]

    use overlord_core::http::HttpRoute;

    use super::*;
    use crate::idleness::engine::fixture::{Fixture, KEY, T0};
    use crate::idleness::wake::DispatchPool;
    use crate::slack_reply::tests::{APP, TARGET, arm, identity};

    fn test_source(fx: &Fixture, api: HttpRoute) -> (Env, Arc<Source>, Arc<Connected>) {
        let env = fx
            .swarm
            .env
            .clone()
            .with_http_route("https://slack.com", api);
        let connected = Arc::new(Connected {
            identity: identity(),
            web: Arc::new(Web::new(&env, "synthetic-read-token").unwrap()),
        });
        let source = Arc::new(Source {
            settings: Settings {
                workspace: KEY.to_owned(),
                app: APP.to_owned(),
                subscriptions: vec![ChannelKind::Channel, ChannelKind::Im],
            },
            online: Mutex::new(Some(Arc::clone(&connected))),
            history: tokio::sync::Semaphore::new(1),
        });
        (env, source, connected)
    }

    #[tokio::test]
    async fn a_wrong_workspace_or_inaccessible_target_cannot_arm_a_card() {
        let fx = Fixture::new();
        let route = HttpRoute::from_fn(|req| {
            assert_eq!(req.uri().path(), "/api/conversations.info");
            http::Response::new(br#"{"ok":false,"error":"channel_not_found"}"#.to_vec())
        });
        let (env, source, _) = test_source(&fx, route);
        assert!(matches!(
            preflight(&env, KEY, TARGET, T0).await,
            Err(Error::Unavailable(_))
        ));
        lock(&SOURCES).insert(
            StateDir::resolve(&env).unwrap().path().to_path_buf(),
            Arc::downgrade(&source),
        );
        for (workspace, target) in [
            ("/wrong/workspace", TARGET),
            (
                KEY,
                "TOTHER/CEXAMPLE/USENDER/1799999998.000002/1799999998.000001",
            ),
            (KEY, TARGET),
        ] {
            assert!(matches!(
                preflight(&env, workspace, target, T0).await,
                Err(Error::Unavailable(_))
            ));
        }
        assert_eq!(
            blockers::open_named_waits(&fx.db(), KEY, CASE).unwrap(),
            Vec::<BlockerRow>::new()
        );
    }

    #[tokio::test]
    async fn reconnect_catches_an_exact_reply_from_bounded_history_but_does_not_read_an_inaccessible_dm()
     {
        let fx = Fixture::persistent();
        let id = arm(&fx.db(), TARGET, ChannelKind::Channel, "a");
        let denied = arm(
            &fx.db(),
            "TEXAMPLE/DEXAMPLE/USENDER/1799999998.000002",
            ChannelKind::Im,
            "b",
        );
        fx.reopen_db();

        let route = HttpRoute::from_fn(|req| {
            let query = req.uri().query().unwrap_or_default();
            let response = match req.uri().path() {
                "/api/conversations.info" if query == "channel=DEXAMPLE" => {
                    br#"{"ok":false,"error":"channel_not_found"}"#.as_slice()
                }
                "/api/conversations.info" => {
                    assert_eq!(query, "channel=CEXAMPLE");
                    br#"{"ok":true,"channel":{"id":"CEXAMPLE","is_channel":true,"is_private":false,"is_member":true}}"#.as_slice()
                }
                "/api/conversations.replies" => {
                    assert!(query.contains("oldest=1799999998.000002"));
                    assert!(query.contains("latest=1800000000.000000"));
                    assert!(query.contains("ts=1799999998.000001"));
                    br#"{"ok":true,"messages":[{"type":"message","user":"USENDER","ts":"1799999998.000003","thread_ts":"1799999998.000001","text":"synthetic reconnect reply"}]}"#.as_slice()
                }
                _ => panic!("unexpected Slack history read"),
            };
            http::Response::new(response.to_vec())
        });
        let (_, source, connected) = test_source(&fx, route);
        recover(&source, &connected, &fx.swarm.db, &fx.clock)
            .await
            .unwrap();
        recover(&source, &connected, &fx.swarm.db, &fx.clock)
            .await
            .unwrap();
        DispatchPool::default().tick_and_join(&fx.swarm).await;
        assert_eq!(
            blockers::get(&fx.db(), KEY, id)
                .unwrap()
                .unwrap()
                .outcome
                .as_deref(),
            Some(super::super::REPLY_ARRIVED)
        );
        let denied = blockers::get(&fx.db(), KEY, denied).unwrap().unwrap();
        assert_eq!(denied.detail.as_deref(), Some(OFFLINE));
        assert!(denied.cleared_ts.is_none());
        let sent = fx.sent();
        let [(owner, notice)] = sent.as_slice() else {
            panic!("expected one wake: {sent:?}")
        };
        assert_eq!(owner, "Ann");
        assert!(!notice.contains("synthetic reconnect reply"));
    }
}
