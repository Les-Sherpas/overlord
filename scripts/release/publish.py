"""The GitHub release release-please creates when its PR merges: notes are the changelog entry."""
from __future__ import annotations

import tempfile
from pathlib import Path

from . import repo


def section(version: str) -> str:
    """The changelog entry for version, heading to the next release."""
    text = repo.CHANGELOG.read_text()
    start = text.find(f"## [{version}]")
    if start < 0:
        repo.die(f"CHANGELOG.md has no entry for {version}: run `just release-bump` first")
    end = text.find("\n## [", start + 1)
    return (text[start:end] if end > 0 else text[start:]).rstrip() + "\n"


def main(version: str, *, force: bool = False) -> None:
    tag = f"v{version}"
    if not repo.tag_exists(tag):
        repo.die(f"{tag} is not tagged: run `just release-bump` first")
    if repo.release_exists(tag):
        if not force:
            repo.log(f"{tag} already has a release")
            return
        repo.run(["gh", "release", "delete", tag, "--repo", repo.REPO, "--yes"], env=repo.env_for("repo"))

    notes = Path(tempfile.mkstemp(prefix="overlord-notes-", suffix=".md")[1])
    try:
        notes.write_text(section(version))
        repo.run(
            ["gh", "release", "create", tag, "--repo", repo.REPO, "--title", tag,
             "--notes-file", str(notes), "--latest"],
            env=repo.env_for("repo"),
        )
    finally:
        notes.unlink(missing_ok=True)
    repo.log(f"{tag}: release published")
