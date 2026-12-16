//! Google's side of the web app's sign-in: this install's OAuth client, the authorization URL with its PKCE
//! challenge (S256), the code exchanged at the token endpoint, and the profile read from `userinfo`. The profile is
//! trusted because it comes from Google's own endpoints over TLS, answering a code only this server's verifier
//! redeems: no ID token is verified, so no key set is fetched.
//!
//! Overlord ships no client: each install registers its own in Google Cloud Console, of type "Desktop app" (a public
//! client: Google accepts its `http://localhost` and `http://127.0.0.1` redirect URIs on any port without registering
//! them, and PKCE binds a code to the server that asked for it) or, with [`CLIENT_TYPE_SETTING`] `web`, "Web
//! application", whose registered redirect URIs are `<each web origin>/api/auth/google/callback`, so a browser off this
//! machine returns straight to the app and never pastes. Its id is the host-wide setting
//! [`CLIENT_ID_ROW`] (`overlordd.json`'s [`CLIENT_ID_SETTING`], else that environment variable); its secret is the perso
//! secret [`OVERLORD_SECRETS`]`.google_client_secret`, else `overlordd.json`'s [`CLIENT_SECRET_SETTING`], else that
//! environment variable. The file is the first sign-in's way in: before one, no panel can approve a `secret set`.
//! Either unset: Google sign-in is off, and only it. `OVERLORD_GOOGLE_AUTH_URL`, `OVERLORD_GOOGLE_TOKEN_URL` and `OVERLORD_GOOGLE_USERINFO_URL` replace
//! Google's endpoints (a test's fake Google).

use overlord_core::http::{HttpClient, urlencode};
use overlord_core::{Env, Error};
use overlord_db::Db;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::daemon_setting;
use crate::digest::{base64url, random_bytes, sha256};
use crate::secrets::{OVERLORD_SECRETS, SecretStore};

/// The settings row of this install's client id.
pub const CLIENT_ID_ROW: &str = "auth.google-client-id";
/// [`CLIENT_ID_ROW`]'s key in `overlordd.json`, and the environment variable it falls back to.
pub const CLIENT_ID_SETTING: &str = "OVERLORD_GOOGLE_CLIENT_ID";
/// The `overlordd.json` key, and the environment variable, the client secret falls back to when the secrets store
/// holds none.
pub const CLIENT_SECRET_SETTING: &str = "OVERLORD_GOOGLE_CLIENT_SECRET";
/// The `overlordd.json` key, and the environment variable, naming the client's type in Google Cloud Console:
/// `desktop` (unset) or `web`.
pub const CLIENT_TYPE_SETTING: &str = "OVERLORD_GOOGLE_CLIENT_TYPE";

/// The type of this install's client, which decides the redirect URI a sign-in names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientType {
    /// Google returns to a loopback address only: this listener's, or the paste from another machine.
    Desktop,
    /// Google returns to a web origin's callback, registered in the console.
    Web,
}

/// [`CLIENT_TYPE_SETTING`]: unset or empty is `desktop`; anything but `desktop` or `web` is refused, never guessed.
pub fn client_type(env: &Env) -> Result<ClientType, Error> {
    match daemon_setting(env, CLIENT_TYPE_SETTING)?
        .as_deref()
        .map(str::trim)
    {
        None | Some("" | "desktop") => Ok(ClientType::Desktop),
        Some("web") => Ok(ClientType::Web),
        Some(other) => Err(Error::refused(format!(
            "{CLIENT_TYPE_SETTING} is `desktop` or `web`, not `{other}`"
        ))),
    }
}

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const USERINFO_URL: &str = "https://openidconnect.googleapis.com/v1/userinfo";

/// The client and the endpoints one sign-in uses, read at each sign-in.
#[derive(Clone)]
pub struct Google {
    client_id: String,
    client_secret: String,
    auth_url: String,
    token_url: String,
    userinfo_url: String,
}

