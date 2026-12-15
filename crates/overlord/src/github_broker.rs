//! The GitHub tokens overlordd hands its sessions (`POST /api/github/token`): an isolated session holds no GitHub
//! credential of its own, so its `git` (through `overlord git-credential`) and its `gh` (through `overlord gh-shim`) ask
//! overlordd for one, per repository. Where a token comes from is a [`GithubTokenSource`]; overlordd builds its one
//! with [`source_for_daemon`].

use std::sync::Arc;

use overlord_core::exec::Exec;
use overlord_core::state::StateDir;
use overlord_core::{Env, Error};

use crate::rpc::backend::BoxFuture;

/// The daemon setting naming the source (`overlordd.json`, else the environment): `account` (the default).
pub const TOKEN_SOURCE_SETTING: &str = "github.token-source";

/// A session's ask for a token to `repo`, as `account` (the workspace's `github.accounts` entry for its owner).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenRequest {
    pub session: String,
    /// `owner/name`, checked by [`valid_repo`].
    pub repo: String,
    pub account: String,
    /// Whether the token may change `.github/workflows`.
    pub workflows: bool,
    /// Whether the asking session is its workspace's main session.
    pub main_session: bool,
}

/// Which source issued a token, and the value of [`TOKEN_SOURCE_SETTING`] naming it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenSourceKind {
    /// The account's own token ([`AccountTokenSource`]).
    Account,
    /// The GitHub App's installation tokens.
    App,
}

impl TokenSourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            TokenSourceKind::Account => "account",
            TokenSourceKind::App => "app",
        }
    }

    /// The kind `value` spells, `None` for any other.
    pub fn parse(value: &str) -> Option<TokenSourceKind> {
        [TokenSourceKind::Account, TokenSourceKind::App]
            .into_iter()
            .find(|kind| kind.as_str() == value)
    }
}

impl std::fmt::Display for TokenSourceKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A token issued for one [`TokenRequest`]. Its `Debug` never prints the token.
#[derive(Clone, PartialEq, Eq)]
pub struct IssuedToken {
    pub token: String,
    /// When it stops working (ISO 8601); `None` for a token that lasts until revoked.
    pub expires_at: Option<String>,
    pub source: TokenSourceKind,
}

impl std::fmt::Debug for IssuedToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IssuedToken")
            .field("token", &"[redacted]")
            .field("expires_at", &self.expires_at)
            .field("source", &self.source.as_str())
            .finish()
    }
}

/// Where overlordd's GitHub tokens come from.
pub trait GithubTokenSource: Send + Sync + std::fmt::Debug {
    fn issue(&self, req: &TokenRequest) -> BoxFuture<'_, IssuedToken>;
}

/// The account's own token, `gh auth token -u <account>` as overlordd's user runs it: it lasts until revoked and
/// reaches whatever the account reaches, `workflows` or not.
#[derive(Debug)]
pub struct AccountTokenSource {
    pub exec: Arc<dyn Exec>,
}

impl GithubTokenSource for AccountTokenSource {
    fn issue(&self, req: &TokenRequest) -> BoxFuture<'_, IssuedToken> {
        let exec = Arc::clone(&self.exec);
        let account = req.account.clone();
        Box::pin(async move {
            let auth = tokio::task::spawn_blocking(move || {
                crate::github_app::daemon::account_auth(exec.as_ref(), &account)
            })
            .await
            .map_err(Error::internal)??;
            let token = auth
                .token()
                .ok_or_else(|| Error::internal("gh auth token gave no token"))?
                .to_owned();
            Ok(IssuedToken {
                token,
                expires_at: None,
                source: TokenSourceKind::Account,
            })
        })
    }
}

/// A source the setting does not name: every ask is refused with `why`.
#[derive(Debug)]
struct RefusingSource {
    why: String,
}

impl GithubTokenSource for RefusingSource {
    fn issue(&self, _req: &TokenRequest) -> BoxFuture<'_, IssuedToken> {
        let why = self.why.clone();
        Box::pin(async move { Err(Error::refused(why)) })
    }
}

/// overlordd's source, by [`TOKEN_SOURCE_SETTING`] read once here: `account` (or unset) gives the account's token, `app`
/// the GitHub App's installation tokens (`github_app`, its key in the state dir as [`StateDir::resolve`] finds it); any
/// other value, an `app` with no App registered or no valid state dir, or a setting that cannot be read, refuses every
/// ask naming why.
pub fn source_for_daemon(env: &Env, exec: Arc<dyn Exec>) -> Arc<dyn GithubTokenSource> {
    match crate::config::daemon::daemon_setting(env, TOKEN_SOURCE_SETTING) {
        Ok(None) => Arc::new(AccountTokenSource { exec }),
        Ok(Some(value)) if TokenSourceKind::parse(&value) == Some(TokenSourceKind::Account) => {
            Arc::new(AccountTokenSource { exec })
        }
        Ok(Some(value)) if TokenSourceKind::parse(&value) == Some(TokenSourceKind::App) => {
            match StateDir::resolve(env).and_then(|dir| {
                crate::github_app::app_source(dir.path(), Arc::new(overlord_core::SystemClock))
            }) {
                Ok(source) => source,
                Err(e) => Arc::new(RefusingSource {
                    why: e.message().to_owned(),
                }),
            }
        }
        Ok(Some(value)) => Arc::new(RefusingSource {
            why: format!(
                "{TOKEN_SOURCE_SETTING} is {value:?}: this overlordd issues GitHub tokens from `account` or `app`; set it to one of them or unset it, and restart overlordd"
            ),
        }),
        Err(e) => Arc::new(RefusingSource {
            why: format!("{TOKEN_SOURCE_SETTING} could not be read: {}", e.message()),
        }),
    }
}

