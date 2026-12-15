"""jump-check.py's own rules (L5): the Python port of next_hops and ClientKey::jump_line against
FT-14's strings and YT-6's rows, the files it seeds, its verdicts, and U1's passes (d), the app's
own jump line, and (e), B1 after an alias Trust and Delete. Host-run; no Simulator."""
import importlib.util
import json
from pathlib import Path
import unittest
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("jump_check", ROOT / "scripts/ios/jump-check.py")
jump_check = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(jump_check)

FIELDS = jump_check.FT14_FIELDS
PRO_DEV = "sh1@pro-dev.home.local"
PRO_DEV2 = "sh1@pro-dev2.home.local"
BOX = "alex@box.home.local"
MINI = "alex@mini.home.local:2222"
V6 = "alex@[FE80::1]:2200"


def hosts(targets, options):
    return {"targets": list(targets), "ssh_options": {target: {"jumps": jumps} for target, jumps in options}}


class Arguments(unittest.TestCase):
    def test_defaults_and_bounds(self):
        args = jump_check.parse_args([])
        self.assertEqual((args.port, args.keep), (8000, False))
        for bad in (["--port", "0"], ["--port", "65536"], ["--port", "x"]):
            with self.assertRaises(SystemExit):
                jump_check.parse_args(bad)


class Targets(unittest.TestCase):
    def test_saved_spellings(self):
        self.assertEqual(jump_check.parse_target("a@Alpha.Local.:2200"), ("a", "alpha.local", 2200))
        self.assertEqual(jump_check.parse_target("a@box"), ("a", "box", 22))
        self.assertEqual(jump_check.parse_target("a@[FE80::1]:2200"), ("a", "fe80::1", 2200))
        self.assertEqual(jump_check.parse_target("a@[::1]"), ("a", "::1", 22))

    def test_refusals(self):
        for bad in ("box", "@box", "a@", "a@b,c", "ssh://a@b", "a@b:0", "a@b:x", "a@[::1", "a@fe80::1"):
            with self.assertRaises(ValueError, msg=bad):
                jump_check.parse_target(bad)

    def test_pin_names(self):
        self.assertEqual(jump_check.pin_name("u@127.0.0.1:2201"), "[127.0.0.1]:2201")
        self.assertEqual(jump_check.pin_name("u@Box.Local"), "box.local")


class Ft14(unittest.TestCase):
    def test_every_row_matches_the_fork(self):
        for what, got, want in jump_check.ft14_rows():
            self.assertEqual(got, want, what)
        jump_check.check_ft14()

    def test_the_longest_line_is_accepted_and_one_byte_more_is_refused(self):
        bare = len(jump_check.jump_line(FIELDS, "x", ["box:22"]))
        longest = "x" * (jump_check.JUMP_LINE_LIMIT - bare + 1)
        self.assertEqual(len(jump_check.jump_line(FIELDS, longest, ["box:22"])), 8191)
        with self.assertRaises(jump_check.JumpLineTooLong) as refused:
            jump_check.jump_line(FIELDS, longest + "x", ["box:22"])
        self.assertEqual(refused.exception.length, 8192)

    def test_nc_without_the_length_check_the_too_long_row_fails(self):
        with mock.patch.object(jump_check, "JUMP_LINE_LIMIT", 10 ** 9):
            line = jump_check.jump_line(FIELDS, "x" * 9000, ["box:22"])
        self.assertGreater(len(line), 8191)

    def test_an_empty_set_is_no_set(self):
        with self.assertRaises(ValueError):
            jump_check.jump_line(FIELDS, "ipad", [])

    def test_a_disagreeing_port_refuses_to_run(self):
        with mock.patch.object(jump_check, "comment_field", lambda comment: comment):
            with self.assertRaises(RuntimeError):
                jump_check.check_ft14()


