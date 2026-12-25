"""How the script leads the UI test: numbered files in one folder.

A Simulator shares the Mac's files, and a file needs neither a port nor an
exception from App Transport Security. `order-N.json` says what the owner does
next, `seen-N.json` what the app showed then. `seen-0.json` says that the test
has begun. phone/UITests/HostTests.swift is the other side.

What the app shows is never taken as proof of what an agent got.
"""

from __future__ import annotations

import json
import os
import time
from pathlib import Path
from typing import Any, Callable

Json = dict[str, Any]


class Stuck(Exception):
    """The other side ended, or did not answer in time."""


def put(path: Path, value: Json) -> None:
    """The other side sees the whole file or none."""
    draft = path.with_suffix(".draft")
    draft.write_text(json.dumps(value, ensure_ascii=False), encoding="utf-8")
    os.replace(draft, path)


def take(path: Path, patience: float, is_alive: Callable[[], bool]) -> Json:
    end = time.monotonic() + patience
    while True:
        # Asked before looking: the last file may come just before the end.
        alive = is_alive()
        if path.exists():
            return json.loads(path.read_text(encoding="utf-8"))
        if not alive:
            raise Stuck(f"the app's side ended before {path.name}")
        if time.monotonic() > end:
            raise Stuck(f"no {path.name} within {patience:.0f} s")
        time.sleep(0.05)


class Desk:
    """The script's side. One order at a time."""

    def __init__(self, folder: Path, patience: float = 240):
        self.folder, self.patience = folder, patience
        self.number = 0
        self.is_alive: Callable[[], bool] = lambda: True
        folder.mkdir(parents=True, exist_ok=True)

    def begin(self, patience: float) -> None:
        """Waits until the UI test runs. Installing the app takes a while."""
        take(self.folder / "seen-0.json", patience, self.is_alive)

    def give(self, do: str, **more: Any) -> None:
        self.number += 1
        put(self.folder / f"order-{self.number}.json", {"do": do, **more})

    def seen(self) -> Json:
        return take(self.folder / f"seen-{self.number}.json", self.patience, self.is_alive)

    def ask(self, do: str, **more: Any) -> Json:
        self.give(do, **more)
        return self.seen()
