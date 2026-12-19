//! The artifacts table: every document a session published or overlordd filed, one id space (`art-…`) whatever its
//! [`ArtifactKind`]. A lavish artifact is one HTML file lavish serves, owned by its session and ticket, with a life:
//! `open` (its ticket lives), `ended` (the author or the user ended it; it still opens, read-only), `archived` (its
//! ticket closed and `file` is now the one-file export). Every other kind is `open` for good and is only files on the
//! host (`files`, reading order). One `open` row per `(workspace, file)`.

use std::path::{Path, PathBuf};

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, Row, params};

use crate::digest::random_bytes;

/// Where an artifact stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactState {
    Open,
    Ended,
    Archived,
}

impl ArtifactState {
    pub fn as_str(self) -> &'static str {
        match self {
            ArtifactState::Open => "open",
            ArtifactState::Ended => "ended",
            ArtifactState::Archived => "archived",
        }
    }

    pub fn parse(text: &str) -> Option<ArtifactState> {
        match text {
            "open" => Some(ArtifactState::Open),
            "ended" => Some(ArtifactState::Ended),
            "archived" => Some(ArtifactState::Archived),
            _ => None,
        }
    }
}

/// What an artifact is, which decides how the panel draws it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactKind {
    /// A Markdown report, research or plan merged from a repository's `docs/{reports,research,plans}/`.
    Report,
    /// Any other Markdown a session published: a design doc, release notes, a write-up.
    Doc,
    /// A live HTML artifact lavish serves in its sandbox.
    Lavish,
    /// One SVG file.
    Diagram,
    /// One or more pictures: screenshots, mockups.
    Images,
}

impl ArtifactKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ArtifactKind::Report => "report",
            ArtifactKind::Doc => "doc",
            ArtifactKind::Lavish => "lavish",
            ArtifactKind::Diagram => "diagram",
            ArtifactKind::Images => "images",
        }
    }

    pub fn parse(text: &str) -> Option<ArtifactKind> {
        match text {
            "report" => Some(ArtifactKind::Report),
            "doc" => Some(ArtifactKind::Doc),
            "lavish" => Some(ArtifactKind::Lavish),
            "diagram" => Some(ArtifactKind::Diagram),
            "images" => Some(ArtifactKind::Images),
            _ => None,
        }
    }
}

/// One artifact, as its row says.
#[derive(Debug, Clone, PartialEq)]
pub struct Artifact {
    pub workspace: String,
    pub id: String,
    pub kind: ArtifactKind,
    /// The publishing session's name; none for one overlordd filed itself (a merged report).
    pub session: Option<String>,
    /// Its ticket at publish; none for a main session's or overlordd's.
    pub slug: Option<String>,
    /// That ticket's project key at publish.
    pub project: Option<String>,
    /// That ticket's title at publish, kept once the ticket closes.
    pub ticket_title: Option<String>,
    /// Its first file (a lavish artifact's HTML lavish serves): absolute and canonical. One open row per file.
    pub file: PathBuf,
    /// Every file, in reading order, `file` first.
    pub files: Vec<PathBuf>,
    pub title: String,
    /// The key lavish knows a lavish artifact's file by; none for any other kind.
    pub lavish_key: Option<String>,
    /// The pull request a merged report came from, `owner/repo#n`.
    pub pr: Option<String>,
    pub state: ArtifactState,
    pub created_ts: f64,
    pub updated_ts: f64,
    pub ended_ts: Option<f64>,
}

const COLUMNS: &str = "workspace, id, kind, session, slug, project, ticket_title, file, files, title, lavish_key, pr, \
                       state, created_ts, updated_ts, ended_ts";

fn bad(column: usize, what: String) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(column, rusqlite::types::Type::Text, what.into())
}

