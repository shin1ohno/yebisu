"""bundle.sh links the Simulator entitlements from a path that does not change between builds.

`cargo rustc -- -C link-arg=...sectcreate...,<path>` makes the path part of cargo's fingerprint for yebisu.
A per-build mktemp path recompiled yebisu on every bundle, so a job that bundles more than once (edit-menu,
layout-smoke, simulator-smoke) rebuilt it each time (plan 3a). This runs the real Simulator branch of
bundle.sh in bash, without cargo or Xcode, twice with different scratch directories, and checks that the
link arguments are equal, name no scratch path, and point at a file whose name is its content digest.
"""
import hashlib
import os
from pathlib import Path
import re
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
BUNDLE = (ROOT / "scripts/ios/bundle.sh").read_text()
START = "if [[ $platform == iPhoneSimulator ]]; then\n"
END = "elif [[ $signing == true ]]; then\n"
STABLE = re.compile(r"  if \[\[ -z \$provenance \]\]; then\n.*?\n  fi\n", re.S)


def simulator_branch(source=BUNDLE):
    """The Simulator branch of bundle.sh exactly as written, closed after its own body."""
    start = source.index(START)
    return source[start:source.index(END, start)] + "fi\n"


def link_args(branch, work, target, provenance=""):
    script = (f"set -euo pipefail\nplatform=iPhoneSimulator\nbundle_id=com.shin1ohno.yebisu\n"
              f"work={work!s}\nroot=/unused\nprovenance={provenance}\n" + branch +
              'printf "%s\\n" "${link_args[@]}"\n')
    env = {**os.environ, "CARGO_TARGET_DIR": str(target), "LC_ALL": "C"}
    result = subprocess.run(["bash", "-c", script], env=env, capture_output=True, text=True, check=True)
    return result.stdout.splitlines()


class SimulatorEntitlementsPath(unittest.TestCase):
    def run_twice(self, branch, provenance=""):
        with tempfile.TemporaryDirectory() as tmp:
            first, second, target = Path(tmp) / "work-1", Path(tmp) / "work-2", Path(tmp) / "target"
            first.mkdir()
            second.mkdir()
            args = [link_args(branch, work, target, provenance) for work in (first, second)]
            path = Path(args[0][-1].split(",", 4)[-1])
            content = path.read_bytes() if path.is_file() else None
            return args, path, content, (first, second), target

    def test_the_link_arguments_are_the_same_for_two_builds_and_name_no_scratch_path(self):
        (first, second), path, content, works, target = self.run_twice(simulator_branch())
        self.assertEqual(first, second)
        self.assertEqual(first[:3], ["--", "-C", f"link-arg=-Wl,-sectcreate,__TEXT,__entitlements,{path}"])
        for work in works:
            self.assertNotIn(str(work), " ".join(first))
        self.assertEqual(path.parent, target / "yebisu-entitlements")
        self.assertEqual(path.name, f"simulator-{hashlib.sha256(content).hexdigest()[:16]}.plist")
        self.assertIn(b"<string>HERDRSIM.com.shin1ohno.yebisu</string>", content)

    def test_negative_control_the_per_build_path_differs(self):
        # Without the stable copy the arguments name each build's scratch file, so they differ.
        branch = simulator_branch()
        unstable = STABLE.sub("", branch, count=1)
        self.assertNotEqual(unstable, branch, "the stable-path block was not found")
        (first, second), _, _, works, _ = self.run_twice(unstable)
        self.assertNotEqual(first, second)
        self.assertIn(str(works[0]), first[-1])

    def test_provenance_mode_keeps_its_own_directory(self):
        # compiler_inputs.py requires the entitlements inside the provenance directory.
        (first, _), _, _, works, _ = self.run_twice(simulator_branch(), provenance="/provenance")
        self.assertEqual(first[-1], f"link-arg=-Wl,-sectcreate,__TEXT,__entitlements,{works[0]}/simulator.plist")


if __name__ == "__main__":
    unittest.main()
