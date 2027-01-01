#!/usr/bin/env python3
"""Install the recorder for real on a machine that is thrown away afterwards.

    python3 scripts/recorder/install_tests.py

It does what an owner does: install.py, then a terminal of a real herdr-core, a
recorder that is killed, an update and the removal, with the service manager of
the system (launchd, systemd). It changes the account it runs in, so it runs on a
runner of GitHub's only, and says so everywhere else.
"""

from __future__ import annotations

import json
import os
import platform
import signal
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import core_tests

HERE = Path(__file__).resolve().parent
# The one that a Mac has of itself, and an owner therefore runs.
PYTHON = "/usr/bin/python3" if platform.system() == "Darwin" else sys.executable
PROGRAM = Path.home() / ".local/bin/yebisu-recorder"
LABEL = "com.shin1ohno.yebisu-recorder"
# Shown before the kill, and after it.
WORDS = ("夜の記録は引っ越しの前", "夜の記録は再開のあと")


class Failed(Exception):
    """Something is not as an owner has to find it."""


def is_thrown_away(variables) -> bool:
    return variables.get("RUNNER_ENVIRONMENT") == "github-hosted"


def run(*command, check=True) -> str:
    answer = subprocess.run([str(one) for one in command], stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                            text=True, encoding="utf-8", timeout=1200, check=False)
    if check and answer.returncode:
        raise Failed(f"{command[:3]} ended with {answer.returncode}: {answer.stdout[-2000:]}")
    return answer.stdout


def until(what: str, seconds: float, find):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        found = find()
        if found:
            return found
        time.sleep(0.3)
    raise Failed(f"waited {seconds} s for {what}")


def status() -> dict:
    return json.loads(run(PROGRAM, "status", "--json"))


def service() -> str:
    """What the system says of the service; empty when it has none."""
    if platform.system() != "Darwin":
        said = run("systemctl", "--user", "show", "-p", "MainPID", "-p", "LoadState", "yebisu-recorder", check=False)
        return said if "LoadState=loaded" in said else ""
    for domain in ("gui", "user"):
        said = run("launchctl", "print", f"{domain}/{os.getuid()}/{LABEL}", check=False)
        if "program = " in said:
            return said
    return ""


def pid_in(said: str) -> int:
    """The process of the service, 0 when none runs."""
    for line in said.splitlines():
        name, _, value = line.strip().replace(" = ", "=").partition("=")
        if name in ("pid", "MainPID") and value.isdigit():
            return int(value)
    return 0


def another(what: str, than: int) -> int:
    def found() -> int:
        pid = pid_in(service())
        return 0 if pid == than else pid
    return until(what, 30, found)


def is_found(words: str) -> bool:
    return words in run(PROGRAM, "search", words, check=False)


def say(core: Path, name: str, words: str) -> None:
    run(core, "run", "--bg", "--name", name, "--", "sh", "-c", f"echo '{words}'; sleep 600")


def trial(core: Path) -> None:
    begun = time.monotonic()
    said = run(PYTHON, HERE / "install.py")
    print(said[-900:], flush=True)
    named = [line.split(maxsplit=1)[1] for line in said.splitlines() if line.startswith("recordings ")]
    if len(named) != 1 or not Path(named[0]).is_dir():
        raise Failed("it does not say where the recordings are")
    print(f"installed after {time.monotonic() - begun:.0f} s", flush=True)
    first = until("the service", 30, lambda: pid_in(service()))
    until("a recorder that records", 30, lambda: status()["recording"])
    run(core, "server", "start")
    say(core, "before", WORDS[0])
    until("the first words", 30, lambda: is_found(WORDS[0]))
    print("\n".join(line for line in service().splitlines() if "NumberOfFiles" in line or "state = " in line))

    os.kill(first, signal.SIGKILL)
    second = another("the recorder after the kill", first)
    say(core, "after", WORDS[1])
    until("the words after the kill", 30, lambda: is_found(WORDS[1]))
    if not is_found(WORDS[0]):
        raise Failed("the words before the kill are gone")
    causes = [gap["cause"] for line in run(PROGRAM, "terminals", "--json").splitlines()
              for gap in json.loads(line)["gaps"]]
    print(f"killed {first}, back as {second}, gaps: {causes}", flush=True)
    if "recorder_down" not in causes:
        raise Failed("the time without a recorder is not declared")

    print(run(PYTHON, HERE / "install.py")[-300:], flush=True)
    third = another("the recorder after the update", second)
    until("the words after the update", 30, lambda: is_found(WORDS[1]))
    print(f"updated: {second}, then {third}", flush=True)
    print(run(PROGRAM, "verify").splitlines()[-1], flush=True)

    built = HERE.parent.parent / "target/recorder/target/release/yebisu-recorder"
    print(run(built, "uninstall", "--forget-everything"), flush=True)
    until("the end of the service", 30, lambda: not service())
    if PROGRAM.exists() or Path(named[0]).exists():
        raise Failed("something is left behind")


def main() -> int:
    if not is_thrown_away(os.environ):
        print("install_tests: this installs a service into this account, so it runs on a runner of GitHub's only")
        return 0
    os.environ["HC_SESSION"] = "yebisu-install"
    try:
        core = core_tests.fetch(core_tests.target(platform.system(), platform.machine()),
                                core_tests.ROOT / "target/recorder-core" / core_tests.VERSION)
        try:
            trial(core)
        finally:
            run(core, "server", "stop", check=False)
    except (Failed, core_tests.Refused, OSError, subprocess.SubprocessError) as error:
        print(f"install_tests: {error}", file=sys.stderr)
        print(service()[:4000], file=sys.stderr)
        return 1
    print("installed, recorded, killed, updated and removed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
