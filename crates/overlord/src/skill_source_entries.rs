//! The one-time rewrite of role skill entries naming a skill source. Overlord's skill sources are gone (omp owns
//! skills), but a role's stored `sessions.skills.<profile>` may still hold `@<source>` (allow the source's skills) or
//! `-@<source>` (deny them), which omp reads as a skill literally named `@<source>`: it matches nothing, so a deny
//! silently lets every skill through. [`migrate`] runs at boot: each such entry becomes the skill names the source gave
//! in the old `<omp dir>/skill-index.json`; an entry whose source the index does not know (or no index at all) is
//! dropped, never guessed (a role left with no allow entry after dropping one keeps its restriction through [`NO_SKILL`]), and recorded in `skill_entry_drops` for Settings → Skills to show until it is dismissed. The
//! index file is deleted only after it was read and the rewrite committed, so a crash or an unreadable index re-runs the migration at the next boot; with no `@` entry left a
//! second boot changes nothing.

use std::collections::BTreeMap;
use std::path::PathBuf;

use overlord_core::json::js_trim;
use overlord_core::{Env, Error};
use overlord_db::Db;
use rusqlite::params;

use crate::omp::omp_dir;

/// Where the old release kept each source's skill names: `{"<source>": ["<skill>", …]}`.
fn index_path(env: &Env) -> PathBuf {
    omp_dir(env).join("skill-index.json")
}

/// The allow entry that stands for a dropped allow nobody could resolve: no skill has this name, so the role keeps its
/// restriction (it starts with no skill) instead of losing it; Role access lists it like any name.
const NO_SKILL: &str = "no-skill-named-by-a-dropped-source-entry";

/// An entry the migration could not turn into skill names, as Settings → Skills shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DroppedEntry {
    pub workspace: String,
    /// The stored setting the entry was in, `sessions.skills.<profile>`.
    pub setting: String,
    /// The entry as stored, `@<source>` or `-@<source>`.
    pub entry: String,
}

/// The entries of one stored list, a source entry resolved through `index` or, when it is not in it, put in `dropped`.
/// `None` when the list holds no source entry.
fn rewritten(
    list: &str,
    index: &BTreeMap<String, Vec<String>>,
    dropped: &mut Vec<String>,
) -> Option<Vec<String>> {
    let entries: Vec<&str> = list
        .split(',')
        .map(js_trim)
        .filter(|e| !e.is_empty())
        .collect();
    if !entries
        .iter()
        .any(|e| e.trim_start_matches('-').starts_with('@'))
    {
        return None;
    }
    let mut out: Vec<String> = Vec::new();
    let mut allow_dropped = false;
    let mut keep = |entry: String| {
        if !out.contains(&entry) {
            out.push(entry);
        }
    };
    for entry in entries {
        let (deny, name) = match entry.strip_prefix('-') {
            Some(name) => ("-", name),
            None => ("", entry),
        };
        let Some(source) = name.strip_prefix('@') else {
            keep(entry.to_owned());
            continue;
        };
        if let Some(names) = index.get(source).filter(|names| !names.is_empty()) {
            for n in names {
                keep(format!("{deny}{n}"));
            }
        } else {
            allow_dropped |= deny.is_empty();
            dropped.push(entry.to_owned());
        }
    }
    if allow_dropped && out.iter().all(|e| e.starts_with('-')) {
        out.push(NO_SKILL.to_owned());
    }
    Some(out)
}

/// Rewrite every workspace's `sessions.skills.*` source entries and delete the index; the entries dropped are returned
/// and logged. Idempotent: with no source entry stored it changes nothing but removing a leftover index.
pub fn migrate(db: &Db, env: &Env, now: f64) -> Result<Vec<DroppedEntry>, Error> {
    let index: BTreeMap<String, Vec<String>> = match std::fs::read_to_string(index_path(env)) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| {
            Error::refused(format!(
                "{} is not the skill index JSON ({e}): fix or remove it, the source entries wait for the next boot",
                index_path(env).display()
            ))
        })?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
        Err(e) => return Err(crate::omp::io_error(&index_path(env), &e)),
    };
    let dropped = db.tx(|conn| {
        let rows: Vec<(String, String, String)> = conn
            .prepare("SELECT workspace, id, value FROM settings WHERE id LIKE 'sessions.skills.%'")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut all = Vec::new();
        for (workspace, setting, value) in rows {
            let mut gone = Vec::new();
            let Some(names) = rewritten(&value, &index, &mut gone) else {
                continue;
            };
            if names.is_empty() {
                conn.execute(
                    "DELETE FROM settings WHERE workspace = ? AND id = ?",
                    params![workspace, setting],
                )?;
            } else {
                conn.execute(
                    "UPDATE settings SET value = ?, updated_ts = ? WHERE workspace = ? AND id = ?",
                    params![names.join(", "), now, workspace, setting],
                )?;
            }
            for entry in gone {
                conn.execute(
                    "INSERT OR IGNORE INTO skill_entry_drops (workspace, setting, entry, dropped_ts) VALUES (?, ?, ?, ?)",
                    params![workspace, setting, entry, now],
                )?;
                all.push(DroppedEntry {
                    workspace: workspace.clone(),
                    setting: setting.clone(),
                    entry,
                });
            }
        }
        Ok::<_, rusqlite::Error>(all)
    })?;
    for d in &dropped {
        tracing::warn!(
            "skill entries: dropped {} from {} of {}: its source is not in the old skill index, so it names no skills",
            d.entry,
            d.setting,
            d.workspace
        );
    }
    match std::fs::remove_file(index_path(env)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(crate::omp::io_error(&index_path(env), &e)),
    }
    Ok(dropped)
}

