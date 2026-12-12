"""Bump, changelog, release commit, tag, pushed: what merging release-please's release PR does.

Version choice mirrors release-please: a `!` header or a BREAKING CHANGE footer is major, a `feat` minor,
anything else a patch. The changelog shows what release-please shows here (Features, Bug Fixes, Performance
Improvements, Reverts, Code Refactoring); ci, chore, docs, build, test and style stay out of it.
"""
from __future__ import annotations

import datetime
import json
import re
import tempfile
from pathlib import Path

from . import repo

BOT = ("github-actions[bot]", "41898282+github-actions[bot]@users.noreply.github.com")

SECTIONS = (
    ("feat", "Features"),
    ("fix", "Bug Fixes"),
    ("perf", "Performance Improvements"),
    ("revert", "Reverts"),
    ("refactor", "Code Refactoring"),
)
HIDDEN = ("docs", "style", "chore", "test", "build", "ci")

HEADER = re.compile(r"^(?P<type>[a-zA-Z]+)(?:\((?P<scope>[^)]*)\))?(?P<bang>!)?: (?P<subject>.+)$")
PR = re.compile(r" \(#(?P<pr>\d+)\)$")
BREAKING = re.compile(r"^BREAKING[ -]CHANGE:\s*(?P<text>.+)$", re.MULTILINE)


def link(path: str, label: str) -> str:
    return f"[{label}](https://github.com/{repo.REPO}/{path})"


def parse(commits: list[dict[str, str]]) -> tuple[dict[str, list[str]], list[str], list[str]]:
    """(sectioned entries, breaking changes, ignored subjects)."""
    entries: dict[str, list[str]] = {}
    breaking: list[str] = []
    ignored: list[str] = []
    for commit in commits:
        subject = commit["subject"]
        match = HEADER.match(subject)
        if not match:
            if not subject.startswith("chore(main): release "):
                ignored.append(subject)
            continue
        kind, scope = match.group("type").lower(), match.group("scope")
        text = match.group("subject")
        pr = PR.search(text)
        trailers = ""
        if pr:
            text = text[: pr.start()]
            number = pr.group("pr")
            trailers = f" ({link('issues/' + number, '#' + number)})"
        trailer = trailers + f" ({link('commit/' + commit['sha'], commit['sha'][:7])})"
        line = f"* **{scope}:** {text}{trailer}" if scope else f"* {text}{trailer}"
        foot = BREAKING.search(commit["body"])
        if match.group("bang") or foot:
            breaking.append(line if match.group("bang") else f"* {foot.group('text')}")
        if kind in HIDDEN:
            continue
        section = dict(SECTIONS).get(kind)
        if section is None:
            ignored.append(subject)
            continue
        entries.setdefault(section, []).append(line)
    return entries, breaking, ignored


def next_version(previous: str, commits: list[dict[str, str]]) -> str:
    major, minor, patch = repo.version_key(previous)
    kinds = []
    breaking = False
    for commit in commits:
        match = HEADER.match(commit["subject"])
        if not match:
            continue
        kinds.append(match.group("type").lower())
        if match.group("bang") or BREAKING.search(commit["body"]):
            breaking = True
    if breaking:
        return f"{major + 1}.0.0"
    if "feat" in kinds:
        return f"{major}.{minor + 1}.0"
    return f"{major}.{minor}.{patch + 1}"


def entry(version: str, since: str, commits: list[dict[str, str]]) -> str:
    """The changelog entry; `since` is the ref the commits are read from: `v<previous>`, or the bootstrap sha before
    this history's first release."""
    date = datetime.date.today().isoformat()
    compare = f"https://github.com/{repo.REPO}/compare/{since}...v{version}"
    sections, breaking, _ = parse(commits)
    lines = [f"## [{version}]({compare}) ({date})", ""]
    if breaking:
        lines += ["### ⚠ BREAKING CHANGES", ""] + breaking + [""]
    for _, title in SECTIONS:
        if sections.get(title):
            lines += [f"### {title}", ""] + sections[title] + [""]
    return "\n".join(lines).rstrip() + "\n"


def bump_cargo_toml(version: str) -> None:
    text = repo.CARGO_TOML.read_text()
    head, sep, rest = text.partition("[workspace.package]")
    if not sep:
        repo.die("Cargo.toml has no [workspace.package]")
    body, sep2, tail = rest.partition("\n[")
    body, count = re.subn(r'(?m)^version = "[^"]*"$', f'version = "{version}"', body, count=1)
    if count != 1:
        repo.die("Cargo.toml's [workspace.package] has no single version line")
    repo.CARGO_TOML.write_text(head + sep + body + sep2 + tail)


def bump_cargo_lock(version: str) -> None:
    """Every package without a `source` is a workspace crate, and each inherits `[workspace.package] version`
    (scripts/workspace-version.test.ts), as release-please-config.json's Cargo.lock jsonpath assumes too."""
    blocks = repo.CARGO_LOCK.read_text().split("[[package]]")
    for index, block in enumerate(blocks):
        name = re.search(r'(?m)^name = "([^"]+)"$', block)
        if name and not re.search(r"(?m)^source = ", block):
            blocks[index], count = re.subn(r'(?m)^version = "[^"]*"$', f'version = "{version}"', block, count=1)
            if count != 1:
                repo.die(f"Cargo.lock's {name.group(1)} block has no version line")
    repo.CARGO_LOCK.write_text("[[package]]".join(blocks))