fn read(r: &Row<'_>) -> rusqlite::Result<Artifact> {
    let kind: String = r.get(2)?;
    let file: String = r.get(7)?;
    let files: String = r.get(8)?;
    let state: String = r.get(12)?;
    let files: Vec<String> =
        serde_json::from_str(&files).map_err(|e| bad(8, format!("an artifact's files: {e}")))?;
    Ok(Artifact {
        workspace: r.get(0)?,
        id: r.get(1)?,
        kind: ArtifactKind::parse(&kind)
            .ok_or_else(|| bad(2, format!("an artifact kind: {kind}")))?,
        session: r.get(3)?,
        slug: r.get(4)?,
        project: r.get(5)?,
        ticket_title: r.get(6)?,
        file: PathBuf::from(file),
        files: files.into_iter().map(PathBuf::from).collect(),
        title: r.get(9)?,
        lavish_key: r.get(10)?,
        pr: r.get(11)?,
        state: ArtifactState::parse(&state)
            .ok_or_else(|| bad(12, format!("an artifact state: {state}")))?,
        created_ts: r.get(13)?,
        updated_ts: r.get(14)?,
        ended_ts: r.get(15)?,
    })
}

/// A fresh id no artifact of `workspace` holds.
pub fn free_id(db: &Db, workspace: &str) -> Result<String, Error> {
    loop {
        let id = new_id()?;
        if get(db, workspace, &id)?.is_none() {
            return Ok(id);
        }
    }
}

/// The project and title of ticket `slug` now, to keep on the row.
fn ticket_of(
    db: &Db,
    workspace: &str,
    slug: Option<&str>,
) -> Result<(Option<String>, Option<String>), Error> {
    let Some(slug) = slug else {
        return Ok((None, None));
    };
    Ok(db
        .conn()
        .query_row(
            "SELECT project, title FROM subjects WHERE workspace=? AND slug=?",
            [workspace, slug],
            |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
        .map_or((None, None), |(project, title)| {
            (project, Some(title).filter(|t| !t.is_empty()))
        }))
}

/// RFC 4648 base32 in lowercase, five bytes to eight characters (a trailing partial group is zero-padded, no `=`).
pub fn base32(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut out = String::with_capacity(bytes.len().div_ceil(5) * 8);
    for group in bytes.chunks(5) {
        let mut word = 0_u64;
        for i in 0..5 {
            word = (word << 8) | u64::from(group.get(i).copied().unwrap_or(0));
        }
        let chars = (group.len() * 8).div_ceil(5);
        for i in 0..chars {
            let index = usize::try_from((word >> (35 - 5 * i)) & 31).unwrap_or(0);
            out.push(char::from(ALPHABET.get(index).copied().unwrap_or(b'a')));
        }
    }
    out
}

/// `art-` and 8 base32 characters (40 random bits).
pub fn new_id() -> Result<String, Error> {
    Ok(format!("art-{}", base32(&random_bytes(5)?)))
}

pub fn get(db: &Db, workspace: &str, id: &str) -> Result<Option<Artifact>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!("SELECT {COLUMNS} FROM artifacts WHERE workspace=? AND id=?"),
            [workspace, id],
            read,
        )
        .optional()?)
}

/// The open artifact `id` that `session` published, in whichever workspace holds it.
pub fn open_of_author(db: &Db, id: &str, session: &str) -> Result<Option<Artifact>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!("SELECT {COLUMNS} FROM artifacts WHERE id=? AND session=? AND state='open'"),
            [id, session],
            read,
        )
        .optional()?)
}

/// The `open` or `ended` row of `file` (an archived one points at its archive, never at the file it came from).
pub fn live_by_file(db: &Db, workspace: &str, file: &Path) -> Result<Option<Artifact>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM artifacts WHERE workspace=? AND file=? AND state IN ('open','ended')"
            ),
            [workspace, &file.to_string_lossy()],
            read,
        )
        .optional()?)
}

/// A workspace's artifacts, newest first, narrowed to one session, one ticket and/or one kind.
pub fn list(
    db: &Db,
    workspace: &str,
    session: Option<&str>,
    slug: Option<&str>,
    kind: Option<ArtifactKind>,
) -> Result<Vec<Artifact>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLUMNS} FROM artifacts
          WHERE workspace=?1 AND (?2 IS NULL OR session=?2) AND (?3 IS NULL OR slug=?3) AND (?4 IS NULL OR kind=?4)
          ORDER BY created_ts DESC, id"
    ))?;
    let rows = stmt
        .query_map(
            params![workspace, session, slug, kind.map(ArtifactKind::as_str)],
            read,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// What filing a document artifact (any kind but lavish) records.
#[derive(Debug, Clone)]
pub struct NewDocument<'a> {
    pub kind: ArtifactKind,
    /// None for one overlordd files itself.
    pub session: Option<&'a str>,
    pub slug: Option<&'a str>,
    /// Absolute and canonical, reading order; the first is the row's `file`.
    pub files: &'a [PathBuf],
    pub title: &'a str,
    pub pr: Option<&'a str>,
}

