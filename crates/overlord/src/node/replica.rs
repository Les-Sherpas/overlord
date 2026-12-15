//! Replicas (docs/design/distributed-overlord/README.md section 6, decisions D6, D7, N3, N4): what of a replica
//! travels, as a [`Manifest`] of every file with its digest, and how a node's branch comes back.
//!
//! A replica is a perfect copy: secrets in the tree (`.env*`, `*.pem`, `*.key`) travel like any file. A path stays
//! behind only when it is generated ([`is_generated`]): git ignores it (`git ls-files --others --ignored`; in a folder
//! without git that test is skipped) and it matches an entry of `nodes.replica.generated` ([`GENERATED_SETTING`], a
//! typed list of [`GeneratedEntry`]). An ignored path off the list travels; a listed path git tracks travels. There is
//! no size limit: a file is listed whatever its size, its digest computed as it streams.
//!
//! A replica's commits travel as a `git bundle` of its `HEAD` ([`snapshot`]). Restoring one ([`restore_bundle`])
//! fast-forwards the branch, or, when the branch moved on meanwhile, keeps the node's commits as the branch
//! `node/<node>/<slug>` and merges nothing.
//!
//! The travel is protocol only so far: the node answers a `snapshot` op, but the central sends none, drops the
//! `artifact` frames it would receive, and calls neither [`restore_bundle`] nor [`generated_list`] yet; their tests
//! are their only callers.

use std::collections::HashSet;
use std::io::Read as _;
use std::path::Path;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use overlord_core::Error;
use overlord_core::exec::{Call, Exec};
use overlord_db::Db;
use overlord_node_proto::replica::{
    GeneratedEntry, MANIFEST_VERSION, Manifest, ManifestFile, NestedBundle,
};
use overlord_node_proto::{ArtifactBody, Sha256};
use sha2::Digest as _;

use crate::digest::hex;
use crate::store::stored::stored_text;

/// The workspace's list of generated content: a JSON array of `{ "glob", "kind" }`, `kind` one of `build_output`,
/// `dependencies`, `cache`. Empty means nothing is generated: every path travels. Any glob is accepted, one that
/// covers secrets (`*.key`) too: those then stay behind when git ignores them, the user's choice (decision N3).
pub const GENERATED_SETTING: &str = "nodes.replica.generated";

/// README section 6's default list.
pub const GENERATED_DEFAULT: &str = concat!(
    r#"[{"glob":"target/","kind":"build_output"},{"glob":"dist/","kind":"build_output"},"#,
    r#"{"glob":"build/","kind":"build_output"},{"glob":".next/","kind":"build_output"},"#,
    r#"{"glob":"out/","kind":"build_output"},{"glob":"node_modules/","kind":"dependencies"},"#,
    r#"{"glob":".venv/","kind":"dependencies"},{"glob":"vendor/bundle/","kind":"dependencies"},"#,
    r#"{"glob":".cache/","kind":"cache"},{"glob":".turbo/","kind":"cache"},"#,
    r#"{"glob":"__pycache__/","kind":"cache"},{"glob":".pytest_cache/","kind":"cache"},"#,
    r#"{"glob":"coverage/","kind":"cache"},{"glob":".gradle/","kind":"cache"}]"#
);

/// How long one git command of a snapshot or a restore may run: a bundle of a large history takes a while.
const GIT_TIMEOUT: Duration = Duration::from_secs(600);

/// The bytes of a manifest each `artifact` frame carries (base64 in the frame, well under the uplink's message cap).
pub const ARTIFACT_PIECE_BYTES: usize = 1024 * 1024;

/// The list `text` holds: refused, naming the entry and the rule, when it is not a JSON array of entries whose globs
/// this module matches.
pub fn parse_generated(text: &str) -> Result<Vec<GeneratedEntry>, Error> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    let entries: Vec<GeneratedEntry> = serde_json::from_str(text).map_err(|e| {
        Error::refused(format!(
            "{GENERATED_SETTING}: {e}; expected a JSON array of {{\"glob\": \"target/\", \"kind\": \"build_output\"}}, kind one of build_output, dependencies, cache"
        ))
    })?;
    for entry in &entries {
        check_glob(&entry.glob)?;
    }
    Ok(entries)
}

