//! Sequenced paths: files whose entries carry a sequence number that two pull requests can claim at once (a database's
//! migrations). Overlord knows no migration system and parses none of these files: a repository declares them in
//! [`DECLARATION_FILE`] on its base branch (`sequenced = ["db/migrations.rs", "migrations/"]`, a file, or a directory
//! ending in `/` for every file under it), and overlord only compares which of them a slot's head and its base change.
//!
//! Each round the slots pass checks every live slot whose head changes a declared entry (its head facts,
//! `super::facts`): the entry collides when the base's newest commit changing it is not in the slot's branch, i.e. the
//! base changed it since the branch point ([`COLLISION`], logged once per head and entry), and it is claimed when
//! another live slot of the same base changes it too ([`CLAIMED`], once per head, entry and other slot). Neither sends
//! anything back to the slot's session, which never renumbers: a collision is the orchestrator's to fix when it calls
//! the slot (`super::land`: the land asks it for one fix-up commit and waits for it), and a claimed entry keeps the two
//! slots from being called together (`slots::call`). The board shows both ([`logged_collision`], [`logged_claims`]).

use std::collections::HashMap;
use std::sync::Arc;

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_db::Db;
use rusqlite::params;
use serde::Deserialize;

use super::facts::head_facts;
use super::gh::{file_at, holds_commit, last_commit_touching};
use super::policy::gh_account;
use super::slots::{Slot, event, event_logged, live_slots, slot_of_no};
use crate::swarm::Swarm;

/// The file a repository declares its sequenced paths in, read on the slot's base branch.
pub const DECLARATION_FILE: &str = ".overlord/merge.toml";

/// The event logged when the base changed a sequenced entry the slot's head changes since its branch point: detail
/// `<head> <entry> <why>`.
pub const COLLISION: &str = "migration-collision";

/// The event logged when another live slot of the same base changes a sequenced entry the slot's head changes: detail
/// `<head> <entry> <other slot number>`.
pub const CLAIMED: &str = "migration-claimed";

/// How long a repository's declaration read off its base is used before it is read again.
const DECLARATION_TTL_SECONDS: f64 = 600.0;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeclarationFile {
    #[serde(default)]
    sequenced: Vec<String>,
}

/// The sequenced entries `text` (a [`DECLARATION_FILE`]) declares. An entry is a repository-relative path: a file, or a
/// directory ending in `/`.
pub fn parse_declaration(text: &str) -> Result<Vec<String>, Error> {
    let file: DeclarationFile = toml::from_str(text)
        .map_err(|e| Error::internal(format!("{DECLARATION_FILE}: {}", e.message())))?;
    for entry in &file.sequenced {
        let bad = entry.is_empty()
            || entry.starts_with('/')
            || entry.contains(char::is_whitespace)
            || entry.contains('*')
            || entry.split('/').any(|part| part == "..");
        if bad {
            return Err(Error::internal(format!(
                "{DECLARATION_FILE}: sequenced entry {entry:?} is no repository-relative path: name a file \
                 (`db/migrations.rs`) or a directory ending in `/` (`migrations/`), without spaces, `*` or `..`"
            )));
        }
    }
    Ok(file.sequenced)
}

/// Whether `file` falls under the declared `entry`: the file itself, or any file under a directory entry.
pub fn entry_holds(entry: &str, file: &str) -> bool {
    if entry.ends_with('/') {
        file.starts_with(entry)
    } else {
        file == entry
    }
}

/// The declared entries `files` change, in declaration order.
pub fn touched_entries(declared: &[String], files: &[String]) -> Vec<String> {
    declared
        .iter()
        .filter(|entry| files.iter().any(|f| entry_holds(entry, f)))
        .cloned()
        .collect()
}

/// A sequenced entry the slot's head changes that its base changed since the branch point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collision {
    pub entry: String,
}

impl Collision {
    /// `` `db/migrations.rs` changed on main since its branch point ``.
    pub fn text(&self, base: &str) -> String {
        format!("`{}` changed on {base} since its branch point", self.entry)
    }
}

/// Another live slot of the same base changes the same sequenced entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub entry: String,
    pub slot_no: i64,
}

/// What this round's check found on a slot's head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sequenced {
    /// Its head changes no sequenced entry, or none its base changed since the branch point.
    Clear,
    /// Its head changes an entry its base changed since the branch point: it is renumbered before it lands.
    Collides(Collision),
    /// Not known this round: its head's files or its repository's declaration could not be read yet.
    Unread,
}

/// The collision logged on the slot's current head, the latest one; `None` when none is.
pub fn logged_collision(db: &Db, slot: &Slot) -> Result<Option<Collision>, Error> {
    Ok(head_details(db, slot, COLLISION)?
        .into_iter()
        .next()
        .and_then(|rest| {
            let (entry, _) = rest.split_once(' ')?;
            Some(Collision {
                entry: entry.to_owned(),
            })
        }))
}

