//! A plugin's own GitHub token (Settings → Plugins → GitHub token): the user gives a plugin that reads GitHub
//! (`github.read`) a token of its own, which its `github.graphql` calls and its setting suggestions send instead of
//! overlordd's GitHub App's or the `gh` accounts'.
//!
//! The token is one of Overlord's secrets (`secrets`, Settings → Security), sealed like any other, in the `perso`
//! scope under the name [`secret_name`] derives from the plugin's id (unique per id): no second store, and Settings → Security lists,
//! rotates and deletes it like the rest. Its value never leaves overlordd: the API shows whether it is set, the login
//! it reads as and the scopes GitHub lists for it, read back from GitHub at each look.

use overlord_core::{Env, Error};
use overlord_db::Db;
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;

use crate::secrets::store::{PutKind, valid_name};
use crate::secrets::{Scope, SecretStore};

/// The scope every plugin token is sealed in.
pub const SCOPE: Scope = Scope::Perso;

/// The scope a board read needs beyond `repo`: a project's items and its columns.
pub const PROJECT_SCOPE: &str = "read:project";

/// The secret's name for `plugin_id`: `PLUGIN_`, the id upper-cased with each other character `_` (cut to 27, for the
/// reader), `_`, the first 16 hex digits of the id's SHA-256, then `_GITHUB_TOKEN`. The digest makes the name
/// injective in practice: `a.b@m` and `a_b@m` read alike once normalised and must never share a token.
pub fn secret_name(plugin_id: &str) -> String {
    let readable: String = plugin_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .take(27)
        .collect();
    let digest = crate::digest::sha256_hex(plugin_id.as_bytes());
    let digest = digest.get(..16).unwrap_or(&digest).to_ascii_uppercase();
    format!("PLUGIN_{readable}_{digest}_GITHUB_TOKEN")
}

/// `plugin_id`'s token, its read stamped; none when the user gave it none. A token sealed to another key is refused,
/// naming the secret, never read past: the user replaces it or removes it.
pub fn open(db: &Db, env: &Env, plugin_id: &str, now: f64) -> Result<Option<String>, Error> {
    let name = secret_name(plugin_id);
    let store = SecretStore::new(db, env);
    let Some(row) = store.stored_one(SCOPE, &name)? else {
        return Ok(None);
    };
    let value = store.open(&row).map_err(|e| {
        Error::refused(format!(
            "plugin `{plugin_id}`'s GitHub token, the secret {SCOPE}/{name}, cannot be opened: {e}; replace it in \
             Settings → Plugins"
        ))
    })?;
    store.mark_read(SCOPE, &name, now);
    Ok(Some(value))
}

/// Seals `token` as `plugin_id`'s token, replacing any; a token with spaces or line breaks is refused.
pub fn set(db: &Db, env: &Env, plugin_id: &str, token: &str, now: f64) -> Result<(), Error> {
    let token = token.trim();
    if token.is_empty() || token.chars().any(char::is_whitespace) {
        return Err(Error::refused(
            "a GitHub token is one word without spaces, as GitHub shows it once created",
        ));
    }
    let name = secret_name(plugin_id);
    valid_name(&name)?;
    SecretStore::new(db, env).put(SCOPE, &name, token, now, PutKind::Set, true)?;
    Ok(())
}

/// Removes `plugin_id`'s token: its calls go back to the server's accounts. True when it had one.
pub fn clear(db: &Db, env: &Env, plugin_id: &str, now: f64) -> Result<bool, Error> {
    SecretStore::new(db, env).remove(SCOPE, &secret_name(plugin_id), now)
}

/// A plugin's own GitHub token as Settings shows it: never its value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct PluginGithubTokenView {
    /// Whether the plugin has a token of its own; false: its calls run as the server's accounts.
    pub set: bool,
    /// The Overlord secret it is sealed in (Settings → Security), as `perso/NAME`.
    pub secret: String,
    /// The value's last 4 characters, as Settings → Security shows them; none for a short or unset value.
    #[schema(required = true)]
    pub hint: Option<String>,
    /// The GitHub login the token reads as; none when unset or GitHub could not be asked.
    #[schema(required = true)]
    pub login: Option<String>,
    /// The scopes GitHub lists for the token (`X-OAuth-Scopes`); empty for a fine-grained token, which lists none.
    #[schema(required = true)]
    pub scopes: Vec<String>,
    /// Whether GitHub lists scopes for it at all: false for a fine-grained token, whose rights only GitHub's page shows.
    pub classic: bool,
    /// The scopes a board read needs that the token lacks; empty when it has them or lists none.
    #[schema(required = true)]
    pub missing: Vec<String>,
    /// Why GitHub could not tell who the token is, in words; none when it could or the token is unset.
    #[schema(required = true)]
    pub problem: Option<String>,
}

