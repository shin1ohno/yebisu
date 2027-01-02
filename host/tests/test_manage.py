"""Installing the hook beside whatever is already there."""

import contextlib
import io
import json
import os
from pathlib import Path
import stat
import subprocess
import sys
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

from fake_core import FakeCore  # noqa: E402
from support import HOST, HomeCase  # noqa: E402
from yebisu_ask import manage  # noqa: E402

OTHER = {"matcher": "Bash", "hooks": [{"type": "command", "command": "my-guard", "timeout": 5}]}


class Install(HomeCase):
    def setUp(self):
        super().setUp()
        self.claude, self.codex = self.home / ".claude/settings.json", self.home / ".codex/hooks.json"
        self.built = self.home / "built"
        subprocess.run([sys.executable, "-I", "-B", str(HOST / "build.py"), str(self.built)], check=True, capture_output=True)
        for patch in (mock.patch.object(sys, "argv", [str(self.built)]),
                      mock.patch.object(manage, "claudes", return_value=[("/bin/claude", (2, 1, 358))]),
                      mock.patch.object(manage, "hook_runs", return_value=True), mock.patch.object(manage, "restart_watch"),
                      mock.patch.object(manage, "reach", return_value=[])):
            patch.start()
            self.addCleanup(patch.stop)

    def run_command(self, *args):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = manage.command(list(args))
        return code, out.getvalue() + err.getvalue()

    def write(self, value, path=None):
        path = path or self.claude
        path.parent.mkdir(exist_ok=True)
        path.write_text(value if isinstance(value, str) else json.dumps(value, indent=4))

    def backups(self):
        return [p for p in self.claude.parent.iterdir() if p.name.endswith(".bak")]

    def test_other_settings_and_hooks_stay_as_they_are(self):
        old = {"model": "x", "権限": "日本語", "hooks": {"Stop": [OTHER], "PermissionRequest": [OTHER]}}
        self.write(old)
        os.chmod(self.claude, 0o640)
        code, _ = self.run_command("install")
        new = json.loads(self.claude.read_text())
        self.assertEqual(code, 0)
        self.assertEqual(new["hooks"]["Stop"], [OTHER])
        self.assertEqual(new["hooks"]["PermissionRequest"], [OTHER, {"matcher": "*", "hooks": [
            {"type": "command", "command": manage.hook_line(), "timeout": 86400}]}])
        self.assertEqual({k: v for k, v in new.items() if k != "hooks"}, {k: v for k, v in old.items() if k != "hooks"})
        self.assertEqual(list(new), list(old))
        self.assertIn("日本語", self.claude.read_text())
        self.assertEqual(stat.S_IMODE(self.claude.stat().st_mode), 0o640)
        self.assertEqual([json.loads(p.read_text()) for p in self.backups()], [old])
        before = self.claude.read_text()
        self.assertIn("nothing to change", self.run_command("install")[1])
        self.assertEqual((self.claude.read_text(), len(self.backups())), (before, 1))
        self.run_command("uninstall")
        self.assertEqual(json.loads(self.claude.read_text()), old)

    def test_an_update_changes_the_file_behind_the_hook_and_not_the_hook(self):
        self.run_command("install")
        placed, before = Path(manage.program()), self.claude.read_text()
        self.assertEqual(placed.read_bytes(), self.built.read_bytes())
        self.assertTrue(os.access(placed, os.X_OK))
        self.built.write_bytes(self.built.read_bytes() + b" ")
        _, said = self.run_command("install", "--dry-run")
        self.assertRegex(said, "Helper: would be updated from [0-9a-f]{12} to [0-9a-f]{12}")
        self.assertNotEqual(placed.read_bytes(), self.built.read_bytes())
        _, said = self.run_command("install")
        self.assertRegex(said, "Helper: updated from")
        self.assertNotIn("restart", said, "the hook is the same")
        self.assertIn("already this version", self.run_command("install")[1])
        self.assertIn(manage.digest(placed), self.run_command("status")[1])
        self.assertEqual((placed.read_bytes(), self.claude.read_text()), (self.built.read_bytes(), before))
        self.run_command("uninstall")
        self.assertEqual((placed.exists(), json.loads(self.claude.read_text())), (False, {}))

    def test_nothing_is_installed_for_an_unknown_or_old_version(self):
        new = ("/bin/claude", (2, 1, 358))
        for found in ([], [("/x", None)], [("/x", (2, 1, 194)), new], [("/x", (1, 0, 99))], [new, ("/x", (2, 0, 44))]):
            with mock.patch.object(manage, "claudes", return_value=found):
                self.assertEqual(self.run_command("install")[0], 1, found)
        self.assertFalse(self.claude.exists() or Path(manage.program()).exists())
        with mock.patch.object(manage, "claudes", return_value=[new, ("/x", (2, 1, 100))]):
            code, said = self.run_command("install", "--dry-run")
        self.assertEqual((code, "2.1.100, is at /x" in said), (0, True))

    def test_a_hook_that_does_not_run_is_said(self):
        with mock.patch.object(manage, "hook_runs", return_value=False):
            code, said = self.run_command("install")
        self.assertEqual(code, 1)
        self.assertIn("not covered", said)

    def test_our_old_codex_hook_goes_and_other_codex_hooks_stay(self):
        ours = {"type": "command", "command": 'test -z "$HC_TERMINAL_ID" || exec /x/yebisu-ask hook codex', "timeout": 1260}
        self.write({"hooks": {"PermissionRequest": [OTHER, {"matcher": "*", "hooks": [ours]}]}}, self.codex)
        self.run_command("install")
        self.assertEqual(json.loads(self.codex.read_text()), {"hooks": {"PermissionRequest": [OTHER]}})

    def test_status_says_whether_the_version_is_inside_the_limits(self):
        self.run_command("install")
        self.assertNotIn("Lasting permissions", self.run_command("status")[1])
        with mock.patch.object(manage, "claudes", return_value=[("/x", (2, 1, 9999))]):
            said = self.run_command("status")[1]
        self.assertIn("Claude Code 2.1.9999: installed", said)
        self.assertIn("Lasting permissions stay in the terminal", said)

    def test_dry_run_writes_nothing(self):
        self.write({"a": 1})
        code, said = self.run_command("install", "--dry-run")
        self.assertEqual(code, 0)
        self.assertIn("+", said)
        self.assertEqual((json.loads(self.claude.read_text()), self.backups()), ({"a": 1}, []))
        self.assertFalse(Path(manage.program()).exists())

    def test_settings_it_does_not_understand_are_left(self):
        for text in ("{ // comment\n}", "[1]", '{"hooks":[]}', '{"hooks":{"PermissionRequest":{}}}'):
            self.write(text)
            code, said = self.run_command("install")
            self.assertEqual((code, self.claude.read_text(), self.backups()), (1, text, []), said)

    def test_settings_it_cannot_read_or_write_are_left(self):
        self.claude.parent.mkdir()
        for body in (b'{"a": "\xe9"}', b'{"a": "\\ud83d"}'):
            self.claude.write_bytes(body)
            for more in ([], ["--dry-run"]):
                code, said = self.run_command("install", *more)
                self.assertEqual((code, self.claude.read_bytes(), self.backups()), (1, body, []), said)
                self.assertIn("left as it is", said)
        self.claude.unlink()
        self.claude.symlink_to(self.home / "not-there/settings.json")
        code, said = self.run_command("install")
        self.assertEqual((code, "left as it is" in said), (1, True))

    def test_the_first_copy_survives_a_second_change_in_the_same_second(self):
        self.write('{"mine":   1}')
        with mock.patch.object(manage.time, "strftime", return_value="now"):
            self.run_command("install")
            self.run_command("uninstall")
        self.assertEqual(len(self.backups()), 2)
        self.assertIn('{"mine":   1}', [path.read_text() for path in self.backups()])

    def test_a_setting_that_turns_hooks_off_is_named(self):
        self.write({"disableAllHooks": True})
        for command in ("install", "status"):
            said = self.run_command(command)[1]
            self.assertIn('"disableAllHooks" is set in', said, command)
        self.write({})
        self.assertNotIn("is set in", self.run_command("install")[1])

    def test_hosts_that_share_their_settings(self):
        shared, seen = self.home / "shared.json", []
        shared.write_text("{}")
        for name in ("a", "b"):
            home = self.home / name
            (home / ".claude").mkdir(parents=True)
            (home / ".claude/settings.json").symlink_to(shared)
            with mock.patch.dict(os.environ, HOME=str(home)):
                self.run_command("install")
                seen.append(shared.read_text())
                self.assertIn(": installed (", self.run_command("status")[1])
        self.assertEqual(seen[0], seen[1])
        old = {"type": "command", "command": "/bin/sh -c '[ -r /a/yebisu-ask ] && exec python3 -I /a/yebisu-ask hook claude; exit 0'"}
        shared.write_text(json.dumps({"hooks": {"PermissionRequest": [{"matcher": "*", "hooks": [old]}]}}))
        with mock.patch.dict(os.environ, HOME=str(self.home / "a")):
            self.run_command("install")
        self.assertEqual(json.loads(shared.read_text()), json.loads(seen[0]), "a line of an earlier form is replaced")

    def test_a_linked_settings_file_stays_a_link(self):
        real = self.home / "dotfiles.json"
        real.write_text("{}")
        self.claude.parent.mkdir()
        self.claude.symlink_to(real)
        self.run_command("install")
        self.assertTrue(self.claude.is_symlink())
        self.assertIn("hook claude", real.read_text())

    def test_the_line_is_frozen_and_survives_a_missing_helper_and_odd_homes(self):
        self.assertEqual(manage.hook_line(), """/bin/sh -c 'p="$HOME/.local/share/yebisu-ask/yebisu-ask"; """
                         """[ -r "$p" ] && exec python3 -I "$p" hook claude; exit 0'""")
        ran = subprocess.run(manage.hook_line(), shell=True, env={"PATH": os.environ["PATH"]}, capture_output=True, text=True)
        self.assertEqual((ran.returncode, ran.stdout, ran.stderr), (0, "", ""), "without a HOME")
        odd = self.home / "it's `my` $HOME"
        with mock.patch.dict(os.environ, HOME=str(odd)):
            line, place = manage.hook_line(), Path(manage.program())
            for body, said in ((None, ""), ("import sys; print(sys.argv[1:])", "['hook', 'claude']\n")):
                if body:
                    place.parent.mkdir(parents=True)
                    place.write_text(body)
                ran = subprocess.run(line, shell=True, env={"PATH": os.environ["PATH"], "HOME": str(odd)}, capture_output=True, text=True)
                self.assertEqual((ran.returncode, ran.stdout, ran.stderr), (0, said, ""))


