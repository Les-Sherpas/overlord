//! How a selector names a catalog model, and the thinking levels a model serves. Not fuzzy: Overlord validates every
//! stored model with this rule.

use super::{Catalog, CatalogEntry, CatalogError};
use crate::model::thinking::ThinkingLevel;

/// The effort ladder, low to high: the levels a model may serve, in the order [`clamp_to`] ranks them.
const LADDER: [ThinkingLevel; 6] = [
    ThinkingLevel::Minimal,
    ThinkingLevel::Low,
    ThinkingLevel::Medium,
    ThinkingLevel::High,
    ThinkingLevel::Xhigh,
    ThinkingLevel::Max,
];

/// The catalog model a selector names, and the level its suffix names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub provider: String,
    pub id: String,
    pub level: Option<ThinkingLevel>,
}

/// `selector` trimmed, a leading `omniroute/` stripped, its `:level` suffix split: the `provider/id` text before the
/// level, and the level. The provider is the text before the first `/`; a `:suffix` after the last `/` is a level only
/// when [`ThinkingLevel::parse`] reads it as one, else it stays part of the id (`~` prefixes and `-latest` aliases are
/// plain id text). `None` for a selector with no provider (a bare id, nothing), an empty provider or an empty id.
pub fn split(selector: &str) -> Option<(String, Option<ThinkingLevel>)> {
    let trimmed = selector.trim();
    let base = trimmed.strip_prefix("omniroute/").unwrap_or(trimmed);
    let (provider, rest) = base.split_once('/')?;
    if provider.is_empty() {
        return None;
    }
    let (id, level) = match rest.rsplit_once(':') {
        Some((head, suffix)) if !suffix.contains('/') => match ThinkingLevel::parse(suffix) {
            Some(level) => (head, Some(level)),
            None => (rest, None),
        },
        _ => (rest, None),
    };
    if id.is_empty() {
        return None;
    }
    Some((format!("{provider}/{id}"), level))
}

/// The one key of `keys` that `selector` names: its `provider/id` ([`split`]) exactly, else the one key ending in
/// `/<provider/id>` (a provider path such as `openrouter/anthropic/…`, or a `~` id, is plain key text). A bare id, an
/// unknown id and an ambiguous tail are refused.
pub fn resolve_key<'a>(
    keys: impl IntoIterator<Item = &'a str>,
    selector: &str,
) -> Result<(String, Option<ThinkingLevel>), CatalogError> {
    let Some((base, level)) = split(selector) else {
        return Err(CatalogError::NotQualified {
            selector: selector.to_owned(),
        });
    };
    let tail = format!("/{base}");
    let mut tails = Vec::new();
    for key in keys {
        if key == base {
            return Ok((base, level));
        }
        if key.ends_with(&tail) {
            tails.push(key.to_owned());
        }
    }
    match <[String; 1]>::try_from(tails) {
        Ok([only]) => Ok((only, level)),
        Err(tails) if tails.is_empty() => Err(CatalogError::Unknown {
            selector: selector.to_owned(),
        }),
        Err(keys) => Err(CatalogError::Ambiguous {
            selector: selector.to_owned(),
            keys,
        }),
    }
}

/// The catalog model `selector` names ([`resolve_key`]), and the level it names; an empty selector is the catalog's
/// first model.
pub fn resolve(catalog: &Catalog, selector: &str) -> Result<Resolved, CatalogError> {
    let (entry, level) = if selector.trim().is_empty() {
        (catalog.entries.first().ok_or(CatalogError::NoModel)?, None)
    } else {
        let keys: Vec<String> = catalog.keys().collect();
        let (key, level) = resolve_key(keys.iter().map(String::as_str), selector)?;
        let entry = keys
            .iter()
            .position(|k| *k == key)
            .and_then(|at| catalog.entries.get(at))
            .ok_or_else(|| CatalogError::Unknown {
                selector: selector.to_owned(),
            })?;
        (entry, level)
    };
    Ok(Resolved {
        provider: entry.provider.clone(),
        id: entry.id.clone(),
        level,
    })
}

/// The levels `entry` serves, low to high. `off` and `auto` are never listed.
pub fn served_levels(entry: &CatalogEntry) -> &[ThinkingLevel] {
    &entry.thinking
}

/// The level `entry` runs when asked `level` ([`clamp_to`] over what it serves).
pub fn clamp(entry: &CatalogEntry, level: ThinkingLevel) -> Option<ThinkingLevel> {
    clamp_to(served_levels(entry), level)
}

/// The level a model serving `served` runs when asked `level`: `level` when served; else the nearest served at or below
/// it, else the lowest served; none when it serves none. `off`, `auto` and `inherit` pass through.
pub fn clamp_to(served: &[ThinkingLevel], level: ThinkingLevel) -> Option<ThinkingLevel> {
    let Some(asked) = LADDER.iter().position(|l| *l == level) else {
        return Some(level);
    };
    let ranked: Vec<(usize, ThinkingLevel)> = LADDER
        .into_iter()
        .enumerate()
        .filter(|(_, l)| served.contains(l))
        .collect();
    ranked
        .iter()
        .rev()
        .find(|(at, _)| *at <= asked)
        .or_else(|| ranked.first())
        .map(|(_, l)| *l)
}