/// File a document artifact: the open row of its first file again, its title, files and pull request refreshed, else
/// a new row. Refused for the lavish kind (`publish`) and for no file.
pub fn file_document(
    db: &Db,
    workspace: &str,
    new: &NewDocument<'_>,
    now: f64,
) -> Result<(Artifact, Published), Error> {
    file_document_as(db, workspace, new, None, now)
}

/// [`file_document`] with the id a new row takes chosen by the caller (the folder its files were copied into is named
/// by it); an open row of the first file keeps its own id.
pub fn file_document_as(
    db: &Db,
    workspace: &str,
    new: &NewDocument<'_>,
    id: Option<&str>,
    now: f64,
) -> Result<(Artifact, Published), Error> {
    if new.kind == ArtifactKind::Lavish {
        return Err(Error::internal(
            "a lavish artifact is published through lavish",
        ));
    }
    let first = new
        .files
        .first()
        .ok_or_else(|| Error::refused("an artifact needs at least one file"))?;
    let files = serde_json::to_string(
        &new.files
            .iter()
            .map(|f| f.to_string_lossy().into_owned())
            .collect::<Vec<_>>(),
    )
    .map_err(Error::internal)?;
    db.tx(|_| -> Result<(Artifact, Published), Error> {
        let (project, ticket_title) = ticket_of(db, workspace, new.slug)?;
        let how = if let Some(held) = live_by_file(db, workspace, first)? {
            db.conn().execute(
                "UPDATE artifacts SET kind=?, title=?, files=?, pr=?, updated_ts=? WHERE workspace=? AND id=?",
                params![new.kind.as_str(), new.title, files, new.pr, now, workspace, held.id],
            )?;
            (held.id, Published::Unchanged)
        } else {
            {
                let id = match id {
                    Some(id) => id.to_owned(),
                    None => free_id(db, workspace)?,
                };
                db.conn().execute(
                    "INSERT INTO artifacts (workspace, id, kind, session, slug, project, ticket_title, file, files, title,
                                            lavish_key, pr, state, created_ts, updated_ts)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, ?, 'open', ?, ?)",
                    params![
                        workspace,
                        id,
                        new.kind.as_str(),
                        new.session,
                        new.slug,
                        project,
                        ticket_title,
                        first.to_string_lossy(),
                        files,
                        new.title,
                        new.pr,
                        now,
                        now
                    ],
                )?;
                (id, Published::Created)
            }
        };
        let artifact = get(db, workspace, &how.0)?
            .ok_or_else(|| Error::internal(format!("artifact {} disappeared", how.0)))?;
        Ok((artifact, how.1))
    })
}

/// What a publish records.
#[derive(Debug, Clone, Copy)]
pub struct NewArtifact<'a> {
    pub session: &'a str,
    pub slug: Option<&'a str>,
    pub file: &'a Path,
    pub title: &'a str,
    pub lavish_key: &'a str,
}

/// What a publish did to the file's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Published {
    Created,
    /// The file was already `open`: the same artifact, its title and key refreshed, its author kept.
    Unchanged,
    /// The file's artifact had ended: it is `open` again, owned by the republisher.
    Reopened,
}

