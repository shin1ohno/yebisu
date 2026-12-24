#!/usr/bin/env python3
"""Starts programs of manifest.json under a real Herdr 2 server and checks them.

  check.py HERDR_CORE [ID[/VARIANT[/VERSION]] ...]

For each one: it becomes ready, shows a sentence, shows Japanese, loses one
character per backspace, and ends when asked to. Password prompts must show
nothing. Named keys go through `hc keys` and the screen comes from `hc read`;
text goes through an attached stream, as a viewer types it, because `hc keys`
knows no Japanese. Uses a private core in /tmp/hcfarm-check-PID and stops only
what it started.
"""

import json
import os
import re
import shutil
import signal
import socket
import struct
import subprocess
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
TEXT = "echo hello"
JAPANESE = "日本語"


class Core:
    def __init__(self, binary):
        self.binary = binary
        self.dir = Path(f"/tmp/hcfarm-check-{os.getpid()}")
        for name in ("home", "config", "state", "run"):
            (self.dir / name).mkdir(parents=True)
        self.env = {
            "HC_SESSION": "check",
            "HC_SOCKET": str(self.dir / "c.sock"),
            "HOME": str(self.dir / "home"),
            "LANG": "C.UTF-8",
            "PATH": "/usr/bin:/bin",
            "SHELL": "/bin/sh",
            "TERM": "xterm-256color",
            "XDG_CONFIG_HOME": str(self.dir / "config"),
            "XDG_RUNTIME_DIR": str(self.dir / "run"),
            "XDG_STATE_HOME": str(self.dir / "state"),
        }
        quiet = subprocess.DEVNULL
        self.server = subprocess.Popen(
            [binary, "serve"], env=self.env, stdin=quiet, stdout=quiet, stderr=quiet
        )
        url = self.dir / "mock.url"
        self.mock = subprocess.Popen(
            [sys.executable, str(HERE / "mock_llm.py")],
            env={
                "PATH": "/usr/bin:/bin",
                "MOCK_PORT_FILE": str(url),
                "MOCK_LOG": str(self.dir / "mock.log"),
            },
            stdout=quiet,
        )
        wait_for(lambda: url.exists() and (self.dir / "c.sock").exists(), 10)
        self.url = url.read_text().strip()

    def hc(self, *words):
        done = subprocess.run([self.binary, *words], env=self.env, capture_output=True, text=True)
        if done.returncode:
            raise RuntimeError(f"hc {words[0]}: {done.stderr.strip()}")
        return done.stdout

    def stop(self):
        self.hc("server", "stop")
        self.server.wait(10)
        self.mock.terminate()
        self.mock.wait()
        shutil.rmtree(self.dir, ignore_errors=True)


class Viewer:
    """An attached 80x24 stream: `[channel u32][kind u8][length u32][payload]`."""

    DATA, CREDIT, FOCUS = 0, 1, 4

    def __init__(self, path, address):
        self.link = socket.socket(socket.AF_UNIX)
        self.link.connect(path)
        self.input = self.link.makefile("rb")
        self.link.sendall(self.request(0, "hello", framed=True, generation=1) + b"\n")
        self.input.readline()
        params = {"terminal": address, "cols": 80, "rows": 24}
        self.send(0, self.DATA, self.request(1, "terminal.attach", **params))
        self.channel = None
        while self.channel is None:
            channel, _, payload = self.frame()
            if channel == 0 and json.loads(payload).get("id") == 1:
                self.channel = json.loads(payload)["result"]["channel"]
        self.send(self.channel, self.FOCUS, b"\x01")
        threading.Thread(target=self.drain, daemon=True).start()

    @staticmethod
    def request(number, method, **params):
        call = {"jsonrpc": "2.0", "id": number, "method": method, "params": params}
        return json.dumps(call).encode()

    def send(self, channel, kind, payload):
        self.link.sendall(struct.pack("<IBI", channel, kind, len(payload)) + payload)

    def frame(self):
        header = self.input.read(9)
        if len(header) < 9:
            raise EOFError
        channel, kind, length = struct.unpack("<IBI", header)
        return channel, kind, self.input.read(length)

    def drain(self):
        try:
            while True:
                channel, kind, payload = self.frame()
                if channel == self.channel and kind == self.DATA:
                    self.send(channel, self.CREDIT, struct.pack("<I", len(payload)))
        except (EOFError, OSError, ValueError):
            pass

    def type(self, text):
        for letter in text:
            self.send(self.channel, self.DATA, letter.encode())
            time.sleep(0.02)

    def press(self, core, address, keys):
        """Single characters are typed; longer names are `hc keys` names."""
        for key in keys:
            if len(key) == 1:
                self.type(key)
            else:
                core.hc("keys", address, key)
            time.sleep(0.1)

    def close(self):
        self.link.shutdown(socket.SHUT_RDWR)
        self.link.close()


