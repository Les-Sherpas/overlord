"""bump.main against a fake repository: no git, no gh, no network; the fake records every command it is asked to run.

    python3 -m unittest discover -s scripts/release -p 'test_*.py'
"""
from __future__ import annotations

import json
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from release import bump, repo  # noqa: E402
from release.ui import ReleaseError  # noqa: E402

RELEASE_SHA = "r" * 40
BOOTSTRAP_SHA = "b" * 40


class FakeRepo:
    """The state bump reads (tags, the manifest on main, commits since a tag) and a log of what it ran."""

    def __init__(self, tmp: Path, *, manifest: str, tags: list[str], commits: list[str], release_commit: str | None = None):
        self.tags = set(tags)
        self.commits = [{"sha": f"{i:040d}", "subject": subject, "body": ""} for i, subject in enumerate(commits)]
        self.release_sha = release_commit
        self.merge_fails = False
        self.ran: list[list[str]] = []
        self.manifest = tmp / "manifest.json"
        self.manifest.write_text(json.dumps({".": manifest}))
        self.changelog = tmp / "CHANGELOG.md"
        self.changelog.write_text("# Changelog\n\n## 1.0.0\n")

    def run(self, argv, **_):
        self.ran.append(list(argv))
        failed = self.merge_fails and argv[:3] == ["gh", "pr", "merge"] and "--admin" not in argv
        return subprocess.CompletedProcess(argv, 1 if failed else 0, "", "")

    def git(self, *args):
        self.ran.append(["git", *args])
        if args[0] == "tag":
            self.tags.add(args[1])
        return {"rev-parse": "same-head", "diff": "CHANGELOG.md"}.get(args[0], "")

    def commits_since(self, ref):
        assert ref in self.tags or ref == BOOTSTRAP_SHA, f"commits_since({ref}): no such tag, nor the bootstrap sha"
        return self.commits

    def commands(self, *prefix: str) -> list[list[str]]:
        return [argv for argv in self.ran if argv[: len(prefix)] == list(prefix)]

    def patched(self):
        return mock.patch.multiple(
            repo,
            run=self.run,
            git=self.git,
            tag_exists=lambda tag: tag in self.tags,
            latest_tag=lambda: max(self.tags, key=lambda t: repo.version_key(t[1:])) if self.tags else None,
            bootstrap_sha=lambda: BOOTSTRAP_SHA,
            release_commit=lambda version: self.release_sha,
            commits_since=self.commits_since,
            env_for=lambda kind: {},
            log=lambda message: None,
            MANIFEST=self.manifest,
            CHANGELOG=self.changelog,
        )


