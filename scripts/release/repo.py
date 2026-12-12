"""Shared facts and helpers: the repository, the tap, gh identities, git and gh calls, tags and versions."""
from __future__ import annotations

import json
import os
import re
import subprocess
import threading
from pathlib import Path

from . import ui as _ui
from .ui import ReleaseError

ROOT = Path(__file__).resolve().parents[2]
REPO = "Les-Sherpas/overlord"
TAP = "Les-Sherpas/homebrew-tap"
MANIFEST = ROOT / ".release-please-manifest.json"
CONFIG = ROOT / "release-please-config.json"
CARGO_TOML = ROOT / "Cargo.toml"
CARGO_LOCK = ROOT / "Cargo.lock"
CHANGELOG = ROOT / "CHANGELOG.md"

TAG = re.compile(r"^v(\d+\.\d+\.\d+)$")


def log(message: str) -> None:
    _ui.ui.note(message)


def die(message: str) -> None:
    raise ReleaseError(message)


def account(kind: str) -> str | None:
    """The gh account a step reads its repositories with, when the caller pins one.

    OVERLORD_RELEASE_GH_ACCOUNT writes Les-Sherpas/overlord, OVERLORD_TAP_GH_ACCOUNT pushes the tap.
    Unset, gh's own ambient credentials are used, as on a runner.
    """
    var = "OVERLORD_RELEASE_GH_ACCOUNT" if kind == "repo" else "OVERLORD_TAP_GH_ACCOUNT"
    return os.environ.get(var) or None


def gh_token(login: str) -> str:
    found = subprocess.run(["gh", "auth", "token", "-u", login], capture_output=True, text=True)
    token = found.stdout.strip()
    if found.returncode != 0 or not token:
        die(f"gh has no token for {login}: `gh auth login` or fix OVERLORD_RELEASE_GH_ACCOUNT/OVERLORD_TAP_GH_ACCOUNT")
    return token


def env_for(kind: str) -> dict[str, str]:
    env = dict(os.environ)
    login = account(kind)
    if login:
        env["GH_TOKEN"] = gh_token(login)
    return env


def _stream(argv, cwd, env) -> subprocess.CompletedProcess:
    """Run argv, handing each output line to the display as it arrives; stdout and stderr stay apart for the caller."""
    proc = subprocess.Popen(
        argv, cwd=cwd, env=env, text=True, bufsize=1,
        stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
    )
    out: list[str] = []
    err: list[str] = []

    def pump(pipe, sink: list[str]) -> None:
        for line in pipe:
            sink.append(line)
            _ui.ui.stream(line.rstrip("\n"))

    threads = [threading.Thread(target=pump, args=(proc.stdout, out)), threading.Thread(target=pump, args=(proc.stderr, err))]
    for thread in threads:
        thread.start()
    proc.wait()
    for thread in threads:
        thread.join()
    return subprocess.CompletedProcess(argv, proc.returncode, "".join(out), "".join(err))


def run(argv, *, cwd=ROOT, env=None, check=True, capture=True, input_text=None, stream=False):
    """Run a command. stream=True shows its output live (long commands); either way stdout and stderr are returned."""
    _ui.ui.command(argv)
    if stream:
        done = _stream(argv, cwd, env)
    else:
        done = subprocess.run(argv, cwd=cwd, env=env, capture_output=capture, text=True, input=input_text)
    if check and done.returncode != 0:
        tail = (done.stderr or done.stdout or "").strip()
        die(f"{' '.join(argv)}: {tail}")
    return done


def git(*args: str) -> str:
    return run(["git", *args]).stdout.strip()


def gh(*args: str, repo_name: str = REPO, kind: str = "repo") -> str:
    kind = kind if repo_name == REPO else "tap"
    return run(["gh", *args, "--repo", repo_name], env=env_for(kind)).stdout.strip()


def tag_exists(tag: str) -> bool:
    return run(["git", "rev-parse", "--verify", "--quiet", f"refs/tags/{tag}"], check=False).returncode == 0


def tag_commit(tag: str) -> str:
    return git("rev-parse", f"{tag}^{{commit}}")


def release_exists(tag: str, *, repo_name: str = REPO) -> bool:
    return run(["gh", "release", "view", tag, "--repo", repo_name], env=env_for("repo" if repo_name == REPO else "tap"), check=False).returncode == 0


def release_asset_names(tag: str, *, repo_name: str = REPO) -> set[str]:
    if not release_exists(tag, repo_name=repo_name):
        return set()
    kind = "repo" if repo_name == REPO else "tap"
    out = run(["gh", "release", "view", tag, "--json", "assets", "--repo", repo_name], env=env_for(kind)).stdout
    return {asset["name"] for asset in json.loads(out or "{}").get("assets", [])}


def version_key(version: str) -> tuple[int, ...]:
    return tuple(int(part) for part in version.split("."))


def latest_tag() -> str | None:
    """The newest vX.Y.Z tag on origin/main's history, in version order; None before this history's first release.
    Clones made before the repository was recreated still hold the archived history's tags: those are not on it."""
    tags = [tag for tag in git("tag", "--list", "v*", "--merged", "origin/main").splitlines() if TAG.match(tag)]
    return max(tags, key=lambda tag: version_key(TAG.match(tag).group(1))) if tags else None


def bootstrap_sha() -> str:
    """Where the first release of this history reads its commits from: release-please-config.json's `bootstrap-sha`,
    the root commit the repository was recreated from. The manifest's version then is the one that history inherited,
    released elsewhere, never tagged here."""
    sha = json.loads(CONFIG.read_text()).get("bootstrap-sha")
    if not sha:
        die("the checkout has no vX.Y.Z tag and release-please-config.json has no bootstrap-sha to read commits from")
    return sha


def previous_version() -> str:
    return json.loads(MANIFEST.read_text())["."]


def resolve_version(want: str | None) -> str:
    """X.Y.Z from an explicit version, `vX.Y.Z`, or `auto` for the newest tag."""
    if want in (None, "", "auto"):
        latest = latest_tag()
        if latest is None:
            die("the checkout has no vX.Y.Z tag: name the version to cut")
        return TAG.match(latest).group(1)
    version = want.removeprefix("v")
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        die(f"{want} is not X.Y.Z")
    return version


def release_commit(version: str) -> str | None:
    """The newest commit on origin/main whose manifest writes version, even if main moved past it."""
    path = str(MANIFEST.relative_to(ROOT))
    for sha in git("rev-list", "origin/main", "--", path).splitlines():
        out = run(["git", "show", f"{sha}:{path}"], check=False)
        if out.returncode != 0:
            continue
        try:
            value = json.loads(out.stdout)["."]
        except (ValueError, KeyError):
            continue
        if value == version:
            return sha
    return None


def commits_since(ref: str) -> list[dict[str, str]]:
    """Every commit after ref (a tag, or the bootstrap sha), newest first: sha, subject and body."""
    out = git("log", f"{ref}..HEAD", "--format=%H%x1f%s%x1f%b%x1e")
    commits = []
    for chunk in out.split("\x1e"):
        if not chunk.strip():
            continue
        parts = chunk.split("\x1f")
        commits.append({
            "sha": parts[0].strip(),
            "subject": parts[1].strip(),
            "body": parts[2].strip() if len(parts) > 2 else "",
        })
    return commits