/// Publish `new.file`: the file's open artifact again, its ended one reopened, else a new row.
pub fn publish(
    db: &Db,
    workspace: &str,
    new: &NewArtifact<'_>,
    now: f64,
) -> Result<(Artifact, Published), Error> {
    db.tx(|_| -> Result<(Artifact, Published), Error> {
        let file = new.file.to_string_lossy().into_owned();
        let how = match live_by_file(db, workspace, new.file)? {
            Some(held) if held.state == ArtifactState::Open => {
                db.conn().execute(
                    "UPDATE artifacts SET title=?, lavish_key=?, updated_ts=? WHERE workspace=? AND id=?",
                    params![new.title, new.lavish_key, now, workspace, held.id],
                )?;
                (held.id, Published::Unchanged)
            }
            Some(held) => {
                db.conn().execute(
                    "UPDATE artifacts SET state='open', ended_ts=NULL, session=?, slug=?, title=?, lavish_key=?, updated_ts=?
                      WHERE workspace=? AND id=?",
                    params![new.session, new.slug, new.title, new.lavish_key, now, workspace, held.id],
                )?;
                (held.id, Published::Reopened)
            }
            None => {
                let id = free_id(db, workspace)?;
                let (project, ticket_title) = ticket_of(db, workspace, new.slug)?;
                let files = serde_json::to_string(&[&file]).map_err(Error::internal)?;
                db.conn().execute(
                    "INSERT INTO artifacts (workspace, id, kind, session, slug, project, ticket_title, file, files, title,
                                            lavish_key, state, created_ts, updated_ts)
                     VALUES (?, ?, 'lavish', ?, ?, ?, ?, ?, ?, ?, ?, 'open', ?, ?)",
                    params![
                        workspace,
                        id,
                        new.session,
                        new.slug,
                        project,
                        ticket_title,
                        file,
                        files,
                        new.title,
                        new.lavish_key,
                        now,
                        now
                    ],
                )?;
                (id, Published::Created)
            }
        };
        let artifact = get(db, workspace, &how.0)?
            .ok_or_else(|| Error::internal(format!("artifact {} disappeared", how.0)))?;
        Ok((artifact, how.1))
    })
}

/// Rewrite an artifact's title (`updated_ts` moves).
pub fn set_title(db: &Db, workspace: &str, id: &str, title: &str, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE artifacts SET title=?, updated_ts=? WHERE workspace=? AND id=?",
        params![title, now, workspace, id],
    )?;
    Ok(())
}

/// Rewrite the key lavish knows the artifact's file by (`updated_ts` moves).
pub fn set_key(db: &Db, workspace: &str, id: &str, key: &str, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE artifacts SET lavish_key=?, updated_ts=? WHERE workspace=? AND id=?",
        params![key, now, workspace, id],
    )?;
    Ok(())
}

/// `open` → `ended`; false when the artifact was not open.
pub fn set_ended(db: &Db, workspace: &str, id: &str, now: f64) -> Result<bool, Error> {
    let changed = db.conn().execute(
        "UPDATE artifacts SET state='ended', ended_ts=?, updated_ts=? WHERE workspace=? AND id=? AND state='open'",
        params![now, now, workspace, id],
    )?;
    Ok(changed > 0)
}

/// `ended` → `archived`: the file is now the archive. False when the artifact was not `ended`.
pub fn set_archived(
    db: &Db,
    workspace: &str,
    id: &str,
    archive: &Path,
    now: f64,
) -> Result<bool, Error> {
    let changed = db.conn().execute(
        "UPDATE artifacts SET state='archived', file=?1, files=json_array(?1), updated_ts=?2
          WHERE workspace=?3 AND id=?4 AND state='ended'",
        params![archive.to_string_lossy(), now, workspace, id],
    )?;
    Ok(changed > 0)
}

/// Every workspace's `ended` or `archived` rows that ended at or before `cutoff`, oldest first: what the daily clean
/// deletes.
pub fn ended_before(db: &Db, cutoff: f64) -> Result<Vec<Artifact>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLUMNS} FROM artifacts WHERE state IN ('ended','archived') AND ended_ts <= ?
          ORDER BY ended_ts, workspace, id"
    ))?;
    let rows = stmt
        .query_map([cutoff], read)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Delete one row; true when it existed.
