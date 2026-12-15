//! The web app's auth without a browser: a fake Google and the sign-in a browser runs against `/api/auth/*`, so a test
//! can hold a real session. `FakeGoogle` answers in process at [`GOOGLE`], where the `OVERLORD_GOOGLE_*` overrides
//! point: it does what Google does with a code, binding each one to the PKCE challenge, redirect URI and client of the
//! authorization that granted it, so the exchange it answers proves the server kept and repeated them. The API runs
//! over `api_support`'s world, with a clock the test moves.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::api::ApiDeps;
use crate::digest::{base64url, sha256};
use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request};
use overlord_core::http::HttpRoute;
use overlord_core::{Env, FakeClock};
use overlord_db::Db;
use serde_json::{Value, json};
use tower::ServiceExt as _;

use crate::tests::api_support::{Answer, Fixture, ORIGIN, T0, app};

/// Where the fake Google answers.
pub const GOOGLE: &str = "http://google.test";
pub const CLIENT_ID: &str = "client.apps.googleusercontent.test";
pub const CLIENT_SECRET: &str = "client-s3cret";
/// The address the tests' allowlist names, and the account that signs in by default.
pub const EMAIL: &str = "ada@example.com";

/// What one authorization granted: the code's binding, and the account behind it.
#[derive(Debug, Clone)]
struct Grant {
    challenge: String,
    redirect_uri: String,
    email: String,
    verified: bool,
}

#[derive(Debug, Default)]
struct GoogleState {
    /// Codes not yet exchanged.
    codes: HashMap<String, Grant>,
    /// Access tokens the token endpoint issued.
    tokens: HashMap<String, Grant>,
    /// Every form the token endpoint was posted.
    exchanges: Vec<HashMap<String, String>>,
    /// Every code issued so far, for unique names.
    issued: usize,
    /// The token endpoint refuses every code (Google down, or the code revoked).
    refuse: bool,
}

/// Google's token and userinfo endpoints, in process.
#[derive(Debug, Clone, Default)]
pub struct FakeGoogle(Arc<Mutex<GoogleState>>);

fn reply(status: u16, body: &Value) -> http::Response<Vec<u8>> {
    http::Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(body.to_string().into_bytes())
        .unwrap()
}

/// A URL's query, decoded.
pub fn query_of(url: &str) -> HashMap<String, String> {
    url::Url::parse(url)
        .unwrap()
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

impl FakeGoogle {
    fn route(&self) -> HttpRoute {
        let google = self.clone();
        HttpRoute::from_fn(move |request| google.answer(&request))
    }

    fn answer(&self, request: &http::Request<Vec<u8>>) -> http::Response<Vec<u8>> {
        let mut state = self.0.lock().unwrap();
        match (request.method().as_str(), request.uri().path()) {
            ("POST", "/token") => {
                let form: HashMap<String, String> =
                    serde_urlencoded::from_bytes(request.body()).unwrap();
                state.exchanges.push(form.clone());
                let field = |k: &str| form.get(k).map_or("", String::as_str);
                let grant = state.codes.remove(field("code"));
                let fits = |g: &Grant| {
                    !state.refuse
                        && field("client_id") == CLIENT_ID
                        && field("client_secret") == CLIENT_SECRET
                        && field("grant_type") == "authorization_code"
                        && field("redirect_uri") == g.redirect_uri
                        && base64url(&sha256(field("code_verifier").as_bytes())) == g.challenge
                };
                match grant {
                    Some(grant) if fits(&grant) => {
                        let access = format!("at-{}", field("code"));
                        state.tokens.insert(access.clone(), grant);
                        reply(
                            200,
                            &json!({ "access_token": access, "token_type": "Bearer", "expires_in": 3599 }),
                        )
                    }
                    _ => reply(400, &json!({ "error": "invalid_grant" })),
                }
            }
            ("GET", "/userinfo") => {
                let bearer = request
                    .headers()
                    .get("authorization")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.strip_prefix("Bearer "))
                    .unwrap_or("");
                match state.tokens.get(bearer) {
                    Some(grant) => reply(
                        200,
                        &json!({ "sub": "1", "email": grant.email, "email_verified": grant.verified }),
                    ),
                    None => reply(401, &json!({ "error": "invalid_token" })),
                }
            }
            _ => reply(404, &json!({ "error": "not_found" })),
        }
    }

    /// The consent screen: `email` grants the authorization `url` asks for (the start's `Location`), so Google issues
    /// a code bound to its challenge and redirect URI. The query Google sends back: `(code, state)`.
    pub fn consent(&self, url: &str, email: &str, verified: bool) -> (String, String) {
        assert!(url.starts_with(&format!("{GOOGLE}/auth?")), "{url}");
        let query = query_of(url);
        assert_eq!(query["client_id"], CLIENT_ID);
        assert_eq!(query["response_type"], "code");
        assert_eq!(query["scope"], "openid email");
        assert_eq!(query["code_challenge_method"], "S256");
        let mut state = self.0.lock().unwrap();
        state.issued += 1;
        let code = format!("code-{}", state.issued);
        state.codes.insert(
            code.clone(),
            Grant {
                challenge: query["code_challenge"].clone(),
                redirect_uri: query["redirect_uri"].clone(),
                email: email.to_owned(),
                verified,
            },
        );
        (code, query["state"].clone())
    }

    /// Every form the token endpoint was posted, in order.
    pub fn exchanges(&self) -> Vec<HashMap<String, String>> {
        self.0.lock().unwrap().exchanges.clone()
    }

    /// From now on, every code is refused at the token endpoint.
    pub fn refuse_codes(&self) {
        self.0.lock().unwrap().refuse = true;
    }
}