class NextHops(unittest.TestCase):
    """YT-6's rows (crates/yebisu/src/hosts/jump_lines_tests.rs) through the port."""

    def test_each_jump_lists_the_next_host_of_every_route_through_it(self):
        saved = hosts([PRO_DEV, PRO_DEV2, BOX, MINI, V6],
                      [(PRO_DEV2, [PRO_DEV]), (BOX, [PRO_DEV2]), (MINI, [PRO_DEV]), (V6, [PRO_DEV])])
        lines = jump_check.next_hops(saved)
        self.assertEqual(lines, {
            PRO_DEV: ["[fe80::1]:2200", "mini.home.local:2222", "pro-dev2.home.local:22"],
            PRO_DEV2: ["box.home.local:22"],
        })
        reversed_saved = dict(saved, targets=list(reversed(saved["targets"])))
        self.assertEqual(jump_check.next_hops(reversed_saved), lines)

    def test_a_chain_follows_the_first_jumps_route(self):
        saved = hosts([PRO_DEV, PRO_DEV2, BOX], [(PRO_DEV2, [PRO_DEV]), (BOX, [PRO_DEV2])])
        self.assertEqual(jump_check.chain(saved, BOX), [PRO_DEV, PRO_DEV2])
        self.assertEqual(jump_check.next_hops(saved)[PRO_DEV], ["pro-dev2.home.local:22"])

    def test_invalid_routes_add_nothing(self):
        cycle = hosts([PRO_DEV, BOX], [(PRO_DEV, [BOX]), (BOX, [PRO_DEV])])
        with self.assertRaises(ValueError):
            jump_check.chain(cycle, BOX)
        self.assertEqual(jump_check.next_hops(cycle), {})
        unknown = hosts([BOX], [(BOX, [PRO_DEV])])
        self.assertEqual(jump_check.next_hops(unknown), {})
        removed = hosts([PRO_DEV, BOX], [])
        self.assertEqual(jump_check.next_hops(removed), {})

    def test_the_run_builds_j_line_for_t(self):
        jump, target = "me@127.0.0.1:2201", "me@127.0.0.1:2202"
        saved = {"targets": [jump, target], "ssh_options": {target: jump_check.phase_options("routed", jump)}}
        permits = jump_check.next_hops(saved)[jump]
        self.assertEqual(permits, ["127.0.0.1:2202"])
        line = jump_check.jump_line(FIELDS, "herdr-ipad-sim", permits)
        self.assertEqual(line, 'restrict,port-forwarding,permitopen="127.0.0.1:2202" %s herdr-ipad-sim' % FIELDS)


class Seeds(unittest.TestCase):
    JUMP, TARGET = "me@127.0.0.1:2201", "me@127.0.0.1:2202"

    def test_each_phase_saves_t_with_its_options(self):
        direct = json.loads(jump_check.hosts_json(self.JUMP, self.TARGET, jump_check.phase_options("direct", self.JUMP)))
        self.assertEqual(direct["targets"], [self.JUMP, self.TARGET])
        self.assertEqual(direct["selected"], self.TARGET)
        self.assertEqual(direct["names"][self.TARGET], "forward-qa")
        self.assertNotIn("ssh_options", direct)
        alias = json.loads(jump_check.hosts_json(self.JUMP, self.TARGET, jump_check.phase_options("alias", self.JUMP)))
        self.assertEqual(alias["ssh_options"], {self.TARGET: {"jumps": [self.JUMP], "host_key_alias": jump_check.ALIAS}})
        for phase in ("routed", "nc"):
            self.assertEqual(jump_check.phase_options(phase, self.JUMP), {"jumps": [self.JUMP]})
        self.assertEqual(jump_check.PHASES[0], "direct")

    def test_known_hosts_and_the_alias_check(self):
        jump_key, target_key = "ssh-ed25519 AAAAJ me@mac\n", "ssh-ed25519 AAAAT me@mac\n"
        text = jump_check.known_hosts([("[127.0.0.1]:2201", jump_key), (jump_check.ALIAS, target_key)])
        self.assertEqual(text, "[127.0.0.1]:2201 ssh-ed25519 AAAAJ\n%s ssh-ed25519 AAAAT\n" % jump_check.ALIAS)
        self.assertEqual(jump_check.pinned_names(text, target_key), [jump_check.ALIAS])
        both = text + "[127.0.0.1]:2202 ssh-ed25519 AAAAT\n"
        self.assertEqual(jump_check.pinned_names(both, target_key), ["[127.0.0.1]:2202", jump_check.ALIAS])

    def test_the_app_key_line_splits_into_fields_and_comment(self):
        line = "restrict %s herdr-ipad-simulator" % FIELDS
        self.assertEqual(jump_check.split_key_line(line), (FIELDS, "herdr-ipad-simulator"))
        with self.assertRaises(ValueError):
            jump_check.split_key_line("ssh-rsa AAAA x")


class Verdicts(unittest.TestCase):
    def test_connect_time_is_read_from_the_last_wait(self):
        log = ("QAAX wait ok 'the wire peer is connected' after 1.250 s (3 reads) seq=4\n"
               "QAAX wait ok 'the wire peer is connected' after 2.500 s (5 reads) seq=9\n")
        self.assertEqual(jump_check.connect_seconds(log), 2.5)
        with self.assertRaises(RuntimeError):
            jump_check.connect_seconds("nothing")

    def test_the_jump_may_add_at_most_one_second(self):
        self.assertTrue(jump_check.perf_verdict(1.0, 2.0)["pass"])
        self.assertFalse(jump_check.perf_verdict(1.0, 2.001)["pass"])

    def test_the_refusal_lines_sshd_writes(self):
        for line in ("refused local port forward: originator 127.0.0.1 port 5, target 127.0.0.1 port 6",
                     "Received request from 127.0.0.1 port 5 to connect to host 127.0.0.1 port 6, "
                     "but the request was denied."):
            self.assertTrue(jump_check.REFUSED.search(line), line)
        self.assertFalse(jump_check.REFUSED.search("Accepted publickey for me"))


