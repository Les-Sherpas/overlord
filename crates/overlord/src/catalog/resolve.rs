//! How a selector names a catalog model, and the thinking levels a model serves. Not fuzzy: Overlord validates every
//! stored model with this rule.

use super::{Catalog, CatalogError};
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
    pub level: Option<String>,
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

/// Try exact ids first, literal then with an effort suffix; only then look for a unique tail match.
/// A suffix is an effort when it names a legacy effort or one OMP advertises for the matched model.
pub fn resolve_key<'a, 's>(
    entries: impl Iterator<Item = Entry<'a>> + Clone,
    selector: &'s str,
) -> Result<(&'a str, Option<&'s str>), CatalogError> {
    let original = selector.trim();
    let literal = original.strip_prefix("omniroute/").unwrap_or(original);
    if !qualified(literal) {
        return Err(CatalogError::NotQualified {
            selector: selector.to_owned(),
        });
    }
    if let Some((key, _)) = entries.clone().find(|(key, _)| *key == literal) {
        return Ok((key, None));
    }
    let suffix = literal
        .rsplit_once(':')
        .filter(|(base, suffix)| qualified(base) && !suffix.is_empty() && !suffix.contains('/'));
    if let Some((base, suffix)) = suffix
        && let Some((key, levels)) = entries.clone().find(|(key, _)| *key == base)
        && let Some(level) = effort(suffix, levels)
    {
        return Ok((key, Some(level)));
    }
    if let Some((key, _)) = find_key(entries.clone(), literal, selector)? {
        return Ok((key, None));
    }
    if let Some((base, suffix)) = suffix
        && let Some((key, levels)) = find_key(entries, base, selector)?
        && let Some(level) = effort(suffix, levels)
    {
        return Ok((key, Some(level)));
    }
    if split(selector).is_none() {
        return Err(CatalogError::NotQualified {
            selector: selector.to_owned(),
        });
    }
    Err(CatalogError::Unknown {
        selector: selector.to_owned(),
    })
}

fn effort<'s>(suffix: &'s str, levels: &[String]) -> Option<&'s str> {
    match ThinkingLevel::parse(suffix) {
        Some(level) => Some(level.name()),
        None => levels.iter().any(|name| name == suffix).then_some(suffix),
    }
}

fn qualified(selector: &str) -> bool {
    selector
        .split_once('/')
        .is_some_and(|(provider, id)| !provider.is_empty() && !id.is_empty())
}

type Entry<'a> = (&'a str, &'a [String]);

fn find_key<'a>(
    entries: impl Iterator<Item = Entry<'a>>,
    base: &str,
    selector: &str,
) -> Result<Option<Entry<'a>>, CatalogError> {
    let mut tail = None;
    let mut ambiguous = Vec::new();
    for entry @ (key, _) in entries {
        if key == base {
            return Ok(Some(entry));
        }
        if key.strip_suffix(base).is_some_and(|p| p.ends_with('/')) {
            if let Some((first, _)) = tail {
                if ambiguous.is_empty() {
                    ambiguous.push(str::to_owned(first));
                }
                ambiguous.push(key.to_owned());
            } else {
                tail = Some(entry);
            }
        }
    }
    if ambiguous.is_empty() {
        Ok(tail)
    } else {
        Err(CatalogError::Ambiguous {
            selector: selector.to_owned(),
            keys: ambiguous,
        })
    }
}

/// The catalog model `selector` names ([`resolve_key`]), and the level it names; an empty selector is the catalog's
/// first model.
pub fn resolve(catalog: &Catalog, selector: &str) -> Result<Resolved, CatalogError> {
    let (entry, level) = if selector.trim().is_empty() {
        (catalog.entries.first().ok_or(CatalogError::NoModel)?, None)
    } else {
        let keys: Vec<String> = catalog.keys().collect();
        let entries = keys
            .iter()
            .zip(&catalog.entries)
            .map(|(key, entry)| (key.as_str(), entry.thinking.as_slice()));
        let (key, level) = resolve_key(entries, selector)?;
        let entry = keys
            .iter()
            .position(|k| k == key)
            .and_then(|at| catalog.entries.get(at))
            .ok_or_else(|| CatalogError::Unknown {
                selector: selector.to_owned(),
            })?;
        (entry, level)
    };
    Ok(Resolved {
        provider: entry.provider.clone(),
        id: entry.id.clone(),
        level: level.map(str::to_owned),
    })
}

/// Legacy CLI effort advisory: a requested ladder level runs at the nearest served tier at or below it, else
/// the lowest served tier. Off, auto and inherit pass through; other OMP options aren't part of this ladder.
pub fn clamp_to(served: &[String], level: ThinkingLevel) -> Option<ThinkingLevel> {
    let Some(asked) = LADDER.iter().position(|l| *l == level) else {
        return Some(level);
    };
    let supports = |l: &ThinkingLevel| served.iter().any(|name| name == l.name());
    LADDER
        .get(..=asked)?
        .iter()
        .rev()
        .find(|l| supports(l))
        .or_else(|| LADDER.iter().find(|l| supports(l)))
        .copied()
}
