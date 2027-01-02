"""The throw-away host (`scripts/device_check/host.sh`): what it offers, what it writes
down, and that it takes away all of itself and nothing else.

With an sshd and an ssh client on this machine the tests sign in for real. Without them a
stand-in listens where the sshd would, and only what does not need SSH is tested; the
skipped tests say so.
"""
import importlib.util
import json
import os
from pathlib import Path
import pty
import random
import shutil
import socket
import stat
import subprocess
import sys
import tempfile
import time
import unittest
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts/device_check/host.sh"
SPEC = importlib.util.spec_from_file_location("host", ROOT / "scripts/device_check/host.py")
host = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(host)

SSHD = shutil.which("sshd", path="/usr/sbin:/usr/local/sbin:/opt/homebrew/sbin")
# YEBISU_HOST_STAND_IN tries the other way on a machine that has one.
REAL = bool(SSHD and shutil.which("ssh") and not os.environ.get("YEBISU_HOST_STAND_IN"))
needs_ssh = unittest.skipUnless(REAL, "no sshd on this machine: only a stand-in was tested")

# A Herdr that says where it runs.
FAKE = """#!/bin/sh
echo "program $0"
echo "home $HOME"
echo "runtime ${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
echo "temporary ${TMPDIR:-/tmp}"
env | grep -c '^H[A-Z]*_' | sed 's/^/left /'
"""


@unittest.skipUnless(shutil.which("ssh-keygen"), "no ssh-keygen on this machine")
class Prepared(unittest.TestCase):
    """A host of each test's own, which is gone afterwards also when the test failed."""

    sshd = ()

    def setUp(self):
        base = tempfile.mkdtemp(prefix="yb-")
        self.addCleanup(shutil.rmtree, base, ignore_errors=True)
        self.base = Path(base).resolve()
        self.root = self.base / "h"
        self.addCleanup(self.run_host, "remove", check=False)
        for name in ("herdr", "hc"):
            program = self.base / name
            program.write_text(FAKE)
            program.chmod(0o755)
        self.key = self.make_key("own")
        # Below the ports that the system gives away by itself.
        self.port = next(port for port in iter(lambda: random.randrange(21000, 32000, 2), None)
                         if not any(host.is_open("127.0.0.1", port + one) for one in (0, 1)))

    def make_key(self, name):
        key = self.base / name
        subprocess.run(["ssh-keygen", "-q", "-t", "ecdsa", "-b", "256", "-N", "", "-C", name,
                        "-f", str(key)], check=True)
        return key

    def run_host(self, command, *arguments, check=True):
        environment = {**os.environ, "HERDR_SOCKET_PATH": "/the/owners/herdr.sock"}
        said = subprocess.run([str(SCRIPT), "--root", str(self.root), command, *arguments],
                              capture_output=True, text=True, env=environment)
        if check:
            self.assertEqual(said.returncode, 0, said.stderr)
        return said

    def prepare(self, *more, check=True):
        return self.run_host(
            "prepare", "--key", str(self.key) + ".pub", "--address", "127.0.0.1",
            "--port", str(self.port), "--herdr1", str(self.base / "herdr"),
            "--herdr2", str(self.base / "hc"), "--out", str(self.base / "out/host.json"),
            *self.sshd, *more, check=check)

    def told(self):
        return json.loads((self.base / "out/host.json").read_text())

    def ssh(self, name, command, key=None):
        user, place = self.told()[name].split("@")
        address, port = place.rsplit(":", 1)
        return subprocess.run(
            ["ssh", "-F", "none", "-i", str(key or self.key), "-p", port,
             "-o", "IdentitiesOnly=yes", "-o", "IdentityAgent=none", "-o", "BatchMode=yes",
             "-o", "StrictHostKeyChecking=no", "-o", "UserKnownHostsFile=/dev/null",
             "-o", "LogLevel=ERROR", "%s@%s" % (user, address), command],
            capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=60)

    def session(self, name, dialed):
        """A collected session, with or without a dial of the prepared host."""
        folder = self.base / "sessions" / name
        folder.mkdir(parents=True)
        facts = [("dialed.practice", 3)] + ([("dialed.prepared", 1)] if dialed else [])
        (folder / "events.jsonl").write_text("".join(
            json.dumps({"ms": 1, "seq": at, "k": "screen", "key": key, "value": value}) + "\n"
            for at, (key, value) in enumerate(facts, 1)))
        return folder

    def until(self, what, ready):
        end = time.monotonic() + 30
        while not ready():
            self.assertLess(time.monotonic(), end, what)
            time.sleep(0.02)