/// The entries the migration dropped and nobody dismissed, oldest first.
pub fn dropped(db: &Db) -> Result<Vec<DroppedEntry>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT workspace, setting, entry FROM skill_entry_drops ORDER BY dropped_ts, workspace, setting, entry",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(DroppedEntry {
                workspace: r.get(0)?,
                setting: r.get(1)?,
                entry: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Forget every dropped entry, once the person has seen them.
pub fn dismiss_dropped(db: &Db) -> Result<(), Error> {
    db.conn().execute("DELETE FROM skill_entry_drops", [])?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn env_in(dir: &std::path::Path) -> Env {
        Env::empty()
            .with("HOME", dir.join("home").to_string_lossy())
            .with("OVERLORD_AGENT_DIR", dir.join("agent").to_string_lossy())
            .with("OVERLORD_ROOT", dir.join("root").to_string_lossy())
    }

    fn seeded(value: &str) -> Db {
        let db = overlord_db::testdb();
        db.conn()
            .execute_batch(&format!(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 1, 1);
                 INSERT INTO settings (workspace, id, value, updated_ts) VALUES ('/w', 'sessions.skills.worker', '{value}', 1);"
            ))
            .unwrap();
        db
    }

    fn stored(db: &Db) -> Option<String> {
        db.conn()
            .query_row(
                "SELECT value FROM settings WHERE id = 'sessions.skills.worker'",
                [],
                |r| r.get(0),
            )
            .ok()
    }

    fn write_index(env: &Env, json: &str) {
        let path = index_path(env);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, json).unwrap();
    }

    #[test]
    fn source_entries_become_the_skill_names_the_index_gave() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        write_index(&env, r#"{"x": ["do", "ship"], "y": ["a"]}"#);
        let db = seeded("git-*, @y, -@x, keep");
        assert_eq!(migrate(&db, &env, 5.0).unwrap(), Vec::new());
        assert_eq!(stored(&db).unwrap(), "git-*, a, -do, -ship, keep");
        assert!(!index_path(&env).exists());
        assert_eq!(dropped(&db).unwrap(), Vec::new());
        // a second boot: nothing left to change
        assert_eq!(migrate(&db, &env, 6.0).unwrap(), Vec::new());
        assert_eq!(stored(&db).unwrap(), "git-*, a, -do, -ship, keep");
    }

    #[test]
    fn without_an_index_the_entries_are_dropped_and_listed() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let db = seeded("-@x, keep, @y");
        let gone = migrate(&db, &env, 5.0).unwrap();
        assert_eq!(
            gone.iter().map(|d| d.entry.as_str()).collect::<Vec<_>>(),
            ["-@x", "@y"]
        );
        assert_eq!(stored(&db).unwrap(), "keep");
        assert_eq!(dropped(&db).unwrap(), gone);
        assert_eq!(migrate(&db, &env, 6.0).unwrap(), Vec::new());
        assert_eq!(dropped(&db).unwrap(), gone);
        dismiss_dropped(&db).unwrap();
        assert_eq!(dropped(&db).unwrap(), Vec::new());
    }

    #[test]
    fn an_unreadable_index_changes_nothing_and_is_kept_for_the_next_boot() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        write_index(&env, "{not json");
        let db = seeded("-@x");
        assert!(migrate(&db, &env, 5.0).is_err());
        assert_eq!(stored(&db).unwrap(), "-@x");
        assert!(index_path(&env).exists());
        write_index(&env, r#"{"x": ["do"]}"#);
        assert_eq!(migrate(&db, &env, 6.0).unwrap(), Vec::new());
        assert_eq!(stored(&db).unwrap(), "-do");
    }

    #[test]
    fn a_role_whose_allow_entries_all_drop_keeps_its_restriction() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let db = seeded("@y");
        assert_eq!(migrate(&db, &env, 5.0).unwrap().len(), 1);
        assert_eq!(stored(&db).unwrap(), NO_SKILL);
        assert_eq!(dropped(&db).unwrap()[0].entry, "@y");
        assert_eq!(migrate(&db, &env, 6.0).unwrap(), Vec::new());
        assert_eq!(stored(&db).unwrap(), NO_SKILL);
        let db = seeded("@y, -z");
        migrate(&db, &env, 5.0).unwrap();
        assert_eq!(stored(&db).unwrap(), format!("-z, {NO_SKILL}"));
    }

    #[test]
    fn a_list_of_only_dropped_entries_is_no_filter_and_a_source_missing_from_the_index_is_dropped()
    {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        write_index(&env, r#"{"x": ["do"], "empty": []}"#);
        let db = seeded("-@gone, -@empty");
        assert_eq!(migrate(&db, &env, 5.0).unwrap().len(), 2);
        assert_eq!(stored(&db), None);
    }
}
