//! What `create` needs on this host, each probed the way `create` itself would reach it: the model catalog and the session
//! host; and Mimic, which the setup connects by its address and key. A failing probe's detail is its own error, verbatim.

use std::sync::Arc;

use overlord_core::{Env, Error};
use serde::Serialize;
use utoipa::ToSchema;

use super::ApiDeps;
use crate::catalog::CatalogEntry;
use crate::config::daemon::{DaemonFile, daemon_setting, write_private};
use crate::mimic::state::Standing;
use crate::rpc::backend::BoxFuture;
use crate::swarm::models::fetch_catalog;

/// What reads the model catalog; absent, Overlord's own catalog.
pub type CatalogFn = Arc<dyn Fn() -> BoxFuture<'static, Vec<CatalogEntry>> + Send + Sync>;

/// The catalog, through `seam` when one is given, else [`fetch_catalog`] in `env`.
pub async fn read_catalog(env: &Env, seam: Option<&CatalogFn>) -> Result<Vec<CatalogEntry>, Error> {
    match seam {
        Some(read) => read().await,
        None => fetch_catalog(env).await,
    }
}

/// The enabled models' `provider/id` keys, in the catalog's order, each once.
pub fn model_keys(catalog: &[CatalogEntry]) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for entry in catalog {
        let key = format!("{}/{}", entry.provider, entry.id);
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

/// The enabled models whose provider cannot force a tool call, in the catalog's order, once each: offered, and marked
/// "validated after the call" where a row asks for one.
pub fn no_tool_choice(catalog: &[CatalogEntry]) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for entry in catalog.iter().filter(|entry| !entry.supports_tool_choice) {
        let key = format!("{}/{}", entry.provider, entry.id);
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

/// What a probe looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub enum CheckId {
    #[serde(rename = "session-host")]
    SessionHost,
    #[serde(rename = "models")]
    Models,
}

/// One probe: its id, whether it passed, and its count or its error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Check {
    pub detail: String,
    #[schema(inline)]
    pub id: CheckId,
    pub ok: bool,
}

/// Every probe, whether all passed, and Mimic as overlordd reaches it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Preflight {
    pub checks: Vec<Check>,
    pub ok: bool,
    #[schema(inline)]
    pub mimic: Standing,
    /// `mimic.url`, when set.
    #[serde(rename = "mimicUrl", skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub mimic_url: Option<String>,
    /// `OVERLORD_ADMIN_CONTACT`: a link to whoever hands out a Mimic address and key, when one is set.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub contact: Option<String>,
}

fn probe(id: CheckId, ran: Result<String, Error>) -> Check {
    match ran {
        Ok(detail) => Check {
            detail,
            id,
            ok: true,
        },
        Err(e) => Check {
            detail: e.message().to_owned(),
            id,
            ok: false,
        },
    }
}

/// The host's readiness for `create`: the session host answers, and the catalog lists a model; and how Mimic stands.
/// Mimic is probed beside the host (a Mimic that hangs delays only the models check, which needs its answer): the
/// models check says Mimic's own words when it is not set up, not answering or refusing its key, since a catalog an
/// older `models.yml` still lists is no model Mimic serves.
pub async fn preflight(deps: &ApiDeps, catalog: Option<&CatalogFn>) -> Preflight {
    let host = async {
        let homes = deps.rpc.homes().await?;
        Ok(format!("{} session homes", homes.len()))
    };
    let models = async {
        let mimic = crate::mimic::state::probe(&deps.env).await;
        let counted = async {
            if let (
                Standing::Unconfigured
                | Standing::Unreachable
                | Standing::Refused
                | Standing::NoAccount,
                Some(detail),
            ) = (mimic.standing, &mimic.detail)
            {
                return Err(Error::refused(detail.clone()));
            }
            let count = model_keys(&read_catalog(&deps.env, catalog).await?).len();
            if count == 0 {
                return Err(Error::refused(format!(
                    "no model: Mimic at {} lists none; add a provider in Mimic",
                    mimic.url.as_deref().unwrap_or("its address")
                )));
            }
            Ok(format!("{count} models"))
        }
        .await;
        (counted, mimic)
    };
    let (host, (models, mimic)) = tokio::join!(host, models);
    let checks = vec![
        probe(CheckId::SessionHost, host),
        probe(CheckId::Models, models),
    ];
    let ok = checks.iter().all(|c| c.ok);
    let contact = daemon_setting(&deps.env, "OVERLORD_ADMIN_CONTACT")
        .ok()
        .flatten()
        .map(|c| c.trim().to_owned())
        .filter(|c| !c.is_empty());
    Preflight {
        checks,
        ok,
        mimic: mimic.standing,
        mimic_url: mimic.url,
        contact,
    }
}

/// Check `key` against Mimic at `url` (its `/v1/models`), then keep both (`mimic.url` in `overlordd.json`, the key in
/// `<state>/mimic-key`) and write `models.yml` from the list. Refused, nothing kept, when the address or the key does not fit,
/// Mimic refuses the key, nothing answers there, or it serves no model.
pub async fn connect_mimic(env: &Env, url: &str, key: &str) -> Result<(), Error> {
    let config = crate::mimic::config::MimicConfig {
        url: crate::mimic::config::normalize_url(url)?,
        key: crate::mimic::config::checked_key(key)?.to_owned(),
    };
    let listed = crate::mimic::Gateway::with(config.clone(), env)?
        .models()
        .await
        .map_err(Error::from)?;
    if listed.is_empty() {
        return Err(Error::refused(format!(
            "Mimic at {} took the key but serves no model: add a provider in Mimic",
            config.url
        )));
    }
    keep_pair(env, &config)?;
    crate::mimic::models_yml::write_listed(env, &config.url, &listed)?;
    Ok(())
}

/// Keep `config`'s key and address as a pair: when the address cannot be written, the key file is put back as it was (or
/// removed when there was none), so an address is never left beside a key meant for another Mimic.
fn keep_pair(env: &Env, config: &crate::mimic::config::MimicConfig) -> Result<(), Error> {
    let file = crate::mimic::config::key_file(env)?;
    let previous = match std::fs::read(&file) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            return Err(Error::internal(format!(
                "the Mimic key cannot be read ({}): {e}",
                file.display()
            )));
        }
    };
    crate::mimic::config::write_key(env, &config.key)?;
    let Err(e) = DaemonFile::of(env).write(crate::mimic::config::URL_SETTING, &config.url) else {
        return Ok(());
    };
    let restored = match previous {
        Some(bytes) => write_private(&file, &bytes),
        None => std::fs::remove_file(&file).map_err(Error::from),
    };
    Err(match restored {
        Ok(()) => e,
        Err(r) => Error::internal(format!(
            "{}; and the previous Mimic key could not be put back: {}",
            e.message(),
            r.message()
        )),
    })
}
