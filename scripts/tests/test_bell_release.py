"""scripts/bell/release.py makes a release, scripts/bell/install.sh installs it from a local server.

The programs are small shell scripts that answer --version; everything else is what a host does.
"""
import contextlib
import functools
import hashlib
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import importlib.util
import io
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import threading
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("bell_release", ROOT / "scripts/bell/release.py")
RELEASE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(RELEASE)
INSTALL = ROOT / "scripts/bell/install.sh"
VERSION = "9.8.7-12"
COMMIT = "a" * 40
PATH = os.environ.get("PATH", os.defpath)
SYSTEMS = {("Linux", "x86_64"): "x86_64-unknown-linux-musl", ("Linux", "aarch64"): "aarch64-unknown-linux-musl",
           ("Darwin", "arm64"): "aarch64-apple-darwin"}


def script(path, text):
    path.write_text("#!/bin/sh\n" + text)
    path.chmod(0o755)


class Quiet(SimpleHTTPRequestHandler):
    def log_message(self, *_):
        pass


class ReleaseCase(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.work = Path(temporary.name)
        self.site = self.work / "site"
        self.site.mkdir()

    def release(self, version=VERSION, words=""):
        """A finished release under site/VERSION, and the digest its page shows."""
        out = self.site / version
        for target in RELEASE.TARGETS:
            program = self.work / f"program-{target}"
            script(program, f"# {target} {words}\necho 'yebisu-bell {version}'\n")
            RELEASE.pack(program, target, version, out)
        return RELEASE.collect(out, version, "owner/name", COMMIT)


class PackTests(ReleaseCase):
    def test_a_version_is_cargos_and_the_run_number(self):
        with patch.dict(os.environ, {"GITHUB_RUN_NUMBER": "12"}), contextlib.redirect_stdout(io.StringIO()) as out:
            self.assertEqual(RELEASE.main(["version"]), 0)
        self.assertEqual(out.getvalue(), RELEASE.cargo_version() + "-12\n")
        for number in ("", "0", "01", "1;id"):
            with self.subTest(number=number), self.assertRaises(ValueError):
                RELEASE.release_version(number)

    def test_archives_hold_the_program_and_its_licence_and_are_the_same_every_time(self):
        self.release()
        first = {path.name: path.read_bytes() for path in (self.site / VERSION).iterdir()}
        shutil.rmtree(self.site / VERSION)
        self.release()
        self.assertEqual(first, {path.name: path.read_bytes() for path in (self.site / VERSION).iterdir()})
        name = f"yebisu-bell-{VERSION}-aarch64-apple-darwin"
        with tarfile.open(fileobj=io.BytesIO(first[f"{name}.tar.gz"])) as tar:
            found = {item.name: oct(item.mode) for item in tar}
        self.assertEqual(found, {f"{name}/yebisu-bell": "0o755", f"{name}/LICENSE": "0o644", f"{name}/NOTICE": "0o644"})

    def test_a_program_of_another_version_is_not_packed(self):
        program = self.work / "program"
        for text in ("echo 'yebisu-bell 9.8.7'\n", "exit 1\n", f"echo 'yebisu-bell {VERSION}'; exit 1\n"):
            script(program, text)
            with self.subTest(text=text), self.assertRaisesRegex(ValueError, "does not call itself"):
                RELEASE.pack(program, RELEASE.TARGETS[0], VERSION, self.work / "out")
        self.assertFalse((self.work / "out").exists())

    def test_a_release_with_a_missing_or_foreign_file_is_refused(self):
        self.release()
        out = self.site / VERSION
        with self.assertRaisesRegex(ValueError, "exactly the archives"):
            RELEASE.collect(out, VERSION, "owner/name", COMMIT)
        for name in (RELEASE.SUMS, RELEASE.NOTES, f"yebisu-bell-{VERSION}-aarch64-apple-darwin.tar.gz"):
            (out / name).unlink()
        with self.assertRaisesRegex(ValueError, "exactly the archives"):
            RELEASE.collect(out, VERSION, "owner/name", COMMIT)

    def test_the_page_shows_the_line_that_installs(self):
        digest = self.release()
        page = (self.site / VERSION / RELEASE.NOTES).read_text()
        self.assertEqual(digest, hashlib.sha256((self.site / VERSION / RELEASE.SUMS).read_bytes()).hexdigest())
        self.assertIn(f"curl -fsSL https://raw.githubusercontent.com/owner/name/{COMMIT}/scripts/bell/install.sh"
                      f" | sh -s -- --version {VERSION} --sums {digest}\n", page)
        # The installer's own default address and the workflow's tag are one.
        self.assertIn("releases/download/bell-v$version", INSTALL.read_text())
        self.assertEqual(RELEASE.tag(VERSION), f"bell-v{VERSION}")


class InstallTests(ReleaseCase):
    def setUp(self):
        super().setUp()
        server = ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=self.site))
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        self.addCleanup(thread.join)
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        self.url = f"http://127.0.0.1:{server.server_port}"
        # A space, as in a real folder name of a Mac.
        self.home = self.work / "the home"
        self.home.mkdir()
        self.temporary = self.work / "tmp"
        self.temporary.mkdir()
        self.fakes = self.work / "fakes"
        self.fakes.mkdir()
        self.system("Linux", "x86_64")
        self.bin = self.home / ".local/bin"
        self.program = self.bin / "yebisu-bell"

    def system(self, name, machine, rosetta=""):
        script(self.fakes / "uname", f'case "$1" in -s) echo {name} ;; *) echo {machine} ;; esac\n')
        script(self.fakes / "sysctl", f"echo '{rosetta}'\n" if rosetta else "exit 1\n")

    def tools(self, *absent):
        """A PATH in which some programs do not exist."""
        tools = self.work / "tools"
        tools.mkdir()
        # Scripts, not links: a program may look at the path it was called by.
        for name in ("sh", "sha256sum", "shasum", "curl", "wget", "cut", "awk", "tar", "gzip", "cp", "mv", "mkdir",
                     "chmod", "cmp", "rm", "mktemp", "id"):
            found = shutil.which(name)
            if found and name not in absent:
                script(tools / name, f"PATH='{PATH}' exec '{found}' \"$@\"\n")
        return f"{self.fakes}:{tools}"

    def install(self, sums, *more, version=VERSION, path=None, shell="sh"):
        path = path or f"{self.fakes}:{PATH}"
        environment = {"HOME": str(self.home), "PATH": path, "TMPDIR": str(self.temporary)}
        words = ["--version", version, "--sums", sums]
        if "--from" not in more:
            words += ["--from", f"{self.url}/{version}"]
        # From standard input, as the release page says it.
        result = subprocess.run([shutil.which(shell), "-s", "--", *words, *more], input=INSTALL.read_text(),
                                env=environment, capture_output=True, text=True, timeout=60, check=False)
        self.assertEqual(list(self.temporary.iterdir()), [], "a temporary file was left behind")
        if self.bin.exists():
            self.assertEqual([item.name for item in self.bin.iterdir() if item.name != "yebisu-bell"], [])
        return result

    def assert_refused(self, result, words):
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn(words, result.stderr)
        self.assertFalse(self.program.exists())

    def test_each_system_gets_its_own_program(self):
        digest = self.release()
        for (name, machine), target in SYSTEMS.items():
            with self.subTest(target=target):
                self.system(name, machine)
                result = self.install(digest)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn(f"# {target}", self.program.read_text())
                self.assertEqual(self.program.stat().st_mode & 0o777, 0o755)
                self.assertIn(f"yebisu-bell {VERSION} is in {self.bin}", result.stdout)
                self.assertIn(f"next: {self.program} service install\n", result.stdout)
        self.system("Darwin", "x86_64", rosetta="1")
        self.assertEqual(self.install(digest).returncode, 0)
        self.assertIn("# aarch64-apple-darwin", self.program.read_text())

    def test_other_systems_are_refused(self):
        digest = self.release()
        for name, machine in (("Darwin", "x86_64"), ("Linux", "armv7l"), ("FreeBSD", "x86_64")):
            with self.subTest(name=name, machine=machine):
                self.system(name, machine)
                self.assert_refused(self.install(digest), "there is no yebisu-bell for")

    def test_a_second_run_changes_nothing(self):
        digest = self.release()
        self.install(digest)
        before = self.program.stat()
        result = self.install(digest)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("is already in", result.stdout)
        after = self.program.stat()
        self.assertEqual((before.st_ino, before.st_mtime_ns), (after.st_ino, after.st_mtime_ns))

    def test_the_next_command_knows_the_service_and_the_path(self):
        digest = self.release()
        unit = self.home / ".config/systemd/user/yebisu-bell.service"
        unit.parent.mkdir(parents=True)
        unit.touch()
        path = f"{self.fakes}:{self.bin}:{PATH}"
        # An upgrade: `service install` would leave the earlier program running.
        result = self.install(digest, path=path)
        self.assertTrue(result.stdout.endswith("next: systemctl --user restart yebisu-bell.service\n"), result.stdout)
        self.assertNotIn("note:", result.stdout)
        result = self.install(digest, path=path)
        self.assertTrue(result.stdout.endswith("next: yebisu-bell status\n"), result.stdout)
        script(self.fakes / "yebisu-bell", "true\n")
        self.assertIn(f"finds another yebisu-bell first: {self.fakes}", self.install(digest, path=path).stdout)
        self.system("Darwin", "arm64")
        agent = self.home / "Library/LaunchAgents/com.shin1ohno.yebisu-bell.plist"
        agent.parent.mkdir(parents=True)
        agent.touch()
        result = self.install(digest)
        self.assertIn(f"next: launchctl kickstart -k gui/{os.getuid()}/com.shin1ohno.yebisu-bell\n", result.stdout)

    @unittest.skipUnless(sys.platform == "linux", "a Mac may refuse to run a copy of its own program")
    def test_a_running_program_is_replaced_and_keeps_its_own_file(self):
        digest = self.release()
        self.bin.mkdir(parents=True)
        shutil.copy(shutil.which("sleep"), self.program)
        running = subprocess.Popen([self.program, "60"])
        self.addCleanup(running.wait)
        self.addCleanup(running.kill)
        self.assertEqual(self.install(digest).returncode, 0)
        self.assertIsNone(running.poll())
        self.assertIn(VERSION, self.program.read_text())

    def test_nothing_is_installed_unless_both_checksums_are_right(self):
        digest = self.release()
        out = self.site / VERSION
        self.assert_refused(self.install("0" * 64), "SHA256SUMS is not the file")
        archive = out / f"yebisu-bell-{VERSION}-x86_64-unknown-linux-musl.tar.gz"
        good, sums = archive.read_bytes(), (out / "SHA256SUMS").read_text()
        for bad in (good[:-1], good + b"\0", b""):
            archive.write_bytes(bad)
            self.assert_refused(self.install(digest), "does not have its checksum")
        # Somebody who changes both files at the server still cannot change --sums.
        old = hashlib.sha256(good).hexdigest()
        (out / "SHA256SUMS").write_text(sums.replace(old, hashlib.sha256(b"").hexdigest()))
        self.assert_refused(self.install(digest), "SHA256SUMS is not the file")

    def with_archive(self, content):
        """A release whose checksums are right for an odd archive."""
        name = f"yebisu-bell-{VERSION}-x86_64-unknown-linux-musl.tar.gz"
        out = self.site / VERSION
        out.mkdir(exist_ok=True)
        (out / name).write_bytes(content)
        text = f"{hashlib.sha256(content).hexdigest()}  {name}\n"
        (out / "SHA256SUMS").write_text(text)
        return hashlib.sha256(text.encode()).hexdigest()

    def test_an_archive_without_the_right_program_is_refused(self):
        name = f"yebisu-bell-{VERSION}-x86_64-unknown-linux-musl"
        link = io.BytesIO()
        with tarfile.open(fileobj=link, mode="w:gz") as tar:
            item = tarfile.TarInfo(f"{name}/yebisu-bell")
            item.type, item.linkname = tarfile.SYMTYPE, "LICENSE"
            tar.addfile(item)
        self.assert_refused(self.install(self.with_archive(link.getvalue())), "holds no program")
        self.assert_refused(self.install(self.with_archive(b"no archive")), "cannot unpack")
        for text, words in (("exit 3", "does not run on this host"), ("echo 'yebisu-bell 1.0.0-1'", "another version")):
            program = b"#!/bin/sh\n" + text.encode()
            content = RELEASE.archive_bytes([("yebisu-bell", program, 0o755)], name)
            self.assert_refused(self.install(self.with_archive(content)), words)

    def test_an_absent_release_or_archive_leaves_everything_as_it_was(self):
        digest = self.release()
        self.assertEqual(self.install(digest).returncode, 0)
        before = self.program.read_bytes()
        self.assertEqual(self.install(digest, version="9.8.7-13").returncode, 1)
        (self.site / VERSION / f"yebisu-bell-{VERSION}-x86_64-unknown-linux-musl.tar.gz").unlink()
        result = self.install(digest)
        self.assertEqual(result.returncode, 1)
        self.assertIn("cannot get yebisu-bell-", result.stderr)
        self.assertEqual(self.program.read_bytes(), before)

    def test_words_that_could_mean_something_else_are_refused(self):
        digest = self.release()
        for version in ("", "latest", "9.8.7-12/../x", "9.8.7 12", "9$(id)"):
            with self.subTest(version=version):
                self.assert_refused(self.install(digest, version=version), "--version must name")
        for sums in ("", digest[:-1], digest.upper(), digest[:-1] + "*"):
            with self.subTest(sums=sums):
                self.assert_refused(self.install(sums), "--sums must be the 64 digits")
        self.assert_refused(self.install(digest, "--force"), "unknown word: --force")
        self.assert_refused(self.install(digest, "--to"), "--to needs a value")

    def test_a_folder_takes_the_place_of_the_server_and_of_the_target(self):
        digest = self.release()
        other = self.work / "other place"
        result = self.install(digest, "--from", str(self.site / VERSION), "--to", str(other))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((other / "yebisu-bell").is_file())
        self.assertFalse(self.bin.exists())
        (other / "yebisu-bell").unlink()
        (other / "yebisu-bell").mkdir()
        self.assertIn("is a folder", self.install(digest, "--to", str(other)).stderr)

    def test_hosts_without_one_of_the_usual_tools(self):
        digest = self.release()
        present = {name for name in ("curl", "wget", "sha256sum", "shasum") if shutil.which(name)}
        path = self.tools(*({"curl"} if "wget" in present else ()), *({"sha256sum"} if "shasum" in present else ()))
        result = self.install(digest, path=path)
        self.assertEqual(result.returncode, 0, result.stderr)

    @unittest.skipUnless(shutil.which("bash"), "bash is not installed")
    def test_bash_runs_it_too(self):
        self.assertEqual(self.install(self.release(), shell="bash").returncode, 0)

    def test_half_a_script_does_nothing(self):
        text = INSTALL.read_text()
        for part in (3, 2):
            cut = text[: len(text) * (part - 1) // part]
            result = subprocess.run(["sh", "-s"], input=cut, env={"HOME": str(self.home), "PATH": PATH},
                                    capture_output=True, text=True, timeout=60, check=False)
            self.assertEqual(result.stdout, "")
        self.assertFalse(self.program.exists())


if __name__ == "__main__":
    unittest.main()