@needs_ssh
class SignIn(Prepared):
    def test_each_host_offers_its_own_herdr_in_a_home_of_its_own(self):
        self.prepare()
        for name, program, other in (
                ("x1", "herdr", "echo herdr-core-available:1"),
                ("x2", "hc", "herdr --session default remote-client-bridge")):
            with self.subTest(name):
                said = self.ssh(name, program + " status")
                self.assertEqual(said.returncode, 0, said.stderr)
                self.assertIn("program %s/%s/bin/%s\n" % (self.root, name, program), said.stdout)
                self.assertIn("home %s/%s\n" % (self.root, name), said.stdout)
                # The owner's own Herdr cannot be reached by its environment.
                self.assertIn("left 0", said.stdout)
                self.assertEqual(self.ssh(name, other).returncode, 127)

    def test_neither_herdr_finds_the_sockets_of_the_owners_own(self):
        """A herdr-core without XDG_RUNTIME_DIR takes /run/user/UID, where the owner's own
        core listens, and attaches to his session; yebisu uploads into TMPDIR."""
        self.prepare()
        for name, program in (("x1", "herdr"), ("x2", "hc")):
            with self.subTest(name):
                said = dict(line.split(" ", 1) for line in
                            self.ssh(name, program + " status").stdout.splitlines())
                for place in ("runtime", "temporary"):
                    found = Path(said[place])
                    self.assertIn(self.root / name, found.parents, place)
                    self.assertEqual(stat.S_IMODE(found.stat().st_mode), 0o700, place)
                # The socket of a core has room for about 100 characters.
                longest = host.ROOT / name / Path(said["runtime"]).name
                self.assertLess(len(str(longest / "herdr-core/default.holder.sock")), 100)

    def test_only_the_keys_that_were_given_sign_in(self):
        self.prepare()
        self.assertEqual(self.ssh("x1", "true").returncode, 0)
        stranger = self.ssh("x1", "true", self.make_key("stranger"))
        self.assertNotEqual(stranger.returncode, 0)
        self.assertIn("Permission denied", stranger.stderr)

    def test_the_two_hosts_have_keys_of_their_own_which_are_told(self):
        self.prepare()
        told = self.told()
        self.assertNotEqual(told["x1_key"], told["x2_key"])
        for name in host.NAMES:
            port = told[name].rsplit(":", 1)[1]
            scanned = subprocess.run(["ssh-keyscan", "-t", "ed25519", "-p", port, "127.0.0.1"],
                                     capture_output=True, text=True, check=True).stdout
            shown = subprocess.run(["ssh-keygen", "-lf", "-"], input=scanned,
                                   capture_output=True, text=True, check=True).stdout
            self.assertIn(told[name + "_key"], shown)

    def test_a_prompt_names_neither_the_machine_nor_the_user(self):
        self.prepare()
        said = self.ssh("x2", '. "$HOME/.profile"; printf %s "$PS1"')
        self.assertEqual(said.stdout, "x2 $ ")

    def test_each_connection_is_counted_and_none_is_named(self):
        self.prepare()
        for _ in range(2):
            self.assertEqual(self.ssh("x1", "true").returncode, 0)
        log = self.root / "x1/received.jsonl"

        def closed():
            return [one for one in host.connections(host.lines_of(log)) if "closed" in one]
        self.until("both ends", lambda: len(closed()) == 2)
        first, second = closed()
        self.assertEqual((first["connection"], second["connection"]), (1, 2))
        for one in (first, second):
            self.assertGreater(one["bytes"], 500)
            self.assertLessEqual(one["opened"], one["last"])
            self.assertLessEqual(one["last"], one["closed"])
        self.assertNotIn("127.0.0.1", log.read_text())
        into = self.session("20270101T000000Z", dialed=True)
        said = self.run_host("log", "--into", str(into))
        self.assertIn("x1: 2 connection(s)", said.stdout)
        kept = json.loads((into / "host_log.json").read_text())
        self.assertEqual(kept["connections"]["x1"], [first, second])
        self.assertEqual((into / "host_keys").read_text(),
                         Path(str(self.key) + ".pub").read_text())


