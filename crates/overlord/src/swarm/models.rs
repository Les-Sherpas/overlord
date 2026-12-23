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
use crate::role_models::RoleLaunch;
use crate::session_files::session::{SessionModel, record_model};
use crate::store::sessions::RecordedModel;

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
    launch_selector(&fetch_picker(env).await?, selector)?
        .ok_or_else(|| unknown_launch_model(split_launch_selector(selector).0))
}

/// Dispatch accepts legacy selectors OMP itself can resolve, including bare IDs and models absent from the picker.
/// Only persist an exact pair when the picker confirms it. An unsupported effort on a known model is a refusal.
pub(super) async fn dispatch_launch_choice(
    env: &Env,
    selector: &str,
) -> Result<Option<SessionModel>, Error> {
    if !selector.contains('/') {
        return Ok(None);
    }
    match fetch_picker(env).await {
        Ok(picker) => launch_selector(&picker, selector),
        Err(Error::Refused { .. }) => Ok(None),
        Err(e) => Err(e),
    }
}

fn split_launch_selector(selector: &str) -> (&str, Option<&str>) {
    selector
        .rsplit_once(':')
        .filter(|(_, suffix)| !suffix.is_empty() && !suffix.contains('/'))
        .map_or((selector, None), |(model, suffix)| (model, Some(suffix)))
}

fn launch_selector(picker: &Catalog, selector: &str) -> Result<Option<SessionModel>, Error> {
    if picker.contains_key(selector) {
        return Ok(Some(resolved_choice(selector, None)));
    }
    let (model, effort) = split_launch_selector(selector);
    let Some(levels) = picker.get(model).map(Vec::as_slice) else {
        return Ok(None);
    };
    let effort = effort.and_then(|suffix| {
        if suffix == "inherit" {
            return None;
        }
        if levels.iter().any(|level| level == suffix) {
            return Some(suffix);
        }
        let canonical = crate::model::thinking::ThinkingLevel::parse(suffix)
            .map_or(suffix, |legacy| legacy.name());
        (canonical != "inherit").then_some(canonical)
    });
    require_launch_model(model, effort, Some(levels))?;
    Ok(Some(resolved_choice(model, effort)))
}

/// Verify a stored model and effort independently. A literal `id:effort` must never stand in for `id`.
pub(crate) async fn check_launch_choice(env: &Env, choice: &SessionModel) -> Result<(), Error> {
    check_choice_in_picker(&fetch_picker(env).await?, choice)
}

pub(crate) fn check_choice_in_picker(picker: &Catalog, choice: &SessionModel) -> Result<(), Error> {
    require_launch_model(
        &choice.model,
        choice.thinking.as_deref(),
        picker.get(&choice.model).map(Vec::as_slice),
    )
}

/// Verify an exact choice for an inference route that still sends a single selector.
pub(crate) async fn check_encoded_choice(env: &Env, choice: &SessionModel) -> Result<(), Error> {
    let picker = fetch_picker(env).await?;
    check_choice_in_picker(&picker, choice)?;
    if let Some(effort) = &choice.thinking {
        let selector = format!("{}:{effort}", choice.model);
        if picker.contains_key(&selector) {
            return Err(Error::refused(format!(
                "ambiguous model selector {}: it now also names a literal model; choose the model and effort again",
                repr(&selector),
            )));
        }
    }
    Ok(())
}

pub(crate) async fn fetch_picker(env: &Env) -> Result<Catalog, Error> {
    catalog::load_picker_catalog(env)
        .await
        .map_err(|e| Error::refused(e.to_string()))
}

fn require_launch_model(
    model: &str,
    effort: Option<&str>,
    levels: Option<&[String]>,
) -> Result<(), Error> {
    let levels = levels.ok_or_else(|| unknown_launch_model(model))?;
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

fn unknown_launch_model(model: &str) -> Error {
    Error::refused(format!(
        "unknown model {}: no exact provider/id in OMP's catalog",
        repr(model)
    ))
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
    let choice = resolved_choice(key, level);
    check_choice_in_picker(enabled, &choice)?;
    Ok(choice)
}

/// A temporary move needs a rollback pair, not a legacy selector that might resolve differently next time.
pub(crate) async fn override_back(
    saved: Option<RecordedModel<'_>>,
    inherited: impl FnOnce() -> Result<RoleLaunch, Error>,
    env: &Env,
    live: impl Future<Output = Result<Option<SessionModel>, Error>>,
) -> Result<Option<SessionModel>, Error> {
    let configured = match saved {
        Some(RecordedModel::Exact { model, effort }) if qualified_id(model) => {
            return Ok(Some(resolved_choice(model, effort)));
        }
        Some(RecordedModel::Legacy(model)) if qualified_id(model) => fetch_picker(env)
            .await
            .and_then(|picker| resolve_enabled(model, &picker))
            .map(Some),
        Some(_) => Ok(None),
        None => inherited()?
            .launch_with_provenance(env)
            .await
            .map(|(choice, exact)| choice.filter(|choice| exact && qualified_id(&choice.model))),
    };
    let refusal = match configured {
        Ok(Some(choice)) => return Ok(Some(choice)),
        Ok(None) => None,
        Err(e @ Error::Refused { .. }) => Some(e),
        Err(e) => return Err(e),
    };
    // A bare selector or an inherited setting that no longer resolves can be replaced only by live evidence.
    match live.await {
        Ok(Some(choice)) if qualified_id(&choice.model) => Ok(Some(choice)),
        Ok(_) => refusal.map_or(Ok(None), Err),
        Err(e) => match refusal {
            Some(refusal) => Err(Error::refused(format!(
                "{}; cannot read the running model: {}",
                refusal.message(),
                e.message()
            ))),
            None => Err(e),
        },
    }
}

fn qualified_id(model: &str) -> bool {
    model
        .split_once('/')
        .is_some_and(|(provider, id)| !provider.is_empty() && !id.is_empty())
}

fn resolved_choice(key: &str, level: Option<&str>) -> SessionModel {
    SessionModel {
        model: key.to_owned(),
        thinking: level.filter(|level| *level != "inherit").map(str::to_owned),
    }
}

/// What a swarm verb resolves a selector to and records in a session file; tests replace both.
pub trait SessionModels: Send + Sync + std::fmt::Debug {
    /// Validate a stored exact ID and effort against OMP without retrying as a legacy selector.
    fn validate_choice<'a>(&'a self, choice: &'a SessionModel) -> BoxFuture<'a, ()>;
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
    fn validate_choice<'a>(&'a self, choice: &'a SessionModel) -> BoxFuture<'a, ()> {
        Box::pin(check_launch_choice(&self.env, choice))
    }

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
            let choice = resolved_choice(key, level);
            require_launch_model(
                key,
                choice.thinking.as_deref(),
                picker.get(key).map(Vec::as_slice),
            )
            .map_err(|why| cannot(&why))?;
            Ok(choice)
        })
    }

    fn record(&self, session: &Path, want: &SessionModel, now: f64) -> Result<Vec<String>, Error> {
        record_model(session, want, now)
    }
}
