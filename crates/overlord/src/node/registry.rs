//! The central's node registry (`nodes`, `node_keys`): which nodes exist, the public keys that prove each one, and the
//! challenge check a node passes on every connection ([`verify`]). Revoking a node deletes its keys: its next
//! [`verify`] fails, whatever it signs. Its Mimic hub instance stays named on its row until the hub removed it
//! (`crate::mimic::node_keys::revoke_key`, then [`forget_mimic_instance`]).

use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{Connection, OptionalExtension as _};
use serde::Serialize;

use overlord_node_proto::NodeId;
use overlord_node_proto::enroll::{Challenge, NodePublicKey, Signature};

/// Where a node stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NodeState {
    /// Its code is issued, not redeemed yet.
    Pending,
    /// It redeemed its code: its key proves it.
    Enrolled,
    /// The central revoked it: no key proves it any more.
    Revoked,
}

/// One node as `node list` prints it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NodeView {
    pub id: NodeId,
    pub name: String,
    pub state: NodeState,
    /// The Mimic hub instance its model calls go through, minted at its enrollment; on a revoked node, one the hub has
    /// not removed yet (`overlord node revoke <name>` again removes it).
    pub mimic_instance: Option<String>,
    pub issued_ts: f64,
    /// While pending: when its code stops redeeming.
    pub code_expires_ts: Option<f64>,
    pub enrolled_ts: Option<f64>,
    pub revoked_ts: Option<f64>,
    /// How many public keys prove it.
    pub keys: i64,
}

/// A node not revoked, by name: the one row `nodes_live_name` admits.
pub(super) struct LiveNode {
    pub id: NodeId,
    pub enrolled_ts: Option<f64>,
}

pub(super) fn live_node_named(conn: &Connection, name: &str) -> rusqlite::Result<Option<LiveNode>> {
    conn.query_row(
        "SELECT id, enrolled_ts FROM nodes WHERE name=?1 AND revoked_ts IS NULL",
        [name],
        |row| {
            Ok(LiveNode {
                id: NodeId(row.get(0)?),
                enrolled_ts: row.get(1)?,
            })
        },
    )
    .optional()
}

/// The 32 bytes of an Ed25519 public key, or a refusal naming the expected form.
pub(super) fn decode_public_key(key: &NodePublicKey) -> Result<Vec<u8>, Error> {
    match URL_SAFE_NO_PAD.decode(&key.0) {
        Ok(bytes) if bytes.len() == 32 => Ok(bytes),
        _ => Err(Error::refused(format!(
            "public key {:?}: an Ed25519 public key is 32 bytes, base64url without padding (43 characters)",
            key.0
        ))),
    }
}

/// Whether `signature` is a node's signature over `challenge` ([`Challenge::signed_bytes`]) by one of the keys of
/// `node`. False for an unknown or revoked node, a node with no key left, and a signature that is not base64url.
pub fn verify(
    db: &Db,
    node: &NodeId,
    challenge: &Challenge,
    signature: &Signature,
) -> Result<bool, Error> {
    verify_signed(db, node, &challenge.signed_bytes(node), signature)
}

/// Whether `signature` is over `message` by one of the keys of `node`: [`verify`] for any bytes the node signs (a
/// sealed handshake's [`overlord_node_proto::enroll::Handshake::node_signed_bytes`]). False for an unknown or revoked
/// node, a node with no key left, and a signature that is not base64url.
pub fn verify_signed(
    db: &Db,
    node: &NodeId,
    message: &[u8],
    signature: &Signature,
) -> Result<bool, Error> {
    let Ok(signature) = URL_SAFE_NO_PAD.decode(&signature.0) else {
        return Ok(false);
    };
    let mut stmt = db.conn().prepare(
        "SELECT k.public_key FROM node_keys k JOIN nodes n ON n.id = k.node
         WHERE k.node=?1 AND n.revoked_ts IS NULL",
    )?;
    let keys = stmt
        .query_map([&node.0], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(keys.iter().any(|key| {
        URL_SAFE_NO_PAD.decode(key).is_ok_and(|key| {
            UnparsedPublicKey::new(&ED25519, key)
                .verify(message, &signature)
                .is_ok()
        })
    }))
}

/// The name of the node `node`, revoked or not; `None` for an id the registry never issued.
pub fn node_name(db: &Db, node: &NodeId) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row("SELECT name FROM nodes WHERE id=?1", [&node.0], |row| {
            row.get(0)
        })
        .optional()?)
}