def prepend_changelog(body: str) -> None:
    text = repo.CHANGELOG.read_text()
    head = "# Changelog\n\n"
    if not text.startswith(head):
        repo.die("CHANGELOG.md does not start with `# Changelog`")
    repo.CHANGELOG.write_text(head + body + "\n" + text[len(head):])


def main(want: str | None, *, dry_run: bool = False, self_merge: bool = False) -> str:
    repo.run(["git", "fetch", "--tags", "--quiet", "origin", "main"])
    previous = repo.previous_version()
    latest = repo.latest_tag()
    # Before this history's first release no tag exists: the manifest's version was inherited with the root commit
    # (released in the archived history), so it is never resumed or tagged here and commits read from bootstrap-sha.
    since = f"v{previous}" if latest is not None else repo.bootstrap_sha()
    version = repo.resolve_version(want) if want not in (None, "", "auto") else None

    if version is None and latest is not None and previous != latest.removeprefix("v"):
        # The manifest names a release with no tag: its merge landed and the tag did not.
        version = previous
    if version is not None:
        tag = f"v{version}"
        if repo.tag_exists(tag):
            repo.log(f"{tag} already exists: nothing to bump")
            return version
        if version == previous:
            if latest is None:
                repo.die(
                    f"{version} is the version this history started from (bootstrap-sha {since[:7]}): "
                    "it was released in the archived repository and is never tagged here"
                )
            # Resume: the release commit is on main, its tag is not. v<previous> does not exist: never read it.
            sha = repo.release_commit(version)
            if sha is None:
                repo.die(f"the manifest says {version} but no commit on origin/main writes it")
            if dry_run:
                return version
            repo.git("tag", tag, sha)
            repo.run(["git", "push", "--quiet", "origin", tag])
            repo.log(f"pushed {tag} at {sha[:7]}")
            return version

    commits = repo.commits_since(since)
    if version is None:
        # release-please cuts nothing when nothing releasable landed: a patch bump of no change is an empty release.
        sections, breaking, _ = parse(commits)
        if not sections and not breaking:
            repo.die(f"nothing to release since {since}: no feat, fix, perf, revert or refactor commit")
        version = next_version(previous, commits)
    tag = f"v{version}"

    if repo.git("status", "--porcelain"):
        repo.die("the working tree has changes: commit or stash them before cutting a release")
    if repo.git("rev-parse", "HEAD") != repo.git("rev-parse", "origin/main"):
        repo.die("HEAD is not origin/main: `git switch main && git pull --ff-only` first")

    sections, breaking, ignored = parse(commits)
    body = entry(version, since, commits)
    repo.log(f"cutting {version} from {previous}: {len(commits)} commit(s)")
    repo.log("\n" + body)
    if ignored:
        repo.log("not in the changelog (non-conventional or hidden type):\n  " + "\n  ".join(ignored))
    if dry_run:
        return version

    notes = Path(tempfile.mkstemp(prefix="overlord-notes-", suffix=".md")[1])
    notes.write_text(body)
    try:
        bump_cargo_toml(version)
        bump_cargo_lock(version)
        manifest = json.loads(repo.MANIFEST.read_text())
        manifest["."] = version
        repo.MANIFEST.write_text(json.dumps(manifest, indent=2) + "\n")
        prepend_changelog(body)
        # Cargo proves the edited lock is what the tree says.
        repo.run(["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"], stream=True)
        repo.git("add", "--all")
        if not repo.git("diff", "--cached", "--name-only"):
            repo.die("the release commit is empty: the tree already names this version")
        repo.run(
            ["git", "-c", f"user.name={BOT[0]}", "-c", f"user.email={BOT[1]}",
             "commit", "--quiet", "-m", f"chore(main): release {version}"]
        )

        # The release lands the way release-please's does: a branch, a pull request, its merge.
        branch = f"release-{version}"
        repo.git("switch", "--quiet", "-c", branch)
        repo.run(["git", "push", "--quiet", "origin", branch], stream=True)
        env = repo.env_for("repo")
        repo.run(
            ["gh", "pr", "create", "--repo", repo.REPO, "--base", "main",
             "--title", f"chore(main): release {version}", "--body-file", str(notes)],
            env=env,
        )
        if not self_merge:
            repo.die(
                f"release PR {branch} is open and not merged: merge it through a merge slot "
                f"(merge_order, merge_attach, merge_update ready, wait for the call), then run `just release-cut {version}` "
                f"again: it finds the release commit on main and only tags it. "
                f"A human can pass --self-merge to merge it from here"
            )
        merged = repo.run(
            ["gh", "pr", "merge", branch, "--repo", repo.REPO, "--squash",
             "--delete-branch", "--subject", f"chore(main): release {version}"],
            env=env, check=False,
        )
        if merged.returncode != 0:
            # Required checks still running or a review gate: an admin merge bypasses them, as release-please's bot does.
            repo.run(
                ["gh", "pr", "merge", branch, "--repo", repo.REPO, "--squash",
                 "--delete-branch", "--admin", "--subject", f"chore(main): release {version}"],
                env=env,
            )
        repo.git("switch", "--quiet", "main")
        # The squash merge is a new commit: local main carries the pre-merge one, so it fast-forwards nowhere.
        repo.git("fetch", "--quiet", "origin", "main")
        repo.git("reset", "--hard", "origin/main")
        repo.run(["git", "branch", "-D", branch], check=False)

        sha = repo.release_commit(version)
        if sha is None:
            repo.die(f"no commit on origin/main carries the {version} release")
        repo.git("tag", tag, sha)
        repo.run(["git", "push", "--quiet", "origin", tag])
        repo.log(f"pushed {tag}")
    finally:
        notes.unlink(missing_ok=True)
    return version