/// The API over a fresh `baseDb()` world, its web app `testWeb`'s, Google faked, `EMAIL` allowed, on a clock the test
/// moves.
pub struct Server {
    #[expect(
        dead_code,
        reason = "holds the world (its temp dirs) for the server's life"
    )]
    pub fixture: Fixture,
    pub app: Router,
    pub clock: FakeClock,
    pub db: Db,
    /// The environment the API reads: its `overlordd.json` is the test's to edit.
    pub env: Env,
    pub google: FakeGoogle,
}

impl Server {
    /// `serve(trustedProxy?)`.
    pub fn new(trusted_proxy: Option<&str>) -> Server {
        Server::with(trusted_proxy, |_, _| {})
    }

    /// The server, after `prepare` saw its fixture (to add rows before the first request) and its deps.
    pub fn with(
        trusted_proxy: Option<&str>,
        prepare: impl FnOnce(&Fixture, &mut ApiDeps),
    ) -> Server {
        let fixture = Fixture::new();
        let clock = FakeClock::new(T0);
        let google = FakeGoogle::default();
        let mut deps: ApiDeps = fixture.deps();
        deps.clock = Arc::new(clock.clone());
        deps.env = deps
            .env
            .clone()
            .with("OVERLORD_AUTH_ALLOW", EMAIL)
            .with("OVERLORD_GOOGLE_CLIENT_ID", CLIENT_ID)
            .with("OVERLORD_GOOGLE_CLIENT_SECRET", CLIENT_SECRET)
            .with("OVERLORD_GOOGLE_AUTH_URL", format!("{GOOGLE}/auth"))
            .with("OVERLORD_GOOGLE_TOKEN_URL", format!("{GOOGLE}/token"))
            .with("OVERLORD_GOOGLE_USERINFO_URL", format!("{GOOGLE}/userinfo"))
            .with_http_route(GOOGLE, google.route());
        let mut web = Fixture::web();
        web.trusted_proxy = trusted_proxy.map(str::to_owned);
        deps.web = Some(web);
        prepare(&fixture, &mut deps);
        let db = fixture.open_db();
        let env = deps.env.clone();
        Server {
            app: app(deps),
            fixture,
            clock,
            db,
            env,
            google,
        }
    }

    pub fn advance(&self, seconds: f64) {
        self.clock.advance(Duration::from_secs_f64(seconds));
    }

