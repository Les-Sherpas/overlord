"""What a release run shows: a Rich progress bar with the commands' output streamed above it, or, with --agent, nothing
until the end and then one JSON report.

Human mode writes to stderr (stdout carries the version, the one line a caller may capture). Each command's output lines
are printed above the bar as they arrive, so the terminal shows the same thing the command would. Agent mode prints no
live output: it keeps the steps, their notes and durations, and the tail of the output of the command that failed, and
emits them once, on stdout, when the run ends.
"""
from __future__ import annotations

import json
import sys
import time
from collections import deque
from contextlib import contextmanager

TAIL = 40


class ReleaseError(Exception):
    """A release step cannot go on; the message says why."""


class Ui:
    def __init__(self, agent: bool = False) -> None:
        self.agent = agent
        self.steps: list[dict] = []
        self.tail: deque[str] = deque(maxlen=TAIL)
        self.command_line = ""
        self._progress = None
        self._task = None

    # -- the run -----------------------------------------------------------------------------------------------------

    def begin(self, total: int) -> None:
        if self.agent:
            return
        from rich.console import Console
        from rich.progress import BarColumn, MofNCompleteColumn, Progress, SpinnerColumn, TextColumn, TimeElapsedColumn

        self._progress = Progress(
            SpinnerColumn(),
            TextColumn("[bold]{task.fields[step]}"),
            BarColumn(),
            MofNCompleteColumn(),
            TimeElapsedColumn(),
            TextColumn("[dim]{task.description}", justify="left"),
            console=Console(stderr=True),
        )
        self._progress.start()
        self._task = self._progress.add_task("", total=total, step="")

    @contextmanager
    def step(self, name: str):
        record = {"step": name, "status": "running", "seconds": 0.0, "notes": []}
        self.steps.append(record)
        started = time.monotonic()
        if self._progress is not None:
            self._progress.update(self._task, step=name, description="")
        try:
            yield
        except BaseException:
            record["status"] = "failed"
            raise
        else:
            record["status"] = "done"
            if self._progress is not None:
                self._progress.advance(self._task)
        finally:
            record["seconds"] = round(time.monotonic() - started, 1)

    def finish(self, *, version: str | None, error: str | None) -> None:
        if self._progress is not None:
            self._progress.stop()
        if self.agent:
            report = {"ok": error is None, "version": version, "steps": self.steps}
            if error is not None:
                report["error"] = {"message": error, "command": self.command_line, "output_tail": list(self.tail)}
            print(json.dumps(report, indent=2))
        elif error is not None:
            print(f"error: {error}", file=sys.stderr)
        elif version:
            print(version)

    # -- what a step reports -----------------------------------------------------------------------------------------

    def note(self, message: str) -> None:
        if self.steps:
            self.steps[-1]["notes"].append(message)
        if not self.agent:
            self._print(message, "· ")

    def command(self, argv) -> None:
        self.command_line = " ".join(str(part) for part in argv)
        self.tail.clear()
        if self._progress is not None:
            self._progress.update(self._task, description=self.command_line[:80])

    def stream(self, line: str) -> None:
        self.tail.append(line)
        if not self.agent:
            self._print(line, "  ")

    def _print(self, text: str, prefix: str) -> None:
        from rich.text import Text

        if self._progress is not None:
            self._progress.console.print(Text(prefix + text))
        else:
            print(prefix + text, file=sys.stderr, flush=True)


ui = Ui()


def configure(agent: bool) -> Ui:
    global ui
    ui = Ui(agent)
    return ui
