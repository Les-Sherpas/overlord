//! `github.graphql` (README section 4, decisions D10 and D18): a plugin reads GitHub through the host, which holds the
//! token. The host fixes what it controls and leaves the answer's shape to the plugin:
//!
//! - **Read only.** The document is parsed (`graphql-parser`); a mutation, a subscription or a second operation is
//!   refused with `invalid_params` before anything is sent.
//! - **Which token.** The call names a GitHub `owner`; the plugin's `github.read` must cover it. The token is the
//!   plugin's own when the user gave it one (Settings → Plugins → GitHub token, [`super::github_token`]), else
//!   overlordd's own GitHub App's read-only installation token on that owner when the App is installed there, else
//!   `gh auth token` of the account the workspace's `github.accounts` names for it (an owner it does not list reads as
//!   the active one); it never leaves overlordd.
//! - **Limits.** [`CALLS_PER_MINUTE`] calls a minute per plugin, a [`TIMEOUT`] and a [`REPLY_CAP_BYTES`] cap.
//! - **The account's GraphQL hour is shared.** The same query (and variables) of one plugin is answered from its last
//!   reply for [`REPLY_FRESH_SECONDS`], unsent and uncounted: a screen that reads again on every snapshot spent the
//!   account's 5000 points in under an hour (18/12: 51 points a read). GitHub's `x-ratelimit-*` headers of every reply
//!   go to the token's quota book (`github_quota`); below [`PLUGIN_RESERVE`] points left, or once spent, a call is
//!   `rate_limited` until the reset without reaching GitHub: the last points are overlord's and the sessions'.
//! - **Typed failures.** GitHub's error `type`s become the bridge's codes, with a reason a screen branches on without
//!   reading prose: `INSUFFICIENT_SCOPES` is `upstream` with [`PluginGithubFailure::MissingScope`] (the scopes
//!   GitHub names, parsed from its words), a 401 `bad_credentials`, a spent quota `rate_limit`. GitHub repeats one
//!   error per field it refused: the message says each thing once.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::StatusCode;
use graphql_parser::query::{Definition, OperationDefinition, parse_query};
use overlord_core::exec::{Call as Run, Exec};
use overlord_core::http::{BytesReply, HttpClient, HttpFailure};
use overlord_core::json::js_trim;
use overlord_core::{Env, Error};
use serde::Deserialize;
use serde_json::{Value, json};

use super::api::{Caller, V1Failure};
use super::bridge::{PluginBridgeErrorCode, PluginGithubFailure, PluginGithubToken};
use super::permission::{GithubOwners, Permission};
use crate::api::http::Call;
use crate::github_app::daemon::{GhAuth, GhKind, PluginReadAuth, account_auth};
use crate::github_quota::{Pool, SECONDARY_WAIT_SECONDS, token_key, wall_now};
use crate::merge::policy::account_for_owner;

/// GitHub's GraphQL endpoint.
pub const GRAPHQL_URL: &str = "https://api.github.com/graphql";
/// The calls one plugin may make in any [`WINDOW_SECONDS`] (decisions D18).
pub const CALLS_PER_MINUTE: usize = 60;
const WINDOW_SECONDS: f64 = 60.0;
/// The longest a call waits on GitHub.
pub const TIMEOUT: Duration = Duration::from_secs(10);
/// The largest reply a call brings back: 5 MiB.
pub const REPLY_CAP_BYTES: usize = 5 * 1024 * 1024;
/// How long one plugin's same query answers from its last reply.
pub const REPLY_FRESH_SECONDS: f64 = 60.0;
/// The GraphQL points of the account's hour no plugin may spend: what overlord and the sessions' own `gh` keep.
pub const PLUGIN_RESERVE: i64 = 1000;

/// The rate bucket of each plugin, the replies kept for their freshness, and the HTTP client the calls share.
#[derive(Debug, Default)]
pub struct GithubReads {
    /// Each plugin's calls of the last minute, oldest first, as epoch seconds.
    calls: Mutex<HashMap<String, VecDeque<f64>>>,
    /// Each read's last reply and when it came, by [`reply_key`].
    replies: Mutex<HashMap<String, (f64, GithubRead)>>,
    client: Mutex<Option<HttpClient>>,
}

/// One read's answer: GraphQL's `data`, and whose token read it.
#[derive(Debug, Clone, PartialEq)]
pub struct GithubRead {
    pub data: Value,
    pub token: PluginGithubToken,
}

