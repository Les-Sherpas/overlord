//! What the panel draws from, read in
//! one place for `overlord panel-read` and overlordd's `/snapshot`.
//!
//! Under the light ticket model and the reduced product: the table is `swarm::table::table_json` (no progress, ship,
//! role, peers or derived facts); `coordinators` and `researchers` read `false` (the dispatch roles are gone, so the
//! panel draws neither).

use std::collections::BTreeMap;
use std::path::Path;

use overlord_core::Error;
use overlord_core::state::iso_millis;
use overlord_db::Db;
use serde::Serialize;
use serde_json::Value;

use super::Swarm;
use super::status::{Sections, SwarmStatus, status};
use super::table::{TableJson, table_json};
use crate::config::panel::section_flags;
use crate::config::row::{PANEL_INTERVAL_DEFAULT, PanelFlag, USAGE_RESET_DEFAULT, USAGE_RESETS};
use crate::config::stored::USAGE_RESET;
use crate::cron::index::listing;
use crate::cron::row::ScheduleRow;
use crate::idleness::json::{BlockerJson, blockers_json};
use crate::session_files::entry::{Entry, as_entry, entry_ts, message_of, object_of, tail_lines};
use crate::store::asks::{AskJson, pending_ask_json};
use crate::store::sessions::{ListOptions, list_sessions, main_session, standing_sessions};
use crate::store::stored::{stored_choice, stored_int};
use crate::vocab::{Term, Vocabulary, vocabulary};

/// The panel's own sections: which of them show.
fn sections_of(db: &Db, key: &str, todos_on: bool) -> Result<BTreeMap<PanelFlag, bool>, Error> {
    Ok(section_flags(db, key)?
        .into_iter()
        .map(|(flag, on)| (flag, on && (flag != PanelFlag::Todos || todos_on)))
        .collect())
}

/// How the panel's usage bar reads the pool: from its own start (`absolute`) or from the last reset (`delta`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum UsageReset {
    Absolute,
    Delta,
}

/// What the panel draws from (`panelRead`): the table (closed tickets included), status, the crons, the workspace's
/// words and its sessions' pending asks. The parts that fail read null, as their own failed verbs used to.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PanelRead {
    /// The pending forms of every session, oldest first.
    pub asks: Vec<AskJson>,
    /// Every open Blockers card and task link, oldest first.
    pub blockers: Vec<BlockerJson>,
    pub coordinators: bool,
    pub researchers: bool,
    #[schema(value_type = BTreeMap<String, bool>)]
    pub sections: BTreeMap<PanelFlag, bool>,
    /// Whether `vigie.enabled` is on: the to-do section shows only while this and its own flag are.
    pub vigie: bool,
    /// The workspace's cron rows, Vigie's schedules among them while it is on; null when they cannot be read.
    #[schema(required = true)]
    pub crons: Option<Vec<ScheduleRow>>,
    pub interval: i64,
    #[schema(required = true)]
    pub main_now: Option<MainNow>,
    /// The swarm's status document ([`status`]); null when it cannot be read.
    #[schema(required = true)]
    pub status: Option<SwarmStatus>,
    pub table: TableJson,
    /// The workspace's projects (`store::projects`), open ones first: what the tickets' `project` keys name.
    pub projects: Vec<crate::store::projects::ProjectView>,
    pub usage_reset: UsageReset,
    #[schema(value_type = BTreeMap<String, Term>)]
    pub vocab: Vocabulary,
}

