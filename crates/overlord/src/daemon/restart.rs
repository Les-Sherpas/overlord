//! Reconcile retired daemon PR reviews before schedules, jobs or merge passes start. After binding the API port,
//! the boot also releases job claims the previous overlordd's consumers held (`<host>-…`), since no live daemon
//! still holds that port.
//! Nothing here depends on the queue's idle timeout ([`CLAIM_IDLE`](crate::jobs::queue::CLAIM_IDLE)) or the scan
//! guard's.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::params;

use crate::jobs::queue::{Released, release_claims};
use crate::merge::slots::event_kind::OWNER_REVIEW_REQUIRED;

/// Reconcile the retired review writer on the existing schema, before old deliveries, crons or slots can run.
pub(crate) fn retire_daemon_reviews(db: &Db, now: f64) -> Result<(), Error> {
    let (archived, demoted) = db.tx(|conn| -> Result<_, Error> {
        let archived = conn.execute(
            "INSERT INTO jobs_dead (job_id, type, payload, enqueued, dead, error)
               SELECT id, type, payload, enqueued, ?1,
                      'daemon PR reviews retired' || COALESCE(': ' || NULLIF(error, ''), '')
                 FROM jobs WHERE type='merge.review' ORDER BY id",
            [now],
        )?;
        conn.execute("DELETE FROM jobs WHERE type='merge.review'", [])?;
        conn.execute(
            "UPDATE crons SET enabled=0, updated_ts=?1 WHERE action='merge.review' AND enabled<>0",
            [now],
        )?;
        conn.execute(
            "UPDATE merge_head_reviews
                SET state='failed', ended_ts=?1,
                    error='daemon PR reviews retired' || COALESCE(': ' || NULLIF(error, ''), '')
              WHERE state IN ('waiting','queued','running')",
            [now],
        )?;

        // Match the owner gate's exact-head predicate and tie break. A land or renumber can advance a
        // head without a new ready transition. Preserve that existing authority only when the last
        // readiness event is still the anchor, no ordinary push broke continuity, and the attached
        // head is the authorized result. An owner verdict on that result takes precedence.
        let mut ask = conn.prepare(
            "SELECT s.workspace, s.slot_no, s.state, s.head_sha, s.note, s.base
               FROM merge_slot s
              WHERE s.pr IS NOT NULL AND s.state IN ('ready','called')
                AND COALESCE((
                  SELECT r.findings FROM merge_self_reviews r
                   WHERE r.workspace=s.workspace AND r.repo=lower(s.repo) AND r.pr=s.pr
                     AND r.session <> 'overlord'
                     AND (r.sha=s.head_sha OR r.sha=(
                       SELECT anchor.detail FROM merge_event anchor
                        WHERE anchor.id=(
                          SELECT MAX(e.id) FROM merge_event e
                           WHERE e.workspace=s.workspace AND e.slot_no=s.slot_no
                             AND e.kind IN ('ready','attached','head-moved','ci-red',?1)
                        )
                          AND anchor.kind='ready'
                          AND EXISTS (
                            SELECT 1 FROM merge_event adopted
                             WHERE adopted.workspace=s.workspace AND adopted.slot_no=s.slot_no
                               AND adopted.id>anchor.id AND adopted.detail=s.head_sha
                               AND (adopted.kind='land-renumbered'
                                 OR (adopted.kind='land-adopted' AND (s.state='called' OR EXISTS (
                                   SELECT 1 FROM merge_event blocked
                                    WHERE blocked.workspace=s.workspace AND blocked.slot_no=s.slot_no
                                      AND blocked.id>adopted.id AND blocked.detail=s.head_sha
                                      AND blocked.kind='land-blocked'
                                 ))))
                          )
                     ))
                   ORDER BY (r.sha=s.head_sha) DESC, r.ts DESC, r.id DESC LIMIT 1
                ), -1) <> 0",
        )?;
        let slots = ask
            .query_map([OWNER_REVIEW_REQUIRED], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut demote = conn.prepare(
            "UPDATE merge_slot SET state='preparing', called_ts=NULL, expires_ts=NULL,
                    phase_ts=?1, updated_ts=?1,
                    note='record a clean owner review of this head; daemon PR reviews retired'
              WHERE workspace=?2 AND slot_no=?3",
        )?;
        let mut audit = conn.prepare(
            "INSERT INTO merge_event (workspace, slot_no, ts, kind, detail)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for (workspace, slot_no, state, head, note, base) in &slots {
            let mut reason = if state == "called" {
                format!("called:{base} {head} → preparing: daemon PR reviews retired")
            } else {
                format!("ready: {head} → preparing: daemon PR reviews retired")
            };
            if let Some(note) = note.as_deref().filter(|note| !note.is_empty()) {
                reason.push_str("; previous note: ");
                reason.push_str(note);
            }
            demote.execute(params![now, workspace, slot_no])?;
            audit.execute(params![workspace, slot_no, now, OWNER_REVIEW_REQUIRED, reason])?;
        }
        Ok((archived, slots.len()))
    })?;
    if archived > 0 || demoted > 0 {
        tracing::info!(
            archived,
            demoted,
            "overlordd: reconciled retired PR reviews"
        );
    }
    Ok(())
}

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

    use overlord_db::{MIGRATIONS, SCHEMA_VERSION, migrate, testdb};
    use overlord_testkit::World;
    use rusqlite::Connection;
    use serde_json::json;

    use super::*;
    use crate::jobs::queue::{dead, enqueue};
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

    #[test]
    fn upgrading_supported_schemas_archives_legacy_reviews_and_preserves_history() {
        for predecessor in [145, 152] {
            let world = World::new();
            let path = world.root().join("upgrade.db");
            let previous = Connection::open(&path).unwrap();
            previous.pragma_update(None, "foreign_keys", true).unwrap();
            migrate(&previous, &MIGRATIONS[..predecessor]).unwrap();
            seed_legacy_review_deliveries(&previous);
            drop(previous);

            let db = Db::open(&path, &world.env).unwrap();
            let version = || {
                db.conn()
                    .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
                    .unwrap()
            };
            assert_eq!(version(), SCHEMA_VERSION);
            assert_legacy_reviews_retired(&db);

            // The predecessor's migration boundary accepts the now-newer db without changing its schema.
            migrate(db.conn(), &MIGRATIONS[..predecessor]).unwrap();
            assert_eq!(version(), SCHEMA_VERSION);
            assert_legacy_reviews_retired(&db);
        }
    }

    fn seed_legacy_review_deliveries(conn: &Connection) {
        conn.execute_batch(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
                 INSERT INTO jobs (id, type, payload, enqueued, deliveries, claimed_by, claimed_ts, error) VALUES
                   (11, 'merge.review', '{\"review\":1}', 1, 0, NULL, NULL, NULL),
                   (12, 'merge.review', '{\"review\":2}', 2, 1, 'host-0', 3, 'prior delivery failed'),
                   (13, 'backup.run', '{}', 3, 1, 'host-0', 4, NULL);
                 INSERT INTO jobs_dead (job_id, type, payload, enqueued, dead, error)
                   VALUES (10, 'merge.review', '{\"review\":0}', 0, 1, 'original failure');
                 INSERT INTO crons (workspace, name, schedule, action, created_ts, updated_ts) VALUES
                   ('/w', 'review', '0 1 * * *', 'merge.review', 0, 0),
                   ('/w', 'backup', '0 2 * * *', 'backup.run', 0, 0);
                 INSERT INTO merge_head_reviews
                   (workspace, repo, pr, sha, slot_no, state, due_ts, queued_ts, job_id, started_ts, ended_ts, report)
                   VALUES ('/w', 'acme/a', 1, 'a', 1, 'queued', 1, 1, 11, NULL, NULL, NULL),
                          ('/w', 'acme/a', 1, 'b', 1, 'running', 2, 2, 12, 3, NULL, NULL),
                          ('/w', 'acme/a', 1, 'c', 1, 'waiting', 2, 2, NULL, NULL, NULL, NULL),
                          ('/w', 'acme/a', 1, 'd', 1, 'done', 3, 3, 9, 3, 4, 'old verdict');",
        )
        .unwrap();
    }

    fn assert_legacy_reviews_retired(db: &Db) {
        retire_daemon_reviews(db, T0).unwrap();
        let archived = dead(db, 10).unwrap();
        assert_eq!(
            archived
                .iter()
                .map(|r| (&r["job_id"], &r["payload"], &r["error"]))
                .collect::<Vec<_>>(),
            [
                (
                    &json!("12"),
                    &json!("{\"review\":2}"),
                    &json!("daemon PR reviews retired: prior delivery failed"),
                ),
                (
                    &json!("11"),
                    &json!("{\"review\":1}"),
                    &json!("daemon PR reviews retired"),
                ),
                (
                    &json!("10"),
                    &json!("{\"review\":0}"),
                    &json!("original failure"),
                ),
            ]
        );
        assert_eq!(
            records(
                db,
                "SELECT id || ':' || type || ':' || claimed_by FROM jobs ORDER BY id"
            ),
            ["13:backup.run:host-0"]
        );
        assert_eq!(
            records(db, "SELECT name || ':' || enabled FROM crons ORDER BY name"),
            ["backup:1", "review:0"]
        );
        assert_eq!(
            records(
                db,
                "SELECT sha || ':' || state || ':' || COALESCE(CAST(job_id AS TEXT), '-') || ':'
                        || COALESCE(error, report, '-') FROM merge_head_reviews
                  WHERE ended_ts IS NOT NULL ORDER BY sha"
            ),
            [
                "a:failed:11:daemon PR reviews retired",
                "b:failed:12:daemon PR reviews retired",
                "c:failed:-:daemon PR reviews retired",
                "d:done:9:old verdict",
            ]
        );
        retire_daemon_reviews(db, T0 + 1.0).unwrap();
        assert_eq!(dead(db, 10).unwrap(), archived);
    }

    #[test]
    fn upgrading_after_rollback_reconciles_what_the_old_writer_recreated() {
        let db = testdb();
        retire_daemon_reviews(&db, T0).unwrap();

        // No schema change prevents an old binary from writing again after a rollback.
        db.conn()
            .execute(
                "INSERT INTO jobs (type, payload, enqueued) VALUES ('merge.review', '{\"review\":1}', ?)",
                [T0 + 1.0],
            )
            .unwrap();
        retire_daemon_reviews(&db, T0 + 2.0).unwrap();
        assert_eq!(
            records(&db, "SELECT error FROM jobs_dead"),
            ["daemon PR reviews retired"]
        );
        assert_eq!(records(&db, "SELECT type FROM jobs"), Vec::<String>::new());
    }

    fn records(db: &Db, sql: &str) -> Vec<String> {
        db.conn()
            .prepare(sql)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn restart_requires_owner_review_without_revoking_a_reviewed_call_advanced_by_its_land() {
        let db = testdb();
        db.conn()
            .execute_batch(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 0, 0);
                 WITH tickets(slug) AS (VALUES ('a'), ('b'), ('c'), ('d'), ('e'), ('f'), ('g'), ('h'), ('i'),
                                              ('j'), ('k'), ('l'))
                 INSERT INTO subjects (workspace, slug, title, created_ts)
                   SELECT '/w', slug, slug, 0 FROM tickets;
                 INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, head_sha,
                                         state, ordered_ts, updated_ts, called_ts, expires_ts)
                 VALUES ('/w', 1, 'Acme/A', 'main', 'a', 'Ann', 1, 'a', 'called', 0, 1, 1, 100),
                        ('/w', 2, 'Acme/A', 'main', 'b', 'Ann', 2, 'b', 'ready', 0, 1, NULL, NULL),
                        ('/w', 3, 'Acme/A', 'main', 'c', 'Ann', 3, 'c', 'ready', 0, 1, NULL, NULL),
                        ('/w', 4, 'Acme/A', 'main', 'd', 'Ann', 4, 'd', 'called', 0, 1, 1, 100),
                        ('/w', 5, 'Acme/A', 'main', 'e', 'Ann', 5, 'e', 'ready', 0, 1, NULL, NULL),
                        ('/w', 6, 'Acme/A', 'main', 'f', 'Ann', 6, 'f', 'called', 0, 3, 1, 100),
                        ('/w', 7, 'Acme/A', 'main', 'g', 'Ann', 7, 'g', 'called', 0, 3, 2, 100),
                        ('/w', 8, 'Acme/A', 'main', 'h', 'Ann', 8, 'h', 'ready', 0, 3, NULL, NULL),
                        ('/w', 9, 'Acme/A', 'main', 'i', 'Ann', 9, 'i', 'merged', 0, 3, NULL, NULL),
                        ('/w', 10, 'Acme/A', 'main', 'j', 'Ann', 10, 'j', 'ready', 0, 3, NULL, NULL),
                        ('/w', 11, 'Acme/A', 'main', 'k', 'Ann', 11, 'k', 'called', 0, 4, 4, 100),
                        ('/w', 12, 'Acme/A', 'main', 'l', 'Ann', 12, 'l', 'called', 0, 3, 1, 100);
                 INSERT INTO merge_self_reviews (workspace, repo, pr, sha, tool, findings, summary, session, ts)
                 VALUES ('/w', 'acme/a', 1, 'a', 'omp-review', 0, 'old daemon verdict', 'overlord', 1),
                        ('/w', 'acme/a', 2, 'old-b', 'omp-review', 0, 'different head', 'Ann', 1),
                        ('/w', 'acme/a', 3, 'c', 'ocr', 0, 'earlier owner verdict', 'Ann', 1),
                        ('/w', 'acme/a', 3, 'c', 'ocr', 1, 'newest owner verdict', 'Ann', 1),
                        ('/w', 'acme/a', 3, 'c', 'omp-review', 0, 'daemon must not mask findings', 'overlord', 2),
                        ('/w', 'acme/a', 4, 'd', 'ocr', 0, 'clean exact head', 'Ann', 1),
                        ('/w', 'acme/a', 4, 'd', 'omp-review', 1, 'daemon must not mask clean review', 'overlord', 2),
                        ('/w', 'acme/a', 5, 'e', 'omp-review', 0, 'clean exact head', 'Ann', 1),
                        ('/w', 'acme/a', 6, 'call-f', 'ocr', 0, 'review before the land', 'Ann', 1),
                        ('/w', 'acme/a', 7, 'call-g', 'ocr', 0, 'prior call', 'Ann', 1),
                        ('/w', 'acme/a', 8, 'ready-h', 'ocr', 0, 'review before renumber', 'Ann', 1),
                        ('/w', 'acme/a', 10, 'ready-j', 'ocr', 0, 'review before blocked land', 'Ann', 1),
                        ('/w', 'acme/a', 11, 'ready-k', 'ocr', 0, 'review before recalled land', 'Ann', 1),
                        ('/w', 'acme/a', 12, 'ready-l', 'omp-review', 0, 'daemon reviewed original head', 'overlord', 1);
                 UPDATE merge_slot SET hold_reason='wait for release',
                        ci_override_head='a', ci_override_checks='[\"check\"]', note='old land note' WHERE slot_no=1;
                 INSERT INTO merge_event (workspace, slot_no, ts, kind, detail) VALUES
                   ('/w', 1, 1, 'called', 'a'),
                   ('/w', 2, 1, 'approved', 'b'),
                   ('/w', 2, 1, 'ecluse-labelled', 'b queue'),
                   ('/w', 6, 0, 'ready', 'call-f'),
                   ('/w', 6, 1, 'called', 'call-f'),
                   ('/w', 6, 3, 'land-adopted', 'f'),
                   ('/w', 7, 0, 'ready', 'call-g'),
                   ('/w', 7, 0, 'called', 'call-g'),
                   ('/w', 7, 1, 'land-adopted', 'g'),
                   ('/w', 7, 2, 'head-moved', 'g'),
                   ('/w', 7, 2, 'ready', 'g'),
                   ('/w', 7, 2, 'called', 'g'),
                   ('/w', 8, 1, 'ready', 'ready-h'),
                   ('/w', 8, 3, 'land-renumbered', 'h'),
                   ('/w', 10, 0, 'ready', 'ready-j'),
                   ('/w', 10, 1, 'called', 'ready-j'),
                   ('/w', 10, 2, 'land-adopted', 'j'),
                   ('/w', 10, 3, 'land-blocked', 'j'),
                   ('/w', 11, 0, 'ready', 'ready-k'),
                   ('/w', 11, 1, 'called', 'ready-k'),
                   ('/w', 11, 2, 'land-adopted', 'k'),
                   ('/w', 11, 3, 'land-blocked', 'k'),
                   ('/w', 11, 4, 'called', 'k'),
                   ('/w', 12, 0, 'ready', 'ready-l'),
                   ('/w', 12, 1, 'called', 'ready-l'),
                   ('/w', 12, 3, 'land-adopted', 'l');",
            )
            .unwrap();

        retire_daemon_reviews(&db, T0).unwrap();
        retire_daemon_reviews(&db, T0 + 1.0).unwrap();
        assert_eq!(
            records(
                &db,
                "SELECT slot_no || ':' || state || ':' || COALESCE(CAST(expires_ts AS INTEGER), '-')
                   FROM merge_slot ORDER BY slot_no"
            ),
            [
                "1:preparing:-",
                "2:preparing:-",
                "3:preparing:-",
                "4:called:100",
                "5:ready:-",
                "6:called:100",
                "7:preparing:-",
                "8:ready:-",
                "9:merged:-",
                "10:ready:-",
                "11:called:100",
                "12:preparing:-",
            ]
        );
        assert_eq!(
            records(
                &db,
                "SELECT slot_no || ':' || kind || ':' || detail
                   FROM merge_event WHERE slot_no<=3 ORDER BY slot_no, id"
            ),
            [
                "1:called:a",
                "1:owner-review-required:called:main a → preparing: daemon PR reviews retired; previous note: old land note",
                "2:approved:b",
                "2:ecluse-labelled:b queue",
                "2:owner-review-required:ready: b → preparing: daemon PR reviews retired",
                "3:owner-review-required:ready: c → preparing: daemon PR reviews retired",
            ]
        );
        assert_eq!(
            records(&db, "SELECT CAST(COUNT(*) AS TEXT) FROM merge_self_reviews"),
            ["14"]
        );
        assert_eq!(
            records(
                &db,
                "SELECT state FROM merge_slot WHERE slot_no=1 AND called_ts IS NULL
                  AND hold_reason='wait for release'
                  AND ci_override_head='a' AND ci_override_checks='[\"check\"]'"
            ),
            ["preparing"]
        );
    }
}
