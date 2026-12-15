//! Google's side of the web app's sign-in: the OAuth client Overlord ships, the authorization URL with its PKCE
//! challenge (S256), the code exchanged at the token endpoint, and the profile read from `userinfo`. The profile is
//! trusted because it comes from Google's own endpoints over TLS, answering a code only this server's verifier
//! redeems: no ID token is verified, so no key set is fetched.
//!
//! The client is a loopback one: Google accepts `http://localhost` and `http://127.0.0.1` redirect URIs on any port,
//! so one shipped client serves every install. `OVERLORD_GOOGLE_CLIENT_ID` and `OVERLORD_GOOGLE_CLIENT_SECRET` replace
//! it (a fork, a test); `OVERLORD_GOOGLE_AUTH_URL`, `OVERLORD_GOOGLE_TOKEN_URL` and `OVERLORD_GOOGLE_USERINFO_URL`
//! replace Google's endpoints (a test's fake Google).

use overlord_core::http::{HttpClient, urlencode};
use overlord_core::{Env, Error};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::digest::{base64url, random_bytes, sha256};

/// The shipped client's id: the `app-overlord` loopback client of the `Les-Sherpas` project, registered for the
/// redirect URIs `http://localhost` and `http://127.0.0.1` whose port Google ignores. `OVERLORD_GOOGLE_CLIENT_ID`
/// overrides it.
const CLIENT_ID: &str = "707520511435-21e7hr93ck4mfco4a0ml65gpa65mdc16.apps.googleusercontent.com";
/// The shipped client's secret as [`CLIENT_ID`]. A loopback client's secret is no secret: it ships in every binary,
/// and the PKCE verifier is what binds a code to the server that asked for it.
const CLIENT_SECRET: &str = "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";

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const USERINFO_URL: &str = "https://openidconnect.googleapis.com/v1/userinfo";

/// The client and the endpoints one sign-in uses, read from the environment at each sign-in.
#[derive(Debug, Clone)]
pub struct Google {
    client_id: String,
    client_secret: String,
    auth_url: String,
    token_url: String,
    userinfo_url: String,
}

impl Google {
    pub fn of(env: &Env) -> Google {
        let or = |name: &str, shipped: &str| env.get(name).unwrap_or(shipped).to_owned();
        Google {
            client_id: or("OVERLORD_GOOGLE_CLIENT_ID", CLIENT_ID),
            client_secret: or("OVERLORD_GOOGLE_CLIENT_SECRET", CLIENT_SECRET),
            auth_url: or("OVERLORD_GOOGLE_AUTH_URL", AUTH_URL),
            token_url: or("OVERLORD_GOOGLE_TOKEN_URL", TOKEN_URL),
            userinfo_url: or("OVERLORD_GOOGLE_USERINFO_URL", USERINFO_URL),
        }
    }

    /// Whether this is the real client and not a shipped placeholder (or an empty override): a trip to Google with
    /// a placeholder ends on its opaque `invalid_client` page, so `start` refuses in words instead.
    pub fn configured(&self) -> bool {
        self.client_id != CLIENT_ID
            && !self.client_id.is_empty()
            && self.client_secret != CLIENT_SECRET
            && !self.client_secret.is_empty()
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