/// The setting's check: what [`parse_generated`] refuses.
pub fn check_generated(text: &str) -> Result<(), Error> {
    parse_generated(text).map(|_| ())
}

fn check_glob(glob: &str) -> Result<(), Error> {
    let body = glob.strip_suffix('/').unwrap_or(glob);
    let bad = |why: &str| {
        Err(Error::refused(format!(
            "{GENERATED_SETTING}: glob {glob:?} {why}; e.g. \"target/\", \"*.pyc\" or \"web/dist/\""
        )))
    };
    if body.is_empty() {
        return bad("is empty");
    }
    if body.starts_with('/') {
        return bad(
            "starts with /: a glob with an inner / is already anchored at the replica's root",
        );
    }
    if body.contains("**") {
        return bad("uses **, which is not supported: * and ? match within one name");
    }
    if body.contains(['[', ']', '\\', '!']) {
        return bad("uses [, ], \\ or !, which are not supported: * and ? are the only wildcards");
    }
    if body
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return bad("has an empty, . or .. part");
    }
    Ok(())
}

/// The workspace `key`'s `nodes.replica.generated`.
pub fn generated_list(db: &Db, key: &str) -> Result<Vec<GeneratedEntry>, Error> {
    parse_generated(&stored_text(db, key, GENERATED_SETTING, GENERATED_DEFAULT)?)
}

/// `*` and `?` over one name.
fn wildcard(pattern: &[u8], name: &[u8]) -> bool {
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while let Some(&have) = name.get(n) {
        match pattern.get(p) {
            Some(b'*') => {
                star = Some((p, n));
                p += 1;
            }
            Some(&want) if want == b'?' || want == have => {
                p += 1;
                n += 1;
            }
            _ => match star {
                Some((sp, sn)) => {
                    p = sp + 1;
                    n = sn + 1;
                    star = Some((sp, sn + 1));
                }
                None => return false,
            },
        }
    }
    pattern
        .get(p..)
        .is_some_and(|rest| rest.iter().all(|&c| c == b'*'))
}

/// Whether `path` (relative, `/`-separated) matches `glob` ([`GeneratedEntry::glob`]'s rules).
pub fn glob_matches(glob: &str, path: &str, is_dir: bool) -> bool {
    let (body, dir_only) = match glob.strip_suffix('/') {
        Some(body) => (body, true),
        None => (glob, false),
    };
    if dir_only && !is_dir {
        return false;
    }
    if body.contains('/') {
        let parts: Vec<&str> = body.split('/').collect();
        let names: Vec<&str> = path.split('/').collect();
        parts.len() == names.len()
            && parts
                .iter()
                .zip(&names)
                .all(|(p, n)| wildcard(p.as_bytes(), n.as_bytes()))
    } else {
        let name = path.rsplit('/').next().unwrap_or(path);
        wildcard(body.as_bytes(), name.as_bytes())
    }
}

/// README section 6's rule: generated when git ignores `path` and it, or a directory above it, matches an entry of
/// `list` (a listed directory git does not ignore whole, because it holds a tracked file or an un-ignored one, still
/// leaves its ignored contents behind). `ignored` is true in a folder without git, where only the list decides.
pub fn is_generated(path: &str, is_dir: bool, ignored: bool, list: &[GeneratedEntry]) -> bool {
    if !ignored {
        return false;
    }
    let matches =
        |path: &str, is_dir: bool| list.iter().any(|e| glob_matches(&e.glob, path, is_dir));
    matches(path, is_dir)
        || path
            .match_indices('/')
            .any(|(at, _)| matches(path.get(..at).unwrap_or_default(), true))
}

fn git(exec: &dyn Exec, root: &Path, args: &[&str]) -> overlord_core::exec::Ran {
    let root = root.to_string_lossy();
    let mut call = vec!["git", "-C", &root];
    call.extend_from_slice(args);
    exec.run(&Call::new(call).timeout(GIT_TIMEOUT))
}

fn git_failed(root: &Path, args: &[&str], ran: &overlord_core::exec::Ran) -> Error {
    Error::refused(format!(
        "`git {}` in {} exited {}: {}",
        args.join(" "),
        root.display(),
        ran.code,
        ran.err.trim()
    ))
}

