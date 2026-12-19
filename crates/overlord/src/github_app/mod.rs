//! A GitHub App as a token source: overlordd signs the App's JWT with a private key only it reads and trades it for an
//! installation token holding the permissions a use needs, for one repository or for every repository of one owner
//! the App is installed on (1 h). Two Apps use it: `les-sherpas-overlord-agents` mints sessions' tokens (never admin), and
//! overlordd's own App (registered as `les-sherpas-overlord`) mints overlordd's ([`daemon::DaemonGithub`]). Nothing
//! here talks to GitHub except through [`GithubHttp`].
//!
//! Spec: docs/specs/2026-12-15-github-app-tokens.md.

pub mod daemon;
mod http;
mod source;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use overlord_core::{Clock, Error};
use overlord_github_app_key::AppKey;
use serde_json::{Value, json};

pub use http::{API_ROOT, EnvGithub, GithubHttp, GithubRequest, GithubResponse, ReqwestGithub};
pub use source::app_source;

use overlord_core::state::{GITHUB_APP_FILE as APP_FILE, GITHUB_APP_KEY_FILE as APP_KEY_FILE};

use crate::locks::lock;

/// A cached token is handed out again only while it has this long to live.
const REUSE_MARGIN_SECONDS: f64 = 600.0;
/// How long a "not installed" answer stands before GitHub is asked again: an installation made meanwhile is used from
/// then on.
const ABSENT_SECONDS: f64 = 600.0;

/// What a token may do. No use writes `administration`; only [`TokenUse::Overlordd`] reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TokenUse {
    /// What a ticket's session does on its repository: push branches, open and read pull requests, read checks and CI.
    Session,
    /// A session's permissions plus `workflows: write`, to push a change under `.github/workflows`.
    SessionWithWorkflows,
    /// overlordd's own calls on a repository (overlordd's own GitHub App): read and land pull requests (update-branch, squash
    /// merge, close, open a revert), rerun failed CI jobs (`actions: write`), read releases. `workflows: write` because
    /// GitHub refuses an App's update-branch or merge whose diff touches `.github/workflows` without it;
    /// `administration: read` for the repository's `allow_*_merge` flags.
    Overlordd,
    /// overlordd's read-only calls on every repository of an owner: a merge slot's pull request read.
    OverlorddRead,
    /// A plugin's `github.graphql` read on every repository of an owner: [`TokenUse::OverlorddRead`] plus the issues
    /// and, on an organisation, its projects (V2), which a project board reads.
    PluginRead,
}

impl TokenUse {
    pub fn permissions(self) -> BTreeMap<&'static str, &'static str> {
        match self {
            TokenUse::Session | TokenUse::SessionWithWorkflows => {
                let mut permissions = BTreeMap::from([
                    ("contents", "write"),
                    ("pull_requests", "write"),
                    ("checks", "read"),
                    ("statuses", "read"),
                    ("actions", "read"),
                ]);
                if self == TokenUse::SessionWithWorkflows {
                    permissions.insert("workflows", "write");
                }
                permissions
            }
            TokenUse::Overlordd => BTreeMap::from([
                ("contents", "write"),
                ("pull_requests", "write"),
                ("actions", "write"),
                ("workflows", "write"),
                ("checks", "read"),
                ("statuses", "read"),
                ("administration", "read"),
            ]),
            TokenUse::OverlorddRead => BTreeMap::from([
                ("contents", "read"),
                ("pull_requests", "read"),
                ("checks", "read"),
                ("statuses", "read"),
                ("actions", "read"),
            ]),
            TokenUse::PluginRead => {
                let mut permissions = TokenUse::OverlorddRead.permissions();
                permissions.insert("issues", "read");
                permissions.insert(ORG_PROJECTS, "read");
                permissions
            }
        }
    }
}

/// The organisation permission that reads its projects (V2); a user's installation has none to grant.
pub const ORG_PROJECTS: &str = "organization_projects";