@needs_ssh
class Log(Prepared):
    """`just ipad-session-host-end` takes the newest collected session and then removes the
    host, so a log that goes to the wrong one is lost for the right one."""

    def setUp(self):
        super().setUp()
        self.prepare()
        self.assertEqual(self.ssh("x1", "true").returncode, 0)

    def test_a_session_that_was_never_at_the_host_gets_no_log(self):
        other = self.session("20270101T000000Z", dialed=False)
        said = self.run_host("log", "--into", str(other), check=False)
        self.assertEqual(said.returncode, 1)
        self.assertIn("collect", said.stderr)
        self.assertFalse((other / "host_log.json").exists())
        right = self.session("20270101T100000Z", dialed=True)
        self.run_host("log", "--into", str(right))
        # As often as one likes, while it is the same host.
        self.run_host("log", "--into", str(right))

    def test_the_log_of_an_earlier_host_is_not_replaced(self):
        session = self.session("20270101T000000Z", dialed=True)
        self.run_host("log", "--into", str(session))
        kept = (session / "host_log.json").read_text()
        self.run_host("remove")
        self.prepare()
        self.assertEqual(self.ssh("x1", "true").returncode, 0)
        said = self.run_host("log", "--into", str(session), check=False)
        self.assertEqual(said.returncode, 1)
        self.assertEqual((session / "host_log.json").read_text(), kept)


class Ends(Prepared):
    """What does not need SSH. Where there is no sshd, a stand-in listens in its place."""

    def setUp(self):
        super().setUp()
        if REAL:
            return
        stand_in = self.base / "bin/sshd"
        stand_in.parent.mkdir()
        stand_in.write_text(
            "#!/usr/bin/env python3\nimport re, socket, sys, time\n"
            "port = int(re.search(r'^Port (\\d+)', open(sys.argv[4]).read(), re.M)[1])\n"
            "server = socket.create_server(('127.0.0.1', port))\n"
            "while True:\n    server.accept()[0].recv(1)\n")
        stand_in.chmod(0o755)
        self.sshd = ("--sshd", str(stand_in))

    def test_it_is_gone_with_all_its_processes_and_nobody_elses(self):
        # Somebody reads a file of the host, and somebody has its name in an argument.
        self.prepare()
        readers = [
            subprocess.Popen(["tail", "-f", str(self.root / "x1/sshd.log")],
                             stdout=subprocess.DEVNULL),
            subprocess.Popen([sys.executable, "-c", "import time; time.sleep(600)",
                              str(self.root) + "/x1/bin/herdr"]),
        ]
        for reader in readers:
            self.addCleanup(reader.wait)
            self.addCleanup(reader.kill)
        self.assertEqual(len(host.ours(self.root)), 4, "two sshds and two relays")
        self.assertIn("4 process(es)", self.run_host("status").stdout)
        self.run_host("remove")
        self.assertFalse(os.path.lexists(self.root))
        self.assertEqual(host.ours(self.root), [])
        self.assertEqual([reader.poll() for reader in readers], [None, None])
        for port in (self.port, self.port + 1):
            self.assertFalse(host.is_open("127.0.0.1", port))
        # Twice is as good as once.
        self.run_host("remove")
        self.assertEqual(self.run_host("status", check=False).returncode, 1)

    def test_a_program_that_outlived_its_connection_is_ended_too(self):
        self.prepare()
        program = self.root / "x1/bin/daemon"
        shutil.copy2(shutil.which("sleep"), program)
        daemon = subprocess.Popen([str(program), "600"], start_new_session=True)
        self.addCleanup(daemon.kill)
        self.run_host("remove")
        self.assertIsNotNone(daemon.wait(timeout=30))

    def test_a_directory_of_somebody_elses_is_left_alone(self):
        self.root.mkdir()
        (self.root / "letter").write_text("mine")
        for command in ("remove", "log"):
            said = self.run_host(command, check=False)
            self.assertEqual(said.returncode, 1)
        self.assertEqual(self.prepare(check=False).returncode, 1)
        self.assertEqual((self.root / "letter").read_text(), "mine")
        # A link to a host is none.
        shutil.rmtree(self.root)
        other = self.base / "other"
        other.mkdir()
        (other / host.MARKER).write_text("x")
        self.root.symlink_to(other)
        self.assertEqual(self.run_host("remove", check=False).returncode, 1)
        self.assertTrue((other / host.MARKER).exists())
        self.root.unlink()

    def test_a_second_host_does_not_replace_the_first(self):
        self.prepare()
        before = self.told()
        said = self.prepare(check=False)
        self.assertEqual(said.returncode, 1)
        self.assertEqual(self.told(), before)
        self.assertEqual(len(host.ours(self.root)), 4)

    def test_half_a_host_is_taken_back(self):
        with mock.patch.object(host, "fingerprint", side_effect=host.Refused("x")), \
                mock.patch("builtins.print"):
            said = host.main(["--root", str(self.root), "prepare", "--key",
                              str(self.key) + ".pub", "--address", "127.0.0.1", "--port",
                              str(self.port), "--herdr1", str(self.base / "herdr"),
                              "--herdr2", str(self.base / "hc"), *self.sshd])
        self.assertEqual(said, 1)
        self.assertFalse(os.path.lexists(self.root))
        self.assertEqual(host.ours(self.root), [])

    def test_nothing_that_is_printed_names_the_machine_or_a_key(self):
        said = self.prepare()
        status = self.run_host("status")
        printed = said.stdout + said.stderr + status.stdout + status.stderr
        key = Path(str(self.key) + ".pub").read_text().split()[1]
        for name in (socket.gethostname(), "127.0.0.1", key, str(self.port)):
            self.assertNotIn(name, printed)
        for file in (self.base / "out/host.json", self.root / "authorized_keys"):
            self.assertEqual(stat.S_IMODE(file.stat().st_mode), 0o600)

    def test_the_path_to_be_typed_has_its_blanks_and_no_link_in_it(self):
        self.prepare()
        path = self.told()["path"]
        self.assertEqual(path, os.path.realpath(path))
        name = Path(path).name
        self.assertEqual((name.count("  "), name.count(" "), name.count("-")), (1, 3, 1))
        self.assertEqual(json.loads(Path(path).read_text())["theme"], "high-contrast")


