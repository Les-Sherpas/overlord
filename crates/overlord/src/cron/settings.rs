//! The Schedules section of `overlord config get`: the cron table's system rows, each written
//! through its own `cron` verb. The user's own schedules (`cron::user`) are the Schedules page's, not a setting.

use overlord_core::Error;
use overlord_core::json::stringify;
use overlord_db::Db;
use serde_json::Value;

use super::row::{format_row, rows_of};
use super::user::SCHEDULE_ACTION;
use crate::config::row::{Applies, Control, Section, Setting, Toggle, VALUE};

/// Two rows per system schedule: its cron expression (text) and its switch (`cron.<name>.enabled`).
pub fn cron_rows(db: &Db, key: &str) -> Result<Vec<Setting>, Error> {
    let mut out = Vec::new();
    for row in rows_of(db, key)?
        .into_iter()
        .filter(|r| r.action != SCHEDULE_ACTION)
    {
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
                Section::Automation,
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
                Section::Automation,
                &format!("{name} enabled"),
                Applies::Live,
                Control::Switch,
            )
        });
    }
    Ok(out)
}