/// What git ignores in one work tree, untracked, relative to that tree's root: files, and the directories git
/// ignores whole (a `--directory` entry `check-ignore` confirms; one listed only because each file in it is ignored
/// is walked, its files listed one by one).
#[derive(Debug, Default)]
struct Ignored {
    files: HashSet<String>,
    dirs: HashSet<String>,
}

fn ignored_paths(exec: &dyn Exec, root: &Path) -> Result<Ignored, Error> {
    let args = [
        "ls-files",
        "-z",
        "--others",
        "--ignored",
        "--exclude-standard",
        "--directory",
    ];
    let ran = git(exec, root, &args);
    if ran.code != 0 {
        return Err(git_failed(root, &args, &ran));
    }
    let mut ignored = Ignored::default();
    let mut listed_dirs = Vec::new();
    for path in ran.out.split('\0').filter(|p| !p.is_empty()) {
        match path.strip_suffix('/') {
            Some(dir) => listed_dirs.push(dir),
            None => {
                ignored.files.insert(path.to_owned());
            }
        }
    }
    if listed_dirs.is_empty() {
        return Ok(ignored);
    }
    let args = ["check-ignore", "-z", "--stdin"];
    let root_text = root.to_string_lossy();
    let stdin = listed_dirs.iter().fold(Vec::new(), |mut out, dir| {
        out.extend_from_slice(dir.as_bytes());
        out.push(0);
        out
    });
    let call = Call::new(["git", "-C", &root_text, "check-ignore", "-z", "--stdin"])
        .stdin(stdin)
        .timeout(GIT_TIMEOUT);
    let ran = exec.run(&call);
    // Exit 1: none of them is ignored itself.
    match ran.code {
        0 => ignored.dirs.extend(
            ran.out
                .split('\0')
                .filter(|p| !p.is_empty())
                .map(str::to_owned),
        ),
        1 => {}
        _ => return Err(git_failed(root, &args, &ran)),
    }
    Ok(ignored)
}

/// Which ignore rules hold where the walk is.
#[derive(Debug, Clone, Copy)]
enum Scope<'t> {
    /// A folder without git: the list alone decides.
    NoGit,
    /// Inside the work tree rooted at `base` (relative to the replica, empty for its root).
    Git { ignored: &'t Ignored, base: &'t str },
    /// Below a directory git ignores.
    UnderIgnored,
}

impl Scope<'_> {
    /// Whether git ignores `rel`.
    fn ignores(&self, rel: &str, is_dir: bool) -> bool {
        match self {
            Scope::NoGit | Scope::UnderIgnored => true,
            Scope::Git { ignored, base } => {
                let local = if base.is_empty() {
                    rel
                } else {
                    rel.strip_prefix(*base)
                        .and_then(|r| r.strip_prefix('/'))
                        .unwrap_or(rel)
                };
                if is_dir {
                    ignored.dirs.contains(local)
                } else {
                    ignored.files.contains(local)
                }
            }
        }
    }
}

/// A length as the manifest counts it: a `usize` always fits in a `u64` on the platforms overlord builds for.
fn len64(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

fn digest_file(path: &Path) -> Result<(u64, Sha256), Error> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = sha2::Sha256::new();
    let mut buf = vec![0_u8; 256 * 1024];
    let mut size = 0_u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(buf.get(..n).unwrap_or_default());
        size += len64(n);
    }
    Ok((size, sha256_of_digest(&hasher.finalize())))
}

fn sha256_of_digest(digest: &[u8]) -> Sha256 {
    Sha256::parse(&hex(digest)).unwrap_or_else(|e| unreachable!("a SHA-256 is 64 hex digits: {e}"))
}

/// The SHA-256 of `bytes`, as the protocol carries it.
pub fn sha256(bytes: &[u8]) -> Sha256 {
    sha256_of_digest(&sha2::Sha256::digest(bytes))
}

#[cfg(unix)]
fn is_executable(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_: &std::fs::Metadata) -> bool {
    false
}

struct Walk<'a> {
    exec: &'a dyn Exec,
    generated: &'a [GeneratedEntry],
    files: Vec<ManifestFile>,
    /// Every directory below the root that is a work tree of its own (a nested repository, a submodule), by path.
    work_trees: Vec<String>,
}

