//! `overlord plugin check <dir>`: checks a plugin folder ([`crate::plugins::check::check_folder`]) and prints the report as
//! JSON, `{dir, ok, name, version, state, contract?, errors: [{pointer, message}]}`; exit 1 unless `ok`.

use std::path::Path;

use overlord_core::Error;
use overlord_core::json::dumps;
use serde::Serialize;
use serde_json::to_value;

use super::{Ctx, Handler, Output, Registry};
use crate::plugins::check::{FolderReport, check_folder};
use crate::plugins::loader::PluginState;
use crate::plugins::manifest::ContractVersion;

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("plugin check", Handler::sync(|ctx| check(&ctx)))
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
    let Some(dir) = ctx.args.str("dir") else {
        return Ok(Output::Usage(
            "the following arguments are required: dir".to_owned(),
        ));
    };
    let report = report_of(Path::new(dir), check_folder(Path::new(dir)));
    let out = format!("{}\n", dumps(&to_value(&report).map_err(Error::internal)?));
    Ok(Output::Raw {
        code: i32::from(!report.ok),
        err: String::new(),
        out,
    })
}
