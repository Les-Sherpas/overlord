//! The Capacity section's per-node rows `nodes.exec.<node>`: each enrolled node's own `nodes.exec` ([`ExecMode`]), as
//! the node last reported it, written by asking that node ([`Links::ask_exec_mode`]). The node decides: it takes a
//! change that lets more run unattended only once its user approved it on the node itself, so the row shows what the
//! node holds, and a warning while a change waits for that approval or after the node kept its mode.

use std::sync::Arc;
use std::time::Duration;

use overlord_core::Error;
use overlord_core::json::repr;
use overlord_db::Db;
use overlord_node_proto::ExecMode;

use super::link::{ExecModeAsk, Links};
use super::registry;
use crate::config::daemon::exec_modes;
use crate::config::row::{Applies, Control, Section, Setting, config_set, config_unset};

/// A node's row id: this prefix, then the node's name.
pub const ROW_PREFIX: &str = "nodes.exec.";

/// How long a write waits for the node's answer before it answers the row: a change that needs no confirm on the node
/// (back to `approve`, or to `off`) lands within it; one that does shows as asked.
pub const WRITE_WAIT: Duration = Duration::from_secs(5);

/// The rows of the enrolled nodes that reported an `exec_mode`, in node-list order.
pub fn rows(links: &Links, db: &Db, key: &str) -> Result<Vec<Setting>, Error> {
    let mut rows = Vec::new();
    for node in links.live() {
        let Some(mode) = node.exec_mode() else {
            continue;
        };
        if !registry::is_live_name(db, &node.name)? {
            continue;
        }
        let ask = links.exec_mode_ask(&node.name);
        rows.push(row(key, &node.name, mode, node.online, ask.as_ref()));
    }
    Ok(rows)
}

/// The node `id` names when it is one of [`ROW_PREFIX`]'s and the node is enrolled; none for any other id.
fn node_of<'a>(db: &Db, id: &'a str) -> Result<Option<&'a str>, Error> {
    match id.strip_prefix(ROW_PREFIX) {
        Some(name) if registry::is_live_name(db, name)? => Ok(Some(name)),
        _ => Ok(None),
    }
}

/// `config set` of `id`: ask its node for `value`, then answer its row; none when `id` is no node's row, so the caller
/// goes on with the settings' own ids. Refused for a value that is no [`ExecMode`], a node that is offline or takes no
/// `exec_mode`.
pub fn set(
    links: &Arc<Links>,
    db: &Db,
    key: &str,
    id: &str,
    value: &str,
) -> Result<Option<Setting>, Error> {
    let Some(name) = node_of(db, id)? else {
        return Ok(None);
    };
    let mode = ExecMode::parse(value.trim()).ok_or_else(|| {
        Error::refused(format!(
            "{id} takes one of {}, not {}",
            exec_modes(),
            repr(value)
        ))
    })?;
    links.ask_exec_mode(name, mode, WRITE_WAIT)?;
    answer(links, db, key, name).map(Some)
}

/// `config unset` of `id`: ask its node for `approve`; none when `id` is no node's row.
pub fn unset(links: &Arc<Links>, db: &Db, key: &str, id: &str) -> Result<Option<Setting>, Error> {
    set(links, db, key, id, ExecMode::Approve.as_str())
}

/// The row of node `name` after a write.
fn answer(links: &Links, db: &Db, key: &str, name: &str) -> Result<Setting, Error> {
    let id = format!("{ROW_PREFIX}{name}");
    rows(links, db, key)?
        .into_iter()
        .find(|row| row.id == id)
        .ok_or_else(|| Error::refused(format!("{id} is not reported by its node any more")))
}

/// Node `name`'s row: `mode` as it last reported it, and a warning when it is offline, a change waits for its user's
/// approval, or the node kept its mode.
fn row(key: &str, name: &str, mode: ExecMode, online: bool, ask: Option<&ExecModeAsk>) -> Setting {
    let id = format!("{ROW_PREFIX}{name}");
    let warning = match ask {
        _ if !online => Some(format!(
            "{name} is offline: this is the mode it last reported, and it changes only while {name} is online."
        )),
        Some(ask) if ask.mode != mode => Some(match &ask.outcome {
            None => format!(
                "Asked {name} for {}: it applies once its user approves it there (Touch ID or the Mac password).",
                ask.mode.as_str()
            ),
            Some(Ok(answer)) => format!(
                "{name} kept {}: {}",
                answer.mode.as_str(),
                answer.not_set.as_deref().unwrap_or("it did not say why")
            ),
            Some(Err(why)) => format!("{name} did not take {}: {why}", ask.mode.as_str()),
        }),
        _ => None,
    };
    Setting {
        note: format!(
            "How {name} takes the central's commands (node exec, and a machine change approved here). approve: \
             read-only commands run at once, every other one asks for Touch ID on {name}. unattended: every command \
             runs on {name} with no prompt there; switching to it asks for Touch ID on {name} once. off: none runs. \
             Password manager grants (1Password, Bitwarden) always ask for Touch ID on {name}."
        ),
        set: Some(config_set(key, &id)),
        unset: Some(config_unset(key, &id)),
        default: Some(ExecMode::Approve.as_str().to_owned()),
        source: format!("nodes.exec in {name}'s own overlordd.json"),
        value: Some(mode.as_str().to_owned()),
        warning,
        ..Setting::new(
            &id,
            Section::Security,
            &format!("Commands on {name}"),
            Applies::Live,
            Control::Enum {
                values: ExecMode::ALL.map(|m| m.as_str().to_owned()).to_vec(),
            },
        )
    }
}

#[cfg(test)]
mod tests;
