#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! Replica manifests over temp trees, git scripted by a `FakeExec`: what travels, what stays behind, and how a
//! node's branch comes back.

use std::path::Path;

use base64::engine::general_purpose::STANDARD;
use overlord_core::exec::{FakeExec, Ran};
use overlord_node_proto::replica::{GeneratedEntry, GeneratedKind, Manifest};

use super::*;
use crate::node::uplink::OUTBOX_MAX_BYTES;
use crate::store::stored::store_value;

fn write(root: &Path, rel: &str, bytes: &[u8]) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn defaults() -> Vec<GeneratedEntry> {
    parse_generated(GENERATED_DEFAULT).unwrap()
}

fn paths(manifest: &Manifest) -> Vec<&str> {
    manifest.files.iter().map(|f| f.path.as_str()).collect()
}

/// A git work tree (its `.git` a directory: git itself is scripted) whose ignored, untracked paths are `ignored`, as
/// `git ls-files -z --others --ignored --exclude-standard --directory` lists them.
fn git_tree(ignored: &[&str]) -> (tempfile::TempDir, FakeExec) {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join(".git")).unwrap();
    write(root.path(), ".git/HEAD", b"ref: refs/heads/feat/brew\n");
    let exec = FakeExec::new()
        .on("ls-files", Ran::ok(nul_list(ignored)))
        .on("check-ignore", Ran::ok(confirmed(ignored)));
    (root, exec)
}

fn nul_list(paths: &[&str]) -> String {
    paths.iter().fold(String::new(), |mut out, p| {
        out.push_str(p);
        out.push('\0');
        out
    })
}

/// What `git check-ignore -z --stdin` answers for every directory of `listed`: each one ignored itself.
fn confirmed(listed: &[&str]) -> String {
    let dirs: Vec<&str> = listed.iter().filter_map(|p| p.strip_suffix('/')).collect();
    nul_list(&dirs)
}

#[test]
fn a_nested_repository_or_submodule_keeps_its_own_ignore_rules_and_no_git_dir_at_any_depth() {
    let root = tempfile::tempdir().unwrap();
    let r = root.path();
    write(r, ".git/HEAD", b"top");
    write(r, "target/a", b"top build output");
    // An untracked nested repository: the top's git does not list what it ignores.
    write(r, "nested/.git/HEAD", b"nested");
    write(r, "nested/.git/objects/ab/cdef", b"object");
    write(r, "nested/node_modules/x/index.js", b"dep");
    write(r, "nested/src/lib.rs", b"lib");
    // A submodule: its `.git` is a file.
    write(r, "sub/.git", b"gitdir: ../.git/modules/sub");
    write(r, "sub/node_modules/y.js", b"dep");
    write(r, "sub/README.md", b"readme");
    let nested = r.join("nested").to_string_lossy().into_owned();
    let sub = r.join("sub").to_string_lossy().into_owned();
    let exec = FakeExec::new()
        .on(
            &format!("{nested} ls-files"),
            Ran::ok(nul_list(&["node_modules/"])),
        )
        .on(
            &format!("{nested} check-ignore"),
            Ran::ok(confirmed(&["node_modules/"])),
        )
        .on(
            &format!("{sub} ls-files"),
            Ran::ok(nul_list(&["node_modules/"])),
        )
        .on(
            &format!("{sub} check-ignore"),
            Ran::ok(confirmed(&["node_modules/"])),
        )
        .on("ls-files", Ran::ok(nul_list(&["target/"])))
        .on("check-ignore", Ran::ok(confirmed(&["target/"])));
    let manifest = manifest(&exec, r, &defaults()).unwrap();
    assert_eq!(paths(&manifest), ["nested/src/lib.rs", "sub/README.md"]);
}