impl Walk<'_> {
    /// The ignored paths of the directory `path` when it is a work tree of its own (it holds a `.git`: a nested
    /// repository, a submodule), listed by git there: the enclosing tree's rules stop at it.
    fn nested(&self, path: &Path, scope: Scope<'_>) -> Result<Option<Ignored>, Error> {
        match scope {
            Scope::NoGit | Scope::Git { .. } if is_git(path) => {
                Ok(Some(ignored_paths(self.exec, path)?))
            }
            Scope::NoGit | Scope::Git { .. } | Scope::UnderIgnored => Ok(None),
        }
    }

    /// Every entry of `dir` (relative `prefix`) under the ignore rules of `scope`. `.git` is never listed, at any
    /// depth: a repository's history travels as its bundle.
    fn dir(&mut self, dir: &Path, prefix: &str, scope: Scope<'_>) -> Result<(), Error> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_str().ok_or_else(|| {
                Error::refused(format!(
                    "{}: a replica's paths are UTF-8, and this name is not",
                    entry.path().display()
                ))
            })?;
            let rel = if prefix.is_empty() {
                name.to_owned()
            } else {
                format!("{prefix}/{name}")
            };
            if name == ".git" {
                continue;
            }
            let meta = std::fs::symlink_metadata(entry.path())?;
            let kind = meta.file_type();
            let is_dir = kind.is_dir();
            let ignored = scope.ignores(&rel, is_dir);
            if is_generated(&rel, is_dir, ignored, self.generated) {
                continue;
            }
            if is_dir {
                let path = entry.path();
                if is_git(&path) {
                    self.work_trees.push(rel.clone());
                }
                if ignored && matches!(scope, Scope::Git { .. }) {
                    self.dir(&path, &rel, Scope::UnderIgnored)?;
                } else if let Some(nested) = self.nested(&path, scope)? {
                    let inner = Scope::Git {
                        ignored: &nested,
                        base: &rel,
                    };
                    self.dir(&path, &rel, inner)?;
                } else {
                    self.dir(&path, &rel, scope)?;
                }
            } else if kind.is_symlink() {
                let target = std::fs::read_link(entry.path())?;
                let target = target.to_str().ok_or_else(|| {
                    Error::refused(format!(
                        "{}: a replica's links point at UTF-8 paths, and this one does not",
                        entry.path().display()
                    ))
                })?;
                self.files.push(ManifestFile {
                    path: rel,
                    size: len64(target.len()),
                    sha256: sha256(target.as_bytes()),
                    executable: false,
                    link: Some(target.to_owned()),
                });
            } else if kind.is_file() {
                let (size, sha256) = digest_file(&entry.path())?;
                self.files.push(ManifestFile {
                    path: rel,
                    size,
                    sha256,
                    executable: is_executable(&meta),
                    link: None,
                });
            }
            // A socket or a FIFO holds no content to copy.
        }
        Ok(())
    }
}

/// Whether `root` is a git repository's work tree (its `.git` a directory, or a file for a worktree).
pub fn is_git(root: &Path) -> bool {
    std::fs::symlink_metadata(root.join(".git")).is_ok()
}

/// Every file of the replica at `root` but generated content, by path, with no bundle.
pub fn manifest(
    exec: &dyn Exec,
    root: &Path,
    generated: &[GeneratedEntry],
) -> Result<Manifest, Error> {
    Ok(walk(exec, root, generated)?.0)
}

/// The [`manifest`], and the paths of the work trees nested in the replica.
fn walk(
    exec: &dyn Exec,
    root: &Path,
    generated: &[GeneratedEntry],
) -> Result<(Manifest, Vec<String>), Error> {
    let top = if is_git(root) {
        Some(ignored_paths(exec, root)?)
    } else {
        None
    };
    let scope = top
        .as_ref()
        .map_or(Scope::NoGit, |ignored| Scope::Git { ignored, base: "" });
    let mut walk = Walk {
        exec,
        generated,
        files: Vec::new(),
        work_trees: Vec::new(),
    };
    walk.dir(root, "", scope)?;
    let mut files = walk.files;
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let mut work_trees = walk.work_trees;
    work_trees.sort();
    let manifest = Manifest {
        version: MANIFEST_VERSION,
        files,
        bundle: None,
        nested: Vec::new(),
    };
    Ok((manifest, work_trees))
}

