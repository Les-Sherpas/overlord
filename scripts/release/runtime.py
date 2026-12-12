"""overlord-X.Y.Z-darwin-arm64.tar.gz and SHA256SUMS on the release: what `overlord upgrade` downloads.

Mirrors release-build.yml's runtime job: packaging/release/build.sh --tag, then the checks that the tarball's
version.json names the tag, its commit and its version, then the upload. A release that already carries its
tarball keeps it: Macs installed from it never see its bytes or checksum change under them.
"""
from __future__ import annotations

import json
import shutil
import tempfile
from pathlib import Path

from . import repo


def main(version: str, *, force: bool = False) -> None:
    tag = f"v{version}"
    tarball = f"overlord-{version}-darwin-arm64.tar.gz"
    if not repo.tag_exists(tag):
        repo.die(f"{tag} is not tagged: run `just release-bump` first")
    if not force and tarball in repo.release_asset_names(tag):
        repo.log(f"{tag} already carries {tarball}")
        return

    dist = repo.ROOT / "dist"
    work = None
    checkout = repo.ROOT
    if repo.git("rev-parse", "HEAD") != repo.tag_commit(tag):
        work = Path(tempfile.mkdtemp(prefix="overlord-runtime-"))
        repo.git("worktree", "add", "--quiet", "--detach", str(work), tag)
        checkout = work
    try:
        if dist.exists():
            shutil.rmtree(dist)
        repo.run(
            [str(checkout / "packaging" / "release" / "build.sh"), "--tag", tag, str(dist)],
            cwd=checkout, stream=True,
        )

        sums = dist / "SHA256SUMS"
        repo.run(["shasum", "-a", "256", "-c", "SHA256SUMS"], cwd=dist)
        if not sums.exists():
            repo.die("build.sh left no SHA256SUMS")

        out = repo.run(["tar", "-xzOf", str(dist / tarball), f"overlord-{version}/version.json"]).stdout
        stamped = json.loads(out)
        expected = {"version": version, "tag": tag, "commit": repo.tag_commit(tag)}
        for key, want in expected.items():
            if stamped.get(key) != want:
                repo.die(f"version.json's {key} is {stamped.get(key)!r}, expected {want!r}")

        repo.run(
            ["gh", "release", "upload", tag, str(dist / tarball), str(sums), "--clobber", "--repo", repo.REPO],
            env=repo.env_for("repo"), stream=True,
        )
        repo.log(f"{tag}: {tarball} and SHA256SUMS attached")
    finally:
        if work is not None:
            repo.run(["git", "worktree", "remove", "--force", str(work)], check=False)
            shutil.rmtree(work, ignore_errors=True)
