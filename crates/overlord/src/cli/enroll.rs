//! `overlord client enroll`: on overlordd's host, a token of the user's for one client, written where that client reads
//! it (`~/.config/overlord/client.json`, 0600) with the URL that reaches overlordd. The client file of another machine
//! is this file copied there, `url` pointing at overlordd's tailnet name.

use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;

use overlord_core::{Env, Error};
use overlord_db::Db;
use serde_json::json;

use super::{Ctx, Handler, Output, Registry};
use crate::bind::overlord_url;
use crate::client::{Endpoint, client_file, env_session};
use crate::store::tokens::mint_user_token;

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("client enroll", Handler::sync(|ctx| enroll(&ctx)))
}

/// A new the user token named `--name`, with `--url` (default overlordd's own: `OVERLORD_URL`, else its loopback port),
/// written to `--file` (default this home's client file); the token never reaches stdout. Refused in a session's
/// session: the token is the user's.
fn enroll(ctx: &Ctx) -> Result<Output, Error> {
    if let Some(session) = env_session(&ctx.env) {
        return Err(Error::refused(format!(
            "only the user enrolls a client, from their own shell (you are {session}): a client token is theirs"
        )));
    }
    let name = ctx.required("name")?;
    let url = ctx
        .args
        .str("url")
        .map_or_else(|| overlord_url(&ctx.env), str::to_owned);
    let file = match ctx.args.str("file") {
        Some(file) => file.into(),
        None => client_file(&ctx.env)
            .ok_or_else(|| Error::refused("no HOME: pass --file for the client file"))?,
    };
    let endpoint = Endpoint {
        url,
        token: mint_user_token(ctx.db()?, name, ctx.now)?,
    };
    write_client_file(&file, &endpoint)?;
    Ok(Output::Json(json!({
        "enrolled": name,
        "url": endpoint.url,
        "file": file.to_string_lossy(),
    })))
}

/// The client name overlordd enrolls its own host's shell under.
pub const HOST_CLIENT: &str = "overlordd's host";

/// At overlordd's start: its own host's client file, when that home has none, so the user's shell and `supervise.sh`
/// there reach overlordd from the first start of a release whose `overlord` is a client. An existing file is kept.
pub fn enroll_host(db: &Db, env: &Env, now: f64) -> Result<(), Error> {
    let Some(file) = client_file(env) else {
        return Ok(());
    };
    if file.exists() {
        return Ok(());
    }
    let endpoint = Endpoint {
        url: overlord_url(env),
        token: mint_user_token(db, HOST_CLIENT, now)?,
    };
    write_client_file(&file, &endpoint)
}

/// `endpoint` written to `file`, 0600, atomically.
fn write_client_file(file: &Path, endpoint: &Endpoint) -> Result<(), Error> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temp = file.with_extension("json.tmp");
    // A stale temp file would keep its own mode through a truncate: it goes, and the new one is created 0600.
    match std::fs::remove_file(&temp) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)?;
    out.write_all(format!("{}\n", serde_json::to_string_pretty(endpoint)?).as_bytes())?;
    out.sync_all()?;
    std::fs::rename(&temp, file)?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use overlord_core::Env;
    use overlord_db::testdb;

    use super::enroll_host;
    use crate::client::{Endpoint, client_file};
    use crate::store::tokens::{TokenOwner, token_owner};

    #[test]
    fn overlordd_enrolls_its_hosts_client_once_and_keeps_an_existing_file() {
        let home = tempfile::tempdir().unwrap();
        let env = Env::empty()
            .with("HOME", home.path().to_string_lossy())
            .with("OVERLORD_API_PORT", "17999");
        let db = testdb();
        enroll_host(&db, &env, 1.0).unwrap();
        let file = client_file(&env).unwrap();
        let written: Endpoint =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(
            (
                written.url.as_str(),
                std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
                token_owner(&db, &written.token).unwrap()
            ),
            (
                "http://127.0.0.1:17999",
                0o600,
                Some(TokenOwner::User {
                    name: super::HOST_CLIENT.into()
                })
            )
        );
        std::fs::write(&file, "kept").unwrap();
        enroll_host(&db, &env, 2.0).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "kept");
    }
}