class BumpTest(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.tmp = Path(self._tmp.name)
        for name in ("bump_cargo_toml", "bump_cargo_lock"):
            patcher = mock.patch.object(bump, name)
            patcher.start()
            self.addCleanup(patcher.stop)

    def fake(self, **kwargs) -> FakeRepo:
        return FakeRepo(self.tmp, **kwargs)

    def test_unreleased_commits_open_the_release_pr_and_stop_without_merging(self):
        fake = self.fake(manifest="9.0.0", tags=["v9.0.0"], commits=["fix(web): a bug"])
        with fake.patched(), self.assertRaises(ReleaseError) as stopped:
            bump.main("auto")
        self.assertIn("merge slot", str(stopped.exception))
        self.assertIn("just release-cut 9.0.1", str(stopped.exception))
        self.assertEqual(len(fake.commands("gh", "pr", "create")), 1)
        self.assertEqual(fake.commands("gh", "pr", "merge"), [])
        self.assertNotIn("v9.0.1", fake.tags)

    def test_unreleased_commits_self_merge_flag_merges_then_tags(self):
        fake = self.fake(manifest="9.0.0", tags=["v9.0.0"], commits=["fix(web): a bug"], release_commit=RELEASE_SHA)
        with fake.patched():
            self.assertEqual(bump.main("auto", self_merge=True), "9.0.1")
        merges = fake.commands("gh", "pr", "merge")
        self.assertEqual(len(merges), 1)
        self.assertNotIn("--admin", merges[0])
        self.assertIn(["git", "tag", "v9.0.1", RELEASE_SHA], fake.ran)

    def test_self_merge_flag_falls_back_to_admin_only_when_the_plain_merge_is_refused(self):
        fake = self.fake(manifest="9.0.0", tags=["v9.0.0"], commits=["feat(web): a screen"], release_commit=RELEASE_SHA)
        fake.merge_fails = True
        with fake.patched():
            self.assertEqual(bump.main("auto", self_merge=True), "9.1.0")
        self.assertEqual([("--admin" in argv) for argv in fake.commands("gh", "pr", "merge")], [False, True])

    def test_release_pr_merged_but_untagged_resumes_by_tagging_the_release_commit(self):
        for want in ("auto", "9.1.0", "v9.1.0"):
            with self.subTest(want=want):
                fake = self.fake(manifest="9.1.0", tags=["v9.0.0"], commits=["fix: unrelated"], release_commit=RELEASE_SHA)
                with fake.patched():
                    self.assertEqual(bump.main(want), "9.1.0")
                self.assertIn(["git", "tag", "v9.1.0", RELEASE_SHA], fake.ran)
                self.assertIn(["git", "push", "--quiet", "origin", "v9.1.0"], fake.ran)
                self.assertEqual(fake.commands("gh"), [])

    def test_resume_dry_run_tags_nothing(self):
        fake = self.fake(manifest="9.1.0", tags=["v9.0.0"], commits=[], release_commit=RELEASE_SHA)
        with fake.patched():
            self.assertEqual(bump.main("auto", dry_run=True), "9.1.0")
        self.assertEqual(fake.commands("git", "tag"), [])

    def test_resume_without_a_release_commit_on_main_fails_naming_the_version(self):
        fake = self.fake(manifest="9.1.0", tags=["v9.0.0"], commits=[], release_commit=None)
        with fake.patched(), self.assertRaises(ReleaseError) as failed:
            bump.main("auto")
        self.assertIn("9.1.0", str(failed.exception))

    def test_already_tagged_is_a_no_op(self):
        fake = self.fake(manifest="9.0.0", tags=["v9.0.0"], commits=["fix: after the tag"], release_commit=RELEASE_SHA)
        with fake.patched():
            self.assertEqual(bump.main("9.0.0"), "9.0.0")
        self.assertEqual(fake.commands("git", "tag"), [])
        self.assertEqual(fake.commands("gh"), [])
        self.assertEqual(fake.commands("git", "push"), [])

    def test_nothing_releasable_since_the_tag_fails(self):
        fake = self.fake(manifest="9.0.0", tags=["v9.0.0"], commits=["chore: deps", "docs: words"])
        with fake.patched(), self.assertRaises(ReleaseError) as failed:
            bump.main("auto")
        self.assertIn("nothing to release", str(failed.exception))

    def test_first_release_of_a_fresh_history_reads_from_the_bootstrap_sha_and_links_it(self):
        fake = self.fake(manifest="10.7.0", tags=[], commits=["feat(web): a screen"], release_commit=RELEASE_SHA)
        with fake.patched():
            self.assertEqual(bump.main("auto", self_merge=True), "10.8.0")
        self.assertIn(f"compare/{BOOTSTRAP_SHA}...v10.8.0", fake.changelog.read_text())
        self.assertEqual(fake.commands("git", "tag"), [["git", "tag", "v10.8.0", RELEASE_SHA]])

    def test_the_version_a_fresh_history_inherited_is_never_tagged(self):
        for want in ("10.7.0", "v10.7.0"):
            with self.subTest(want=want):
                fake = self.fake(manifest="10.7.0", tags=[], commits=[], release_commit=RELEASE_SHA)
                with fake.patched(), self.assertRaises(ReleaseError) as refused:
                    bump.main(want)
                self.assertIn("archived repository", str(refused.exception))
                self.assertEqual(fake.commands("git", "tag"), [])
                self.assertEqual(fake.commands("git", "push"), [])

    def test_auto_on_a_fresh_history_with_nothing_releasable_names_the_bootstrap_sha(self):
        fake = self.fake(manifest="10.7.0", tags=[], commits=["chore: deps"])
        with fake.patched(), self.assertRaises(ReleaseError) as failed:
            bump.main("auto")
        self.assertIn(f"nothing to release since {BOOTSTRAP_SHA}", str(failed.exception))


class BumpCargoLockTest(unittest.TestCase):
    def test_every_path_package_takes_the_version_and_no_registry_package_does(self):
        with tempfile.TemporaryDirectory() as tmp:
            lock = Path(tmp) / "Cargo.lock"
            lock.write_text(
                "version = 4\n\n"
                '[[package]]\nname = "overlord"\nversion = "1.0.0"\ndependencies = [\n "serde",\n]\n\n'
                '[[package]]\nname = "overlord-new-crate"\nversion = "1.0.0"\n\n'
                '[[package]]\nname = "serde"\nversion = "1.0.0"\n'
                'source = "registry+https://github.com/rust-lang/crates.io-index"\nchecksum = "00"\n'
            )
            with mock.patch.object(repo, "CARGO_LOCK", lock):
                bump.bump_cargo_lock("2.0.0")
            blocks = lock.read_text().split("[[package]]")[1:]
        versions = {
            re.search(r'(?m)^name = "([^"]+)"$', b).group(1): re.search(r'(?m)^version = "([^"]+)"$', b).group(1)
            for b in blocks
        }
        self.assertEqual(versions, {"overlord": "2.0.0", "overlord-new-crate": "2.0.0", "serde": "1.0.0"})


if __name__ == "__main__":
    unittest.main()
