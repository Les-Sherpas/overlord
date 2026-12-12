//! `overlord omp`: the omp Overlord's sessions run on, contained (`crate::omp`), for what only its terminal UI does:
//! `/login`, `/mcp` OAuth logins (`/mcp reauth`, `/mcp unauth`), `/mcp list`. MCP logins are omp's, kept in its
//! `agent.db`: Settings › MCP servers drives the same omp login flow. No Overlord extension loads: they serve sessions. Its `overlord` MCP server (the managed entry
//! of `mcp.json`) is overlordd's `/api/mcp`, which lists no tool to an omp that is no session: [`overlordd_vars`] gives
//! it the URL and a token to connect with.

use std::collections::BTreeMap;
use std::io::ErrorKind;

use overlord_core::state::StateDir;
use overlord_core::{Env, Error};

use super::{Ctx, Output};

/// The two variables the managed `overlord` entry expands (`crate::omp::MCP_URL`, `MCP_AUTHORIZATION`): the shell's
/// own when it holds both (a session's, or a client's), else overlordd's URL with the API token this host's overlordd
/// keeps in `<state dir>/api-token`. None when no overlordd ever ran here: the entry's placeholders then stay literal
/// and omp reports that one server as failed, which costs nothing else.
fn overlordd_vars(env: &Env) -> Result<BTreeMap<String, String>, Error> {
    let held = |name: &str| env.get(name).is_some_and(|v| !v.is_empty());
    if held("OVERLORD_URL") && held("OVERLORD_TOKEN") {
        return Ok(BTreeMap::new());
    }
    let file = StateDir::resolve(env)?.api_token_file();
    let token = match std::fs::read_to_string(&file) {
        Ok(text) => text.trim().to_owned(),
        Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
        Err(e) => return Err(Error::internal(format!("{}: {e}", file.display()))),
    };
    if token.is_empty() {
        return Ok(BTreeMap::new());
    }
    Ok(BTreeMap::from([
        ("OVERLORD_URL".to_owned(), crate::bind::overlord_url(env)),
        ("OVERLORD_TOKEN".to_owned(), token),
    ]))
}

/// The contained omp, ready to run: its overlay, the containment variables, `OVERLORD_EXE` = `exe`, overlordd's URL and
/// token when the shell holds none, and the inherited profile variables removed.
pub(crate) fn command(env: &Env, exe: &str) -> Result<std::process::Command, Error> {
    let launch = crate::omp::ensure(env, exe, false)?;
    let overlordd = overlordd_vars(env)?;
    let (program, args) = launch
        .argv
        .split_first()
        .ok_or_else(|| Error::internal("omp: no program"))?;
    let mut command = std::process::Command::new(program);
    command
        .args(args)
        .env_clear()
        .envs(env.vars())
        .envs(&overlordd)
        .envs(&launch.env);
    for name in &launch.unset {
        command.env_remove(name);
    }
    Ok(command)
}

pub fn run(ctx: &Ctx) -> Result<Output, Error> {
    let exe = std::env::current_exe()
        .map_err(|e| Error::internal(format!("overlord's own executable: {e}")))?;
    let mut command = command(&ctx.env, &exe.to_string_lossy())?;
    let status = command.status().map_err(|e| {
        Error::internal(format!(
            "omp ({}): {e}",
            command.get_program().to_string_lossy()
        ))
    })?;
    Ok(Output::Exit(status.code().unwrap_or(1)))
}
