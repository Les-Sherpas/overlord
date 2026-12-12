//! A plugin's settings (README sections 2 and 7): the plugin declares them in its manifest's `settings[]`, the user sets
//! them per workspace in Settings → Plugins, and the plugin reads them with `settings.get`. A value lives in the
//! workspace's `settings` table under `plugin.<plugin id>.<key>`, as text in the form [`stored_text`] gives.
//!
//! A stored value that no longer fits its declaration (the plugin was upgraded) reads as the declared default.

use std::collections::BTreeMap;

use overlord_core::Error;
use overlord_db::Db;
use regex::Regex;
use serde_json::{Number, Value};

use super::manifest::SettingDecl;
use crate::store::stored::{forget_value, store_value, stored_with_prefix};

/// The `settings` table's id for `key` of plugin `plugin_id`.
pub fn setting_id(plugin_id: &str, key: &str) -> String {
    format!("plugin.{plugin_id}.{key}")
}

impl SettingDecl {
    /// The declared default, when there is one.
    pub fn default_json(&self) -> Option<Value> {
        Some(self.default_value()).filter(|v| !v.is_null())
    }

    fn default_value(&self) -> Value {
        match self {
            SettingDecl::Text { default, .. } | SettingDecl::Choice { default, .. } => {
                default.clone().map_or(Value::Null, Value::String)
            }
            SettingDecl::Number { default, .. } => default
                .and_then(Number::from_f64)
                .map_or(Value::Null, Value::Number),
            SettingDecl::Switch { default, .. } => default.map_or(Value::Null, Value::Bool),
        }
    }
}

/// `value` checked against what `decl` declares; the text that is stored for it, or what is wrong with it.
pub fn stored_text(decl: &SettingDecl, value: &Value) -> Result<String, String> {
    let key = decl.key();
    match (decl, value) {
        (SettingDecl::Text { pattern, max, .. }, Value::String(text)) => {
            if let Some(max) = max
                && u32::try_from(text.chars().count()).map_or(true, |n| n > *max)
            {
                return Err(format!("`{key}` is at most {max} characters"));
            }
            if let Some(pattern) = pattern {
                let re = Regex::new(pattern).map_err(|e| {
                    format!("`{key}` declares a pattern that is not a regular expression: {e}")
                })?;
                if !re.is_match(text) {
                    return Err(format!("`{key}` must match {pattern}"));
                }
            }
            Ok(text.clone())
        }
        (SettingDecl::Number { min, max, step, .. }, Value::Number(n)) => {
            let v = n
                .as_f64()
                .filter(|v| v.is_finite())
                .ok_or_else(|| format!("`{key}` is not a finite number"))?;
            if v < *min || v > *max {
                return Err(format!("`{key}` is between {min} and {max}"));
            }
            if *step > 0.0 {
                let steps = (v - min) / step;
                if (steps - steps.round()).abs() > 1e-9 {
                    return Err(format!("`{key}` moves by {step} from {min}"));
                }
            }
            Ok(n.to_string())
        }
        (SettingDecl::Switch { .. }, Value::Bool(on)) => Ok(on.to_string()),
        (SettingDecl::Choice { options, .. }, Value::String(choice)) => {
            if options.iter().any(|o| &o.value == choice) {
                Ok(choice.clone())
            } else {
                let allowed: Vec<&str> = options.iter().map(|o| o.value.as_str()).collect();
                Err(format!("`{key}` is one of {}", allowed.join(", ")))
            }
        }
        (SettingDecl::Text { .. } | SettingDecl::Choice { .. }, _) => {
            Err(format!("`{key}` is text"))
        }
        (SettingDecl::Number { .. }, _) => Err(format!("`{key}` is a number")),
        (SettingDecl::Switch { .. }, _) => Err(format!("`{key}` is true or false")),
    }
}

/// The value `stored` text means for `decl`, when it still fits the declaration.
fn read_stored(decl: &SettingDecl, stored: &str) -> Option<Value> {
    let value = match decl {
        SettingDecl::Text { .. } | SettingDecl::Choice { .. } => Value::String(stored.to_owned()),
        SettingDecl::Number { .. } => serde_json::from_str(stored).ok()?,
        SettingDecl::Switch { .. } => Value::Bool(stored.parse().ok()?),
    };
    stored_text(decl, &value).ok().map(|_| value)
}

/// Every declared setting's value in `workspace`: the stored one, else the declared default, else null.
pub fn read_all(
    db: &Db,
    workspace: &str,
    plugin_id: &str,
    decls: &[SettingDecl],
) -> Result<BTreeMap<String, Value>, Error> {
    let rows = stored_with_prefix(db, workspace, &setting_id(plugin_id, ""))?;
    Ok(decls
        .iter()
        .map(|decl| {
            let stored = rows.get(&setting_id(plugin_id, decl.key()));
            let value = stored
                .and_then(|text| read_stored(decl, text))
                .unwrap_or_else(|| decl.default_value());
            (decl.key().to_owned(), value)
        })
        .collect())
}

/// Why a setting write was refused.
#[derive(Debug)]
pub enum SettingError {
    /// The plugin declares no such key.
    NoSuchKey(String),
    /// The value does not fit the declaration.
    Invalid(String),
    Db(Error),
}

impl From<Error> for SettingError {
    fn from(e: Error) -> SettingError {
        SettingError::Db(e)
    }
}

/// Sets `key` of plugin `plugin_id` in `workspace` to `value`, or back to its default when `value` is `None`.
pub fn write(
    db: &Db,
    workspace: &str,
    plugin_id: &str,
    decls: &[SettingDecl],
    key: &str,
    value: Option<&Value>,
    now: f64,
) -> Result<(), SettingError> {
    let decl = decls
        .iter()
        .find(|d| d.key() == key)
        .ok_or_else(|| SettingError::NoSuchKey(key.to_owned()))?;
    let id = setting_id(plugin_id, key);
    match value {
        Some(value) => {
            let text = stored_text(decl, value).map_err(SettingError::Invalid)?;
            store_value(db, workspace, &id, &text, now)?;
        }
        None => forget_value(db, workspace, &id)?,
    }
    Ok(())
}
