//! The GitHub App `overlord-agents` as a token source: overlordd signs the App's JWT with a private key only it reads,
//! trades it for an installation token naming one repository and the permissions a use needs, and hands that token
//! (1 h, never admin) to a session. Nothing here talks to GitHub except through [`GithubHttp`].
//!
//! Spec: docs/specs/2026-12-15-github-app-tokens.md.

mod http;
mod key;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use overlord_core::{Clock, Error};
use serde_json::{Value, json};

pub use http::{API_ROOT, GithubHttp, GithubRequest, GithubResponse, ReqwestGithub};
pub use key::AppKey;

use overlord_core::state::{GITHUB_APP_FILE as APP_FILE, GITHUB_APP_KEY_FILE as APP_KEY_FILE};

/// A cached token is handed out again only while it has this long to live.
const REUSE_MARGIN_SECONDS: f64 = 600.0;

/// What a token may do. Admin is not a level: no permission named here is ever `administration`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Use {
    /// What a ticket's session does on its repository: push branches, open and read pull requests, read checks and CI.
    Session,
    /// A session's permissions plus `workflows: write`, to push a change under `.github/workflows`.
    SessionWithWorkflows,
}

impl Use {
    pub fn permissions(self) -> BTreeMap<&'static str, &'static str> {
        let mut permissions = BTreeMap::from([
            ("contents", "write"),
            ("pull_requests", "write"),
            ("checks", "read"),
            ("statuses", "read"),
            ("actions", "read"),
        ]);
        if self == Use::SessionWithWorkflows {
            permissions.insert("workflows", "write");
        }
        permissions
    }
}

/// An installation token and what GitHub says it grants.
#[derive(Clone, PartialEq, Eq)]
pub struct InstallationToken {
    pub token: String,
    /// ISO 8601, as GitHub gives it.
    pub expires_at: String,
    /// Bare repository names.
    pub repositories: Vec<String>,
    pub permissions: BTreeMap<String, String>,
}

impl std::fmt::Debug for InstallationToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InstallationToken")
            .field("expires_at", &self.expires_at)
            .field("repositories", &self.repositories)
            .field("permissions", &self.permissions)
            .finish_non_exhaustive()
    }
}

type CacheKey = (String, Use);

#[derive(Debug)]
pub struct GithubAppMinter {
    app_id: String,
    key: AppKey,
    http: Arc<dyn GithubHttp>,
    clock: Arc<dyn Clock>,
    /// Installation ids by `owner/name`: they never change while the App stays installed.
    installations: Mutex<BTreeMap<String, u64>>,
    cache: Mutex<BTreeMap<CacheKey, (f64, InstallationToken)>>,
}

impl GithubAppMinter {
    pub fn new(
        app_id: String,
        key: AppKey,
        http: Arc<dyn GithubHttp>,
        clock: Arc<dyn Clock>,
    ) -> GithubAppMinter {
        GithubAppMinter {
            app_id,
            key,
            http,
            clock,
            installations: Mutex::new(BTreeMap::new()),
            cache: Mutex::new(BTreeMap::new()),
        }
    }

    /// The minter the state dir's `github-app.json` and `github-app.pem` describe; `None` when neither exists (the App
    /// is not registered here), an error when one is there and unusable.
    pub fn from_state_dir(
        dir: &std::path::Path,
        http: Arc<dyn GithubHttp>,
        clock: Arc<dyn Clock>,
    ) -> Result<Option<GithubAppMinter>, Error> {
        let (info, pem) = (dir.join(APP_FILE), dir.join(APP_KEY_FILE));
        if !info.exists() && !pem.exists() {
            return Ok(None);
        }
        let read =
            |path: &std::path::Path| std::fs::read_to_string(path).map_err(|e| Error::io(path, &e));
        let info: Value = serde_json::from_str(&read(&info)?)
            .map_err(|e| Error::refused(format!("{APP_FILE} is not JSON: {e}")))?;
        let app_id = match info.get("app_id") {
            Some(Value::String(id)) if !id.is_empty() => id.clone(),
            Some(Value::Number(id)) => id.to_string(),
            _ => return Err(Error::refused(format!("{APP_FILE} has no `app_id`"))),
        };
        let key = AppKey::from_pem(&read(&pem)?)?;
        Ok(Some(GithubAppMinter::new(app_id, key, http, clock)))
    }

    /// The token the broker hands a session: `workflows: write` only to the main session, which owns the push ladder;
    /// any other session asking for it is refused, whatever the repository.
    pub async fn session_token(
        &self,
        repo: &str,
        workflows: bool,
        main_session: bool,
    ) -> Result<InstallationToken, Error> {
        let use_ = match (workflows, main_session) {
            (false, _) => Use::Session,
            (true, true) => Use::SessionWithWorkflows,
            (true, false) => {
                return Err(Error::refused(
                    "workflows token: main session only; ask the main session to push the change under .github/workflows",
                ));
            }
        };
        self.token(repo, use_).await
    }