/// `panelRead`. The table alone fails the read; any other part that fails reads null, as its own failed verb used to.
pub async fn panel_read(s: &Swarm, key: &str, now: f64) -> Result<PanelRead, Error> {
    let crons;
    let main_session_file;
    let asks;
    let blockers;
    let sections;
    let todos_on;
    let interval;
    {
        let db = s.db();
        let main = main_session(&db, key)?;
        let mut sessions = vec![main.name.clone()];
        sessions.extend(
            list_sessions(&db, key, now, ListOptions::default())?
                .into_iter()
                .map(|w| w.session.name),
        );
        sessions.extend(standing_sessions(&db, key)?.into_iter().map(|a| a.name));
        asks = pending_ask_json(&db, &sessions)?;
        blockers = blockers_json(&db, key, now)?;
        // The to-dos show only while Vigie, their only store, is on: its switch is the to-do section's master.
        todos_on = crate::vigie::config::enabled(&s.env).unwrap_or(false);
        sections = sections_of(&db, key, todos_on)?;
        crons = listing(&db, key);
        interval = stored_int(&db, key, "panel.interval", PANEL_INTERVAL_DEFAULT)?;
        main_session_file = main.session_file;
    }
    // While Vigie is on, its schedules (the scans', the verdicts') are shown with Overlord's own.
    let crons = match crons {
        Ok(rows) if crate::vigie::config::enabled(&s.env).unwrap_or(false) => {
            Ok(crate::vigie::merge::crons(&s.env, rows).await)
        }
        other => other,
    };
    let main_now = main_now(main_session_file.as_deref().map(Path::new));
    let status = status(s, key, &Sections).await.ok();
    let db = s.db();
    let mut table = table_json(&db, key, true, now)?;
    let projects = crate::store::projects::list(&db, key)?;
    {
        let chantiers = crate::chantiers::view(&db, key, &s.env.home()).chantiers;
        let tickets: Vec<&crate::store::tickets::Ticket> =
            table.subjects.iter().map(|t| &t.ticket).collect();
        let mut offered = crate::store::projects::suggestions(&projects, &tickets, &chantiers);
        for row in &mut table.subjects {
            row.project_suggestion = offered.remove(&row.ticket.slug);
        }
    }
    let usage_reset = match stored_choice(&db, key, USAGE_RESET, USAGE_RESETS, USAGE_RESET_DEFAULT)?
    {
        "delta" => UsageReset::Delta,
        _ => UsageReset::Absolute,
    };
    Ok(PanelRead {
        asks,
        blockers,
        coordinators: false,
        researchers: false,
        sections,
        vigie: todos_on,
        crons: crons.ok(),
        interval,
        main_now,
        status,
        table,
        projects,
        usage_reset,
        vocab: vocabulary(&db, key)?,
    })
}

/// Where the main session's turn stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum MainState {
    Working,
    Asking,
    Idle,
}

/// `MainNow`: working (mid-turn), asking (a blocking `ask` call waits on the user) or idle (her last turn ended).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct MainNow {
    pub state: MainState,
    /// ISO: the turn's start (working, asking), the turn's end (idle); `None` when the tail lacks it.
    #[schema(required = true)]
    pub since: Option<String>,
    /// While working: her newest call's intent, else `tool: subject`, cut short.
    #[schema(required = true)]
    pub doing: Option<String>,
}

/// Characters of an intent the line keeps.
const DOING_CUT: usize = 80;
/// The argument that says what a call was about, first match wins.
const SUBJECT_ARGS: [&str; 5] = ["command", "path", "pattern", "url", "query"];

struct MainCall {
    id: String,
    name: String,
    args: Option<Entry>,
}

fn calls_of(e: &Entry) -> Vec<MainCall> {
    let Some(Value::Array(content)) = message_of(e).get("content") else {
        return Vec::new();
    };
    content
        .iter()
        .filter_map(|block| {
            let b = object_of(block)?;
            if b.get("type").and_then(Value::as_str) != Some("toolCall") {
                return None;
            }
            let id = b.get("id")?.as_str()?.to_owned();
            let args = match b.get("arguments") {
                Some(Value::String(raw)) => serde_json::from_str::<Value>(raw)
                    .ok()
                    .and_then(|v| v.as_object().cloned()),
                Some(raw) => object_of(raw).cloned(),
                None => None,
            };
            let name = b
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("tool")
                .to_owned();
            Some(MainCall { id, name, args })
        })
        .collect()
}

fn role(e: &Entry) -> Option<&str> {
    message_of(e).get("role").and_then(Value::as_str)
}

fn answered(entries: &[Entry], from: usize, id: &str) -> bool {
    entries.iter().skip(from + 1).any(|e| {
        role(e) == Some("toolResult")
            && message_of(e).get("toolCallId").and_then(Value::as_str) == Some(id)
    })
}

fn ended(e: &Entry) -> bool {
    role(e) == Some("assistant")
        && message_of(e).get("stopReason").and_then(Value::as_str) != Some("toolUse")
}

fn is_turn(e: &Entry) -> bool {
    matches!(
        e.get("type").and_then(Value::as_str),
        Some("message" | "custom_message")
    )
}

fn iso_ms(ts: Option<f64>) -> Option<String> {
    ts.and_then(|t| iso_millis(t.floor()).ok())
}

/// UTF-16 code units of `text`, the first `n` (JS `slice(0, n)`).
fn js_cut(text: &str, n: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().take(n).collect();
    String::from_utf16_lossy(&units)
}

