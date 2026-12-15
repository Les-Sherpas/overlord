//! The bare verbs `version` and `upgrade`, and who may hand the upgrade job an upgrade.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use overlord_core::exec::Exec;
use overlord_core::jobs::USER_PRINCIPAL;
use overlord_core::state::StateDir;
use overlord_core::version::{overlord_root, read_pin, version_file};
use overlord_core::{Env, Error};
use overlord_db::Db;
use serde_json::{Value, json};

use super::{Ctx, Handler, Output, Registry};
use crate::caller::{Caller, Gate, proven_spawned, require_main, spawned_session};
use crate::store::sessions::main_name;
use crate::store::workspaces::list_workspaces;
use crate::upgrade::Fut;
use crate::upgrade::channel::{Channel, host_channel};
use crate::upgrade::release::{self, Latest, holds};
use crate::upgrade::run::{
    Identify, UpgradeDeps, apply_deps, cancel_run, real_hand_off, real_last_result, record_apply,
    rollback_run, upgrade, upgrade_to,
};
use crate::upgrade::runtime::{InstallOptions, install_release};
use crate::upgrade::source::UpgradeSource;

pub fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("version", Handler::sync(|ctx| version(&ctx)))?;
    registry.set("upgrade", Handler::async_fn(upgrade_verb))?;
    Ok(())
}

/// `overlord version`: the installed version and commit, read from the running tree's `version.json` alone, and the
/// newest release on the host's update channel: asked of GitHub now (and kept for every reader), or with
/// `--no-fetch` as the last check of that channel found it.
fn version(ctx: &Ctx) -> Result<Output, Error> {
    let pin = read_pin(&version_file(&ctx.env));
    let state = StateDir::resolve(&ctx.env)
        .ok()
        .map(|s| s.path().to_path_buf());
    let channel = match &state {
        Some(_) => host_channel(&ctx.env)?,
        None => Channel::default(),
    };
    let latest: Option<Latest> = match &state {
        Some(state) if !ctx.args.flag("no-fetch") => Some(release::check(
            ctx.exec.as_ref(),
            &ctx.env,
            None,
            channel,
            state,
            ctx.clock.now(),
        )),
        Some(state) => release::cached(state, channel),
        None => None,
    };
    let newest = latest.as_ref().and_then(|l| l.release.as_ref());
    let up_to_date = match (pin.version.as_deref(), newest) {
        (Some(installed), Some(r)) => Some(holds(installed, &r.version)),
        _ => None,
    };
    Ok(Output::Json(json!({
        "installed": pin.version,
        "commit": pin.commit,
        "tag": pin.tag,
        "source": pin.file.to_string_lossy(),
        "why": pin.why,
        "channel": channel.value(),
        "repo": channel.repo(),
        "latest": newest.map(|r| r.version.clone()),
        "latest_tag": newest.map(|r| r.tag.clone()),
        "notes_url": newest.map(|r| r.notes_url.clone()),
        "up_to_date": up_to_date,
        "checked_ts": latest.as_ref().map(|l| l.checked_ts),
        "check_error": latest.as_ref().and_then(|l| l.error.clone()),
    })))
}

/// Who may hand the upgrade job an upgrade: the user's own shell, a caller with no spawn-time name, or the workspace's
/// main session. Any other session is refused, and so is a spawn-time name overlordd's rpc child does not prove: unproven, it is
/// nobody, never the user.
#[derive(Debug)]
struct UpgradeCaller {
    caller: Caller,
}

fn lock(db: &Mutex<Db>) -> MutexGuard<'_, Db> {
    db.lock().unwrap_or_else(PoisonError::into_inner)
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