/// Never the secret: a `{:?}` of the client must not put it in a log.
impl std::fmt::Debug for Google {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Google")
            .field("client_id", &self.client_id)
            .field("client_secret", &"[secret]")
            .field("auth_url", &self.auth_url)
            .field("token_url", &self.token_url)
            .field("userinfo_url", &self.userinfo_url)
            .finish()
    }
}

/// This install's client id, none while unset.
pub fn client_id(env: &Env) -> Result<Option<String>, Error> {
    Ok(daemon_setting(env, CLIENT_ID_SETTING)?.filter(|id| !id.trim().is_empty()))
}

/// What [`CLIENT_ID_ROW`] refuses: anything but a Google OAuth client id, and above all its secret pasted there,
/// which the settings file would keep in clear.
pub fn check_client_id(value: &str) -> Result<(), Error> {
    if value.starts_with("GOCSPX-") {
        return Err(Error::refused(format!(
            "{CLIENT_ID_ROW} takes the client id; that is the client secret: set it as the perso secret {} instead",
            OVERLORD_SECRETS.google_client_secret.name
        )));
    }
    if value.chars().any(char::is_whitespace) || !value.ends_with(".apps.googleusercontent.com") {
        return Err(Error::refused(format!(
            "{CLIENT_ID_ROW} takes a Google OAuth client id, ending in .apps.googleusercontent.com"
        )));
    }
    Ok(())
}

/// Whether a client secret is set, without opening it: the settings page asks at every read.
fn client_secret_set(env: &Env, db: &Db) -> Result<bool, Error> {
    let secret = &OVERLORD_SECRETS.google_client_secret;
    Ok(SecretStore::new(db, env)
        .stored_one(secret.scope, secret.name)?
        .is_some()
        || daemon_setting(env, CLIENT_SECRET_SETTING)?.is_some())
}

/// What is missing for Google sign-in to be on, in words; none once the client id and the secret are both set.
pub fn sign_in_off(env: &Env, db: &Db) -> Result<Option<&'static str>, Error> {
    let id = client_id(env)?.is_some();
    let secret = client_secret_set(env, db)?;
    Ok(match (id, secret) {
        (true, true) => None,
        (false, true) => {
            Some("Google sign-in is off: this install's Google OAuth client id is not set.")
        }
        (true, false) => Some("Google sign-in is off: the GOOGLE_CLIENT_SECRET secret is not set."),
        (false, false) => Some(
            "Google sign-in is off: set this install's Google OAuth client id here and its secret as the \
             GOOGLE_CLIENT_SECRET secret.",
        ),
    })
}

impl Google {
    /// This install's client, the secret read from the store (stamped read) or else the environment; none while the
    /// id or the secret is unset. A stored secret that cannot be opened is refused, naming it, never taken as unset.
    pub fn of(env: &Env, db: &Db, now: f64) -> Result<Option<Google>, Error> {
        let Some(client_id) = client_id(env)? else {
            return Ok(None);
        };
        let secret = &OVERLORD_SECRETS.google_client_secret;
        let store = SecretStore::new(db, env);
        let client_secret = match store.stored_one(secret.scope, secret.name)? {
            Some(row) => {
                let value = store.open(&row).map_err(|e| {
                    Error::refused(format!(
                        "{}/{} cannot be opened: {}",
                        secret.scope, secret.name, e.0
                    ))
                })?;
                store.mark_read(secret.scope, secret.name, now);
                value
            }
            None => daemon_setting(env, CLIENT_SECRET_SETTING)?.unwrap_or_default(),
        };
        if client_secret.trim().is_empty() {
            return Ok(None);
        }
        let or = |name: &str, google: &str| env.get(name).unwrap_or(google).to_owned();
        Ok(Some(Google {
            client_id: client_id.trim().to_owned(),
            client_secret: client_secret.trim().to_owned(),
            auth_url: or("OVERLORD_GOOGLE_AUTH_URL", AUTH_URL),
            token_url: or("OVERLORD_GOOGLE_TOKEN_URL", TOKEN_URL),
            userinfo_url: or("OVERLORD_GOOGLE_USERINFO_URL", USERINFO_URL),
        }))
    }