/// What names one read of one plugin: its id, the owner, the query and its variables.
fn reply_key(plugin: &str, owner: &str, query: &str, variables: Option<&Value>) -> String {
    format!(
        "{plugin}\n{}\n{query}\n{}",
        owner.to_ascii_lowercase(),
        variables.map_or_else(String::new, Value::to_string)
    )
}

impl GithubReads {
    /// The reply kept for `key` while it is fresh at `now`.
    pub fn fresh_reply(&self, key: &str, now: f64) -> Option<GithubRead> {
        crate::locks::lock(&self.replies)
            .get(key)
            .filter(|(at, _)| now - at < REPLY_FRESH_SECONDS)
            .map(|(_, value)| value.clone())
    }

    /// Keep `value` as `key`'s reply at `now`, dropping the stale ones.
    pub fn keep_reply(&self, key: String, value: GithubRead, now: f64) {
        let mut replies = crate::locks::lock(&self.replies);
        replies.retain(|_, (at, _)| now - *at < REPLY_FRESH_SECONDS);
        replies.insert(key, (now, value));
    }

    /// Counts one call of `plugin` at `now`; when the plugin already made [`CALLS_PER_MINUTE`] in the last minute,
    /// counts nothing and gives the seconds until the oldest of them leaves the window.
    pub fn take(&self, plugin: &str, now: f64) -> Result<(), f64> {
        let mut held = crate::locks::lock(&self.calls);
        if !held.contains_key(plugin) {
            held.insert(plugin.to_owned(), VecDeque::new());
        }
        let Some(calls) = held.get_mut(plugin) else {
            return Ok(());
        };
        while calls.front().is_some_and(|at| now - at >= WINDOW_SECONDS) {
            calls.pop_front();
        }
        if calls.len() >= CALLS_PER_MINUTE {
            let oldest = calls.front().copied().unwrap_or(now);
            return Err(WINDOW_SECONDS - (now - oldest));
        }
        calls.push_back(now);
        Ok(())
    }

    /// The shared client under `env`'s routes (a test's fake GitHub).
    fn client(&self, env: &Env) -> Result<HttpClient, Error> {
        let mut held = crate::locks::lock(&self.client);
        if let Some(client) = held.as_ref() {
            return Ok(client.routed_by(env));
        }
        let client = HttpClient::new(env)?;
        *held = Some(client.clone());
        Ok(client)
    }
}

/// Refuses a document that is not exactly one `query` operation (its fragments allowed): the words say why.
pub fn check_document(document: &str) -> Result<(), String> {
    let parsed = parse_query::<&str>(document)
        .map_err(|e| format!("the document is not GraphQL: {}", js_trim(&e.to_string())))?;
    let operations: Vec<&OperationDefinition<'_, &str>> = parsed
        .definitions
        .iter()
        .filter_map(|definition| match definition {
            Definition::Operation(operation) => Some(operation),
            Definition::Fragment(_) => None,
        })
        .collect();
    for operation in &operations {
        match operation {
            OperationDefinition::Mutation(_) => {
                return Err("the document holds a mutation: a plugin only reads GitHub".to_owned());
            }
            OperationDefinition::Subscription(_) => {
                return Err(
                    "the document holds a subscription: a plugin only reads GitHub".to_owned(),
                );
            }
            OperationDefinition::Query(_) | OperationDefinition::SelectionSet(_) => {}
        }
    }
    match operations.len() {
        0 => Err("the document holds no operation: send one query".to_owned()),
        1 => Ok(()),
        n => Err(format!(
            "the document holds {n} operations: send one query per call"
        )),
    }
}

/// Whether `permissions` hold a `github.read` covering `owner` (any case).
pub fn covers_owner(permissions: &[Permission], owner: &str) -> bool {
    permissions.iter().any(|permission| match permission {
        Permission::GithubRead {
            owners: GithubOwners::Every(_),
        } => true,
        Permission::GithubRead {
            owners: GithubOwners::Named(names),
        } => names.iter().any(|name| name.eq_ignore_ascii_case(owner)),
        _ => false,
    })
}

/// `gh auth token` of the active account: an owner neither the App nor `github.accounts` covers.
fn active_token(exec: &dyn Exec) -> Result<String, V1Failure> {
    let ran = exec.run(&Run::new(["gh", "auth", "token"]));
    let text = js_trim(&ran.out);
    if ran.code != 0 || text.is_empty() {
        return Err(V1Failure::new(
            StatusCode::SERVICE_UNAVAILABLE,
            PluginBridgeErrorCode::Unavailable,
            format!(
                "no GitHub token for the active gh account: sign it in with `gh auth login` ({})",
                js_trim(&ran.err)
            ),
        )
        .with_github(PluginGithubFailure::NoToken));
    }
    Ok(text.to_owned())
}

