//! Replica leases (docs/design/distributed-overlord/README.md section 6, decision D6): a replica is writable on one
//! machine at a time, and the central's `replica_leases` row says which, with an epoch that grows by one at every
//! change of holder. An `op` carries the epoch the central holds for its node; one that is not the replica's current
//! lease of that node is refused with `stale_epoch`, whatever the op.
//!
//! The rules ([`granted`], [`released`], [`admits`]) are pure: they take the replica's current lease and say what
//! follows. [`acquire`] and [`release`] apply them to the row in one transaction. Every op the central sends today
//! is an approved `run` at [`NO_LEASE`], so no op is checked against the row yet: `check` and `check_op`, which would
//! do it, are compiled for their tests only. A replica with no row is
//! the central's and was never leased; a row whose holder is NULL is the central's again, its epoch kept so an epoch
//! of an earlier holder never turns current again. On the node, [`EpochFloor`] refuses an op older than one it ran.

use std::collections::BTreeMap;
use std::fmt;

use overlord_core::Error;
use overlord_db::Db;
use overlord_node_proto::{ErrorCode, FrameId, NodeId, OpBody, Refusal};
use rusqlite::{Connection, OptionalExtension as _};

use super::registry;

/// A lease's epoch: 1 for a replica's first lease, one more at every change of holder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Epoch(pub u64);

impl fmt::Display for Epoch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Who may write a replica.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Holder {
    Central,
    Node(NodeId),
}

/// A replica's lease, as its row holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lease {
    pub replica: String,
    pub holder: Holder,
    pub epoch: Epoch,
}

/// Why a lease rule said no.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeaseRefusal {
    /// The replica is leased to a node: it is released before another acquire, the same node's included. Taking back
    /// the lease of a node that went offline or was revoked is the offline flow's ([`super::offline`]), not this
    /// module's.
    Held {
        replica: String,
        holder: NodeId,
        epoch: Epoch,
    },
    /// `presented` is not the epoch of `node`'s current lease of the replica: the lease moved on, or never was.
    StaleEpoch {
        replica: String,
        node: NodeId,
        presented: Epoch,
        current: Option<Lease>,
    },
    /// The node is not enrolled, or revoked: it holds no lease.
    NotLive { node: NodeId },
}

impl LeaseRefusal {
    /// The `overlord-node/1` code a node is answered with, for a refusal that has one.
    #[cfg(test)]
    pub fn code(&self) -> Option<ErrorCode> {
        match self {
            LeaseRefusal::StaleEpoch { .. } => Some(ErrorCode::StaleEpoch),
            LeaseRefusal::NotLive { .. } => Some(ErrorCode::Unauthenticated),
            LeaseRefusal::Held { .. } => None,
        }
    }
}

impl fmt::Display for LeaseRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LeaseRefusal::Held {
                replica,
                holder,
                epoch,
            } => write!(
                f,
                "replica {replica} is leased to node {} at epoch {epoch}: release it before another acquire",
                holder.0
            ),
            LeaseRefusal::StaleEpoch {
                replica,
                node,
                presented,
                current,
            } => {
                let now = match current {
                    None => "it was never leased".to_owned(),
                    Some(Lease {
                        holder: Holder::Central,
                        epoch,
                        ..
                    }) => format!("the central holds it at epoch {epoch}"),
                    Some(Lease {
                        holder: Holder::Node(holder),
                        epoch,
                        ..
                    }) => format!("node {} holds it at epoch {epoch}", holder.0),
                };
                write!(
                    f,
                    "stale epoch {presented} of node {} on replica {replica}: {now}",
                    node.0
                )
            }
            LeaseRefusal::NotLive { node } => write!(
                f,
                "node {} is not enrolled or was revoked: it takes no lease (`overlord node list`)",
                node.0
            ),
        }
    }
}

/// What [`acquire`], [`release`] and [`check`] fail with: a rule's refusal, or the store's own error.
#[derive(Debug)]
pub enum LeaseError {
    Refused(LeaseRefusal),
    Store(Error),
}