    /// A token for `repo` (`owner/name`) holding `use_`'s permissions, from the cache while it has ten minutes left.
    pub async fn token(&self, repo: &str, use_: Use) -> Result<InstallationToken, Error> {
        let (owner, name) = split_repo(repo)?;
        let key = (repo.to_ascii_lowercase(), use_);
        if let Some((deadline, token)) = lock(&self.cache).get(&key)
            && *deadline - self.clock.now() >= REUSE_MARGIN_SECONDS
        {
            return Ok(token.clone());
        }
        let installation = self.installation(owner, name).await?;
        let asked = use_.permissions();
        let answer = self
            .call(
                true,
                format!("/app/installations/{installation}/access_tokens"),
                Some(json!({"repositories": [name], "permissions": asked})),
            )
            .await?;
        let (deadline, token) = granted(&answer, name, &asked)?;
        lock(&self.cache).insert(key, (deadline, token.clone()));
        Ok(token)
    }

    async fn installation(&self, owner: &str, name: &str) -> Result<u64, Error> {
        let repo = format!("{owner}/{name}").to_ascii_lowercase();
        if let Some(id) = lock(&self.installations).get(&repo) {
            return Ok(*id);
        }
        let answer = self
            .call(false, format!("/repos/{owner}/{name}/installation"), None)
            .await
            .map_err(|e| match e {
                Error::NotFound(_) => Error::refused(format!(
                    "the GitHub App is not installed on {owner}/{name}: install it on that repository (org settings > GitHub Apps > overlord-agents > Configure)"
                )),
                other => other,
            })?;
        let id = answer.get("id").and_then(Value::as_u64).ok_or_else(|| {
            Error::internal(format!("GitHub's installation of {owner}/{name} has no id"))
        })?;
        lock(&self.installations).insert(repo, id);
        Ok(id)
    }

    async fn call(&self, post: bool, path: String, body: Option<Value>) -> Result<Value, Error> {
        #[allow(clippy::as_conversions, clippy::cast_possible_truncation)]
        let now = self.clock.now() as i64;
        let bearer = self.key.jwt(&self.app_id, now)?;
        let response = self
            .http
            .send(GithubRequest {
                post,
                path: path.clone(),
                bearer,
                body,
            })
            .await?;
        if (200..300).contains(&response.status) {
            return Ok(response.body);
        }
        let message = response
            .body
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("no message");
        let text = format!(
            "GitHub answered {} {path} with {}: {message}",
            if post { "POST" } else { "GET" },
            response.status
        );
        Err(match response.status {
            404 => Error::NotFound(text),
            401 | 403 => Error::refused(format!(
                "{text} (the App's key or permissions were refused)"
            )),
            _ => Error::Unavailable(text),
        })
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `owner/name`, both parts GitHub-legal.
pub fn split_repo(repo: &str) -> Result<(&str, &str), Error> {
    let legal = |part: &str, dot: bool| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || (dot && (c == '.' || c == '_')))
    };
    match repo.split_once('/') {
        Some((owner, name)) if legal(owner, false) && legal(name, true) => Ok((owner, name)),
        _ => Err(Error::refused(format!(
            "repository `{repo}` is not owner/name"
        ))),
    }
}

/// The token in GitHub's answer, once it is checked to hold exactly the permissions and the one repository asked for:
/// an App configured wider than the request, or a token for more repositories, is refused, not passed on.
fn granted(
    answer: &Value,
    name: &str,
    asked: &BTreeMap<&'static str, &'static str>,
) -> Result<(f64, InstallationToken), Error> {
    let text = |key: &str| {
        answer
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
    };
    let (Some(token), Some(expires_at)) = (text("token"), text("expires_at")) else {
        return Err(Error::internal(
            "GitHub's access_tokens answer has no token or expires_at",
        ));
    };
    let mut permissions: BTreeMap<String, String> = answer
        .get("permissions")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
        .collect();
    // GitHub adds metadata:read to every installation token.
    permissions.remove("metadata");
    let wanted: BTreeMap<String, String> = asked
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    if permissions != wanted {
        return Err(Error::refused(format!(
            "GitHub granted {permissions:?}, not {wanted:?}: no token handed out"
        )));
    }
    let repositories: Vec<String> = answer
        .get("repositories")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|r| r.get("name")?.as_str().map(str::to_owned))
        .collect();
    if repositories.len() != 1 || !repositories.iter().any(|r| r.eq_ignore_ascii_case(name)) {
        return Err(Error::refused(format!(
            "GitHub granted repositories {repositories:?}, not [{name:?}]: no token handed out"
        )));
    }
    let deadline = expires_at.parse::<jiff::Timestamp>().map_err(|e| {
        Error::internal(format!(
            "GitHub's expires_at `{expires_at}` is not a time: {e}"
        ))
    })?;
    #[allow(clippy::as_conversions, clippy::cast_precision_loss)]
    let deadline = deadline.as_second() as f64;
    Ok((
        deadline,
        InstallationToken {
            token: token.to_owned(),
            expires_at: expires_at.to_owned(),
            repositories,
            permissions,
        },
    ))
}

#[cfg(test)]
mod tests;