pub fn delete(db: &Db, workspace: &str, id: &str) -> Result<bool, Error> {
    let changed = db.conn().execute(
        "DELETE FROM artifacts WHERE workspace=? AND id=?",
        params![workspace, id],
    )?;
    Ok(changed > 0)
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use std::path::Path;

    use overlord_db::{Db, testdb};

    use super::*;

    const WS: &str = "/test/w";

    fn db() -> Db {
        let db = testdb();
        db.conn()
            .execute(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES (?, 1, 1)",
                [WS],
            )
            .unwrap();
        db
    }

    fn new<'a>(session: &'a str, file: &'a str, title: &'a str) -> NewArtifact<'a> {
        NewArtifact {
            session,
            slug: Some("t1"),
            file: Path::new(file),
            title,
            lavish_key: "k1",
        }
    }

    #[test]
    fn a_publish_creates_a_row_that_get_and_list_read_back_newest_first() {
        let db = db();
        let (first, how) = publish(&db, WS, &new("Ann", "/w/a/index.html", "A"), 10.0).unwrap();
        assert_eq!(how, Published::Created);
        let (second, _) = publish(&db, WS, &new("Bob", "/w/b/index.html", "B"), 20.0).unwrap();
        let got = get(&db, WS, &first.id).unwrap().unwrap();
        assert_eq!(
            (
                got.session.as_deref(),
                got.slug.as_deref(),
                got.state,
                got.ended_ts
            ),
            (Some("Ann"), Some("t1"), ArtifactState::Open, None)
        );
        assert_eq!(got.file, Path::new("/w/a/index.html"));
        let ids: Vec<String> = list(&db, WS, None, None, None)
            .unwrap()
            .into_iter()
            .map(|a| a.id)
            .collect();
        assert_eq!(ids, [second.id.clone(), first.id.clone()]);
        let ann: Vec<String> = list(&db, WS, Some("Ann"), None, None)
            .unwrap()
            .into_iter()
            .map(|a| a.id)
            .collect();
        assert_eq!(ann, std::slice::from_ref(&first.id));
        assert_eq!(
            list(&db, WS, None, Some("nope"), None).unwrap(),
            Vec::<Artifact>::new()
        );
        assert_eq!(get(&db, WS, "art-zzzzzzzz").unwrap(), None);
        assert_eq!(get(&db, "/other", &first.id).unwrap(), None);
    }

    #[test]
    fn the_same_file_published_again_is_the_same_artifact_and_an_ended_one_reopens() {
        let db = db();
        let (a, _) = publish(&db, WS, &new("Ann", "/w/a/index.html", "Old"), 10.0).unwrap();
        let (again, how) = publish(&db, WS, &new("Bob", "/w/a/index.html", "New"), 20.0).unwrap();
        assert_eq!(
            (again.id.as_str(), how),
            (a.id.as_str(), Published::Unchanged)
        );
        // The author of the open artifact stays; its title follows the file.
        assert_eq!(
            (again.session.as_deref(), again.title.as_str()),
            (Some("Ann"), "New")
        );
        assert!(set_ended(&db, WS, &a.id, 30.0).unwrap());
        assert!(!set_ended(&db, WS, &a.id, 31.0).unwrap());
        let ended = get(&db, WS, &a.id).unwrap().unwrap();
        assert_eq!(
            (ended.state, ended.ended_ts),
            (ArtifactState::Ended, Some(30.0))
        );
        let (back, how) = publish(&db, WS, &new("Cid", "/w/a/index.html", "Back"), 40.0).unwrap();
        assert_eq!(
            (back.id.as_str(), how),
            (a.id.as_str(), Published::Reopened)
        );
        assert_eq!(
            (back.state, back.ended_ts, back.session.as_deref()),
            (ArtifactState::Open, None, Some("Cid"))
        );
        assert_eq!(list(&db, WS, None, None, None).unwrap().len(), 1);
    }

    #[test]
    fn one_open_row_per_file_is_the_databases_rule_too() {
        let db = db();
        publish(&db, WS, &new("Ann", "/w/a/index.html", "A"), 10.0).unwrap();
        let second = db.conn().execute(
            "INSERT INTO artifacts (workspace, id, kind, session, slug, file, files, title, lavish_key, state, created_ts, updated_ts)
             VALUES (?, 'art-aaaaaaaa', 'lavish', 'Bob', NULL, '/w/a/index.html', '[]', 'x', 'k', 'open', 1, 1)",
            [WS],
        );
        assert!(second.is_err());
        db.conn()
            .execute(
                "INSERT INTO artifacts (workspace, id, kind, session, slug, file, files, title, lavish_key, state, created_ts, updated_ts)
                 VALUES (?, 'art-bbbbbbbb', 'lavish', 'Bob', NULL, '/w/a/index.html', '[]', 'x', 'k', 'archived', 1, 1)",
                [WS],
            )
            .unwrap();
    }

    #[test]
    fn set_title_and_set_key_rewrite_one_row_and_touch_its_time() {
        let db = db();
        let (a, _) = publish(&db, WS, &new("Ann", "/w/a/index.html", "A"), 10.0).unwrap();
        set_title(&db, WS, &a.id, "Renamed", 50.0).unwrap();
        set_key(&db, WS, &a.id, "k2", 60.0).unwrap();
        let got = get(&db, WS, &a.id).unwrap().unwrap();
        assert_eq!(
            (
                got.title.as_str(),
                got.lavish_key.as_deref(),
                got.updated_ts
            ),
            ("Renamed", Some("k2"), 60.0)
        );
    }

    #[test]
    fn set_archived_moves_only_an_ended_row_to_its_archive_and_keeps_when_it_ended() {
        let db = db();
        let (a, _) = publish(&db, WS, &new("Ann", "/w/a/index.html", "A"), 10.0).unwrap();
        assert!(
            !set_archived(&db, WS, &a.id, Path::new("/s/artifacts/w/x.html"), 20.0).unwrap(),
            "an open row is not archived"
        );
        assert!(set_ended(&db, WS, &a.id, 30.0).unwrap());
        assert!(set_archived(&db, WS, &a.id, Path::new("/s/artifacts/w/x.html"), 40.0).unwrap());
        let got = get(&db, WS, &a.id).unwrap().unwrap();
        assert_eq!(
            (got.state, got.file.as_path(), got.ended_ts, got.updated_ts),
            (
                ArtifactState::Archived,
                Path::new("/s/artifacts/w/x.html"),
                Some(30.0),
                40.0
            )
        );
        assert!(
            !set_archived(&db, WS, &a.id, Path::new("/s/other.html"), 50.0).unwrap(),
            "an archived row stays where it is"
        );
        // The source path is free again: the same file published anew is a new artifact.
        let (again, how) = publish(&db, WS, &new("Ann", "/w/a/index.html", "A"), 60.0).unwrap();
        assert_eq!(how, Published::Created);
        assert_ne!(again.id, a.id);
    }

    #[test]
    fn ended_before_lists_every_workspaces_ended_and_archived_rows_up_to_the_cutoff_oldest_first() {
        let db = db();
        db.conn()
            .execute(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/test/o', 1, 1)",
                [],
            )
            .unwrap();
        let (a, _) = publish(&db, WS, &new("Ann", "/w/a.html", "A"), 1.0).unwrap();
        let (b, _) = publish(&db, WS, &new("Ann", "/w/b.html", "B"), 1.0).unwrap();
        let (c, _) = publish(&db, WS, &new("Ann", "/w/c.html", "C"), 1.0).unwrap();
        let (d, _) = publish(&db, "/test/o", &new("Bob", "/w/d.html", "D"), 1.0).unwrap();
        let (_open, _) = publish(&db, WS, &new("Ann", "/w/e.html", "E"), 1.0).unwrap();
        set_ended(&db, WS, &a.id, 300.0).unwrap();
        set_ended(&db, WS, &b.id, 100.0).unwrap();
        set_ended(&db, WS, &c.id, 900.0).unwrap();
        set_ended(&db, "/test/o", &d.id, 200.0).unwrap();
        set_archived(&db, WS, &b.id, Path::new("/s/b.html"), 150.0).unwrap();
        let ids: Vec<String> = ended_before(&db, 300.0)
            .unwrap()
            .into_iter()
            .map(|x| x.id)
            .collect();
        assert_eq!(
            ids,
            [b.id.clone(), d.id.clone(), a.id.clone()],
            "the cutoff is inclusive, open and later rows stay out"
        );
        assert_eq!(ended_before(&db, 50.0).unwrap(), Vec::<Artifact>::new());
    }

    #[test]
    fn delete_removes_one_row_of_one_workspace() {
        let db = db();
        let (a, _) = publish(&db, WS, &new("Ann", "/w/a.html", "A"), 1.0).unwrap();
        assert!(!delete(&db, "/test/o", &a.id).unwrap());
        assert!(delete(&db, WS, &a.id).unwrap());
        assert!(!delete(&db, WS, &a.id).unwrap());
        assert_eq!(get(&db, WS, &a.id).unwrap(), None);
    }
}
