//! Where a plugin's screens show, per workspace (decisions D7): the kill switch `plugins.enabled` (a stored setting on
//! Settings → Plugins; off, no plugin screen loads in the workspace) and `plugins.hidden`, the ids the user hid in it.
//! omp's own On/Off is not here: that is `omp plugin enable/disable`, for every omp the user runs.

use overlord_core::Error;
use overlord_db::Db;

use crate::config::stored::PLUGINS_ENABLED;
use crate::store::stored::{forget_value, store_value, stored_choice, stored_text};

/// The ids hidden in a workspace, as a JSON array of strings in its `settings` row. Settings → Plugins writes it through
/// `POST /api/plugins/{id}/shown`; it is no row of the page.
pub const PLUGINS_HIDDEN: &str = "plugins.hidden";

/// Whether plugin screens load in workspace `key`.
pub fn plugins_on(db: &Db, key: &str) -> Result<bool, Error> {
    Ok(stored_choice(db, key, PLUGINS_ENABLED, &["on", "off"], "on")? == "on")
}

/// The ids hidden in workspace `key`, sorted.
pub fn hidden(db: &Db, key: &str) -> Result<Vec<String>, Error> {
    let stored = stored_text(db, key, PLUGINS_HIDDEN, "[]")?;
    serde_json::from_str::<Vec<String>>(&stored).map_err(|e| {
        Error::internal(format!(
            "workspace {key}'s `{PLUGINS_HIDDEN}` is not a JSON array of plugin ids ({e}): {stored}"
        ))
    })
}

fn write_hidden(db: &Db, key: &str, mut ids: Vec<String>, now: f64) -> Result<(), Error> {
    ids.sort();
    ids.dedup();
    if ids.is_empty() {
        return forget_value(db, key, PLUGINS_HIDDEN);
    }
    let value = serde_json::to_string(&ids).map_err(Error::internal)?;
    store_value(db, key, PLUGINS_HIDDEN, &value, now)
}

/// Shows plugin `id`'s screens in workspace `key`, or hides them.
pub fn set_shown(db: &Db, key: &str, id: &str, shown: bool, now: f64) -> Result<(), Error> {
    let mut ids = hidden(db, key)?;
    ids.retain(|hidden| hidden != id);
    if !shown {
        ids.push(id.to_owned());
    }
    write_hidden(db, key, ids, now)
}

/// Drops `id` from every workspace's hidden list: a removed plugin leaves no trace there.
fn forget_hidden(db: &Db, id: &str, now: f64) -> Result<(), Error> {
    let keys = {
        let mut stmt = db
            .conn()
            .prepare("SELECT workspace FROM settings WHERE id = ?")?;
        stmt.query_map([PLUGINS_HIDDEN], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?
    };
    for key in keys {
        let ids = hidden(db, &key)?;
        if ids.iter().any(|hidden| hidden == id) {
            write_hidden(db, &key, ids.into_iter().filter(|h| h != id).collect(), now)?;
        }
    }
    Ok(())
}

/// What removing a plugin dropped of Overlord's own data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Forgotten {
    pub grant: bool,
    pub settings: usize,
}

/// Drops everything Overlord keeps for plugin `id` once omp removed it: its grant, its `plugin.<id>.<key>` settings in
/// every workspace and its id in every hidden list. Anything else Overlord keeps per plugin is dropped here too.
pub fn forget_plugin(db: &Db, id: &str, now: f64) -> Result<Forgotten, Error> {
    let grant = super::grants::forget(db, id)?;
    let prefix = format!("plugin.{id}.");
    // `substr` counts UTF-16 units, as `stored_with_prefix` does.
    let length = i64::try_from(prefix.encode_utf16().count()).unwrap_or(i64::MAX);
    let settings = db.conn().execute(
        "DELETE FROM settings WHERE substr(id, 1, ?) = ?",
        rusqlite::params![length, prefix],
    )?;
    forget_hidden(db, id, now)?;
    Ok(Forgotten { grant, settings })
}
