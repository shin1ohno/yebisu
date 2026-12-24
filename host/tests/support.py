"""Loads the helper's modules from this checkout, and gives each test a home of its own."""

import os
from pathlib import Path
import pwd
import sys
import tempfile
import unittest
from unittest import mock

HOST = Path(__file__).resolve().parent.parent
if str(HOST) not in sys.path:
    sys.path.insert(0, str(HOST))


class HomeCase(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(prefix="ya", dir="/tmp")  # Short: a socket's path has a limit.
        self.addCleanup(folder.cleanup)
        self.home = Path(os.path.realpath(folder.name))
        kept = {k: v for k, v in os.environ.items() if not k.startswith(("HC_", "XDG_", "CLAUDE", "CODEX"))}
        patch = mock.patch.dict(os.environ, dict(kept, HOME=str(self.home)), clear=True)
        patch.start()
        self.addCleanup(patch.stop)


def real_locks():
    """Locks live under the user's home of the password database, in one folder for each core."""
    return Path(pwd.getpwuid(os.getuid()).pw_dir) / ".local/state/yebisu-ask/locks"
