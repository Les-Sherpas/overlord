//! The Capacity section's per-node rows `nodes.exec.<node>`: each enrolled node's own `nodes.exec` ([`ExecMode`]), as
//! the node last reported it, written by asking that node ([`Links::ask_exec_mode`]). The node decides: it takes a
//! change that lets more run unattended only once its user approved it on the node itself, so the row shows what the
//! node holds, and a warning while a change waits for that approval or after the node kept its mode.

use std::sync::Arc;
use std::time::Duration;

use overlord_core::json::repr;
use overlord_core::{Env, Error};
use overlord_db::Db;
use overlord_node_proto::ExecMode;

use super::link::{ExecModeAsk, Links};
use super::registry;
use crate::config::daemon::exec_modes;
use crate::config::row::{Applies, Control, Section, Setting, config_set, config_unset};
use crate::config::settings::{SlotSource, SlotWrite};
use crate::vocab::Vocabulary;

/// A node's row id: this prefix, then the node's name.
pub const ROW_PREFIX: &str = "nodes.exec.";

/// How long a write waits for the node's answer before it answers the row: a change that needs no confirm on the node
/// (back to `approve`, or to `off`) lands within it; one that does shows as asked.
pub const WRITE_WAIT: Duration = Duration::from_secs(5);

/// The rows of the nodes online or reported since overlordd started, enrolled, and taking `exec_mode`; the writer and
/// unset of their ids.
#[derive(Debug)]
pub struct NodeExecSettings {
    pub links: Arc<Links>,
}

impl NodeExecSettings {
    /// The node `id` names when it is one of [`ROW_PREFIX`]'s and the node is enrolled; none for any other id.
    fn node_of<'a>(db: &Db, id: &'a str) -> Result<Option<&'a str>, Error> {
        match id.strip_prefix(ROW_PREFIX) {
            Some(name) if registry::is_live_name(db, name)? => Ok(Some(name)),
            _ => Ok(None),
        }
    }
}

impl SlotSource for NodeExecSettings {
    fn rows(&self, db: &Db, _env: &Env, key: &str, _v: &Vocabulary) -> Result<Vec<Setting>, Error> {
        let mut rows = Vec::new();
        for node in self.links.live() {
            let Some(mode) = node.exec_mode() else {
                continue;
            };
            if !registry::is_live_name(db, &node.name)? {
                continue;
            }
            let ask = self.links.exec_mode_ask(&node.name);
            rows.push(row(key, &node.name, mode, node.online, ask.as_ref()));
        }
        Ok(rows)
    }

    fn writer(
        &self,
        db: &Db,
        _env: &Env,
        _key: &str,
        id: &str,
        value: &str,
    ) -> Result<Option<SlotWrite>, Error> {
        let Some(name) = NodeExecSettings::node_of(db, id)? else {
            return Ok(None);
        };
        let mode = ExecMode::parse(value.trim()).ok_or_else(|| {
            Error::refused(format!(
                "{id} takes one of {}, not {}",
                exec_modes(),
                repr(value)
            ))
        })?;
        let (links, name) = (Arc::clone(&self.links), name.to_owned());
        Ok(Some(Box::new(move |_, _| {
            links.ask_exec_mode(&name, mode, WRITE_WAIT)
        })))
    }

    fn unset(&self, db: &Db, _env: &Env, _key: &str, row: &Setting) -> Result<bool, Error> {
        let Some(name) = NodeExecSettings::node_of(db, &row.id)? else {
            return Ok(false);
        };
        self.links
            .ask_exec_mode(name, ExecMode::Approve, WRITE_WAIT)?;
        Ok(true)
    }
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
            Section::Capacity,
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
