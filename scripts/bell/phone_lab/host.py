"""The owner's host: the real `yebisu-bell serve` in a directory of its own, with
a stand-in for Apple that keeps every push for the app."""

from __future__ import annotations

import base64
import json
import os
import queue
import secrets
import signal
import subprocess
import threading
import time
from pathlib import Path
from typing import Any, Callable

from e2e_lab.host import Failed, Host, copy_program

from .agent import Agent, Call

Json = dict[str, Any]


def push_token() -> str:
    """Base64 of 33 bytes for the launch argument `-pushToken`. Only letters and
    digits, because iOS tries to read an argument as a property list first."""
    while not (token := base64.b64encode(secrets.token_bytes(33)).decode()).isalnum():
        pass
    return token


def digits_of(label: str) -> str:
    """The app's label is read digit by digit: `確認番号 2 5 6 2 7 4`."""
    found = "".join(letter for letter in label if letter in "0123456789")
    if len(found) != 6:
        raise Failed(f"the app shows no six digits but {label!r}")
    return found


class PhoneHost(Host):
    """``root`` must be short: names of Unix sockets end at 103 bytes on a Mac."""

    def __init__(self, root: Path, program: Path):
        (root / "bin").mkdir()
        super().__init__(root)
        copy_program(program, root)
        self.pushes: list[Json] = []
        self.pushed = threading.Condition()
        self.token = push_token()
        self.apple.phones[base64.b64decode(self.token).hex()] = self._keep
        self.alerts, self.apple.server.answer = self.apple.server.answer, self._apple
        self.asked: dict[str, Call] = {}
        self.paired = ""

    def _apple(self, headers: dict[str, str], body: bytes) -> tuple[int, dict[str, str], bytes]:
        # A Simulator can have real tokens for the Live Activity. They are not this
        # test's subject, and refusing them would only fill the record with errors.
        if headers.get("apns-push-type") == "liveactivity":
            return 200, {"apns-id": headers.get("apns-id", "")}, b""
        return self.alerts(headers, body)

    def _keep(self, push: Json) -> None:
        with self.pushed:
            self.pushes.append(push)
            self.pushed.notify_all()

    def wait_push(self, after: int, patience: float = 15) -> Json | None:
        """The first push behind the first ``after`` ones."""
        with self.pushed:
            self.pushed.wait_for(lambda: len(self.pushes) > after, patience)
            return self.pushes[after] if len(self.pushes) > after else None

    # --- pairing -------------------------------------------------------------------------------
    def pair_app(self, show: Callable[[str], str]) -> str:
        """Opens a pairing; ``show`` takes the link to the app and comes back with
        the digits that the app shows. They are typed here, as the owner does, and
        the program compares them with its own. Returns the device."""
        command = [str(self.program), "pair", "--json", "--address", f"https://127.0.0.1:{self.port}"]
        with subprocess.Popen(command, env=self.env(), cwd=self.root, stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE, text=True) as child:
            said: queue.Queue[Json] = queue.Queue()
            threading.Thread(target=self._listen, args=(child, said), daemon=True).start()
            try:
                digits = show(self._told(said, "code")["link"])
                claimed = self._told(said, "claimed")
                assert child.stdin is not None
                child.stdin.write(digits + "\n")
                child.stdin.flush()
                self.paired = self._told(said, "paired")["device"]
            finally:
                child.kill()
        self.note(src="pair", name=claimed["name"], kind=claimed["kind"], device=self.paired)
        return self.paired

    @staticmethod
    def _listen(child: subprocess.Popen[str], said: queue.Queue[Json]) -> None:
        for line in child.stdout or ():
            said.put(json.loads(line))
        said.put({"is": "end"})

    @staticmethod
    def _told(said: queue.Queue[Json], what: str) -> Json:
        try:
            reply = said.get(timeout=30)
        except queue.Empty:
            raise Failed(f"`yebisu-bell pair` never said {what!r}") from None
        if reply["is"] != what:
            raise Failed(f"`yebisu-bell pair` said {reply.get('error') or reply['is']!r} instead of {what!r}")
        return reply

    # --- agents --------------------------------------------------------------------------------
    def agent(self, name: str) -> Agent:
        return Agent(self.program, self.env(), self.root / "work" / name)

    def lines(self) -> list[Json]:
        """The host record in the order in which it was written."""
        return sorted(self.record(), key=lambda line: line["seq"])

    def until(self, what: str, found: Callable[[list[Json]], Any], patience: float = 15) -> Any:
        """Looks at the record until ``found`` says something."""
        end = time.monotonic() + patience
        while not (answer := found(self.lines())):
            if time.monotonic() > end:
                raise Failed(f"the host record never showed {what}")
            time.sleep(0.05)
        return answer

    def ask(self, agent: Agent, tool: str, given: Json) -> tuple[str, Call]:
        """The agent asks. Returns the question's number, which only the record
        tells: the hook has none, and the app is no witness."""
        call = agent.ask(tool, given)

        def new(lines: list[Json]) -> str | None:
            return next((line["question"] for line in lines
                         if line["event"] == "wait" and line["question"] not in self.asked), None)

        question = self.until("the question", new)
        self.asked[question] = call
        return question, call

    # --- a program that hears nothing ----------------------------------------------------------
    def freeze(self) -> None:
        """Holds the program still, so that nobody can learn what happens now: a
        press on the app's page is then certainly one on an outdated page."""
        assert self.serve is not None
        os.kill(self.serve.pid, signal.SIGSTOP)

    def thaw(self) -> None:
        if self.serve:
            os.kill(self.serve.pid, signal.SIGCONT)

    def report(self) -> Json:
        return json.loads(self.bell("report", "--json"))

    def close(self) -> None:
        # A stopped process does not end.
        self.thaw()
        for call in self.asked.values():
            if call.waits:
                call.child.kill()
        super().close()
