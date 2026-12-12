"""The app zip, runtime tarball and Casks/overlord.rb on the Les Sherpas tap.

Mirrors .woodpecker/scripts/linux-homebrew-tap.sh, the automated tap publisher: the zip and the runtime tarball on this
repository's release are read, never rebuilt; both of their SHA256SUMS lines are checked; the tap's overlord-vX.Y.Z
release takes the zip, the tarball and SHA256SUMS before the cask points at it. `brew install --cask overlord` reads the
zip, and an Overlord on the "Les-Sherpas Homebrew Tap" update channel (`upgrade.channel`) reads the cask's version and
downloads the tarball from the tap's release.
"""
from __future__ import annotations

import base64
import os
import shutil
import tempfile
from pathlib import Path

from . import repo

BOT = ("github-actions[bot]", "41898282+github-actions[bot]@users.noreply.github.com")


def token() -> str:
    login = repo.account("tap")
    if login:
        return repo.gh_token(login)
    return repo.run(["gh", "auth", "token"]).stdout.strip()


def gh_with(auth: str, *args: str) -> str:
    env = dict(os.environ, GH_TOKEN=auth)
    return repo.run(["gh", *args], env=env).stdout


def git_with(auth: str, *args: str, cwd: Path) -> str:
    header = "Authorization: Basic " + base64.b64encode(f"x-access-token:{auth}".encode()).decode()
    return repo.run(["git", "-c", f"http.extraheader={header}", *args], cwd=cwd).stdout.strip()


def main(version: str, *, force: bool = False) -> None:
    tag = f"v{version}"
    release = f"overlord-v{version}"
    zip_name = f"Overlord-{version}.zip"
    tarball = f"overlord-{version}-darwin-arm64.tar.gz"
    source_assets = repo.release_asset_names(tag)
    if zip_name not in source_assets:
        repo.die(f"{tag} carries no {zip_name}: run `just release-app` first")
    if tarball not in source_assets or "SHA256SUMS" not in source_assets:
        repo.die(f"{tag} carries no {tarball} and SHA256SUMS: run `just release-runtime` first")

    assets = (zip_name, tarball, "SHA256SUMS")
    auth = token()
    work = Path(tempfile.mkdtemp(prefix="overlord-tap-"))
    try:
        downloaded = work / "dist"
        downloaded.mkdir()
        # The release's own identity reads it: the tap token has no access to Les-Sherpas/overlord.
        patterns = [arg for name in assets for arg in ("--pattern", name)]
        repo.run(
            ["gh", "release", "download", tag, "--repo", repo.REPO, *patterns, "--dir", str(downloaded)],
            env=repo.env_for("repo"),
        )
        lines = (downloaded / "SHA256SUMS").read_text().splitlines()
        for name in (zip_name, tarball):
            line = next((line for line in lines if line.split()[-1].lstrip("*") == name), None)
            if line is None:
                repo.die(f"SHA256SUMS has no {name}")
            repo.run(["shasum", "-a", "256", "-c", "-"], cwd=downloaded, input_text=line + "\n")
            if name == zip_name:
                checksum = line.split()[0]

        git_with(auth, "clone", "--quiet", f"https://github.com/{repo.TAP}.git", str(work / "tap"), cwd=work)
        cask = work / "tap" / "Casks" / "overlord.rb"
        cask_version = cask.read_text().split('version "')[1].split('"')[0] if cask.exists() else "0.0.0"

        released = repo.release_exists(release, repo_name=repo.TAP)
        shipped = repo.release_asset_names(release, repo_name=repo.TAP) if released else set()
        if not force and cask_version == version and {tarball, "SHA256SUMS"} <= shipped:
            repo.log(f"the tap already ships Overlord {version}")
            return

        uploaded = [str(downloaded / name) for name in assets]
        if released:
            gh_with(auth, "release", "upload", release, *uploaded, "--clobber", "--repo", repo.TAP)
        else:
            gh_with(
                auth, "release", "create", release, *uploaded,
                "--repo", repo.TAP, "--latest=false", "--title", f"Overlord {version}",
                "--notes", f"Overlord.app and the runtime of {repo.REPO} {tag}. Casks/overlord.rb installs the app; "
                           "overlord upgrade reads the runtime on the Les-Sherpas Homebrew Tap channel.",
            )
        repo.log(f"{repo.TAP}:{release} carries {zip_name}, {tarball} and SHA256SUMS")

        repo.run(
            [str(repo.ROOT / "packaging" / "homebrew" / "update-cask.sh"),
             version, checksum, str(repo.ROOT / "packaging" / "homebrew" / "overlord.rb"), str(cask)]
        )
        repo.run(["git", "add", "Casks/overlord.rb"], cwd=work / "tap")
        changed = repo.run(["git", "diff", "--cached", "--quiet"], cwd=work / "tap", check=False).returncode != 0
        if not changed:
            repo.log(f"the tap's cask already ships {version}")
            return
        repo.run(
            ["git", "-c", f"user.name={BOT[0]}", "-c", f"user.email={BOT[1]}",
             "commit", "--quiet", "-m", f"overlord {version}"],
            cwd=work / "tap",
        )
        git_with(auth, "pull", "--rebase", "--quiet", cwd=work / "tap")
        git_with(auth, "push", "--quiet", cwd=work / "tap")
        repo.log(f"{repo.TAP}: Casks/overlord.rb now ships {version}")
    finally:
        shutil.rmtree(work, ignore_errors=True)