    /// Where the browser goes to sign in: `state` comes back with the code, `challenge` is the verifier's S256.
    pub fn authorization_url(&self, redirect_uri: &str, state: &str, challenge: &str) -> String {
        let query = urlencode(&[
            ("client_id", &self.client_id),
            ("redirect_uri", redirect_uri),
            ("response_type", "code"),
            ("scope", "openid email"),
            ("state", state),
            ("code_challenge", challenge),
            ("code_challenge_method", "S256"),
        ]);
        format!("{}?{query}", self.auth_url)
    }

    /// The profile of the account that granted `code`: the code exchanged with `verifier` and the `redirect_uri` the
    /// authorization used (Google refuses any other), then `userinfo` read with the access token. The error is why,
    /// for the audit row.
    pub async fn profile(
        &self,
        env: &Env,
        code: &str,
        verifier: &str,
        redirect_uri: &str,
    ) -> Result<Profile, String> {
        let http = HttpClient::new(env).map_err(|e| e.message().to_owned())?;
        let form = urlencode(&[
            ("code", code),
            ("client_id", &self.client_id),
            ("client_secret", &self.client_secret),
            ("redirect_uri", redirect_uri),
            ("grant_type", "authorization_code"),
            ("code_verifier", verifier),
        ]);
        let tokens = http
            .request(
                "POST",
                &self.token_url,
                &[("content-type", "application/x-www-form-urlencoded")],
                Some(form),
            )
            .await
            .map_err(|e| format!("the token endpoint refused the code: {e}"))?;
        let Some(Value::String(access)) = tokens.get("access_token") else {
            return Err("the token endpoint answered no access token".to_owned());
        };
        let bearer = format!("Bearer {access}");
        let info = http
            .json(&self.userinfo_url, &[("authorization", &bearer)], None)
            .await
            .map_err(|e| format!("userinfo refused the access token: {e}"))?;
        serde_json::from_value(info).map_err(|e| format!("userinfo answered no profile: {e}"))
    }
}

/// The part of `userinfo` a sign-in reads. An address Google has not verified never signs in.
#[derive(Debug, Clone, Deserialize)]
pub struct Profile {
    pub email: String,
    #[serde(default)]
    pub email_verified: bool,
}

/// A sign-in's PKCE pair: the verifier stays here, the challenge goes to Google.
#[derive(Debug, Clone)]
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

impl Pkce {
    /// A verifier of 64 random bytes as base64url (86 characters, within RFC 7636's 43 to 128), and its S256.
    pub fn new() -> Result<Pkce, Error> {
        let verifier = base64url(&random_bytes(64)?);
        let challenge = base64url(&sha256(verifier.as_bytes()));
        Ok(Pkce {
            verifier,
            challenge,
        })
    }
}

/// What a `google` challenge row holds under its `state` until the callback: the verifier, where the browser goes
/// once signed in, and the redirect URI the authorization named, which the exchange must repeat.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pending {
    pub verifier: String,
    pub redirect: String,
    pub redirect_uri: String,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::Pkce;
    use crate::digest::{base64url, sha256};

    #[test]
    fn the_challenge_is_the_verifier_s_s256_and_the_verifier_fits_rfc_7636() {
        let pkce = Pkce::new().unwrap();
        assert_eq!(pkce.verifier.len(), 86);
        assert!(
            pkce.verifier
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        );
        assert_eq!(pkce.challenge, base64url(&sha256(pkce.verifier.as_bytes())));
        assert_ne!(Pkce::new().unwrap().verifier, pkce.verifier);
    }
}
