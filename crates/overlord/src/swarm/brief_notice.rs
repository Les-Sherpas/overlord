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

/// The `changed` of a notice that replaces the whole brief: a pre-id brief, or one whose previous file is gone.
const WHOLE: &str = "\"*\"";

#[derive(Debug)]
struct NoticeRow {
    /// The role file a row from an older release names next to the brief; none on rows written now.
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

/// The rules of a brief as a map, its frame under the id `brief`; `None` when there is no brief.
pub fn map_of(brief: Option<&str>) -> Result<Option<RuleMap>, Error> {
    brief.map(|text| rule_map(text, "brief")).transpose()
}

/// The map a row says the session read; `None` for a row from before rule ids.
fn read_of(json: Option<&str>) -> Result<Option<RuleMap>, Error> {
    json.map(|j| {
        serde_json::from_str::<RuleMap>(j)
            .map_err(|e| Error::internal(format!("brief_notices.read_rules: {e}")))
    })
    .transpose()
}

/// Rewrite `agent`'s brief through `write`, which answers the path of the brief it wrote, and record what it now owes:
/// the whole text, or the rules that changed. `previous`: the path of the brief it read before, none or gone for a
/// session with no brief yet. The path written.
pub fn rewrite_noticed(
    db: &Db,
    key: &str,
    session: &str,
    previous: Option<&str>,
    write: impl FnOnce() -> Result<String, Error>,
    now: f64,
) -> Result<String, Error> {
    let row = notice_row(db, key, session)?;
    let read = match &row {
        None => map_of(content_of(previous)?.as_deref())?,
        Some(row) => read_of(row.read_rules.as_deref())?,
    };
    let brief = write()?;
    let after = map_of(content_of(Some(&brief))?.as_deref())?;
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
        return Ok(brief);
    };
    let read_rules = read
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(Error::internal)?;
    db.conn().execute(
        "INSERT INTO brief_notices (workspace, session, brief, profile, read_rules, changed, version, changed_ts)
         VALUES (?, ?, ?, NULL, ?, ?, ?, ?)
         ON CONFLICT (workspace, session) DO UPDATE SET
           brief=excluded.brief, profile=excluded.profile, changed=excluded.changed,
           version=excluded.version, changed_ts=excluded.changed_ts",
        rusqlite::params![key, session, brief, read_rules, changed, version, now],
    )?;
    Ok(brief)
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

    use super::{brief_notice, notice_delivered, rewrite_noticed};
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use crate::swarm::rules::RuleDiff;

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
        _dir: tempfile::TempDir,
    }

    fn world(read: Option<&str>) -> World {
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
        if let Some(b) = read {
            std::fs::write(&brief, b).unwrap();
        }
        World {
            db,
            brief,
            _dir: dir,
        }
    }

    /// Write the brief and let the notice module compare it with what was there.
    fn rewrite(w: &World, next: &str, now: f64) {
        let brief = w.brief.to_str().unwrap();
        rewrite_noticed(
            &w.db,
            KEY,
            "Ann",
            Some(brief),
            || {
                std::fs::write(&w.brief, next)?;
                Ok(brief.to_owned())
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
        let w = world(Some(&*brief("A", "B", 1)));
        rewrite(&w, &brief("A", "B", 1), T0);
        assert!(brief_notice(&w.db, KEY, "Ann").unwrap().is_none());
        rewrite(&w, &brief("A", "B2", 1), T0);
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
        let w = world(Some(&*brief("A", "B", 1)));
        rewrite(&w, &brief("A", "B2", 1), T0);
        rewrite(&w, &brief("A", "B3", 1), T0);
        assert!(brief_notice(&w.db, KEY, "Ann").unwrap().is_some());
        rewrite(&w, &brief("A", "B", 1), T0);
        assert!(brief_notice(&w.db, KEY, "Ann").unwrap().is_none());
    }

    #[test]
    fn keep_a_newer_notice_while_the_older_mail_was_out() {
        let w = world(Some(&*brief("A", "B", 1)));
        rewrite(&w, &brief("A", "B2", 1), T0);
        let carried = brief_notice(&w.db, KEY, "Ann").unwrap();
        rewrite(&w, &brief("A", "B3", 1), T0 + 60.0);
        notice_delivered(&w.db, KEY, "Ann", carried.as_ref()).unwrap();
        let n = brief_notice(&w.db, KEY, "Ann").unwrap().unwrap();
        assert!((n.changed - (T0 + 60.0)).abs() < f64::EPSILON);
        assert!(n.text.contains("`b`"));
    }

    #[test]
    fn point_at_the_role_file_of_a_row_from_an_older_release() {
        let w = world(Some(&*brief("A", "B", 1)));
        let changed = serde_json::to_string(&RuleDiff {
            changed: vec!["builder.designing".to_owned()],
            ..RuleDiff::default()
        })
        .unwrap();
        w.db.conn()
            .execute(
                "INSERT INTO brief_notices (workspace, session, brief, profile, read_rules, changed, version, changed_ts)
                 VALUES (?, 'Ann', ?, '/state/ann.role.md', NULL, ?, 1, ?)",
                rusqlite::params![KEY, w.brief.to_str().unwrap(), changed, T0],
            )
            .unwrap();
        let t = text(&w);
        assert!(t.contains("your brief (`overlord brief`) and @/state/ann.role.md"));
        assert!(t.contains("`builder.designing`"));
    }

    #[test]
    fn write_no_role_file_on_a_new_row() {
        let w = world(Some(&*brief("A", "B", 1)));
        rewrite(&w, &brief("A", "B2", 1), T0);
        let profile: Option<String> =
            w.db.conn()
                .query_row(
                    "SELECT profile FROM brief_notices WHERE workspace=? AND session='Ann'",
                    [KEY],
                    |r| r.get(0),
                )
                .unwrap();
        assert_eq!(profile, None);
        assert!(text(&w).starts_with("Re-read your brief: `overlord brief` "));
    }

    #[test]
    fn notice_a_frame_change_outside_the_rules() {
        let w = world(Some(&*format!("{}Frame one.\n", brief("A", "B", 1))));
        rewrite(&w, &format!("{}Frame two.\n", brief("A", "B", 1)), T0);
        let t = text(&w);
        assert!(t.contains("`brief`"));
        assert!(!t.contains("`a`"));
        assert!(!t.contains("`b`"));
    }

    #[test]
    fn replace_the_whole_brief_when_the_previous_file_is_gone() {
        let w = world(None);
        rewrite(&w, &brief("A", "B", 1), T0);
        assert!(text(&w).contains("it replaces the brief you read"));
    }

    #[test]
    fn replace_the_whole_brief_for_a_row_from_before_rule_ids() {
        let w = world(Some(&*brief("A", "B", 1)));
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
        let w = world(Some(&*brief("A", "B", 1)));
        rewrite(&w, &brief("A", "B", 2), T0);
        assert!(brief_notice(&w.db, KEY, "Ann").unwrap().is_none());
    }
}
