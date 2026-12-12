//! What a boot takes back from the overlordd that ran before it on this host, before any of its own loops run. That
//! overlordd is gone: the supervisor starts a daemon only once the last one exited or was killed (`stop_stale`), and
//! this boot gets here only after binding the API port, which no live overlordd still holds. So every job claim its
//! consumers held (`<host>-…`) is released to run again at once,;
//! `daemon::serve` then retires the legacy scout and triager sessions (`swarm::legacy`).
//! Nothing here depends on the queue's idle timeout ([`CLAIM_IDLE`](crate::jobs::queue::CLAIM_IDLE)) or the scan
//! guard's.

use overlord_db::Db;

use crate::jobs::queue::{Released, release_claims};

/// What a boot took back.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct TookBack {
    pub released: Vec<Released>,
}

/// Take back what `host`'s previous overlordd left at `now`, logging each part. A part that fails is logged and the
/// boot goes on: the queue's idle timeout still covers its rows.
pub fn take_back(db: &Db, host: &str) -> TookBack {
    let mut took = TookBack::default();
    match release_claims(db, host) {
        Ok(released) => took.released = released,
        Err(e) => tracing::info!(
            "overlordd: restart: job claims not released: {}",
            e.message()
        ),
    }
    if !took.released.is_empty() {
        let names: Vec<String> = took
            .released
            .iter()
            .map(|r| format!("{} {}", r.id, r.kind))
            .collect();
        tracing::info!(
            "overlordd: restart: {} job(s) the last run held run again: {}",
            names.len(),
            names.join(", ")
        );
    }
    took
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use overlord_db::testdb;
    use serde_json::json;

    use super::*;
    use crate::jobs::queue::enqueue;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};

    const T0: f64 = 1_800_000_000.0;

    /// Two supervisor passes the last run held, another host's claim: the boot releases this host's two; the other host's
    /// claim stays its consumer's.
    #[test]
    fn a_boot_takes_back_its_hosts_claims() {
        let db = testdb();
        init_workspace(&db, "/k", "Lead", T0, &WorkspaceFields::default()).unwrap();
        let payload = |v: serde_json::Value| v.as_object().unwrap().clone();
        for _ in 0..3 {
            enqueue(&db, "supervisor.pass", &payload(json!({"key": "/k"})), T0).unwrap();
        }
        db.conn()
            .execute_batch(&format!(
                "UPDATE jobs SET claimed_by='mac-0', claimed_ts={T0} WHERE id=1;
                 UPDATE jobs SET claimed_by='mac-1', claimed_ts={T0} WHERE id=2;
                 UPDATE jobs SET claimed_by='elsewhere-0', claimed_ts={T0} WHERE id=3;"
            ))
            .unwrap();
        let took = take_back(&db, "mac");
        assert_eq!(
            took.released.iter().map(|r| r.id).collect::<Vec<_>>(),
            [1, 2]
        );
        let other: String = db
            .conn()
            .query_row("SELECT claimed_ts FROM jobs WHERE id=3", [], |r| {
                r.get::<_, f64>(0).map(|t| t.to_string())
            })
            .unwrap();
        assert_eq!(other, T0.to_string());
    }
}