/// `overlord upgrade`: `--install` (the installer's step), `--apply` (the upgrade job's own step), `--rollback`,
/// `--cancel`, else `--ref` / `--check`.
async fn upgrade_verb(ctx: Ctx) -> Result<Output, Error> {
    if let Some(tarball) = ctx.args.str("install") {
        // Everything the install needs is taken out of `ctx` first: it is not `Sync`, so no borrow may cross an await.
        let request = install_request(&ctx, tarball)?;
        return install(request).await.map(Output::Json);
    }
    if let Some(request) = ctx.args.str("apply") {
        // In-process, it restarts the core job it may live under: only a process no session runs may do it.
        if spawned_session(&ctx.env).is_some() {
            return Err(Error::refused(
                "--apply is the upgrade job's (it restarts the core job a session runs under): `overlord upgrade --ref` hands it off",
            ));
        }
        let (request, env, clock) = (request.to_owned(), ctx.env.clone(), Arc::clone(&ctx.clock));
        let outcome = upgrade_to(&request, &apply_deps(&env)).await;
        // The row closes with the run: a failed install never leaves it "requested" for a retry to trip on.
        record_apply(&env, &request, &outcome, clock.now());
        return outcome.map(Output::Json);
    }
    let deps = UpgradeDeps {
        env: ctx.env.clone(),
        exec: Arc::clone(&ctx.exec),
        clock: Arc::clone(&ctx.clock),
        identify: Arc::new(UpgradeCaller {
            caller: ctx.caller(),
        }),
        hand_off: real_hand_off(&ctx.env, Arc::clone(&ctx.clock), UpgradeSource::of_host()),
        source: UpgradeSource::of_host(),
        last_result: real_last_result(&ctx.env, UpgradeSource::of_host()),
    };
    let out: Value = if ctx.args.flag("rollback") {
        rollback_run(&deps).await?
    } else if ctx.args.flag("cancel") {
        cancel_run(&deps).await?
    } else {
        let reference = ctx.args.str("ref").unwrap_or("latest").to_owned();
        upgrade(ctx.args.flag("check"), &reference, &deps).await?
    };
    Ok(Output::Json(out))
}

/// What `overlord upgrade --install` runs with, read from the invocation.
struct InstallRequest {
    tarball: PathBuf,
    sums: PathBuf,
    root: PathBuf,
    activate: bool,
    exec: Arc<dyn Exec>,
    /// The bare CLI's environment: `upgrade.step-timeout-seconds` lives in `overlordd.json`.
    env: Env,
}

/// `--install`'s arguments: refused under a session; paths made absolute, `--sums` defaulting beside the tarball.
fn install_request(ctx: &Ctx, tarball: &str) -> Result<InstallRequest, Error> {
    if spawned_session(&ctx.env).is_some() {
        return Err(Error::refused(
            "--install is the installer's: sessions never install overlord's runtime; message the main session",
        ));
    }
    let absolute =
        |p: &str| std::path::absolute(ctx.inputs.client_path(p)?).map_err(Error::internal);
    let tarball = absolute(tarball)?;
    let sums = match ctx.args.str("sums") {
        Some(file) => absolute(file)?,
        None => tarball.with_file_name(release::SUMS),
    };
    let root = match ctx.args.str("root") {
        Some(dir) => absolute(dir)?,
        None => overlord_root(&ctx.env),
    };
    Ok(InstallRequest {
        tarball,
        sums,
        root,
        activate: ctx.args.flag("activate"),
        exec: Arc::clone(&ctx.exec),
        env: ctx.env.clone(),
    })
}

/// `overlord upgrade --install <tarball> [--sums] [--root] [--activate]`: the release verified against its
/// `SHA256SUMS`, installed as `<root>/versions/<X.Y.Z>`, `bin/` linked through `current`, and `current` pointed at it
/// on `--activate`. Nothing restarts: `packaging/macos/install` loads the jobs after.
async fn install(request: InstallRequest) -> Result<Value, Error> {
    let done = install_release(InstallOptions {
        env: &request.env,
        root: &request.root,
        tarball: &request.tarball,
        sums: &request.sums,
        activate: request.activate,
        exec: request.exec.as_ref(),
        lock: None,
    })
    .await?;
    Ok(json!({
        "activated": done.activated,
        "unpacked": done.unpacked,
        "bun": done.bun.to_string_lossy(),
        "commit": done.commit,
        "path": done.path.to_string_lossy(),
        "version": done.version,
    }))
}
