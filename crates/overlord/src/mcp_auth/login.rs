//! The MCP logins overlordd has omp run, one per server at a time, so the page that started one returns at once and
//! any page (another tab, a reload, another machine) sees where it stands: **waiting** at omp's authorization URL, or
//! **failed** with omp's words. A completed login leaves nothing here: the server's row turns Mounted.
//!
//! The browser that opens the authorization URL may run on another machine than overlordd (a server reached from a
//! laptop): the authorization server then sends it to omp's redirect URI on *the browser's* loopback, where nothing
//! listens. The address that page shows (`http://localhost:<port>/callback?code=…&state=…`) is pasted back, and
//! [`McpLogins::relay`] hands its query to omp's own listener, on this machine's loopback, at the redirect URI omp put
//! in its authorization URL (RFC 6749 §4.1.1 `redirect_uri` and `state`). omp checks the state, exchanges the code and
//! stores the tokens as when the browser reaches it directly (the browser and overlordd on one Mac); overlordd only
//! forwards the redirect and never holds a code or a token past that one request.

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use overlord_core::clock::Clock;
use overlord_core::http::HttpClient;
use overlord_core::{Env, Error};
use url::Url;

use crate::rpc::backend::BoxFuture;

/// How long omp's listener may take to answer a relayed redirect (its own answer comes before the token exchange).
const RELAY_BOUND: Duration = Duration::from_secs(15);

/// How a login ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginEnd {
    /// omp stored the tokens; `connected`: omp's own connection to the server came up with them.
    Done { connected: bool },
    /// The login failed or timed out: omp's words.
    Failed(String),
}

/// A login omp started: where it waits, and its end (dropping `ended` before it resolves cancels the login).
pub struct StartedLogin {
    pub authorization_url: String,
    pub ended: Pin<Box<dyn Future<Output = LoginEnd> + Send>>,
}

impl std::fmt::Debug for StartedLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StartedLogin")
            .field("authorization_url", &self.authorization_url)
            .finish_non_exhaustive()
    }
}

/// Starts omp's login to a server of `mcp.json` (`omp_mcp::OmpLogin`); tests pass a scripted one. A refusal omp
/// answered is [`Error::Refused`] with its words.
pub trait LoginRunner: Send + Sync + std::fmt::Debug {
    fn start<'a>(&'a self, env: &'a Env, name: &'a str) -> BoxFuture<'a, StartedLogin>;
}

/// Where omp waits for the browser's redirect, read off its authorization URL: present only when that redirect URI is
/// plain HTTP on this machine's loopback, the one case a pasted address must be relayed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redirect {
    uri: Url,
    state: String,
}

/// Why a pasted address was not relayed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayRefusal {
    /// No login to that server is waiting.
    NotWaiting(String),
    /// The login's redirect does not come back to this machine's loopback: the browser reaches it itself.
    NotLoopback(String),
    /// The address is not this login's redirect.
    BadAddress(String),
    /// omp's listener did not take it.
    Listener(String),
}

impl RelayRefusal {
    pub fn message(&self) -> &str {
        match self {
            RelayRefusal::NotWaiting(m)
            | RelayRefusal::NotLoopback(m)
            | RelayRefusal::BadAddress(m)
            | RelayRefusal::Listener(m) => m,
        }
    }
}

