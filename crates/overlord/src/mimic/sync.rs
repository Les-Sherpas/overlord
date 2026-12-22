//! Keeping `<agent dir>/models.yml` current: [`sync`] asks Mimic and writes the file; [`MimicPass`] (the boot loop's `mimic`
//! pass) runs it at the first round, when `mimic.url` or the key changes, and once [`SYNC_EVERY`] has passed; [`boot`] runs
//! the one-off upgrade and a first write at overlordd's start. A Mimic that cannot be asked leaves the last file. A node
//! writes it from the hub its enrollment named instead ([`sync_with`], `crate::node::run`).

use std::time::Duration;

use overlord_core::Env;

use super::config::{self, MimicConfig};
use super::error::MimicError;
use super::gateway::{Gateway, ModelInfo};
use super::models_yml::{self, Written};
use super::upgrade;
use crate::daemon::boot::Pass;
use crate::rpc::backend::BoxFuture;
use crate::swarm::Swarm;

/// How long Mimic's list is trusted while `mimic.url` and the key stay as they are.
pub const SYNC_EVERY: Duration = Duration::from_secs(300);

/// What one [`sync`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// `mimic.url` or the key is not set: nothing to write.
    NotConfigured,
    /// The file now lists this many models.
    Written(usize),
    /// The file already listed these.
    Unchanged(usize),
    /// The last file stays, and why.
    Kept(String),
}

impl std::fmt::Display for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Outcome::NotConfigured => f.write_str("not written: Mimic is not set up"),
            Outcome::Written(n) => write!(f, "written: {n} models"),
            Outcome::Unchanged(n) => write!(f, "unchanged: {n} models"),
            Outcome::Kept(why) => write!(f, "kept: {why}"),
        }
    }
}

/// Ask Mimic for its models and write `models.yml` from them.
pub async fn sync(env: &Env) -> Outcome {
    match config::load(env) {
        Ok(config) => sync_configured(env, &config).await,
        Err(MimicError::NotConfigured { .. }) => Outcome::NotConfigured,
        Err(e) => Outcome::Kept(e.report()),
    }
}

/// Ask the hub the node's enrollment named, whatever `mimic.url` says.
pub async fn sync_with(env: &Env, config: MimicConfig) -> Outcome {
    sync_listed(env, &config, |models| {
        models_yml::write_listed(env, &config.url, models)
    })
    .await
}

async fn sync_configured(env: &Env, config: &MimicConfig) -> Outcome {
    sync_listed(env, config, |models| {
        let writing = crate::models_file::writing();
        if config::load(env)? != *config {
            return Err(MimicError::Config(
                "Mimic configuration changed while reading its models".to_owned(),
            ));
        }
        models_yml::write_listed_locked(env, &config.url, models, writing)
    })
    .await
}

async fn sync_listed(
    env: &Env,
    config: &MimicConfig,
    publish: impl FnOnce(&[ModelInfo]) -> Result<Written, MimicError>,
) -> Outcome {
    let listed = match Gateway::with(config.clone(), env) {
        Ok(gateway) => gateway.models().await,
        Err(e) => Err(e),
    };
    match listed {
        Ok(listed) if listed.is_empty() => {
            Outcome::Kept(format!("Mimic at {} lists no model", config.url))
        }
        Ok(listed) => match publish(&listed) {
            Ok(Written::Written) => Outcome::Written(listed.len()),
            Ok(Written::Unchanged) => Outcome::Unchanged(listed.len()),
            Err(e) => Outcome::Kept(e.report()),
        },
        Err(e) => Outcome::Kept(e.report()),
    }
}

/// overlordd's start: the one-off upgrade from an older `models.yml`, then a first write.
pub async fn boot(env: &Env) {
    match upgrade::run(env).await {
        upgrade::Outcome::Taken(url) => {
            tracing::info!("overlordd: mimic.url and its key taken from models.yml: {url}");
        }
        upgrade::Outcome::Failed(why) => tracing::info!("overlordd: mimic upgrade: {why}"),
        upgrade::Outcome::Skipped(_) => {}
    }
    if let Outcome::Kept(why) = sync(env).await {
        tracing::info!("overlordd: models.yml kept: {why}");
    }
}

/// The boot loop's `mimic` pass: [`sync`] when due. It remembers the configuration it last wrote from and when, and the
/// last reason it kept the file, so a Mimic that stays down is logged once.
#[derive(Debug, Default)]
pub struct MimicPass {
    last: Option<(MimicConfig, f64)>,
    told: Option<String>,
}

impl MimicPass {
    /// Log why `models.yml` is kept, unless it was the last reason told.
    fn tell(&mut self, why: String) {
        if self.told.as_deref() != Some(why.as_str()) {
            tracing::info!("overlordd: models.yml kept: {why}");
            self.told = Some(why);
        }
    }
}

impl Pass for MimicPass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let current = match config::load(&s.env) {
                Ok(current) => current,
                Err(MimicError::NotConfigured { .. }) => return Ok(()),
                Err(e) => {
                    self.tell(e.report());
                    return Ok(());
                }
            };
            let now = s.now();
            let due = match &self.last {
                Some((last, at)) => *last != current || now - *at >= SYNC_EVERY.as_secs_f64(),
                None => true,
            };
            if !due {
                return Ok(());
            }
            match sync_configured(&s.env, &current).await {
                Outcome::Written(n) => {
                    tracing::info!(
                        "overlordd: models.yml written: {n} models from {}",
                        current.url
                    );
                    self.last = Some((current, now));
                    self.told = None;
                }
                Outcome::Unchanged(_) => {
                    self.last = Some((current, now));
                    self.told = None;
                }
                Outcome::Kept(why) => self.tell(why),
                Outcome::NotConfigured => {}
            }
            Ok(())
        })
    }
}
