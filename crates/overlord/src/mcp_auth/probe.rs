//! Where each HTTP server of `mcp.json` stands, as omp says it. [`probe`] asks omp of every server in one contained omp
//! (the `mcp-logins` pass: that very connection renews a token omp holds). [`McpProbes`] keeps omp's last answer on each
//! server for the Settings page, which never waits on omp: [`McpProbes::standing`] answers at once from what is kept and
//! asks omp again in the background, one omp per server bounded by [`PROBE_BOUND`], so one hung server holds neither the
//! page nor the other rows. Each kept answer moves [`McpProbes::generation`], which the change stream's `mcp-auth` topic
//! reads, so the page reads the list again and shows that row's answer.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use overlord_core::Env;
use overlord_core::clock::Clock;
use overlord_core::exec::Exec;
use overlord_core::version::agent_dir;
use serde::Serialize;
use utoipa::ToSchema;

use super::config::{HttpServer, http_servers, mcp_config_file};
use super::omp_mcp::{Probe, ask as ask_omp};

/// How long one server's probe for the page may take before its row says it did not answer.
pub const PROBE_BOUND: Duration = Duration::from_secs(15);
/// How long a kept answer stands before a read asks omp again (showing the kept one meanwhile).
pub const FRESH_FOR: Duration = Duration::from_secs(60);

/// Where an HTTP server of `mcp.json` stands: `none` (an entry sending an `Authorization` of its own: no login to do),
/// `connected` (omp connected it with what it holds, a renewed token included), `needs-login` (omp was refused with an
/// authentication challenge: no login, an expired one, a revoked one), `error`, or `checking` (only in
/// [`McpProbes::standing`]: omp has not answered for it yet).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum LoginState {
    None,
    Connected,
    NeedsLogin,
    Error,
    Checking,
}

/// One HTTP server of `mcp.json` and where it stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServerState {
    pub name: String,
    pub url: String,
    pub state: LoginState,
    /// Why the server could not be asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// `server` as omp's `probe` says it, or as needing no probe (an `Authorization` of its own).
fn state_of(server: HttpServer, probe: Option<&Probe>) -> ServerState {
    let (state, error) = if server.authorized {
        (LoginState::None, None)
    } else {
        match probe {
            Some(Probe::Open { .. }) => (LoginState::Connected, None),
            Some(Probe::NeedsLogin) => (LoginState::NeedsLogin, None),
            Some(Probe::Failed(why)) => (LoginState::Error, Some(why.clone())),
            None => (LoginState::Error, Some("omp gave no answer".to_owned())),
        }
    };
    ServerState {
        name: server.name,
        url: server.url,
        state,
        error,
    }
}

/// Each HTTP server and where it stands, as omp says, all asked of one omp: an entry sending an `Authorization` of its
/// own has no login to do (omp turns its OAuth off for it); any other is asked of omp (`/mcp test`, through
/// [`ask_omp`]), which renews an expiring token before it connects and reports a 401 with an authentication challenge
/// as a login to do.
pub async fn probe(env: &Env, exec: &dyn Exec) -> Vec<ServerState> {
    let listed = http_servers(&agent_dir(env));
    let asked = asked_of(&listed);
    let answers = ask_omp(env, exec, &asked).await;
    listed
        .into_iter()
        .map(|server| {
            let probe = answers.get(&server.name);
            state_of(server, probe)
        })
        .collect()
}

/// The servers only omp can say anything of: those without an `Authorization` of their own.
fn asked_of(listed: &[HttpServer]) -> Vec<String> {
    listed
        .iter()
        .filter(|server| !server.authorized)
        .map(|server| server.name.clone())
        .collect()
}

/// The print of `mcp.json` an answer was taken under: a change of the file makes every kept answer old.
fn config_print(env: &Env) -> u64 {
    let mut h = DefaultHasher::new();
    std::fs::read(mcp_config_file(&agent_dir(env)))
        .unwrap_or_default()
        .hash(&mut h);
    h.finish()
}

