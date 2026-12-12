//! The web app's auth without a browser: two software authenticators and the ceremonies a browser runs against
//! `/api/auth/*`, so a test can hold a real session. `SoftPasskey` (webauthn-authenticator-rs, built with
//! `falsify_uv`: it has no user to verify, so it sets the UV flag as a platform passkey does) answers as a browser's
//! passkey would; `Authenticator`, a P-256 key and the CBOR it speaks, makes the answers no honest authenticator
//! sends (no user verification, a counter that does not advance, an id already taken). Both post the
//! `PublicKeyCredential#toJSON` shape. The API runs over `api_support`'s world, with a clock the test moves.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use crate::api::ApiDeps;
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair as _};
use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request};
use overlord_core::FakeClock;
use overlord_db::Db;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tower::ServiceExt as _;
use webauthn_authenticator_rs::AuthenticatorBackend;
use webauthn_authenticator_rs::prelude::Url;
use webauthn_authenticator_rs::softpasskey::SoftPasskey;
use webauthn_rs::prelude::{CreationChallengeResponse, RequestChallengeResponse};

use crate::tests::api_support::{Answer, ENROLL, Fixture, ORIGIN, RP, T0, app};

/// A CBOR encoder for the test's own bytes: ints, byte strings, text and maps only.
pub mod cbor {
    fn head(major: u8, n: usize) -> Vec<u8> {
        if n < 24 {
            vec![(major << 5) | u8::try_from(n).unwrap()]
        } else if n < 256 {
            vec![(major << 5) | 0x18, u8::try_from(n).unwrap()]
        } else {
            vec![
                (major << 5) | 0x19,
                u8::try_from(n >> 8).unwrap(),
                u8::try_from(n & 0xff).unwrap(),
            ]
        }
    }

    pub fn bytes(b: &[u8]) -> Vec<u8> {
        [head(2, b.len()), b.to_vec()].concat()
    }

    pub fn int(n: i64) -> Vec<u8> {
        if n < 0 {
            head(1, usize::try_from(-1 - n).unwrap())
        } else {
            head(0, usize::try_from(n).unwrap())
        }
    }

    pub fn text(t: &str) -> Vec<u8> {
        [head(3, t.len()), t.as_bytes().to_vec()].concat()
    }

    pub fn map(entries: &[(Vec<u8>, Vec<u8>)]) -> Vec<u8> {
        let mut out = head(5, entries.len());
        for (k, v) in entries {
            out.extend_from_slice(k);
            out.extend_from_slice(v);
        }
        out
    }
}

pub fn b64url(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn sha256(bytes: &[u8]) -> Vec<u8> {
    Sha256::digest(bytes).to_vec()
}

/// A hand-made ES256 credential whose every byte the test decides.
pub struct Authenticator {
    pub credential_id: Vec<u8>,
    pub key: EcdsaKeyPair,
    pub cose: Vec<u8>,
    pub sign_count: u32,
}

/// An ES256 (P-256) authenticator.
pub fn authenticator() -> Authenticator {
    let key = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).unwrap();
    let point = key.public_key().as_ref().to_vec();
    assert_eq!(point.len(), 65);
    let cose = cbor::map(&[
        (cbor::int(1), cbor::int(2)),
        (cbor::int(3), cbor::int(-7)),
        (cbor::int(-1), cbor::int(1)),
        (cbor::int(-2), cbor::bytes(&point[1..33])),
        (cbor::int(-3), cbor::bytes(&point[33..65])),
    ]);
    Authenticator {
        credential_id: (1..=16).collect(),
        key,
        cose,
        sign_count: 0,
    }
}

/// The client data a browser at `origin` signs.
fn client_data(kind: &str, origin: &str, challenge: &str) -> Vec<u8> {
    json!({ "type": kind, "challenge": challenge, "origin": origin, "crossOrigin": false })
        .to_string()
        .into_bytes()
}

/// A `none` attestation of `auth` over `challenge`, as `toJSON` writes it, in the body `/api/auth/register` takes.
pub fn registration(auth: &Authenticator, challenge: &str) -> Value {
    registration_flagged(auth, challenge, 0x45)
}

