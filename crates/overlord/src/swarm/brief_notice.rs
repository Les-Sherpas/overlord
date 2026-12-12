//! A rewritten brief wakes nobody. The change waits as a notice (`brief_notices`, one
//! row per session): the next dispatch, or the supervisor's next `[pass]`, carries `Re-read your brief: overlord brief`
//! ahead of its work, which is when the rules matter. The row keeps the rule map the session last read, so a rewrite
//! back to it drops the notice, and a notice names the rules that changed.

use std::path::Path;

use overlord_core::Error;
use overlord_core::state::iso;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;

use crate::swarm::rules::{RuleDiff, RuleMap, diff_rules, rule_map, untagged};

/// The two files a session reads: its brief, and a role session's procedure (none under the light ticket model, kept for
/// the notice's shape).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BriefFiles {
    pub brief: String,
    pub profile: Option<String>,
}

/// What it read before: either may be gone (a session with no brief yet).
#[derive(Debug, Clone, Copy, Default)]
pub struct PreviousFiles<'a> {
    pub brief: Option<&'a str>,
    pub profile: Option<&'a str>,
}

/// The `changed` of a notice that replaces the whole brief: a pre-id brief, or one whose previous file is gone.
const WHOLE: &str = "\"*\"";

#[derive(Debug)]
struct NoticeRow {
    profile: Option<String>,
    read_rules: Option<String>,
    changed: String,
    version: i64,
    changed_ts: f64,
}

fn notice_row(db: &Db, key: &str, session: &str) -> Result<Option<NoticeRow>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT profile, read_rules, changed, version, changed_ts FROM brief_notices WHERE workspace=? AND session=?",
            [key, session],
            |r| {
                Ok(NoticeRow {
                    profile: r.get(0)?,
                    read_rules: r.get(1)?,
                    changed: r.get(2)?,
                    version: r.get(3)?,
                    changed_ts: r.get(4)?,
                })
            },
        )
        .optional()?)
}

/// The workspace's brief version: bumped by a rebrief that changes at least one session's rules.
pub fn brief_version(db: &Db, key: &str) -> Result<i64, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT brief_version FROM workspaces WHERE key=?",
            [key],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
        .unwrap_or(1))
}

/// Bump the workspace's brief version by one and answer it.
pub fn bump_brief_version(db: &Db, key: &str) -> Result<i64, Error> {
    db.conn().execute(
        "UPDATE workspaces SET brief_version = brief_version + 1 WHERE key=?",
        [key],
    )?;
    brief_version(db, key)
}

/// The file's text, or `None` when it is not there.
pub fn content_of(path: Option<&str>) -> Result<Option<String>, Error> {
    let Some(path) = path else { return Ok(None) };
    match std::fs::read_to_string(Path::new(path)) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// The rules of a brief and a role file as one map, each frame under its own id; `None` when neither is there.
pub fn map_of(brief: Option<&str>, profile: Option<&str>) -> Result<Option<RuleMap>, Error> {
    let mut out = RuleMap::new();
    let mut any = false;
    for (text, frame) in [(brief, "brief"), (profile, "role")] {
        if let Some(text) = text {
            out.extend(rule_map(text, frame)?);
            any = true;
        }
    }
    Ok(any.then_some(out))
}

/// The map a row says the session read; `None` for a row from before rule ids.
fn read_of(json: Option<&str>) -> Result<Option<RuleMap>, Error> {
    json.map(|j| {
        serde_json::from_str::<RuleMap>(j)
            .map_err(|e| Error::internal(format!("brief_notices.read_rules: {e}")))
    })
    .transpose()
}

/// Rewrite `agent`'s brief through `write` and record what it now owes: the whole text, or the rules that changed.
pub fn rewrite_noticed(
    db: &Db,
    key: &str,
    session: &str,
    previous: PreviousFiles<'_>,
    write: impl FnOnce() -> Result<BriefFiles, Error>,
    now: f64,
) -> Result<BriefFiles, Error> {
    let row = notice_row(db, key, session)?;
    let read = match &row {
        None => map_of(
            content_of(previous.brief)?.as_deref(),
            content_of(previous.profile)?.as_deref(),
        )?,
        Some(row) => read_of(row.read_rules.as_deref())?,
    };
    let files = write()?;
    let after = map_of(
        content_of(Some(&files.brief))?.as_deref(),
        content_of(files.profile.as_deref())?.as_deref(),
    )?;
    let version = brief_version(db, key)?;
    let changed = match (&read, &after) {
        (Some(read), Some(after)) if untagged(read) == untagged(after) => {
            let diff = diff_rules(read, after);
            if diff.is_empty() {
                None
            } else {
                Some(serde_json::to_string(&diff).map_err(Error::internal)?)
            }
        }
        // A brief from before rule ids against one that carries them, or a file gone: nothing to diff id by id.
        _ => Some(WHOLE.to_owned()),
    };
    let Some(changed) = changed else {
        notice_delivered(db, key, session, None)?;
        return Ok(files);
    };
    let read_rules = read
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(Error::internal)?;
    db.conn().execute(
        "INSERT INTO brief_notices (workspace, session, brief, profile, read_rules, changed, version, changed_ts)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (workspace, session) DO UPDATE SET
           brief=excluded.brief, profile=excluded.profile, changed=excluded.changed,
           version=excluded.version, changed_ts=excluded.changed_ts",
        rusqlite::params![
            key,
            session,
            files.brief,
            files.profile,
            read_rules,
            changed,
            version,
            now
        ],
    )?;
    Ok(files)
}

/// A re-read a session owes: the line its next mail opens with, and which rewrite it announces.
#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub text: String,
    pub changed: f64,
}