/// Whose token `auth` is, as the bridge says it.
pub fn token_of_auth(auth: &GhAuth) -> PluginGithubToken {
    match auth.kind() {
        GhKind::App(slug) => PluginGithubToken::App { name: slug.clone() },
        GhKind::Account(name) => PluginGithubToken::Account {
            name: Some(name.clone()),
        },
        GhKind::Active => PluginGithubToken::Account { name: None },
        GhKind::Plugin(_) => PluginGithubToken::Plugin,
    }
}

/// `token` in words, for a failure's message: `Overlord's GitHub App les-sherpas-overlord`, `gh account octocat`.
pub fn token_words(token: &PluginGithubToken) -> String {
    match token {
        PluginGithubToken::App { name } => format!("Overlord's GitHub App {name}"),
        PluginGithubToken::Account { name: Some(name) } => format!("gh account {name}"),
        PluginGithubToken::Account { name: None } => "the active gh account".to_owned(),
        PluginGithubToken::Plugin => "the plugin's own token".to_owned(),
    }
}

/// `token` as a token: `gh account octocat's token`, `the plugin's own token`.
fn whose_token(token: &PluginGithubToken) -> String {
    match token {
        PluginGithubToken::Plugin => token_words(token),
        other => format!("{}'s token", token_words(other)),
    }
}

/// One error of GitHub's GraphQL `errors`.
#[derive(Debug, Deserialize)]
struct GraphqlError {
    #[serde(rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    message: String,
}

#[derive(Debug, Deserialize)]
struct Envelope {
    #[serde(default)]
    data: Value,
    #[serde(default)]
    errors: Vec<GraphqlError>,
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find_map(|(key, value)| key.eq_ignore_ascii_case(name).then_some(value.as_str()))
}

fn upstream(message: String) -> V1Failure {
    V1Failure::new(
        StatusCode::BAD_GATEWAY,
        PluginBridgeErrorCode::Upstream,
        message,
    )
}

fn rate_limited(message: String, reset_ts: Option<f64>) -> V1Failure {
    V1Failure::new(
        StatusCode::TOO_MANY_REQUESTS,
        PluginBridgeErrorCode::RateLimited,
        message,
    )
    .with_github(PluginGithubFailure::RateLimit {
        #[allow(clippy::cast_possible_truncation, clippy::as_conversions)]
        reset_ts: reset_ts.map(|at| at.ceil() as i64),
    })
}

/// GitHub's reply read up to its GraphQL envelope: a reply over the cap, an HTTP failure or a body that is not GraphQL's
/// JSON is the typed failure.
fn envelope(
    status: u16,
    headers: &[(String, String)],
    body: &[u8],
    token: &PluginGithubToken,
) -> Result<Envelope, V1Failure> {
    if body.len() > REPLY_CAP_BYTES {
        return Err(upstream(format!(
            "GitHub's reply is {} bytes, over the {REPLY_CAP_BYTES} a plugin call brings back: ask for fewer nodes per page",
            body.len()
        )));
    }
    let spent = header(headers, "x-ratelimit-remaining") == Some("0");
    if status == 429 || (status == 403 && (spent || header(headers, "retry-after").is_some())) {
        let reset = header(headers, "x-ratelimit-reset").and_then(|r| r.parse::<f64>().ok());
        let until = reset.map_or_else(String::new, |reset| {
            format!(" until {}", overlord_core::time::hhmm(reset))
        });
        return Err(rate_limited(
            format!(
                "GitHub's rate limit for {} is spent{until}",
                token_words(token)
            ),
            reset,
        ));
    }
    if status == 401 {
        let again = match token {
            PluginGithubToken::Account { .. } => "sign it in again with `gh auth login`",
            PluginGithubToken::Plugin => "replace it in Settings → Plugins",
            PluginGithubToken::App { .. } => "check the App's key and installation",
        };
        return Err(upstream(format!(
            "GitHub refused {} (HTTP 401: revoked, expired or mistyped): {again}",
            whose_token(token)
        ))
        .with_github(PluginGithubFailure::BadCredentials {
            token: token.clone(),
        }));
    }
    if !(200..300).contains(&status) {
        return Err(upstream(format!("GitHub answered HTTP {status}")));
    }
    serde_json::from_slice(body)
        .map_err(|e| upstream(format!("GitHub's reply is not GraphQL's JSON: {e}")))
}

