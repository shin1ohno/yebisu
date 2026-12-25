"""The release of yebisu-bell: who may write, what is built, and that nothing goes public by itself."""
import importlib.util
from pathlib import Path
import re
import unittest

ROOT = Path(__file__).resolve().parents[2]
WORKFLOW = (ROOT / ".github/workflows/bell-release.yml").read_text()
SPEC = importlib.util.spec_from_file_location("bell_release", ROOT / "scripts/bell/release.py")
RELEASE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(RELEASE)
THIRD_PARTY = re.compile(r"\b(cargo|rustup|brew|apt-get|build\.sh)\b")


def job(name):
    match = re.search(rf"^  {name}:\n(.*?)(?=^  [a-z][a-z0-9-]*:\n|^  #|\Z)", WORKFLOW, re.S | re.M)
    if match is None:
        raise AssertionError(f"job {name} not found")
    return match.group(1)


class BellReleaseWorkflowTests(unittest.TestCase):
    def test_actions_use_full_commit_pins_and_no_stored_secret(self):
        actions = re.findall(r"uses:\s+(\S+)", WORKFLOW)
        self.assertGreaterEqual(len(actions), 8, "positive control: actions were found")
        for action in actions:
            with self.subTest(action=action):
                self.assertRegex(action, r"^actions/[a-z-]+@[0-9a-f]{40}$")
        self.assertEqual(WORKFLOW.count("persist-credentials: false"), WORKFLOW.count("actions/checkout@"))
        self.assertNotIn("secrets.", WORKFLOW)

    def test_only_the_job_that_compiles_nothing_may_write(self):
        head = WORKFLOW.split("\njobs:\n", 1)[0]
        self.assertIn("\npermissions:\n  contents: read\nconcurrency:", head)
        self.assertEqual(WORKFLOW.count("permissions:"), 2)
        draft = job("draft")
        self.assertIn("    permissions:\n      attestations: write\n      contents: write\n      id-token: write\n", draft)
        self.assertIsNone(THIRD_PARTY.search(draft))
        for name in ("linux", "mac"):
            self.assertIsNotNone(THIRD_PARTY.search(job(name)), "positive control")

    def test_a_draft_comes_only_from_a_manual_run_on_main_after_all_builds(self):
        draft = job("draft")
        condition = re.search(r"^    if: >-\n((?:      .*\n)+)", draft, re.M).group(1)
        for part in ("github.repository == 'shin1ohno/yebisu'", "github.event_name == 'workflow_dispatch'",
                     "github.ref == 'refs/heads/main'"):
            self.assertIn(part, condition)
        self.assertNotIn("||", condition)
        self.assertIn("needs: [linux, mac]", draft)
        self.assertEqual(re.findall(r"gh release create .*", WORKFLOW), re.findall(r"gh release create .* --draft .*", WORKFLOW))
        self.assertLess(draft.index("attest-build-provenance"), draft.index("gh release create"))
        self.assertIn("tag=bell-v$VERSION", draft)

    def test_every_target_is_built_on_its_own_processor_and_tried_as_packed(self):
        targets = re.findall(r"(?:target|TARGET): ([a-z0-9_]+-[a-z0-9-]+)", WORKFLOW)
        self.assertEqual(sorted(targets), sorted(RELEASE.TARGETS))
        self.assertIn("- runner: ubuntu-24.04-arm\n            target: aarch64-unknown-linux-musl", job("linux"))
        for name in ("linux", "mac"):
            body = job(name)
            order = [body.index(text) for text in ("cargo test --locked", "build.sh", "yebisu-bell-trial run --bell",
                                                   "actions/upload-artifact")]
            self.assertEqual(order, sorted(order), name)


if __name__ == "__main__":
    unittest.main()