/// Write the `git bundle` of `root`'s `HEAD` to `out`: its digest, none when `root` has no git or no commit yet.
pub fn bundle(exec: &dyn Exec, root: &Path, out: &Path) -> Result<Option<Sha256>, Error> {
    if !is_git(root) {
        return Ok(None);
    }
    let head = ["rev-parse", "--verify", "--quiet", "HEAD^{commit}"];
    let ran = git(exec, root, &head);
    match ran.code {
        0 => {}
        1 => return Ok(None),
        _ => return Err(git_failed(root, &head, &ran)),
    }
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let out_text = out.to_string_lossy();
    let create = ["bundle", "create", "--quiet", &out_text, "HEAD"];
    let ran = git(exec, root, &create);
    if ran.code != 0 {
        return Err(git_failed(root, &create, &ran));
    }
    Ok(Some(digest_file(out)?.1))
}

/// Where [`snapshot`] writes the bundle of the work tree at `rel` (empty: the replica's root) under `bundles`.
pub fn bundle_path(bundles: &Path, rel: &str) -> std::path::PathBuf {
    bundles.join(format!(
        "{}.bundle",
        crate::digest::sha256_hex(rel.as_bytes())
    ))
}

/// The replica at `root` at its quiet point: its [`manifest`], with the digest of its [`bundle`] and of each nested
/// work tree's, written under `bundles` ([`bundle_path`]): a nested repository's commits travel with it too.
pub fn snapshot(
    exec: &dyn Exec,
    root: &Path,
    generated: &[GeneratedEntry],
    bundles: &Path,
) -> Result<Manifest, Error> {
    let (mut manifest, work_trees) = walk(exec, root, generated)?;
    manifest.bundle = bundle(exec, root, &bundle_path(bundles, ""))?;
    for rel in work_trees {
        if let Some(digest) = bundle(exec, &root.join(&rel), &bundle_path(bundles, &rel))? {
            manifest.nested.push(NestedBundle {
                path: rel,
                bundle: digest,
            });
        }
    }
    Ok(manifest)
}

/// `bytes` as the `artifact` frames that carry them, in order.
pub fn artifact_pieces(bytes: &[u8]) -> Vec<ArtifactBody> {
    let sha256 = sha256(bytes);
    let total_bytes = len64(bytes.len());
    let piece = |offset: usize, chunk: &[u8]| ArtifactBody {
        sha256: sha256.clone(),
        total_bytes,
        offset: len64(offset),
        data: STANDARD.encode(chunk),
    };
    if bytes.is_empty() {
        return vec![piece(0, bytes)];
    }
    bytes
        .chunks(ARTIFACT_PIECE_BYTES)
        .enumerate()
        .map(|(i, chunk)| piece(i * ARTIFACT_PIECE_BYTES, chunk))
        .collect()
}

/// The branch a diverged replica's commits come back as.
pub fn diverged_branch(node: &str, slug: &str) -> String {
    format!("node/{node}/{slug}")
}

/// Where [`restore_bundle`] put the node's commits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Restored {
    /// `branch` is at `head`: created, fast-forwarded, already there, or ahead of the node (which then wrote
    /// nothing new, and `head` is the branch's own).
    Branch { branch: String, head: String },
    /// `branch` moved on since the node took the replica: the node's `head` is on [`diverged_branch`] (created, or
    /// fast-forwarded from an earlier divergence), `branch` is left as it was, and nothing is merged.
    Diverged { branch: String, head: String },
}

