//! Who overlordd calls GitHub as for its own work (merge slots and lands, CI reruns, waits, releases, plugin reads):
//! overlordd's own GitHub App wherever it is installed, so no account token of a person is needed for those
//! repositories; elsewhere (a personal repository the App cannot be installed on) the `gh` account `github.accounts`
//! names for the owner, else the active `gh` account, as before the App.
//!
//! The App is the state dir's `github-app-overlordd.json` and `github-app-overlordd.pem`
//! ([`overlord_core::state::GITHUB_DAEMON_APP_FILE`]); one [`DaemonGithub`] per state dir per process
//! ([`DaemonGithub::shared`]), so every verb and pass shares its token cache. Spec:
//! docs/specs/2026-12-15-github-app-tokens.md §9.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use overlord_core::clock::clock_from_env;
use overlord_core::exec::{Call, Exec};
use overlord_core::json::js_trim;
use overlord_core::state::{GITHUB_DAEMON_APP_FILE, GITHUB_DAEMON_APP_KEY_FILE, StateDir};
use overlord_core::{Clock, Env, Error};

use super::{EnvGithub, GithubAppMinter, GithubHttp, Use};

/// What one `gh` call runs as: the `GH_TOKEN` it carries (none: the active `gh` account) and who that is, for a
/// message. Its `Debug` never shows the token.
#[derive(Clone, PartialEq, Eq)]
pub struct GhAuth {
    who: String,
    env: Vec<(String, String)>,
}

impl std::fmt::Debug for GhAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GhAuth")
            .field("who", &self.who)
            .finish_non_exhaustive()
    }
}

impl GhAuth {
    /// An installation token of the GitHub App `slug`.
    pub fn app(slug: &str, token: String) -> GhAuth {
        GhAuth {
            who: format!("the GitHub App {slug}"),
            env: vec![("GH_TOKEN".to_owned(), token)],
        }
    }

    /// The token of `gh` account `account`.
    pub fn account(account: &str, token: String) -> GhAuth {
        GhAuth {
            who: format!("gh account {account}"),
            env: vec![("GH_TOKEN".to_owned(), token)],
        }
    }

    /// The active `gh` account: no `GH_TOKEN`.
    pub fn active() -> GhAuth {
        GhAuth {
            who: "the active gh account".to_owned(),
            env: Vec::new(),
        }
    }

    /// The environment a `gh` call adds: `GH_TOKEN`, or nothing for the active account.
    pub fn env(&self) -> &[(String, String)] {
        &self.env
    }

    /// The token, none for the active account.
    pub fn token(&self) -> Option<&str> {
        self.env.first().map(|(_, token)| token.as_str())
    }

    /// Whom the calls run as, for a message: `the GitHub App les-sherpas-overlord`, `gh account octocat`, `the active gh account`.
    pub fn who(&self) -> &str {
        &self.who
    }

    /// Whether this is the active `gh` account, named by no one.
    pub fn is_active(&self) -> bool {
        self.env.is_empty()
    }
}

/// The `gh auth token` of `account`, refused naming the account when it is not signed in here.
pub fn account_auth(exec: &dyn Exec, account: &str) -> Result<GhAuth, Error> {
    let ran = exec.run(&Call::new(["gh", "auth", "token", "-u", account]));
    let token = js_trim(&ran.out);
    if ran.code != 0 || token.is_empty() {
        return Err(Error::internal(format!(
            "gh auth token -u {account} failed: {}",
            js_trim(&ran.err)
        )));
    }
    Ok(GhAuth::account(account, token.to_owned()))
}

/// overlordd's GitHub identity: overlordd's own GitHub App when it is registered here, with the fallback to `gh` accounts.
#[derive(Debug)]
pub struct DaemonGithub {
    /// `Ok(None)`: the App is not registered here. `Err`: its files are there and unusable, said at every call so a
    /// broken key never falls back to a person's token unnoticed.
    app: Result<Option<GithubAppMinter>, String>,
}

/// The [`DaemonGithub`] of each state dir this process opened.
static SHARED: Mutex<BTreeMap<PathBuf, Arc<DaemonGithub>>> = Mutex::new(BTreeMap::new());

impl DaemonGithub {
    /// The App described by `info` and `pem`, calling GitHub through `http`.
    pub fn from_files(
        info: &Path,
        pem: &Path,
        http: Arc<dyn GithubHttp>,
        clock: Arc<dyn Clock>,
    ) -> DaemonGithub {
        DaemonGithub {
            app: GithubAppMinter::from_files(info, pem, http, clock).map_err(|e| {
                format!(
                    "overlordd's GitHub App ({}) is unusable: {}",
                    info.display(),
                    e.message()
                )
            }),
        }
    }

    /// No App: every call runs as a `gh` account.
    pub fn none() -> DaemonGithub {
        DaemonGithub { app: Ok(None) }
    }

