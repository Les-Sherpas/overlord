//! A fake Mimic pool for the account tests: its accounts, a sign-in it waits on, its `/status`, and its account routes
//! (`POST /oauth/start`, `POST /oauth/finish`, `PATCH|DELETE /accounts/{id}`, `PUT /accounts/order`) as proxyd answers
//! them, under `/control` as a hub's network router serves them, or at the root as the control API on its own host
//! does. Every request must carry the pool's key; a hub refuses another with `401` and `x-mimic-hub-refused: 1`.
//! Answered in process on its own origin of a test's network.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use overlord_core::Env;
use overlord_core::http::HttpRoute;
use serde_json::{Value, json};

/// The fake hub's instance key, overlordd's `mimic-key`.
pub const POOL_KEY: &str = "sk-hub-pool-key";

/// One account of the pool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolAccount {
    pub id: String,
    pub label: String,
    pub enabled: bool,
}

/// One request the pool received: method, path, JSON body (`Null` without one).
#[derive(Debug, Clone, PartialEq)]
pub struct PoolRequest {
    pub method: String,
    pub path: String,
    pub body: Value,
}

#[derive(Debug, Default)]
struct PoolState {
    accounts: Vec<PoolAccount>,
    /// The state of the sign-in it waits on.
    pending: Option<String>,
    starts: u32,
    requests: Vec<PoolRequest>,
    /// Its account routes answer 404 with no body: a Mimic that serves none.
    no_routes: bool,
}

/// The fake.
#[derive(Debug, Clone)]
pub struct FakePool {
    origin: String,
    state: Arc<Mutex<PoolState>>,
}

impl FakePool {
    /// A pool holding `accounts` (`(id, label)`, all on), served on `env`'s network, its account routes under `prefix`:
    /// `/control` as a hub serves them, empty as the control API does.
    pub fn start(env: &Env, prefix: &'static str, accounts: &[(&str, &str)]) -> FakePool {
        let origin = overlord_testkit::fake_origin();
        let state = Arc::new(Mutex::new(PoolState {
            accounts: accounts
                .iter()
                .map(|(id, label)| PoolAccount {
                    id: (*id).to_owned(),
                    label: (*label).to_owned(),
                    enabled: true,
                })
                .collect(),
            ..PoolState::default()
        }));
        let serving = Arc::clone(&state);
        env.http_routes().serve(
            &origin,
            HttpRoute::from_fn(move |request| answer(&serving, prefix, request)),
        );
        FakePool { origin, state }
    }

    fn state(&self) -> MutexGuard<'_, PoolState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn url(&self) -> String {
        self.origin.clone()
    }

    pub fn port(&self) -> u16 {
        self.origin.rsplit(':').next().unwrap().parse().unwrap()
    }

    pub fn accounts(&self) -> Vec<PoolAccount> {
        self.state().accounts.clone()
    }

    pub fn requests(&self) -> Vec<PoolRequest> {
        self.state().requests.clone()
    }

    /// Its account routes answer 404 with no body from now on.
    pub fn serve_no_routes(&self) {
        self.state().no_routes = true;
    }
}

/// A pool started on `env`'s network and wired as its Mimic: `mimic.url` at it with [`POOL_KEY`] as overlordd's key,
/// and for a control API pool (`prefix` empty) a `control.json` under `$HOME` naming its port with the same token.
pub fn wired_pool(env: &Env, prefix: &'static str, accounts: &[(&str, &str)]) -> FakePool {
    let pool = FakePool::start(env, prefix, accounts);
    crate::config::daemon::DaemonFile::of(env)
        .write(crate::mimic::config::URL_SETTING, &pool.url())
        .unwrap();
    crate::mimic::config::write_key(env, POOL_KEY).unwrap();
    if prefix.is_empty() {
        let control = crate::mimic::control::control_file(env);
        std::fs::create_dir_all(control.parent().unwrap()).unwrap();
        std::fs::write(
            control,
            json!({"port": pool.port(), "token": POOL_KEY}).to_string(),
        )
        .unwrap();
    }
    pool
}

fn reply(status: u16, headers: &[(&str, &str)], body: &Value) -> http::Response<Vec<u8>> {
    let headers: Vec<(String, String)> = headers
        .iter()
        .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
        .collect();
    let body = if body.is_null() {
        Vec::new()
    } else {
        body.to_string().into_bytes()
    };
    overlord_testkit::json_reply(status, &headers, body)
}

fn refused(status: u16, error: &str) -> http::Response<Vec<u8>> {
    reply(status, &[], &json!({ "error": error }))
}