/// One probe's answer and when it came.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub probe: Probe,
    /// Epoch milliseconds.
    pub at_ms: i64,
}

/// A server as the page shows it: its [`ServerState`] from the last answer kept (`checking` when there is none yet),
/// whether omp is being asked of it now, the tools omp listed and when that answer came (epoch milliseconds).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Standing {
    pub server: ServerState,
    pub checking: bool,
    pub tools: Option<u32>,
    pub checked_at: Option<i64>,
}

#[derive(Debug, Default)]
struct Slot {
    last: Option<Answer>,
    /// The `mcp.json` print `last` was taken under.
    config: u64,
    /// When `last` came, on the clock's monotonic time.
    at: Duration,
    /// False once a login completed after `last`: it is asked again.
    fresh: bool,
    /// The probe running now: its ticket and the print it runs under. Only that ticket's answer is kept.
    running: Option<(u64, u64)>,
}

/// omp's kept answers, by server name, shared by every request (`ApiDeps::mcp_probes`).
pub struct McpProbes {
    exec: Arc<dyn Exec>,
    clock: Arc<dyn Clock>,
    slots: Mutex<HashMap<String, Slot>>,
    tickets: AtomicU64,
    generation: AtomicU64,
}

impl std::fmt::Debug for McpProbes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpProbes")
            .field("generation", &self.generation())
            .finish_non_exhaustive()
    }
}

impl McpProbes {
    pub fn new(exec: Arc<dyn Exec>, clock: Arc<dyn Clock>) -> McpProbes {
        McpProbes {
            exec,
            clock,
            slots: Mutex::default(),
            tickets: AtomicU64::new(0),
            generation: AtomicU64::new(0),
        }
    }

