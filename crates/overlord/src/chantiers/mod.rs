//! The Chantiers card's data: the owner's chantiers markdown file (`chantiers.file`) read as the steps still to do, and a
//! step finished by moving its line to the done file (`chantiers.done-file`) under the same `## Title`. The pane shows
//! only while both settings are set. Both files are written whole through [`crate::atomic_file`], symlinks followed, so
//! a reader sees the old file or the new one; other writers (sessions, the owner's editor) are met by re-reading just
//! before each write.

mod markdown;
mod pass;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::fs::Metadata;
use std::io::ErrorKind;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use overlord_core::Error;
use overlord_db::Db;
use serde::Serialize;
use utoipa::ToSchema;

pub use self::markdown::{Chantier, ChantierStep, ChantierStepState, DoneChantier};
pub use self::pass::ChantiersPass;

/// The section a new step goes under when the owner names none (`chantiers.default-section`).
pub const DEFAULT_SECTION: &str = "To do";
use self::markdown::{
    UndatedSteps, done_chantiers, is_open_step_line, observe_done_steps, open_chantiers, titles,
    with_added_step, with_created_date, with_done_date, with_done_step, with_step_restored,
    without_done_step, without_step,
};
use crate::atomic_file;
use crate::config::stored::{
    CHANTIERS_DEFAULT_SECTION, CHANTIERS_DONE_FILE, CHANTIERS_FILE, CHANTIERS_WEEK_START,
};
use crate::store::stored::stored_text;

// A writer holds this through its entire read–modify–write. Resolve DB settings first and never
// acquire the DB lock from here: the daemon pass and the view can already hold it.
static FILES_LOCK: Mutex<()> = Mutex::new(());

fn lock_files() -> MutexGuard<'static, ()> {
    #[cfg(test)]
    tests::signal_file_lock_contention(&FILES_LOCK);
    crate::locks::lock(&FILES_LOCK)
}

/// The day the weekly's weeks start on when the owner names none (`chantiers.week-start`).
pub const DEFAULT_WEEK_START: &str = "wednesday";
/// The values of `chantiers.week-start`.
pub const WEEKDAYS: &[&str] = &[
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];

/// Today in the daemon's time zone: the day a step is dated with.
pub fn today() -> jiff::civil::Date {
    jiff::ZonedDateTime::now().date()
}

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
    /// The done file's steps under their titles, in file order: the weekly reads each one's `· fait 17/12`.
    pub done: Vec<DoneChantier>,
    /// The day a week of the weekly starts on (`chantiers.week-start`): `monday` to `sunday`.
    pub week_start: String,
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

