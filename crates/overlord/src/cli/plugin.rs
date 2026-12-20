//! `overlord plugin check|lint|screenshot <dir>`, the verbs of a plugin's author (an agent writing one included).
//! `check` runs [`crate::plugins::check::check_folder`] and prints `{dir, ok, name, version, state, contract?,
//! errors: [{pointer, message}]}`, exit 1 unless `ok`; `lint` ([`crate::plugins::lint`]) prints the findings in
//! `web/`; `screenshot` ([`crate::plugins::screenshot`]) renders the screens to PNGs.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use overlord_core::Error;
use overlord_core::json::dumps;
use overlord_core::state::StateDir;
use serde::Serialize;
use serde_json::to_value;

use super::{Ctx, Handler, Output, Registry};
use crate::plugins::check::{FolderReport, check_folder};
use crate::plugins::lint::lint_folder;
use crate::plugins::loader::PluginState;
use crate::plugins::manifest::ContractVersion;
use crate::plugins::screenshot::{Rig, Scheme, capture, find_chrome, kit_dir};

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("plugin check", Handler::sync(|ctx| check(&ctx)))?;
    registry.set("plugin lint", Handler::sync(|ctx| lint(&ctx)))?;
    registry.set("plugin screenshot", Handler::async_fn(screenshot))
}

/// The folder the verb names: an absolute path as it is, a relative one against the client's working directory.
fn folder(ctx: &Ctx) -> Result<PathBuf, Error> {
    let dir = ctx
        .args
        .str("dir")
        .ok_or_else(|| Error::refused("the following arguments are required: dir"))?;
    let given = Path::new(dir);
    Ok(match (&ctx.inputs.cwd, given.is_absolute()) {
        (Some(cwd), false) => Path::new(cwd).join(given),
        _ => given.to_path_buf(),
    })
}

#[derive(Debug, Serialize)]
struct IssueReport {
    pointer: String,
    message: String,
}

/// What `plugin check` prints.
#[derive(Debug, Serialize)]
struct CheckReport {
    dir: String,
    ok: bool,
    name: Option<String>,
    version: Option<String>,
    /// `ok`, `invalid` (see `errors`) or `unsupported` (the plugin needs a newer contract, named in `contract`).
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    contract: Option<ContractVersion>,
    errors: Vec<IssueReport>,
}

fn report_of(dir: &Path, found: FolderReport) -> CheckReport {
    let (state, contract, errors) = match found.state {
        PluginState::Ok(_) => ("ok", None, Vec::new()),
        PluginState::Invalid(issues) => (
            "invalid",
            None,
            issues
                .into_iter()
                .map(|i| IssueReport {
                    pointer: i.pointer,
                    message: i.message,
                })
                .collect(),
        ),
        PluginState::Unsupported(contract) => ("unsupported", Some(contract), Vec::new()),
    };
    CheckReport {
        dir: dir.display().to_string(),
        ok: state == "ok",
        name: found.name,
        version: found.version,
        state,
        contract,
        errors,
    }
}

fn check(ctx: &Ctx) -> Result<Output, Error> {
    let dir = folder(ctx)?;
    let report = report_of(&dir, check_folder(&dir));
    let out = format!("{}\n", dumps(&to_value(&report).map_err(Error::internal)?));
    Ok(Output::Raw {
        code: i32::from(!report.ok),
        err: String::new(),
        out,
    })
}

fn lint(ctx: &Ctx) -> Result<Output, Error> {
    let report = lint_folder(&folder(ctx)?);
    let out = format!("{}\n", dumps(&to_value(&report).map_err(Error::internal)?));
    Ok(Output::Raw {
        code: i32::from(!report.ok),
        err: String::new(),
        out,
    })
}

/// The window's width and height in CSS pixels: a Chrome window below 200 or above 4000 is a typo.
fn side(ctx: &Ctx, key: &str, default: u32) -> Result<u32, Error> {
    match ctx.args.int(key) {
        None => Ok(default),
        Some(n) => u32::try_from(n)
            .ok()
            .filter(|n| (200..=4000).contains(n))
            .ok_or_else(|| Error::refused(format!("--{key} takes 200 to 4000 pixels; not {n}"))),
    }
}

async fn screenshot(ctx: Ctx) -> Result<Output, Error> {
    let dir = folder(&ctx)?;
    let schemes = Scheme::parse(ctx.args.str("scheme").unwrap_or("light"))?;
    let size = (side(&ctx, "width", 420)?, side(&ctx, "height", 800)?);
    let answers = match ctx.args.str("answers") {
        None => serde_json::Map::new(),
        Some(file) => {
            let text = std::fs::read_to_string(file)
                .map_err(|e| Error::refused(format!("--answers {file}: {e}")))?;
            match serde_json::from_str(&text) {
                Ok(serde_json::Value::Object(answers)) => answers,
                _ => {
                    return Err(Error::refused(format!(
                        "--answers {file} must hold a JSON object of operation name to value, e.g. {{\"tickets.list\": []}}"
                    )));
                }
            }
        }
    };
    let rig = Rig {
        exec: Arc::clone(&ctx.exec),
        chrome: find_chrome(&ctx.env)?,
        kit_dir: kit_dir(&ctx.env)?,
        out_dir: StateDir::resolve(&ctx.env)?.path().join("plugin-shots"),
        no_sandbox: rustix::process::geteuid().is_root(),
        stamp: format!("{:.0}", ctx.now),
        answers,
        live: ctx.args.flag("live"),
    };
    let report = capture(&rig, &dir, ctx.args.str("screen"), &schemes, size).await?;
    let out = format!("{}\n", dumps(&to_value(&report).map_err(Error::internal)?));
    Ok(Output::Raw {
        code: i32::from(!report.rendered),
        err: String::new(),
        out,
    })
}
