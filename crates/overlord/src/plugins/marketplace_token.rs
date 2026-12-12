//! A private marketplace's token. omp clones a marketplace with the `git` CLI (oh-my-pi `crates/vcs/src/git/cli.rs`,
//! "credential-bound network transfers"), which inherits omp's environment; omp keeps no credential per marketplace.
//! Overlord stores none either: a marketplace names one of Overlord's secrets (`secrets`, Settings → Security) by scope
//! and name in `marketplace_tokens`, and each omp command that may clone it (`marketplace add`, `marketplace update`,
//! `install`, `upgrade`) runs with that secret's value handed to git through git's own typed configuration environment
//! (`GIT_CONFIG_COUNT`, `GIT_CONFIG_KEY_<n>`, `GIT_CONFIG_VALUE_<n>`, git-config(1)): an `http.<url>.extraHeader` scoped to
//! the marketplace's https URL, so git sends it to that repository only, and never on a command line. Whatever omp says
//! back is masked ([`GitAuth::mask`]) before it reaches an error, a log or the API.
//!
//! A marketplace's name is its catalog's own, chosen by the catalog's author, so a name says nothing of where it comes
//! from: a row keeps the source the token was set for, and a [`Token`] is bound to it. [`GitAuth::new`] refuses any other
//! source, so a marketplace removed and replaced under the same name by another repository never gets the token.

use base64::Engine as _;
use overlord_core::{Env, Error};
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::manage::ManageError;
use crate::secrets::store::valid_name;
use crate::secrets::{Scope, SecretStore};

/// What git authenticates as with a token in HTTP Basic: GitHub takes any user name with a token as password and names
/// this one in its docs for installation tokens; a personal token works the same.
const BASIC_USER: &str = "x-access-token";

/// What a masked token reads as.
pub const MASK: &str = "****";

/// The Overlord secret a marketplace's token is read from: a reference, never the value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TokenSecret {
    pub scope: Scope,
    /// The secret's name, as Settings → Security lists it: `A-Z`, `0-9` and `_`.
    pub name: String,
}

/// A marketplace's token as the API shows it: the secret it is read from, whether that secret is set, and its hint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TokenView {
    pub scope: Scope,
    pub name: String,
    /// False: the marketplace names a secret that is not set, so a clone of it is refused until it is.
    pub stored: bool,
    /// The value's last 4 characters, as Settings → Security shows them; none for a short or unset value.
    pub hint: Option<String>,
}

fn row_secret(row: &rusqlite::Row<'_>, scope_at: usize) -> rusqlite::Result<TokenSecret> {
    let scope: String = row.get(scope_at)?;
    Ok(TokenSecret {
        scope: Scope::parse(&scope).unwrap_or(Scope::Perso),
        name: row.get(scope_at + 1)?,
    })
}

/// The secret `marketplace` takes its token from, if it names one.
pub fn stored(db: &Db, marketplace: &str) -> Result<Option<TokenSecret>, Error> {
    Ok(bound(db, marketplace)?.map(|(secret, _)| secret))
}

/// The secret `marketplace` takes its token from and the source the token was set for.
fn bound(db: &Db, marketplace: &str) -> Result<Option<(TokenSecret, String)>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT scope, name, source FROM marketplace_tokens WHERE marketplace = ?",
            [marketplace],
            |row| Ok((row_secret(row, 0)?, row.get(2)?)),
        )
        .optional()?)
}