class Found(HomeCase):
    def test_claude_is_found_without_the_users_path(self):
        """As with `ssh HOST ./yebisu-ask install`."""
        own = self.home / ".local/bin/claude"
        own.parent.mkdir(parents=True)
        own.write_text("#!/bin/sh\necho '2.1.358 (Claude Code)'\n")
        own.chmod(0o755)
        with mock.patch.dict(os.environ, PATH="/usr/bin:/bin"):
            self.assertIn((str(own), (2, 1, 358)), manage.claudes())
            own.write_text("#!/no/such/node\n")
            self.assertIn((str(own), None), manage.claudes())

    def test_the_list_survives_odd_slots(self):
        core = FakeCore(self.home / "run/herdr-core/default.sock").start()
        self.addCleanup(core.stop)
        good = json.dumps({"question": {"title": "Good"}, "session": "\x1b]0;x\x07", "terminal": "t1"})
        for number, value in enumerate(({"card": "[]"}, {"card": '{"question": []}'}, {"at_ms": "x"}, {"card": "[" * 100_000}, {"card": good})):
            core.set(f"yebisu-ask-{number:02d}", dict(value, state="open"), 0)
        out = io.StringIO()
        with mock.patch.dict(os.environ, XDG_RUNTIME_DIR=str(self.home / "run")), contextlib.redirect_stdout(out):
            self.assertEqual(manage.command(["list"]), 0)
        self.assertIn("Good", out.getvalue())
        self.assertNotIn("\x1b", out.getvalue())
        self.assertEqual(out.getvalue().count("not understood"), 4)


class OneFile(HomeCase):
    def test_the_built_file_runs_alone_and_is_reproducible(self):
        one, two = self.home / "one", self.home / "two"
        for path in (one, two):
            subprocess.run([sys.executable, "-I", "-B", str(HOST / "build.py"), str(path)], check=True, capture_output=True)
        self.assertEqual(one.read_bytes(), two.read_bytes())
        ran = subprocess.run([sys.executable, "-I", str(one), "status"], cwd="/", env=dict(os.environ), capture_output=True, text=True)
        self.assertEqual((ran.returncode, ran.stderr), (1, ""))
        self.assertIn("not installed", ran.stdout)
