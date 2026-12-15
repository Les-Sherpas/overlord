//! `overlord doctor` (a bare verb, no db opened by the CLI). `--host` checks this Mac's tools against their pins;
//! otherwise the copy check runs on `--db`. A usage error prints the leaf's usage on stderr, exit 2.

use std::fmt::Write as _;

use overlord_core::Error;

use super::{Ctx, Handler, Output, Registry};
use crate::doctor::fix;
use crate::doctor::host::{
    HostReport, SystemHost, doctor_host, missing_runtime_libraries, missing_runtime_programs,
    render_host, render_runtime_programs,
};
use crate::doctor::{DoctorArgs, doctor};
use crate::tool_pins;

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("doctor", Handler::sync(|ctx| run(&ctx)))
}

fn run(ctx: &Ctx) -> Result<Output, Error> {
    let args = &ctx.args;
    if !args.flag("host") {
        return copy_check(ctx);
    }
    if args.str("db").is_some() || args.flag("json") || args.flag("repair") || args.flag("seed") {
        return Ok(Output::Usage(
            "--host takes only --fix and --tool".to_owned(),
        ));
    }
    let only = args.str("tool");
    if only.is_some() && !args.flag("fix") {
        return Ok(Output::Usage("--tool goes with --fix".to_owned()));
    }
    let host = SystemHost {
        env: ctx.env.clone(),
        exec: ctx.exec.clone(),
    };
    let mut report = doctor_host(&host);
    let mut fixing = String::new();
    let mut failed = false;
    if args.flag("fix") {
        if let Some(tool) = only
            && !report.rows.iter().any(|r| r.tool == tool && r.fixable)
        {
            return Ok(Output::Usage(format!(
                "--tool {tool}: no tool of pins.lock that doctor installs has that name"
            )));
        }
        (fixing, failed) = fix_tools(ctx, &report, only);
        report = doctor_host(&host);
    }
    let lavish = format!("lavish: {}", crate::lavish::status::line(&ctx.env, ctx.now));
    let runtime = render_runtime_programs(
        &missing_runtime_programs(&host),
        &missing_runtime_libraries(&host),
    );
    Ok(Output::Raw {
        out: format!("{fixing}{}\n{lavish}\n{runtime}\n", render_host(&report)),
        err: String::new(),
        code: i32::from(!report.ok || failed),
    })
}

/// The copy check on `--db`.
fn copy_check(ctx: &Ctx) -> Result<Output, Error> {
    let args = &ctx.args;
    let Some(db) = args.str("db") else {
        return Ok(Output::Usage(
            "the following arguments are required: --db (or --host)".to_owned(),
        ));
    };
    let args = DoctorArgs {
        db: db.into(),
        seed: args.flag("seed"),
        repair: args.flag("repair"),
        json: args.flag("json"),
    };
    let live = overlord_db::live_db_path(&ctx.env);
    doctor(&args, ctx.now, &ctx.env, &live).map(Output::Json)
}

/// `--fix`: install every fixable tool of `report` off its pin (`only` that one), each install's line in the text
/// returned (a blank line after them); true when a hard pin's install, or the one `--tool` asked for, failed.
fn fix_tools(ctx: &Ctx, report: &HostReport, only: Option<&str>) -> (String, bool) {
    let mut fixing = String::new();
    let mut failed = false;
    let todo: Vec<String> = report
        .off_pin()
        .filter(|r| r.fixable && only.is_none_or(|t| t == r.tool))
        .map(|r| r.tool.clone())
        .collect();
    for tool in todo {
        let Some(pin) = tool_pins::all().iter().find(|p| p.name == tool) else {
            continue;
        };
        match fix::install(pin, &ctx.env, ctx.exec.as_ref()) {
            Ok(done) => {
                let _ = writeln!(fixing, "fixed: {done}");
            }
            Err(why) => {
                failed |= pin.is_hard() || only.is_some();
                let _ = writeln!(fixing, "FAILED {tool}: {why}");
            }
        }
    }
    if !fixing.is_empty() {
        fixing.push('\n');
    }
    (fixing, failed)
}
