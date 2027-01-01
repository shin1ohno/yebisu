"""What discover.py says about the agents of a host (docs/answer-deck.md)."""
import fcntl
import json
import os
import pathlib
import socket
import subprocess
import sys
import tempfile
import threading
import unittest

SCRIPT = pathlib.Path(__file__).resolve().parents[2] / "crates/yebisu/src/shell/herdr2_frame/discover.py"


def terminal(address, argv, status=None, pid=None):
    return {"address": address, "state": "live", "argv": argv, "status": status,
            "foreground": {"pid": pid, "name": "node", "argv": argv}}


class Core(threading.Thread):
    """A herdr-core that lists these terminals to whoever asks."""

    def __init__(self, path, terminals):
        super().__init__(daemon=True)
        self.server = socket.socket(socket.AF_UNIX)
        self.server.bind(str(path))
        self.server.listen()
        self.answers = {"hello": {"core": {"id": "c0ffee"}}, "terminal.list": {"terminals": terminals},
                        "server.status": {"pid": 1}}

    def run(self):
        while True:
            try:
                connection, _ = self.server.accept()
            except OSError:
                return
            with connection, connection.makefile("rb") as requests:
                for line in requests:
                    request = json.loads(line)
                    reply = {"id": request["id"], "result": self.answers[request["method"]]}
                    connection.sendall(json.dumps(reply).encode() + b"\n")


class DiscoverAgents(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(dir="/tmp")
        self.addCleanup(folder.cleanup)
        self.home = pathlib.Path(folder.name)
        self.sessions = self.home / ".claude/sessions"
        self.sessions.mkdir(parents=True)

    def discover(self, **more):
        env = {"HOME": str(self.home), "PATH": os.environ["PATH"], "XDG_RUNTIME_DIR": str(self.home / "none"), **more}
        done = subprocess.run([sys.executable, "-I", "-"], input=SCRIPT.read_bytes(), env=env, capture_output=True, timeout=30)
        self.assertEqual((done.returncode, done.stderr), (0, b""))
        lines = [json.loads(line) for line in done.stdout.splitlines()]
        self.assertLessEqual(len(done.stdout), 48_000)
        self.assertEqual(list(lines[-1]), ["agents"])
        return lines[:-1], lines[-1]["agents"]

    def note(self, session, **more):
        note = {"pid": os.getpid(), "sessionId": session, "status": "waiting", "cwd": "/w", "statusUpdatedAt": 7} | more
        (self.sessions / f"{session}.json").write_text(json.dumps(note))

    def test_an_empty_host_says_so(self):
        rows, agents = self.discover()
        self.assertEqual(rows, [])
        self.assertEqual(agents, {"helper": False, "watch": False, "codex": False, "waiting": [], "silent": [], "more": 0})

    def test_only_live_sessions_that_wait_are_listed(self):
        self.note("waits", name="n")
        self.note("works", status="busy")
        self.note("dead", pid=2**22 + 1)
        self.note("odd", pid="1")
        self.note("background", kind="bg", jobId="ab-12")
        self.note("hostile", kind="bg", jobId="x; rm -rf ~")
        (self.sessions / "broken.json").write_text("{")
        (self.sessions / "list.json").write_text("[]")
        os.mkfifo(self.sessions / "pipe.json")
        _, agents = self.discover()
        found = {one["id"]: one for one in agents["waiting"]}
        self.assertEqual(sorted(found), ["background", "hostile", "waits"])
        self.assertEqual(found["waits"], {"id": "waits", "name": "n", "cwd": "/w", "attach": "", "session": "", "terminal": "", "since": 7})
        self.assertEqual(found["background"]["attach"], "claude attach ab-12")
        self.assertEqual(found["hostile"]["attach"], "")

    def test_agents_are_known_by_their_arguments(self):
        state = self.home / ".local/state/herdr-core/default"
        state.mkdir(parents=True)
        node = "/usr/bin/node"
        core = Core(state / "default.sock", [
            terminal("t1", ["claude"], pid=os.getpid()),
            terminal("t2", [node, "/usr/lib/node_modules/@openai/codex/bin/codex.js"]),
            terminal("t3", [node, "/home/me/.npm/bin/codex"], status={"state": "working"}),
            terminal("t4", ["vim", "codex"]),
            terminal("t5", [node, "server.js"]),
            {"address": "t6", "state": "live"},
        ])
        core.start()
        self.addCleanup(core.server.close)
        self.note("s1")
        rows, agents = self.discover()
        self.assertEqual([row["address"] for row in rows[0][1][1]], ["t1", "t2", "t3", "t4", "t5", "t6"])
        self.assertEqual(agents["silent"], [["default", "t1", "claude"], ["default", "t2", "codex"]])
        waits = agents["waiting"][0]
        self.assertEqual((waits["session"], waits["terminal"]), ("default", "t1"))

    def test_the_helper_and_its_watch(self):
        program = self.home / ".local/share/yebisu-ask/yebisu-ask"
        program.parent.mkdir(parents=True)
        program.touch()
        lock = self.home / ".local/state/yebisu-ask/watch.lock"
        lock.parent.mkdir(parents=True)
        lock.touch()
        daemon = self.home / "cx/app-server-control/app-server-control.sock"
        daemon.parent.mkdir(parents=True)
        server = socket.socket(socket.AF_UNIX)
        self.addCleanup(server.close)
        server.bind(str(daemon))
        _, agents = self.discover(CODEX_HOME=str(self.home / "cx"))
        self.assertEqual((agents["helper"], agents["watch"], agents["codex"]), (True, False, True))
        with open(lock, "a+", encoding="utf-8") as held:
            fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
            _, agents = self.discover()
        self.assertEqual((agents["watch"], agents["codex"]), (True, False))

    def test_what_does_not_fit_is_counted(self):
        for number in range(60):
            self.note(f"s{number:02}", cwd="あ" * 200, name="い" * 200)
        _, agents = self.discover()
        self.assertGreater(len(agents["waiting"]), 0)
        self.assertEqual(len(agents["waiting"]) + agents["more"], 60)


if __name__ == "__main__":
    unittest.main()