#[test]
fn a_directory_git_lists_only_because_its_files_are_ignored_is_not_ignored_itself() {
    let root = tempfile::tempdir().unwrap();
    let r = root.path();
    write(r, ".git/HEAD", b"top");
    write(r, "coverage/a.log", b"log");
    write(r, "coverage/report.html", b"untracked, not ignored");
    // `coverage/` is listed by `--directory`, but `check-ignore` does not confirm it: its rule is `*.log`.
    let exec = FakeExec::new()
        .on(
            "ls-files",
            Ran::ok(nul_list(&["coverage/", "coverage/a.log"])),
        )
        .on("check-ignore", Ran::code(1));
    let manifest = manifest(&exec, r, &defaults()).unwrap();
    assert_eq!(
        paths(&manifest),
        ["coverage/report.html"],
        "coverage/ is on the list but git does not ignore it: it is walked, its un-ignored file travels and its \
         ignored one stays behind"
    );
    let check = exec
        .calls()
        .into_iter()
        .find(|c| c.argv.contains(&"check-ignore".to_owned()))
        .unwrap();
    assert_eq!(check.stdin.as_deref(), Some(&b"coverage\0"[..]));
}

#[test]
fn env_pem_and_key_files_are_in_a_manifest_ignored_or_not() {
    let (root, exec) = git_tree(&[".env.local", "certs/", "deploy.key"]);
    let r = root.path();
    write(r, ".env", b"TOKEN=tracked");
    write(r, ".env.local", b"TOKEN=ignored");
    write(r, "certs/server.pem", b"-----BEGIN CERTIFICATE-----");
    write(r, "tls/client.pem", b"tracked pem");
    write(r, "deploy.key", b"ignored key");
    write(r, "src/main.rs", b"fn main() {}");
    let manifest = manifest(&exec, r, &defaults()).unwrap();
    assert_eq!(
        paths(&manifest),
        [
            ".env",
            ".env.local",
            "certs/server.pem",
            "deploy.key",
            "src/main.rs",
            "tls/client.pem"
        ]
    );
    assert_eq!(manifest.version, MANIFEST_VERSION);
    assert_eq!(manifest.bundle, None);
}

#[test]
fn a_git_ignored_path_on_the_generated_list_never_is_in_a_manifest() {
    let (root, exec) = git_tree(&[
        "target/",
        "crates/a/node_modules/",
        "web/.next/",
        "pkg/__pycache__/",
        "logs/",
        "notes.tmp",
    ]);
    let r = root.path();
    write(r, "target/debug/overlord", b"binary");
    write(r, "crates/a/node_modules/x/index.js", b"dep");
    write(r, "crates/a/lib.rs", b"lib");
    write(r, "web/.next/cache.json", b"{}");
    write(r, "pkg/__pycache__/m.pyc", b"pyc");
    write(r, "logs/today.log", b"an ignored path off the list travels");
    write(r, "notes.tmp", b"ignored, off the list");
    let manifest = manifest(&exec, r, &defaults()).unwrap();
    assert_eq!(
        paths(&manifest),
        ["crates/a/lib.rs", "logs/today.log", "notes.tmp"]
    );
    assert!(
        !paths(&manifest).iter().any(|p| p.starts_with(".git")),
        "the repository itself travels as the bundle"
    );
}

#[test]
fn a_listed_path_git_tracks_is_in_a_manifest_and_what_it_ignores_beside_it_is_not() {
    // `dist/` and `node_modules/` hold a tracked file, so git does not collapse them into one ignored entry: it lists
    // their ignored contents one by one.
    let (root, exec) = git_tree(&["dist/bundle.js", "dist/sub/", "node_modules/left-pad/"]);
    let r = root.path();
    write(r, "build/build.rs", b"tracked under a listed directory");
    write(r, "dist/index.html", b"tracked");
    write(r, "dist/.gitkeep", b"");
    write(
        r,
        "dist/bundle.js",
        b"ignored build output beside a tracked file",
    );
    write(r, "dist/sub/chunk.js", b"ignored build output below");
    write(r, "node_modules/.gitkeep", b"");
    write(r, "node_modules/left-pad/index.js", b"dependency");
    let manifest = manifest(&exec, r, &defaults()).unwrap();
    assert_eq!(
        paths(&manifest),
        [
            "build/build.rs",
            "dist/.gitkeep",
            "dist/index.html",
            "node_modules/.gitkeep"
        ]
    );
}

