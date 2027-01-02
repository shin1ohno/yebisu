"""P15 remote read: the wiring the iOS build alone compiles, read as source.

The retained key copy is only as good as the places that invalidate it. Each
check below fails when its call is removed or moved behind the step it fences.
"""

from pathlib import Path
import re
import subprocess
import unittest

ROOT = Path(__file__).resolve().parents[2]
SRC = ROOT / "crates/yebisu/src"


def text(relative):
    return (SRC / relative).read_text(encoding="utf-8")


class WiringTests(unittest.TestCase):
    def commit(self):
        """`Store::commit`, the one write path of hosts and pins (C1.3)."""
        source = text("hosts/commit.rs")
        start = source.index("pub(super) fn commit(")
        return source[start:source.index("\nfn ", start)]

    def test_trust_revision_moves_before_and_after_every_trust_attempt_before_its_error_returns(self):
        setup = text("setup.rs")
        trust = setup.index("Job::Trust(target, key, name, pending) =>")
        arm = setup[trust:setup.index("Job::Authenticate", trust)]
        self.assertIn("store.save_and_trust(", arm)
        self.assertNotIn("trust_host_key", arm)
        block = self.commit()
        self.assertIn("let owner = crate::host_settings::authority::owner();", block)
        before = block.index("owner.bump_trust();")
        write = block.index("self.write(&after)?;")
        attempt = block.index("key.trust_host_key()?;")
        after = block.index("owner.bump_trust();", attempt)
        propagate = block.index("result?;")
        # The owner is written before its pin (F-3), between the two bumps.
        self.assertLess(before, write)
        self.assertLess(write, attempt)
        self.assertLess(attempt, after)
        self.assertLess(after, propagate)

    def test_credential_revision_moves_before_and_after_the_key_is_replaced(self):
        source = text("settings/key_ops/provider.rs")
        self.assertIn("let owner = crate::host_settings::authority::owner();", source)
        replace = source.index("sheprd_client::ssh::replace_authorized_key()")
        before = source.index("owner.bump_credential();")
        after = source.index("owner.bump_credential();", replace)
        propagate = source.index("replaced.map_err(classify)")
        self.assertLess(before, replace)
        self.assertLess(after, propagate)

    def test_deleting_a_host_moves_the_trust_revision_before_and_after_the_pins_go(self):
        self.assertIn("self.commit(target, Change::Delete", text("hosts/delete.rs"))
        block = self.commit()
        before = block.index("owner.bump_trust();")
        forget = block.index(".forget_if_matches(name, &pins)")
        write = block.index("self.write(&after)?;")
        publish = block.index("routes::publish(&after)?;")
        after = block.index("owner.bump_trust();", publish)
        propagate = block.index("result?;")
        # Pins go before their owner (invariant P), and the table follows
        # the file it was built from.
        self.assertLess(before, forget)
        self.assertLess(forget, write)
        self.assertLess(write, publish)
        self.assertLess(publish, after)
        self.assertLess(after, propagate)

    def test_the_load_publishes_the_routes_under_the_guard_before_it_replies(self):
        setup = text("setup.rs")
        start = setup.index("pub(crate) fn load_reply(")
        block = setup[start:setup.index("\n}\n", start)]
        guard = block.index("settings_file_guard::lock()")
        load = block.index("store.load_hosts()")
        publish = block.index("routes::publish(&hosts)")
        release = block.index("drop(guard);")
        reply = block.index("Ok(Reply::Hosts(")
        self.assertLess(guard, load)
        self.assertLess(load, publish)
        self.assertLess(publish, release)
        self.assertLess(release, reply)
        self.assertIn("Job::Load => load_reply(store()),", setup)

    def test_the_dial_snapshots_revisions_before_it_reads_pins_and_the_key(self):
        source = text("core/dial.rs")
        revisions = source.index("owner.revisions()")
        pins = source.index("sheprd_client::ssh::resolve(host)")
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

    def test_a_connection_binds_its_generation_and_its_worker_retires_it_however_it_ends(self):
        self.assertIn("owner().bind(&host, generation);", text("core_view.rs"))
        core = text("core.rs")
        guard = core.index("RetireOnDrop::new(retire_host, generation)")
        dial = core.index("let mut dialed = false;", guard)
        stopped = core.index("stopped.store(true, Ordering::Release);", dial)
        retire = core.index("drop(authority);", stopped)
        self.assertLess(guard, dial)
        self.assertLess(stopped, retire)
        authority = text("host_settings/authority.rs")
        self.assertRegex(
            authority,
            r"impl Drop for RetireOnDrop \{\s*fn drop\(&mut self\) \{\s*"
            r"self\.owner\.retire\(&self\.host, self\.generation\);",
        )

    def test_the_tunnel_of_a_core_link_ends_with_a_receipt_not_a_bare_drop(self):
        core = text("core.rs")
        self.assertIn("mod ssh_stream;", core)
        stream = text("core/ssh_stream.rs")
        self.assertRegex(stream, r"impl Drop for SshStream")
        self.assertIn("crate::tunnel_end::end(&self.tunnel)", stream)

    def test_page_lifecycle_never_dispatches_without_explicit_intent(self):
        sheet = text("settings_sheet.rs")
        view = text("settings_sheet/view.rs")
        editor = text("p15_settings_view/editor.rs")
        wiring = text("p15_settings_view/editor_view.rs")
        self.assertIn("self.open_host_entry(cx);", sheet)
        self.assertIn("self.retire_host_entry(cx);", sheet)
        # A tap on a section and the session's own act show a page by the same function.
        self.assertIn("this.show_settings_page(page, cx);", view)
        shown = sheet[sheet.index("pub(crate) fn show_settings_page("):]
        self.assertRegex(
            shown,
            r"if page == crate::settings_pages::Page::Appearance \{\s*self\.open_host_entry\(cx\);\s*"
            r"\} else \{\s*self\.retire_host_entry\(cx\);",
        )
        self.assertNotIn("host_entry", shown[:shown.index("if page ==")])
        self.assertEqual(wiring.count("Service::global().begin("), 1)
        dispatch = wiring.index("fn dispatch_host_entry_read(")
        self.assertGreater(wiring.index("Service::global().begin("), dispatch)
        self.assertIn("self.host_entry.ready_read.take()", wiring)
        self.assertIn("Flight::Save(_, true)", editor)
        self.assertIn("fn read_again(", editor)
        self.assertNotIn("begin_host_settings_read", text("p15_settings_view.rs"))
        opening = wiring[wiring.index("pub(crate) fn open_host_entry("):wiring.index("pub(super) fn host_entry_current(")]
        self.assertNotIn("dispatch_host_entry_read(", opening)
        self.assertNotIn("Service::global().begin(", opening)

    def test_qa_and_painted_values_share_the_fenced_projection(self):
        source = text("p15_settings_view.rs")
        qa = text("p15_settings_view/qa.rs")
        root = text("qa_ax_root.rs")
        self.assertIn("let shown = publication::projected_display(", source)
        self.assertIn("let (target, shown) = self.host_settings_status();", qa)
        self.assertIn("json!(super::host_settings_texts(&shown))", qa)
        self.assertIn('("settings_host_line", settings_host_line)', root)
        self.assertIn('("settings_host_texts", settings_host_texts)', root)
        self.assertNotIn('qa_ax::report("settings_host_line"', source)
        self.assertNotIn('qa_ax::report("settings_host_texts"', source)

    def test_entry_sources_are_complete_guarded_and_cannot_dial(self):
        entry = [SRC / "p15_settings_view.rs"] + sorted((SRC / "p15_settings_view").rglob("*.rs"))
        production = [path for path in entry if not path.name.endswith("_tests.rs")]
        self.assertTrue(any(path.name == "worker.rs" for path in production), "worker positive control")
        tracked = subprocess.check_output(["git", "-C", str(ROOT), "ls-files", "--cached", "--others", "--exclude-standard"], text=True).splitlines()
        self.assertTrue(all(str(path.relative_to(ROOT)) in tracked for path in production))
        collector = text("host_settings/collector.rs")
        self.assertIn("herdr_ssh::exec_via(", collector, "collector positive control")
        found = subprocess.run(["git", "-C", str(ROOT), "grep", "-l", "herdr_ssh::exec_via(", "--", "crates/yebisu/src/host_settings/collector.rs"], text=True, capture_output=True)
        self.assertEqual(found.returncode, 0, "git grep positive control")
        calls = []
        for path in production:
            source = path.read_text(encoding="utf-8")
            for forbidden in ("DeviceKey", "load_or_create", "exec_ssh_stream", "run_ssh_command", "herdr_ssh::exec(", "herdr_ssh::exec_via("):
                self.assertNotIn(forbidden, source, str(path))
            if ".set_settings_file(" in source:
                calls.append(path.name)
        self.assertEqual(calls, ["worker.rs"])
        setter = text("hosts/settings_file.rs")
        self.assertIn("token.epoch != guard.epoch()?", setter)
        self.assertIn("!self.load_hosts()?", setter)
        commit = text("hosts/commit.rs")
        block = self.commit()
        self.assertLess(block.index("guard.retire()?;"), block.index("forget_settings_file_locked"))
        self.assertLess(block.index("forget_settings_file_locked"), block.index("self.write(&after)?;"))
        # The new host is pushed by `changed_hosts`, called after the retire.
        self.assertLess(block.index("forget_settings_file_locked"), block.index("changed_hosts("))
        self.assertIn("after.targets.push", commit[commit.index("fn changed_hosts("):])

    def test_fixture_target_gate_is_on_the_actual_mock_route(self):
        terminal = text("terminal_view.rs")
        mock = terminal[terminal.index('if std::env::var_os("YEBISU_BOARD_QA")'):]
        mock = mock[:mock.index("// Same P2 trust gate")]
        self.assertIn("entry_fixture_connect(", mock)
        source = text("p15_settings_view.rs")
        self.assertIn("SettingsFileFixtureTarget", source)
        self.assertIn("ENTRY_ALPHA | ENTRY_BETA", source)

    def test_device_guide_keeps_scope_and_key_rotation_deferral(self):
        guide = (ROOT / "docs/p15-host-file-entry.md").read_text(encoding="utf-8")
        for expected in ("non-pin-sharing", "Device in-flight", "UNVERIFIED", "DEFERRED", "decision-a5-defer.json", "SSM", "convergence"):
            self.assertIn(expected, guide)
        self.assertNotIn("replace the physical key now", guide.lower())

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
            calls = len(re.findall(r"herdr_ssh::exec(_via)?\(", path.read_text(encoding="utf-8")))
            self.assertEqual(calls, 1 if path.name == "collector.rs" else 0, path.name)


if __name__ == "__main__":
    unittest.main()
