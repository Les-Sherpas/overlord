//! The GitHub tokens overlordd hands its sessions (`POST /api/github/token`): an isolated session holds no GitHub
//! credential of its own, so its `git` (through `overlord git-credential`) and its `gh` (through `overlord gh-shim`) ask
//! overlordd for one, per repository. Where a token comes from is a [`GithubTokenSource`]; overlordd's is a
//! [`LiveTokenSource`], which reads [`TOKEN_SOURCE_SETTING`] on every ask so a change applies without a restart.

use std::path::Path;
use std::sync::{Arc, Mutex};

use overlord_core::exec::Exec;
use overlord_core::state::{GITHUB_APP_FILE, GITHUB_APP_KEY_FILE, StateDir};
use overlord_core::{Env, Error};

use crate::rpc::backend::BoxFuture;

/// The daemon setting naming the source (`overlordd.json`, written by `config set github.token-source`, else the
/// environment): `account` (the default) or `app`. Read on every token ask.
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

/// [`TOKEN_SOURCE_SETTING`] as it stands now: unset is `account`; a value naming no source, or a setting that cannot be
/// read, is refused naming the fix.
pub fn configured_kind(env: &Env) -> Result<TokenSourceKind, Error> {
    let value = crate::config::daemon::daemon_setting(env, TOKEN_SOURCE_SETTING).map_err(|e| {
        Error::refused(format!(
            "{TOKEN_SOURCE_SETTING} could not be read: {}",
            e.message()
        ))
    })?;
    match value {
        None => Ok(TokenSourceKind::Account),
        Some(value) => TokenSourceKind::parse(&value).ok_or_else(|| {
            Error::refused(format!(
                "{TOKEN_SOURCE_SETTING} is {value:?}: this overlordd issues GitHub tokens from `account` or `app`; \
                 `overlord config set --id {TOKEN_SOURCE_SETTING} --value account` (or `app`)"
            ))
        }),
    }
}

/// The App's two files in the state dir, as bytes (empty when absent): what a cached App source was built from.
type AppFiles = (Vec<u8>, Vec<u8>);

fn read_app_files(dir: &Path) -> AppFiles {
    let read = |name: &str| std::fs::read(dir.join(name)).unwrap_or_default();
    (read(GITHUB_APP_FILE), read(GITHUB_APP_KEY_FILE))
}

/// Builds the `app` source of a state dir; [`crate::github_app::app_source`] in overlordd, a fake GitHub in tests.
pub type AppSourceBuilder =
    Arc<dyn Fn(&Path) -> Result<Arc<dyn GithubTokenSource>, Error> + Send + Sync>;

/// overlordd's source: on every ask it reads [`TOKEN_SOURCE_SETTING`] ([`configured_kind`]) and hands the ask to the
/// account's token or the GitHub App's installation tokens, so `config set github.token-source` applies to the next
/// ask, no restart. The App's minter is kept while its files in the state dir ([`StateDir::resolve`]) stay the same
/// bytes, so its installation and token caches live across asks; an App registered or replaced later is picked up on
/// the next ask. An `app` with no App registered, or no valid state dir, refuses the ask naming why.
pub struct LiveTokenSource {
    env: Env,
    account: AccountTokenSource,
    build_app: AppSourceBuilder,
    app: Mutex<Option<(AppFiles, Arc<dyn GithubTokenSource>)>>,
}

impl std::fmt::Debug for LiveTokenSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveTokenSource")
            .field("account", &self.account)
            .finish_non_exhaustive()
    }
}

impl LiveTokenSource {
    pub fn new(env: Env, exec: Arc<dyn Exec>, build_app: AppSourceBuilder) -> LiveTokenSource {
        LiveTokenSource {
            env,
            account: AccountTokenSource { exec },
            build_app,
            app: Mutex::new(None),
        }
    }

    fn app_source(&self) -> Result<Arc<dyn GithubTokenSource>, Error> {
        let dir = StateDir::resolve(&self.env)?;
        let files = read_app_files(dir.path());
        let mut cached = crate::locks::lock(&self.app);
        if let Some((built_from, source)) = cached.as_ref()
            && *built_from == files
        {
            return Ok(Arc::clone(source));
        }
        let source = (self.build_app)(dir.path())?;
        *cached = Some((files, Arc::clone(&source)));
        Ok(source)
    }
}