#[test]
fn a_snapshot_bundles_each_nested_work_tree_with_a_commit() {
    let root = tempfile::tempdir().unwrap();
    let r = root.path();
    write(r, "notes.md", b"a folder replica holding clones");
    write(r, "clones/a/.git/HEAD", b"a");
    write(r, "clones/a/src.rs", b"a");
    write(r, "clones/empty/.git/HEAD", b"no commit yet");
    let bundles = r.join(".bundles-out");
    let a = r.join("clones/a").to_string_lossy().into_owned();
    let empty = r.join("clones/empty").to_string_lossy().into_owned();
    // The scripted git writes nothing: the bundle's bytes are put where `git bundle create` would leave them.
    let out = bundle_path(&bundles, "clones/a");
    std::fs::create_dir_all(out.parent().unwrap()).unwrap();
    std::fs::write(&out, b"# v2 git bundle of a\n").unwrap();
    let exec = FakeExec::new()
        .on(&format!("{empty} rev-parse"), Ran::code(1))
        .on(&format!("{a} rev-parse"), Ran::ok("aaaa\n"))
        .on(&format!("{a} bundle create"), Ran::ok(""))
        .on("ls-files", Ran::ok(""));
    let generated = [GeneratedEntry {
        glob: ".bundles-out/".to_owned(),
        kind: GeneratedKind::Cache,
    }];
    let manifest = snapshot(&exec, r, &generated, &bundles).unwrap();
    assert_eq!(manifest.bundle, None, "the folder itself has no git");
    assert_eq!(
        manifest.nested,
        [NestedBundle {
            path: "clones/a".to_owned(),
            bundle: sha256(b"# v2 git bundle of a\n"),
        }]
    );
    assert_eq!(paths(&manifest), ["clones/a/src.rs", "notes.md"]);
}

#[test]
fn in_a_folder_without_git_the_list_alone_decides_and_git_never_runs() {
    let root = tempfile::tempdir().unwrap();
    let r = root.path();
    write(r, "node_modules/x/index.js", b"dep");
    write(r, ".env", b"secret");
    write(r, "notes/today.md", b"notes");
    let exec = FakeExec::new();
    let manifest = manifest(&exec, r, &defaults()).unwrap();
    assert_eq!(paths(&manifest), [".env", "notes/today.md"]);
    assert!(exec.calls().is_empty());
    let none = manifest_with(&exec, r, &[]);
    assert_eq!(
        paths(&none),
        [".env", "node_modules/x/index.js", "notes/today.md"],
        "an empty list leaves nothing behind"
    );
}

fn manifest_with(exec: &FakeExec, root: &Path, list: &[GeneratedEntry]) -> Manifest {
    manifest(exec, root, list).unwrap()
}

#[test]
fn a_manifest_has_no_size_limit() {
    let root = tempfile::tempdir().unwrap();
    let big = root.path().join("dump.bin");
    let size = u64::try_from(OUTBOX_MAX_BYTES).unwrap() + 1;
    std::fs::File::create(&big).unwrap().set_len(size).unwrap();
    let manifest = manifest(&FakeExec::new(), root.path(), &defaults()).unwrap();
    assert_eq!(paths(&manifest), ["dump.bin"]);
    assert_eq!(manifest.files[0].size, size);
}