    /// One request from 127.0.0.1 with exactly `headers`.
    pub async fn raw(
        &self,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<&str>,
    ) -> Answer {
        let mut req = Request::builder().method(method).uri(path);
        for (name, value) in headers {
            req = req.header(*name, *value);
        }
        let mut req = req
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_owned())))
            .unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 50_000))));
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        Answer {
            status,
            headers,
            text: String::from_utf8_lossy(&bytes).into_owned(),
        }
    }

    /// A browser's POST: JSON, from `ORIGIN`, `headers` added (or replacing those).
    pub async fn post(&self, path: &str, body: &Value, headers: &[(&str, &str)]) -> Answer {
        let mut all: Vec<(&str, &str)> =
            vec![("content-type", "application/json"), ("origin", ORIGIN)];
        for (name, value) in headers {
            all.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
            all.push((name, value));
        }
        self.raw(Method::POST, path, &all, Some(&body.to_string()))
            .await
    }

    /// A GET with `headers`.
    pub async fn get(&self, path: &str, headers: &[(&str, &str)]) -> Answer {
        self.raw(Method::GET, path, headers, None).await
    }

    /// The sign-in's start, as the login card's link navigates to it on `host`: its 302 to Google.
    pub async fn start(&self, host: &str, redirect: Option<&str>) -> Answer {
        let path = redirect.map_or_else(
            || "/api/auth/google/start".to_owned(),
            |to| {
                format!(
                    "/api/auth/google/start?{}",
                    overlord_core::http::urlencode(&[("redirect", to)])
                )
            },
        );
        self.get(&path, &[("host", host)]).await
    }

    /// Google's consent for `email` to the authorization a start on `host` sent the browser to: `(code, state)`.
    pub async fn consented(&self, host: &str, email: &str, verified: bool) -> (String, String) {
        let started = self.start(host, None).await;
        assert_eq!(started.status, 302, "{}", started.text);
        self.google
            .consent(started.header("location").unwrap(), email, verified)
    }

    /// Google's redirect back, carrying `code` and `state`, on `host`.
    pub async fn callback(&self, host: &str, code: &str, state: &str) -> Answer {
        let query = overlord_core::http::urlencode(&[("code", code), ("state", state)]);
        self.get(
            &format!("/api/auth/google/callback?{query}"),
            &[("host", host)],
        )
        .await
    }

    /// A whole sign-in of `email` on localhost, as a browser runs it: the callback's answer.
    pub async fn sign_in_as(&self, email: &str, verified: bool) -> Answer {
        let host = "localhost:7380";
        let (code, state) = self.consented(host, email, verified).await;
        self.callback(host, &code, &state).await
    }

    /// `EMAIL` signed in: the session a browser then holds.
    pub async fn signed_in(&self) -> Login {
        login_of(&self.sign_in_as(EMAIL, true).await)
    }
}

/// The session a granted sign-in set, from its cookies.
pub fn login_of(answer: &Answer) -> Login {
    assert!(
        answer.status == 302 || answer.status == 200,
        "{} {}",
        answer.status,
        answer.text
    );
    let sid = sid_of(answer);
    assert_ne!(sid, "", "{:?}", answer.headers);
    Login {
        csrf: cookie_of(answer, "overlord_csrf"),
        sid,
    }
}

/// A logged-in browser's session id and CSRF token.
#[derive(Debug, Clone)]
pub struct Login {
    pub sid: String,
    pub csrf: String,
}

impl Login {
    /// The `cookie` header a browser sends.
    pub fn cookie(&self) -> String {
        format!("overlord_sid={}", self.sid)
    }
}

/// The non-empty value a `set-cookie` header gives cookie `name`; empty when none.
pub fn cookie_of(answer: &Answer, name: &str) -> String {
    let prefix = format!("{name}=");
    answer
        .headers
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|c| c.strip_prefix(prefix.as_str()))
        .map(|rest| rest.split(';').next().unwrap_or(""))
        .find(|v| !v.is_empty())
        .unwrap_or("")
        .to_owned()
}

/// The non-empty session id a `set-cookie` header carries; empty when none.
pub fn sid_of(answer: &Answer) -> String {
    cookie_of(answer, "overlord_sid")
}
