//! The panel's feature flags as overlord reads them (`panel.section.<flag>`, each flag's own default when the
//! workspace stores none) and the web chat's one setting. Every flag hides what it covers;
//! TODOS off also pauses the scouts (layer 14 reads [`scouts_paused`]): cron rows and cursors are left as they are,
//! so turning it back on resumes at the next slot, from where each scout stopped.

use overlord_core::{Env, Error};
use overlord_db::Db;

use super::row::PanelFlag;
use super::stored::CHAT_NOTICES;
use crate::store::stored::stored_choice;

const ON_OFF: [&str; 2] = ["on", "off"];

pub fn section_on(db: &Db, key: &str, flag: PanelFlag) -> Result<bool, Error> {
    Ok(stored_choice(db, key, flag.id(), &ON_OFF, flag.fallback())? == "on")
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
    Ok(stored_choice(db, key, CHAT_NOTICES, &ON_OFF, "off")? == "on")
}
