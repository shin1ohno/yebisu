"""The owner's host in one directory: Herdr, Claude Code, yebisu-bell, and an
environment that contains nothing of the machine it runs on."""

from __future__ import annotations

import json
import os
import re
import shutil
import signal
import socket
import subprocess
import time
from collections import deque
from pathlib import Path
from typing import Any

from .apple import KEY_ID, TEAM, TOPIC, Apple
from .model import Model
from .phone import Phone
from .terminal import Terminal

Json = dict[str, Any]
DUMMY_KEY = "sk-ant-dummy-0000000000000000000000000000"
DIALOG = re.compile(r"Do you want to |↑/↓ to navigate|Would you like to proceed\?")
PROMPT = re.compile(r"^\s*❯", re.M)


class Failed(Exception):
    """A step of the test could not be done."""


def free_port() -> int:
    with socket.create_server(("127.0.0.1", 0)) as probe:
        return probe.getsockname()[1]


def is_dialog(screen: str, marker: str = "") -> bool:
    """Whether the lower part of a screen is a question that names ``marker``."""
    found = DIALOG.search(screen)
    return bool(found) and re.sub(r"\s", "", marker) in re.sub(r"\s", "", screen)


class Host:
    """``root`` must be short: names of Unix sockets end at 107 bytes."""

    def __init__(self, root: Path):
        self.root, self.home, self.state = root, root / "home", root / "state"
        self.config, self.out = self.home / ".claude", root / "out"
        for path in (self.config, self.state / "apns", self.out, root / "tmp", root / "run", root / "work"):
            path.mkdir(parents=True, exist_ok=True)
        for path in (self.state, self.state / "apns", root / "run"):
            path.chmod(0o700)
        self.program = root / "bin" / "yebisu-bell"
        self.log = open(self.out / "events.jsonl", "a", buffering=1, encoding="utf-8")
        self.model = Model(DUMMY_KEY, lambda event: self.note(src="model", **event))
        self.apple = Apple()
        self.port = free_port()
        self.serve: subprocess.Popen[bytes] | None = None
        self.herdr: Herdr | None = None
        self.phone = Phone()
        self.trusted: dict[str, Json] = {}

    def note(self, **fields: Any) -> None:
        fields.setdefault("t", time.time_ns())
        self.log.write(json.dumps(fields, ensure_ascii=False) + "\n")

    def env(self, **extra: str) -> dict[str, str]:
        """The complete environment of every program here; nothing is inherited."""
        home = str(self.home)
        return {
            "HOME": home, "CLAUDE_CONFIG_DIR": str(self.config), "TMPDIR": str(self.root / "tmp"),
            "XDG_CONFIG_HOME": f"{home}/.config", "XDG_STATE_HOME": f"{home}/.local/state",
            "XDG_DATA_HOME": f"{home}/.local/share", "XDG_CACHE_HOME": f"{home}/.cache",
            "XDG_RUNTIME_DIR": str(self.root / "run"), "YEBISU_BELL_STATE": str(self.state),
            "PATH": f"{self.root / 'bin'}:/usr/bin:/bin", "TERM": "xterm-256color", "COLORTERM": "truecolor",
            "LANG": "C.UTF-8", "SHELL": "/bin/bash", "USER": "lab",
            "ANTHROPIC_BASE_URL": self.model.url, "ANTHROPIC_API_KEY": DUMMY_KEY,
            "DISABLE_AUTOUPDATER": "1", "DISABLE_TELEMETRY": "1", "DISABLE_ERROR_REPORTING": "1",
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1", **extra}

    def version(self, name: str) -> str:
        done = subprocess.run([str(self.root / "bin" / name), "--version"], env=self.env(), cwd=self.root,
                              capture_output=True, text=True, timeout=30)
        return (done.stdout.strip().splitlines() or ["unknown"])[0]

    # --- Claude Code ---------------------------------------------------------------------------
    def folder(self, name: str) -> Path:
        """A working folder that Claude Code trusts, so that no first-run question appears."""
        work = self.root / "work" / name
        work.mkdir()
        self.trusted[str(work)] = {"hasTrustDialogAccepted": True, "hasCompletedProjectOnboarding": True,
                                   "projectOnboardingSeenCount": 9}
        (self.config / ".claude.json").write_text(json.dumps({
            "hasCompletedOnboarding": True, "lastOnboardingVersion": "2.1.358", "theme": "dark", "numStartups": 50,
            "installMethod": "native", "autoUpdates": False, "hasSeenAutoDefaultNudge": True,
            "hasResetAutoModeOptInForDefaultOffer": True, "projects": self.trusted,
            "customApiKeyResponses": {"approved": [DUMMY_KEY[-20:]], "rejected": []}}))
        settings = self.config / "settings.json"
        if not settings.exists():
            settings.write_text('{\n  "permissions": { "defaultMode": "default" }\n}\n')
        return work

    # --- yebisu-bell ---------------------------------------------------------------------------
    def configure(self, present_delay: int = 0) -> None:
        texts = {
            "config.toml": f'role = "hub"\nname = "e2e"\nlisten = "127.0.0.1:{self.port}"\n\n'
                           f'[policy]\npresent_delay_seconds = {present_delay}\n\n'
                           f'[trial]\napns_endpoint = "{self.apple.url}"\n',
            "apns/AuthKey.p8": self.apple.provider.pem(),
            "apns/config.json": json.dumps({"key_id": KEY_ID, "team_id": TEAM, "topic": TOPIC}),
        }
        for name, text in texts.items():
            path = self.state / name
            path.write_text(text)
            path.chmod(0o600)

    def bell(self, *arguments: str, check: bool = True) -> str:
        done = subprocess.run([str(self.program), *arguments], env=self.env(), cwd=self.root, text=True,
                              capture_output=True, timeout=60)
        if check and done.returncode:
            raise Failed(f"yebisu-bell {arguments[0]} ended with {done.returncode}: {done.stderr.strip()[-300:]}")
        return done.stdout

    def start(self) -> None:
        with open(self.out / "serve.log", "ab") as log:
            self.serve = subprocess.Popen([str(self.program), "serve"], env=self.env(), cwd=self.root,
                                          stdin=subprocess.DEVNULL, stdout=log, stderr=log)
        end = time.monotonic() + 60
        while self.serve.poll() is None and time.monotonic() < end:
            try:
                socket.create_connection(("127.0.0.1", self.port), 0.2).close()
                self.bell("status", "--json")
                return
            except (OSError, Failed, subprocess.TimeoutExpired):
                time.sleep(0.05)
        raise Failed("yebisu-bell serve did not come up: see out/serve.log")

    def stop(self, number: int = signal.SIGTERM) -> None:
        if self.serve:
            self.serve.send_signal(number)
            self.serve.wait(10)
            self.serve = None

    def pair(self) -> None:
        terminal = Terminal([str(self.program), "pair", "--address", f"https://127.0.0.1:{self.port}"],
                            self.env(), str(self.root))
        try:
            self.phone.pair(terminal)
            if not terminal.wait_end(5):
                raise Failed("the pair command did not end")
        finally:
            terminal.close()
        self.phone.register(self.apple.register(self.phone.inbox.put))

    def record(self) -> list[Json]:
        """The host record, line by line."""
        lines = []
        for path in sorted((self.state / "record").glob("*.jsonl")):
            lines += [json.loads(line) for line in path.read_text().splitlines() if line]
        return sorted(lines, key=lambda line: line["at_ms"])

    def close(self) -> None:
        for step in (self.stop, self.herdr.close if self.herdr else None, self.model.close, self.apple.close):
            try:
                if step:
                    step()
            except (OSError, subprocess.SubprocessError):
                pass  # The process tree ends with this script in any case.
        self.log.close()


class Herdr:
    """An unmodified Herdr server without a window, over its JSON socket."""

    def __init__(self, host: Host):
        self.host = host
        env = host.env(HERDR_DISABLE_SOUND="1")
        config = host.home / ".config" / "herdr"
        config.mkdir(parents=True, exist_ok=True)
        (config / "config.toml").write_text(
            "onboarding = false\n[update]\nversion_check = false\nmanifest_check = false\n")
        self.path = config / "herdr.sock"
        self.looks: deque[float] = deque(maxlen=20_000)  # how long each look took, in ms
        with open(host.out / "herdr.log", "ab") as log:
            self.process = subprocess.Popen([str(host.root / "bin" / "herdr"), "server"], env=env, cwd=host.root,
                                            stdin=subprocess.DEVNULL, stdout=log, stderr=log)
        end = time.monotonic() + 10
        while not self.path.exists():
            if time.monotonic() > end or self.process.poll() is not None:
                raise Failed("herdr did not start: see out/herdr.log")
            time.sleep(0.05)

    def call(self, method: str, **params: Any) -> Json:
        with socket.socket(socket.AF_UNIX) as link:
            link.settimeout(15)
            link.connect(str(self.path))
            link.sendall(json.dumps({"id": "r", "method": method, "params": params}).encode() + b"\n")
            reply = json.loads(link.makefile("rb").readline())
        if "error" in reply:
            raise Failed(f"herdr {method}: {str(reply['error'])[:200]}")
        return reply["result"]

    def open_pane(self, folder: Path) -> str:
        made = self.call("workspace.create", cwd=str(folder), focus=True)
        return made["root_pane"]["pane_id"]

    def screen(self, pane: str) -> str:
        begun = time.perf_counter()
        text = self.call("pane.read", pane_id=pane, source="visible")["read"]["text"]
        self.looks.append((time.perf_counter() - begun) * 1000)
        return text

    def close(self) -> None:
        try:
            self.call("server.stop")
            self.process.wait(5)
        except (OSError, Failed, ValueError, subprocess.SubprocessError):
            self.process.kill()


class Claude:
    """One Claude Code in a Herdr pane, driven like a person at the keyboard."""

    def __init__(self, host: Host, name: str, *arguments: str):
        if host.herdr is None:
            host.herdr = Herdr(host)
        self.host, self.herdr, self.name = host, host.herdr, name
        self.folder = host.folder(name)
        self.pane = self.herdr.open_pane(self.folder)
        self.command = " ".join(["claude", *arguments])
        self.start()

    def start(self) -> None:
        self.herdr.call("pane.send_input", pane_id=self.pane, text=self.command, keys=["enter"])
        if not self.wait(lambda screen: PROMPT.search(screen) and "mode on" in screen.rstrip().rpartition("\n")[2], 30):
            raise Failed(f"{self.name}: no prompt:\n{self.screen()}")
        time.sleep(0.5)

    def screen(self) -> str:
        return self.herdr.screen(self.pane)

    def wait(self, test: Any, timeout: float) -> int | None:
        """Looks until ``test(screen)`` holds. The time (ns) is that of the last
        look at which it did not: what is counted from it is never too short."""
        end, before = time.monotonic() + timeout, time.time_ns()
        while not test(self.screen()):
            if time.monotonic() > end:
                return None
            before = time.time_ns()
            time.sleep(0.004)
        return before

    def wait_dialog(self, marker: str = "", timeout: float = 6.0) -> int | None:
        return self.wait(lambda screen: is_dialog(screen, marker), timeout)

    def wait_closed(self, timeout: float = 6.0) -> int | None:
        return self.wait(lambda screen: not is_dialog(screen), timeout)

    def keys(self, *names: str) -> int:
        self.herdr.call("pane.send_keys", pane_id=self.pane, keys=list(names))
        return time.time_ns()

    def type(self, text: str) -> int:
        """Types a line and sends it; the time of Enter."""
        self.herdr.call("pane.send_input", pane_id=self.pane, text=text, keys=[])
        if not self.wait(lambda screen: re.sub(r"\s", "", text) in re.sub(r"\s", "", screen), 5):
            raise Failed(f"{self.name}: the typed text did not appear")
        time.sleep(0.15)
        return self.keys("enter")

    def play(self, script: str, *steps: Any) -> None:
        """Sends a prompt that makes the mock model play these steps."""
        self.host.model.script(script, *steps)
        self.type(f"please run lab:{script}")

    def wait_finished(self, script: str, timeout: float = 15.0) -> None:
        if not self.wait(lambda screen: f"finished {script}" in screen and PROMPT.search(screen), timeout):
            raise Failed(f"{self.name}: the turn {script} did not end:\n{self.screen()}")

    def leave(self) -> float:
        """Ends Claude Code with /exit; the seconds it took."""
        begun = self.type("/exit")
        # The shell is back; the list of commands hides Claude Code's own footer.
        ended = self.wait(lambda screen: re.search(rf"/{self.name}[#$]\s*\Z", screen), 30)
        if not ended:
            raise Failed(f"{self.name}: Claude Code did not end:\n{self.screen()}")
        return (ended - begun) / 1e9


def copy_program(source: Path, root: Path) -> None:
    """A copy, because one case removes the installed program."""
    target = root / "bin" / "yebisu-bell"
    shutil.copyfile(source, target)
    os.chmod(target, 0o755)