impl Redirect {
    /// The redirect URI and state of omp's authorization URL, when the redirect is `http` to a loopback host.
    pub fn of(authorization_url: &str) -> Option<Redirect> {
        let url = Url::parse(authorization_url).ok()?;
        let param = |key: &str| {
            url.query_pairs()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.into_owned())
        };
        let uri = Url::parse(&param("redirect_uri")?).ok()?;
        let state = param("state")?;
        let loopback = matches!(
            uri.host(),
            Some(
                url::Host::Domain("localhost")
                    | url::Host::Ipv4(std::net::Ipv4Addr::LOCALHOST)
                    | url::Host::Ipv6(std::net::Ipv6Addr::LOCALHOST)
            )
        );
        (uri.scheme() == "http" && loopback && !state.is_empty()).then_some(Redirect { uri, state })
    }

    /// The request omp's listener takes for `address`, the page the browser ended on: omp's own redirect URI with that
    /// page's query. Refused unless the address carries this login's `state` and a `code` or an `error`; the host, port
    /// and path are always omp's, never the pasted ones.
    pub fn target(&self, address: &str) -> Result<Url, RelayRefusal> {
        let lead = format!(
            "Paste the whole address your browser shows once the login page sent it on (it starts with {})",
            self.uri
        );
        let pasted =
            Url::parse(address.trim()).map_err(|_| RelayRefusal::BadAddress(lead.clone()))?;
        let param = |key: &str| {
            pasted
                .query_pairs()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.into_owned())
        };
        let Some(state) = param("state") else {
            return Err(RelayRefusal::BadAddress(lead));
        };
        if state != self.state {
            return Err(RelayRefusal::BadAddress(
                "That address belongs to another login (its state is not this one's): use the page this login opened"
                    .to_owned(),
            ));
        }
        if param("code").is_none() && param("error").is_none() {
            return Err(RelayRefusal::BadAddress(
                "That address carries no authorization code: finish the login page first"
                    .to_owned(),
            ));
        }
        let mut target = self.uri.clone();
        target.set_query(pasted.query());
        Ok(target)
    }
}

/// Where a login stands, as the page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginView {
    /// omp waits at `url`; `paste`: its redirect comes back to this machine's loopback, so the address a browser
    /// elsewhere ends on can be pasted back. `since`: epoch milliseconds.
    Waiting {
        url: String,
        paste: bool,
        since: i64,
    },
    /// The last login failed: omp's words.
    Failed { error: String, since: i64 },
}

enum Slot {
    Waiting {
        ticket: u64,
        url: String,
        redirect: Option<Redirect>,
        since: i64,
        task: tokio::task::AbortHandle,
    },
    Failed {
        error: String,
        since: i64,
    },
}

/// The logins omp runs now and the last failure of each server, shared by every request (`ApiDeps::mcp_logins`).
pub struct McpLogins {
    runner: Arc<dyn LoginRunner>,
    clock: Arc<dyn Clock>,
    slots: Mutex<HashMap<String, Slot>>,
    tickets: AtomicU64,
    generation: AtomicU64,
}

impl std::fmt::Debug for McpLogins {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpLogins")
            .field("generation", &self.generation())
            .finish_non_exhaustive()
    }
}

impl McpLogins {
    pub fn new(runner: Arc<dyn LoginRunner>, clock: Arc<dyn Clock>) -> McpLogins {
        McpLogins {
            runner,
            clock,
            slots: Mutex::default(),
            tickets: AtomicU64::new(0),
            generation: AtomicU64::new(0),
        }
    }

