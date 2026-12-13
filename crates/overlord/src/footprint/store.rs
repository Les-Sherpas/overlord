//! The footprint analysis's two tables (step 1, `overlord-db/schema.sql`): `footprint_repos`, one row per
//! repository (the main checkout's root), and `footprint_commands`, its ranked commands. A repository's ranks are
//! replaced whole by a successful analysis and kept through later failures. Timestamps are epoch seconds.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

use crate::processes::load::{Load, Ranked};

/// A repository is checked again (a git listing; the model only when its files moved) once its check is this old.
pub const RECHECK_SECONDS: f64 = 600.0;

/// How many failed analyses at one fingerprint before the repository is left alone until its files move
///.
pub const MAX_ATTEMPTS: i64 = 3;

/// A ranked command as an analysis stores it: its rank and the blob of the file that defines it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RankedRow {
    pub ranked: Ranked,
    pub file_blob: String,
}

/// An analysis's outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepoStatus {
    /// None finished yet.
    None,
    Ready,
    Failed,
}

/// One repository's analysis.
#[derive(Debug, Clone, PartialEq)]
pub struct RepoRow {
    /// The last successful analysis's; kept across failures.
    pub fingerprint: String,
    pub status: RepoStatus,
    pub error: String,
    /// The fingerprint the failed attempts were at.
    pub tried: String,
    pub attempts: i64,
    pub checked_ts: Option<f64>,
}

/// `repo`'s analysis, or `None` before its first.
pub fn repo_row(db: &Db, repo: &str) -> Result<Option<RepoRow>, Error> {
    let row = db
        .conn()
        .query_row(
            "SELECT fingerprint, status, error, tried, attempts, checked_ts FROM footprint_repos WHERE repo=?",
            [repo],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, Option<f64>>(5)?,
                ))
            },
        )
        .optional()?;
    let Some((fingerprint, status, error, tried, attempts, checked_ts)) = row else {
        return Ok(None);
    };
    let status = match status.as_str() {
        "" => RepoStatus::None,
        "ready" => RepoStatus::Ready,
        "failed" => RepoStatus::Failed,
        other => {
            return Err(Error::internal(format!(
                "footprint_repos {repo}: status {other:?}"
            )));
        }
    };
    Ok(Some(RepoRow {
        fingerprint,
        status,
        error,
        tried,
        attempts,
        checked_ts,
    }))
}

/// Whether `repo` is due a check: never checked, or its last check is [`RECHECK_SECONDS`] old.
pub fn due(row: Option<&RepoRow>, now: f64) -> bool {
    row.and_then(|r| r.checked_ts)
        .is_none_or(|checked| now - checked >= RECHECK_SECONDS)
}

/// Whether the analysis at `fp` failed [`MAX_ATTEMPTS`] times: it is left alone until the files move.
pub fn capped(row: Option<&RepoRow>, fp: &str) -> bool {
    row.is_some_and(|r| {
        r.status == RepoStatus::Failed && r.tried == fp && r.attempts >= MAX_ATTEMPTS
    })
}

/// `repo`'s ranked commands, heaviest first, then by file and name; a row with an unknown load is skipped.
pub fn ranked_of(db: &Db, repo: &str) -> Result<Vec<Ranked>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT file, name, load, why FROM footprint_commands WHERE repo=? ORDER BY file, name",
    )?;
    let rows = stmt
        .query_map([repo], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut out: Vec<Ranked> = rows
        .into_iter()
        .filter_map(|(file, name, load, why)| {
            Load::parse(&load).map(|load| Ranked {
                name,
                load,
                why,
                file,
            })
        })
        .collect();
    // A stable sort: equal loads keep the query's file, name order.
    out.sort_by_key(|r| std::cmp::Reverse(r.load));
    Ok(out)
}

