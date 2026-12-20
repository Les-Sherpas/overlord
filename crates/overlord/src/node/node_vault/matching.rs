//! Which items a search returns (spec section 4): an exact title match, case-insensitive, returns only that item (all
//! of them when several share the title); otherwise up to [`SEARCH_ITEMS_MAX`] items, best match first. And which
//! items a grant covers ([`Scope`]): a search finds only those, a resolve reads only their refs.

use overlord_node_proto::vault::{FoundItem, SEARCH_ITEMS_MAX};

use super::blacklist::{Blacklist, ItemIds};

/// How well `title` matches `query`, lower better: 0 the same title, 1 it starts with the query, 2 it holds it, 3 it
/// holds each of its words; none when it matches none of these.
pub fn score(title: &str, query: &str) -> Option<u8> {
    let (title, query) = (title.to_lowercase(), query.trim().to_lowercase());
    if query.is_empty() {
        None
    } else if title == query {
        Some(0)
    } else if title.starts_with(&query) {
        Some(1)
    } else if title.contains(&query) {
        Some(2)
    } else if query.split_whitespace().all(|word| title.contains(word)) {
        Some(3)
    } else {
        None
    }
}

/// The positions in `titles` a search for `query` returns, in their order of answer.
pub fn pick(titles: &[&str], query: &str) -> Vec<usize> {
    let mut scored: Vec<(u8, usize, &str, usize)> = titles
        .iter()
        .enumerate()
        .filter_map(|(at, title)| score(title, query).map(|s| (s, title.len(), *title, at)))
        .collect();
    scored.sort_unstable();
    if scored.first().is_some_and(|(s, ..)| *s == 0) {
        scored.retain(|(s, ..)| *s == 0);
    }
    scored.truncate(SEARCH_ITEMS_MAX);
    scored.into_iter().map(|(.., at)| at).collect()
}

/// The items a grant covers, as the node matches them: each entry an item's title or id (`GitHub`), or a vault's name
/// or id, `/`, and an item's title or id (`Private/GitHub`), compared ignoring case and surrounding spaces. A
/// Bitwarden item has no vault here, so only an entry naming the item alone covers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    entries: Vec<String>,
}

/// `text` as a scope compares it.
fn folded(text: &str) -> String {
    text.trim().to_lowercase()
}

/// Whether `entry` (folded) is one of `names`.
fn names_one(entry: &str, names: &[&str]) -> bool {
    !entry.is_empty() && names.iter().any(|name| folded(name) == entry)
}

impl Scope {
    pub fn new(items: &[String]) -> Scope {
        Scope {
            entries: items.iter().map(|item| folded(item)).collect(),
        }
    }

    /// Whether the scope covers an item known by `names` (its title, its id, the segment a ref names it by) in a vault
    /// known by `vaults` (its name, its id, its ref segment; none for Bitwarden).
    pub fn covers(&self, vaults: &[&str], names: &[&str]) -> bool {
        self.entries.iter().any(|entry| {
            names_one(entry, names)
                || entry.match_indices('/').any(|(at, _)| {
                    let (vault, item) = (entry[..at].trim(), entry[at + 1..].trim());
                    names_one(vault, vaults) && names_one(item, names)
                })
        })
    }
}

/// Which items a search returns and reads the fields of: those a grant's [`Scope`] covers, or, through a vault node's
/// window, every item its [`Blacklist`] does not hold (matched by ids alone).
#[derive(Debug, Clone, Copy)]
pub enum Within<'a> {
    Scope(&'a Scope),
    Unlisted(&'a Blacklist),
}

impl Within<'_> {
    /// Whether a 1Password item is within: its title and id, in a vault of that name and id.
    pub fn keeps_op(&self, vault_name: &str, vault_id: &str, title: &str, id: &str) -> bool {
        match self {
            Within::Scope(scope) => scope.covers(&[vault_name, vault_id], &[title, id]),
            Within::Unlisted(blacklist) => !blacklist.blocks(&ItemIds::Op {
                vault: vault_id.to_owned(),
                item: id.to_owned(),
            }),
        }
    }

    /// Whether a Bitwarden item known by `ids`, named `name`, is within.
    pub fn keeps_bw(&self, name: &str, ids: &ItemIds) -> bool {
        match (self, ids) {
            (Within::Scope(scope), ItemIds::Bw { item, .. }) => scope.covers(&[], &[name, item]),
            (Within::Scope(_), ItemIds::Op { .. }) => false,
            (Within::Unlisted(blacklist), ids) => !blacklist.blocks(ids),
        }
    }
}

/// The vault and item segments of `reference`: `op://<vault>/<item>/…` gives both, `bw://<id>/<field>` the item id
/// alone; none for a ref of neither shape.
pub fn ref_item(reference: &str) -> Option<(Option<&str>, &str)> {
    if let Some(rest) = reference.strip_prefix("op://") {
        let mut parts = rest.split('/');
        let (vault, item) = (parts.next()?, parts.next()?);
        (!vault.is_empty() && !item.is_empty() && parts.next().is_some())
            .then_some((Some(vault), item))
    } else {
        let (id, field) = reference.strip_prefix("bw://")?.split_once('/')?;
        (!id.is_empty() && !field.is_empty()).then_some((None, id))
    }
}

/// An item a search of the grant found in its scope, by every name a ref may give it: a ref naming it this way is in
/// scope even when the grant's entry named it another way (its title, while the ref names its id).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Seen {
    vaults: Vec<String>,
    names: Vec<String>,
}

impl Seen {
    /// The names `item` goes by: its vault's name and the vault segment of its refs, its title, id and item segment.
    pub fn of(item: &FoundItem) -> Seen {
        let mut seen = Seen {
            vaults: item.vault.iter().map(|v| folded(v)).collect(),
            names: vec![folded(&item.item), folded(&item.id)],
        };
        for field in &item.fields {
            if let Some((vault, name)) = ref_item(&field.reference) {
                seen.vaults.extend(vault.map(folded));
                seen.names.push(folded(name));
            }
        }
        seen.vaults.sort();
        seen.vaults.dedup();
        seen.names.sort();
        seen.names.dedup();
        seen
    }

    /// Whether a ref naming its item `name` in vault `vault` (none for Bitwarden) names this item.
    pub fn named_by(&self, vault: Option<&str>, name: &str) -> bool {
        self.names.contains(&folded(name))
            && vault.is_none_or(|vault| self.vaults.contains(&folded(vault)))
    }
}
