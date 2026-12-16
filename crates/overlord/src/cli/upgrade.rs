//! The bare verbs `version` and `upgrade`, and who may hand the upgrade job an upgrade.

use std::sync::{Arc, Mutex};

use overlord_core::Error;
use overlord_core::jobs::USER_PRINCIPAL;
use overlord_core::state::StateDir;
use overlord_core::version::{RELEASE_REPO, read_pin, version_file};
use overlord_db::Db;
use serde_json::{Value, json};

use super::{Ctx, Handler, Output, Registry};
use crate::caller::{Caller, Gate, proven_spawned, require_main};
use crate::locks::lock;
use crate::store::sessions::main_name;
use crate::store::workspaces::list_workspaces;
use crate::upgrade::Fut;
use crate::upgrade::release::{self, Latest, holds};
use crate::upgrade::run::{Identify, UpgradeDeps, real_hand_off, real_last_result, upgrade};
use crate::upgrade::source::UpgradeSource;

pub fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("version", Handler::sync(|ctx| Ok(version(&ctx))))?;
    registry.set("upgrade", Handler::async_fn(upgrade_verb))?;
    Ok(())
}

/// `overlord version`: the installed version and commit, read from the running tree's `version.json` alone, and the
/// newest release: asked of GitHub now (and kept for every reader), or with `--no-fetch` as the last check found it.
fn version(ctx: &Ctx) -> Output {
    let pin = read_pin(&version_file(&ctx.env));
    let state = StateDir::resolve(&ctx.env)
        .ok()
        .map(|s| s.path().to_path_buf());
    let latest: Option<Latest> = match &state {
        Some(state) if !ctx.args.flag("no-fetch") => Some(release::check(
            ctx.exec.as_ref(),
            None,
            state,
            ctx.clock.now(),
        )),
        Some(state) => release::cached(state),
        None => None,
    };
    let newest = latest.as_ref().and_then(|l| l.release.as_ref());
    let up_to_date = match (pin.version.as_deref(), newest) {
        (Some(installed), Some(r)) => Some(holds(installed, &r.version)),
        _ => None,
    };
    Output::Json(json!({
        "installed": pin.version,
        "commit": pin.commit,
        "tag": pin.tag,
        "source": pin.file.to_string_lossy(),
        "why": pin.why,
        "repo": RELEASE_REPO,
        "latest": newest.map(|r| r.version.clone()),
        "latest_tag": newest.map(|r| r.tag.clone()),
        "notes_url": newest.map(|r| r.notes_url.clone()),
        "up_to_date": up_to_date,
        "checked_ts": latest.as_ref().map(|l| l.checked_ts),
        "check_error": latest.as_ref().and_then(|l| l.error.clone()),
    }))
}

/// Who may hand the upgrade job an upgrade: the user's own shell, a caller with no spawn-time name, or the workspace's
/// main session. Any other session is refused, and so is a spawn-time name overlordd's rpc child does not prove: unproven, it is
/// nobody, never the user.
#[derive(Debug)]
struct UpgradeCaller {
    caller: Caller,
}

impl Identify for UpgradeCaller {
    fn by<'a>(&'a self, db: &'a Mutex<Db>) -> Fut<'a, Result<String, Error>> {
        Box::pin(async move {
            let Some(session) = proven_spawned(&self.caller) else {
                if let Some(spawned) = self.caller.claimed_session() {
                    return Err(Error::refused(format!(
                        "{spawned} is not proven here (overlordd's rpc child for it is no ancestor of this process): sessions never upgrade overlord; message the main session, or ask the user"
                    )));
                }
                return Ok(USER_PRINCIPAL.to_owned());
            };
            let workspace = {
                let db = lock(db);
                let mut found = None;
                for w in list_workspaces(&db)? {
                    if main_name(&db, &w.key)? == session {
                        found = Some(w.key);
                        break;
                    }
                }
                found
            };
            let Some(key) = workspace else {
                return Err(Error::refused(format!(
                    "{session} is no workspace's main session: sessions never upgrade overlord; message the main session, or ask the user"
                )));
            };
            require_main(
                db,
                &key,
                &Gate {
                    does: "upgrades overlord",
                    instead: "message the main session, or ask the user",
                },
                &self.caller,
            )?;
            Ok(session)
        })
    }
}

/// `overlord upgrade`: `--ref` / `--check`.
async fn upgrade_verb(ctx: Ctx) -> Result<Output, Error> {
    let deps = UpgradeDeps {
        env: ctx.env.clone(),
        exec: Arc::clone(&ctx.exec),
        clock: Arc::clone(&ctx.clock),
        identify: Arc::new(UpgradeCaller {
            caller: ctx.caller(),
        }),
        hand_off: real_hand_off(Arc::clone(&ctx.clock), UpgradeSource::of_host()),
        source: UpgradeSource::of_host(),
        last_result: real_last_result(UpgradeSource::of_host()),
    };
    let reference = ctx.args.str("ref").unwrap_or("latest").to_owned();
    let out: Value = upgrade(ctx.args.flag("check"), &reference, &deps).await?;
    Ok(Output::Json(out))
}
