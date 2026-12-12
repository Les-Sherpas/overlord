//! Enrollment of a node on the central (docs/design/distributed-overlord, decision D1): the central issues a one-time
//! code for a named node ([`issue`]); the node generates its own Ed25519 key pair and redeems the code with its public
//! key ([`redeem`]). A code is valid 15 minutes and redeems once; only its SHA-256 is stored (`nodes.code_sha256`), so
//! the db never holds a live code. The central stores the public key alone, never a private key.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use overlord_core::Error;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde::Serialize;

use super::registry::{decode_public_key, live_node_named};
use crate::digest::{hex, random_bytes, sha256_hex};
use overlord_node_proto::NodeId;
use overlord_node_proto::enroll::NodePublicKey;

/// How long an enrollment code redeems, in seconds.
pub const CODE_TTL_SECONDS: f64 = 15.0 * 60.0;

const CODE_PREFIX: &str = "ovl_ne_";
const NODE_ID_PREFIX: &str = "nd_";

/// A code [`issue`] returned: shown once, to the user who types it on the node.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EnrollCode {
    pub code: String,
    /// Epoch seconds after which the code no longer redeems.
    pub expires: f64,
}

/// A node's name: a DNS label, as a host name is (`laptop-work-fpwffdbk`): 1 to 63 lowercase letters, digits and
/// `-`, starting and ending with a letter or digit.
fn check_name(name: &str) -> Result<(), Error> {
    let ok = (1..=63).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-');
    if ok {
        Ok(())
    } else {
        Err(Error::refused(format!(
            "node name {name:?}: 1 to 63 lowercase letters, digits and `-`, not starting or ending with `-` (a host name, e.g. laptop-work-fpwffdbk)"
        )))
    }
}

/// The Mimic hub instance a node's model calls go through: its name only (the key lives on the node), one word.
fn check_mimic_instance(instance: &str) -> Result<(), Error> {
    if instance.is_empty()
        || instance
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(Error::refused(format!(
            "Mimic hub instance {instance:?}: one non-empty word, the instance's name on the hub"
        )));
    }
    Ok(())
}

/// Whether `id` is of the form [`issue`] gives a node: `nd_` and 32 lowercase hexadecimal digits.
pub fn is_node_id(id: &str) -> bool {
    id.strip_prefix(NODE_ID_PREFIX).is_some_and(|hex| {
        hex.len() == 32 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

fn code_hash(code: &str) -> String {
    sha256_hex(code.as_bytes())
}

/// A new one-time code for the node `name`, valid [`CODE_TTL_SECONDS`] from `now`. A name still waiting for its node
/// gets a new code in place of its earlier one, which stops redeeming; an enrolled name is refused until revoked.
/// `mimic_instance` names the Mimic hub instance the node's model calls go through.
pub fn issue(
    db: &Db,
    name: &str,
    mimic_instance: Option<&str>,
    now: f64,
) -> Result<EnrollCode, Error> {
    check_name(name)?;
    if let Some(instance) = mimic_instance {
        check_mimic_instance(instance)?;
    }
    let code = format!("{CODE_PREFIX}{}", URL_SAFE_NO_PAD.encode(random_bytes(32)?));
    let expires = now + CODE_TTL_SECONDS;
    let fresh_id = format!("{NODE_ID_PREFIX}{}", hex(&random_bytes(16)?));
    db.tx(|conn| {
        match live_node_named(conn, name)? {
            Some(node) if node.enrolled_ts.is_some() => {
                return Err(Error::refused(format!(
                    "node {name} is already enrolled ({}): `overlord node revoke {name}` first to enroll it again",
                    node.id.0
                )));
            }
            Some(node) => {
                conn.execute(
                    "UPDATE nodes SET code_sha256=?1, code_expires_ts=?2, issued_ts=?3, mimic_instance=?4 WHERE id=?5",
                    rusqlite::params![code_hash(&code), expires, now, mimic_instance, node.id.0],
                )?;
            }
            None => {
                conn.execute(
                    "INSERT INTO nodes (id, name, code_sha256, code_expires_ts, issued_ts, mimic_instance)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    rusqlite::params![fresh_id, name, code_hash(&code), expires, now, mimic_instance],
                )?;
            }
        }
        Ok(())
    })?;
    Ok(EnrollCode { code, expires })
}

/// The node `code` was issued for, enrolled with `public_key` at `now`. Refused for a code unknown, already redeemed,
/// revoked or expired, and for a key that is not an Ed25519 public key or already belongs to a node. A refusal changes
/// nothing: the code stays as it was.
pub fn redeem(db: &Db, code: &str, public_key: &NodePublicKey, now: f64) -> Result<NodeId, Error> {
    decode_public_key(public_key)?;
    db.tx(|conn| {
        let pending: Option<(String, String, f64)> = conn
            .query_row(
                "SELECT id, name, code_expires_ts FROM nodes WHERE code_sha256=?1 AND revoked_ts IS NULL",
                [code_hash(code)],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let Some((id, name, expires)) = pending else {
            return Err(Error::refused(
                "enrollment code unknown or already used: issue a new one on the central with `overlord node enroll <name>`",
            ));
        };
        if now >= expires {
            return Err(Error::refused(format!(
                "enrollment code for node {name} expired at {expires} (now {now}): issue a new one with `overlord node enroll {name}`"
            )));
        }
        let owner: Option<String> = conn
            .query_row(
                "SELECT node FROM node_keys WHERE public_key=?1",
                [&public_key.0],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(owner) = owner {
            return Err(Error::refused(format!(
                "this public key already belongs to node {owner}: generate a new key pair on the node"
            )));
        }
        conn.execute(
            "UPDATE nodes SET code_sha256=NULL, code_expires_ts=NULL, enrolled_ts=?1 WHERE id=?2",
            rusqlite::params![now, id],
        )?;
        conn.execute(
            "INSERT INTO node_keys (public_key, node, added_ts) VALUES (?1, ?2, ?3)",
            rusqlite::params![public_key.0, id, now],
        )?;
        Ok(NodeId(id))
    })
}
