"""P15 remote read: the wiring the iOS build alone compiles, read as source.

The retained key copy is only as good as the places that invalidate it. Each
check below fails when its call is removed or moved behind the step it fences.
"""

from pathlib import Path
import re
import unittest

ROOT = Path(__file__).resolve().parents[2]
SRC = ROOT / "crates/yebisu/src"


def text(relative):
    return (SRC / relative).read_text(encoding="utf-8")


class WiringTests(unittest.TestCase):
    def test_trust_revision_moves_after_every_trust_attempt_before_its_error_returns(self):
        source = text("setup.rs")
        trust = source.index("Job::Trust(target, key, name) =>")
        end = source.index("Job::Authenticate", trust)
        block = source[trust:end]
        attempt = block.index("let trusted = ssh::trust_host_key(&key);")
        bump = block.index("owner().bump_trust();")
        propagate = block.index("trusted.map_err(map)?;")
        self.assertLess(attempt, bump)
        self.assertLess(bump, propagate)

    def test_credential_revision_moves_before_the_key_is_replaced(self):
        source = text("settings/key_ops/provider.rs")
        bump = source.index("owner().bump_credential();")
        replace = source.index("sheprd_client::ssh::replace_authorized_key()")
        self.assertLess(bump, replace)

    def test_deleting_a_host_moves_the_trust_revision_before_the_pins_go(self):
        source = text("hosts/delete.rs")
        bump = source.index("owner().bump_trust();")
        forget = source.index(".forget(&parsed)")
        self.assertLess(bump, forget)

    def test_the_dial_snapshots_revisions_before_it_reads_pins_and_the_key(self):
        source = text("core/dial.rs")
        revisions = source.index("owner.revisions()")
        pins = source.index(".pins(host)")
        key = source.index("DeviceKey::load_or_create")
        retain = source.index("owner.retain(")
        self.assertLess(revisions, pins)
        self.assertLess(pins, key)
        self.assertLess(key, retain)

    def test_the_dial_uses_the_sdks_key_label_and_logs_no_signer_error(self):
        source = text("core/dial.rs")
        self.assertIn('KEY_LABEL: &str = "herdr-ssh"', source)
        signer = source[source.index("let sign = move"):]
        signer = signer[: signer.index("};")]
        self.assertNotIn("tracing", signer)
        self.assertNotIn("warn!", signer)
        self.assertNotRegex(signer, r"\|\s*error\s*\|")

    def test_a_connection_binds_its_generation_and_is_retired_when_its_worker_stops(self):
        self.assertIn("owner().bind(&host, generation);", text("core_view.rs"))
        core = text("core.rs")
        stopped = core.index("stopped.store(true, Ordering::Release);")
        retire = core.index("owner().retire(generation);")
        self.assertLess(stopped, retire)

    def test_the_tunnel_of_a_core_link_ends_with_a_receipt_not_a_bare_drop(self):
        core = text("core.rs")
        self.assertIn("mod ssh_stream;", core)
        stream = text("core/ssh_stream.rs")
        self.assertRegex(stream, r"impl Drop for SshStream")
        self.assertIn("crate::tunnel_end::end(&self.tunnel)", stream)

    def test_the_page_never_reads_before_it_is_open_and_always_ends_the_read(self):
        sheet = text("settings_sheet.rs")
        self.assertIn("self.begin_host_settings_read(cx);", sheet)
        self.assertIn("self.end_host_settings_read();", sheet)
        view = text("settings_sheet/view.rs")
        self.assertRegex(
            view,
            re.compile(
                r"if page == Page::Appearance \{\s*this\.begin_host_settings_read\(cx\);"
                r"\s*\} else \{\s*this\.end_host_settings_read\(\);",
            ),
        )

    def test_nothing_in_the_reader_can_write_or_load_a_key(self):
        reader = text("host_settings/reader.py")
        for word in ("O_WRONLY", "O_RDWR", "O_CREAT", "O_TRUNC", "O_APPEND", "rename", "chmod", "mkdir"):
            self.assertNotIn(word, reader)
        for name in ("authority", "collector", "service", "exit", "display"):
            source = text(f"host_settings/{name}.rs")
            self.assertNotIn("load_or_create", source)
            self.assertNotIn("DeviceKey", source)
            self.assertNotIn("exec_ssh_stream", source)
            self.assertNotIn("run_ssh_command", source)

    def test_only_the_collectors_connector_dials(self):
        for path in (SRC / "host_settings").glob("*.rs"):
            if path.name.endswith("_tests.rs") or path.name.startswith(("receiving", "test_support")):
                continue
            calls = len(re.findall(r"herdr_ssh::exec\(", path.read_text(encoding="utf-8")))
            self.assertEqual(calls, 1 if path.name == "collector.rs" else 0, path.name)


if __name__ == "__main__":
    unittest.main()
