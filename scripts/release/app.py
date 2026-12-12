"""Overlord-X.Y.Z.zip on the release: the app the Homebrew cask installs, with its SHA256SUMS line.

Mirrors release-build.yml's app steps: packaging/macos/build-app.sh, the version stamped into Info.plist (stamping
breaks the ad hoc signature, so it is signed again), the checks run on what a Mac unpacks, then the zip and the sums.
"""
from __future__ import annotations

import shutil
import subprocess
import tempfile
from pathlib import Path

from . import repo


def main(version: str, *, force: bool = False) -> None:
    tag = f"v{version}"
    tarball = f"overlord-{version}-darwin-arm64.tar.gz"
    zip_name = f"Overlord-{version}.zip"
    if not repo.tag_exists(tag):
        repo.die(f"{tag} is not tagged: run `just release-bump` first")
    if not force and zip_name in repo.release_asset_names(tag):
        repo.log(f"{tag} already carries {zip_name}")
        return

    dist = repo.ROOT / "dist"
    dist.mkdir(parents=True, exist_ok=True)
    app = repo.run([str(repo.ROOT / "packaging" / "macos" / "build-app.sh"), str(dist / "app")], stream=True).stdout.strip()
    repo.run(["plutil", "-replace", "CFBundleShortVersionString", "-string", version, f"{app}/Contents/Info.plist"])
    repo.run(["plutil", "-replace", "CFBundleVersion", "-string", version, f"{app}/Contents/Info.plist"])
    repo.run(["codesign", "--force", "--sign", "-", app])
    repo.run(["codesign", "--verify", "--strict", app])
    repo.run(["ditto", "-c", "-k", "--keepParent", app, str(dist / zip_name)])

    unpacked = Path(tempfile.mkdtemp(prefix="overlord-app-"))
    try:
        repo.run(["ditto", "-x", "-k", str(dist / zip_name), str(unpacked)])
        built = unpacked / "Overlord.app"
        repo.run(["codesign", "--verify", "--strict", "--verbose=2", str(built)])
        for key in ("CFBundleShortVersionString", "CFBundleVersion"):
            stamped = repo.run(["plutil", "-extract", key, "raw", f"{built}/Contents/Info.plist"]).stdout.strip()
            if stamped != version:
                repo.die(f"the app's {key} is {stamped}, the tag {version}")
        for path in ("Contents/MacOS/Overlord", "Contents/Resources/launcher.sh", "Contents/Resources/install", "Contents/Resources/core-app"):
            if not (built / path).stat().st_mode & 0o111:
                repo.die(f"the app's {path} is not executable")
        kind = subprocess.run(["file", "-b", str(built / "Contents/MacOS/Overlord")], capture_output=True, text=True).stdout
        if "Mach-O 64-bit executable arm64" not in kind:
            repo.die(f"the app's main executable is not an arm64 Mach-O: {kind.strip()}")
    finally:
        shutil.rmtree(unpacked, ignore_errors=True)

    # The sums keep the published tarball line Macs already checked; only the zip's line is added.
    if tarball in repo.release_asset_names(tag):
        published = dist / "published"
        published.mkdir(exist_ok=True)
        repo.run(
            ["gh", "release", "download", tag, "--repo", repo.REPO, "--pattern", "SHA256SUMS", "--dir", str(published)],
            env=repo.env_for("repo"),
        )
        lines = (published / "SHA256SUMS").read_text().splitlines()
        if not any(line.split()[-1].lstrip("*") == tarball for line in lines):
            repo.die(f"the published SHA256SUMS has no line for {tarball}")
        (dist / "SHA256SUMS").write_text("\n".join(line for line in lines if line.split()[-1].lstrip("*") != zip_name) + "\n")
    sums = dist / "SHA256SUMS"
    if not sums.exists():
        repo.die(f"no {sums}: run `just release-runtime` first")
    with sums.open("a") as handle:
        handle.write(repo.run(["shasum", "-a", "256", zip_name], cwd=dist).stdout)
    repo.run(["shasum", "-a", "256", "-c", "SHA256SUMS", "--ignore-missing"], cwd=dist)

    repo.run(["gh", "release", "upload", tag, str(dist / zip_name), "--clobber", "--repo", repo.REPO], env=repo.env_for("repo"), stream=True)
    repo.run(["gh", "release", "upload", tag, str(sums), "--clobber", "--repo", repo.REPO], env=repo.env_for("repo"))
    repo.log(f"{tag}: {zip_name} attached, SHA256SUMS carries its line")