/// A ref name part git takes: letters, digits, `.`, `_`, `-`, not starting or ending with `.` nor ending with
/// `.lock`.
fn ref_part_ok(part: &str) -> bool {
    !part.is_empty()
        && !part.starts_with('.')
        && !part.ends_with('.')
        && !part.to_ascii_lowercase().ends_with(".lock")
        && !part.contains("..")
        && part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Whether commit `a` is an ancestor of `b` (or `b` itself).
fn is_ancestor(exec: &dyn Exec, repo: &Path, a: &str, b: &str) -> Result<bool, Error> {
    let args = ["merge-base", "--is-ancestor", a, b];
    let ran = git(exec, repo, &args);
    match ran.code {
        0 => Ok(true),
        1 => Ok(false),
        _ => Err(git_failed(repo, &args, &ran)),
    }
}

/// The commit `rev` names in `repo`, none when it names nothing.
fn commit_of(exec: &dyn Exec, repo: &Path, rev: &str) -> Result<Option<String>, Error> {
    let spec = format!("{rev}^{{commit}}");
    let args = ["rev-parse", "--verify", "--quiet", &spec];
    let ran = git(exec, repo, &args);
    match ran.code {
        0 => Ok(Some(ran.out.trim().to_owned())),
        1 => Ok(None),
        _ => Err(git_failed(repo, &args, &ran)),
    }
}

fn update_ref(exec: &dyn Exec, repo: &Path, args: &[&str]) -> Result<(), Error> {
    let mut all = vec!["update-ref"];
    all.extend_from_slice(args);
    let ran = git(exec, repo, &all);
    if ran.code == 0 {
        Ok(())
    } else {
        Err(git_failed(repo, &all, &ran))
    }
}

/// Bring the commits of `bundle` (a [`bundle`] of the node `node`'s replica of the ticket `slug`) into `repo` for
/// `branch`: a branch missing or behind is set to the node's head; one that moved on keeps its commits and the node's
/// go to [`diverged_branch`]. Refs only: the work tree is the caller's.
pub fn restore_bundle(
    exec: &dyn Exec,
    repo: &Path,
    bundle: &Path,
    branch: &str,
    node: &str,
    slug: &str,
) -> Result<Restored, Error> {
    if !branch.split('/').all(ref_part_ok) || !ref_part_ok(node) || !ref_part_ok(slug) {
        return Err(Error::refused(format!(
            "restore of branch {branch:?} of node {node:?}, ticket {slug:?}: each is a git ref name of letters, digits, ., _ and -"
        )));
    }
    let staging = format!("refs/overlord/restore/{node}/{slug}");
    let bundle_text = bundle.to_string_lossy();
    let refspec = format!("+HEAD:{staging}");
    let fetch = ["fetch", "--no-tags", "--quiet", &bundle_text, &refspec];
    let ran = git(exec, repo, &fetch);
    if ran.code != 0 {
        return Err(git_failed(repo, &fetch, &ran));
    }
    let restored = place_head(exec, repo, &staging, branch, node, slug);
    let dropped = update_ref(exec, repo, &["-d", &staging]);
    let restored = restored?;
    dropped?;
    Ok(restored)
}

fn place_head(
    exec: &dyn Exec,
    repo: &Path,
    staging: &str,
    branch: &str,
    node: &str,
    slug: &str,
) -> Result<Restored, Error> {
    let head = commit_of(exec, repo, staging)?.ok_or_else(|| {
        Error::refused(format!(
            "the bundle's HEAD did not land on {staging} in {}",
            repo.display()
        ))
    })?;
    let local = format!("refs/heads/{branch}");
    let Some(old) = commit_of(exec, repo, &local)? else {
        update_ref(exec, repo, &[&local, &head, ""])?;
        return Ok(Restored::Branch {
            branch: branch.to_owned(),
            head,
        });
    };
    if is_ancestor(exec, repo, &head, &old)? {
        return Ok(Restored::Branch {
            branch: branch.to_owned(),
            head: old,
        });
    }
    if is_ancestor(exec, repo, &old, &head)? {
        update_ref(exec, repo, &[&local, &head, &old])?;
        return Ok(Restored::Branch {
            branch: branch.to_owned(),
            head,
        });
    }
    let diverged = diverged_branch(node, slug);
    let diverged_ref = format!("refs/heads/{diverged}");
    match commit_of(exec, repo, &diverged_ref)? {
        None => update_ref(exec, repo, &[&diverged_ref, &head, ""])?,
        Some(earlier) if is_ancestor(exec, repo, &head, &earlier)? => {
            return Ok(Restored::Diverged {
                branch: diverged,
                head: earlier,
            });
        }
        Some(earlier) if is_ancestor(exec, repo, &earlier, &head)? => {
            update_ref(exec, repo, &[&diverged_ref, &head, &earlier])?;
        }
        Some(earlier) => {
            return Err(Error::refused(format!(
                "{diverged} holds {earlier}, which the node's head {head} does not contain: both are kept, nothing moved; resolve {diverged} before restoring again"
            )));
        }
    }
    Ok(Restored::Diverged {
        branch: diverged,
        head,
    })
}

#[cfg(test)]
mod tests;