    fn slots(&self) -> MutexGuard<'_, HashMap<String, Slot>> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Moves each time a login starts, fails or completes: the `mcp-auth` topic's print includes it.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    fn moved(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    #[allow(clippy::cast_possible_truncation, clippy::as_conversions)]
    fn now_ms(&self) -> i64 {
        (self.clock.now() * 1000.0) as i64
    }

    /// Start omp's login to `name`, replacing (and cancelling) one already waiting: the authorization URL, as soon as omp
    /// answers. The login goes on in the background; `done(connected)` runs once omp stored the tokens. A login omp
    /// could not start is kept as the server's failure and returned.
    pub async fn start(
        self: &Arc<Self>,
        env: &Env,
        name: &str,
        done: impl FnOnce(bool) + Send + 'static,
    ) -> Result<String, Error> {
        if let Some(Slot::Waiting { task, .. }) = self.slots().remove(name) {
            task.abort();
        }
        let started = match self.runner.start(env, name).await {
            Ok(started) => started,
            Err(e) => {
                let since = self.now_ms();
                self.slots().insert(
                    name.to_owned(),
                    Slot::Failed {
                        error: e.message().to_owned(),
                        since,
                    },
                );
                self.moved();
                return Err(e);
            }
        };
        let ticket = self.tickets.fetch_add(1, Ordering::SeqCst);
        let url = started.authorization_url.clone();
        let since = self.now_ms();
        {
            let mut slots = self.slots();
            let this = Arc::clone(self);
            let owned = name.to_owned();
            let task = tokio::spawn(async move {
                let end = started.ended.await;
                this.ended(&owned, ticket, &end, done);
            })
            .abort_handle();
            if let Some(Slot::Waiting { task, .. }) = slots.insert(
                name.to_owned(),
                Slot::Waiting {
                    ticket,
                    redirect: Redirect::of(&url),
                    url: url.clone(),
                    since,
                    task,
                },
            ) {
                task.abort();
            }
        }
        self.moved();
        Ok(url)
    }

    fn ended(&self, name: &str, ticket: u64, end: &LoginEnd, done: impl FnOnce(bool)) {
        {
            let mut slots = self.slots();
            if !matches!(slots.get(name), Some(Slot::Waiting { ticket: t, .. }) if *t == ticket) {
                return;
            }
            match end {
                LoginEnd::Done { .. } => {
                    slots.remove(name);
                }
                LoginEnd::Failed(error) => {
                    let since = self.now_ms();
                    slots.insert(
                        name.to_owned(),
                        Slot::Failed {
                            error: error.clone(),
                            since,
                        },
                    );
                }
            }
        }
        self.moved();
        if let LoginEnd::Done { connected } = *end {
            done(connected);
        }
    }

    /// Where the login to `name` stands, when one is waiting or the last one failed.
    pub fn view(&self, name: &str) -> Option<LoginView> {
        self.slots().get(name).map(|slot| match slot {
            Slot::Waiting {
                url,
                redirect,
                since,
                ..
            } => LoginView::Waiting {
                url: url.clone(),
                paste: redirect.is_some(),
                since: *since,
            },
            Slot::Failed { error, since } => LoginView::Failed {
                error: error.clone(),
                since: *since,
            },
        })
    }

    /// Hand `address`, the page a browser elsewhere ended on after the login to `name`, to omp's listener. omp then ends
    /// the login as if the browser had reached it: its end comes through [`McpLogins::view`] and the topic.
    pub async fn relay(&self, env: &Env, name: &str, address: &str) -> Result<(), RelayRefusal> {
        let redirect = match self.slots().get(name) {
            Some(Slot::Waiting { redirect, url, .. }) => redirect.clone().ok_or_else(|| {
                RelayRefusal::NotLoopback(format!(
                    "The login to {name} does not come back to this machine (its authorization URL is {url}): your browser reaches its redirect itself"
                ))
            })?,
            _ => {
                return Err(RelayRefusal::NotWaiting(format!(
                    "No login to {name} is waiting: start one with Log in"
                )));
            }
        };
        let target = redirect.target(address)?;
        let reply = HttpClient::loopback(env)
            .raw("GET", target.as_str(), &[], None, Some(RELAY_BOUND))
            .await
            .map_err(|e| {
                RelayRefusal::Listener(format!(
                    "omp's login listener at {} did not answer: {e}",
                    target.origin().ascii_serialization()
                ))
            })?;
        if (200..300).contains(&reply.status) {
            Ok(())
        } else {
            Err(RelayRefusal::Listener(format!(
                "omp's login listener refused the address (HTTP {})",
                reply.status
            )))
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use std::sync::{Arc, Mutex};

    use overlord_core::clock::FakeClock;
    use overlord_core::http::HttpRoute;
    use overlord_core::{Env, Error};
    use tokio::sync::oneshot;

    use super::{
        LoginEnd, LoginRunner, LoginView, McpLogins, Redirect, RelayRefusal, StartedLogin,
    };
    use crate::rpc::backend::BoxFuture;

    const AUTHORIZE: &str = "https://auth.example/authorize?client_id=c&redirect_uri=http%3A%2F%2Flocalhost%3A3334%2Fcallback&state=s1&code_challenge=x";

    /// omp as scripted: each start answers `AUTHORIZE` (or the refusal set) and ends when the test sends its end.
    #[derive(Debug, Default)]
    struct Scripted {
        refuse: Mutex<Option<String>>,
        ends: Mutex<Vec<oneshot::Sender<LoginEnd>>>,
    }

    impl LoginRunner for Scripted {
        fn start<'a>(&'a self, _: &'a Env, _: &'a str) -> BoxFuture<'a, StartedLogin> {
            let refused = self.refuse.lock().unwrap().clone();
            let (send, receive) = oneshot::channel();
            self.ends.lock().unwrap().push(send);
            Box::pin(async move {
                if let Some(why) = refused {
                    return Err(Error::refused(why));
                }
                Ok(StartedLogin {
                    authorization_url: AUTHORIZE.to_owned(),
                    ended: Box::pin(async move {
                        receive
                            .await
                            .unwrap_or_else(|_| LoginEnd::Failed("cancelled".to_owned()))
                    }),
                })
            })
        }
    }

    impl Scripted {
        fn end(&self, at: usize, end: LoginEnd) {
            let send = std::mem::replace(&mut self.ends.lock().unwrap()[at], oneshot::channel().0);
            send.send(end).ok();
        }
    }

    fn logins(omp: &Arc<Scripted>) -> Arc<McpLogins> {
        Arc::new(McpLogins::new(
            Arc::<Scripted>::clone(omp),
            Arc::new(FakeClock::new(1_000.0)),
        ))
    }

    async fn settle() {
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test]
    async fn a_login_waits_at_omps_url_then_completes_into_nothing_and_runs_done_once() {
        let omp = Arc::new(Scripted::default());
        let logins = logins(&omp);
        let done = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&done);
        let url = logins
            .start(&Env::for_tests(), "cal", move |connected| {
                seen.lock().unwrap().push(connected);
            })
            .await
            .unwrap();
        assert_eq!(url, AUTHORIZE);
        assert_eq!(
            logins.view("cal"),
            Some(LoginView::Waiting {
                url: AUTHORIZE.to_owned(),
                paste: true,
                since: 1_000_000
            })
        );
        let moved = logins.generation();
        omp.end(0, LoginEnd::Done { connected: true });
        settle().await;
        assert_eq!(logins.view("cal"), None, "a completed login leaves nothing");
        assert_eq!(*done.lock().unwrap(), [true]);
        assert!(logins.generation() > moved, "its end moves the topic");
    }

