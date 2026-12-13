//! The settings page while Vigie is on: Vigie owns the to-do settings, and its rows (`GET /v1/settings`) join
//! Overlord's, each drawn where Overlord decides: the scout model among the model rows, its prompts in Task prompts
//! beside Overlord's (Sessions tab), the delivery settings in the Vigie section, and every other row (the scouts'
//! switches, sources, limits) in the Scouts section, both on the Integrations tab. Vigie off or down, the page shows
//! Overlord's rows alone (§12 D11).
//!
//! It also merges what the snapshot and the status read from Vigie (§4.9): the scouts' state ([`scouts`]), the schedules
//! next to Overlord's own ([`crons`]), the change counter the stream fingerprints ([`generation`]), and the `vigie.url`
//! row's health line ([`health_row`]).

use overlord_core::Env;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use crate::config::row::{Section, SettingRow, Tab};

use super::client::{Caller, Request};
use super::forward::forward;
use super::verbs::{owns_schedule, schedules};
use crate::cron::row::ScheduleRow;
use crate::cron::run::RunView;

/// How far Vigie's clock may be from overlordd's before the Settings row says so, in seconds (§7).
pub const SKEW_WARN: f64 = 60.0;

/// The prompts whose text Vigie owns.
pub const PROMPTS: [&str; 3] = ["reply-draft", "scout-scan", "calendar-order"];

/// Vigie's old Voice prompt row: the Voice is Overlord's own setting now (`prompts::voice`), so Vigie's row is not drawn.
const LEGACY_VOICE_ROW: &str = "prompt.voice";

/// The model rows Vigie owns, in the order the page draws them.
const MODEL_ROWS: [&str; 3] = ["scout.model", "models.default", "replies.model"];

/// The delivery settings: where Vigie sends what it announces. They belong to the Vigie section.
const DELIVERY_PREFIX: &str = "delivery.";

/// Vigie's settings besides the model rows, the delivery settings and the prompts.
const SCOUT_ROWS: [&str; 10] = [
    "scout.fetch-limit",
    "scout.slack-max-calls",
    "scout.backfill-days",
    "scout.sources",
    "scout.add",
    "scout.whatsapp",
    "scout.imessage",
    "scout.slack",
    "scout.ntfy-url",
    "scout.ntfy-topic",
];

/// Whether Vigie owns the setting `id`: its writes forward to `/v1/settings/{id}`.
pub fn owned(id: &str) -> bool {
    MODEL_ROWS.contains(&id)
        || SCOUT_ROWS.contains(&id)
        || id.starts_with("scout.source.")
        || id.starts_with(DELIVERY_PREFIX)
        || id
            .strip_prefix("prompt.")
            .is_some_and(|prompt| PROMPTS.contains(&prompt))
}

/// The section and tab the page draws a row of Vigie's in.
fn place(id: &str) -> (Section, Tab) {
    if MODEL_ROWS.contains(&id) {
        (Section::Models, Tab::Sessions)
    } else if id.starts_with("prompt.") {
        // Vigie's prompts are one-shot prompts no session reads: Task prompts, beside Overlord's own.
        (Section::TaskPrompts, Tab::Sessions)
    } else if id.starts_with(DELIVERY_PREFIX) {
        (Section::Vigie, Tab::Integrations)
    } else {
        (Section::Scouts, Tab::Integrations)
    }
}

/// `words` naming the workspace as Overlord's own rows do: `--project <key>` after the verb's words, unless they name one
/// already. Vigie's rows name none, since its settings belong to no workspace.
fn words_in_workspace(words: &mut Vec<String>, key: &str) {
    if words.iter().any(|w| w == "--project") {
        return;
    }
    let at = words
        .iter()
        .position(|w| w.starts_with('-'))
        .unwrap_or(words.len());
    words.splice(at..at, ["--project".to_owned(), key.to_owned()]);
}

/// A row of Vigie's with the argv of its editors naming the workspace, as the page's rows do.
pub fn in_workspace_row(row: &mut SettingRow, key: &str) {
    let row = &mut row.row;
    for words in [
        &mut row.set,
        &mut row.unset,
        &mut row.remove,
        &mut row.stdin_set,
    ]
    .into_iter()
    .flatten()
    {
        words_in_workspace(words, key);
    }
    if let Some(toggle) = &mut row.toggle {
        words_in_workspace(&mut toggle.on, key);
        words_in_workspace(&mut toggle.off, key);
    }
}

