//! Overlord's model catalog ([`crate::catalog`]) as the swarm verbs read it, and the one rule for accepting a
//! model id: valid only when it resolves to one catalog entry, never by a fuzzy match — a bad id like
//! `deepseek-pro-latest` must be refused before a pane is touched, not turn into a shell.

use std::collections::BTreeMap;
use std::path::Path;

use overlord_core::json::repr;
use overlord_core::{Env, Error};
use serde_json::Value;

use crate::catalog::{self, CatalogEntry, CatalogError, resolve_key};
use crate::future::BoxFuture;
use crate::session_files::session::{SessionModel, record_model};

/// The catalog keyed `provider/id`, each with the names of the thinking levels it serves.
pub type Catalog = BTreeMap<String, Vec<String>>;

/// The catalog's entries ([`catalog::load`]), or a refusal naming why it could not be read.
pub async fn fetch_catalog(env: &Env) -> Result<Vec<CatalogEntry>, Error> {
    catalog::load(env)
        .await
        .map(|c| c.entries)
        .map_err(|e| Error::refused(e.to_string()))
}

/// Check a launch selector before committing a workspace or schedule to it. A literal ID wins over a suffix;
/// another provider's matching tail never proves that the requested model exists.
pub(crate) async fn check_launch_selector(
    env: &Env,
    selector: &str,
) -> Result<SessionModel, Error> {
    let picker = fetch_picker(env).await?;
    if picker.contains_key(selector) {
        return Ok(SessionModel {
            model: selector.to_owned(),
            thinking: None,
        });
    }
    let (model, effort) = selector
        .rsplit_once(':')
        .filter(|(_, suffix)| !suffix.is_empty() && !suffix.contains('/'))
        .map_or((selector, None), |(model, suffix)| (model, Some(suffix)));
    let levels = picker.get(model).map(Vec::as_slice);
    let effort = effort.and_then(|suffix| {
        if suffix == "inherit" {
            return None;
        }
        if levels.is_some_and(|levels| levels.iter().any(|level| level == suffix)) {
            return Some(suffix);
        }
        let canonical = crate::model::thinking::ThinkingLevel::parse(suffix)
            .map_or(suffix, |legacy| legacy.name());
        (canonical != "inherit").then_some(canonical)
    });
    require_launch_model(model, effort, levels)?;
    Ok(SessionModel {
        model: model.to_owned(),
        thinking: effort.map(str::to_owned),
    })
}

/// Verify a stored model and effort independently. A literal `id:effort` must never stand in for `id`.
pub(crate) async fn check_launch_choice(env: &Env, choice: &SessionModel) -> Result<(), Error> {
    let picker = fetch_picker(env).await?;
    require_launch_model(
        &choice.model,
        choice.thinking.as_deref(),
        picker.get(&choice.model).map(Vec::as_slice),
    )
}

pub(super) async fn fetch_picker(env: &Env) -> Result<Catalog, Error> {
    catalog::load_picker_catalog(env)
        .await
        .map_err(|e| Error::refused(e.to_string()))
}

fn require_launch_model(
    model: &str,
    effort: Option<&str>,
    levels: Option<&[String]>,
) -> Result<(), Error> {
    let Some(levels) = levels else {
        return Err(Error::refused(format!(
            "unknown model {}: no exact provider/id in OMP's catalog",
            repr(model)
        )));
    };
    if let Some(effort) = effort
        && !levels.iter().any(|level| level == effort)
    {
        return Err(Error::refused(format!(
            "model {} does not offer effort {}",
            repr(model),
            repr(effort)
        )));
    }
    Ok(())
}

/// The catalog as `provider/id` keys, each with the thinking levels it serves. A leading `~` is part of the id,
/// `OpenRouter`'s routing alias, never a disabled mark.
pub fn enabled_models(catalog: &[CatalogEntry]) -> Catalog {
    catalog
        .iter()
        .map(|m| (m.key(), m.thinking.clone()))
        .collect()
}

/// The one catalog key `model` names ([`resolve_key`]): an enabled `provider/id` exactly, or the tail `…/id` of
/// exactly one — which accepts the provider aliases stored models carry while a bare id and a misspelled one are
/// refused.
fn catalog_key<'a, 's>(
    model: &'s str,
    enabled: &'a Catalog,
) -> Result<(&'a str, Option<&'s str>), Error> {
    resolve_key(
        enabled.iter().map(|(key, levels)| (key.as_str(), levels.as_slice())),
        model,
    )
    .map_err(|e| {
            let why = match e {
                CatalogError::NotQualified { .. } => {
                    return Error::refused(format!(
                        "unknown model {}: expect a provider-qualified id",
                        repr(model)
                    ));
                }
                CatalogError::Ambiguous { .. } => "ambiguous",
                _ => "no",
            };
            Error::refused(format!(
                "unknown or disabled model {} ({why} enabled catalog entry); check `overlord config models`",
                repr(model)
            ))
        })
}

/// Refuse a model that resolves to no enabled catalog entry.
pub fn validate_model(model: &str, enabled: &Catalog) -> Result<(), Error> {
    catalog_key(model, enabled).map(|_| ())
}

/// Resolve once from the same OMP listing that validates the selector.
pub(super) fn resolve_enabled(model: &str, enabled: &Catalog) -> Result<SessionModel, Error> {
    let (key, level) = catalog_key(model, enabled)?;
    Ok(resolved_choice(key, level))
}

fn resolved_choice(key: &str, level: Option<&str>) -> SessionModel {
    SessionModel {
        model: key.to_owned(),
        thinking: level.filter(|level| *level != "inherit").map(str::to_owned),
    }
}

/// What a swarm verb resolves a selector to and records in a session file; tests replace both.
pub trait SessionModels: Send + Sync + std::fmt::Debug {
    /// The catalog model `selector` names and its level; refuses a selector the catalog cannot resolve.
    fn resolve<'a>(&'a self, selector: &'a str) -> BoxFuture<'a, SessionModel>;
    /// Make `session` record `want`; the entry types written, none when it already did.
    fn record(&self, session: &Path, want: &SessionModel, now: f64) -> Result<Vec<String>, Error>;
}

/// Resolve against OMP's picker options and record the choice on the session file.
#[derive(Debug, Clone)]
pub struct CatalogModels {
    pub env: Env,
}

impl SessionModels for CatalogModels {
    fn resolve<'a>(&'a self, selector: &'a str) -> BoxFuture<'a, SessionModel> {
        Box::pin(async move {
            let cannot = |why: &dyn std::fmt::Display| {
                Error::refused(format!("cannot run {}: {why}", Value::from(selector)))
            };
            let picker = catalog::load_picker_catalog(&self.env)
                .await
                .map_err(|e| cannot(&e))?;
            let (key, level) = resolve_key(
                picker
                    .iter()
                    .map(|(key, levels)| (key.as_str(), levels.as_slice())),
                selector,
            )
            .map_err(|e| cannot(&e))?;
            Ok(resolved_choice(key, level))
        })
    }

    fn record(&self, session: &Path, want: &SessionModel, now: f64) -> Result<Vec<String>, Error> {
        record_model(session, want, now)
    }
}