class Lines(unittest.TestCase):
    def setUp(self):
        base = tempfile.mkdtemp(prefix="yb-")
        self.addCleanup(shutil.rmtree, base)
        self.base = Path(base)

    def write(self, name, text):
        path = self.base / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
        return path

    def test_both_keys_come_from_the_newest_sessions(self):
        line = "restrict ecdsa-sha2-nistp256 AAAA%s yebisu\n"
        self.write("2027-01-01/key.pub", line % "old")
        self.write("2027-01-02/key.pub", line % "new")
        self.write("2027-01-01/old-key.pub", line % "app")
        found = host.key_lines(host.collected_keys(self.base))
        self.assertEqual(found, [(line % "new").strip(), (line % "app").strip()])

    def test_a_private_key_and_a_line_that_is_none_are_refused(self):
        for text in ("-----BEGIN OPENSSH PRIVATE KEY-----\n", "hello\n", "\n"):
            with self.assertRaises(host.Refused) as refused:
                host.key_lines([self.write("key", text)])
            self.assertNotIn("hello", str(refused.exception))

    def test_a_shim_is_no_program(self):
        shim = self.write("mise/shims/herdr", "#!/bin/sh\n")
        shim.chmod(0o755)
        with self.assertRaises(host.Refused):
            host.find_program(("herdr",), str(shim))

    def test_a_piece_of_input_has_its_connection(self):
        """The program in the pane of x1, behind a real terminal."""
        home = self.base / "x1"
        home.mkdir()
        (home / "connection").write_text("7\n")
        pid, terminal = pty.fork()
        if pid == 0:
            os.execv(sys.executable, [sys.executable, "-I", "-B",
                                      str(ROOT / "scripts/device_check/host.py"), "receive",
                                      str(self.base)])
        shown = b""
        while "シェル".encode() not in shown:
            shown += os.read(terminal, 4096)
        os.write(terminal, "みかん".encode())
        while "みかん".encode() not in shown:
            shown += os.read(terminal, 4096)
        (home / "connection").write_text("8\n")
        os.write(terminal, b"ok\r")
        while b"ok\r\n" not in shown:
            shown += os.read(terminal, 4096)
        os.write(terminal, b"\x04")
        self.assertEqual(os.waitpid(pid, 0)[1], 0)
        os.close(terminal)
        got = {}
        for line in host.lines_of(home / "input.jsonl"):
            got[line["connection"]] = got.get(line["connection"], "") + line["hex"]
        self.assertEqual({number: bytes.fromhex(text).decode() for number, text in got.items()},
                         {7: "みかん", 8: "ok\r"})


if __name__ == "__main__":
    unittest.main()