/// Mimic's `/status` for `accounts`: the pool's list, and a usage row for each account that is on.
fn status_of(accounts: &[PoolAccount]) -> Value {
    let usage: Vec<Value> = accounts
        .iter()
        .filter(|a| a.enabled)
        .map(|a| {
            json!({
                "key": format!("acct-{}", a.id), "label": a.label, "weight": 5,
                "sevenDay": {"usedPct": 40, "resetsAt": null}, "fiveHour": null,
                "stale": false, "lastError": null,
            })
        })
        .collect();
    json!({
        "proxyRunning": true,
        "accounts": accounts.iter().map(|a| json!({
            "id": a.id, "label": a.label, "active": false, "enabled": a.enabled,
            "credential": {"state": "ok"},
        })).collect::<Vec<_>>(),
        "usage": {
            "pool": {"usedPct": 40, "nextResetAt": null, "approx": false, "staleSince": null},
            "projection": {"state": "collecting", "usedPctAtReset": null, "at": null},
            "pace": {"short": null, "sustainable": null},
            "lockout": null,
            "accounts": usage,
        },
    })
}

fn answer(
    state: &Mutex<PoolState>,
    prefix: &str,
    request: http::Request<Vec<u8>>,
) -> http::Response<Vec<u8>> {
    let (head, body) = request.into_parts();
    let method = head.method.as_str().to_owned();
    let path = head.uri.path().to_owned();
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
    st.requests.push(PoolRequest {
        method: method.clone(),
        path: path.clone(),
        body: body.clone(),
    });
    let bearer = head
        .headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    if bearer != Some(POOL_KEY) {
        return reply(401, &[("x-mimic-hub-refused", "1")], &Value::Null);
    }
    if method == "GET" && path == "/status" {
        return reply(200, &[], &status_of(&st.accounts));
    }
    let Some(route) = path.strip_prefix(prefix) else {
        return reply(404, &[], &Value::Null);
    };
    if st.no_routes {
        return reply(404, &[], &Value::Null);
    }
    match (method.as_str(), route) {
        ("POST", "/oauth/start") => {
            st.starts += 1;
            let pending = format!("state-{}", st.starts);
            let url = format!("https://claude.example/oauth/authorize?state={pending}");
            st.pending = Some(pending);
            reply(200, &[], &json!({ "url": url }))
        }
        ("POST", "/oauth/finish") => {
            let Some(pending) = st.pending.clone() else {
                return refused(400, "no oauth flow is pending");
            };
            let pasted = body["code"].as_str().unwrap_or_default();
            let Some((_, state)) = pasted.split_once('#') else {
                return refused(400, "paste the whole code, <code>#<state>");
            };
            if state != pending {
                return refused(400, "the pasted state does not match this sign-in");
            }
            st.pending = None;
            let id = format!("n{}", st.accounts.len() + 1);
            let label = body["label"].as_str().unwrap_or("Anthropic").to_owned();
            st.accounts.push(PoolAccount {
                id: id.clone(),
                label,
                enabled: true,
            });
            reply(200, &[], &json!({ "active": id }))
        }
        ("PUT", "/accounts/order") => {
            let ids: Vec<String> = body["ids"].as_array().map_or_else(Vec::new, |ids| {
                ids.iter()
                    .filter_map(|id| id.as_str().map(str::to_owned))
                    .collect()
            });
            let mut sorted = ids.clone();
            sorted.sort();
            let mut current: Vec<String> = st.accounts.iter().map(|a| a.id.clone()).collect();
            current.sort();
            if sorted != current {
                return refused(400, "the order must name every account once");
            }
            st.accounts
                .sort_by_key(|a| ids.iter().position(|id| *id == a.id));
            reply(200, &[], &json!({ "ids": ids }))
        }
        (_, route) if route.starts_with("/accounts/") => {
            let id = route.trim_start_matches("/accounts/").to_owned();
            let Some(at) = st.accounts.iter().position(|a| a.id == id) else {
                return refused(404, "no such account");
            };
            match method.as_str() {
                "PATCH" => {
                    if let Some(label) = body["label"].as_str() {
                        if label.trim().is_empty() {
                            return refused(400, "an account needs a name");
                        }
                        st.accounts[at].label = label.trim().to_owned();
                    }
                    if let Some(enabled) = body["enabled"].as_bool() {
                        st.accounts[at].enabled = enabled;
                    }
                    reply(200, &[], &json!({ "updated": id }))
                }
                "DELETE" => {
                    st.accounts.remove(at);
                    reply(200, &[], &json!({ "removed": id }))
                }
                _ => reply(405, &[], &Value::Null),
            }
        }
        _ => reply(404, &[], &Value::Null),
    }
}
