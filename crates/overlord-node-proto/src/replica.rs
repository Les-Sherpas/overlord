//! A replica's snapshot (docs/design/distributed-overlord/README.md section 6, decisions D7, N3, N4): the [`Manifest`]
//! a node answers a `snapshot` op with, and the typed list of generated content ([`GeneratedEntry`], the setting
//! `nodes.replica.generated`) the central sends with that op. A replica is a perfect copy: secrets in the tree travel
//! with it, and a path stays behind only when git ignores it and it matches an entry of the list. There is no size
//! limit.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Sha256;

/// The manifest format this major writes; a later format is a new number, read by the receiver that knows it.
pub const MANIFEST_VERSION: u32 = 1;

/// Every file of a replica at its quiet point, with its digest, and the digest of the `git bundle` of its branch when
/// the replica is a repository with commits. Generated content is never in it; nothing else is left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(title = "overlord-node/1 replica manifest")]
pub struct Manifest {
    #[schemars(range(min = 1, max = 1))]
    pub version: u32,
    /// By path, in byte order of the path.
    pub files: Vec<ManifestFile>,
    /// The `git bundle` of the replica's `HEAD`, by digest; none for a folder without git or a repository without a
    /// commit.
    pub bundle: Option<Sha256>,
    /// The bundle of each work tree nested in the replica (a repository inside it, a submodule) that has a commit, by
    /// path: its history travels as its files do.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nested: Vec<NestedBundle>,
}

/// One nested work tree's `git bundle` of its `HEAD`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NestedBundle {
    /// Relative to the replica's root, `/`-separated.
    pub path: String,
    pub bundle: Sha256,
}

/// One file of a [`Manifest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ManifestFile {
    /// Relative to the replica's root, `/`-separated, never `.git` or below it.
    pub path: String,
    /// Bytes of the file; of the link's target for a symbolic link.
    pub size: u64,
    /// Of the file's bytes; of the link's target for a symbolic link.
    pub sha256: Sha256,
    /// The file has an execute bit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub executable: bool,
    /// A symbolic link, with its target as written; it is copied as a link, never followed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

/// One entry of `nodes.replica.generated`: a path matching `glob` that git ignores is generated, and stays behind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GeneratedEntry {
    /// gitignore-like: `*` and `?` match within one name; a trailing `/` matches a directory only; a glob with no
    /// other `/` matches a name at any depth, one with an inner `/` the path from the replica's root.
    pub glob: String,
    pub kind: GeneratedKind,
}

/// What a generated path is; every kind stays behind alike, and is rebuilt on the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GeneratedKind {
    BuildOutput,
    Dependencies,
    Cache,
}