/// The scopes `granted` lacks of the ones a board read needs: `read:project`, unless `project` (which holds it) is there.
pub fn missing_scopes(granted: &[String]) -> Vec<String> {
    let has = |scope: &str| granted.iter().any(|g| g == scope);
    if has(PROJECT_SCOPE) || has("project") {
        Vec::new()
    } else {
        vec![PROJECT_SCOPE.to_owned()]
    }
}

/// The view of a set token from GitHub's answer to `{ viewer { login } }`: the login it read, the scopes it listed.
pub fn view_of(
    secret: String,
    hint: Option<String>,
    login: Result<(Value, Vec<String>), String>,
) -> PluginGithubTokenView {
    match login {
        Ok((data, scopes)) => {
            let classic = !scopes.is_empty();
            PluginGithubTokenView {
                set: true,
                secret,
                hint,
                login: data
                    .pointer("/viewer/login")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                missing: if classic {
                    missing_scopes(&scopes)
                } else {
                    Vec::new()
                },
                classic,
                scopes,
                problem: None,
            }
        }
        Err(problem) => PluginGithubTokenView {
            set: true,
            secret,
            hint,
            login: None,
            scopes: Vec::new(),
            classic: false,
            missing: Vec::new(),
            problem: Some(problem),
        },
    }
}

/// The view of a plugin with no token of its own.
pub fn unset(plugin_id: &str) -> PluginGithubTokenView {
    PluginGithubTokenView {
        set: false,
        secret: format!("{SCOPE}/{}", secret_name(plugin_id)),
        hint: None,
        login: None,
        scopes: Vec::new(),
        classic: false,
        missing: Vec::new(),
        problem: None,
    }
}

/// The hint Settings → Security shows for `plugin_id`'s token, when it is set.
pub fn hint(db: &Db, env: &Env, plugin_id: &str) -> Result<Option<String>, Error> {
    Ok(SecretStore::new(db, env)
        .stored_one(SCOPE, &secret_name(plugin_id))?
        .and_then(|row| row.hint))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use serde_json::json;

    use super::*;

    #[test]
    fn the_secret_name_reads_as_the_plugin_id_and_never_collides_for_two_ids() {
        assert!(
            secret_name("chantiers@overlord").starts_with("PLUGIN_CHANTIERS_OVERLORD_"),
            "{}",
            secret_name("chantiers@overlord")
        );
        let long = secret_name(&"a-very-long-plugin-name".repeat(5));
        assert!(long.len() <= 64, "{long}");
        assert!(valid_name(&long).is_ok(), "{long}");
        assert!(valid_name(&secret_name("x@dev")).is_ok());
        let same_when_normalised = [
            ("a.b@m", "a_b@m"),
            ("chantiers@overlord", "chantiers_overlord"),
            (&"p".repeat(50)[..], &format!("{}q", "p".repeat(50))[..]),
        ];
        for (one, other) in same_when_normalised {
            assert_ne!(secret_name(one), secret_name(other), "{one} and {other}");
        }
    }

    #[test]
    fn a_classic_token_without_read_project_is_missing_it_and_project_covers_it() {
        let scopes = |s: &[&str]| s.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            missing_scopes(&scopes(&["repo", "read:org"])),
            ["read:project"]
        );
        assert_eq!(
            missing_scopes(&scopes(&["repo", "read:project"])),
            Vec::<String>::new()
        );
        assert_eq!(missing_scopes(&scopes(&["project"])), Vec::<String>::new());
        let view = view_of(
            "perso/X".to_owned(),
            Some("abcd".to_owned()),
            Ok((
                json!({ "viewer": { "login": "octocat" } }),
                scopes(&["repo"]),
            )),
        );
        assert_eq!(view.login.as_deref(), Some("octocat"));
        assert!(view.classic);
        assert_eq!(view.missing, ["read:project"]);
        let fine = view_of(
            "perso/X".to_owned(),
            None,
            Ok((json!({ "viewer": { "login": "octocat" } }), Vec::new())),
        );
        assert!(!fine.classic, "a fine-grained token lists no scopes");
        assert!(fine.missing.is_empty(), "so nothing is said to be missing");
    }
}