/// The claims logged on the slot's current head whose other slot is still live, newest first.
pub fn logged_claims(db: &Db, slot: &Slot) -> Result<Vec<Claim>, Error> {
    let mut claims = Vec::new();
    for rest in head_details(db, slot, CLAIMED)? {
        let Some((entry, other)) = rest.split_once(' ') else {
            continue;
        };
        let Ok(slot_no) = other.parse::<i64>() else {
            continue;
        };
        if slot_of_no(db, &slot.workspace, slot_no)?.is_some_and(|o| o.state.is_live()) {
            claims.push(Claim {
                entry: entry.to_owned(),
                slot_no,
            });
        }
    }
    Ok(claims)
}

/// The details of the slot's `kind` events on its current head, the head and its space dropped, newest first.
fn head_details(db: &Db, slot: &Slot, kind: &str) -> Result<Vec<String>, Error> {
    if slot.head_sha.is_empty() {
        return Ok(Vec::new());
    }
    let prefix = format!("{} ", slot.head_sha);
    let mut stmt = db.conn().prepare(
        "SELECT detail FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3
           AND substr(detail, 1, length(?4)) = ?4 ORDER BY id DESC",
    )?;
    let details = stmt
        .query_map(params![slot.workspace, slot.slot_no, kind, prefix], |r| {
            r.get::<_, String>(0)
        })?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(details
        .into_iter()
        .filter_map(|d| d.strip_prefix(&prefix).map(str::to_owned))
        .collect())
}

/// The declarations the slots pass read, each kept [`DECLARATION_TTL_SECONDS`] by repository and base.
#[derive(Debug, Default)]
pub struct SequencedReads {
    declared: HashMap<(String, String), DeclarationRead>,
}

/// One repository's declaration on one base, and when it was read.
#[derive(Debug)]
struct DeclarationRead {
    read_at: f64,
    entries: Arc<Vec<String>>,
}

impl SequencedReads {
    /// The entries `repo` declares on `base`: read off GitHub as `account` when not read in the last
    /// [`DECLARATION_TTL_SECONDS`]; none for a repository with no [`DECLARATION_FILE`].
    async fn declared(
        &mut self,
        exec: &Arc<dyn Exec>,
        account: Option<&str>,
        repo: &str,
        base: &str,
        now: f64,
    ) -> Result<Arc<Vec<String>>, Error> {
        let key = (repo.to_ascii_lowercase(), base.to_owned());
        if let Some(read) = self.declared.get(&key)
            && now - read.read_at < DECLARATION_TTL_SECONDS
        {
            return Ok(Arc::clone(&read.entries));
        }
        let reader = Arc::clone(exec);
        let (who, repo, base) = (account.map(str::to_owned), repo.to_owned(), base.to_owned());
        let entries = tokio::task::spawn_blocking(move || -> Result<Vec<String>, Error> {
            match file_at(
                reader.as_ref(),
                who.as_deref(),
                &repo,
                DECLARATION_FILE,
                &base,
            )? {
                Some(text) => parse_declaration(&text)
                    .map_err(|e| Error::internal(format!("{repo}@{base}: {}", e.message()))),
                None => Ok(Vec::new()),
            }
        })
        .await
        .map_err(Error::internal)??;
        let entries = Arc::new(entries);
        self.declared.insert(
            key,
            DeclarationRead {
                read_at: now,
                entries: Arc::clone(&entries),
            },
        );
        Ok(entries)
    }
}

/// Check slot `slot_no`'s head against its base and the other live slots of that base; a failure is logged and the
/// slot is [`Sequenced::Unread`] this round.
pub async fn check_slot(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    reads: &mut SequencedReads,
    key: &str,
    slot_no: i64,
    now: f64,
) -> Sequenced {
    match check(s, exec, reads, key, slot_no, now).await {
        Ok(found) => found,
        Err(e) => {
            tracing::info!(
                "overlordd: slots {key}: #{slot_no}: sequenced paths: {}",
                e.message()
            );
            Sequenced::Unread
        }
    }
}

