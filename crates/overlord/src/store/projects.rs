//! A workspace's projects: a grouping of tickets across repositories (`projects`, step 131), the user's word for it
//! the vocabulary's `ticket-project` term. A ticket names at most one (`subjects.project`): set at its dispatch
//! (`dispatch --project-key`, else inherited from the ticket it follows), changed by `subject set-project` or the panel.
//! A project is created only by a pick that carries its title, so a mistyped key is refused, never a new project; it is
//! renamed through its title and closed once, never deleted. [`suggestions`] only offers one to a ticket with none.
//!
//! Not the `project` option every keyed verb takes, nor the API's `?project=` query: both name the workspace.

use std::collections::{BTreeSet, HashMap};

use overlord_core::Error;
use overlord_core::json::repr;
use overlord_core::state::iso;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde::Serialize;

use super::tickets::{Ticket, get, record_of};
use crate::chantiers::Chantier;

/// The longest project key: it is typed in verbs and shown in the graph's hulls.
pub const KEY_MAX: usize = 40;
/// The longest project title.
pub const TITLE_MAX: usize = 60;

/// A ticket's project as a dispatch or an edit names it: its key, and the title that creates it when the workspace
/// has no project of that key yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProjectPick<'a> {
    pub key: &'a str,
    pub title: Option<&'a str>,
}

/// A project as the panel and `project list` read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct ProjectView {
    pub key: String,
    pub title: String,
    /// How many of its tickets are open.
    pub open: i64,
    /// The repositories (`owner/name`) its tickets' pull requests are on, sorted, each once.
    pub repos: Vec<String>,
    /// When it was closed; null while open.
    #[schema(required = true)]
    pub closed: Option<String>,
}

/// Why a project is suggested to a ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum SuggestionWhy {
    /// The Chantiers section whose step carries `[ticket:<slug>]`.
    Chantier,
    /// A ticket whose slug shares its first two `-` parts is in it.
    Slug,
    /// A ticket with a near-identical title is in it.
    Title,
}

/// A project offered to a ticket with none; assigned only once the user confirms it. `key` may name no project yet
/// (a Chantiers section's): confirming it creates the project with `title`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct ProjectSuggestion {
    pub key: String,
    pub title: String,
    pub why: SuggestionWhy,
}

/// Refused unless `key` is `^[a-z0-9][a-z0-9-]{0,39}$`.
pub fn check_key(key: &str) -> Result<(), Error> {
    let mut chars = key.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let rest_ok = chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if first_ok && rest_ok && key.len() <= KEY_MAX && key != "none" {
        return Ok(());
    }
    Err(Error::refused(format!(
        "project key {}: lower-case letters, digits and '-', starting with a letter or digit, at most {KEY_MAX} \
         characters, not `none`, e.g. tasks-graph",
        repr(key)
    )))
}

/// The trimmed title, refused when empty or past [`TITLE_MAX`].
pub fn checked_title(title: &str) -> Result<&str, Error> {
    let title = title.trim();
    let length = title.chars().count();
    if title.is_empty() || length > TITLE_MAX {
        return Err(Error::refused(format!(
            "project title is {length} characters: give 1 to {TITLE_MAX}, e.g. Tasks graph"
        )));
    }
    Ok(title)
}

