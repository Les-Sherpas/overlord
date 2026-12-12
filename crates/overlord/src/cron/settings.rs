//! The Schedules section of `overlord config get`: the cron table's rows, each written
//! through its own `cron` verb (so the slot's writer and unset answer for none of them).

use overlord_core::json::stringify;
use overlord_core::{Env, Error};
use overlord_db::Db;
use serde_json::Value;

use super::row::{format_row, rows_of};
use crate::config::row::{Applies, Control, Section, Setting, Toggle, VALUE};
use crate::config::settings::SlotSource;
use crate::vocab::Vocabulary;

/// Two rows per schedule: its cron expression (text) and its switch (`cron.<name>.enabled`).
pub fn cron_rows(db: &Db, key: &str) -> Result<Vec<Setting>, Error> {
    let mut out = Vec::new();
    for row in rows_of(db, key)? {
        let stored = format_row(&row)?
            .remove("args")
            .unwrap_or_else(|| Value::Object(serde_json::Map::new()));
        let argv =
            |parts: &[&str]| -> Vec<String> { parts.iter().map(|s| (*s).to_owned()).collect() };
        let name = row.name.as_str();
        out.push(Setting {
            note: format!("queues {}", row.action),
            set: Some(argv(&[
                "cron",
                "add",
                "--project",
                key,
                "--name",
                name,
                "--schedule",
                VALUE,
                "--action",
                &row.action,
                "--args",
                &stringify(&stored),
            ])),
            source: "crons.schedule".to_owned(),
            value: Some(row.schedule.clone()),
            ..Setting::new(
                &format!("cron.{name}"),
                Section::Schedules,
                name,
                Applies::Live,
                Control::Text {
                    secret: false,
                    mono: false,
                },
            )
        });
        out.push(Setting {
            note: "off: overlordd skips it; on: it fires at its next slot".to_owned(),
            toggle: Some(Toggle {
                enabled: row.enabled,
                off: argv(&["cron", "disable", "--project", key, "--name", name]),
                on: argv(&["cron", "enable", "--project", key, "--name", name]),
            }),
            source: "crons.enabled".to_owned(),
            value: Some(if row.enabled { "on" } else { "off" }.to_owned()),
            ..Setting::new(
                &format!("cron.{name}.enabled"),
                Section::Schedules,
                &format!("{name} enabled"),
                Applies::Live,
                Control::Switch,
            )
        });
    }
    Ok(out)
}

/// The Schedules slot: rows only; every row is an own-verb row.
#[derive(Debug)]
pub struct CronSettings;

impl SlotSource for CronSettings {
    fn rows(&self, db: &Db, _env: &Env, key: &str, _v: &Vocabulary) -> Result<Vec<Setting>, Error> {
        cron_rows(db, key)
    }
}