#[test]
fn a_manifest_records_each_file_s_digest_its_execute_bit_and_a_link_as_a_link() {
    use std::os::unix::fs::PermissionsExt as _;
    let root = tempfile::tempdir().unwrap();
    let r = root.path();
    write(r, "hello.txt", b"hello");
    write(r, "run.sh", b"#!/bin/sh\n");
    std::fs::set_permissions(r.join("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink("hello.txt", r.join("greeting")).unwrap();
    let manifest = manifest(&FakeExec::new(), r, &[]).unwrap();
    let file = |path: &str| manifest.files.iter().find(|f| f.path == path).unwrap();
    assert_eq!(
        file("hello.txt").sha256.as_str(),
        "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
    );
    assert_eq!(file("hello.txt").size, 5);
    assert!(!file("hello.txt").executable);
    assert!(file("run.sh").executable);
    let link = file("greeting");
    assert_eq!(link.link.as_deref(), Some("hello.txt"));
    assert_eq!(link.size, 9);
    assert_eq!(link.sha256, sha256(b"hello.txt"));
}

#[test]
fn a_git_that_fails_fails_the_manifest_rather_than_guess_what_is_ignored() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join(".git")).unwrap();
    let exec = FakeExec::new().on(
        "ls-files",
        Ran::code(128).with_err("fatal: not a git repository"),
    );
    let error = manifest(&exec, root.path(), &defaults()).unwrap_err();
    assert!(
        error.message().contains("exited 128"),
        "{}",
        error.message()
    );
}

#[test]
fn a_glob_matches_a_name_at_any_depth_or_an_anchored_path_and_a_slash_means_a_directory() {
    let cases = [
        ("target/", "target", true, true),
        ("target/", "crates/a/target", true, true),
        ("target/", "target", false, false),
        ("target/", "targets", true, false),
        ("*.pyc", "pkg/m.pyc", false, true),
        ("*.pyc", "pkg/m.py", false, false),
        ("web/dist/", "web/dist", true, true),
        ("web/dist/", "app/web/dist", true, false),
        ("vendor/bundle/", "vendor/bundle", true, true),
        (".env?", ".env1", false, true),
        ("a*b*c", "aXbYc", false, true),
        ("a*b*c", "aXbY", false, false),
    ];
    for (glob, path, is_dir, want) in cases {
        assert_eq!(
            glob_matches(glob, path, is_dir),
            want,
            "{glob} on {path} (dir {is_dir})"
        );
    }
}

