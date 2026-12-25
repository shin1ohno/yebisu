import json
import os
from pathlib import Path
import subprocess
import sys
import time
import unittest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from core_wire import DATA, Decoder, RESIZE, frame  # noqa: E402
from fixture_host import Log, Machine  # noqa: E402
import sshd  # noqa: E402

SPACES = [("work", ["alpha", "beta"])]
CONNECT = "/bin/sh -c 'for path in x; do exec \"$path\" connect --session default; done'"


class Client:
    """The app's side: relay.py as sshd starts it, and herdr-core's protocol."""

    def __init__(self, machine):
        self.process = subprocess.Popen(
            [sys.executable, "-I", str(HERE / "relay.py"), str(machine.path)], stdin=subprocess.PIPE,
            stdout=subprocess.PIPE, env={**os.environ, "SSH_ORIGINAL_COMMAND": CONNECT})
        self.out, self.decoder, self.frames, self.ids = self.process.stdout, Decoder(), [], 0
        self.write(b'{"jsonrpc": "2.0", "id": 0, "method": "hello", "params": {"framed": true}}\n')
        self.hello = json.loads(self.out.readline())["result"]

    def write(self, data):
        self.process.stdin.write(data)
        self.process.stdin.flush()

    def next(self, wanted):
        """The payload of the next frame on channel `wanted`."""
        while True:
            for index, (channel, _, payload) in enumerate(self.frames):
                if channel == wanted:
                    del self.frames[index]
                    return payload
            self.frames += self.decoder.push(os.read(self.out.fileno(), 65536))

    def call(self, method, **params):
        self.ids += 1
        body = {"jsonrpc": "2.0", "id": self.ids, "method": method, "params": params}
        self.write(frame(0, DATA, json.dumps(body).encode()))
        answer = json.loads(self.next(0))
        assert answer["id"] == self.ids
        return answer.get("result", answer.get("error"))

    def close(self):
        self.process.stdin.close()
        self.process.wait(10)
        self.out.close()


class MachineTest(unittest.TestCase):
    def setUp(self):
        self.log = Log()
        self.machine = Machine("qa-one", SPACES, self.log, ssh=False)
        self.addCleanup(self.machine.close)

    def client(self):
        client = Client(self.machine)
        self.addCleanup(client.close)
        return client

    def wait(self, check):
        end = time.monotonic() + 5
        while not check():
            self.assertLess(time.monotonic(), end, "nothing arrived")
            time.sleep(0.01)

    def test_what_is_typed_is_logged_and_echoed(self):
        client = self.client()
        self.assertTrue(client.hello["framed"])
        channel = client.call("terminal.attach", terminal="t2", cols=100, rows=30)["channel"]
        self.assertIn(b"beta", client.next(channel))
        client.write(frame(channel, DATA, "にほん".encode()))
        self.assertEqual(client.next(channel).decode(), "にほん")
        client.write(frame(channel, DATA, b"\r"))
        self.assertEqual(client.next(channel), b"\r\n$ ")
        self.assertEqual(self.log.bytes_of("qa-one", "t2").decode(), "にほん\r")
        self.assertEqual(self.log.bytes_of("qa-one", "t1"), b"")
        client.write(frame(channel, RESIZE, (90).to_bytes(2, "little") + (20).to_bytes(2, "little")))
        self.assertEqual(client.call("terminal.get", terminal="t2")["cols"], 90)

    def test_a_held_frame_comes_late_and_nothing_is_lost(self):
        client = self.client()
        self.machine.hold_frames()
        channel = client.call("terminal.attach", terminal="t1", cols=80, rows=24)["channel"]
        client.write(frame(channel, DATA, b"ab"))
        self.wait(lambda: self.log.entries)
        # Answers still come; only the terminal's picture waits.
        self.assertEqual(len(client.call("terminal.list", all=False)["terminals"]), 2)
        self.assertEqual(client.frames, [])
        self.machine.release_frames()
        self.assertIn(b"alpha", client.next(channel))
        self.assertEqual(client.next(channel), b"ab")

    def test_the_document_refuses_a_stale_write_and_tells_of_a_good_one(self):
        client = self.client()
        events = client.call("events.subscribe")["channel"]
        doc = client.call("doc.get", name="herdr-app")
        self.assertEqual([tab["name"] for tab in doc["value"]["spaces"][0]["tabs"]], ["alpha", "beta"])
        self.assertEqual(client.call("doc.set", name="herdr-app", value={}, version=7)["data"]["kind"], "conflict")
        self.assertEqual(client.call("doc.set", name="herdr-app", value={}, version=1), {"version": 2})
        self.assertEqual(json.loads(client.next(events))["params"]["data"], {"name": "herdr-app", "version": 2})

    def test_a_second_client_sees_the_history_after_a_reconnect(self):
        first = Client(self.machine)
        channel = first.call("terminal.attach", terminal="t1", cols=80, rows=24)["channel"]
        first.write(frame(channel, DATA, b"abc\x7f"))
        self.wait(lambda: self.log.bytes_of("qa-one", "t1") == b"abc\x7f")
        first.close()
        self.wait(lambda: not self.machine.links)
        second = self.client()
        channel = second.call("terminal.attach", terminal="t1", cols=80, rows=24)["channel"]
        self.assertTrue(second.next(channel).endswith(b"$ ab"))
        self.assertEqual({entry["link"] for entry in self.log.entries}, {1})

    def test_commands_are_answered_and_never_run(self):
        self.assertEqual(self.machine.kind_of("printf 'installed\\000'"), "installed")
        name, server = json.loads(self.machine.run("discover")[1])
        self.assertEqual((name, len(server[1])), ("default", 2))
        marker = self.machine.work / "ran"
        done = subprocess.run([sys.executable, "-I", str(HERE / "relay.py"), str(self.machine.path)],
                              env={**os.environ, "SSH_ORIGINAL_COMMAND": f"touch {marker}"}, capture_output=True,
                              check=False)
        self.assertEqual((done.returncode, done.stdout, marker.exists()), (1, b"", False))


class SshdConfigTest(unittest.TestCase):
    def test_it_listens_on_the_loopback_and_runs_only_the_relay(self):
        lines = sshd.config(2200, "/w/host_key", "/w/pid", "/w/relay", python="/usr/bin/python3").splitlines()
        self.assertIn("ListenAddress 127.0.0.1", lines)
        self.assertIn(f"ForceCommand '/usr/bin/python3' -I '{HERE / 'relay.py'}' '/w/relay'", lines)
        self.assertIn("PasswordAuthentication no", lines)


if __name__ == "__main__":
    unittest.main()