/// Whether `node` is enrolled and not revoked: what its uplink stays linked by.
pub fn is_live(db: &Db, node: &NodeId) -> Result<bool, Error> {
    Ok(is_live_in(db.conn(), node)?)
}

/// [`is_live`] on `conn`, inside a caller's transaction.
pub(super) fn is_live_in(conn: &Connection, node: &NodeId) -> rusqlite::Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM nodes WHERE id=?1 AND enrolled_ts IS NOT NULL AND revoked_ts IS NULL",
            [&node.0],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// Whether a node named `name` is enrolled and not revoked: one that can come online.
pub fn is_live_name(db: &Db, name: &str) -> Result<bool, Error> {
    Ok(live_node_named(db.conn(), name)?.is_some_and(|node| node.enrolled_ts.is_some()))
}

/// Every node, revoked ones included, oldest issue first.
pub fn list(db: &Db) -> Result<Vec<NodeView>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT n.id, n.name, n.mimic_instance, n.issued_ts, n.code_expires_ts, n.enrolled_ts, n.revoked_ts,
                (SELECT count(*) FROM node_keys k WHERE k.node = n.id)
         FROM nodes n ORDER BY n.issued_ts, n.id",
    )?;
    let rows = stmt.query_map([], |row| {
        let enrolled_ts: Option<f64> = row.get(5)?;
        let revoked_ts: Option<f64> = row.get(6)?;
        let state = match (revoked_ts, enrolled_ts) {
            (Some(_), _) => NodeState::Revoked,
            (None, Some(_)) => NodeState::Enrolled,
            (None, None) => NodeState::Pending,
        };
        Ok(NodeView {
            id: NodeId(row.get(0)?),
            name: row.get(1)?,
            state,
            mimic_instance: row.get(2)?,
            issued_ts: row.get(3)?,
            code_expires_ts: row.get(4)?,
            enrolled_ts,
            revoked_ts,
            keys: row.get(7)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// What [`revoke`] did: the node revoked, and the Mimic hub instance whose key must now be removed from the hub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revoked {
    pub id: NodeId,
    pub mimic_instance: Option<String>,
    /// It was revoked earlier: this call only retries the removal of its hub instance.
    pub already: bool,
}

/// Revoke the node `name`: its keys are deleted and its pending code, if any, stops redeeming. Its row stays, so its
/// id is never reused; the name is free to enroll again under a new id. A name whose last revoked node still names a
/// Mimic hub instance (its removal failed) answers that node again, `already`, so the removal can be retried.
pub fn revoke(db: &Db, name: &str, now: f64) -> Result<Revoked, Error> {
    db.tx(|conn| {
        if let Some(node) = live_node_named(conn, name)? {
            let mimic_instance: Option<String> = conn.query_row(
                "SELECT mimic_instance FROM nodes WHERE id=?1",
                [&node.id.0],
                |row| row.get(0),
            )?;
            conn.execute("DELETE FROM node_keys WHERE node=?1", [&node.id.0])?;
            conn.execute(
                "UPDATE nodes SET revoked_ts=?1, code_sha256=NULL, code_expires_ts=NULL WHERE id=?2",
                rusqlite::params![now, node.id.0],
            )?;
            return Ok(Revoked {
                id: node.id,
                mimic_instance,
                already: false,
            });
        }
        let unremoved: Option<(String, String)> = conn
            .query_row(
                "SELECT id, mimic_instance FROM nodes
                 WHERE name=?1 AND revoked_ts IS NOT NULL AND mimic_instance IS NOT NULL
                 ORDER BY revoked_ts DESC LIMIT 1",
                [name],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        match unremoved {
            Some((id, instance)) => Ok(Revoked {
                id: NodeId(id),
                mimic_instance: Some(instance),
                already: true,
            }),
            None => Err(Error::refused(format!(
                "no live node named {name}: `overlord node list` lists every node"
            ))),
        }
    })
}

/// The hub removed `node`'s Mimic instance: its row names none any more.
pub fn forget_mimic_instance(db: &Db, node: &NodeId) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE nodes SET mimic_instance=NULL WHERE id=?1",
        [&node.0],
    )?;
    Ok(())
}
