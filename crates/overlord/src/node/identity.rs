//! A node's identity, on the node's own disk (docs/design/distributed-overlord, decision D1): the central it enrolled
//! with, the id the central gave it, and the Ed25519 key pair it generated. The private key never leaves this file
//! (0600, `node-identity.json` in the state dir); the central holds the public key alone.
//!
//! [`join`] enrolls: it generates the key pair, redeems the one-time code at the central's `/node/v1/enroll` with the
//! public key, and writes the identity. [`NodeIdentity::answer`] signs the challenge the central offers on each
//! connection.

use std::path::Path;

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use overlord_core::http::HttpClient;
use overlord_core::{Env, Error};
use overlord_node_proto::enroll::{
    Challenge, ChallengeAnswer, EnrollReply, EnrollRequest, NodePublicKey, Signature,
};
use overlord_node_proto::{MAJOR, NodeId};
use serde::{Deserialize, Serialize};

use crate::config::daemon::write_private;

/// What the identity file holds. No `Debug`: it holds the private key.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Stored {
    /// The central's base URL, as `node join` was given it (`https://central.tailnet.ts.net`).
    central: String,
    node: NodeId,
    /// The key pair as PKCS#8 v2, base64url without padding.
    pkcs8: String,
}

/// A node's enrolled identity.
pub struct NodeIdentity {
    central: String,
    node: NodeId,
    key: Ed25519KeyPair,
    pkcs8: String,
}

/// The central and the node, never the key.
impl std::fmt::Debug for NodeIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NodeIdentity")
            .field("central", &self.central)
            .field("node", &self.node)
            .finish_non_exhaustive()
    }
}

impl NodeIdentity {
    /// `node` at `central`, proved by the PKCS#8 key pair `pkcs8`.
    pub fn new(central: &str, node: NodeId, pkcs8: &[u8]) -> Result<NodeIdentity, Error> {
        let key = Ed25519KeyPair::from_pkcs8(pkcs8).map_err(|e| {
            Error::refused(format!("node key: not an Ed25519 PKCS#8 key pair: {e}"))
        })?;
        Ok(NodeIdentity {
            central: central.trim_end_matches('/').to_owned(),
            node,
            key,
            pkcs8: URL_SAFE_NO_PAD.encode(pkcs8),
        })
    }

    /// The identity `path` holds, or a refusal naming `node join`.
    pub fn load(path: &Path) -> Result<NodeIdentity, Error> {
        let text = std::fs::read_to_string(path).map_err(|e| {
            Error::refused(format!(
                "{}: {e}: this machine is not enrolled as a node; run `overlord node join <central-url> <code>` first",
                path.display()
            ))
        })?;
        let stored: Stored = serde_json::from_str(&text)
            .map_err(|e| Error::refused(format!("{}: not a node identity: {e}", path.display())))?;
        let pkcs8 = URL_SAFE_NO_PAD.decode(&stored.pkcs8).map_err(|e| {
            Error::refused(format!("{}: its key is not base64url: {e}", path.display()))
        })?;
        NodeIdentity::new(&stored.central, stored.node, &pkcs8)
    }

    /// Write the identity to `path`, 0600.
    pub fn save(&self, path: &Path) -> Result<(), Error> {
        let stored = Stored {
            central: self.central.clone(),
            node: self.node.clone(),
            pkcs8: self.pkcs8.clone(),
        };
        let text = serde_json::to_string_pretty(&stored).map_err(Error::internal)?;
        write_private(path, format!("{text}\n").as_bytes())
    }

    /// The central's base URL, without a trailing `/`.
    pub fn central(&self) -> &str {
        &self.central
    }

    pub fn node(&self) -> &NodeId {
        &self.node
    }

    /// The answer to the central's challenge: this node's signature over its signed bytes.
    pub fn answer(&self, challenge: &Challenge) -> ChallengeAnswer {
        let signature = self.key.sign(&challenge.signed_bytes(&self.node));
        ChallengeAnswer {
            v: MAJOR,
            node: self.node.clone(),
            signature: Signature(URL_SAFE_NO_PAD.encode(signature.as_ref())),
        }
    }

