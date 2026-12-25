//! The check of one plugin folder, what `overlord plugin check <dir>` prints and what a dev folder is listed by.
//!
//! A folder is a plugin when its `plugin.json` is a valid Agent Plugins 1.0.0 manifest (omp's own format, checked against
//! the published schema vendored at `contract/plugin/agent-plugins-1.0.0.plugin.schema.json`) whose
//! `extensions["com.les-sherpas.overlord"]` block fits `contract/plugin/v2/manifest.schema.json`, and each screen's
//! `entry` is a file inside `web/`. Every problem comes back as a JSON pointer into `plugin.json` and the rule it broke,
//! never as text to parse.

use std::path::Path;
use std::sync::LazyLock;

use serde_json::Value;

use super::NAMESPACE;
use super::frame::contained_file;
use super::loader::PluginState;
use super::manifest::{self, Checked, ManifestIssue, block_pointer, web_relative};

/// Agent Plugins 1.0.0's `plugin.json` schema, as published at the URL it names as its `$id`.
const AGENT_PLUGINS_SCHEMA: &str =
    include_str!("../../../../contract/plugin/agent-plugins-1.0.0.plugin.schema.json");

static AGENT_PLUGINS_VALIDATOR: LazyLock<Result<jsonschema::Validator, String>> =
    LazyLock::new(|| {
        let schema: Value =
            serde_json::from_str(AGENT_PLUGINS_SCHEMA).map_err(|e| e.to_string())?;
        jsonschema::validator_for(&schema).map_err(|e| e.to_string())
    });

fn issue_at(pointer: &str, message: impl Into<String>) -> ManifestIssue {
    ManifestIssue {
        pointer: pointer.to_owned(),
        message: message.into(),
    }
}

/// What checking a plugin folder found.
#[derive(Debug, Clone, PartialEq)]
pub struct FolderReport {
    /// `plugin.json`'s `name`, when it has a string one.
    pub name: Option<String>,
    pub version: Option<String>,
    pub description: Option<String>,
    pub state: PluginState,
}

impl FolderReport {
    fn invalid(json: Option<&Value>, issues: Vec<ManifestIssue>) -> FolderReport {
        FolderReport {
            state: PluginState::Invalid(issues),
            ..FolderReport::described(json)
        }
    }

    fn described(json: Option<&Value>) -> FolderReport {
        let text = |field: &str| {
            json.and_then(|j| j.get(field))
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        FolderReport {
            name: text("name"),
            version: text("version"),
            description: text("description"),
            state: PluginState::Invalid(Vec::new()),
        }
    }
}

/// The plugin's `plugin.json` as a JSON object; the issue, with an empty pointer, when there is none or it is not one.
pub fn read_plugin_json(root: &Path) -> Result<Value, ManifestIssue> {
    let file = root.join("plugin.json");
    let bytes = std::fs::read(&file)
        .map_err(|e| issue_at("", format!("{} cannot be read: {e}", file.display())))?;
    let json: Value = serde_json::from_slice(&bytes)
        .map_err(|e| issue_at("", format!("plugin.json is not JSON: {e}")))?;
    if json.is_object() {
        Ok(json)
    } else {
        Err(issue_at("", "plugin.json is not a JSON object"))
    }
}

/// The state of `block` (the Overlord block of the plugin at `root`): its schema and rules, then that every screen's
/// entry is a file inside `root/web`.
pub fn block_state(root: &Path, block: &Value) -> PluginState {
    match manifest::check(block) {
        Checked::Ok(manifest) => {
            let web = root.join("web");
            let missing: Vec<ManifestIssue> = manifest
                .screens
                .iter()
                .enumerate()
                .filter(|(_, screen)| {
                    web_relative(&screen.entry)
                        .is_none_or(|inside| contained_file(&web, inside).is_none())
                })
                .map(|(at, screen)| {
                    issue_at(
                        &format!("{}/screens/{at}/entry", block_pointer()),
                        format!(
                            "`{}` is not a file inside the plugin's web/ folder: create it, or fix the path",
                            screen.entry
                        ),
                    )
                })
                .collect();
            if missing.is_empty() {
                PluginState::Ok(manifest)
            } else {
                PluginState::Invalid(missing)
            }
        }
        Checked::Invalid(issues) => PluginState::Invalid(issues),
        Checked::Unsupported(contract) => PluginState::Unsupported(contract),
    }
}

/// Checks the plugin folder `root`: `plugin.json` against Agent Plugins 1.0.0, then its Overlord block by
/// [`block_state`]. A folder with no Overlord block is invalid here: it was named as an Overlord plugin.
pub fn check_folder(root: &Path) -> FolderReport {
    let json = match read_plugin_json(root) {
        Ok(json) => json,
        Err(issue) => return FolderReport::invalid(None, vec![issue]),
    };
    let mut issues = match &*AGENT_PLUGINS_VALIDATOR {
        Ok(validator) => validator
            .iter_errors(&json)
            .map(|e| issue_at(&e.instance_path().to_string(), e.to_string()))
            .collect(),
        Err(why) => vec![issue_at(
            "",
            format!("the Agent Plugins schema does not compile: {why}"),
        )],
    };
    let Some(block) = json.get("extensions").and_then(|e| e.get(NAMESPACE)) else {
        issues.push(issue_at(
            &block_pointer(),
            format!("missing: add the Overlord block under extensions[\"{NAMESPACE}\"]"),
        ));
        return FolderReport::invalid(Some(&json), issues);
    };
    let state = block_state(root, block);
    match (state, issues.is_empty()) {
        (PluginState::Ok(manifest), true) => FolderReport {
            state: PluginState::Ok(manifest),
            ..FolderReport::described(Some(&json))
        },
        (PluginState::Ok(_), false) => FolderReport::invalid(Some(&json), issues),
        (PluginState::Invalid(block_issues), _) => {
            issues.extend(block_issues);
            FolderReport::invalid(Some(&json), issues)
        }
        (unsupported @ PluginState::Unsupported(_), _) => FolderReport {
            state: unsupported,
            ..FolderReport::described(Some(&json))
        },
    }
}