    #[tokio::test]
    async fn a_failed_or_refused_login_stays_as_omps_words_and_a_new_start_cancels_the_old_one() {
        let omp = Arc::new(Scripted::default());
        let logins = logins(&omp);
        let env = Env::for_tests();
        logins.start(&env, "cal", |_| {}).await.unwrap();
        omp.end(0, LoginEnd::Failed("OAuth flow timed out".to_owned()));
        settle().await;
        assert_eq!(
            logins.view("cal"),
            Some(LoginView::Failed {
                error: "OAuth flow timed out".to_owned(),
                since: 1_000_000
            })
        );

        let done = Arc::new(Mutex::new(0));
        let seen = Arc::clone(&done);
        logins
            .start(&env, "cal", move |_| *seen.lock().unwrap() += 1)
            .await
            .unwrap();
        logins.start(&env, "cal", |_| {}).await.unwrap();
        // The replaced login's end comes late: it changes nothing.
        omp.end(1, LoginEnd::Done { connected: true });
        settle().await;
        assert!(matches!(
            logins.view("cal"),
            Some(LoginView::Waiting { .. })
        ));
        assert_eq!(*done.lock().unwrap(), 0);

        *omp.refuse.lock().unwrap() = Some("cal: client_id required".to_owned());
        let refused = logins.start(&env, "cal", |_| {}).await.unwrap_err();
        assert_eq!(refused.message(), "cal: client_id required");
        assert!(
            matches!(logins.view("cal"), Some(LoginView::Failed { error, .. }) if error == "cal: client_id required")
        );
    }