/// The page's rows: `overlord`'s in their order, then each of `vigie`'s in Vigie's order, drawn in the section and on
/// the tab [`place`] gives it. `vigie` none, as when Vigie is off or does not answer: Overlord's rows alone.
pub fn merge(
    overlord: Vec<SettingRow>,
    vigie: Option<Vec<SettingRow>>,
    key: &str,
) -> Vec<SettingRow> {
    let mut out = overlord;
    for mut row in vigie.unwrap_or_default() {
        if row.row.id == LEGACY_VOICE_ROW {
            continue;
        }
        in_workspace_row(&mut row, key);
        (row.row.section, row.tab) = place(&row.row.id);
        out.push(row);
    }
    out
}

/// Vigie's JSON answer to `GET /v1<path>`: none when Vigie does not answer, answers anything but 2xx or does not answer
/// JSON; the reason is logged.
async fn read(env: &Env, path: &str) -> Option<Value> {
    if !super::config::enabled(env).unwrap_or(false) {
        return None;
    }
    let request = Request {
        caller: Some(&Caller::Service),
        ..Request::get(path)
    };
    match forward(env, &request, false).await {
        Ok(answer) if answer.ok() => {
            let json = answer.json();
            if json.is_none() {
                tracing::warn!("Vigie's {path} is not JSON");
            }
            json
        }
        Ok(answer) => {
            tracing::warn!("Vigie's {path} answered {}", answer.status);
            None
        }
        Err(e) => {
            tracing::info!("Vigie's {path} not read: {}", e.message());
            None
        }
    }
}

/// One source Vigie scouts, switched on, as `status.scouts` lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct ScoutItem {
    pub source: String,
    /// The next scan its schedule fires; none while its row is absent or disabled.
    #[serde(default)]
    #[schema(required = true)]
    pub next_scan: Option<String>,
    pub run: RunView,
    #[serde(default)]
    #[schema(required = true)]
    pub scan_start_ts: Option<String>,
    #[serde(default)]
    #[schema(required = true)]
    pub scan_end_ts: Option<String>,
}

/// Vigie's scouts, as `status.scouts` lists them (`GET /v1/scouts`); none when Vigie does not answer. A row that does
/// not fit the contract is logged and left out.
pub async fn scouts(env: &Env) -> Option<Vec<ScoutItem>> {
    let Value::Array(rows) = read(env, "/scouts").await? else {
        tracing::warn!("Vigie's scouts are not a list");
        return None;
    };
    Some(
        rows.into_iter()
            .filter_map(|row| {
                serde_json::from_value(row)
                    .inspect_err(|e| tracing::warn!("Vigie's scout row does not fit: {e}"))
                    .ok()
            })
            .collect(),
    )
}

/// `schedules` of the workspace, Overlord's own `scout-scan:*` and `notify-sync` rows out and Vigie's in, by name.
/// `vigie` none, as when Vigie does not answer: Overlord's other rows alone.
pub fn merge_crons(
    overlord: Vec<ScheduleRow>,
    vigie: Option<Vec<ScheduleRow>>,
) -> Vec<ScheduleRow> {
    let mut rows: Vec<ScheduleRow> = overlord
        .into_iter()
        .filter(|row| !owns_schedule(&row.name))
        .collect();
    rows.extend(vigie.unwrap_or_default());
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    rows
}

/// The workspace's cron rows `overlord` with Vigie's in place of its own `scout-scan:*` and `notify-sync` ones.
pub async fn crons(env: &Env, overlord: Vec<ScheduleRow>) -> Vec<ScheduleRow> {
    let vigie = match schedules(env, &Caller::Service).await {
        Ok(rows) => rows,
        Err(e) => {
            tracing::warn!("Vigie's schedules not listed: {}", e.message());
            None
        }
    };
    merge_crons(overlord, vigie)
}

/// Vigie's change counter (`GET /v1/todos/generation`); none when Vigie does not give one.
pub async fn generation(env: &Env) -> Option<i64> {
    read(env, "/todos/generation")
        .await?
        .get("generation")
        .and_then(Value::as_i64)
}

/// Vigie as `GET /v1/health` and `GET /v1/scouts` found it, or why they did not.
#[derive(Debug, Clone, PartialEq)]
pub struct Health {
    pub health: Result<Value, String>,
    pub scouts: Option<Vec<ScoutItem>>,
}