class AppLine(unittest.TestCase):
    """L5 (d): J gets the line the app shows (testJumpLine prints `qa.hosts.jump-line.0`), and the
    run stops unless it is byte for byte the line the FT-14-checked port builds."""

    PORT = jump_check.jump_line(FIELDS, "herdr-ipad-sim", ["127.0.0.1:2202"])

    def test_the_printed_line_is_read_and_matches(self):
        log = "QAAX press confirmed\nJUMP-LINE %s\nTest Case passed\n" % self.PORT
        line = jump_check.app_jump_line(log)
        self.assertEqual(line, self.PORT)
        self.assertEqual(jump_check.line_verdict(line, self.PORT),
                         {"app": self.PORT, "port": self.PORT, "match": True})

    def test_the_last_printed_line_wins(self):
        earlier = jump_check.jump_line(FIELDS, "herdr-ipad-sim", ["127.0.0.1:2203"])
        log = "JUMP-LINE %s\nJUMP-LINE %s\n" % (earlier, self.PORT)
        self.assertEqual(jump_check.app_jump_line(log), self.PORT)

    def test_no_line_refuses_to_go_on(self):
        for log in ("", "JUMP-LINE Line for me@127.0.0.1:2201 — forwards to 127.0.0.1:2202\n",
                    "FORWARD-KEY-LINE restrict %s ipad\n" % FIELDS):
            with self.assertRaises(RuntimeError, msg=log):
                jump_check.app_jump_line(log)

    def test_nc_a_line_for_another_route_does_not_match(self):
        other = jump_check.jump_line(FIELDS, "herdr-ipad-sim", ["127.0.0.1:2203"])
        self.assertFalse(jump_check.line_verdict(other, self.PORT)["match"])
        forward = jump_check.jump_line(FIELDS, "herdr-ipad-sim", ["127.0.0.1:2202", "localhost:*"])
        self.assertFalse(jump_check.line_verdict(forward, self.PORT)["match"])


class AliasDelete(unittest.TestCase):
    """L5 (e), B1: after an alias Trust, Delete and Add, the scan asks for Trust and no pin of T's
    key is left; every other outcome fails the run."""

    LOG = "JUMP-E alias trusted\nJUMP-E deleted\nJUMP-E step=trust\n"

    def test_trust_again_and_no_pin_passes(self):
        verdict = jump_check.alias_delete_verdict(0, self.LOG, [])
        self.assertEqual(verdict, {"exit": 0, "step": "trust", "target_pinned_under": [], "pass": True})

    def test_nc_each_failure_fails(self):
        signed_in = self.LOG.replace("step=trust", "step=sign-in")
        for code, log, pinned, why in (
                (0, signed_in, [], "the old key was still pinned: no Trust step"),
                (0, self.LOG, ["[127.0.0.1]:2202"], "a pin under the own name was left"),
                (0, self.LOG, [jump_check.E_ALIAS], "a pin under the alias was left"),
                (65, self.LOG, [], "the XCUITest failed"),
                (0, "JUMP-E deleted\n", [], "no step printed")):
            self.assertFalse(jump_check.alias_delete_verdict(code, log, pinned)["pass"], why)

    def test_the_alias_is_unused(self):
        self.assertNotEqual(jump_check.E_ALIAS, jump_check.ALIAS)
        _, host, _ = jump_check.parse_target("x@" + jump_check.E_ALIAS)
        self.assertEqual(host, jump_check.E_ALIAS)


class Wiring(unittest.TestCase):
    """The tests jump-check.py runs exist, read the variables it passes and print what it reads."""

    SWIFT = (ROOT / "scripts/ios/smoke-qa/Tests/SmokeQA+SshOptions.swift").read_text(encoding="utf-8")
    SCRIPT = (ROOT / "scripts/ios/jump-check.py").read_text(encoding="utf-8")

    def test_the_tests_and_their_output(self):
        for name in ("func testJumpLine()", "func testJumpAliasDelete()", "func testSshOptionsField()"):
            self.assertIn(name, self.SWIFT)
        self.assertIn('print("JUMP-LINE \\(row.label)")', self.SWIFT)
        self.assertIn('print("JUMP-E step=', self.SWIFT)
        for variable in ("JUMP_QA_TARGET", "JUMP_QA_ALIAS"):
            self.assertIn('jumpEnvironment("%s")' % variable, self.SWIFT)
            self.assertIn("TEST_RUNNER_%s=" % variable, self.SCRIPT)
        for test in ('"testJumpLine"', '"testJumpAliasDelete"'):
            self.assertIn(test, self.SCRIPT)

    def test_yt11_runs_in_ci(self):
        p9 = (ROOT / "scripts/ios/p9-check.py").read_text(encoding="utf-8")
        self.assertIn('"-only-testing:SmokeOracle/SmokeQA/testSshOptionsField()"', p9)


class Recipe(unittest.TestCase):
    def test_just_ios_jump_runs_the_check_guarded(self):
        justfile = (ROOT / "justfile").read_text(encoding="utf-8")
        recipe = justfile[justfile.index("\nios-jump:"):]
        body = recipe.split("\n")[2]
        self.assertEqual(body.strip(), "python3 scripts/guarded.py python3 scripts/ios/jump-check.py")


if __name__ == "__main__":
    unittest.main()
