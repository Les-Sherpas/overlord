//! The Security section's guard rules: one on/off row per rule a refusal can name (`guard.rule.<id>`, from
//! [`Rule::refusing`], so a new rule gets its switch with nothing else to write), and the `config set` writer of them.
//! Off, every session's guard in the workspace skips that rule (`crate::guard::rule_grants`). A `guard.` row: a session's
//! write waits for the user's approval in the panel (`crate::approvals`), and only the main session may ask.

use overlord_core::Error;
use overlord_core::guard::Rule;
use overlord_core::json::{js_trim, repr};
use overlord_db::Db;

use super::row::{Applies, Control, Section, Setting, config_set, config_unset};
use crate::guard::rule_grants::{switch_id, switch_rule, switched_on};
use crate::store::stored::{forget_value, is_stored, store_value};
use crate::store::workspaces::assert_workspace;

/// The heading the rows sit under in the Security section.
pub const GUARD_RULES_PART: &str = "Guard rules";

/// One row per rule a refusal can name, in the enum's order.
pub fn guard_rule_rows(db: &Db, key: &str) -> Result<Vec<Setting>, Error> {
    Rule::refusing()
        .map(|rule| {
            let id = switch_id(rule);
            let on = switched_on(db, key, rule)?;
            Ok(Setting {
                default: Some("on".to_owned()),
                note: format!(
                    "`{}`: refuses {}",
                    rule.as_str(),
                    lower_first(rule.refuses())
                ),
                part: Some(GUARD_RULES_PART.to_owned()),
                set: Some(config_set(key, &id)),
                source: if is_stored(db, key, &id)? {
                    "settings table".to_owned()
                } else {
                    "settings table (unset: default on)".to_owned()
                },
                unset: Some(config_unset(key, &id)),
                value: Some(if on { "on" } else { "off" }.to_owned()),
                ..Setting::new(
                    &id,
                    Section::Security,
                    rule.label(),
                    Applies::Live,
                    Control::Switch,
                )
            })
        })
        .collect()
}

fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Whether `id` is a rule's switch.
pub fn is_guard_rule(id: &str) -> bool {
    switch_rule(id).is_some()
}

/// `config set` on `guard.rule.<id>`: `on` gives the default back (the row is forgotten), `off` is stored.
pub fn write_guard_rule(db: &Db, key: &str, id: &str, value: &str, now: f64) -> Result<(), Error> {
    assert_workspace(db, key)?;
    match js_trim(value) {
        "on" => forget_value(db, key, id),
        "off" => store_value(db, key, id, "off", now),
        _ => Err(Error::refused(format!(
            "{id} takes on or off, not {}",
            repr(value)
        ))),
    }
}