/// A registration whose authenticator data carries `flags` (UP | UV | AT for an honest one).
pub fn registration_flagged(auth: &Authenticator, challenge: &str, flags: u8) -> Value {
    let id_len = auth.credential_id.len();
    let auth_data = [
        sha256(RP.as_bytes()),
        vec![flags],
        vec![0, 0, 0, 0],
        vec![0; 16],
        vec![
            u8::try_from(id_len >> 8).unwrap(),
            u8::try_from(id_len & 0xff).unwrap(),
        ],
        auth.credential_id.clone(),
        auth.cose.clone(),
    ]
    .concat();
    let attestation = cbor::map(&[
        (cbor::text("fmt"), cbor::text("none")),
        (cbor::text("attStmt"), cbor::map(&[])),
        (cbor::text("authData"), cbor::bytes(&auth_data)),
    ]);
    let id = b64url(&auth.credential_id);
    json!({
        "challenge": challenge,
        "credential": {
            "id": id,
            "rawId": id,
            "type": "public-key",
            "response": {
                "attestationObject": b64url(&attestation),
                "clientDataJSON": b64url(&client_data("webauthn.create", ORIGIN, challenge)),
                "transports": ["internal"],
            },
            "clientExtensionResults": {},
        },
    })
}

/// An assertion at `count`, with `flags` (UP | UV by default), in the body `/api/auth/login` takes.
pub fn assertion_at(auth: &mut Authenticator, challenge: &str, count: u32, flags: u8) -> Value {
    auth.sign_count = auth.sign_count.max(count);
    let auth_data = [
        sha256(RP.as_bytes()),
        vec![flags],
        count.to_be_bytes().to_vec(),
    ]
    .concat();
    let data = client_data("webauthn.get", ORIGIN, challenge);
    let signed = [auth_data.clone(), sha256(&data)].concat();
    let signature = auth.key.sign(&SystemRandom::new(), &signed).unwrap();
    let id = b64url(&auth.credential_id);
    json!({
        "challenge": challenge,
        "credential": {
            "id": id,
            "rawId": id,
            "type": "public-key",
            "response": {
                "authenticatorData": b64url(&auth_data),
                "clientDataJSON": b64url(&data),
                "signature": b64url(signature.as_ref()),
            },
            "clientExtensionResults": {},
        },
    })
}

pub fn assertion(auth: &mut Authenticator, challenge: &str) -> Value {
    let next = auth.sign_count + 1;
    assertion_at(auth, challenge, next, 0x05)
}

/// What `SoftPasskey`'s browser at `origin` answers to registration `options`: the body `/api/auth/register` takes.
pub fn soft_registration(soft: &mut SoftPasskey, options: &Value, origin: &str) -> Value {
    let parsed: CreationChallengeResponse =
        serde_json::from_value(json!({ "publicKey": options })).unwrap();
    let credential = AuthenticatorBackend::perform_register(
        soft,
        Url::parse(origin).unwrap(),
        parsed.public_key,
        60_000,
    )
    .unwrap();
    json!({ "challenge": options["challenge"], "credential": credential })
}

/// What `SoftPasskey`'s browser at `origin` answers to login `options`: the body `/api/auth/login` takes.
pub fn soft_assertion(soft: &mut SoftPasskey, options: &Value, origin: &str) -> Value {
    let parsed: RequestChallengeResponse =
        serde_json::from_value(json!({ "publicKey": options })).unwrap();
    let credential = AuthenticatorBackend::perform_auth(
        soft,
        Url::parse(origin).unwrap(),
        parsed.public_key,
        60_000,
    )
    .unwrap();
    json!({ "challenge": options["challenge"], "credential": credential })
}

/// The API over a fresh `baseDb()` world, its web app `testWeb`'s, on a clock the test moves.
pub struct Server {
    #[expect(
        dead_code,
        reason = "holds the world (its temp dirs) for the server's life"
    )]
    pub fixture: Fixture,
    pub app: Router,
    pub clock: FakeClock,
    pub db: Db,
}

impl Server {
    /// `serve(trustedProxy?)`.
    pub fn new(trusted_proxy: Option<&str>) -> Server {
        Server::with(trusted_proxy, |_, _| {})
    }

    /// The server, after `prepare` saw its fixture (to add rows before the first request) and its deps.
    pub fn with(
        trusted_proxy: Option<&str>,
        prepare: impl FnOnce(&Fixture, &mut ApiDeps),
    ) -> Server {
        let fixture = Fixture::new();
        let clock = FakeClock::new(T0);
        let mut deps: ApiDeps = fixture.deps();
        deps.clock = Arc::new(clock.clone());
        let mut web = Fixture::web(false);
        web.trusted_proxy = trusted_proxy.map(str::to_owned);
        deps.web = Some(web);
        prepare(&fixture, &mut deps);
        let db = fixture.open_db();
        Server {
            app: app(deps),
            fixture,
            clock,
            db,
        }
    }

    pub fn advance(&self, seconds: f64) {
        self.clock.advance(Duration::from_secs_f64(seconds));
    }

