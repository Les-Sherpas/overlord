//! Enrollment of a node on the central (docs/design/distributed-overlord, decision D1): the central issues a one-time
//! code for a named node ([`issue`]); the node generates its own Ed25519 key pair and redeems the code with its public
//! key ([`redeem`], which `crate::mimic::node_keys::enroll` runs once it minted the node's Mimic hub instance). A code
//! is valid 15 minutes and redeems once; only its SHA-256 is stored (`nodes.code_sha256`), so the db never holds a live
//! code. The central stores the public key alone, never a private key.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{Connection, OptionalExtension as _};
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
/// `-`, starting and ending with a letter or digit. Never `central`, the word a placement target names the central by.
pub fn check_name(name: &str) -> Result<(), Error> {
    if name == overlord_core::placement::CENTRAL_TARGET {
        return Err(Error::refused(format!(
            "node name {name:?}: the word that names the central in `dispatch --on`; pick the machine's host name"
        )));
    }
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
/// gets a new code in place of its earlier one, which stops redeeming; an enrolled name is refused until revoked, and
/// so is a name whose revoked node's Mimic hub instance, minted by this central (named after its id), is not removed
/// yet: `overlord node revoke <name>` retries that removal, which a new node of the same name would otherwise take over.
pub fn issue(db: &Db, name: &str, now: f64) -> Result<EnrollCode, Error> {
    check_name(name)?;
    let code = format!("{CODE_PREFIX}{}", URL_SAFE_NO_PAD.encode(random_bytes(32)?));
    let expires = now + CODE_TTL_SECONDS;
    let fresh_id = format!("{NODE_ID_PREFIX}{}", hex(&random_bytes(16)?));
    db.tx(|conn| {
        let unremoved: Option<(String, String)> = conn
            .query_row(
                "SELECT id, mimic_instance FROM nodes
                 WHERE name=?1 AND revoked_ts IS NOT NULL AND mimic_instance = id LIMIT 1",
                [name],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((id, instance)) = unremoved {
            return Err(Error::refused(format!(
                "node {name} ({id}) is revoked but its Mimic hub instance {instance} is not removed yet, so its key still works: `overlord node revoke {name}` to remove it, then enroll the name again"
            )));
        }
        match live_node_named(conn, name)? {
            Some(node) if node.enrolled_ts.is_some() => {
                return Err(Error::refused(format!(
                    "node {name} is already enrolled ({}): `overlord node revoke {name}` first to enroll it again",
                    node.id.0
                )));
            }
            Some(node) => {
                conn.execute(
                    "UPDATE nodes SET code_sha256=?1, code_expires_ts=?2, issued_ts=?3 WHERE id=?4",
                    rusqlite::params![code_hash(&code), expires, now, node.id.0],
                )?;
            }
            None => {
                conn.execute(
                    "INSERT INTO nodes (id, name, code_sha256, code_expires_ts, issued_ts)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    rusqlite::params![fresh_id, name, code_hash(&code), expires, now],
                )?;
            }
        }
        Ok(())
    })?;
    Ok(EnrollCode { code, expires })
}

/// A node whose code may redeem now: its id and its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub id: NodeId,
    pub name: String,
}

/// The node `code` was issued for, when [`redeem`] would enroll it now with `public_key`: the same refusals, nothing
/// changed.
pub fn pending(
    db: &Db,
    code: &str,
    public_key: &NodePublicKey,
    now: f64,
) -> Result<Pending, Error> {
    redeemable(db.conn(), code, public_key, now)
}

fn redeemable(
    conn: &Connection,
    code: &str,
    public_key: &NodePublicKey,
    now: f64,
) -> Result<Pending, Error> {
    decode_public_key(public_key)?;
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
    Ok(Pending {
        id: NodeId(id),
        name,
    })
}

/// The node `code` was issued for, enrolled with `public_key` at `now`, its model calls going through the Mimic hub
/// instance `mimic_instance`. Refused for a code unknown, already redeemed, revoked or expired, and for a key that is
/// not an Ed25519 public key or already belongs to a node. A refusal changes nothing: the code stays as it was.
pub fn redeem(
    db: &Db,
    code: &str,
    public_key: &NodePublicKey,
    mimic_instance: &str,
    now: f64,
) -> Result<NodeId, Error> {
    db.tx(|conn| {
        let Pending { id, .. } = redeemable(conn, code, public_key, now)?;
        conn.execute(
            "UPDATE nodes SET code_sha256=NULL, code_expires_ts=NULL, enrolled_ts=?1, mimic_instance=?2 WHERE id=?3",
            rusqlite::params![now, mimic_instance, id.0],
        )?;
        conn.execute(
            "INSERT INTO node_keys (public_key, node, added_ts) VALUES (?1, ?2, ?3)",
            rusqlite::params![public_key.0, id.0, now],
        )?;
        Ok(id)
    })
}
