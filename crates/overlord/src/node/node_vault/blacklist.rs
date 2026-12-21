//! The vault node's blacklist (design art-kteplztg §5): items no window ever reads, named by their vault's own ids,
//! never by title. The file is the Mac's `~/.config/overlord-mac-node/vault/blacklist.toml`, mounted read-only into
//! the vault node and read once at its start ([`Blacklist::load`]); a change takes a restart.
//!
//! ```toml
//! [1password]
//! vaults = ["<vault uuid>"]   # every item of these vaults
//! items = ["<item uuid>"]
//!
//! [bitwarden]
//! items = ["<item id>"]
//! folders = ["<folder id>"]
//! collections = ["<collection id>"]
//! organizations = ["<organization id>"]
//! ```
//!
//! Fail closed: a missing file is an empty list, but a file that cannot be read or parsed (an unknown key included)
//! makes the node refuse every read and every search ([`Loaded::Broken`]); a ref whose item the node cannot resolve
//! to its ids is refused as well, by the caller.

use std::collections::BTreeSet;
use std::path::Path;

use serde::Deserialize;

/// The ids one item is known by in its vault, as the node resolved them before a read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemIds {
    /// A 1Password item: its own uuid and its vault's.
    Op { vault: String, item: String },
    /// A Bitwarden item: its id, and the folder, organization and collections it is in.
    Bw {
        item: String,
        folder: Option<String>,
        organization: Option<String>,
        collections: Vec<String>,
    },
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct OpEntries {
    #[serde(default)]
    vaults: Vec<String>,
    #[serde(default)]
    items: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct BwEntries {
    #[serde(default)]
    items: Vec<String>,
    #[serde(default)]
    folders: Vec<String>,
    #[serde(default)]
    collections: Vec<String>,
    #[serde(default)]
    organizations: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default, rename = "1password")]
    onepassword: OpEntries,
    #[serde(default)]
    bitwarden: BwEntries,
}

/// The ids no window reads, each folded (trimmed, lowercase), by the kind of thing it names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Blacklist {
    op_vaults: BTreeSet<String>,
    op_items: BTreeSet<String>,
    bw_items: BTreeSet<String>,
    bw_folders: BTreeSet<String>,
    bw_collections: BTreeSet<String>,
    bw_organizations: BTreeSet<String>,
}

/// The blacklist as the node read it at its start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loaded {
    Listed(Blacklist),
    /// The file exists and could not be read or parsed: why. Every read and search is refused.
    Broken(String),
}

fn folded(id: &str) -> String {
    id.trim().to_lowercase()
}

fn set_of(ids: &[String]) -> BTreeSet<String> {
    ids.iter()
        .map(|id| folded(id))
        .filter(|id| !id.is_empty())
        .collect()
}

impl Blacklist {
    /// The blacklist `text` (the file's TOML) lists; Err why it does not parse.
    pub fn parse(text: &str) -> Result<Blacklist, String> {
        let file: File = toml::from_str(text).map_err(|e| e.to_string())?;
        Ok(Blacklist {
            op_vaults: set_of(&file.onepassword.vaults),
            op_items: set_of(&file.onepassword.items),
            bw_items: set_of(&file.bitwarden.items),
            bw_folders: set_of(&file.bitwarden.folders),
            bw_collections: set_of(&file.bitwarden.collections),
            bw_organizations: set_of(&file.bitwarden.organizations),
        })
    }