    /// One request from 127.0.0.1 with exactly `headers`.
    pub async fn raw(
        &self,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<&str>,
    ) -> Answer {
        let mut req = Request::builder().method(method).uri(path);
        for (name, value) in headers {
            req = req.header(*name, *value);
        }
        let mut req = req
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_owned())))
            .unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 50_000))));
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        Answer {
            status,
            headers,
            text: String::from_utf8_lossy(&bytes).into_owned(),
        }
    }

    /// A browser's POST: JSON, from `ORIGIN`, `headers` added (or replacing those).
    pub async fn post(&self, path: &str, body: &Value, headers: &[(&str, &str)]) -> Answer {
        let mut all: Vec<(&str, &str)> =
            vec![("content-type", "application/json"), ("origin", ORIGIN)];
        for (name, value) in headers {
            all.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
            all.push((name, value));
        }
        self.raw(Method::POST, path, &all, Some(&body.to_string()))
            .await
    }

    /// A GET with `headers`.
    pub async fn get(&self, path: &str, headers: &[(&str, &str)]) -> Answer {
        self.raw(Method::GET, path, headers, None).await
    }

    /// `path`'s options, which must be granted.
    pub async fn options(&self, path: &str, headers: &[(&str, &str)]) -> Value {
        let answer = self.post(path, &json!({}), headers).await;
        assert_eq!(answer.status, 200, "{}", answer.text);
        answer.json()
    }

    /// A challenge from `path`'s options.
    pub async fn challenge(&self, path: &str, headers: &[(&str, &str)]) -> String {
        self.options(path, headers).await["challenge"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// Enroll the hand-made `auth` as the first passkey, with the enrollment token.
    pub async fn register(&self, auth: &Authenticator) {
        let enroll = [("x-overlord-enroll", ENROLL)];
        let challenge = self.challenge("/api/auth/register/options", &enroll).await;
        let answer = self
            .post(
                "/api/auth/register",
                &registration(auth, &challenge),
                &enroll,
            )
            .await;
        assert_eq!(answer.status, 200, "{}", answer.text);
        assert_eq!(answer.json()["id"], b64url(&auth.credential_id));
    }

    /// Log the hand-made `auth` in: the session id a browser would hold, and its CSRF token.
    pub async fn login(&self, auth: &mut Authenticator) -> Login {
        let challenge = self.challenge("/api/auth/login/options", &[]).await;
        let answer = self
            .post("/api/auth/login", &assertion(auth, &challenge), &[])
            .await;
        login_of(&answer)
    }

    /// Enroll a passkey of `soft` as the first one, with the enrollment token: its id.
    pub async fn soft_register(&self, soft: &mut SoftPasskey) -> String {
        let enroll = [("x-overlord-enroll", ENROLL)];
        let options = self.options("/api/auth/register/options", &enroll).await;
        let answer = self
            .post(
                "/api/auth/register",
                &soft_registration(soft, &options, ORIGIN),
                &enroll,
            )
            .await;
        assert_eq!(answer.status, 200, "{}", answer.text);
        answer.json()["id"].as_str().unwrap().to_owned()
    }

    /// Log `soft` in from the passkey origin.
    pub async fn soft_login(&self, soft: &mut SoftPasskey) -> Login {
        let options = self.options("/api/auth/login/options", &[]).await;
        let answer = self
            .post(
                "/api/auth/login",
                &soft_assertion(soft, &options, ORIGIN),
                &[],
            )
            .await;
        login_of(&answer)
    }

    /// The first passkey enrolled, then logged in, as a browser's passkey does both.
    pub async fn signed_in(&self) -> (SoftPasskey, Login) {
        let mut soft = SoftPasskey::new(true);
        self.soft_register(&mut soft).await;
        let login = self.soft_login(&mut soft).await;
        (soft, login)
    }
}

/// The session a granted login set.
fn login_of(answer: &Answer) -> Login {
    assert_eq!(answer.status, 200, "{}", answer.text);
    let sid = sid_of(answer);
    assert_ne!(sid, "");
    Login {
        csrf: answer.json()["csrf"].as_str().unwrap().to_owned(),
        sid,
    }
}

/// A logged-in browser's session id and CSRF token.
#[derive(Debug, Clone)]
pub struct Login {
    pub sid: String,
    pub csrf: String,
}

impl Login {
    /// The `cookie` header a browser sends.
    pub fn cookie(&self) -> String {
        format!("overlord_sid={}", self.sid)
    }
}

/// The non-empty session id a `set-cookie` header carries; empty when none.
pub fn sid_of(answer: &Answer) -> String {
    answer
        .headers
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|c| c.strip_prefix("overlord_sid="))
        .map(|rest| rest.split(';').next().unwrap_or(""))
        .find(|v| !v.is_empty())
        .unwrap_or("")
        .to_owned()
}