fn replace_commands(
    conn: &rusqlite::Connection,
    repo: &str,
    commands: &[RankedRow],
) -> Result<(), Error> {
    conn.execute("DELETE FROM footprint_commands WHERE repo=?", [repo])?;
    for c in commands {
        conn.execute(
            "INSERT OR REPLACE INTO footprint_commands (repo, file, name, file_blob, load, why)
             VALUES (?, ?, ?, ?, ?, ?)",
            params![
                repo,
                c.ranked.file,
                c.ranked.name,
                c.file_blob,
                c.ranked.load.as_str(),
                c.ranked.why
            ],
        )?;
    }
    Ok(())
}

/// A successful analysis at `fp`. `commands` replaces the stored ranks; `None` keeps them (the fingerprint did not
/// move) and only stamps the check.
pub fn record_ready(
    db: &Db,
    repo: &str,
    fp: &str,
    model: &str,
    commands: Option<&[RankedRow]>,
    now: f64,
) -> Result<(), Error> {
    db.tx(|conn| -> Result<(), Error> {
        let Some(commands) = commands else {
            conn.execute(
                "INSERT INTO footprint_repos (repo, fingerprint, status, checked_ts) VALUES (?, ?, 'ready', ?)
                 ON CONFLICT(repo) DO UPDATE SET fingerprint=excluded.fingerprint, status='ready', error='', tried='',
                   attempts=0, checked_ts=excluded.checked_ts",
                params![repo, fp, now],
            )?;
            return Ok(());
        };
        replace_commands(conn, repo, commands)?;
        conn.execute(
            "INSERT INTO footprint_repos (repo, fingerprint, status, model, analyzed_ts, checked_ts)
             VALUES (?, ?, 'ready', ?, ?, ?)
             ON CONFLICT(repo) DO UPDATE SET fingerprint=excluded.fingerprint, status='ready', error='', tried='',
               attempts=0, model=excluded.model, analyzed_ts=excluded.analyzed_ts, checked_ts=excluded.checked_ts",
            params![repo, fp, model, now, now],
        )?;
        Ok(())
    })
}

/// A failed analysis at `fp` (`""` when the listing itself failed): one more attempt when the last one failed at the
/// same fingerprint, else the first. The last good fingerprint and ranks stay. Returns the attempt count.
pub fn record_failed(db: &Db, repo: &str, fp: &str, error: &str, now: f64) -> Result<i64, Error> {
    db.tx(|conn| -> Result<i64, Error> {
        let prior = repo_row(db, repo)?;
        let attempts = match prior {
            Some(p) if p.status == RepoStatus::Failed && p.tried == fp => p.attempts + 1,
            _ => 1,
        };
        conn.execute(
            "INSERT INTO footprint_repos (repo, status, error, tried, attempts, checked_ts)
             VALUES (?, 'failed', ?, ?, ?, ?)
             ON CONFLICT(repo) DO UPDATE SET status='failed', error=excluded.error, tried=excluded.tried,
               attempts=excluded.attempts, checked_ts=excluded.checked_ts",
            params![repo, error, fp, attempts, now],
        )?;
        Ok(attempts)
    })
}

/// Stamp `repo`'s check without changing its outcome: a capped repository whose files did not move.
pub fn record_checked(db: &Db, repo: &str, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE footprint_repos SET checked_ts=? WHERE repo=?",
        params![now, repo],
    )?;
    Ok(())
}

/// Another repository ready at fingerprint `fp` (another checkout of the same files), or `None`.
pub fn ready_with(db: &Db, fp: &str, except: &str) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT repo FROM footprint_repos WHERE fingerprint=? AND status='ready' AND repo<>?
             ORDER BY repo LIMIT 1",
            [fp, except],
            |r| r.get(0),
        )
        .optional()?)
}

