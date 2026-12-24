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
                      mock.patch.object(manage, "claude_version", return_value=(2, 1, 358))):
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
        self.run_command("install")
        self.assertEqual((placed.read_bytes(), self.claude.read_text()), (self.built.read_bytes(), before))
        self.run_command("uninstall")
        self.assertEqual((placed.exists(), json.loads(self.claude.read_text())), (False, {}))

    def test_nothing_is_installed_for_an_unknown_or_old_version(self):
        for version in (None, (2, 0, 44), (1, 0, 99)):
            with mock.patch.object(manage, "claude_version", return_value=version):
                self.assertEqual(self.run_command("install")[0], 1)
        self.assertFalse(self.claude.exists() or Path(manage.program()).exists())

    def test_our_old_codex_hook_goes_and_other_codex_hooks_stay(self):
        ours = {"type": "command", "command": 'test -z "$HC_TERMINAL_ID" || exec /x/yebisu-ask hook codex', "timeout": 1260}
        self.write({"hooks": {"PermissionRequest": [OTHER, {"matcher": "*", "hooks": [ours]}]}}, self.codex)
        self.run_command("install")
        self.assertEqual(json.loads(self.codex.read_text()), {"hooks": {"PermissionRequest": [OTHER]}})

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

    def test_a_linked_settings_file_stays_a_link(self):
        real = self.home / "dotfiles.json"
        real.write_text("{}")
        self.claude.parent.mkdir()
        self.claude.symlink_to(real)
        self.run_command("install")
        self.assertTrue(self.claude.is_symlink())
        self.assertIn("hook claude", real.read_text())

    def test_the_line_is_frozen_and_survives_a_missing_helper_and_odd_homes(self):
        with mock.patch.dict(os.environ, HOME="/home/me"):
            self.assertEqual(manage.hook_line(), "/bin/sh -c '[ -r /home/me/.local/share/yebisu-ask/yebisu-ask ] && "
                             "exec python3 -I /home/me/.local/share/yebisu-ask/yebisu-ask hook claude; exit 0'")
        odd = self.home / "it's my home"
        with mock.patch.dict(os.environ, HOME=str(odd)):
            line, place = manage.hook_line(), Path(manage.program())
            for body, said in ((None, ""), ("import sys; print(sys.argv[1:])", "['hook', 'claude']\n")):
                if body:
                    place.parent.mkdir(parents=True)
                    place.write_text(body)
                ran = subprocess.run(line, shell=True, env={"PATH": os.environ["PATH"]}, capture_output=True, text=True)
                self.assertEqual((ran.returncode, ran.stdout, ran.stderr), (0, said, ""))


class OneFile(HomeCase):
    def test_the_built_file_runs_alone_and_is_reproducible(self):
        one, two = self.home / "one", self.home / "two"
        for path in (one, two):
            subprocess.run([sys.executable, "-I", "-B", str(HOST / "build.py"), str(path)], check=True, capture_output=True)
        self.assertEqual(one.read_bytes(), two.read_bytes())
        ran = subprocess.run([sys.executable, "-I", str(one), "status"], cwd="/", env=dict(os.environ), capture_output=True, text=True)
        self.assertEqual((ran.returncode, ran.stderr), (1, ""))
        self.assertIn("not installed", ran.stdout)