/// Vigie's health and scouts, read together.
pub async fn health(env: &Env) -> Health {
    let health = async {
        let request = Request {
            caller: Some(&Caller::Service),
            ..Request::get("/health")
        };
        match forward(env, &request, false).await {
            Ok(answer) => answer
                .json()
                .ok_or_else(|| format!("Vigie's health answered {}", answer.status)),
            Err(e) => Err(e.message().to_owned()),
        }
    };
    let (health, scouts) = tokio::join!(health, scouts(env));
    Health { health, scouts }
}

/// The `vigie.url` row with what Vigie says of itself (§7): its health on the note (the scheduler, the outbox's
/// pending and stuck events, each scout's last scan) and, ahead of the row's standing `warning`, why to look: Vigie not
/// answering, events stuck, its clock more than [`SKEW_WARN`] seconds from `now`. The other rows stay as they are.
pub fn health_row(rows: &mut [SettingRow], found: &Health, now: f64) {
    let Some(SettingRow { row, .. }) = rows.iter_mut().find(|r| r.row.id == super::config::URL_ROW)
    else {
        return;
    };
    let mut warnings = Vec::new();
    let mut lines = Vec::new();
    match &found.health {
        Err(why) => warnings.push(why.clone()),
        Ok(health) => {
            let text = |name: &str| health.get(name).and_then(Value::as_str);
            let count = |name: &str| {
                health
                    .get("outbox")
                    .and_then(|o| o.get(name))
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
            };
            let version = text("version").unwrap_or("?");
            let scheduler = text("scheduler").unwrap_or("?");
            lines.push(format!("Vigie {version}, scheduler {scheduler}."));
            let (pending, stuck) = (count("pending"), count("stuck"));
            lines.push(format!("Outbox: {pending} pending, {stuck} stuck."));
            if stuck > 0 {
                let events = if stuck == 1 { "event" } else { "events" };
                warnings.push(format!("{stuck} {events} stuck"));
            }
            if let Some(theirs) = health.get("now").and_then(Value::as_f64) {
                let off = (theirs - now).abs();
                if off > SKEW_WARN {
                    warnings.push(format!("Vigie clock off by {}s", off.round()));
                }
            }
        }
    }
    if let Some(scouts) = &found.scouts {
        let scans: Vec<String> = scouts
            .iter()
            .map(|s| {
                format!(
                    "{} {}",
                    s.source,
                    s.scan_end_ts.as_deref().unwrap_or("never")
                )
            })
            .collect();
        if !scans.is_empty() {
            lines.push(format!("Last scans: {}.", scans.join(", ")));
        }
    }
    if !lines.is_empty() {
        row.note = if row.note.is_empty() {
            lines.join(" ")
        } else {
            format!("{} {}", row.note, lines.join(" "))
        };
    }
    if !warnings.is_empty() {
        let mut warning = warnings.join("; ");
        if let Some(standing) = &row.warning {
            warning = format!("{warning}. {standing}");
        }
        row.warning = Some(warning);
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::unwrap_used)]
mod tests {
    use super::{PROMPTS, in_workspace_row, merge, owned};
    use crate::config::row::{Applies, Control, Section, Setting, SettingRow, Tab, Toggle};

    fn ids(rows: &[SettingRow]) -> Vec<&str> {
        rows.iter().map(|r| r.row.id.as_str()).collect()
    }

    #[test]
    fn owns_the_todo_rows_and_leaves_overlord_its_own() {
        for id in [
            "scout.model",
            "models.default",
            "replies.model",
            "scout.source.slack",
            "scout.add",
            "delivery.ntfy-url",
            "prompt.reply-draft",
        ] {
            assert!(owned(id), "{id}");
        }
        assert!(!owned("prompt.voice"), "the Voice is Overlord's own");
        for id in [
            "vigie.enabled",
            "vigie.url",
            "prompt.worker",
            "panel.section.todos",
            "mimic.url",
        ] {
            assert!(!owned(id), "{id}");
        }
    }

    fn row(id: &str, section: Section, tab: Tab, note: &str) -> SettingRow {
        SettingRow {
            row: Setting {
                note: note.to_owned(),
                ..Setting::new(id, section, id, Applies::Live, Control::text())
            },
            tab,
            changed: false,
            visible: true,
        }
    }