#[test]
fn the_default_list_is_the_design_s_and_a_list_that_cannot_match_is_refused() {
    let list = defaults();
    assert_eq!(list.len(), 14);
    assert_eq!(
        list[0],
        GeneratedEntry {
            glob: "target/".to_owned(),
            kind: GeneratedKind::BuildOutput
        }
    );
    assert!(
        list.iter()
            .any(|e| e.glob == "node_modules/" && e.kind == GeneratedKind::Dependencies)
    );
    assert!(
        list.iter()
            .any(|e| e.glob == ".gradle/" && e.kind == GeneratedKind::Cache)
    );
    assert_eq!(parse_generated("  ").unwrap(), Vec::new());
    for (text, says) in [
        (r#"[{"glob":"x/","kind":"secret"}]"#, "unknown variant"),
        (r#"[{"glob":"**/x","kind":"cache"}]"#, "**"),
        (r#"[{"glob":"/x","kind":"cache"}]"#, "starts with /"),
        (r#"[{"glob":"a/../b","kind":"cache"}]"#, ".. part"),
        (r#"[{"glob":"*.py[co]","kind":"cache"}]"#, "only wildcards"),
        (r#"[{"glob":"/","kind":"cache"}]"#, "is empty"),
        (r#"{"glob":"x"}"#, "JSON array"),
    ] {
        let error = check_generated(text).unwrap_err();
        assert!(
            error.message().contains(says),
            "{text}: {}",
            error.message()
        );
    }
}

#[test]
fn the_workspace_s_stored_list_is_the_one_read() {
    let (db, key) = crate::memory::test_db();
    assert_eq!(generated_list(&db, &key).unwrap(), defaults());
    store_value(
        &db,
        &key,
        GENERATED_SETTING,
        r#"[{"glob":"out/","kind":"build_output"}]"#,
        1.0,
    )
    .unwrap();
    assert_eq!(
        generated_list(&db, &key).unwrap(),
        [GeneratedEntry {
            glob: "out/".to_owned(),
            kind: GeneratedKind::BuildOutput
        }]
    );
}

#[test]
fn a_bundle_is_written_only_for_a_repository_with_a_commit() {
    let root = tempfile::tempdir().unwrap();
    let out = root.path().join("snap/brew.bundle");
    assert_eq!(bundle(&FakeExec::new(), root.path(), &out).unwrap(), None);
    std::fs::create_dir(root.path().join(".git")).unwrap();
    let empty = FakeExec::new().on("rev-parse", Ran::code(1));
    assert_eq!(bundle(&empty, root.path(), &out).unwrap(), None);
    assert!(
        !empty
            .calls()
            .iter()
            .any(|c| c.argv.contains(&"bundle".to_owned()))
    );
    // The scripted git writes nothing: the bundle's bytes are put where `git bundle create` would leave them.
    write(root.path(), "snap/brew.bundle", b"# v2 git bundle\n");
    let committed = FakeExec::new()
        .on("rev-parse", Ran::ok("aaaa\n"))
        .on("bundle create", Ran::ok(""));
    assert_eq!(
        bundle(&committed, root.path(), &out).unwrap(),
        Some(sha256(b"# v2 git bundle\n"))
    );
    let create = &committed.calls()[1].argv;
    assert_eq!(
        create[3..],
        ["bundle", "create", "--quiet", out.to_str().unwrap(), "HEAD"]
    );
}

#[test]
fn a_manifest_s_pieces_rebuild_it_byte_for_byte() {
    let bytes: Vec<u8> = (0..ARTIFACT_PIECE_BYTES * 2 + 17)
        .map(|i| u8::try_from(i % 251).unwrap())
        .collect();
    let pieces = artifact_pieces(&bytes);
    assert_eq!(pieces.len(), 3);
    let mut rebuilt = Vec::new();
    for piece in &pieces {
        assert_eq!(piece.sha256, sha256(&bytes));
        assert_eq!(piece.total_bytes, len64(bytes.len()));
        assert_eq!(piece.offset, len64(rebuilt.len()));
        rebuilt.extend(STANDARD.decode(&piece.data).unwrap());
    }
    assert_eq!(rebuilt, bytes);
    let empty = artifact_pieces(b"");
    assert_eq!(empty.len(), 1);
    assert_eq!(empty[0].total_bytes, 0);
}

/// git answering a restore of node `laptop`'s ticket `brew`: the bundle's head `bbbb`, the branch `feat/brew` at
/// `local` and `node/laptop/brew` at `diverged` (none: missing), and the `(ancestor, descendant)` pairs of commits.
fn restore_git(
    local: Option<&str>,
    diverged: Option<&str>,
    ancestors: &[(&str, &str)],
) -> FakeExec {
    let at = |commit: Option<&str>| commit.map_or_else(|| Ran::code(1), Ran::ok);
    let mut exec = FakeExec::new()
        .on("fetch", Ran::ok(""))
        .on(
            "refs/overlord/restore/laptop/brew^{commit}",
            Ran::ok("bbbb\n"),
        )
        .on("refs/heads/feat/brew^{commit}", at(local))
        .on("refs/heads/node/laptop/brew^{commit}", at(diverged));
    for (a, b) in ancestors {
        exec = exec.on(&format!("merge-base --is-ancestor {a} {b}"), Ran::ok(""));
    }
    exec.on("merge-base", Ran::code(1))
        .on("update-ref", Ran::ok(""))
}

fn update_refs(exec: &FakeExec) -> Vec<String> {
    exec.calls()
        .iter()
        .filter(|c| c.argv.get(3).is_some_and(|a| a == "update-ref"))
        .map(|c| c.argv[4..].join(" "))
        .collect()
}

const DROP_STAGING: &str = "-d refs/overlord/restore/laptop/brew";

fn restore(exec: &FakeExec) -> Result<Restored, overlord_core::Error> {
    restore_bundle(
        exec,
        Path::new("/central/repos/brew"),
        Path::new("/tmp/b.bundle"),
        "feat/brew",
        "laptop",
        "brew",
    )
}

#[test]
fn a_diverged_replica_restores_as_node_branch_and_leaves_the_branch_as_it_was() {
    let exec = restore_git(Some("aaaa"), None, &[]);
    assert_eq!(
        restore(&exec).unwrap(),
        Restored::Diverged {
            branch: "node/laptop/brew".to_owned(),
            head: "bbbb".to_owned()
        }
    );
    assert_eq!(
        update_refs(&exec),
        ["refs/heads/node/laptop/brew bbbb ", DROP_STAGING],
        "the node branch is created only where none is"
    );
    let fetch = &exec.calls()[0].argv;
    assert_eq!(
        fetch[3..],
        [
            "fetch",
            "--no-tags",
            "--quiet",
            "/tmp/b.bundle",
            "+HEAD:refs/overlord/restore/laptop/brew"
        ]
    );
}

#[test]
fn a_second_divergence_fast_forwards_the_node_branch_and_never_drops_its_earlier_commits() {
    let later = restore_git(Some("aaaa"), Some("cccc"), &[("cccc", "bbbb")]);
    assert_eq!(
        restore(&later).unwrap(),
        Restored::Diverged {
            branch: "node/laptop/brew".to_owned(),
            head: "bbbb".to_owned()
        }
    );
    assert_eq!(
        update_refs(&later),
        ["refs/heads/node/laptop/brew bbbb cccc", DROP_STAGING]
    );
    let unrelated = restore_git(Some("aaaa"), Some("cccc"), &[]);
    let error = restore(&unrelated).unwrap_err();
    assert!(
        error.message().contains("node/laptop/brew holds cccc"),
        "{}",
        error.message()
    );
    assert_eq!(
        update_refs(&unrelated),
        [DROP_STAGING],
        "neither branch moves"
    );
    let already = restore_git(Some("aaaa"), Some("cccc"), &[("bbbb", "cccc")]);
    assert_eq!(
        restore(&already).unwrap(),
        Restored::Diverged {
            branch: "node/laptop/brew".to_owned(),
            head: "cccc".to_owned()
        }
    );
    assert_eq!(update_refs(&already), [DROP_STAGING]);
}

#[test]
fn a_node_behind_the_branch_wrote_nothing_and_is_no_divergence() {
    let exec = restore_git(Some("aaaa"), None, &[("bbbb", "aaaa")]);
    assert_eq!(
        restore(&exec).unwrap(),
        Restored::Branch {
            branch: "feat/brew".to_owned(),
            head: "aaaa".to_owned()
        }
    );
    assert_eq!(update_refs(&exec), [DROP_STAGING]);
}

#[test]
fn a_replica_ahead_fast_forwards_its_branch_and_a_missing_branch_is_created() {
    let ahead = restore_git(Some("aaaa"), None, &[("aaaa", "bbbb")]);
    assert_eq!(
        restore(&ahead).unwrap(),
        Restored::Branch {
            branch: "feat/brew".to_owned(),
            head: "bbbb".to_owned()
        }
    );
    assert_eq!(
        update_refs(&ahead),
        ["refs/heads/feat/brew bbbb aaaa", DROP_STAGING]
    );
    let missing = restore_git(None, None, &[]);
    restore(&missing).unwrap();
    assert_eq!(
        update_refs(&missing),
        ["refs/heads/feat/brew bbbb ", DROP_STAGING]
    );
    let same = restore_git(Some("bbbb"), None, &[("bbbb", "bbbb")]);
    restore(&same).unwrap();
    assert_eq!(update_refs(&same), [DROP_STAGING]);
}

#[test]
fn a_restore_with_a_name_git_would_not_take_runs_no_git() {
    let exec = FakeExec::new();
    for (branch, node, slug) in [
        ("feat/brew", "laptop", "../x"),
        ("feat/brew", "lap top", "brew"),
        ("feat//brew", "laptop", "brew"),
        ("feat/brew.lock", "laptop", "brew"),
        ("feat/brew.", "laptop", "brew"),
    ] {
        restore_bundle(&exec, Path::new("/r"), Path::new("/b"), branch, node, slug).unwrap_err();
    }
    assert!(exec.calls().is_empty());
}