/// The project's title and whether it is closed; None when the workspace has no project `key`.
fn row_of(
    conn: &rusqlite::Connection,
    ws: &str,
    key: &str,
) -> Result<Option<(String, bool)>, Error> {
    Ok(conn
        .query_row(
            "SELECT title, closed_ts IS NOT NULL FROM projects WHERE workspace=? AND key=?",
            [ws, key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

/// Whether `pick` can be given to a ticket: a valid key; a known project open, with no other title than its own; an
/// unknown one with a title to create it. Returns whether it must be created.
fn checked_pick(
    conn: &rusqlite::Connection,
    ws: &str,
    pick: ProjectPick<'_>,
) -> Result<bool, Error> {
    check_key(pick.key)?;
    let title = pick.title.map(checked_title).transpose()?;
    match (row_of(conn, ws, pick.key)?, title) {
        (Some((_, true)), _) => Err(Error::refused(format!(
            "project {} is closed: pick an open one (`project list`) or a new key with its title",
            pick.key
        ))),
        (Some((known, false)), Some(given)) if known != given => Err(Error::refused(format!(
            "project {} is titled {}: drop the title to use it, or rename it with `project rename`",
            pick.key,
            repr(&known)
        ))),
        (Some(_), _) => Ok(false),
        (None, Some(_)) => Ok(true),
        (None, None) => Err(Error::refused(format!(
            "no project {} in this workspace: name an existing one (`project list`), or give its title to create it \
             (--project-title)",
            pick.key
        ))),
    }
}

/// Whether the workspace has an open project `key`.
pub fn is_open(db: &Db, ws: &str, key: &str) -> Result<bool, Error> {
    Ok(matches!(row_of(db.conn(), ws, key)?, Some((_, false))))
}

/// [`checked_pick`] on `db`, before anything a dispatch pays for.
pub fn check_pick(db: &Db, ws: &str, pick: ProjectPick<'_>) -> Result<(), Error> {
    checked_pick(db.conn(), ws, pick).map(|_| ())
}

/// The pick checked, and the project created when it is new, on `conn`: in the caller's transaction.
pub fn ensure(
    conn: &rusqlite::Connection,
    ws: &str,
    pick: ProjectPick<'_>,
    now: f64,
) -> Result<(), Error> {
    if checked_pick(conn, ws, pick)? {
        conn.execute(
            "INSERT INTO projects (workspace, key, title, created_ts) VALUES (?,?,?,?)",
            rusqlite::params![ws, pick.key, pick.title.map(str::trim), now],
        )?;
    }
    Ok(())
}

/// The project of ticket `slug`; None when it has none, or there is no such ticket.
pub fn project_of_ticket(
    conn: &rusqlite::Connection,
    ws: &str,
    slug: &str,
) -> Result<Option<String>, Error> {
    Ok(conn
        .query_row(
            "SELECT project FROM subjects WHERE workspace=? AND slug=?",
            [ws, slug],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten())
}

/// Give ticket `slug` the project `pick` names (created when new, [`ensure`]), or none. Open or closed, a ticket keeps
/// whatever it is given: grouping a closed ticket is history, not work.
pub fn set_ticket_project(
    db: &Db,
    ws: &str,
    slug: &str,
    pick: Option<ProjectPick<'_>>,
    now: f64,
) -> Result<Ticket, Error> {
    record_of(db, ws, slug)?;
    db.tx(|conn| -> Result<(), Error> {
        if let Some(pick) = pick {
            ensure(conn, ws, pick, now)?;
        }
        conn.execute(
            "UPDATE subjects SET project=? WHERE workspace=? AND slug=?",
            rusqlite::params![pick.map(|p| p.key), ws, slug],
        )?;
        Ok(())
    })?;
    get(db, ws, slug)
}

fn no_project(key: &str) -> Error {
    Error::refused(format!(
        "no project {} in this workspace: `project list` names them",
        repr(key)
    ))
}

/// Rename project `key`.
pub fn rename(db: &Db, ws: &str, key: &str, title: &str) -> Result<ProjectView, Error> {
    let title = checked_title(title)?;
    let changed = db.conn().execute(
        "UPDATE projects SET title=? WHERE workspace=? AND key=?",
        [title, ws, key],
    )?;
    if changed == 0 {
        return Err(no_project(key));
    }
    view_of(db, ws, key)
}

/// Close project `key` for good: it keeps its tickets and is offered to no new one. Refused when already closed.
pub fn close(db: &Db, ws: &str, key: &str, now: f64) -> Result<ProjectView, Error> {
    match row_of(db.conn(), ws, key)? {
        None => return Err(no_project(key)),
        Some((_, true)) => {
            return Err(Error::refused(format!("project {key} is already closed")));
        }
        Some((_, false)) => {}
    }
    db.conn().execute(
        "UPDATE projects SET closed_ts=? WHERE workspace=? AND key=?",
        rusqlite::params![now, ws, key],
    )?;
    view_of(db, ws, key)
}

fn view_of(db: &Db, ws: &str, key: &str) -> Result<ProjectView, Error> {
    list(db, ws)?
        .into_iter()
        .find(|p| p.key == key)
        .ok_or_else(|| no_project(key))
}

/// Every project of the workspace, open ones first, each by key.
pub fn list(db: &Db, ws: &str) -> Result<Vec<ProjectView>, Error> {
    let conn = db.conn();
    let mut repos: HashMap<String, BTreeSet<String>> = HashMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT DISTINCT s.project, l.repo FROM subjects s
               JOIN task_links l ON l.workspace = s.workspace AND l.slug = s.slug
              WHERE s.workspace=? AND s.project IS NOT NULL",
        )?;
        let rows = stmt.query_map([ws], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (project, repo) = row?;
            repos.entry(project).or_default().insert(repo);
        }
    }
    let mut stmt = conn.prepare(
        "SELECT p.key, p.title, p.closed_ts,
                (SELECT COUNT(*) FROM subjects s
                  WHERE s.workspace = p.workspace AND s.project = p.key AND s.closed_ts IS NULL)
           FROM projects p WHERE p.workspace=?
          ORDER BY p.closed_ts IS NOT NULL, p.key",
    )?;
    let rows = stmt.query_map([ws], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<f64>>(2)?,
            r.get::<_, i64>(3)?,
        ))
    })?;
    rows.map(|row| {
        let (key, title, closed_ts, open) = row?;
        Ok(ProjectView {
            repos: repos.remove(&key).unwrap_or_default().into_iter().collect(),
            key,
            title,
            open,
            closed: iso(closed_ts),
        })
    })
    .collect()
}