/// Whether `repo` is `owner/name` as GitHub spells them: an owner of ASCII letters, digits and `-` (not `-`-led), a
/// name of ASCII letters, digits, `.`, `_` and `-` that is not `.` or `..`, at most 100 bytes each.
pub fn valid_repo(repo: &str) -> bool {
    let Some((owner, name)) = repo.split_once('/') else {
        return false;
    };
    let owner_ok = !owner.is_empty()
        && owner.len() <= 100
        && !owner.starts_with('-')
        && owner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let name_ok = !name.is_empty()
        && name.len() <= 100
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    owner_ok && name_ok
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use overlord_core::FakeExec;
    use overlord_core::exec::Ran;

    use super::*;

    fn request() -> TokenRequest {
        TokenRequest {
            session: "Ann".to_owned(),
            repo: "acme/app".to_owned(),
            account: "octocat".to_owned(),
            workflows: false,
            main_session: false,
        }
    }

    #[test]
    fn a_repo_is_owner_slash_name_in_githubs_characters() {
        for good in ["acme/app", "Acme-1/app.rs", "a/b_c-d.e"] {
            assert!(valid_repo(good), "{good}");
        }
        for bad in [
            "acme",
            "acme/",
            "/app",
            "acme/app/x",
            "acme/..",
            "acme/.",
            "-acme/app",
            "ac me/app",
            "acme/app;rm",
            "acme/ap$p",
        ] {
            assert!(!valid_repo(bad), "{bad}");
        }
    }

    #[test]
    fn an_issued_tokens_debug_never_prints_the_token() {
        let issued = IssuedToken {
            token: "gho_secret".to_owned(),
            expires_at: None,
            source: TokenSourceKind::Account,
        };
        assert!(!format!("{issued:?}").contains("gho_secret"));
    }

    #[tokio::test]
    async fn the_account_source_gives_the_accounts_own_token() {
        let exec = Arc::new(FakeExec::new().on("auth token -u octocat", Ran::ok("gho_abc\n")));
        let issued = AccountTokenSource { exec }.issue(&request()).await.unwrap();
        assert_eq!(issued.token, "gho_abc");
        assert_eq!(issued.source, TokenSourceKind::Account);
        assert_eq!(issued.expires_at, None);
    }

    #[tokio::test]
    async fn a_token_source_the_setting_does_not_know_refuses_naming_the_setting() {
        let dir = tempfile::tempdir().unwrap();
        let env = Env::empty()
            .with("HOME", dir.path().to_str().unwrap())
            .with(TOKEN_SOURCE_SETTING, "pat");
        let source = source_for_daemon(&env, Arc::new(FakeExec::new()));
        let refused = source.issue(&request()).await.unwrap_err();
        assert!(
            refused.message().contains(TOKEN_SOURCE_SETTING),
            "{refused:?}"
        );
    }

    #[tokio::test]
    async fn the_app_source_refuses_a_state_dir_overlordd_itself_refuses() {
        let dir = tempfile::tempdir().unwrap();
        let env = Env::empty()
            .with("HOME", dir.path().to_str().unwrap())
            .with("OVERLORD_STATE_DIR", "state")
            .with(TOKEN_SOURCE_SETTING, "app");
        let source = source_for_daemon(&env, Arc::new(FakeExec::new()));
        let refused = source.issue(&request()).await.unwrap_err();
        assert!(
            refused.message().contains("not an absolute path"),
            "{refused:?}"
        );
    }

    #[tokio::test]
    async fn the_app_source_without_a_registered_app_refuses_naming_how_to_register_it() {
        let dir = tempfile::tempdir().unwrap();
        let env = Env::empty()
            .with("HOME", dir.path().to_str().unwrap())
            .with("OVERLORD_STATE_DIR", dir.path().to_str().unwrap())
            .with(TOKEN_SOURCE_SETTING, "app");
        let source = source_for_daemon(&env, Arc::new(FakeExec::new()));
        let refused = source.issue(&request()).await.unwrap_err();
        assert!(refused.message().contains("exchange.sh"), "{refused:?}");
        assert!(
            refused.message().contains(TOKEN_SOURCE_SETTING),
            "{refused:?}"
        );
    }
}