    fn slots(&self) -> MutexGuard<'_, HashMap<String, Slot>> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Moves each time an answer is kept or a login completed: the `mcp-auth` topic's print includes it.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// omp completed a login to `name`: its row shows the server connected at once when omp's own connection came up
    /// with the new tokens (`connected`), and omp is asked again at the next read either way (a probe started before
    /// the login is not kept). The page's topic moves.
    pub fn logged_in(&self, name: &str, connected: bool) {
        #[allow(clippy::cast_possible_truncation, clippy::as_conversions)]
        let at_ms = (self.clock.now() * 1000.0) as i64;
        {
            let mut slots = self.slots();
            let slot = slots.entry(name.to_owned()).or_default();
            if connected {
                slot.last = Some(Answer {
                    probe: Probe::Open { tools: None },
                    at_ms,
                });
            }
            slot.fresh = false;
            slot.running = None;
        }
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    /// Each HTTP server of `mcp.json` as the page shows it, never waiting on omp: a server with no answer, an old one,
    /// one taken under another `mcp.json` or before a login gets a probe started in the background. Servers no longer
    /// listed are forgotten. Spawns on the current tokio runtime.
    pub fn standing(self: &Arc<Self>, env: &Env) -> Vec<Standing> {
        let listed = http_servers(&agent_dir(env));
        let asked = asked_of(&listed);
        let config = config_print(env);
        let now = self.clock.monotonic();
        let mut slots = self.slots();
        slots.retain(|name, _| asked.contains(name));
        listed
            .into_iter()
            .map(|server| {
                let Some(slot) = asked
                    .contains(&server.name)
                    .then(|| slots.entry(server.name.clone()).or_default())
                else {
                    return Standing {
                        server: state_of(server, None),
                        checking: false,
                        tools: None,
                        checked_at: None,
                    };
                };
                let current = slot.last.is_some()
                    && slot.fresh
                    && slot.config == config
                    && now.saturating_sub(slot.at) < FRESH_FOR;
                if !current && slot.running.map(|(_, under)| under) != Some(config) {
                    let ticket = self.tickets.fetch_add(1, Ordering::SeqCst);
                    slot.running = Some((ticket, config));
                    self.start(env, &server.name, ticket, config);
                }
                let checking = slot.running.is_some();
                match &slot.last {
                    Some(answer) => Standing {
                        tools: match answer.probe {
                            Probe::Open { tools } => tools,
                            _ => None,
                        },
                        checked_at: Some(answer.at_ms),
                        server: state_of(server, Some(&answer.probe)),
                        checking,
                    },
                    None => Standing {
                        server: ServerState {
                            name: server.name,
                            url: server.url,
                            state: LoginState::Checking,
                            error: None,
                        },
                        checking,
                        tools: None,
                        checked_at: None,
                    },
                }
            })
            .collect()
    }

    /// Each HTTP server and where it stands, waiting for omp: every server asked at once, each in an omp of its own
    /// bounded by [`PROBE_BOUND`]; the answers are kept for [`McpProbes::standing`].
    pub async fn servers(&self, env: &Env) -> Vec<ServerState> {
        let listed = http_servers(&agent_dir(env));
        let asked = asked_of(&listed);
        let config = config_print(env);
        let tickets: Vec<u64> = {
            let mut slots = self.slots();
            asked
                .iter()
                .map(|name| {
                    let ticket = self.tickets.fetch_add(1, Ordering::SeqCst);
                    slots.entry(name.clone()).or_default().running = Some((ticket, config));
                    ticket
                })
                .collect()
        };
        let answers = futures_util::future::join_all(
            asked
                .iter()
                .zip(tickets)
                .map(|(name, ticket)| self.probe(env.clone(), name.clone(), ticket, config)),
        )
        .await;
        let answers: HashMap<String, Answer> = asked.into_iter().zip(answers).collect();
        listed
            .into_iter()
            .map(|server| {
                let probe = answers.get(&server.name).map(|a| &a.probe);
                state_of(server, probe)
            })
            .collect()
    }

    fn start(self: &Arc<Self>, env: &Env, name: &str, ticket: u64, config: u64) {
        let this = Arc::clone(self);
        let (env, name) = (env.clone(), name.to_owned());
        tokio::spawn(async move {
            this.probe(env, name, ticket, config).await;
        });
    }

    /// One server asked of its own omp, bounded by [`PROBE_BOUND`] (dropping the run kills that omp); its answer is
    /// kept unless another probe took `ticket`'s place meanwhile.
    async fn probe(&self, env: Env, name: String, ticket: u64, config: u64) -> Answer {
        let asked = async {
            ask_omp(&env, self.exec.as_ref(), std::slice::from_ref(&name))
                .await
                .remove(&name)
                .unwrap_or_else(|| Probe::Failed(format!("omp gave no answer for {name}")))
        };
        let bound = self.clock.sleep(PROBE_BOUND);
        let probe = tokio::select! {
            probe = asked => probe,
            () = bound => Probe::Failed(format!(
                "{name} did not answer omp within {} s",
                PROBE_BOUND.as_secs()
            )),
        };
        #[allow(clippy::cast_possible_truncation, clippy::as_conversions)]
        let answer = Answer {
            probe,
            at_ms: (self.clock.now() * 1000.0) as i64,
        };
        let kept = {
            let mut slots = self.slots();
            match slots.get_mut(&name) {
                Some(slot) if slot.running.map(|(t, _)| t) == Some(ticket) => {
                    slot.last = Some(answer.clone());
                    slot.config = config;
                    slot.at = self.clock.monotonic();
                    slot.fresh = true;
                    slot.running = None;
                    true
                }
                _ => false,
            }
        };
        if kept {
            self.generation.fetch_add(1, Ordering::SeqCst);
        }
        answer
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::LoginState;
    use std::pin::Pin;
    use std::sync::Arc;

    use overlord_core::clock::FakeClock;
    use overlord_core::exec::{Call, Exec, Ran};
    use overlord_core::{Env, FakeExec};
    use serde_json::json;

    use super::{FRESH_FOR, McpProbes, PROBE_BOUND, Standing};

    fn frame(server: serde_json::Value) -> String {
        super::super::omp_mcp::omp_tested(&[server])
    }

    /// An agent dir listing the HTTP servers `open` (omp connects it, 3 tools), `docs` (omp is refused with a
    /// challenge), `hung` (omp never answers) and `mine` (an Authorization of its own), and a stdio one.
    fn world() -> (tempfile::TempDir, Env, Arc<FakeExec>) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("mcp.json"),
            json!({"mcpServers": {
                "open": {"type": "http", "url": "http://127.0.0.1:1/open"},
                "docs": {"type": "http", "url": "http://127.0.0.1:1/docs"},
                "hung": {"type": "http", "url": "http://127.0.0.1:1/hung"},
                "mine": {"type": "http", "url": "http://127.0.0.1:1/mine", "headers": {"Authorization": "Bearer mine"}},
                "local": {"command": "true"},
            }})
            .to_string(),
        )
        .unwrap();
        let env = Env::for_tests().with("OVERLORD_AGENT_DIR", dir.path().to_string_lossy());
        let omp = Arc::new(
            FakeExec::new()
                .on(
                    "--only-mcp open",
                    Ran::ok(frame(json!({"name": "open", "state": "open", "tools": 3}))),
                )
                .on(
                    "--only-mcp docs",
                    Ran::ok(frame(json!({"name": "docs", "state": "needs_login"}))),
                ),
        );
        (dir, env, omp)
    }