fn doing_of(call: Option<&MainCall>) -> Option<String> {
    let call = call?;
    let arg = |k: &str| {
        call.args
            .as_ref()
            .and_then(|a| a.get(k))
            .and_then(Value::as_str)
            .map(overlord_core::json::js_trim)
            .filter(|v| !v.is_empty())
    };
    let text = arg("i").map(str::to_owned).or_else(|| {
        SUBJECT_ARGS
            .iter()
            .find_map(|k| arg(k).map(|v| format!("{}: {v}", call.name)))
    })?;
    Some(js_cut(&text, DOING_CUT))
}

/// The main session's state at the tail of `path`; `None` without a path, an unreadable file, or no message yet.
pub fn main_now(path: Option<&Path>) -> Option<MainNow> {
    let entries: Vec<Entry> = tail_lines(path?)
        .iter()
        .filter_map(|l| as_entry(l))
        .collect();
    let messages: Vec<&Entry> = entries.iter().filter(|e| is_turn(e)).collect();
    let newest_message = *messages.last()?;
    let Some(last) = entries.iter().rposition(|e| role(e) == Some("assistant")) else {
        return Some(MainNow {
            state: MainState::Working,
            since: iso_ms(entry_ts(newest_message)),
            doing: None,
        });
    };
    let assistant = entries.get(last)?;
    let calls = calls_of(assistant);
    let open: Vec<&MainCall> = calls
        .iter()
        .filter(|c| !answered(&entries, last, &c.id))
        .collect();
    if !open.is_empty() {
        let asking = open.iter().any(|c| c.name == "ask");
        return Some(MainNow {
            state: if asking {
                MainState::Asking
            } else {
                MainState::Working
            },
            since: iso_ms(entry_ts(assistant)),
            doing: if asking {
                None
            } else {
                doing_of(open.last().copied())
            },
        });
    }
    let trailing = entries
        .iter()
        .skip(last + 1)
        .any(|e| is_turn(e) && role(e) != Some("assistant"));
    if !trailing && ended(assistant) {
        return Some(MainNow {
            state: MainState::Idle,
            since: iso_ms(entry_ts(assistant)),
            doing: None,
        });
    }
    let start = entries
        .iter()
        .rposition(ended)
        .and_then(|i| entries.iter().skip(i + 1).find(|e| is_turn(e)))
        .and_then(entry_ts);
    Some(MainNow {
        state: MainState::Working,
        since: iso_ms(start),
        doing: doing_of(calls.last()),
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::{MainState, main_now};

    fn session(lines: &[&str]) -> tempfile::NamedTempFile {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), format!("{}\n", lines.join("\n"))).unwrap();
        file
    }

    #[test]
    fn an_open_call_is_working_on_its_intent_and_an_ask_is_asking() {
        let f = session(&[
            r#"{"type":"message","timestamp":"2026-01-01T00:00:00.000Z","message":{"role":"user"}}"#,
            r#"{"type":"message","timestamp":"2026-01-01T00:00:05.500Z","message":{"role":"assistant","stopReason":"toolUse","content":[{"type":"toolCall","id":"c1","name":"bash","arguments":{"command":"  ls -la "}}]}}"#,
        ]);
        let now = main_now(Some(f.path())).unwrap();
        assert_eq!(now.state, MainState::Working);
        assert_eq!(now.doing.as_deref(), Some("bash: ls -la"));
        assert_eq!(now.since.as_deref(), Some("2026-01-01T00:00:05.000Z"));
        let f = session(&[
            r#"{"type":"message","timestamp":"2026-01-01T00:00:05Z","message":{"role":"assistant","stopReason":"toolUse","content":[{"type":"toolCall","id":"c1","name":"ask","arguments":{}}]}}"#,
        ]);
        assert_eq!(main_now(Some(f.path())).unwrap().state, MainState::Asking);
    }

    #[test]
    fn an_ended_turn_is_idle_and_no_message_is_none() {
        let f = session(&[
            r#"{"type":"message","timestamp":"2026-01-01T00:00:09Z","message":{"role":"assistant","stopReason":"stop","content":[]}}"#,
            r#"{"type":"model_usage"}"#,
        ]);
        let now = main_now(Some(f.path())).unwrap();
        assert_eq!(
            (now.state, now.since.as_deref()),
            (MainState::Idle, Some("2026-01-01T00:00:09.000Z"))
        );
        let f = session(&[r#"{"type":"session"}"#]);
        assert_eq!(main_now(Some(f.path())), None);
        assert_eq!(main_now(None), None);
    }
}
