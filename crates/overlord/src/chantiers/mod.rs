//! The Chantiers card's data: the owner's chantiers markdown file (`chantiers.file`) read as the steps still to do, and a
//! step finished by moving its line to the done file (`chantiers.done-file`) under the same `## Title`. The pane shows
//! only while both settings are set. Both files are written whole through [`crate::atomic_file`], symlinks followed, so
//! a reader sees the old file or the new one; other writers (sessions, the owner's editor) are met by re-reading just
//! before each write.

mod markdown;
mod pass;
#[cfg(test)]
mod tests;

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use overlord_core::Error;
use overlord_db::Db;
use serde::Serialize;
use utoipa::ToSchema;

pub use self::markdown::{Chantier, ChantierStep, ChantierStepState};
pub use self::pass::ChantiersPass;

/// The section a new step goes under when the owner names none (`chantiers.default-section`).
pub const DEFAULT_SECTION: &str = "To do";
use self::markdown::{
    is_open_step_line, open_chantiers, titles, with_added_step, with_done_step, with_step_restored,
    without_done_step, without_step,
};
use crate::atomic_file;
use crate::config::stored::{CHANTIERS_DEFAULT_SECTION, CHANTIERS_DONE_FILE, CHANTIERS_FILE};
use crate::store::stored::stored_text;

/// The two files, as absolute paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files {
    pub chantiers: PathBuf,
    pub done: PathBuf,
}

/// What `GET /chantiers` answers.
#[derive(Debug, Serialize, ToSchema)]
pub struct ChantiersView {
    /// Whether both paths are set; the pane is hidden otherwise.
    pub configured: bool,
    /// The chantiers with a step left to do, in file order.
    pub chantiers: Vec<Chantier>,
    /// Every `## Title` of the file, the ones with nothing left to do included: where a new step may go.
    pub titles: Vec<String>,
    /// The section a new step goes under when none is named (`chantiers.default-section`), added when missing.
    pub default_section: String,
    /// Why the file could not be read, when it could not.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub error: Option<String>,
}

/// `config set` of a path: absolute, or under the home directory as `~/…`.
pub fn check_path(raw: &str) -> Result<(), Error> {
    let raw = raw.trim();
    if raw.starts_with('/') || raw.starts_with("~/") {
        Ok(())
    } else {
        Err(Error::refused(format!(
            "{raw:?} is not an absolute path: write /…, or ~/… for your home directory"
        )))
    }
}

fn resolve(home: &Path, raw: &str) -> Result<PathBuf, Error> {
    let raw = raw.trim();
    check_path(raw)?;
    Ok(match raw.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(raw),
    })
}

/// The workspace's two files; null while either setting is empty.
pub fn files(db: &Db, key: &str, home: &Path) -> Result<Option<Files>, Error> {
    let chantiers = stored_text(db, key, CHANTIERS_FILE, "")?;
    let done = stored_text(db, key, CHANTIERS_DONE_FILE, "")?;
    if chantiers.trim().is_empty() || done.trim().is_empty() {
        return Ok(None);
    }
    Ok(Some(Files {
        chantiers: resolve(home, &chantiers)?,
        done: resolve(home, &done)?,
    }))
}

fn read(path: &Path) -> Result<String, Error> {
    std::fs::read_to_string(path).map_err(|e| Error::io(path, &e))
}

/// The section a new step goes under when none is named.
pub fn default_section(db: &Db, key: &str) -> String {
    stored_text(db, key, CHANTIERS_DEFAULT_SECTION, DEFAULT_SECTION)
        .ok()
        .map(|section| section.trim().to_owned())
        .filter(|section| !section.is_empty())
        .unwrap_or_else(|| DEFAULT_SECTION.to_owned())
}

/// The pane's answer for workspace `key`.
pub fn view(db: &Db, key: &str, home: &Path) -> ChantiersView {
    let mut view = ChantiersView {
        chantiers: Vec::new(),
        configured: false,
        default_section: default_section(db, key),
        error: None,
        titles: Vec::new(),
    };
    let read_file = || -> Result<Option<String>, Error> {
        files(db, key, home)?
            .map(|files| read(&files.chantiers))
            .transpose()
    };
    match read_file() {
        Ok(None) => {}
        Ok(Some(markdown)) => {
            view.configured = true;
            view.chantiers = open_chantiers(&markdown);
            view.titles = titles(&markdown);
        }
        Err(e) => {
            view.configured = true;
            view.error = Some(e.message().to_owned());
        }
    }
    view
}