/// The scopes GitHub's `X-OAuth-Scopes` lists, in its order; none for a token it lists none for (a fine-grained one).
pub fn granted_scopes(headers: &[(String, String)]) -> Vec<String> {
    header(headers, "x-oauth-scopes")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|scope| !scope.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Each of `items` once, in first-seen order.
fn distinct<T: AsRef<str>>(items: impl IntoIterator<Item = T>) -> Vec<String> {
    let mut seen = Vec::<String>::new();
    for item in items {
        let item = item.as_ref();
        if !item.is_empty() && !seen.iter().any(|s| s == item) {
            seen.push(item.to_owned());
        }
    }
    seen
}

/// The quoted names in the first `[...]` after `marker` in `text`: GitHub's `requires one of the following scopes:
/// ['read:project']`.
fn bracketed_after(text: &str, marker: &str) -> Vec<String> {
    let Some(list) = text
        .split_once(marker)
        .and_then(|(_, rest)| rest.split_once('['))
        .and_then(|(_, rest)| rest.split_once(']'))
        .map(|(list, _)| list)
    else {
        return Vec::new();
    };
    list.split(',')
        .map(|item| item.trim().trim_matches(|c| c == '\'' || c == '"').trim())
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The field a GitHub `INSUFFICIENT_SCOPES` message names: `The 'number' field requires …` → `number`.
fn refused_field(message: &str) -> Option<&str> {
    let rest = message.strip_prefix("The '")?;
    let (field, tail) = rest.split_once('\'')?;
    tail.starts_with(" field").then_some(field)
}

/// The typed failure GraphQL's `errors` (not empty) mean, each thing said once: GitHub sends one error per refused
/// field, the same words but the field's name.
fn refusal(
    errors: &[GraphqlError],
    headers: &[(String, String)],
    token: &PluginGithubToken,
) -> V1Failure {
    let words = distinct(errors.iter().map(|e| e.message.as_str())).join("; ");
    let has = |kind: &str| errors.iter().any(|e| e.kind.as_deref() == Some(kind));
    if has("INSUFFICIENT_SCOPES") {
        let scoped: Vec<&GraphqlError> = errors
            .iter()
            .filter(|e| e.kind.as_deref() == Some("INSUFFICIENT_SCOPES"))
            .collect();
        let granted = granted_scopes(headers);
        let needed =
            distinct(scoped.iter().flat_map(|e| {
                bracketed_after(&e.message, "requires one of the following scopes:")
            }));
        let fields = distinct(scoped.iter().filter_map(|e| refused_field(&e.message)));
        let lacks = match needed.as_slice() {
            [] => "a scope this query needs".to_owned(),
            [one] => format!("the {one} scope"),
            many => format!("one of the scopes {}", many.join(", ")),
        };
        let for_fields = if fields.is_empty() {
            String::new()
        } else {
            format!(" (GitHub refused the fields {})", fields.join(", "))
        };
        let holds = if granted.is_empty() {
            String::new()
        } else {
            format!("; it holds {}", granted.join(", "))
        };
        return upstream(format!(
            "{} lacks {lacks}{for_fields}{holds}",
            whose_token(token)
        ))
        .with_github(PluginGithubFailure::MissingScope {
            granted,
            needed,
            token: token.clone(),
        });
    }
    // GitHub names a spent hour `RATE_LIMIT` (code `graphql_rate_limit`), a query too costly `RATE_LIMITED`.
    if has("RATE_LIMITED") || has("RATE_LIMIT") {
        let reset = header(headers, "x-ratelimit-reset").and_then(|r| r.parse::<f64>().ok());
        return rate_limited(format!("GitHub limited the query: {words}"), reset);
    }
    if has("NOT_FOUND") {
        return V1Failure::new(
            StatusCode::NOT_FOUND,
            PluginBridgeErrorCode::NotFound,
            format!("GitHub found nothing as {}: {words}", token_words(token)),
        );
    }
    upstream(format!("GitHub refused the query: {words}"))
}

fn no_data() -> V1Failure {
    upstream("GitHub's reply holds no data".to_owned())
}

/// GitHub's reply to a call with `token` as the call's value (GraphQL's `data`) or its typed failure.
pub fn read_reply(
    status: u16,
    headers: &[(String, String)],
    body: &[u8],
    token: &PluginGithubToken,
) -> Result<Value, V1Failure> {
    let envelope = envelope(status, headers, body, token)?;
    if !envelope.errors.is_empty() {
        return Err(refusal(&envelope.errors, headers, token));
    }
    if envelope.data.is_null() {
        return Err(no_data());
    }
    Ok(envelope.data)
}

/// GitHub's reply as the `data` it could read and the failure of what it could not (an organisation that refuses the
/// token, a field the token's scopes do not reach), for a read that shows what it got; only a reply without data fails.
pub fn read_partial_reply(
    status: u16,
    headers: &[(String, String)],
    body: &[u8],
    token: &PluginGithubToken,
) -> Result<(Value, Option<V1Failure>), V1Failure> {
    let envelope = envelope(status, headers, body, token)?;
    let failed = (!envelope.errors.is_empty()).then(|| refusal(&envelope.errors, headers, token));
    if envelope.data.is_null() {
        return Err(failed.unwrap_or_else(no_data));
    }
    Ok((envelope.data, failed))
}

fn unreachable(failure: &HttpFailure) -> V1Failure {
    V1Failure::new(
        StatusCode::SERVICE_UNAVAILABLE,
        PluginBridgeErrorCode::Unavailable,
        format!("GitHub could not be reached: {failure}"),
    )
}

/// One read for `caller` in workspace `workspace`: `query` with its `variables`, as `owner`'s account.
pub async fn read(
    call: &Call,
    workspace: &str,
    caller: &Caller,
    owner: &str,
    query: &str,
    variables: Option<&Value>,
) -> Result<GithubRead, V1Failure> {
    check_document(query).map_err(V1Failure::invalid)?;
    if variables.is_some_and(|v| !v.is_object()) {
        return Err(V1Failure::invalid(
            "variables is an object of the query's variables",
        ));
    }
    let id = &caller.plugin.id;
    if !covers_owner(&caller.manifest.permissions, owner) {
        return Err(V1Failure::denied(format!(
            "plugin `{id}`'s github.read does not cover owner `{owner}`"
        )));
    }
    let kept_as = reply_key(id, owner, query, variables);
    if let Some(value) = call.deps.plugins.github.fresh_reply(&kept_as, call.now()) {
        tracing::info!("plugin-v1: {id} github.graphql as {owner}: kept reply");
        return Ok(value);
    }
    call.deps
        .plugins
        .github
        .take(id, call.now())
        .map_err(|wait| {
            rate_limited(
                format!(
                    "plugin `{id}` made {CALLS_PER_MINUTE} GitHub calls in the last minute: the next can go in {} s",
                    wait.ceil()
                ),
                Some(wall_now() + wait),
            )
        })?;
    let (exec, auth) = if let Some(auth) = plugin_auth(call, id)? {
        (None, auth)
    } else {
        let (exec, auth) = owner_auth(call, workspace, owner).await?;
        (Some(exec), auth)
    };
    let token = token_of_auth(&auth);
    let quota_key = token_key(&auth);
    let wall = wall_now();
    if let Some(w) = auth.ledger().quota.window(&quota_key, Pool::Graphql, wall) {
        // The plugin's own token is no one else's: it may spend its whole hour.
        let own = token == PluginGithubToken::Plugin;
        let floor = if own { 1 } else { PLUGIN_RESERVE };
        if w.remaining < floor {
            let why = if own {
                String::new()
            } else {
                format!(
                    ": the last {PLUGIN_RESERVE} are overlord's and the sessions', so plugins wait for the reset"
                )
            };
            return Err(rate_limited(
                format!(
                    "GitHub's GraphQL quota of {} has {} points left until {}{why}",
                    token_words(&token),
                    w.remaining.max(0),
                    overlord_core::time::hhmm(w.reset),
                ),
                Some(w.reset),
            ));
        }
    }
    // A plugin's own token is in its auth; only the active gh account's is read through `exec`.
    let secret = match exec {
        Some(exec) => token_of(exec, &auth).await?,
        None => auth.token().unwrap_or_default().to_owned(),
    };
    let reply = post(call, &secret, query, variables).await?;
    note_rate(&auth, &quota_key, reply.status, &reply.headers, wall);
    let value =
        read_reply(reply.status, &reply.headers, &reply.body, &token).map(|data| GithubRead {
            data,
            token: token.clone(),
        });
    let left = auth
        .ledger()
        .quota
        .window(&quota_key, Pool::Graphql, wall)
        .map_or_else(|| "?".to_owned(), |w| w.remaining.to_string());
    tracing::info!(
        "plugin-v1: {id} github.graphql on {owner} as {}: {} (GraphQL {left} left)",
        auth.who(),
        value
            .as_ref()
            .map_or_else(|e| e.body.error.as_str(), |_| "ok")
    );
    if let Ok(read) = &value {
        call.deps
            .plugins
            .github
            .keep_reply(kept_as, read.clone(), call.now());
    }
    value
}

/// Plugin `plugin_id`'s own token, when the user gave it one, sharing the quota book of every other token.
pub fn plugin_auth(call: &Call, plugin_id: &str) -> Result<Option<GhAuth>, V1Failure> {
    Ok(
        super::github_token::open(&call.deps.db(), &call.deps.env, plugin_id, call.now())?
            .map(|token| GhAuth::plugin(plugin_id, token).sharing(call.deps.swarm.github.ledger())),
    )
}

/// The auth overlordd reads `owner` as in `workspace` (the module's "Which token"), with the exec that reads its
/// token; the token never leaves overlordd.
async fn owner_auth(
    call: &Call,
    workspace: &str,
    owner: &str,
) -> Result<(Arc<dyn Exec>, GhAuth), V1Failure> {
    let account = account_for_owner(&call.deps.db(), workspace, owner)?;
    let exec = call.deps.seams.plugins.exec(&call.deps.env);
    let auth = call
        .deps
        .swarm
        .github
        .plugin_read_auth(&exec, owner, account)
        .await
        .map_err(|e| no_token(&format!("owner {owner}"), &e))?;
    match auth {
        PluginReadAuth::Auth(auth) => Ok((exec, auth)),
        PluginReadAuth::AppLacks { app, missing } => Err(app_lacks(&app, owner, missing)),
    }
}

/// The token of `gh` account `account`, or of the active one for `None`.
pub async fn account_token(call: &Call, account: Option<&str>) -> Result<String, V1Failure> {
    let exec = call.deps.seams.plugins.exec(&call.deps.env);
    let auth = match account {
        None => GhAuth::active(),
        Some(account) => {
            let (exec, account) = (Arc::clone(&exec), account.to_owned());
            tokio::task::spawn_blocking(move || account_auth(exec.as_ref(), &account))
                .await
                .map_err(Error::internal)?
                .map_err(|e| no_token("the account", &e))?
        }
    };
    token_of(exec, &auth).await
}

/// A GitHub permission as its settings page names it: `issues: read` → `Issues (read-only)`.
fn permission_words(permission: &str) -> String {
    let (name, level) = permission.split_once(": ").unwrap_or((permission, "read"));
    let name = match name {
        "organization_projects" => "Projects (organization permission)".to_owned(),
        "pull_requests" => "Pull requests".to_owned(),
        other => {
            let mut chars = other.replace('_', " ").chars().collect::<Vec<_>>();
            if let Some(first) = chars.first_mut() {
                *first = first.to_ascii_uppercase();
            }
            chars.into_iter().collect()
        }
    };
    let level = if level == "read" { "read-only" } else { level };
    format!("{name}: {level}")
}

/// Overlord's App `app` is installed on `owner` without `missing`: what to grant and where, or the plugin's own token.
fn app_lacks(app: &str, owner: &str, missing: Vec<String>) -> V1Failure {
    let grant = missing
        .iter()
        .map(|p| permission_words(p))
        .collect::<Vec<_>>()
        .join(", ");
    V1Failure::new(
        StatusCode::FORBIDDEN,
        PluginBridgeErrorCode::PermissionDenied,
        format!(
            "Overlord's GitHub App {app} is installed on {owner} without {grant}: grant them in the App's settings \
             (Permissions & events, then an owner of {owner} accepts them), or give the plugin its own GitHub token \
             in Settings → Plugins"
        ),
    )
    .with_github(PluginGithubFailure::AppPermissions {
        app: app.to_owned(),
        owner: owner.to_owned(),
        missing,
    })
}

fn no_token(whom: &str, e: &Error) -> V1Failure {
    V1Failure::new(
        StatusCode::SERVICE_UNAVAILABLE,
        PluginBridgeErrorCode::Unavailable,
        format!("no GitHub token for {whom}: {}", e.message()),
    )
    .with_github(PluginGithubFailure::NoToken)
}

async fn token_of(exec: Arc<dyn Exec>, auth: &GhAuth) -> Result<String, V1Failure> {
    match auth.token() {
        Some(token) => Ok(token.to_owned()),
        None => tokio::task::spawn_blocking(move || active_token(exec.as_ref()))
            .await
            .map_err(Error::internal)?,
    }
}

/// Sends one GraphQL document to GitHub with `token`, under the module's timeout: GitHub's reply as it came.
pub async fn post(
    call: &Call,
    token: &str,
    query: &str,
    variables: Option<&Value>,
) -> Result<BytesReply, V1Failure> {
    let body =
        json!({ "query": query, "variables": variables.cloned().unwrap_or_else(|| json!({})) });
    let authorization = format!("bearer {token}");
    call.deps
        .plugins
        .github
        .client(&call.deps.env)?
        .bytes(
            "POST",
            GRAPHQL_URL,
            &[
                ("authorization", &authorization),
                ("content-type", "application/json"),
            ],
            Some(body.to_string().into_bytes()),
            Some(TIMEOUT),
        )
        .await
        .map_err(|e| unreachable(&e))
}

/// Note in `auth`'s quota book what GitHub's reply headers say of the pool they name; a refusal for the rate limit
/// marks GraphQL spent until GitHub's reset, or [`SECONDARY_WAIT_SECONDS`] from `now` when it names none.
fn note_rate(auth: &GhAuth, key: &str, status: u16, headers: &[(String, String)], now: f64) {
    let book = &auth.ledger().quota;
    let reset = header(headers, "x-ratelimit-reset").and_then(|r| r.parse::<f64>().ok());
    let remaining = header(headers, "x-ratelimit-remaining").and_then(|r| r.parse::<i64>().ok());
    let pool =
        header(headers, "x-ratelimit-resource").map_or(Some(Pool::Graphql), Pool::of_resource);
    if let (Some(pool), Some(remaining), Some(reset)) = (pool, remaining, reset) {
        book.note(key, auth.who(), pool, remaining, reset);
    }
    if status == 429
        || (status == 403 && (remaining == Some(0) || header(headers, "retry-after").is_some()))
    {
        let until = header(headers, "retry-after")
            .and_then(|r| r.parse::<f64>().ok())
            .map(|after| now + after)
            .or(reset.filter(|_| remaining == Some(0)))
            .unwrap_or(now + SECONDARY_WAIT_SECONDS);
        book.note(key, auth.who(), Pool::Graphql, 0, until);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;

    const SERVER: PluginGithubToken = PluginGithubToken::Account { name: None };

    #[test]
    fn one_query_with_its_fragments_passes_and_anything_that_writes_or_holds_more_is_refused() {
        assert_eq!(check_document("{ viewer { login } }"), Ok(()));
        assert_eq!(
            check_document(
                "query Q($n: Int!) { viewer { ...F } } fragment F on User { login repositories(first: $n) { totalCount } }"
            ),
            Ok(())
        );
        let refusal = |doc: &str| check_document(doc).unwrap_err();
        assert!(
            refusal("mutation { addStar(input: {starrableId: \"x\"}) { clientMutationId } }")
                .contains("mutation")
        );
        assert!(
            refusal("query A { viewer { login } } mutation B { addStar(input: {}) { clientMutationId } }")
                .contains("mutation"),
            "a mutation beside a query is still a mutation"
        );
        assert!(refusal("subscription { x }").contains("subscription"));
        assert!(refusal("query A { a } query B { b }").contains("2 operations"));
        assert!(refusal("fragment F on User { login }").contains("no operation"));
        assert!(refusal("{ viewer { login }").contains("not GraphQL"));
    }

    #[test]
    fn the_bucket_refuses_the_sixty_first_call_in_a_minute_and_frees_as_the_oldest_ages_out() {
        let reads = GithubReads::default();
        for second in 0..60 {
            assert_eq!(reads.take("a@m", 1000.0 + f64::from(second) / 2.0), Ok(()));
        }
        assert_eq!(
            reads.take("a@m", 1030.0),
            Err(30.0),
            "the 61st, 30 s after the first"
        );
        assert_eq!(
            reads.take("b@m", 1030.0),
            Ok(()),
            "each plugin has its own bucket"
        );
        assert_eq!(
            reads.take("a@m", 1060.0),
            Ok(()),
            "the first call left the window"
        );
        assert!(reads.take("a@m", 1060.0).is_err(), "and only that one");
    }

    #[test]
    fn named_owners_cover_themselves_in_any_case_and_any_covers_every_owner() {
        let named = [Permission::GithubRead {
            owners: GithubOwners::Named(vec!["Les-Sherpas".to_owned()]),
        }];
        assert!(covers_owner(&named, "les-sherpas"));
        assert!(!covers_owner(&named, "acme"));
        let any: Vec<Permission> =
            serde_json::from_value(json!([{ "kind": "github.read", "owners": "any" }])).unwrap();
        assert!(covers_owner(&any, "acme"));
        assert!(!covers_owner(&[Permission::TicketsRead], "acme"));
    }

    fn headers(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn a_scope_refusal_repeated_per_field_says_each_thing_once_and_names_the_needed_scope() {
        let field = |name: &str| {
            json!({ "type": "INSUFFICIENT_SCOPES", "message": format!(
                "The '{name}' field requires one of the following scopes: ['read:project'], but your token has only \
                 been granted the: ['gist', 'read:org', 'repo'] scopes. Please modify your token's scopes at: \
                 https://github.com/settings/tokens."
            ) })
        };
        let body = json!({ "data": null, "errors": [
            field("number"), field("title"), field("items"), field("number"), field("content"), field("name")
        ] });
        let scopes = headers(&[("X-OAuth-Scopes", "gist, read:org, repo")]);
        let failure = read_reply(200, &scopes, body.to_string().as_bytes(), &SERVER).unwrap_err();
        assert_eq!(failure.body.code, PluginBridgeErrorCode::Upstream);
        assert_eq!(
            failure.body.error,
            "the active gh account's token lacks the read:project scope (GitHub refused the fields number, title, \
             items, content, name); it holds gist, read:org, repo"
        );
        let granted = vec!["gist".to_owned(), "read:org".to_owned(), "repo".to_owned()];
        assert_eq!(
            failure.body.github.as_deref(),
            Some(&PluginGithubFailure::MissingScope {
                granted: granted.clone(),
                needed: vec!["read:project".to_owned()],
                token: SERVER,
            })
        );
        assert_eq!(
            failure.body.reason,
            Some(crate::plugins::bridge::PluginBridgeErrorReason::MissingScope { granted }),
            "contract 1.3's reason still says it"
        );
        let own = read_reply(
            200,
            &[],
            body.to_string().as_bytes(),
            &PluginGithubToken::Plugin,
        )
        .unwrap_err();
        assert!(
            own.body
                .error
                .starts_with("the plugin's own token lacks the read:project scope")
        );
        assert!(matches!(
            own.body.github.as_deref(),
            Some(&PluginGithubFailure::MissingScope {
                token: PluginGithubToken::Plugin,
                ..
            })
        ));
    }

    #[test]
    fn a_refused_token_and_a_spent_quota_carry_their_reason() {
        let refused = read_reply(401, &[], b"{}", &PluginGithubToken::Plugin).unwrap_err();
        assert_eq!(
            refused.body.github.as_deref(),
            Some(&PluginGithubFailure::BadCredentials {
                token: PluginGithubToken::Plugin
            })
        );
        assert!(
            refused.body.error.contains("Settings → Plugins"),
            "{}",
            refused.body.error
        );
        let spent = read_reply(
            403,
            &headers(&[
                ("x-ratelimit-remaining", "0"),
                ("x-ratelimit-reset", "1797660000"),
            ]),
            b"{}",
            &SERVER,
        )
        .unwrap_err();
        assert_eq!(
            spent.body.github.as_deref(),
            Some(&PluginGithubFailure::RateLimit {
                reset_ts: Some(1_797_660_000)
            })
        );
    }

    #[test]
    fn githubs_failures_become_the_bridges_codes() {
        let code = |status: u16, pairs: &[(&str, &str)], body: &str| {
            read_reply(status, &headers(pairs), body.as_bytes(), &SERVER)
                .unwrap_err()
                .body
                .code
        };
        assert_eq!(
            code(403, &[("x-ratelimit-remaining", "0")], "{}"),
            PluginBridgeErrorCode::RateLimited
        );
        assert_eq!(code(429, &[], "{}"), PluginBridgeErrorCode::RateLimited);
        assert_eq!(
            code(
                200,
                &[],
                r#"{"errors":[{"type":"RATE_LIMITED","message":"slow"}]}"#
            ),
            PluginBridgeErrorCode::RateLimited
        );
        assert_eq!(
            code(
                200,
                &[],
                r#"{"data":{"organization":null},"errors":[{"type":"NOT_FOUND","message":"no org"}]}"#
            ),
            PluginBridgeErrorCode::NotFound
        );
        assert_eq!(code(401, &[], "{}"), PluginBridgeErrorCode::Upstream);
        assert_eq!(code(502, &[], "{}"), PluginBridgeErrorCode::Upstream);
        assert_eq!(code(200, &[], "<html>"), PluginBridgeErrorCode::Upstream);
        assert_eq!(
            code(200, &[], r#"{"data":null}"#),
            PluginBridgeErrorCode::Upstream
        );
        let big = vec![b' '; REPLY_CAP_BYTES + 1];
        let over = read_reply(200, &[], &big, &SERVER).unwrap_err();
        assert!(over.body.error.contains("5242880"), "{}", over.body.error);
        assert_eq!(
            read_reply(
                200,
                &[],
                br#"{"data":{"viewer":{"login":"octocat"}}}"#,
                &SERVER
            )
            .unwrap(),
            json!({ "viewer": { "login": "octocat" } })
        );
    }
}