    #[test]
    fn draws_overlord_s_rows_first_then_each_of_vigie_s_in_its_place() {
        let overlord: Vec<SettingRow> = [
            "mimic.url",
            "titles.model",
            "schedule.x",
            "vigie.enabled",
            "prompt.worker",
            "prompt.footprint-rank",
        ]
        .iter()
        .map(|id| row(id, Section::Capacity, Tab::Sessions, "own"))
        .collect();
        let vigie: Vec<SettingRow> = [
            "scout.model",
            "models.default",
            "replies.model",
            "scout.source.slack",
            "scout.add",
            "delivery.ntfy-url",
            "prompt.voice",
            "prompt.scout-scan",
        ]
        .iter()
        .map(|id| row(id, Section::Capacity, Tab::Sessions, "vigie"))
        .collect();
        let merged = merge(overlord.clone(), Some(vigie), "/w");
        assert_eq!(
            ids(&merged),
            [
                "mimic.url",
                "titles.model",
                "schedule.x",
                "vigie.enabled",
                "prompt.worker",
                "prompt.footprint-rank",
                "scout.model",
                "models.default",
                "replies.model",
                "scout.source.slack",
                "scout.add",
                "delivery.ntfy-url",
                "prompt.scout-scan",
            ]
        );
        // Overlord's own rows are untouched; each of Vigie's takes the section and the tab its place gives it.
        assert_eq!(merged[..6], overlord[..]);
        let placed: Vec<(&str, Section, Tab)> = merged[6..]
            .iter()
            .map(|r| (r.row.id.as_str(), r.row.section, r.tab))
            .collect();
        assert_eq!(
            placed,
            [
                ("scout.model", Section::Models, Tab::Sessions),
                ("models.default", Section::Models, Tab::Sessions),
                ("replies.model", Section::Models, Tab::Sessions),
                ("scout.source.slack", Section::Scouts, Tab::Integrations),
                ("scout.add", Section::Scouts, Tab::Integrations),
                ("delivery.ntfy-url", Section::Vigie, Tab::Integrations),
                ("prompt.scout-scan", Section::TaskPrompts, Tab::Sessions),
            ]
        );
        assert!(merged[6..].iter().all(|r| r.row.note == "vigie"));
        // Vigie off or down: Overlord's own rows alone.
        assert_eq!(merge(overlord.clone(), None, "/w"), overlord);
    }

    #[test]
    fn each_of_vigie_s_prompts_written_in_its_own_prompts_section_lands_in_task_prompts() {
        for prompt in PROMPTS {
            let id = format!("prompt.{prompt}");
            // Vigie names its section `Prompts` and its tab `prompts`; overlordd has neither.
            let written = serde_json::json!({
                "id": id, "section": "Prompts", "label": prompt, "value": "text", "source": "vigie",
                "applies": "live", "note": "", "control": {"k": "prompt"}, "tab": "prompts",
                "changed": false, "visible": true,
            });
            let read: SettingRow = serde_json::from_value(written).unwrap();
            assert_eq!(
                (read.row.section, read.tab),
                (Section::TaskPrompts, Tab::Sessions)
            );
            let merged = merge(Vec::new(), Some(vec![read]), "/w");
            let drawn = serde_json::to_value(&merged[0]).unwrap();
            assert_eq!(
                (&drawn["section"], &drawn["tab"]),
                (
                    &serde_json::json!("Task prompts"),
                    &serde_json::json!("sessions")
                ),
                "{id}"
            );
        }
    }

    #[test]
    fn vigie_s_typed_argv_name_the_workspace_too() {
        let mut one = row("scout.source.slack", Section::Scouts, Tab::Integrations, "");
        one.row.set = Some(vec!["config".into(), "set".into(), "--value".into()]);
        one.row.unset = Some(vec!["config".into(), "--project".into(), "/other".into()]);
        one.row.remove = Some(
            ["scout", "remove", "--source", "slack"]
                .map(String::from)
                .to_vec(),
        );
        one.row.toggle = Some(Toggle {
            enabled: true,
            on: ["scout", "enable", "--source", "slack"]
                .map(String::from)
                .to_vec(),
            off: vec!["scout".into(), "disable".into()],
        });
        in_workspace_row(&mut one, "/w");
        assert_eq!(
            one.row.remove,
            Some(
                ["scout", "remove", "--project", "/w", "--source", "slack"]
                    .map(String::from)
                    .to_vec()
            )
        );
        assert_eq!(
            one.row.toggle.map(|t| t.off),
            Some(
                ["scout", "disable", "--project", "/w"]
                    .map(String::from)
                    .to_vec()
            )
        );
        assert_eq!(
            one.row.set,
            Some(
                ["config", "set", "--project", "/w", "--value"]
                    .map(String::from)
                    .to_vec()
            )
        );
        assert_eq!(
            one.row.unset,
            Some(["config", "--project", "/other"].map(String::from).to_vec())
        );
    }
}