    /// The uplink's URL at the central: `ws(s)://<central>/node/v1/uplink`.
    pub fn uplink_url(&self) -> Result<String, Error> {
        uplink_url(&self.central)
    }
}

/// `central`'s uplink URL: its `http(s)` scheme turned into `ws(s)`, then `/node/v1/uplink`. A plain `http://` central
/// is refused unless it is on this machine's loopback: the uplink carries prompts, events and the node's answers, so
/// it is `wss://` on any network.
pub fn uplink_url(central: &str) -> Result<String, Error> {
    let base = central.trim_end_matches('/');
    let ws = if let Some(rest) = base.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = base.strip_prefix("http://") {
        if !is_loopback(base) {
            return Err(Error::refused(format!(
                "central URL {central:?}: plain http:// only reaches a central on this machine's loopback \
                 (localhost, 127.0.0.1, [::1]); give its https:// URL, e.g. https://overlord.example.ts.net"
            )));
        }
        format!("ws://{rest}")
    } else {
        return Err(Error::refused(format!(
            "central URL {central:?}: an http:// or https:// URL, e.g. https://overlord.example.ts.net"
        )));
    };
    Ok(format!("{ws}/node/v1/uplink"))
}

/// Whether `url`'s host is `localhost` or a loopback address.
fn is_loopback(url: &str) -> bool {
    match url::Url::parse(url)
        .ok()
        .and_then(|u| u.host().map(|h| h.to_owned()))
    {
        Some(url::Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// A fresh Ed25519 key pair, PKCS#8 v2.
pub fn generate_key() -> Result<Vec<u8>, Error> {
    let doc = Ed25519KeyPair::generate_pkcs8(&aws_lc_rs::rand::SystemRandom::new())
        .map_err(|e| Error::internal(format!("node key: {e}")))?;
    Ok(doc.as_ref().to_vec())
}

/// The public half of the PKCS#8 key pair `pkcs8`, as enrollment sends it.
pub fn public_key(pkcs8: &[u8]) -> Result<NodePublicKey, Error> {
    let key =
        Ed25519KeyPair::from_pkcs8(pkcs8).map_err(|e| Error::internal(format!("node key: {e}")))?;
    Ok(NodePublicKey(
        URL_SAFE_NO_PAD.encode(key.public_key().as_ref()),
    ))
}

/// Enroll this machine as a node of `central` with the one-time `code` the central issued: a fresh key pair, redeemed
/// at `POST <central>/node/v1/enroll` (through `env`'s HTTP routes), written to `path`. Refused when `path` already
/// holds an identity: one enrollment per state dir.
pub async fn join(
    env: &Env,
    path: &Path,
    central: &str,
    code: &str,
) -> Result<NodeIdentity, Error> {
    if path.exists() {
        return Err(Error::refused(format!(
            "{} already holds this machine's node identity: remove it to enroll again",
            path.display()
        )));
    }
    uplink_url(central)?;
    let pkcs8 = generate_key()?;
    let request = EnrollRequest {
        v: MAJOR,
        code: code.to_owned(),
        public_key: public_key(&pkcs8)?,
    };
    let url = format!("{}/node/v1/enroll", central.trim_end_matches('/'));
    let body = serde_json::to_string(&request).map_err(Error::internal)?;
    let reply = HttpClient::new(env)?
        .raw(
            "POST",
            &url,
            &[("content-type", "application/json")],
            Some(body),
            None,
        )
        .await
        .map_err(|e| Error::Unavailable(format!("{url}: {e}")))?;
    if !(200..300).contains(&reply.status) {
        return Err(Error::refused(format!(
            "{url} refused the enrollment ({}): {}",
            reply.status, reply.body
        )));
    }
    let reply: EnrollReply = serde_json::from_str(&reply.body).map_err(|e| {
        Error::refused(format!(
            "{url} answered no enrollment reply: {e}: {}",
            reply.body
        ))
    })?;
    let identity = NodeIdentity::new(central, reply.node, &pkcs8)?;
    identity.save(path)?;
    Ok(identity)
}