impl LeaseError {
    /// The refusal, as the `error` frame answering `of`, when it has a wire code.
    #[cfg(test)]
    pub fn to_refusal(&self, of: Option<FrameId>) -> Option<Refusal> {
        match self {
            LeaseError::Refused(refusal) => refusal.code().map(|code| Refusal {
                code,
                of,
                detail: refusal.to_string(),
            }),
            LeaseError::Store(_) => None,
        }
    }
}

impl From<rusqlite::Error> for LeaseError {
    fn from(e: rusqlite::Error) -> Self {
        LeaseError::Store(e.into())
    }
}

impl From<Error> for LeaseError {
    fn from(e: Error) -> Self {
        LeaseError::Store(e)
    }
}

impl From<LeaseRefusal> for LeaseError {
    fn from(refusal: LeaseRefusal) -> Self {
        LeaseError::Refused(refusal)
    }
}

impl From<LeaseError> for Error {
    fn from(e: LeaseError) -> Self {
        match e {
            LeaseError::Refused(refusal) => Error::refused(refusal.to_string()),
            LeaseError::Store(e) => e,
        }
    }
}

impl fmt::Display for LeaseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LeaseError::Refused(refusal) => refusal.fmt(f),
            LeaseError::Store(e) => f.write_str(e.message()),
        }
    }
}

fn next_epoch(current: Option<&Lease>) -> Epoch {
    Epoch(current.map_or(0, |lease| lease.epoch.0) + 1)
}

/// The lease `node` gets for `replica`: the next epoch, when the central holds the replica.
pub fn granted(
    current: Option<&Lease>,
    replica: &str,
    node: &NodeId,
) -> Result<Lease, LeaseRefusal> {
    if let Some(Lease {
        holder: Holder::Node(holder),
        epoch,
        ..
    }) = current
    {
        return Err(LeaseRefusal::Held {
            replica: replica.to_owned(),
            holder: holder.clone(),
            epoch: *epoch,
        });
    }
    Ok(Lease {
        replica: replica.to_owned(),
        holder: Holder::Node(node.clone()),
        epoch: next_epoch(current),
    })
}

/// Whether `node` at `epoch` holds `replica`'s current lease.
pub fn admits(
    current: Option<&Lease>,
    replica: &str,
    node: &NodeId,
    epoch: Epoch,
) -> Result<(), LeaseRefusal> {
    match current {
        Some(lease) if lease.holder == Holder::Node(node.clone()) && lease.epoch == epoch => Ok(()),
        _ => Err(LeaseRefusal::StaleEpoch {
            replica: replica.to_owned(),
            node: node.clone(),
            presented: epoch,
            current: current.cloned(),
        }),
    }
}

/// The lease after `node` at `epoch` gives `replica` back: the central's, at the next epoch.
pub fn released(
    current: Option<&Lease>,
    replica: &str,
    node: &NodeId,
    epoch: Epoch,
) -> Result<Lease, LeaseRefusal> {
    admits(current, replica, node, epoch)?;
    Ok(Lease {
        replica: replica.to_owned(),
        holder: Holder::Central,
        epoch: next_epoch(current),
    })
}

fn read(conn: &Connection, replica: &str) -> rusqlite::Result<Option<Lease>> {
    conn.query_row(
        "SELECT holder, epoch FROM replica_leases WHERE replica=?1",
        [replica],
        |row| {
            let holder: Option<String> = row.get(0)?;
            let epoch: i64 = row.get(1)?;
            Ok(Lease {
                replica: replica.to_owned(),
                holder: holder.map_or(Holder::Central, |id| Holder::Node(NodeId(id))),
                epoch: Epoch(u64::try_from(epoch).unwrap_or(0)),
            })
        },
    )
    .optional()
}

