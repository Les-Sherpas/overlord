#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["rich"]
# ///
"""Cut an Overlord release from one Mac, in place of release-please, release-build and homebrew-tap.

Every step is one subcommand and reads the remote before it acts, so an interrupted cut resumes where it stopped.
`just release-*` wraps them.

    scripts/cut-release.py [--agent] bump [--version X.Y.Z|auto] [--dry-run] [--self-merge]
    scripts/cut-release.py [--agent] publish|runtime|app|tap [--version X.Y.Z|auto] [--force]
    scripts/cut-release.py [--agent] all [--version ...] [--skip tap,app] [--force]
    scripts/cut-release.py [--agent] build [build.sh arguments] <out-dir>

On a terminal a Rich progress bar follows the steps, with each command's output streamed above it. --agent shows
nothing until the run ends, then prints one JSON report on stdout: ok, version, the steps with their durations and
notes, and, on failure, the message, the failing command and the tail of its output. Exit status is 1 on failure.

Identities: OVERLORD_RELEASE_GH_ACCOUNT writes Les-Sherpas/overlord, OVERLORD_TAP_GH_ACCOUNT pushes
Les-Sherpas/homebrew-tap. Unset, gh's ambient credentials are used, as on a runner.
"""
from __future__ import annotations

import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from release import app, bump, publish, repo, runtime, tap, ui  # noqa: E402

STEPS = {
    "publish": publish.main,
    "runtime": runtime.main,
    "app": app.main,
    "tap": tap.main,
}


def build(args: list[str]) -> None:
    """packaging/release/build.sh with its own arguments: the tarball and SHA256SUMS of HEAD."""
    with ui.ui.step("build"):
        repo.run([str(repo.ROOT / "packaging" / "release" / "build.sh"), *args], stream=True)


def run(argv: list[str]) -> str | None:
    """The release the arguments ask for; returns its version, None for `build`."""
    if argv and argv[0] == "build":
        # build.sh has its own --version and --tag: everything after the step is its.
        ui.ui.begin(1)
        build(argv[1:])
        return None

    parser = argparse.ArgumentParser(prog="cut-release", description=__doc__.splitlines()[0])
    parser.add_argument("step", choices=("bump", "publish", "runtime", "app", "tap", "all"))
    parser.add_argument("--version", default="auto", help="X.Y.Z, or auto for the next release-please version")
    parser.add_argument("--dry-run", action="store_true", help="bump: print the changelog it would write")
    parser.add_argument("--self-merge", action="store_true", help="bump, for a human: merge the release PR from here, --admin if checks block it")
    parser.add_argument("--force", action="store_true", help="redo a step the remote already carries")
    parser.add_argument("--skip", default="", help="all: comma-separated steps to leave out")
    args = parser.parse_args(argv)

    if args.step == "bump":
        ui.ui.begin(1)
        with ui.ui.step("bump"):
            return bump.main(args.version, dry_run=args.dry_run, self_merge=args.self_merge)

    if args.step == "all":
        skip = {name.strip() for name in args.skip.split(",") if name.strip()}
        todo = [name for name in STEPS if name not in skip]
        ui.ui.begin(1 + len(todo))
        with ui.ui.step("bump"):
            version = bump.main(args.version, dry_run=args.dry_run, self_merge=args.self_merge)
        for name in todo:
            with ui.ui.step(name):
                STEPS[name](version, force=args.force)
        return version

    ui.ui.begin(1)
    version = repo.resolve_version(args.version)
    with ui.ui.step(args.step):
        STEPS[args.step](version, force=args.force)
    return version


def main(argv: list[str] | None = None) -> int:
    argv = list(sys.argv[1:] if argv is None else argv)
    agent = "--agent" in argv
    argv = [arg for arg in argv if arg != "--agent"]
    ui.configure(agent)
    version, error = None, None
    try:
        version = run(argv)
    except ui.ReleaseError as failure:
        error = str(failure)
    except Exception as failure:  # the report must still come out, whatever broke
        error = f"{type(failure).__name__}: {failure}"
    ui.ui.finish(version=version, error=error)
    return 0 if error is None else 1


if __name__ == "__main__":
    raise SystemExit(main())