/// What an owner-wide token ask came to.
#[derive(Debug)]
pub enum OwnerToken {
    /// The App is not installed on the owner.
    NotInstalled,
    Token(InstallationToken),
    /// The App is installed but its installation lacks these of the asked permissions, as `name: level`: GitHub
    /// refuses a token wider than the installation.
    Lacks(Vec<String>),
}

/// The permissions of `asked` that `held` (an installation's, as GitHub lists them) does not reach, as `name: level`;
/// a `write` holds a `read`.
pub fn lacking(asked: &BTreeMap<&str, &str>, held: &serde_json::Map<String, Value>) -> Vec<String> {
    asked
        .iter()
        .filter(|(name, level)| {
            let has = held.get(**name).and_then(Value::as_str);
            !(has == Some(**level) || (**level == "read" && has == Some("write")))
        })
        .map(|(name, level)| format!("{name}: {level}"))
        .collect()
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

/// A cached token's key: `owner/name` for a repository's token, a bare `owner` (no `/`) for an owner-wide one, both
/// lowercased.
type CacheKey = (String, TokenUse);

#[derive(Debug)]
pub struct GithubAppMinter {
    app_id: String,
    /// The App's slug, as GitHub names it in its settings URL (`app <id>` when its info file names none): what a "not
    /// installed" refusal tells to configure.
    slug: String,
    key: AppKey,
    http: Arc<dyn GithubHttp>,
    clock: Arc<dyn Clock>,
    /// Installation ids by `owner/name` or bare `owner`: they never change while the App stays installed.
    installations: Mutex<BTreeMap<String, u64>>,
    /// When GitHub last said the App is not installed on a key of `installations`: not asked again for
    /// [`ABSENT_SECONDS`], so a repository overlordd reads every round without the App costs no call per read.
    absent: Mutex<BTreeMap<String, f64>>,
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
            slug: format!("app {app_id}"),
            app_id,
            key,
            http,
            clock,
            installations: Mutex::new(BTreeMap::new()),
            absent: Mutex::new(BTreeMap::new()),
            cache: Mutex::new(BTreeMap::new()),
        }
    }

    /// This minter, naming its App `slug` (as GitHub names it) in what it says.
    #[must_use]
    pub fn with_slug(mut self, slug: String) -> GithubAppMinter {
        self.slug = slug;
        self
    }

    /// The App's slug, as GitHub names it.
    pub fn slug(&self) -> &str {
        &self.slug
    }

    /// The App `les-sherpas-overlord-agents`: the state dir's `github-app.json` and `github-app.pem`, as [`Self::from_files`].
    pub fn from_state_dir(
        dir: &std::path::Path,
        http: Arc<dyn GithubHttp>,
        clock: Arc<dyn Clock>,
    ) -> Result<Option<GithubAppMinter>, Error> {
        GithubAppMinter::from_files(&dir.join(APP_FILE), &dir.join(APP_KEY_FILE), http, clock)
    }

    /// The minter an App's `info` file (`{"app_id", "slug"}`, as `scripts/github-app/exchange.sh` writes it; `slug` may
    /// be left out) and its
    /// `pem` key describe; `None` when neither file exists (the App is not registered here), an error when one is there
    /// and unusable.
    pub fn from_files(
        info: &std::path::Path,
        pem: &std::path::Path,
        http: Arc<dyn GithubHttp>,
        clock: Arc<dyn Clock>,
    ) -> Result<Option<GithubAppMinter>, Error> {
        if !info.exists() && !pem.exists() {
            return Ok(None);
        }
        let shown = info.display();
        let read =
            |path: &std::path::Path| std::fs::read_to_string(path).map_err(|e| Error::io(path, &e));
        let parsed: Value = serde_json::from_str(&read(info)?)
            .map_err(|e| Error::refused(format!("{shown} is not JSON: {e}")))?;
        let app_id = match parsed.get("app_id") {
            Some(Value::String(id)) if !id.is_empty() => id.clone(),
            Some(Value::Number(id)) => id.to_string(),
            _ => return Err(Error::refused(format!("{shown} has no `app_id`"))),
        };
        let key = AppKey::from_pem(&read(pem)?)?;
        let minter = GithubAppMinter::new(app_id, key, http, clock);
        Ok(Some(match parsed.get("slug") {
            Some(Value::String(slug)) if !slug.is_empty() => minter.with_slug(slug.clone()),
            _ => minter,
        }))
    }

    /// The token the broker hands a session: `workflows: write` only to the main session, which owns the push ladder;
    /// any other session asking for it is refused, whatever the repository.
    pub async fn session_token(
        &self,
        repo: &str,
        workflows: bool,
        main_session: bool,
    ) -> Result<InstallationToken, Error> {
        let tier = match (workflows, main_session) {
            (false, _) => TokenUse::Session,
            (true, true) => TokenUse::SessionWithWorkflows,
            (true, false) => {
                return Err(Error::refused(
                    "workflows token: main session only; ask the main session to push the change under .github/workflows",
                ));
            }
        };
        self.token(repo, tier).await
    }

    /// A token for `repo` (`owner/name`) holding `tier`'s permissions, from the cache while it has ten minutes left;
    /// refused naming how to install the App when it is not installed on `repo`.
    pub async fn token(&self, repo: &str, tier: TokenUse) -> Result<InstallationToken, Error> {
        self.token_if_installed(repo, tier).await?.ok_or_else(|| {
            Error::refused(format!(
                "the GitHub App is not installed on {repo}: install it on that repository (org settings > GitHub Apps > {} > Configure)",
                self.slug
            ))
        })
    }

    /// As [`Self::token`], `None` when the App is not installed on `repo`.
    pub async fn token_if_installed(
        &self,
        repo: &str,
        tier: TokenUse,
    ) -> Result<Option<InstallationToken>, Error> {
        let (owner, name) = split_repo(repo)?;
        let key = (repo.to_ascii_lowercase(), tier);
        if let Some(token) = self.cached(&key) {
            return Ok(Some(token));
        }
        let Some(installation) = self
            .installation(key.0.clone(), format!("/repos/{owner}/{name}/installation"))
            .await?
        else {
            return Ok(None);
        };
        let asked = tier.permissions();
        let answer = self
            .call(
                true,
                format!("/app/installations/{installation}/access_tokens"),
                Some(json!({"repositories": [name], "permissions": asked})),
            )
            .await?;
        let (deadline, token) = granted(&answer, Some(name), &asked)?;
        lock(&self.cache).insert(key, (deadline, token.clone()));
        Ok(Some(token))
    }

    /// A token for every repository the App is installed on under `owner` (an organisation or a user), holding
    /// `tier`'s permissions; `None` when the App is not installed on `owner`. An installation that lacks some of them
    /// is refused, naming them.
    pub async fn owner_token_if_installed(
        &self,
        owner: &str,
        tier: TokenUse,
    ) -> Result<Option<InstallationToken>, Error> {
        match self.owner_token(owner, tier).await? {
            OwnerToken::NotInstalled => Ok(None),
            OwnerToken::Token(token) => Ok(Some(token)),
            OwnerToken::Lacks(missing) => Err(Error::refused(format!(
                "the GitHub App {}'s installation on {owner} lacks {}: grant them in the App's settings",
                self.slug,
                missing.join(", ")
            ))),
        }
    }

    /// As [`Self::owner_token_if_installed`], an installation without `tier`'s permissions said apart. A user's
    /// installation is not asked for [`ORG_PROJECTS`], which only an organisation has.
    pub async fn owner_token(&self, owner: &str, tier: TokenUse) -> Result<OwnerToken, Error> {
        if owner.is_empty() || !owner.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(Error::refused(format!("`{owner}` is not a GitHub owner")));
        }
        let key = (owner.to_ascii_lowercase(), tier);
        if let Some(token) = self.cached(&key) {
            return Ok(OwnerToken::Token(token));
        }
        let mut organisation = true;
        let mut installation = self
            .installation(key.0.clone(), format!("/orgs/{owner}/installation"))
            .await?;
        if installation.is_none() {
            organisation = false;
            installation = self
                .installation(key.0.clone(), format!("/users/{owner}/installation"))
                .await?;
        }
        let Some(installation) = installation else {
            return Ok(OwnerToken::NotInstalled);
        };
        let mut asked = tier.permissions();
        if !organisation {
            asked.remove(ORG_PROJECTS);
        }
        let answer = match self
            .call(
                true,
                format!("/app/installations/{installation}/access_tokens"),
                Some(json!({"permissions": asked})),
            )
            .await
        {
            Ok(answer) => answer,
            // GitHub answers 422 to permissions the installation was not granted: read what it holds, now, since an
            // owner may accept new permissions at any time.
            Err(refused) => {
                let held = self
                    .call(false, format!("/app/installations/{installation}"), None)
                    .await?;
                let missing = held
                    .get("permissions")
                    .and_then(Value::as_object)
                    .map(|held| lacking(&asked, held))
                    .unwrap_or_default();
                return if missing.is_empty() {
                    Err(refused)
                } else {
                    Ok(OwnerToken::Lacks(missing))
                };
            }
        };
        let (deadline, token) = granted(&answer, None, &asked)?;
        lock(&self.cache).insert(key, (deadline, token.clone()));
        Ok(OwnerToken::Token(token))
    }

    fn cached(&self, key: &CacheKey) -> Option<InstallationToken> {
        lock(&self.cache)
            .get(key)
            .filter(|(deadline, _)| *deadline - self.clock.now() >= REUSE_MARGIN_SECONDS)
            .map(|(_, token)| token.clone())
    }

    /// The installation id `path` answers, kept under `key`; `None` when GitHub answers 404 (not installed there),
    /// remembered for [`ABSENT_SECONDS`].
    async fn installation(&self, key: String, path: String) -> Result<Option<u64>, Error> {
        if let Some(id) = lock(&self.installations).get(&key) {
            return Ok(Some(*id));
        }
        let absent_key = format!("{key} {path}");
        let now = self.clock.now();
        if lock(&self.absent)
            .get(&absent_key)
            .is_some_and(|at| now - at < ABSENT_SECONDS)
        {
            return Ok(None);
        }
        let answer = match self.call(false, path.clone(), None).await {
            Ok(answer) => answer,
            Err(Error::NotFound(_)) => {
                lock(&self.absent).insert(absent_key, now);
                return Ok(None);
            }
            Err(other) => return Err(other),
        };
        let id = answer
            .get("id")
            .and_then(Value::as_u64)
            .ok_or_else(|| Error::internal(format!("GitHub's answer to GET {path} has no id")))?;
        lock(&self.installations).insert(key, id);
        Ok(Some(id))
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

/// `owner/name` as [`crate::github_broker::valid_repo`] accepts it: a name of `.` or `..` would put another path into
/// the API URL the minter builds.
pub fn split_repo(repo: &str) -> Result<(&str, &str), Error> {
    match repo.split_once('/') {
        Some(parts) if crate::github_broker::valid_repo(repo) => Ok(parts),
        _ => Err(Error::refused(format!(
            "repository `{repo}` is not owner/name"
        ))),
    }
}

/// The token in GitHub's answer, once it is checked to hold exactly the permissions and, for `name`, the one repository
/// asked for: an App configured wider than the request, or a token for more repositories, is refused, not passed on.
/// `None`: an owner-wide token, whatever repositories the installation holds.
fn granted(
    answer: &Value,
    name: Option<&str>,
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
    if let Some(name) = name
        && (repositories.len() != 1 || !repositories.iter().any(|r| r.eq_ignore_ascii_case(name)))
    {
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