/// `ids` as a backticked list.
fn quoted(ids: &[String]) -> String {
    ids.iter()
        .map(|id| format!("`{id}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The line a notice prints: where to re-read it, its version, and the rules that changed. The brief is read with
/// `overlord brief`, never by path: the session may not share overlordd's disk.
fn notice_text(row: &NoticeRow) -> Result<String, Error> {
    let files = row.profile.as_ref().map_or_else(
        || "your brief: `overlord brief`".to_owned(),
        |profile| format!("your brief (`overlord brief`) and @{profile}"),
    );
    let head = format!(
        "Re-read {files} (brief v{}, changed {})",
        row.version,
        iso(Some(row.changed_ts)).unwrap_or_default()
    );
    if row.changed == WHOLE {
        return Ok(format!(
            "{head}: it replaces the brief you read. Follow it from now on."
        ));
    }
    let diff: RuleDiff = serde_json::from_str(&row.changed)
        .map_err(|e| Error::internal(format!("brief_notices.changed: {e}")))?;
    let mut parts = Vec::new();
    if !diff.changed.is_empty() {
        parts.push(format!("changed: {}", quoted(&diff.changed)));
    }
    if !diff.added.is_empty() {
        parts.push(format!("new: {}", quoted(&diff.added)));
    }
    if !diff.removed.is_empty() {
        parts.push(format!("removed: {}", quoted(&diff.removed)));
    }
    Ok(format!(
        "{head}: {} since you last read it. Follow it from now on.",
        parts.join("; ")
    ))
}

/// The re-read `agent` owes, which a dispatch or a wake mail opens with; `None` when it owes none.
pub fn brief_notice(db: &Db, key: &str, session: &str) -> Result<Option<Notice>, Error> {
    notice_row(db, key, session)?
        .map(|row| {
            Ok(Notice {
                text: notice_text(&row)?,
                changed: row.changed_ts,
            })
        })
        .transpose()
}

/// The session was handed its current brief, so it owes nothing. With `sent`, the notice a mail carried: only that one
/// is cleared, so a rewrite that landed while the mail was out still waits for the next one. Without, the agent started
/// on the brief file itself, which is the newest.
pub fn notice_delivered(
    db: &Db,
    key: &str,
    session: &str,
    sent: Option<&Notice>,
) -> Result<(), Error> {
    match sent {
        None => db.conn().execute(
            "DELETE FROM brief_notices WHERE workspace=? AND session=?",
            [key, session],
        )?,
        Some(n) => db.conn().execute(
            "DELETE FROM brief_notices WHERE workspace=? AND session=? AND changed_ts=?",
            rusqlite::params![key, session, n.changed],
        )?,
    };
    Ok(())
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {

    use std::path::PathBuf;

    use overlord_db::{Db, testdb};

    use super::{BriefFiles, PreviousFiles, brief_notice, notice_delivered, rewrite_noticed};
    use crate::store::workspaces::{WorkspaceFields, init_workspace};

    const KEY: &str = "/test/notice";
    const T0: f64 = 1_800_000_000.0;

    /// Two rules, `a` and `b`, with the version line a real brief carries first.
    fn brief(a: &str, b: &str, version: i64) -> String {
        format!(
            "Brief v{version}: each <rule id=\"…\"> block below is one rule, and a re-read notice names the blocks that changed.\n\n<rule id=\"a\">\n{a}\n</rule>\n\n<rule id=\"b\">\n{b}\n</rule>\n"
        )
    }

    struct World {
        db: Db,
        brief: PathBuf,
        profile: PathBuf,
        _dir: tempfile::TempDir,
    }

    fn world(read: Option<(&str, Option<&str>)>) -> World {
        let db = testdb();
        init_workspace(
            &db,
            KEY,
            "Lead",
            T0,
            &WorkspaceFields {
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let brief = dir.path().join("ann.md");
        let profile = dir.path().join("ann.role.md");
        if let Some((b, r)) = read {
            std::fs::write(&brief, b).unwrap();
            if let Some(r) = r {
                std::fs::write(&profile, r).unwrap();
            }
        }
        World {
            db,
            brief,
            profile,
            _dir: dir,
        }
    }

    /// Write both files and let the notice module compare them with what was there. `role`: `None` for no role file
    /// at all, `Some(text)` to write one.
    fn rewrite(w: &World, next: &str, profile: Option<&str>, now: f64) {
        let brief = w.brief.to_str().unwrap();
        let profile_path = w.profile.to_str().unwrap();
        rewrite_noticed(
            &w.db,
            KEY,
            "Ann",
            PreviousFiles {
                brief: Some(brief),
                profile: profile.map(|_| profile_path),
            },
            || {
                std::fs::write(&w.brief, next)?;
                if let Some(r) = profile {
                    std::fs::write(&w.profile, r)?;
                }
                Ok(BriefFiles {
                    brief: brief.to_owned(),
                    profile: profile.map(|_| profile_path.to_owned()),
                })
            },
            now,
        )
        .unwrap();
    }

    fn text(w: &World) -> String {
        brief_notice(&w.db, KEY, "Ann").unwrap().unwrap().text
    }

    #[test]
    fn name_the_rule_that_changed_and_nothing_when_unchanged() {
        let w = world(Some((&brief("A", "B", 1), None)));
        rewrite(&w, &brief("A", "B", 1), None, T0);
        assert!(brief_notice(&w.db, KEY, "Ann").unwrap().is_none());
        rewrite(&w, &brief("A", "B2", 1), None, T0);
        let t = text(&w);
        assert!(t.contains("`b`"));
        assert!(!t.contains("`a`"));
        assert!(t.starts_with("Re-read your brief: `overlord brief` (brief v1, changed "));
        assert!(t.ends_with(
            "changed 2027-01-15T08:00:00Z): changed: `b` since you last read it. Follow it from now on."
        ));
    }

    #[test]
    fn drop_when_a_later_rewrite_goes_back() {
        let w = world(Some((&brief("A", "B", 1), None)));
        rewrite(&w, &brief("A", "B2", 1), None, T0);
        rewrite(&w, &brief("A", "B3", 1), None, T0);
        assert!(brief_notice(&w.db, KEY, "Ann").unwrap().is_some());
        rewrite(&w, &brief("A", "B", 1), None, T0);
        assert!(brief_notice(&w.db, KEY, "Ann").unwrap().is_none());
    }

    #[test]
    fn keep_a_newer_notice_while_the_older_mail_was_out() {
        let w = world(Some((&brief("A", "B", 1), None)));
        rewrite(&w, &brief("A", "B2", 1), None, T0);
        let carried = brief_notice(&w.db, KEY, "Ann").unwrap();
        rewrite(&w, &brief("A", "B3", 1), None, T0 + 60.0);
        notice_delivered(&w.db, KEY, "Ann", carried.as_ref()).unwrap();
        let n = brief_notice(&w.db, KEY, "Ann").unwrap().unwrap();
        assert!((n.changed - (T0 + 60.0)).abs() < f64::EPSILON);
        assert!(n.text.contains("`b`"));
    }

    #[test]
    fn point_at_the_role_file_too() {
        let profile = "<rule id=\"builder.designing\">\nDesign it.\n</rule>";
        let w = world(Some((&brief("A", "B", 1), Some(profile))));
        rewrite(
            &w,
            &brief("A", "B", 1),
            Some("<rule id=\"builder.designing\">\nDesign it well.\n</rule>"),
            T0,
        );
        let t = text(&w);
        assert!(t.contains(&format!(
            "your brief (`overlord brief`) and @{}",
            w.profile.display()
        )));
        assert!(t.contains("`builder.designing`"));
    }

    #[test]
    fn notice_a_frame_change_outside_the_rules() {
        let profile = "<rule id=\"builder.designing\">\nDesign it.\n</rule>";
        let w = world(Some((
            &format!("{}Frame one.\n", brief("A", "B", 1)),
            Some(profile),
        )));
        rewrite(
            &w,
            &format!("{}Frame two.\n", brief("A", "B", 1)),
            Some(profile),
            T0,
        );
        let t = text(&w);
        assert!(t.contains("`brief`"));
        assert!(!t.contains("`builder.designing`"));
    }

    #[test]
    fn replace_the_whole_brief_when_the_previous_file_is_gone() {
        let w = world(None);
        rewrite(&w, &brief("A", "B", 1), None, T0);
        assert!(text(&w).contains("it replaces the brief you read"));
    }

    #[test]
    fn replace_the_whole_brief_for_a_row_from_before_rule_ids() {
        let w = world(Some((&brief("A", "B", 1), None)));
        w.db.conn()
            .execute(
                "INSERT INTO brief_notices (workspace, session, brief, profile, read_rules, changed, version, changed_ts)
                 VALUES (?, 'Ann', ?, NULL, NULL, '\"*\"', 1, ?)",
                rusqlite::params![KEY, w.brief.to_str().unwrap(), T0],
            )
            .unwrap();
        assert!(text(&w).contains("it replaces the brief you read"));
    }

    #[test]
    fn owe_nothing_for_a_version_bump_alone() {
        let w = world(Some((&brief("A", "B", 1), None)));
        rewrite(&w, &brief("A", "B", 2), None, T0);
        assert!(brief_notice(&w.db, KEY, "Ann").unwrap().is_none());
    }
}
