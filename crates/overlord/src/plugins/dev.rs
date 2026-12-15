//! Dev folders (README section 8): local plugin roots an author lists in the host-wide setting `plugins.dev_dirs`
//! (`overlordd.json`, else `$OVERLORD_PLUGIN_DEV_DIRS`), comma separated, each an absolute path or one under `~/`.
//!
//! A dev root is read as it stands, with no install: [`super::loader::Loader::list`] lists it as `<name>@dev`, overlordd
//! serves its `web/` with `no-store`, the session host passes it to every omp session it starts as `--plugin-dir` (so
//! its skills and MCP servers load too, which is omp's own loader), and the `plugin-dev:<id>` change topic moves whenever a
//! file under its `web/` or its `plugin.json` changes, which makes an open frame load again. It is not `plugin:<id>`,
//! the plugin's storage and settings topic: a frame writing its storage must not reload itself.
//!
//! The plugin folders of the personal workspace ([`super::personal`]) are dev folders too, with no setting written.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use overlord_core::{Env, Error};
use serde_json::{Value, json};

use super::personal::{personal_root, plugin_folders};
use crate::config::daemon::daemon_setting;

/// The setting's id, as `overlord config set` takes it.
pub const DEV_DIRS_ID: &str = "plugins.dev_dirs";
/// The environment variable that stands for it.
pub const DEV_DIRS_ENV: &str = "OVERLORD_PLUGIN_DEV_DIRS";
/// The marketplace part of a dev plugin's id: `<name>@dev`.
pub const DEV_MARKETPLACE: &str = "dev";
/// The prefix of a dev plugin's change topic: `plugin-dev:<id>`.
pub const TOPIC_PREFIX: &str = "plugin-dev:";

/// The most files one root's change print reads: a `web/` that holds more is not a folder of static pages.
const MAX_WATCHED_FILES: usize = 5000;

/// A dev plugin's id from its `plugin.json` name.
pub fn dev_id(name: &str) -> String {
    format!("{name}@{DEV_MARKETPLACE}")
}

/// The change topic of the plugin with id `id`.
pub fn topic_of(id: &str) -> String {
    format!("{TOPIC_PREFIX}{id}")
}

fn entries(value: &str) -> impl Iterator<Item = &str> {
    value.split(',').map(str::trim).filter(|e| !e.is_empty())
}

/// Refuses a `plugins.dev_dirs` value that holds an entry which is neither absolute nor under `~/`.
pub fn check_dev_dirs(value: &str) -> Result<(), Error> {
    match entries(value).find(|entry| !Path::new(entry).is_absolute() && !entry.starts_with("~/")) {
        Some(bad) => Err(Error::refused(format!(
            "{DEV_DIRS_ID} takes plugin folders, comma separated, each an absolute path or one under ~/, not {}",
            overlord_core::json::repr(bad)
        ))),
        None => Ok(()),
    }
}

/// The folders of `value`, `~/` resolved against `home`.
fn parse(value: &str, home: &Path) -> Vec<PathBuf> {
    entries(value)
        .map(|entry| match entry.strip_prefix("~/") {
            Some(rest) => home.join(rest),
            None => PathBuf::from(entry),
        })
        .collect()
}

/// The folders `plugins.dev_dirs` names, in its order.
pub fn configured_dev_dirs(env: &Env) -> Result<Vec<PathBuf>, Error> {
    let value = daemon_setting(env, DEV_DIRS_ENV)?.unwrap_or_default();
    check_dev_dirs(&value)?;
    Ok(parse(&value, &env.home()))
}

/// Every dev folder: the configured ones, then each plugin folder of the personal workspace that none of them names.
pub fn dev_dirs(env: &Env) -> Result<Vec<PathBuf>, Error> {
    let mut dirs = configured_dev_dirs(env)?;
    if let Some(root) = personal_root(env) {
        for dir in plugin_folders(&root) {
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
    }
    Ok(dirs)
}

/// What a dev root's change topic is a print of: the name, size and modification time of its `plugin.json` and of every
/// file under its `web/`. A file that cannot be read is left out, so a folder that disappears prints as an empty one.
pub fn change_print(root: &Path) -> Value {
    let mut files = vec![root.join("plugin.json")];
    let mut pending = vec![root.join("web")];
    while let Some(dir) = pending.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.push(path);
            }
        }
        if files.len() > MAX_WATCHED_FILES {
            break;
        }
    }
    files.sort();
    files.truncate(MAX_WATCHED_FILES);
    Value::Array(
        files
            .iter()
            .filter_map(|file| {
                let meta = std::fs::metadata(file).ok()?;
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos().to_string());
                let name = file.strip_prefix(root).unwrap_or(file).to_string_lossy();
                Some(json!([name, meta.len(), mtime]))
            })
            .collect(),
    )
}
