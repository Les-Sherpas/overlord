//! `overlord doctor` (a bare verb, no db opened by the CLI). `--host` checks this host's tools against their pins;
//! otherwise the copy check runs on `--db`. A usage error prints the leaf's usage on stderr, exit 2.

use overlord_core::Error;

use super::{Ctx, Handler, Output, Registry};
use crate::doctor::host::{
    SystemHost, doctor_host, missing_runtime_libraries, missing_runtime_programs, render_host,
    render_runtime_programs,
};
use crate::doctor::{DoctorArgs, doctor};

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("doctor", Handler::sync(|ctx| run(&ctx)))
}

fn run(ctx: &Ctx) -> Result<Output, Error> {
    let args = &ctx.args;
    if !args.flag("host") {
        return copy_check(ctx);
    }
    if args.str("db").is_some() || args.flag("json") || args.flag("repair") || args.flag("seed") {
        return Ok(Output::Usage("--host takes no other option".to_owned()));
    }
    let host = SystemHost {
        env: ctx.env.clone(),
        exec: ctx.exec.clone(),
    };
    let report = doctor_host(&host);
    let lavish = format!("lavish: {}", crate::lavish::status::line(&ctx.env, ctx.now));
    let runtime = render_runtime_programs(
        &missing_runtime_programs(&host),
        &missing_runtime_libraries(&host),
    );
    Ok(Output::Raw {
        out: format!("{}\n{lavish}\n{runtime}\n", render_host(&report)),
        err: String::new(),
        code: i32::from(!report.ok),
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