/// A Chantiers section's title as a project key: lower-case words joined by `-`, cut to [`KEY_MAX`]; None when it
/// holds no letter or digit.
fn key_of_title(title: &str) -> Option<String> {
    let mut key = String::new();
    for word in title
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        let next = if key.is_empty() {
            word.to_ascii_lowercase()
        } else {
            format!("-{}", word.to_ascii_lowercase())
        };
        if key.len() + next.len() > KEY_MAX {
            if key.is_empty() {
                // A first word past the limit: its start.
                key = next.chars().take(KEY_MAX).collect();
            }
            break;
        }
        key.push_str(&next);
    }
    check_key(&key).is_ok().then_some(key)
}

/// The first two `-` parts of a slug (`tasks-graph` of `tasks-graph-view`); None for a slug of fewer.
fn slug_stem(slug: &str) -> Option<&str> {
    let mut dashes = slug.match_indices('-').map(|(i, _)| i);
    let first = dashes.next()?;
    (first > 0).then(|| dashes.next().map_or(slug, |second| &slug[..second]))
}

/// A title's words, lower-cased, letters and digits only.
fn title_words(title: &str) -> BTreeSet<String> {
    title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Two titles are near-identical: at least three words each, and at least 80% of their words shared (Jaccard).
fn near_titles(a: &BTreeSet<String>, b: &BTreeSet<String>) -> bool {
    if a.len() < 3 || b.len() < 3 {
        return false;
    }
    let shared = a.intersection(b).count();
    let all = a.union(b).count();
    shared * 5 >= all * 4
}

/// The project offered to each open ticket of `tickets` that has none, by slug: the open Chantiers section whose step names
/// it (`chantiers`), else the open project of a ticket whose slug shares its first two `-` parts, else that of a ticket
/// with a near-identical title. A project is only offered while open; a ticket with no candidate is left out.
pub fn suggestions(
    projects: &[ProjectView],
    tickets: &[&Ticket],
    chantiers: &[Chantier],
) -> HashMap<String, ProjectSuggestion> {
    let open: HashMap<&str, &ProjectView> = projects
        .iter()
        .filter(|p| p.closed.is_none())
        .map(|p| (p.key.as_str(), p))
        .collect();
    let offer = |key: &str, why: SuggestionWhy| {
        open.get(key).map(|p| ProjectSuggestion {
            key: p.key.clone(),
            title: p.title.clone(),
            why,
        })
    };
    // A section's step naming the ticket: its project by title, else the key its title makes, created on confirm.
    let mut by_chantier: HashMap<&str, ProjectSuggestion> = HashMap::new();
    for chantier in chantiers {
        let titled = projects
            .iter()
            .find(|p| p.title.eq_ignore_ascii_case(chantier.title.trim()));
        let suggestion = match titled {
            Some(p) if p.closed.is_none() => Some(ProjectSuggestion {
                key: p.key.clone(),
                title: p.title.clone(),
                why: SuggestionWhy::Chantier,
            }),
            Some(_) => None,
            None => key_of_title(&chantier.title).and_then(|key| match open.get(key.as_str()) {
                Some(p) => Some(ProjectSuggestion {
                    key: p.key.clone(),
                    title: p.title.clone(),
                    why: SuggestionWhy::Chantier,
                }),
                None if projects.iter().any(|p| p.key == key) => None,
                None => Some(ProjectSuggestion {
                    key,
                    title: chantier.title.trim().chars().take(TITLE_MAX).collect(),
                    why: SuggestionWhy::Chantier,
                }),
            }),
        };
        let Some(suggestion) = suggestion else {
            continue;
        };
        for slug in chantier.steps.iter().filter_map(|s| s.ticket.as_deref()) {
            by_chantier
                .entry(slug)
                .or_insert_with(|| suggestion.clone());
        }
    }
    let grouped: Vec<(&Ticket, &str)> = tickets
        .iter()
        .copied()
        .filter_map(|t| t.project.as_deref().map(|p| (t, p)))
        .collect();
    let mut out = HashMap::new();
    for ticket in tickets
        .iter()
        .filter(|t| t.project.is_none() && t.closed.is_none())
    {
        let by_slug = || {
            let stem = slug_stem(&ticket.slug)?;
            grouped
                .iter()
                .filter(|(t, _)| slug_stem(&t.slug) == Some(stem))
                .find_map(|(_, p)| offer(p, SuggestionWhy::Slug))
        };
        let by_title = || {
            let words = title_words(&ticket.title);
            grouped
                .iter()
                .filter(|(t, _)| near_titles(&words, &title_words(&t.title)))
                .find_map(|(_, p)| offer(p, SuggestionWhy::Title))
        };
        let found = by_chantier
            .get(ticket.slug.as_str())
            .cloned()
            .or_else(by_slug)
            .or_else(by_title);
        if let Some(found) = found {
            out.insert(ticket.slug.clone(), found);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{key_of_title, near_titles, slug_stem, title_words};

    #[test]
    fn a_slug_stem_is_its_first_two_dash_parts() {
        assert_eq!(slug_stem("tasks-graph-view"), Some("tasks-graph"));
        assert_eq!(slug_stem("tasks-graph"), Some("tasks-graph"));
        assert_eq!(slug_stem("tasks"), None);
        assert_eq!(slug_stem("-x"), None);
    }

    #[test]
    fn a_section_title_makes_a_key_of_its_words() {
        assert_eq!(
            key_of_title("Tasks graph (B2)").as_deref(),
            Some("tasks-graph-b2")
        );
        assert_eq!(key_of_title("—"), None);
        assert_eq!(key_of_title("None"), None, "`none` is no key");
        assert_eq!(key_of_title(&"a".repeat(50)).map(|k| k.len()), Some(40));
    }

    #[test]
    fn titles_are_near_when_four_fifths_of_their_words_are_shared() {
        let near = |a: &str, b: &str| near_titles(&title_words(a), &title_words(b));
        assert!(near(
            "Tasks graph real layouts",
            "Tasks graph: real layouts"
        ));
        assert!(!near("Tasks graph real layouts", "Tasks graph web view"));
        assert!(!near("Fix it", "Fix it"), "too short to say");
    }
}
