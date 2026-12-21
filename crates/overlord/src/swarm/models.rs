//! Overlord's model catalog ([`crate::catalog`]) as the swarm verbs read it, and the one rule for accepting a
//! model id: valid only when it resolves to one catalog entry, never by a fuzzy match — a bad id like
//! `deepseek-pro-latest` must be refused before a pane is touched, not turn into a shell.

use std::collections::BTreeMap;
use std::path::Path;

use overlord_core::json::repr;
use overlord_core::{Env, Error};
use serde_json::Value;

use crate::catalog::{self, CatalogEntry, CatalogError, clamp_to, resolve_key};
use crate::future::BoxFuture;
use crate::model::thinking::ThinkingLevel;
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

/// What really runs when `model`'s thinking level is one the model does not serve, e.g. `medium → low (model serves
/// low,high,max)`; `None` when it serves it, when no level is named, or for `off`, `inherit` and `auto`. The level is
/// clamped rather than refused ([`clamp_to`]); a model that serves none runs without thinking.
pub fn thinking_note(model: &str, enabled: &Catalog) -> Result<Option<String>, Error> {
    let (key, level) = catalog_key(model, enabled)?;
    let Some(asked) = level.and_then(ThinkingLevel::parse) else {
        return Ok(None);
    };
    if matches!(
        asked,
        ThinkingLevel::Off | ThinkingLevel::Auto | ThinkingLevel::Inherit
    ) {
        return Ok(None);
    }
    let names = enabled.get(key).map_or(&[][..], Vec::as_slice);
    if names.iter().any(|name| name == asked.name()) {
        return Ok(None);
    }
    let runs = clamp_to(names, asked).map_or("off", ThinkingLevel::name);
    let listing = if names.is_empty() {
        "no thinking level".to_owned()
    } else {
        names.join(",")
    };
    Ok(Some(format!(
        "{} → {runs} (model serves {listing})",
        asked.name()
    )))
}

/// What a swarm verb resolves a selector to and records in a session file; tests replace both.
pub trait SessionModels: Send + Sync + std::fmt::Debug {
    /// The catalog model `selector` names and its level; refuses a selector the catalog cannot resolve.
    fn resolve<'a>(&'a self, selector: &'a str) -> BoxFuture<'a, SessionModel>;
    /// Make `session` record `want`; the entry types written, none when it already did.
    fn record(&self, session: &Path, want: &SessionModel, now: f64) -> Result<Vec<String>, Error>;
}

/// The real ones: the catalog [`catalog::load`] reads in `env`, [`record_model`] on the file.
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
            let all = catalog::load(&self.env).await.map_err(|e| cannot(&e))?;
            let resolved = catalog::resolve(&all, selector).map_err(|e| cannot(&e))?;
            let entry = all.entry(&resolved.provider, &resolved.id);
            let thinking = resolved
                .level
                .filter(|level| level != "inherit")
                .map(|name| {
                    let Some(level) = ThinkingLevel::parse(&name) else {
                        return name;
                    };
                    entry
                        .map_or(Some(level), |e| clamp_to(&e.thinking, level))
                        .unwrap_or(ThinkingLevel::Off)
                        .name()
                        .to_owned()
                });
            Ok(SessionModel {
                model: format!("{}/{}", resolved.provider, resolved.id),
                thinking,
            })
        })
    }

    fn record(&self, session: &Path, want: &SessionModel, now: f64) -> Result<Vec<String>, Error> {
        record_model(session, want, now)
    }
}