    /// The file at `path`: none (or no file there) an empty list; a file that cannot be read or parsed
    /// [`Loaded::Broken`], naming the path and why.
    pub fn load(path: Option<&Path>) -> Loaded {
        let Some(path) = path else {
            return Loaded::Listed(Blacklist::default());
        };
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Loaded::Listed(Blacklist::default());
            }
            Err(e) => return Loaded::Broken(format!("{}: {e}", path.display())),
        };
        match Blacklist::parse(&text) {
            Ok(listed) => Loaded::Listed(listed),
            Err(why) => Loaded::Broken(format!("{}: {why}", path.display())),
        }
    }

    /// Whether the list holds the 1Password vault of id `vault`: no item is read from it, and none is created in it.
    pub fn blocks_op_vault(&self, vault: &str) -> bool {
        self.op_vaults.contains(&folded(vault))
    }

    /// Whether `ids` names an item the list holds: by its own id, or by its vault, folder, organization or collection.
    pub fn blocks(&self, ids: &ItemIds) -> bool {
        match ids {
            ItemIds::Op { vault, item } => {
                self.op_vaults.contains(&folded(vault)) || self.op_items.contains(&folded(item))
            }
            ItemIds::Bw {
                item,
                folder,
                organization,
                collections,
            } => {
                self.bw_items.contains(&folded(item))
                    || folder
                        .as_deref()
                        .is_some_and(|f| self.bw_folders.contains(&folded(f)))
                    || organization
                        .as_deref()
                        .is_some_and(|o| self.bw_organizations.contains(&folded(o)))
                    || collections
                        .iter()
                        .any(|c| self.bw_collections.contains(&folded(c)))
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{Blacklist, ItemIds, Loaded};

    fn op(vault: &str, item: &str) -> ItemIds {
        ItemIds::Op {
            vault: vault.to_owned(),
            item: item.to_owned(),
        }
    }

    #[test]
    fn an_item_is_blocked_by_its_own_id_or_its_vault_ignoring_case() {
        let listed =
            Blacklist::parse("[1password]\nvaults = [\"V3\"]\nitems = [\" gh1 \"]\n").unwrap();
        assert!(listed.blocks(&op("v1", "GH1")));
        assert!(listed.blocks(&op("v3", "anything")));
        assert!(!listed.blocks(&op("v1", "gh2")));
    }

    #[test]
    fn a_bitwarden_item_is_blocked_by_its_folder_organization_or_collection() {
        let listed = Blacklist::parse(
            "[bitwarden]\nitems = [\"i1\"]\nfolders = [\"f1\"]\ncollections = [\"c1\"]\norganizations = [\"o1\"]\n",
        )
        .unwrap();
        let bw = |item: &str, folder: Option<&str>, org: Option<&str>, cols: &[&str]| ItemIds::Bw {
            item: item.to_owned(),
            folder: folder.map(str::to_owned),
            organization: org.map(str::to_owned),
            collections: cols.iter().map(|c| (*c).to_owned()).collect(),
        };
        assert!(listed.blocks(&bw("i1", None, None, &[])));
        assert!(listed.blocks(&bw("i2", Some("f1"), None, &[])));
        assert!(listed.blocks(&bw("i2", None, Some("o1"), &[])));
        assert!(listed.blocks(&bw("i2", None, None, &["c0", "c1"])));
        assert!(!listed.blocks(&bw("i2", Some("f2"), Some("o2"), &["c2"])));
        // A 1Password id never blocks a Bitwarden item of the same id, nor the reverse.
        assert!(!listed.blocks(&op("i1", "i1")));
    }

    #[test]
    fn a_missing_file_is_an_empty_list_and_a_malformed_one_is_broken() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blacklist.toml");
        assert_eq!(
            Blacklist::load(Some(&path)),
            Loaded::Listed(Blacklist::default())
        );
        assert_eq!(Blacklist::load(None), Loaded::Listed(Blacklist::default()));
        for broken in [
            "[1password\nitems = []",
            "[1password]\nitem = [\"gh1\"]\n",
            "[onepassword]\nitems = [\"gh1\"]\n",
            "[1password]\nitems = \"gh1\"\n",
        ] {
            std::fs::write(&path, broken).unwrap();
            assert!(
                matches!(Blacklist::load(Some(&path)), Loaded::Broken(_)),
                "{broken:?} parsed"
            );
        }
    }
}