    #[test]
    fn only_a_loopback_http_redirect_is_relayed_and_only_with_this_logins_state_and_a_code() {
        let redirect = Redirect::of(AUTHORIZE).unwrap();
        let target = redirect
            .target(" http://localhost:3334/callback?code=abc&state=s1&iss=https%3A%2F%2Fauth.example \n")
            .unwrap();
        assert_eq!(
            target.as_str(),
            "http://localhost:3334/callback?code=abc&state=s1&iss=https%3A%2F%2Fauth.example"
        );
        // The pasted host never matters: the request goes to omp's own redirect URI.
        let elsewhere = redirect
            .target("http://evil.example:80/steal?code=abc&state=s1")
            .unwrap();
        assert_eq!(
            elsewhere.origin().ascii_serialization(),
            "http://localhost:3334"
        );
        assert!(
            redirect
                .target("http://localhost:3334/callback?error=access_denied&state=s1")
                .is_ok()
        );
        for bad in [
            "abc",
            "http://localhost:3334/callback?code=abc",
            "http://localhost:3334/callback?code=abc&state=other",
            "http://localhost:3334/callback?state=s1",
        ] {
            assert!(
                matches!(redirect.target(bad), Err(RelayRefusal::BadAddress(_))),
                "{bad}"
            );
        }
        assert_eq!(
            Redirect::of(
                "https://auth.example/a?redirect_uri=https%3A%2F%2Fapp.example%2Fcb&state=s"
            ),
            None,
            "a redirect the browser reaches itself"
        );
        assert!(
            Redirect::of(
                "https://auth.example/a?redirect_uri=http%3A%2F%2F127.0.0.1%3A9%2Fcb&state=s"
            )
            .is_some()
        );
        assert_eq!(Redirect::of("https://auth.example/a?state=s"), None);
    }

    #[tokio::test]
    async fn a_pasted_address_reaches_omps_listener_only_while_its_login_waits() {
        let omp = Arc::new(Scripted::default());
        let logins = logins(&omp);
        let env = Env::for_tests();
        let refused = logins
            .relay(
                &env,
                "cal",
                "http://localhost:3334/callback?code=a&state=s1",
            )
            .await;
        assert!(matches!(refused, Err(RelayRefusal::NotWaiting(_))));

        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&asked);
        env.http_routes().serve(
            "http://localhost:3334",
            HttpRoute::from_fn(move |request| {
                seen.lock().unwrap().push(request.uri().to_string());
                http::Response::builder()
                    .status(200)
                    .body(b"ok".to_vec())
                    .unwrap()
            }),
        );
        logins.start(&env, "cal", |_| {}).await.unwrap();
        logins
            .relay(
                &env,
                "cal",
                "http://localhost:3334/callback?code=a&state=s1",
            )
            .await
            .unwrap();
        assert_eq!(
            *asked.lock().unwrap(),
            ["http://localhost:3334/callback?code=a&state=s1"]
        );
        let wrong = logins
            .relay(
                &env,
                "cal",
                "http://localhost:3334/callback?code=a&state=s2",
            )
            .await;
        assert!(matches!(wrong, Err(RelayRefusal::BadAddress(_))));

        env.http_routes().serve(
            "http://localhost:3334",
            HttpRoute::from_fn(|_| {
                http::Response::builder()
                    .status(500)
                    .body(Vec::new())
                    .unwrap()
            }),
        );
        let listener = logins
            .relay(
                &env,
                "cal",
                "http://localhost:3334/callback?code=a&state=s1",
            )
            .await
            .unwrap_err();
        assert_eq!(
            listener,
            RelayRefusal::Listener(
                "omp's login listener refused the address (HTTP 500)".to_owned()
            )
        );
    }
}