def wait_for(test, seconds):
    end = time.monotonic() + seconds
    while not test():
        if time.monotonic() > end:
            return False
        time.sleep(0.05)
    return True


def check(core, entry, number):
    name = "/".join(filter(None, (entry["id"], entry["variant"], entry["version"])))
    run_dir = core.dir / f"r{number}"
    run_dir.mkdir()
    env = {
        "LAB_RUN_DIR": run_dir,
        "LAB_MOCK_URL": core.url,
        "LAB_VARIANT": entry["variant"],
        "LAB_VERSION": entry["version"],
    }
    if "LAB_PROGS" in os.environ:
        env["LAB_PROGS"] = os.environ["LAB_PROGS"]
    words = ["env", *(f"{key}={value}" for key, value in env.items()), str(HERE / entry["argv"][0])]
    started = json.loads(core.hc("run", "--bg", "--json", "--", *words))
    address = (started.get("terminal") or started)["address"]
    viewer = Viewer(core.env["HC_SOCKET"], address)

    def screen():
        return "\n".join(row.rstrip() for row in core.hc("read", address).splitlines())

    ready = re.compile(entry["ready"], re.MULTILINE)
    began = time.monotonic()
    result = {"program": name, "ready": wait_for(lambda: ready.search(screen()), 25)}
    result["seconds"] = round(time.monotonic() - began, 1)
    time.sleep(0.4)
    viewer.press(core, address, entry["prepare"])
    if entry["echo"] == "none":
        before = screen()
        viewer.type(TEXT)
        time.sleep(0.3)
        result["silent"] = screen() == before
    else:
        viewer.type(TEXT)
        result["sentence"] = wait_for(lambda: TEXT in screen(), 3)
        viewer.type(JAPANESE)
        result["japanese"] = wait_for(lambda: TEXT + JAPANESE in screen(), 3)
        viewer.press(core, address, ["backspace"])
        kept = TEXT + JAPANESE[:-1]
        gone = wait_for(lambda: kept in screen() and TEXT + JAPANESE not in screen(), 3)
        result["backspace"] = gone
        viewer.press(core, address, entry["clear"])
        time.sleep(0.2)

    def finished():
        state = json.loads(core.hc("get", "--json", address))
        return (state.get("terminal") or state).get("state") == "finished"

    for key in entry["exit"]:
        if not finished():
            viewer.press(core, address, [key])
            time.sleep(1 if entry["echo"] == "none" else 0.1)
    result["exit"] = wait_for(finished, 8)
    if not all(value for key, value in result.items() if key != "seconds"):
        print(screen())
    if not result["exit"]:
        core.hc("kill", address)
    viewer.close()
    return result


def main():
    # Ended by `timeout` or a caller: still stop the core and the mock.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
    binary, wanted = sys.argv[1], sys.argv[2:]
    entries = json.loads((HERE / "manifest.json").read_text(encoding="utf-8"))["programs"]
    core, failed = Core(binary), 0
    try:
        for number, entry in enumerate(entries):
            name = "/".join(filter(None, (entry["id"], entry["variant"], entry["version"])))
            if wanted and not any(name == want or name.startswith(want + "/") for want in wanted):
                continue
            result = check(core, entry, number)
            good = all(value for key, value in result.items() if key != "seconds")
            failed += not good
            print("ok  " if good else "FAIL", json.dumps(result, ensure_ascii=False), flush=True)
    finally:
        core.stop()
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
