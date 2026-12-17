//! The panel's feature flags as overlord reads them (`panel.section.<flag>`, each flag's own default when the
//! workspace stores none) and the web chat's one setting. Every flag hides what it covers;
//! TODOS off also pauses the scouts (Vigie's outbox and reconcile read [`scouts_paused`]): cron rows and cursors are
//! left as they are, so turning it back on resumes at the next slot, from where each scout stopped.

use overlord_core::{Env, Error};
use overlord_db::Db;

use rusqlite::OptionalExtension as _;
use serde::Serialize;

use super::row::PanelFlag;
use super::stored::{CHAT_NOTICES, stored_value};

/// The setting holding the panel's language.
pub const PANEL_LANGUAGE: &str = "panel.language";

/// The language the web panel's own text is in. Prompts and rules sent to sessions stay in English whatever it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum PanelLanguage {
    #[default]
    En,
    Fr,
}

impl PanelLanguage {
    /// Every language's stored value, `en` (the default) first.
    pub const IDS: &[&str] = &["en", "fr"];

    pub const fn id(self) -> &'static str {
        match self {
            PanelLanguage::En => "en",
            PanelLanguage::Fr => "fr",
        }
    }

    /// The language a stored value names; none for any other text.
    pub fn parse(value: &str) -> Option<PanelLanguage> {
        match value {
            "en" => Some(PanelLanguage::En),
            "fr" => Some(PanelLanguage::Fr),
            _ => None,
        }
    }
}

/// The panel's language: this workspace's `panel.language`, else the one stored last in any workspace (one person
/// reads the panel, so a language chosen in one workspace holds in all), else English.
pub fn panel_language(db: &Db, key: &str) -> Result<PanelLanguage, Error> {
    let stored: Option<String> = db
        .conn()
        .query_row(
            "SELECT value FROM settings WHERE id=? AND value IN ('en','fr')
             ORDER BY workspace=? DESC, updated_ts DESC LIMIT 1",
            [PANEL_LANGUAGE, key],
            |row| row.get(0),
        )
        .optional()?;
    Ok(stored
        .as_deref()
        .and_then(PanelLanguage::parse)
        .unwrap_or_default())
}

pub fn section_on(db: &Db, key: &str, flag: PanelFlag) -> Result<bool, Error> {
    Ok(stored_value(db, key, flag.id())? == "on")
}

/// Every section flag of the workspace, in `PanelFlag::ALL` order, as the panel reads them.
pub fn section_flags(db: &Db, key: &str) -> Result<Vec<(PanelFlag, bool)>, Error> {
    PanelFlag::ALL
        .into_iter()
        .map(|flag| Ok((flag, section_on(db, key, flag)?)))
        .collect()
}

/// Why the workspace's scouts start nothing, or none while they run: the TODOS section is off.
pub fn scouts_paused(db: &Db, key: &str) -> Result<Option<String>, Error> {
    Ok((!section_on(db, key, PanelFlag::Todos)?)
        .then(|| format!("todos off ({})", PanelFlag::Todos.id())))
}

/// After a write of setting `id`: when it is the home workspace's TODOS section, `scouts.paused {section}` queued with
/// the section's state, for Vigie's scouts (§3.4, §4.2). Any other setting or workspace queues nothing.
pub fn announce_section(db: &Db, env: &Env, key: &str, id: &str, now: f64) -> Result<(), Error> {
    if id != PanelFlag::Todos.id() {
        return Ok(());
    }
    let paused = !section_on(db, key, PanelFlag::Todos)?;
    let home = crate::vigie::config::home(db, env)?;
    crate::vigie::outbox::home_paused(db.conn(), &home, key, now, "section", paused)?;
    Ok(())
}

/// Whether `key`'s chats show internal notices (async-result…): off unless stored `on`.
pub fn internal_notices(db: &Db, key: &str) -> Result<bool, Error> {
    Ok(stored_value(db, key, CHAT_NOTICES)? == "on")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use overlord_db::testdb;

    use super::{PANEL_LANGUAGE, PanelLanguage, panel_language};
    use crate::store::stored::store_value;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};

    #[test]
    fn the_panel_language_is_the_workspace_s_own_else_the_last_stored_anywhere_else_english() {
        let db = testdb();
        init_workspace(&db, "/a", "A", 1.0, &WorkspaceFields::default()).unwrap();
        init_workspace(&db, "/b", "B", 1.0, &WorkspaceFields::default()).unwrap();
        assert_eq!(panel_language(&db, "/a").unwrap(), PanelLanguage::En);
        store_value(&db, "/b", PANEL_LANGUAGE, "fr", 2.0).unwrap();
        assert_eq!(panel_language(&db, "/a").unwrap(), PanelLanguage::Fr);
        store_value(&db, "/a", PANEL_LANGUAGE, "en", 3.0).unwrap();
        assert_eq!(panel_language(&db, "/a").unwrap(), PanelLanguage::En);
        assert_eq!(panel_language(&db, "/b").unwrap(), PanelLanguage::Fr);
    }
}