async fn check(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    reads: &mut SequencedReads,
    key: &str,
    slot_no: i64,
    now: f64,
) -> Result<Sequenced, Error> {
    let (t, files, account) = {
        let db = s.db();
        let Some(t) = slot_of_no(&db, key, slot_no)? else {
            return Ok(Sequenced::Clear);
        };
        let Some(pr) = t.pr.filter(|_| t.state.is_live()) else {
            return Ok(Sequenced::Clear);
        };
        let Some(facts) = head_facts(&db, key, &t.repo, pr, &t.head_sha)? else {
            return Ok(Sequenced::Unread);
        };
        let account = gh_account(&db, key, &t.repo)?;
        (t, facts.files, account)
    };
    let declared = reads
        .declared(exec, account.as_deref(), &t.repo, &t.base, now)
        .await?;
    let touched = touched_entries(&declared, &files);
    if touched.is_empty() {
        return Ok(Sequenced::Clear);
    }
    let (claims, branch_head) = {
        let db = s.db();
        (
            claims_of(&db, key, &t, &declared, &touched)?,
            super::land::branch_head(&db, &t)?,
        )
    };
    for claim in &claims {
        let detail = format!("{} {} {}", t.head_sha, claim.entry, claim.slot_no);
        let db = s.db();
        if !event_logged(&db, key, slot_no, CLAIMED, &detail)? {
            event(&db, key, slot_no, now, CLAIMED, &detail)?;
            tracing::info!(
                "overlordd: slots {key}: {}: sequenced `{}` also changed by #{}",
                t.label(),
                claim.entry,
                claim.slot_no
            );
        }
    }
    let reader = Arc::clone(exec);
    let (repo, base) = (t.repo.clone(), t.base.clone());
    let moved = tokio::task::spawn_blocking(move || -> Result<Option<String>, Error> {
        for entry in touched {
            let path = entry.trim_end_matches('/');
            let Some(last) =
                last_commit_touching(reader.as_ref(), account.as_deref(), &repo, &base, path)?
            else {
                continue;
            };
            if !holds_commit(
                reader.as_ref(),
                &repo,
                &last,
                &branch_head,
                account.as_deref(),
            )? {
                return Ok(Some(entry));
            }
        }
        Ok(None)
    })
    .await
    .map_err(Error::internal)??;
    let Some(entry) = moved else {
        return Ok(Sequenced::Clear);
    };
    let c = Collision { entry };
    let detail = format!("{} {} {}", t.head_sha, c.entry, c.text(&t.base));
    let db = s.db();
    if !event_logged(&db, key, slot_no, COLLISION, &detail)? {
        event(&db, key, slot_no, now, COLLISION, &detail)?;
        tracing::info!(
            "overlordd: slots {key}: {}: sequenced {}: renumbered at its call",
            t.label(),
            c.text(&t.base)
        );
    }
    Ok(Sequenced::Collides(c))
}

/// The other live slots of `slot`'s repository and base whose read heads change an entry of `touched`.
fn claims_of(
    db: &Db,
    key: &str,
    slot: &Slot,
    declared: &[String],
    touched: &[String],
) -> Result<Vec<Claim>, Error> {
    let mut claims = Vec::new();
    for other in live_slots(db, key)? {
        if other.slot_no == slot.slot_no
            || !other.repo.eq_ignore_ascii_case(&slot.repo)
            || other.base != slot.base
        {
            continue;
        }
        let Some(pr) = other.pr else {
            continue;
        };
        let Some(facts) = head_facts(db, key, &other.repo, pr, &other.head_sha)? else {
            continue;
        };
        for entry in touched_entries(declared, &facts.files) {
            if touched.contains(&entry) {
                claims.push(Claim {
                    entry,
                    slot_no: other.slot_no,
                });
            }
        }
    }
    Ok(claims)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn a_declaration_names_files_and_directories() {
        let entries =
            parse_declaration("sequenced = [\"crates/db/src/migrations.rs\", \"migrations/\"]\n")
                .unwrap();
        assert_eq!(entries, ["crates/db/src/migrations.rs", "migrations/"]);
        assert_eq!(parse_declaration("").unwrap(), Vec::<String>::new());
    }

    #[test]
    fn a_declaration_refuses_what_is_no_repository_path_and_unknown_keys() {
        for bad in ["/etc/x", "a/../b", "mig rations/", "migrations/*.sql", ""] {
            let text = format!("sequenced = [{bad:?}]");
            let e = parse_declaration(&text).unwrap_err();
            assert!(
                e.message().contains("no repository-relative path"),
                "{bad:?}: {}",
                e.message()
            );
        }
        assert!(
            parse_declaration("sequence = [\"x\"]").is_err(),
            "a misspelt key is no silent empty list"
        );
    }

    #[test]
    fn a_file_entry_holds_itself_and_a_directory_entry_everything_under_it() {
        assert!(entry_holds("db/migrations.rs", "db/migrations.rs"));
        assert!(!entry_holds("db/migrations.rs", "db/migrations.rs.bak"));
        assert!(entry_holds("migrations/", "migrations/0042_add.sql"));
        assert!(entry_holds("migrations/", "migrations/sub/x.sql"));
        assert!(!entry_holds("migrations/", "old-migrations/x.sql"));
        let declared = vec!["db/migrations.rs".to_owned(), "migrations/".to_owned()];
        assert_eq!(
            touched_entries(
                &declared,
                &["src/a.rs".to_owned(), "migrations/1.sql".to_owned()]
            ),
            ["migrations/"]
        );
        assert_eq!(
            touched_entries(&[], &["db/migrations.rs".to_owned()]),
            Vec::<String>::new()
        );
    }
}
