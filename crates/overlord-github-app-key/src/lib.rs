//! A GitHub App's private key and the 10-minute JWT GitHub's App authentication asks for (RS256). One crate, so overlord
//! (`github_app`) and every other GitHub App overlord uses sign their JWTs the same way.

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::rsa::KeyPair;
use aws_lc_rs::signature::RSA_PKCS1_SHA256;
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use overlord_core::Error;
use serde_json::json;

/// What a JWT's `iat` is backdated by, for clock drift between this host and GitHub.
const BACKDATE_SECONDS: i64 = 60;
/// How far past `now` a JWT's `exp` is; GitHub refuses more than 10 minutes in all.
const EXPIRES_AFTER_SECONDS: i64 = 540;

/// The App's RSA key, parsed once from the PEM GitHub gives at registration.
pub struct AppKey(KeyPair);

impl std::fmt::Debug for AppKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AppKey(..)")
    }
}

impl AppKey {
    /// `pem`: a PEM block labelled `RSA PRIVATE KEY` (PKCS#1, what GitHub gives) or `PRIVATE KEY` (PKCS#8).
    pub fn from_pem(pem: &str) -> Result<AppKey, Error> {
        let (label, der) = pem_block(pem)?;
        let pair = match label {
            "RSA PRIVATE KEY" => KeyPair::from_der(&der),
            "PRIVATE KEY" => KeyPair::from_pkcs8(&der),
            other => {
                return Err(Error::refused(format!(
                    "the GitHub App key is a `{other}` PEM block; expected `RSA PRIVATE KEY` or `PRIVATE KEY`"
                )));
            }
        };
        pair.map(AppKey)
            .map_err(|e| Error::refused(format!("the GitHub App key is not a usable RSA key: {e}")))
    }

    /// The App's JWT, `iss` = `app_id`, valid from a minute before `now_seconds` for nine.
    pub fn jwt(&self, app_id: &str, now_seconds: i64) -> Result<String, Error> {
        let part = |value: serde_json::Value| URL_SAFE_NO_PAD.encode(value.to_string());
        let unsigned = format!(
            "{}.{}",
            part(json!({"alg": "RS256", "typ": "JWT"})),
            part(json!({
                "iat": now_seconds - BACKDATE_SECONDS,
                "exp": now_seconds + EXPIRES_AFTER_SECONDS,
                "iss": app_id,
            })),
        );
        let mut signature = vec![0u8; self.0.public_modulus_len()];
        self.0
            .sign(
                &RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                unsigned.as_bytes(),
                &mut signature,
            )
            .map_err(|_| Error::internal("signing the GitHub App JWT failed"))?;
        Ok(format!("{unsigned}.{}", URL_SAFE_NO_PAD.encode(signature)))
    }
}

/// The label and DER bytes of the one PEM block in `pem`.
fn pem_block(pem: &str) -> Result<(&str, Vec<u8>), Error> {
    let bad = || {
        Error::refused("the GitHub App key file holds no PEM block (-----BEGIN … PRIVATE KEY-----)")
    };
    let begin = pem.find("-----BEGIN ").ok_or_else(bad)?;
    let after = pem.get(begin + "-----BEGIN ".len()..).ok_or_else(bad)?;
    let label_end = after.find("-----").ok_or_else(bad)?;
    let label = after.get(..label_end).ok_or_else(bad)?;
    let body_start = after.get(label_end + "-----".len()..).ok_or_else(bad)?;
    let end = body_start.find("-----END ").ok_or_else(bad)?;
    let body: String = body_start
        .get(..end)
        .ok_or_else(bad)?
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let der = STANDARD
        .decode(body)
        .map_err(|e| Error::refused(format!("the GitHub App key's PEM body is not base64: {e}")))?;
    Ok((label, der))
}