fn configured_files(db: &Db, key: &str, home: &Path) -> Result<Option<Files>, Error> {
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

/// The workspace's two distinct files; null while either setting is empty.
pub fn files(db: &Db, key: &str, home: &Path) -> Result<Option<Files>, Error> {
    let files = configured_files(db, key, home)?;
    if let Some(files) = &files {
        files.check_distinct()?;
    }
    Ok(files)
}

impl Files {
    fn check_distinct(&self) -> Result<(), Error> {
        fn metadata(path: &Path) -> Result<Option<Metadata>, Error> {
            match std::fs::metadata(path) {
                Ok(metadata) => Ok(Some(metadata)),
                Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
                Err(e) => Err(Error::io(path, &e)),
            }
        }

        // Metadata follows symlinks, and device/inode also catches aliases via hard links.
        if self.chantiers == self.done
            || matches!(
                (metadata(&self.chantiers)?, metadata(&self.done)?),
                (Some(open), Some(done)) if (open.dev(), open.ino()) == (done.dev(), done.ino())
            )
        {
            return Err(Error::refused(
                "chantiers.file and chantiers.done-file must not point to the same file",
            ));
        }
        Ok(())
    }
}

fn read(path: &Path) -> Result<String, Error> {
    std::fs::read_to_string(path).map_err(|e| Error::io(path, &e))
}

/// The done file, empty while it does not exist yet.
fn read_done(path: &Path) -> Result<String, Error> {
    match std::fs::read_to_string(path) {
        Ok(done) => Ok(done),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(Error::io(path, &e)),
    }
}

/// The day a week of the weekly starts on.
pub fn week_start(db: &Db, key: &str) -> String {
    stored_text(db, key, CHANTIERS_WEEK_START, DEFAULT_WEEK_START)
        .ok()
        .filter(|day| WEEKDAYS.contains(&day.as_str()))
        .unwrap_or_else(|| DEFAULT_WEEK_START.to_owned())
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
        done: Vec::new(),
        error: None,
        titles: Vec::new(),
        week_start: week_start(db, key),
    };
    let read_files = || -> Result<Option<(String, String)>, Error> {
        let Some(files) = configured_files(db, key, home)? else {
            return Ok(None);
        };
        let _guard = lock_files();
        files.check_distinct()?;
        Ok(Some((read(&files.chantiers)?, read_done(&files.done)?)))
    };
    match read_files() {
        Ok(None) => {}
        Ok(Some((markdown, done))) => {
            view.configured = true;
            view.chantiers = open_chantiers(&markdown);
            view.titles = titles(&markdown);
            view.done = done_chantiers(&done);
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
/// the same title, ending ` · fait <today>` unless it carries a done date already. The done file is written first, so a
/// failure in between leaves the step twice, never lost.
pub fn finish_step(
    files: &Files,
    title: &str,
    text: &str,
    today: jiff::civil::Date,
) -> Result<(), Error> {
    let _guard = lock_files();
    files.check_distinct()?;
    if without_step(&read(&files.chantiers)?, title, text).is_none() {
        return Err(gone(title));
    }
    if let Some(dir) = files.done.parent()
        && !dir.is_dir()
    {
        std::fs::create_dir_all(dir).map_err(|e| Error::io(dir, &e))?;
        // Creating a missing parent can make a path such as `new/../open.md` resolve.
        files.check_distinct()?;
    }
    let done = read_done(&files.done)?;
    #[cfg(test)]
    tests::after_finish_reads_done();
    replace(
        &files.done,
        &with_done_step(&done, title, &with_done_date(text, today)),
    )?;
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
    let _guard = lock_files();
    files.check_distinct()?;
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

/// `- [ ] text (créé <today>)` added to the chantier `title` of the chantiers file (the heading is added when missing).
/// The text is one line; the rest of the file is written back byte for byte.
pub fn add_step(
    files: &Files,
    title: &str,
    text: &str,
    today: jiff::civil::Date,
) -> Result<(), Error> {
    let text = text.trim();
    if text.is_empty() || text.contains(['\n', '\r']) {
        return Err(Error::refused(
            "a step is one line of text: write it without a line break",
        ));
    }
    check_section(title)?;
    let _guard = lock_files();
    files.check_distinct()?;
    let markdown = read(&files.chantiers)?;
    replace(
        &files.chantiers,
        &with_added_step(&markdown, title.trim(), &with_created_date(text, today)),
    )
}

/// The steps that follow a ticket (`[ticket:<slug>]`) which is now closed, ticked as a click would: moved to the done
/// file under their title, dated `today`. A ticket the workspace does not know leaves its step where it is. The ticked
/// steps' texts.
pub fn tick_closed_tickets(
    db: &Db,
    key: &str,
    home: &Path,
    today: jiff::civil::Date,
) -> Result<Vec<String>, Error> {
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
                finish_step(&files, &chantier.title, &step.text, today)?;
                ticked.push(step.text);
            }
        }
    }
    Ok(ticked)
}

/// The undated `- [x]` steps each done file held at the pass's last round, by its path.
pub type UndatedByFile = HashMap<PathBuf, UndatedSteps<String>>;

/// Dates the done file's undated `- [x]` lines written since the last round with ` · fait <today>`, the day overlordd
/// saw them appear. A done file `seen` does not hold yet (the first round, or a new path) is only learnt: its undated
/// lines are older than anything overlordd watched, and stay undated. The number of lines dated.
pub fn date_new_done_steps(
    db: &Db,
    key: &str,
    home: &Path,
    seen: &mut UndatedByFile,
    today: jiff::civil::Date,
) -> Result<usize, Error> {
    let Some(files) = configured_files(db, key, home)? else {
        return Ok(0);
    };
    let _guard = lock_files();
    files.check_distinct()?;
    let done = read_done(&files.done)?;
    let observation = observe_done_steps(&done, seen.get(&files.done), today);
    if let Some(stamped) = observation.rewrite {
        replace(&files.done, &stamped)?;
    }
    seen.insert(files.done, observation.remaining);
    Ok(observation.dated)
}