/// `text` as the whole new content of `path` (a symlink's target, never the link), with its permissions kept.
fn replace(path: &Path, text: &str) -> Result<(), Error> {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| Error::io(dir, &e))?;
    }
    let mode = std::fs::metadata(&path)
        .ok()
        .map(|meta| meta.permissions().mode() & 0o777);
    atomic_file::write_synced(&path, text.as_bytes(), mode).map_err(|e| Error::io(&path, &e))
}

fn gone(title: &str) -> Error {
    Error::refused(format!(
        "that step is no longer under ## {title} in the chantiers file: it changed, reload the pane"
    ))
}

/// The step `text` of the chantier `title` is done: its line leaves the chantiers file and enters the done file under
/// the same title. The done file is written first, so a failure in between leaves the step twice, never lost.
pub fn finish_step(files: &Files, title: &str, text: &str) -> Result<(), Error> {
    if without_step(&read(&files.chantiers)?, title, text).is_none() {
        return Err(gone(title));
    }
    let done = match std::fs::read_to_string(&files.done) {
        Ok(done) => done,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(Error::io(&files.done, &e)),
    };
    replace(&files.done, &with_done_step(&done, title, text))?;
    let rest = without_step(&read(&files.chantiers)?, title, text).ok_or_else(|| gone(title))?;
    replace(&files.chantiers, &rest)
}

/// Undo of [`finish_step`]: `line` (the step as `GET /chantiers` gave it) goes back among the open steps of `title`
/// before the one now at `position`, and its `- [x]` line leaves the done file. The chantiers file is written first, so a
/// failure in between leaves the step twice, never lost.
pub fn restore_step(
    files: &Files,
    title: &str,
    text: &str,
    line: &str,
    position: usize,
) -> Result<(), Error> {
    if !is_open_step_line(line, text) {
        return Err(Error::refused(format!(
            "{line:?} is not an open step line (- [ ] or - [~]) of {text:?}"
        )));
    }
    let done = read(&files.done)?;
    let rest = without_done_step(&done, title, text).ok_or_else(|| {
        Error::refused(format!(
            "that step is no longer under ## {title} in the done file: it changed, reload the pane"
        ))
    })?;
    replace(
        &files.chantiers,
        &with_step_restored(&read(&files.chantiers)?, title, line, position),
    )?;
    replace(&files.done, &rest)
}

/// `check` of `chantiers.default-section`: one line, no `#`, something to read.
pub fn check_section(raw: &str) -> Result<(), Error> {
    let raw = raw.trim();
    if raw.is_empty() || raw.contains(['\n', '\r']) || raw.starts_with('#') {
        return Err(Error::refused(format!(
            "{raw:?} is not a section title: write the words of a `## ` heading, on one line, without the ##"
        )));
    }
    Ok(())
}

/// `- [ ] text` added to the chantier `title` of the chantiers file (the heading is added when missing). The text is one
/// line; the rest of the file is written back byte for byte.
pub fn add_step(files: &Files, title: &str, text: &str) -> Result<(), Error> {
    let text = text.trim();
    if text.is_empty() || text.contains(['\n', '\r']) {
        return Err(Error::refused(
            "a step is one line of text: write it without a line break",
        ));
    }
    check_section(title)?;
    let markdown = read(&files.chantiers)?;
    replace(
        &files.chantiers,
        &with_added_step(&markdown, title.trim(), text),
    )
}

/// The steps that follow a ticket (`[ticket:<slug>]`) which is now closed, ticked as a click would: moved to the done
/// file under their title. A ticket the workspace does not know leaves its step where it is. The ticked steps' texts.
pub fn tick_closed_tickets(db: &Db, key: &str, home: &Path) -> Result<Vec<String>, Error> {
    let Some(files) = files(db, key, home)? else {
        return Ok(Vec::new());
    };
    let mut ticked = Vec::new();
    for chantier in open_chantiers(&read(&files.chantiers)?) {
        for step in chantier.steps {
            let closed = step.ticket.as_deref().is_some_and(|slug| {
                crate::store::tickets::record_of(db, key, slug).is_ok_and(|t| !t.is_open())
            });
            if closed {
                finish_step(&files, &chantier.title, &step.text)?;
                ticked.push(step.text);
            }
        }
    }
    Ok(ticked)
}
