"""Where herdr-core listens, and with what environment one is started."""

import os
from pathlib import Path
import sys
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

from support import HomeCase  # noqa: E402
from yebisu_ask import core  # noqa: E402


class Places(HomeCase):
    def socket(self, **env):
        with mock.patch.dict(os.environ, env):
            return core.default_socket()

    def test_a_terminal_shows_where_its_core_keeps_its_sockets(self):
        """Whatever the agent's own environment says: a shell's settings are not the core's."""
        other, state = self.home / "rt", self.home / ".local/state"
        for folder in (other, self.home / "run"):
            folder.mkdir()
        for given, wanted in ((state / "herdr-core/work/work.sock", state / "herdr-core/default/default.sock"),
                              (self.home / "st/herdr-core/default/default.sock", self.home / "st/herdr-core/default/default.sock"),
                              (state / "herdr-core/herdr-core/herdr-core.sock", state / "herdr-core/default/default.sock"),
                              (self.home / "run/herdr-core/work.sock", self.home / "run/herdr-core/default.sock")):
            found = self.socket(HC_TERMINAL_SOCKET=str(given), XDG_RUNTIME_DIR=str(other), XDG_STATE_HOME="/x", XDG_CONFIG_HOME="/x")
            self.assertEqual(found, str(wanted))

    def test_elsewhere_yebisus_rules_hold(self):
        (self.home / "rt").mkdir()
        self.assertEqual(self.socket(XDG_RUNTIME_DIR=str(self.home / "rt")), str(self.home / "rt/herdr-core/default.sock"))
        gone = dict(XDG_RUNTIME_DIR="/not/there")
        self.assertEqual(self.socket(XDG_STATE_HOME="/st", **gone), "/st/herdr-core/default/default.sock")
        settings = self.home / "cfg/herdr-core/config.toml"
        settings.parent.mkdir(parents=True)
        settings.write_text("socket = '/own.sock' # mine\n[other]\nsocket = '/not.sock'\n")
        self.assertEqual(self.socket(XDG_CONFIG_HOME=str(self.home / "cfg"), **gone), "/own.sock")

    def test_a_started_core_listens_where_it_will_be_looked_for(self):
        with mock.patch.object(core.subprocess, "run") as ran, mock.patch.object(core, "programs", return_value=["/bin/hc"]):
            with mock.patch.dict(os.environ, HC_TERMINAL_SOCKET="/st/herdr-core/a/a.sock", XDG_RUNTIME_DIR=str(self.home), SECRET="x"):
                core.start_default(1)
        env = ran.call_args.kwargs["env"]
        self.assertEqual((env.get("XDG_STATE_HOME"), "XDG_RUNTIME_DIR" in env, "SECRET" in env), ("/st", False, False))
