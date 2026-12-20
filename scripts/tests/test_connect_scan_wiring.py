"""YT-12 fence: the connect-time host-key check, read as source.

The connect sites are compiled by the iOS build alone, so host tests cannot
call them. A host saved with jumps passed Add host and then showed "Host key
mismatch": each connect site scanned the target itself, which this iPad may
not reach (docs/ssh-options.md C1.7). Each check below fails when a connect
site scans on its own again or stops going through `connect_scan::check`.
"""

from pathlib import Path
import re
import unittest

ROOT = Path(__file__).resolve().parents[2]
SRC = ROOT / "crates/yebisu/src"
CHECK = "crate::shell::hosts_sheet::connect_scan::check("
SCAN = "shell/hosts_sheet/connect_scan.rs"
DIRECT = re.compile(r"\bscan_host_key\(")
ROUTED = re.compile(r"\bscan_host_key_routed\(")
# The connect sites and the text that starts each one's connect.
SITES = {
    "terminal_view.rs": "fn start_herdr1_connection_inner(",
    "core/transport.rs": "pub(crate) fn connect(host: &str, session: &str)",
    "forwards/worker.rs": "impl Connector for SshConnector {",
}


def text(relative):
    return (SRC / relative).read_text(encoding="utf-8")


def site_problems(relative, source):
    """Why `source`, the text of connect site `relative`, breaks the fence."""
    problems = []
    if DIRECT.search(source):
        problems.append(f"{relative} scans a target itself")
    start = source.find(SITES[relative])
    if start < 0:
        return problems + [f"{relative} has no connect to fence"]
    # The connect's own body, up to the next item at the left margin.
    end = source.find("\n}\n", start)
    if CHECK not in source[start : end if end > 0 else len(source)]:
        problems.append(f"{relative} connects without connect_scan::check")
    return problems


def bodies(source, name):
    """The bodies of every method `fn name(` in `source` that has one (a
    trait's declaration ends with `;`), each to its closing brace."""
    found = []
    for match in re.finditer(rf"\n    fn {name}\(", source):
        line_end = source.index("\n", match.start() + 1)
        if source[:line_end].endswith(";"):
            continue
        end = source.index("\n    }\n", match.start())
        found.append(source[match.start() : end])
    return found


def is_test_file(path):
    return path.name.endswith("_tests.rs") or "tests" in path.relative_to(SRC).parts[:-1]


class ConnectScanWiringTests(unittest.TestCase):
    def test_every_connect_site_checks_through_connect_scan(self):
        for relative in SITES:
            with self.subTest(site=relative):
                self.assertEqual(site_problems(relative, text(relative)), [])

    def test_nc_a_site_that_scans_on_its_own_fails_the_fence(self):
        source = text("terminal_view.rs").replace(
            CHECK + "&target)?;",
            "let scan = sheprd_client::ssh::scan_host_key(&target)?;",
            1,
        )
        self.assertEqual(
            site_problems("terminal_view.rs", source),
            [
                "terminal_view.rs scans a target itself",
                "terminal_view.rs connects without connect_scan::check",
            ],
        )

    def test_the_sdk_scans_only_as_the_plan_asks(self):
        source = text(SCAN)
        direct = bodies(source, "direct")
        routed = bodies(source, "routed")
        # The direct scan is the SDK's (iOS) and the desktop's (host tests);
        # the routed scan is the SDK's; each sits only in its own method.
        self.assertEqual([bool(DIRECT.search(body)) for body in direct], [True, True])
        self.assertEqual(len(DIRECT.findall(source)), 2)
        self.assertEqual([bool(ROUTED.search(body)) for body in routed], [True, False])
        self.assertEqual(len(ROUTED.findall(source)), 1)
        gate = source[source.index("pub(crate) fn gate(") :]
        gate = gate[: gate.index("\n}\n")]
        self.assertIn("match plan(saved, target)? {", gate)
        self.assertIn("Plan::Routed { spec, hops } =>", gate)
        ios = source.index('#[cfg(target_os = "ios")]\npub(crate) fn check(')
        check = source[ios : source.index("\n}\n", ios)]
        self.assertIn("crate::setup::store()?.load_hosts()?", check)
        self.assertIn("gate(&saved, target, &Sdk)", check)

    def test_no_other_source_scans_a_target_directly(self):
        scanning = sorted(
            str(path.relative_to(SRC))
            for path in SRC.rglob("*.rs")
            if not is_test_file(path) and DIRECT.search(path.read_text(encoding="utf-8"))
        )
        self.assertEqual(scanning, [SCAN])
        # Positive control: the pattern finds the known call.
        self.assertTrue(DIRECT.search(text(SCAN)))


if __name__ == "__main__":
    unittest.main()