/// overlordd's [`LiveTokenSource`]: the App's tokens from api.github.com.
pub fn source_for_daemon(env: &Env, exec: Arc<dyn Exec>) -> Arc<dyn GithubTokenSource> {
    Arc::new(LiveTokenSource::new(
        env.clone(),
        exec,
        Arc::new(|dir| crate::github_app::app_source(dir, Arc::new(overlord_core::SystemClock))),
    ))
}

impl GithubTokenSource for LiveTokenSource {
    fn issue(&self, req: &TokenRequest) -> BoxFuture<'_, IssuedToken> {
        let req = req.clone();
        Box::pin(async move {
            match configured_kind(&self.env)? {
                TokenSourceKind::Account => self.account.issue(&req).await,
                TokenSourceKind::App => self.app_source()?.issue(&req).await,
            }
        })
    }
}

/// What `config set github.token-source` refuses: a value naming no source, and `app` while no GitHub App is
/// registered in the state dir (every ask would then be refused).
pub fn check_token_source(env: &Env, value: &str) -> Result<(), Error> {
    match TokenSourceKind::parse(value) {
        None => Err(Error::refused(format!(
            "{TOKEN_SOURCE_SETTING} takes `account` or `app`; not {value:?}"
        ))),
        Some(TokenSourceKind::Account) => Ok(()),
        Some(TokenSourceKind::App) => {
            let dir = StateDir::resolve(env)?;
            crate::github_app::app_source(dir.path(), Arc::new(overlord_core::SystemClock))
                .map(|_| ())
        }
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
    use crate::config::daemon::DaemonFile;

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

    /// An `app` source answering every ask with `ghs_stub`.
    #[derive(Debug)]
    struct StubApp;

    impl GithubTokenSource for StubApp {
        fn issue(&self, _req: &TokenRequest) -> BoxFuture<'_, IssuedToken> {
            Box::pin(async {
                Ok(IssuedToken {
                    token: "ghs_stub".to_owned(),
                    expires_at: Some("2026-12-16T13:00:00Z".to_owned()),
                    source: TokenSourceKind::App,
                })
            })
        }
    }

    #[tokio::test]
    async fn a_token_ask_after_the_setting_changes_uses_the_new_source_without_a_restart() {
        let home = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let env = Env::empty()
            .with("HOME", home.path().to_str().unwrap())
            .with("OVERLORD_STATE_DIR", state.path().to_str().unwrap());
        let exec = Arc::new(FakeExec::new().on("auth token -u octocat", Ran::ok("gho_abc\n")));
        let built = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = Arc::clone(&built);
        let source = LiveTokenSource::new(
            env.clone(),
            exec,
            Arc::new(move |_| {
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let stub: Arc<dyn GithubTokenSource> = Arc::new(StubApp);
                Ok(stub)
            }),
        );

        assert_eq!(
            source.issue(&request()).await.unwrap().source,
            TokenSourceKind::Account
        );

        DaemonFile::of(&env)
            .write(TOKEN_SOURCE_SETTING, "app")
            .unwrap();
        let via_app = source.issue(&request()).await.unwrap();
        assert_eq!(
            (via_app.source, via_app.token.as_str()),
            (TokenSourceKind::App, "ghs_stub")
        );
        source.issue(&request()).await.unwrap();
        assert_eq!(
            built.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "the App source is kept across asks while its files stay the same"
        );

        DaemonFile::of(&env)
            .write(TOKEN_SOURCE_SETTING, "account")
            .unwrap();
        let back = source.issue(&request()).await.unwrap();
        assert_eq!(
            (back.source, back.token.as_str()),
            (TokenSourceKind::Account, "gho_abc")
        );
    }

    #[test]
    fn the_setting_takes_account_or_app_and_app_only_once_an_app_is_registered() {
        let dir = tempfile::tempdir().unwrap();
        let env = Env::empty()
            .with("HOME", dir.path().to_str().unwrap())
            .with("OVERLORD_STATE_DIR", dir.path().to_str().unwrap());
        check_token_source(&env, "account").unwrap();
        let refused = check_token_source(&env, "pat").unwrap_err();
        assert!(
            refused.message().contains("`account` or `app`"),
            "{refused:?}"
        );
        let refused = check_token_source(&env, "app").unwrap_err();
        assert!(refused.message().contains("exchange.sh"), "{refused:?}");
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