/// Every marketplace that names a secret, by marketplace name.
pub fn all(db: &Db) -> Result<Vec<(String, TokenSecret)>, Error> {
    let conn = db.conn();
    let mut stmt = conn
        .prepare("SELECT marketplace, scope, name FROM marketplace_tokens ORDER BY marketplace")?;
    let rows = stmt
        .query_map([], |row| Ok((row.get(0)?, row_secret(row, 1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// `marketplace`, from `source`, takes its token from `secret` from now on; a name the secrets store would refuse is
/// refused.
pub fn set(
    db: &Db,
    marketplace: &str,
    secret: &TokenSecret,
    source: &str,
    now: f64,
) -> Result<(), Error> {
    valid_name(&secret.name)?;
    db.conn().execute(
        "INSERT INTO marketplace_tokens (marketplace, scope, name, source, set_ts) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (marketplace) DO UPDATE SET scope = excluded.scope, name = excluded.name,
           source = excluded.source, set_ts = excluded.set_ts",
        rusqlite::params![marketplace, secret.scope.name(), secret.name, source, now],
    )?;
    Ok(())
}

/// `marketplace` names no secret any more; true when it named one.
pub fn clear(db: &Db, marketplace: &str) -> Result<bool, Error> {
    Ok(db.conn().execute(
        "DELETE FROM marketplace_tokens WHERE marketplace = ?",
        [marketplace],
    )? > 0)
}

/// `marketplace`'s token as the API shows it, or none when it names no secret.
pub fn view(db: &Db, env: &Env, marketplace: &str) -> Result<Option<TokenView>, Error> {
    let Some(secret) = stored(db, marketplace)? else {
        return Ok(None);
    };
    let row = SecretStore::new(db, env).stored_one(secret.scope, &secret.name)?;
    Ok(Some(TokenView {
        stored: row.is_some(),
        hint: row.and_then(|r| r.hint),
        scope: secret.scope,
        name: secret.name,
    }))
}

/// A token's value, bound to the marketplace and the source it was set for. Its `Debug` prints no value, so no `{:?}`
/// of a struct holding one leaks it.
pub struct Token {
    value: String,
    marketplace: String,
    source: String,
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Token(****)")
    }
}

impl Token {
    #[cfg(test)]
    pub fn for_test(value: &str, source: &str) -> Token {
        Token {
            value: value.to_owned(),
            marketplace: "test".to_owned(),
            source: source.to_owned(),
        }
    }

    /// Whether this token may be sent to `source`: the one it was set for, in any spelling of the same repository.
    pub fn bound_to(&self, source: &str) -> bool {
        super::manage::same_source(&self.source, source)
    }
}

/// `secret`'s value for `marketplace` from `source`, its read stamped. Unset, or sealed to another key, is refused,
/// naming the secret.
pub fn open(
    db: &Db,
    env: &Env,
    marketplace: &str,
    secret: &TokenSecret,
    source: &str,
    now: f64,
) -> Result<Token, ManageError> {
    let store = SecretStore::new(db, env);
    let place = format!("{}/{}", secret.scope, secret.name);
    let row = store
        .stored_one(secret.scope, &secret.name)
        .map_err(|e| ManageError::Refused(e.message().to_owned()))?
        .ok_or_else(|| {
            ManageError::Refused(format!(
                "marketplace `{marketplace}` takes its token from the secret {place}, which is not set: set it in \
                 Settings → Security, or clear the marketplace's token"
            ))
        })?;
    let value = store.open(&row).map_err(|e| {
        ManageError::Refused(format!(
            "marketplace `{marketplace}`'s token, the secret {place}, cannot be opened: {e}"
        ))
    })?;
    store.mark_read(secret.scope, &secret.name, now);
    Ok(Token {
        value,
        marketplace: marketplace.to_owned(),
        source: source.to_owned(),
    })
}

/// `marketplace`'s token, when it names a secret ([`open`]), bound to the source it was set for.
pub fn resolve(
    db: &Db,
    env: &Env,
    marketplace: &str,
    now: f64,
) -> Result<Option<Token>, ManageError> {
    match bound(db, marketplace).map_err(|e| ManageError::Refused(e.message().to_owned()))? {
        Some((secret, source)) => open(db, env, marketplace, &secret, &source, now).map(Some),
        None => Ok(None),
    }
}

/// The source omp has `marketplace` from, refused unless git sends a token to it (an https URL, a GitHub owner/repo).
pub fn check_takes_token(
    env: &Env,
    exec: &dyn overlord_core::exec::Exec,
    marketplace: &str,
) -> Result<String, ManageError> {
    let known = super::manage::marketplaces(env, exec)?;
    let found = known
        .into_iter()
        .find(|m| m.name == marketplace)
        .ok_or_else(|| ManageError::Refused(format!("omp knows no marketplace `{marketplace}`")))?;
    if !takes_token(&found.source) {
        return Err(ManageError::Refused(format!(
            "marketplace `{marketplace}` comes from `{}`, which takes no token: a token is sent to an https URL or a \
             GitHub owner/repo only; an ssh source uses the host's ssh keys",
            found.source
        )));
    }
    Ok(found.source)
}

/// Whether git can send a token to `source`: an https URL or a GitHub owner/repo.
pub fn takes_token(source: &str) -> bool {
    token_urls(source).is_some()
}

/// The URLs git fetches `source` from, as omp clones it (`fetcher.ts`, `fetchMarketplace`): an https URL as given, and
/// GitHub's `owner/repo` as `https://github.com/owner/repo.git`, also without `.git` so the key holds whichever form
/// omp asks for. Anything else (ssh, a local path, plain http) takes no token.
fn token_urls(source: &str) -> Option<Vec<String>> {
    let source = source.trim();
    if let Some(rest) = source.strip_prefix("https://") {
        if rest.is_empty() || rest.contains(char::is_whitespace) {
            return None;
        }
        return Some(vec![source.trim_end_matches('/').to_owned()]);
    }
    let (owner, repo) = source.split_once('/')?;
    let segment = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'))
    };
    let shorthand = segment(owner) && segment(repo) && !owner.starts_with('.') && owner != "~";
    shorthand.then(|| {
        let base = format!(
            "https://github.com/{owner}/{}",
            repo.trim_end_matches(".git")
        );
        vec![format!("{base}.git"), base]
    })
}

/// The git configuration that makes git send a token to one marketplace's URLs, and the strings to mask in anything omp
/// says back. Its `Debug` prints no value.
pub struct GitAuth {
    env: Vec<(String, String)>,
    secrets: [String; 2],
}

impl std::fmt::Debug for GitAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("GitAuth(****)")
    }
}

impl GitAuth {
    /// git's configuration for `token` on `source`'s URLs. A source other than the one the token was set for is refused
    /// (the marketplace's name now stands for another repository), as is one git would not send it to over https.
    pub fn new(source: &str, token: &Token) -> Result<GitAuth, ManageError> {
        if !token.bound_to(source) {
            return Err(ManageError::Refused(format!(
                "the token of marketplace `{}` was set for `{}`, and omp now has `{}` from `{source}`: the token is not \
                 sent there. Pick the marketplace's token again if this source should get it",
                token.marketplace, token.source, token.marketplace
            )));
        }
        let urls = token_urls(source).ok_or_else(|| {
            ManageError::Refused(format!(
                "`{source}` takes no token: a token is sent to an https URL or a GitHub owner/repo only; an ssh source \
                 uses the host's ssh keys"
            ))
        })?;
        let encoded = base64::engine::general_purpose::STANDARD
            .encode(format!("{BASIC_USER}:{}", token.value));
        let header = format!("Authorization: Basic {encoded}");
        let mut env = vec![("GIT_CONFIG_COUNT".to_owned(), urls.len().to_string())];
        for (n, url) in urls.iter().enumerate() {
            env.push((
                format!("GIT_CONFIG_KEY_{n}"),
                format!("http.{url}.extraHeader"),
            ));
            env.push((format!("GIT_CONFIG_VALUE_{n}"), header.clone()));
        }
        Ok(GitAuth {
            env,
            secrets: [token.value.clone(), encoded],
        })
    }

    /// The variables omp's process gets, which its git inherits.
    pub fn env(&self) -> &[(String, String)] {
        &self.env
    }

    /// `text` with the token, and the header value built from it, replaced by [`MASK`].
    pub fn mask(&self, text: &str) -> String {
        self.secrets
            .iter()
            .filter(|s| !s.is_empty())
            .fold(text.to_owned(), |acc, secret| {
                acc.replace(secret.as_str(), MASK)
            })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn auth(source: &str) -> Result<GitAuth, ManageError> {
        GitAuth::new(source, &Token::for_test("ghp_secretvalue1234", source))
    }

    #[test]
    fn a_token_goes_only_to_the_source_it_was_set_for_in_any_spelling_of_that_repository() {
        let token = Token::for_test("ghp_secretvalue1234", "Les-Sherpas/agent-skills");
        assert!(GitAuth::new("https://github.com/les-sherpas/agent-skills.git", &token).is_ok());
        for other in [
            "https://git.example.com/skills.git",
            "https://les-sherpas/agent-skills",
            "https://gitlab.com/Les-Sherpas/agent-skills",
            "Les-Sherpas/agent-skills-fork",
            "evil/agent-skills",
        ] {
            let e = GitAuth::new(other, &token).unwrap_err().to_string();
            assert!(
                e.contains("was set for `Les-Sherpas/agent-skills`"),
                "{other}: {e}"
            );
            assert!(!e.contains("ghp_secretvalue1234"), "{e}");
        }
    }

    #[test]
    fn a_github_shorthand_scopes_the_header_to_its_https_urls_with_and_without_dot_git() {
        let auth = auth("Les-Sherpas/overlord-plugins").unwrap();
        let header = format!(
            "Authorization: Basic {}",
            base64::engine::general_purpose::STANDARD.encode("x-access-token:ghp_secretvalue1234")
        );
        assert_eq!(
            auth.env(),
            [
                ("GIT_CONFIG_COUNT".to_owned(), "2".to_owned()),
                (
                    "GIT_CONFIG_KEY_0".to_owned(),
                    "http.https://github.com/Les-Sherpas/overlord-plugins.git.extraHeader"
                        .to_owned()
                ),
                ("GIT_CONFIG_VALUE_0".to_owned(), header.clone()),
                (
                    "GIT_CONFIG_KEY_1".to_owned(),
                    "http.https://github.com/Les-Sherpas/overlord-plugins.extraHeader".to_owned()
                ),
                ("GIT_CONFIG_VALUE_1".to_owned(), header),
            ]
        );
    }

    #[test]
    fn an_https_source_is_scoped_to_itself() {
        let auth = auth("https://git.example.com/team/skills.git/").unwrap();
        assert_eq!(auth.env()[0].1, "1");
        assert_eq!(
            auth.env()[1].1,
            "http.https://git.example.com/team/skills.git.extraHeader"
        );
    }

    #[test]
    fn ssh_local_and_plain_http_sources_take_no_token() {
        for source in [
            "git@github.com:Les-Sherpas/agent-skills.git",
            "ssh://git@github.com/Les-Sherpas/agent-skills",
            "/srv/marketplace",
            "./marketplace",
            "~/marketplace",
            "http://git.example.com/skills.git",
        ] {
            let e = auth(source).unwrap_err().to_string();
            assert!(e.contains("takes no token"), "{source}: {e}");
            assert!(!e.contains("ghp_secretvalue1234"), "{e}");
        }
    }

    #[test]
    fn mask_hides_the_token_and_its_basic_header_and_debug_prints_neither() {
        let auth = auth("Les-Sherpas/agent-skills").unwrap();
        let encoded =
            base64::engine::general_purpose::STANDARD.encode("x-access-token:ghp_secretvalue1234");
        let said = format!("fatal: token ghp_secretvalue1234 header {encoded} refused");
        assert_eq!(auth.mask(&said), "fatal: token **** header **** refused");
        assert_eq!(format!("{auth:?}"), "GitAuth(****)");
        assert_eq!(format!("{:?}", Token::for_test("x", "a/b")), "Token(****)");
    }
}