    fn probes(omp: &Arc<FakeExec>, clock: &FakeClock) -> Arc<McpProbes> {
        Arc::new(McpProbes::new(
            Arc::new(Delegating(Arc::clone(omp))),
            Arc::new(clock.clone()),
        ))
    }

    /// The scripted omp, shared so a test reads the calls it made, except that it never answers for a server named `hung`.
    #[derive(Debug)]
    struct Delegating(Arc<FakeExec>);

    impl Exec for Delegating {
        fn run(&self, call: &Call) -> Ran {
            self.0.run(call)
        }

        fn run_async<'a>(
            &'a self,
            call: &'a Call,
        ) -> Pin<Box<dyn Future<Output = Ran> + Send + 'a>> {
            if call.argv.iter().any(|arg| arg == "hung") {
                Box::pin(std::future::pending())
            } else {
                Box::pin(std::future::ready(self.0.run(call)))
            }
        }
    }

    fn row<'a>(rows: &'a [Standing], name: &str) -> &'a Standing {
        rows.iter().find(|s| s.server.name == name).unwrap()
    }

    fn asks(omp: &FakeExec) -> usize {
        omp.calls().len()
    }

    async fn settle() {
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test]
    async fn a_hung_server_never_holds_the_read_nor_the_other_rows_and_fails_alone_at_the_bound() {
        let (_dir, env, omp) = world();
        let clock = FakeClock::new(1_000.0);
        let probes = probes(&omp, &clock);

        let first = probes.standing(&env);
        assert_eq!(row(&first, "open").server.state, LoginState::Checking);
        assert!(row(&first, "open").checking);
        assert_eq!(row(&first, "hung").server.state, LoginState::Checking);
        assert_eq!(row(&first, "mine").server.state, LoginState::None);
        assert!(!row(&first, "mine").checking, "mine needs no probe");
        assert!(first.iter().all(|s| s.server.name != "local"));
        let moved = probes.generation();

        settle().await;
        let next = probes.standing(&env);
        let open = row(&next, "open");
        assert_eq!(
            (open.server.state, open.checking, open.tools),
            (LoginState::Connected, false, Some(3))
        );
        assert_eq!(open.checked_at, Some(1_000_000));
        assert_eq!(row(&next, "docs").server.state, LoginState::NeedsLogin);
        assert_eq!(row(&next, "hung").server.state, LoginState::Checking);
        assert!(
            probes.generation() > moved,
            "each kept answer moves the topic"
        );

        clock.advance(PROBE_BOUND);
        settle().await;
        let late = probes.standing(&env);
        let hung = row(&late, "hung");
        assert_eq!(
            (hung.server.state, hung.checking),
            (LoginState::Error, false)
        );
        assert_eq!(
            hung.server.error.as_deref(),
            Some("hung did not answer omp within 15 s")
        );
        assert_eq!(row(&late, "open").server.state, LoginState::Connected);
    }

    #[tokio::test]
    async fn a_fresh_answer_is_served_without_asking_and_an_old_edited_or_pre_login_one_while_asking_again()
     {
        let (_dir, env, omp) = world();
        let clock = FakeClock::new(1_000.0);
        let probes = probes(&omp, &clock);
        probes.standing(&env);
        settle().await;
        let asked = asks(&omp);
        assert_eq!(
            asked, 2,
            "open and docs; hung never reaches the exec's script"
        );

        let again = probes.standing(&env);
        settle().await;
        assert_eq!(asks(&omp), asked, "a fresh answer is reused");
        assert!(!row(&again, "open").checking);

        clock.advance(FRESH_FOR);
        let old = probes.standing(&env);
        assert!(row(&old, "open").checking);
        assert_eq!(
            row(&old, "open").server.state,
            LoginState::Connected,
            "the old answer stays shown meanwhile"
        );
        settle().await;
        assert_eq!(asks(&omp), asked + 2);

        let before = probes.generation();
        probes.logged_in("docs", true);
        assert!(probes.generation() > before, "a login moves the topic");
        let after_login = probes.standing(&env);
        assert!(row(&after_login, "docs").checking);
        assert_eq!(
            row(&after_login, "docs").server.state,
            LoginState::Connected,
            "omp's login connected it: the row says so while omp is asked again"
        );
        assert!(
            !row(&after_login, "open").checking,
            "another server's answer stays"
        );
        settle().await;
        assert_eq!(asks(&omp), asked + 3);

        let mcp = env.get("OVERLORD_AGENT_DIR").unwrap();
        let file = std::path::Path::new(&mcp).join("mcp.json");
        let edited = std::fs::read_to_string(&file)
            .unwrap()
            .replace("/docs", "/docs2");
        std::fs::write(&file, edited).unwrap();
        let reconfigured = probes.standing(&env);
        assert!(row(&reconfigured, "open").checking, "an edit asks again");
        settle().await;
        assert_eq!(asks(&omp), asked + 5);
    }

    #[tokio::test]
    async fn servers_waits_for_every_answer_each_bounded_and_keeps_them() {
        let (_dir, env, omp) = world();
        let clock = FakeClock::new(1_000.0);
        let probes = probes(&omp, &clock);
        let all = {
            let (probes, env) = (Arc::clone(&probes), env.clone());
            tokio::spawn(async move { probes.servers(&env).await })
        };
        // `open` and `docs` answer on their first poll and drop their sleeps: only `hung`'s is left to wait on.
        while clock.sleepers() < 1 {
            tokio::task::yield_now().await;
        }
        clock.advance(PROBE_BOUND);
        let states = all.await.unwrap();
        let state = |name: &str| states.iter().find(|s| s.name == name).unwrap().state;
        assert_eq!(state("open"), LoginState::Connected);
        assert_eq!(state("docs"), LoginState::NeedsLogin);
        assert_eq!(state("hung"), LoginState::Error);
        assert_eq!(state("mine"), LoginState::None);
        let kept = probes.standing(&env);
        assert!(!row(&kept, "open").checking, "the answers are kept");
        assert_eq!(row(&kept, "hung").server.state, LoginState::Error);
    }
}