/// `to` ready at `fp` with `from`'s ranks and model, so the same files are never sent to the model twice.
pub fn copy_ranks(db: &Db, from: &str, to: &str, fp: &str, now: f64) -> Result<(), Error> {
    db.tx(|conn| -> Result<(), Error> {
        conn.execute("DELETE FROM footprint_commands WHERE repo=?", [to])?;
        conn.execute(
            "INSERT INTO footprint_commands (repo, file, name, file_blob, load, why)
             SELECT ?, file, name, file_blob, load, why FROM footprint_commands WHERE repo=?",
            [to, from],
        )?;
        let model: String = conn
            .query_row(
                "SELECT model FROM footprint_repos WHERE repo=?",
                [from],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or_default();
        conn.execute(
            "INSERT INTO footprint_repos (repo, fingerprint, status, model, analyzed_ts, checked_ts)
             VALUES (?, ?, 'ready', ?, ?, ?)
             ON CONFLICT(repo) DO UPDATE SET fingerprint=excluded.fingerprint, status='ready', error='', tried='',
               attempts=0, model=excluded.model, analyzed_ts=excluded.analyzed_ts, checked_ts=excluded.checked_ts",
            params![to, fp, model, now, now],
        )?;
        Ok(())
    })
}

#[cfg(test)]
pub(crate) mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use overlord_db::testdb;

    use super::{
        RECHECK_SECONDS, RankedRow, RepoStatus, capped, copy_ranks, due, ranked_of, ready_with,
        record_checked, record_failed, record_ready, repo_row,
    };
    use crate::processes::load::{Load, Ranked};

    const T0: f64 = 1_800_000_000.0;

    pub(crate) fn row(name: &str, load: Load, file: &str, why: &str) -> RankedRow {
        RankedRow {
            ranked: Ranked {
                name: name.into(),
                load,
                why: why.into(),
                file: file.into(),
            },
            file_blob: "b".into(),
        }
    }

    fn just(name: &str, load: Load) -> RankedRow {
        row(name, load, "justfile", &format!("{name} why"))
    }

    fn names(db: &overlord_db::Db, repo: &str) -> Vec<String> {
        ranked_of(db, repo)
            .unwrap()
            .into_iter()
            .map(|r| r.name)
            .collect()
    }

    #[test]
    fn ranked_of_is_heaviest_first_then_by_file_and_name_skipping_an_unknown_load() {
        let db = testdb();
        record_ready(
            &db,
            "/r",
            "fp",
            "m",
            Some(&[
                just("fmt", Load::Light),
                just("build", Load::Heavy),
                row("test", Load::Heavy, "a/package.json", "test why"),
            ]),
            T0,
        )
        .unwrap();
        db.conn()
            .execute(
                "INSERT INTO footprint_commands (repo, file, name, file_blob, load, why) VALUES ('/r', 'x', 'odd', 'b', 'bogus', 'w')",
                [],
            )
            .unwrap();
        let got: Vec<String> = ranked_of(&db, "/r")
            .unwrap()
            .iter()
            .map(|r| format!("{}:{}:{:?}", r.file, r.name, r.load))
            .collect();
        assert_eq!(
            got,
            [
                "a/package.json:test:Heavy",
                "justfile:build:Heavy",
                "justfile:fmt:Light"
            ]
        );
        assert_eq!(ranked_of(&db, "/other").unwrap(), []);
    }

    #[test]
    fn replaces_the_ranks_on_a_new_analysis_keeps_them_on_an_unchanged_one() {
        let db = testdb();
        record_ready(
            &db,
            "/r",
            "fp1",
            "m",
            Some(&[just("build", Load::Heavy)]),
            T0,
        )
        .unwrap();
        record_ready(&db, "/r", "fp1", "m", None, T0 + 1.0).unwrap();
        assert_eq!(names(&db, "/r"), ["build"]);
        assert_eq!(
            repo_row(&db, "/r").unwrap().unwrap().checked_ts,
            Some(T0 + 1.0)
        );
        record_ready(
            &db,
            "/r",
            "fp2",
            "m",
            Some(&[just("test", Load::Medium)]),
            T0 + 2.0,
        )
        .unwrap();
        assert_eq!(names(&db, "/r"), ["test"]);
    }

    #[test]
    fn failures_count_per_fingerprint_and_keep_the_last_good_analysis() {
        let db = testdb();
        record_ready(
            &db,
            "/r",
            "fp1",
            "m",
            Some(&[just("build", Load::Heavy)]),
            T0,
        )
        .unwrap();
        assert_eq!(
            record_failed(&db, "/r", "fp2", "boom", T0 + 1.0).unwrap(),
            1
        );
        assert_eq!(
            record_failed(&db, "/r", "fp2", "boom", T0 + 2.0).unwrap(),
            2
        );
        assert!(!capped(repo_row(&db, "/r").unwrap().as_ref(), "fp2"));
        assert_eq!(
            record_failed(&db, "/r", "fp2", "no key", T0 + 3.0).unwrap(),
            3
        );
        let stored = repo_row(&db, "/r").unwrap().unwrap();
        assert_eq!(
            (
                stored.attempts,
                stored.error.as_str(),
                stored.fingerprint.as_str(),
                stored.status
            ),
            (3, "no key", "fp1", RepoStatus::Failed)
        );
        assert!(capped(Some(&stored), "fp2"));
        assert!(!capped(Some(&stored), "fp3"));
        assert_eq!(names(&db, "/r"), ["build"]);
        // Files that moved again start a fresh count.
        assert_eq!(
            record_failed(&db, "/r", "fp3", "boom", T0 + 4.0).unwrap(),
            1
        );
    }

    #[test]
    fn failures_are_cleared_by_a_success() {
        let db = testdb();
        record_failed(&db, "/r", "fp", "boom", T0).unwrap();
        record_ready(&db, "/r", "fp", "m", Some(&[]), T0 + 1.0).unwrap();
        let stored = repo_row(&db, "/r").unwrap().unwrap();
        assert_eq!(
            (
                stored.attempts,
                stored.error.as_str(),
                stored.status,
                stored.tried.as_str()
            ),
            (0, "", RepoStatus::Ready, "")
        );
        assert_eq!(record_failed(&db, "/r", "fp", "boom", T0 + 2.0).unwrap(), 1);
    }

    #[test]
    fn due_before_the_first_check_and_once_the_last_one_is_old() {
        let db = testdb();
        let row = |db: &overlord_db::Db| repo_row(db, "/r").unwrap();
        assert!(due(row(&db).as_ref(), T0));
        record_failed(&db, "/r", "", "not a repo", T0).unwrap();
        assert!(!due(row(&db).as_ref(), T0 + RECHECK_SECONDS - 1.0));
        assert!(due(row(&db).as_ref(), T0 + RECHECK_SECONDS));
        record_checked(&db, "/r", T0 + RECHECK_SECONDS).unwrap();
        assert!(!due(row(&db).as_ref(), T0 + RECHECK_SECONDS + 1.0));
    }

    #[test]
    fn copy_ranks_gives_another_checkout_of_the_same_files_the_same_ranks() {
        let db = testdb();
        record_ready(
            &db,
            "/a",
            "fp",
            "haiku",
            Some(&[just("build", Load::Heavy)]),
            T0,
        )
        .unwrap();
        record_failed(&db, "/b", "fp", "boom", T0).unwrap();
        assert_eq!(ready_with(&db, "fp", "/b").unwrap().as_deref(), Some("/a"));
        assert_eq!(ready_with(&db, "fp", "/a").unwrap(), None);
        assert_eq!(ready_with(&db, "other", "/b").unwrap(), None);
        copy_ranks(&db, "/a", "/b", "fp", T0 + 1.0).unwrap();
        assert_eq!(ranked_of(&db, "/b").unwrap(), ranked_of(&db, "/a").unwrap());
        let b = repo_row(&db, "/b").unwrap().unwrap();
        assert_eq!(
            (b.attempts, b.fingerprint.as_str(), b.status),
            (0, "fp", RepoStatus::Ready)
        );
    }
}