fn write(conn: &Connection, lease: &Lease, now: f64) -> Result<(), LeaseError> {
    let holder = match &lease.holder {
        Holder::Central => None,
        Holder::Node(node) => Some(node.0.as_str()),
    };
    let epoch = i64::try_from(lease.epoch.0)
        .map_err(|_| Error::internal(format!("epoch {} is past SQLite's integers", lease.epoch)))?;
    conn.execute(
        "INSERT INTO replica_leases (replica, holder, epoch, acquired_ts) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (replica) DO UPDATE SET holder=excluded.holder, epoch=excluded.epoch,
             acquired_ts=excluded.acquired_ts",
        rusqlite::params![lease.replica, holder, epoch, now],
    )?;
    Ok(())
}

/// `replica`'s lease, none when it was never leased.
pub fn current(db: &Db, replica: &str) -> Result<Option<Lease>, Error> {
    Ok(read(db.conn(), replica)?)
}

/// Lease `replica` to `node`, enrolled and live: its epoch. Refused while a node holds it.
pub fn acquire(db: &Db, replica: &str, node: &NodeId, now: f64) -> Result<Epoch, LeaseError> {
    db.tx(|conn| {
        if !registry::is_live_in(conn, node)? {
            return Err(LeaseRefusal::NotLive { node: node.clone() }.into());
        }
        let lease = granted(read(conn, replica)?.as_ref(), replica, node)?;
        write(conn, &lease, now)?;
        Ok(lease.epoch)
    })
}

/// Give `replica` back to the central from `node` at `epoch`: the central's new epoch. Refused with a stale epoch.
pub fn release(
    db: &Db,
    replica: &str,
    node: &NodeId,
    epoch: Epoch,
    now: f64,
) -> Result<Epoch, LeaseError> {
    db.tx(|conn| {
        let lease = released(read(conn, replica)?.as_ref(), replica, node, epoch)?;
        write(conn, &lease, now)?;
        Ok(lease.epoch)
    })
}

/// Whether `node`, live, at `epoch` holds `replica`'s current lease: [`LeaseRefusal::NotLive`] for a revoked node
/// still named as its holder, [`LeaseRefusal::StaleEpoch`] otherwise.
#[cfg(test)]
pub fn check(db: &Db, replica: &str, node: &NodeId, epoch: Epoch) -> Result<(), LeaseError> {
    let conn = db.conn();
    if !registry::is_live_in(conn, node)? {
        return Err(LeaseRefusal::NotLive { node: node.clone() }.into());
    }
    Ok(admits(read(conn, replica)?.as_ref(), replica, node, epoch)?)
}

/// [`check`] for an `op` to or from `node`: every op, whatever it does, carries its replica and epoch.
#[cfg(test)]
pub fn check_op(db: &Db, node: &NodeId, op: &OpBody) -> Result<(), LeaseError> {
    check(db, &op.replica, node, Epoch(op.epoch))
}

/// The node's side: the highest epoch of each replica it took an op at, in this process, by the replica as the op
/// names it. The central sends an op at the current epoch alone, so one below the highest was sent before the lease
/// moved, and the node refuses it. The central checks no op against its lease row yet: every op it sends is an
/// approved `run` at [`NO_LEASE`], which this floor lets through.
#[derive(Debug, Default)]
pub struct EpochFloor {
    highest: BTreeMap<String, Epoch>,
}

/// The epoch of an op that carries no lease (an approved `run`, which needs none): epochs of a lease start at 1.
pub const NO_LEASE: Epoch = Epoch(0);

impl EpochFloor {
    /// Take `op`'s epoch, or refuse it with `stale_epoch` when an op of a later epoch of its replica came first. An
    /// op at [`NO_LEASE`] carries no lease: it is let through and leaves the floor as it was.
    pub fn admit(&mut self, op: &OpBody, of: Option<FrameId>) -> Result<(), Refusal> {
        let epoch = Epoch(op.epoch);
        if epoch == NO_LEASE {
            return Ok(());
        }
        match self.highest.get(&op.replica) {
            Some(highest) if *highest > epoch => Err(Refusal {
                code: ErrorCode::StaleEpoch,
                of,
                detail: format!(
                    "stale epoch {epoch} on replica {}: this node took an op at epoch {highest}",
                    op.replica
                ),
            }),
            _ => {
                self.highest.insert(op.replica.clone(), epoch);
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests;