    /// The one [`DaemonGithub`] of `env`'s state dir in this process, read from its files the first time it is
    /// asked: registering the App takes effect at overlordd's next start. No state dir: [`DaemonGithub::none`]. Its
    /// clock is `env`'s ([`clock_from_env`]: frozen under test).
    pub fn shared(env: &Env) -> Arc<DaemonGithub> {
        let Ok(dir) = StateDir::resolve(env) else {
            return Arc::new(DaemonGithub::none());
        };
        let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(github) = shared.get(dir.path()) {
            return Arc::clone(github);
        }
        let github = Arc::new(match (EnvGithub::new(env), clock_from_env(env)) {
            (Ok(http), Ok(clock)) => DaemonGithub::from_files(
                &dir.path().join(GITHUB_DAEMON_APP_FILE),
                &dir.path().join(GITHUB_DAEMON_APP_KEY_FILE),
                Arc::new(http),
                clock,
            ),
            (Err(e), _) | (_, Err(e)) => DaemonGithub {
                app: Err(format!("overlordd's GitHub App: {}", e.message())),
            },
        });
        shared.insert(dir.path().to_path_buf(), Arc::clone(&github));
        github
    }

    fn minter(&self) -> Result<Option<&GithubAppMinter>, Error> {
        match &self.app {
            Ok(minter) => Ok(minter.as_ref()),
            Err(why) => Err(Error::refused(why.clone())),
        }
    }

    /// Who overlordd calls `repo` (`owner/name`) as: the App when it is installed on `repo`, else `account` (the
    /// owner's `github.accounts` entry), else the active `gh` account. A failure to mint the App's token is the
    /// error, never a fall back to a person's token.
    pub async fn auth(
        &self,
        exec: &Arc<dyn Exec>,
        repo: &str,
        account: Option<String>,
    ) -> Result<GhAuth, Error> {
        if let Some(minter) = self.minter()?
            && let Some(token) = minter.token_if_installed(repo, Use::Overlordd).await?
        {
            return Ok(GhAuth::app(minter.slug(), token.token));
        }
        account_or_active(exec, account).await
    }

    /// Who overlordd reads every repository of `owner` as, read-only (a plugin's GraphQL read): the App when it is
    /// installed on `owner`, else as [`DaemonGithub::auth`].
    pub async fn owner_read_auth(
        &self,
        exec: &Arc<dyn Exec>,
        owner: &str,
        account: Option<String>,
    ) -> Result<GhAuth, Error> {
        if let Some(minter) = self.minter()?
            && let Some(token) = minter
                .owner_token_if_installed(owner, Use::OverlorddRead)
                .await?
        {
            return Ok(GhAuth::app(minter.slug(), token.token));
        }
        account_or_active(exec, account).await
    }

    /// The pull request at `url` (a waits or pins target): read as the App when it is installed on its repository,
    /// else as [`overlord_core::github::url_pr`] reads it (every signed-in `gh` account in turn).
    pub async fn url_pr(
        &self,
        exec: &Arc<dyn Exec>,
        url: &str,
    ) -> Result<overlord_core::github::PullRequest, Error> {
        let app = match pr_url_repo(url) {
            Some(repo) => self.app_auth(&repo).await?,
            None => None,
        };
        let (exec, url) = (Arc::clone(exec), url.to_owned());
        tokio::task::spawn_blocking(move || match app {
            Some(auth) => overlord_core::github::url_pr_with(exec.as_ref(), auth.env(), &url),
            None => overlord_core::github::url_pr(exec.as_ref(), &url),
        })
        .await
        .map_err(Error::internal)?
    }

    /// The App's token for `repo`, none when the App is not registered or not installed there: the first of the
    /// tokens a release read tries.
    pub async fn app_auth(&self, repo: &str) -> Result<Option<GhAuth>, Error> {
        let Some(minter) = self.minter()? else {
            return Ok(None);
        };
        Ok(minter
            .token_if_installed(repo, Use::Overlordd)
            .await?
            .map(|token| GhAuth::app(minter.slug(), token.token)))
    }
}

/// The `owner/name` of a pull request URL (`https://github.com/<owner>/<name>/pull/<n>`); none for anything else.
fn pr_url_repo(url: &str) -> Option<String> {
    let rest = url.trim().strip_prefix("https://github.com/")?;
    let mut parts = rest.split('/');
    let (owner, name, pull) = (parts.next()?, parts.next()?, parts.next()?);
    (pull == "pull" && super::split_repo(&format!("{owner}/{name}")).is_ok())
        .then(|| format!("{owner}/{name}"))
}

async fn account_or_active(exec: &Arc<dyn Exec>, account: Option<String>) -> Result<GhAuth, Error> {
    let Some(account) = account else {
        return Ok(GhAuth::active());
    };
    let exec = Arc::clone(exec);
    tokio::task::spawn_blocking(move || account_auth(exec.as_ref(), &account))
        .await
        .map_err(Error::internal)?
}

#[cfg(test)]
mod tests;
