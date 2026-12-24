"""p12-check.py hands P12QA its inputs; P12QA.swift and p12-oracle.py must agree on their names."""
import importlib.util
import json
from pathlib import Path
import re
import subprocess
import tempfile
import unittest
from unittest import mock

HERE = Path(__file__).parent


def load(name, filename):
    spec = importlib.util.spec_from_file_location(name, HERE / filename)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


check = load("p12_check", "p12-check.py")
oracle = load("p12_oracle", "p12-oracle.py")
SWIFT = (HERE / "p12-qa/Tests/P12QA.swift").read_text()


def code(text):
    """The lines that are not comments."""
    return "\n".join(line for line in text.splitlines() if line.strip() and not line.strip().startswith("//"))


def body(source, signature):
    """The brace-balanced body of the first function starting with signature."""
    start = source.index(signature)
    open_at = source.index("{", source.index(")", start))
    depth = 0
    for at in range(open_at, len(source)):
        depth += {"{": 1, "}": -1}.get(source[at], 0)
        if depth == 0:
            return source[open_at : at + 1]
    raise AssertionError("unbalanced function body: " + signature)


class P12CheckEnvTests(unittest.TestCase):
    def test_no_documents_and_no_fault_by_default(self):
        # S5: P12QA waits on qa.state, so the runner no longer gets the app's Documents directory.
        env = check.xctest_env()
        self.assertNotIn("TEST_RUNNER_P12_DOCUMENTS", env)
        self.assertNotIn("TEST_RUNNER_P12_QA_FAULT", env)

    def test_fault_reaches_the_runner_only_when_asked_for(self):
        env = check.xctest_env("drop-tap:remote")
        self.assertEqual(env["TEST_RUNNER_P12_QA_FAULT"], "drop-tap:remote")

    def test_swift_reads_the_names_the_prefix_strips_to(self):
        # xcodebuild strips TEST_RUNNER_, so the test reads the bare names.
        self.assertNotIn('environment["P12_DOCUMENTS"]', SWIFT)
        self.assertIn('environment["P12_QA_FAULT"]', SWIFT)
        self.assertNotIn('environment["TEST_RUNNER_', SWIFT)

    def test_the_menu_test_launches_through_the_no_pid_decision(self):
        """Issue #247: testInstalledTerminalMenu launches once through launchOnce, which takes XCTest's
        launch issues, repeats a no-pid launch only as LaunchIssue decides (qa.state read), and names
        the no-pid-no-state control's failure with p12-oracle.py's words."""
        source = code(SWIFT)
        test = body(source, "func testInstalledTerminalMenu(")
        self.assertIn("launchOnce()", test)
        self.assertNotIn("app.launch()", test)
        self.assertIn('if !faults.contains("no-pid-no-state:launch") { app.launchEnvironment["YEBISU_QA_AX"] = "1" }', test)
        once = body(source, "private func launchOnce(")
        self.assertIn("LaunchIssue.decide(issues: texts, notRunning: app.state == .notRunning, stateReadable: readable)", once)
        self.assertEqual(once.count('QAAx.resend(kind: "launch-retry"'), 1)
        self.assertEqual(once.count("launchTakingIssues()"), 2, "the launch and its one repeat")
        self.assertIn('"kind": "launch-retry", "case": "launch"', once)
        self.assertIn(oracle.EXPECTED_FAILURES["no-pid-no-state"], once)
        self.assertLess(once.index("if decision == .retryNoPidAppRunning {"), once.index("for issue in issues { record(issue) }"))

    def test_the_qa_layer_helper_is_built_into_the_p12_bundle(self):
        driver = (HERE / "p12-check.py").read_text()
        self.assertIn('shutil.copyfile(ROOT / "scripts/ios/smoke-qa/Tests/QAAx.swift", project / "Tests/QAAx.swift")', driver)
        self.assertLess(driver.index("QAAx.swift"), driver.index('run("xcodegen"'))
        self.assertNotIn("fifo_fence", driver.split("def main():")[1], "no live poll of the peer file")


class ResendCountTests(unittest.TestCase):
    """The UI test's resends match its event log; a whole run that run_test sent once more is not in that log."""
    DEVICE = 'QA-RESEND {"kind": "destination-retry", "id": "UDID"}\n'
    RUNNER = 'QA-RESEND {"kind": "runner-retry", "id": "UDID"}\n'
    PICK = 'QA-RESEND {"kind": "pick-retry", "id": "Copy"}\n'

    def modal(self, stdout, retries, export_error=None):
        self.recorded = []

        def record(name, output):
            self.recorded.append(name)
            return check.resend_budget.parse(output)
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)

            def run(label, command, **kwargs):
                if label == "attachments-modal":
                    if export_error:
                        raise export_error
                    export = Path(command[-1])
                    export.mkdir()
                    (export / "ui.json").write_text("[]")
                    (export / "manifest.json").write_text(json.dumps([{"attachments": [
                        {"suggestedHumanReadableName": "p12-ui-events", "exportedFileName": "ui.json"}]}]))
                return subprocess.CompletedProcess(command, 0, stdout, "")
            with mock.patch.object(check, "terminate"), \
                    mock.patch.object(check.resend_budget, "record", record), \
                    mock.patch.object(check.live_jsonl, "read_records", return_value=[]), \
                    mock.patch.object(check.oracle, "validate_modal", return_value={"retries": retries}):
                return check.modal_pass(run, "UDID", directory, directory, directory)

    def test_a_run_sent_once_more_can_pass_and_stays_in_the_verdict(self):
        self.assertEqual(self.modal(self.RUNNER, {})["resends"], 1)
        self.assertEqual(self.modal(self.DEVICE, {})["resends"], 1)
        self.assertEqual(self.modal(self.RUNNER + self.PICK, {"pick": ["Copy"]})["resends"], 2)

    def test_a_ui_resend_missing_from_the_log_still_fails(self):
        for stdout, retries in ((self.PICK, {}), (self.RUNNER + self.PICK, {}), (self.RUNNER, {"pick": ["Copy"]})):
            with self.subTest(stdout=stdout, retries=retries), self.assertRaisesRegex(ValueError, "modal QA-RESEND lines"):
                self.modal(stdout, retries)

    def test_the_resends_are_recorded_before_an_export_that_can_fail(self):
        with self.assertRaises(subprocess.CalledProcessError):
            self.modal(self.RUNNER, {}, export_error=subprocess.CalledProcessError(1, "xcresulttool"))
        self.assertEqual(self.recorded, ["p12-check-modal"])

    def test_the_main_run_is_held_to_the_same_rules(self):
        main = (HERE / "p12-check.py").read_text().split("def main():")[1]
        self.assertIn('\n    require_logged(resends, verdict["retries"], "main")\n', main)
        self.assertLess(main.index('resend_budget.record("p12-check", '), main.index('run("attachments", '))
        self.assertIn('run("xctest", ', main)

    def test_both_test_runs_go_through_run_test_and_other_commands_do_not(self):
        with tempfile.TemporaryDirectory() as tmp:
            sent = []

            def run_test(command, runner):
                sent.append(command)
                return runner()
            with mock.patch.object(check.sim_ready, "run_test", run_test), mock.patch.object(
                    check.subprocess, "run", lambda command, **kwargs: subprocess.CompletedProcess(command, 0, "out", "err")):
                run = check.command_runner(Path(tmp))
                for label in ("attachments", "xctest", "xctest-modal"):
                    run(label, [label])
            self.assertEqual(sent, [["xctest"], ["xctest-modal"]])
            self.assertEqual((Path(tmp) / "xctest-modal.stdout").read_text(), "out")
            self.assertEqual([step["label"] for step in json.loads((Path(tmp) / "steps.json").read_text())],
                             ["attachments", "xctest", "xctest-modal"])


class P12QASourceTests(unittest.TestCase):
    """P12QA.swift cannot run off a Mac; these pin the parts the oracle relies on."""

    def test_fixture_controls_are_the_oracle_steps_with_their_identifiers(self):
        table = re.search(r"fixtureControls: \[\(step: String, id: String\)\] = \[(.*?)\n    \]", SWIFT, re.S).group(1)
        pairs = re.findall(r'\("(\w+)", "(qa\.p12\.\w+)"\)', table)
        self.assertEqual([step for step, _ in pairs], ["remote", "rearm", "sidebar", "palette", "release", "host", "pane",
                                                       "boot", "focus", "current", "capability", "reset", "finish"])
        self.assertEqual({step for step, _ in pairs}, set(oracle.STEPS))
        self.assertTrue(all(identifier == "qa.p12." + step for step, identifier in pairs))
        ids = (HERE.parents[1] / "crates/yebisu/src/qa_ax_ids.rs").read_text()
        for _, identifier in pairs + [("empty", "qa.p12.empty")]:
            self.assertIn('= "%s";' % identifier, ids)

    def test_no_ocr_no_file_reads_and_no_fixed_window_point(self):
        swift = code(SWIFT)
        for gone in ("import Vision", "VNRecognizeTextRequest", "recognize(", "fixturePoints", "P12_DOCUMENTS",
                     "p0-smoke.jsonl", "Data(contentsOf:", "dy: 0.85", "menuRight"):
            with self.subTest(gone=gone):
                self.assertNotIn(gone, swift)
        self.assertIn('app.launchEnvironment["YEBISU_QA_AX"] = "1"', swift)

    def test_each_fixture_press_is_confirmed_by_qa_state(self):
        fixture = body(code(SWIFT), "private func fixture(")
        self.assertIn("qa.press(id, timeout: Self.receiptTimeout", fixture)
        self.assertIn("self.setupEnds($0, step) > ended", fixture)
        self.assertIn('$0.peerPastes.contains("p12-fence")', fixture)
        self.assertIn("qa.session.dropFirstPress.insert(id)", fixture)
        self.assertIn("qa.session.retries.dropFirst(retries)", fixture)
        idle = body(code(SWIFT), "private func idle(")
        self.assertIn("self.pending($0) == false", idle)
        self.assertIn("Missing fixture control/state: P12 Idle", idle)

    def test_presses_inside_a_hold_query_the_app_less(self):
        """S6 (S5 follow-up S6-1): the local and release presses of a hold use frames found before
        the hold and sparse qa.state reads, and the reads are recorded per hold."""
        swift = code(SWIFT)
        test = body(swift, "func testInstalledTerminalMenu(")
        # PR 84: the frames are read once, by locateFixtures, not right before the Remote case.
        self.assertNotIn("recordHeldFrames", swift)
        self.assertIn("heldFrames[control.id] = try qa.find(control.id", body(swift, "private func locateFixtures("))
        self.assertLess(test.index("try locateFixtures()"), test.index("try fixture(remote)"))
        self.assertIn("try fixture(local, held: true)", test)
        self.assertIn('try fixture("release", held: true)', test)
        self.assertIn('"kind": "hold-queries"', test)
        held = body(swift, "private func heldPress(")
        for gone in ("qa.press(", "qa.find(", "waitState("):
            self.assertNotIn(gone, held)
        self.assertIn("usleep(Self.heldReadInterval)", held)
        # Issue #142 stage 3: the verdict reads the settled state, before any resend.
        settled = held.index('qa.settledOrReason("after the held press on \\(id)", interval: Self.heldReadInterval)')
        self.assertLess(settled, held.index("PressVerdict.of(before: before, after: settled, id: id)"))
        self.assertLess(settled, held.index("qa.session.retries.append("))
        self.assertIn("case let .arrivedNotCounted(lastTouch):", held)
        self.assertIn("throw QAAxError.pressArrivedElsewhere(", held)
        self.assertIn("qa.session.dropFirstPress.remove(id)", held)
        self.assertIn("qa.session.retries.append(", held)
        self.assertIn("heldReadInterval: useconds_t = 250_000", swift)
        # Outside a hold every fixture still goes through QAAx.press.
        self.assertIn("qa.press(id, timeout: Self.receiptTimeout", body(swift, "private func fixture("))

    def test_held_receipt_budget_excludes_synchronous_tap_and_checks_first_read(self):
        # Run 44704476837 spent more than two receipt windows in the first tap,
        # which skipped both confirmation loops even though the controls ran.
        held = body(code(SWIFT), "private func heldPress(")
        tap = held.index(".tap()")
        window = held.index("let receiptStarted = ProcessInfo.processInfo.systemUptime")
        read = held.index("qa.read()")
        deadline = held.index("ProcessInfo.processInfo.systemUptime - receiptStarted >= Self.receiptTimeout")
        self.assertLess(tap, window)
        self.assertLess(window, read)
        self.assertLess(read, deadline)
        self.assertLess(deadline, held.index("usleep(Self.heldReadInterval)"))

    def test_menu_waits_for_an_actionable_springboard_button_before_picking(self):
        swift = code(SWIFT)
        choose = body(swift, "private func choose(")
        opened = choose.index("target.tap()")
        self.assertIn("waitForEnabledMenuItem(item)", choose)
        ready = choose.index("waitForEnabledMenuItem(item)")
        hittable = choose.index("available && !item.frame.isEmpty && item.isHittable")
        self.assertNotIn("sleep(", choose[opened:choose.index("if observeOnly {")])
        self.assertLess(opened, ready)
        self.assertLess(ready, hittable)
        self.assertLess(hittable, choose.index("XCTAssertTrue(hittable,"))
        self.assertLess(choose.index("XCTAssertTrue(hittable,"), choose.index("item.tap()"))
        availability = body(swift, "private func waitForEnabledMenuItem(")
        self.assertLess(availability.index("if item.exists && item.isEnabled"), availability.index("XCTWaiter().wait("))
        self.assertIn("exists == true AND enabled == true", availability)
        self.assertNotIn("hittable ==", availability)
        hierarchy = body(swift, "private func springboardHierarchy(")
        self.assertIn("springboard.debugDescription", hierarchy)
        self.assertNotIn("app.debugDescription", hierarchy)

    def test_menu_bar_waits_for_a_valid_press_position_outside_a_predicate_waiter(self):
        swift = code(SWIFT)
        choose = body(swift, "private func choose(")
        reveal = body(swift, "private func revealMenuBar(")
        position = body(swift, "private func waitForMenuBarPressPosition(")
        self.assertIn('owner.statusBars.containing(.button, identifier: "yebisu")', choose)
        self.assertIn("guard let pressPosition = revealMenuBar(applicationMenu, in: menuBar, caseName: caseName)", choose)
        self.assertIn("if pressPosition.useButton", choose)
        self.assertIn("target = applicationMenu.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))", choose)
        self.assertIn("pressPosition.point.x - appOrigin.x, dy: pressPosition.point.y - appOrigin.y", choose)
        self.assertIn("target = app.coordinate(withNormalizedOffset: .zero).withOffset(offset)", choose)
        self.assertIn("let screen = springboard.frame", reveal)
        self.assertIn("let position = waitForMenuBarPressPosition(applicationMenu, in: bar, on: screen)", reveal)
        self.assertLess(position.index("if button.exists"), position.index("let reported = button.frame"))
        self.assertLess(position.index("Self.menuBarButtonFrame(reported, in: bar.frame, on: screen)"),
                        position.index("return (CGPoint(x: frame.midX, y: frame.midY), reported, frame == reported)"))
        self.assertNotIn("isHittable", position)
        self.assertNotIn("XCTWaiter", position + reveal)
        self.assertNotIn("applicationMenu.tap()", choose)

    def test_runner_includes_the_executable_menu_bar_geometry_tests(self):
        driver = (HERE / "p12-check.py").read_text()
        self.assertIn('"-only-testing:P12Oracle/P12MenuBarGeometryTests"', driver)
        self.assertIn('"-only-testing:P12Oracle/P12RevealGestureTests"', driver)

    def test_pick_and_dismiss_are_touches_again(self):
        """Issue #142 stage 3 (Owner decision 4): no XCTest pointer in P12; the pick and both
        dismisses are taps, as before PR 100 (4fe28c1^)."""
        swift = code(SWIFT)
        self.assertEqual(re.findall(r"hover\(\)|\.click\(\)", SWIFT), [], "grep -nE 'hover\\(\\)|\\.click\\(\\)' must return nothing")
        self.assertNotIn("supportsPointerInteraction", SWIFT)
        self.assertNotIn("waitForMenuItemAfterHover", SWIFT)
        self.assertNotIn("pointer-ready", SWIFT)
        choose = body(swift, "private func choose(")
        self.assertIn("item.tap()", choose)
        self.assertIn("try dismissPoint(clearOf: item, caseName: caseName).tap()", choose)
        self.assertIn("point.tap()", choose)
        self.assertIn("target.tap()", choose)
        self.assertIn("let tapped = enabled && item.isHittable", choose)
        self.assertIn('XCTAssertTrue(present, "Native menu disappeared; this is not refusal evidence")', choose)
        self.assertIn("withOffset(point).tap()", body(swift, "private func heldPress("))

    def test_a_pick_is_resent_once_only_when_receipts_prove_it_lost(self):
        """Decision table row 2 (A1): the menu still open 5 s after the pick; the settled state decides."""
        choose = body(code(SWIFT), "private func choose(")
        still_open = choose.index("if !closed && tapped {")
        settled = choose.index('qa.settledOrReason("OS menu still open after the pick', still_open)
        decide = choose.index("MenuInputDecision.pick(itemEnabled: item.exists && item.isEnabled, before: baseline, after: after)", settled)
        retry = choose.index('"kind": "pick-retry"', decide)
        again = choose.index("try sendPick(2)", retry)
        self.assertLess(choose.index("var closed = waitMenuClosed(item)"), still_open)
        self.assertLess(again, choose.index('failure = "pick lost twice in case', again))
        self.assertIn('failure = "OS menu still open 5 s after the pick tap in case \\(caseName), not tapped again: " + why', choose)
        self.assertEqual(choose.count('"kind": "pick-retry"'), 1)
        self.assertEqual(choose.count("try sendPick("), 2)
        self.assertIn("XCTAssertTrue(closed && failure.isEmpty,", choose)
        # The baseline is read before the swipe, so no app query runs while the menu is open.
        self.assertIn("swipeBaseline = qa.read()", body(code(SWIFT), "private func revealMenuBar("))
        self.assertIn("let baseline = swipeBaseline", choose)

    def test_an_open_tap_is_resent_once_only_when_receipts_prove_it_lost(self):
        """Decision table row 5 (M): the menu item never appeared after the open tap."""
        choose = body(code(SWIFT), "private func choose(")
        missing = choose.index("if !available && !item.exists {")
        decide = choose.index("MenuInputDecision.open(before: baseline, after: after)", missing)
        self.assertLess(choose.index('qa.settledOrReason("after the open tap', missing), decide)
        retry = choose.index('"kind": "open-retry"', decide)
        self.assertLess(retry, choose.index("target.tap()", retry))
        self.assertEqual(choose.count('"kind": "open-retry"'), 1)
        self.assertIn('XCTFail("Native command availability wait expired:', choose)
        self.assertLess(choose.index('openNote = "; not tapped again: " + why'), choose.index('XCTFail("Native command availability wait expired:'))

    def test_the_menu_faults_are_spent_once_and_named(self):
        choose = body(code(SWIFT), "private func choose(")
        for fault in ("drop-open:", "drop-pick:", "drop-pick-twice:", "offset-pick:"):
            with self.subTest(fault=fault):
                self.assertIn(f'faults.remove("{fault}" + caseName) != nil', choose)
                self.assertTrue(oracle.valid_fault(fault + "sidebar"))

    def test_menu_bar_presence_is_checked_before_its_frame(self):
        """Class B2: no StatusBar used to fail at bar.frame with 'Failed to get matching snapshot'."""
        position = body(code(SWIFT), "private func waitForMenuBarPressPosition(")
        self.assertLess(position.index("guard bar.exists else {"), position.index("bar.frame"))
        guard = position[position.index("guard bar.exists else {"):position.index("if button.exists")]
        self.assertIn("return nil", guard)
        self.assertIn("continue", guard)
        reveal = body(code(SWIFT), "private func revealMenuBar(")
        self.assertIn("app touches during the swipe: began=", reveal)
        self.assertIn("+ swipeTouches)", body(code(SWIFT), "private func choose("))

    def test_a_press_whose_touch_arrived_is_never_sent_again(self):
        """Issue #142 stage 3 (class F2): QAAx.press decides on the settled state; a touch that reached the
        app is waited for once more and then fails with last_touch, never pressed again."""
        qaax = code((HERE / "smoke-qa/Tests/QAAx.swift").read_text())
        press = body(qaax, "func press(")
        settled = press.index('settledOrReason("after the press on \\(id)")')
        self.assertLess(settled, press.index("PressVerdict.of(before: before, after: after, id: id)"))
        arrived = press[press.index("case let .arrivedNotCounted(lastTouch):"):press.index("case .lostProven, .cancelled:")]
        self.assertIn("throw QAAxError.pressArrivedElsewhere(", arrived)
        self.assertNotIn("break", arrived)
        self.assertNotIn(".tap()", arrived)
        unproven = press[press.index("case let .unproven(reason):"):press.index("case let .arrivedNotCounted(lastTouch):")]
        self.assertIn("throw QAAxError.pressNotDelivered(", unproven)
        self.assertLess(press.index("case .lostProven, .cancelled:"), press.index('session.retries.append("\\(id): \\(reason)")'))

    def test_failure_text_says_tap_not_click(self):
        self.assertNotIn("click of '", SWIFT)
        self.assertNotIn("the click was lost", SWIFT)
        self.assertIn("the tap was lost", SWIFT)
        messages = re.findall(r'(?:require|ValueError)\([^\n]*?f?"([^"]*)"', (HERE / "p12-oracle.py").read_text())
        self.assertTrue(messages)
        self.assertEqual([m for m in messages if "click" in m], [])

    def test_stale_cases_wait_for_mutation_before_opening_the_menu(self):
        swift = code(SWIFT)
        test = body(swift, "func testInstalledTerminalMenu(")
        stale_cases = test.index('for step in ["host", "pane", "boot", "focus", "capability"]')
        setup = test.index("try fixture(step)", stale_cases)
        wait = test.index('try qa.waitState("P12 \\(step) changed', setup)
        mutation = test.index('self.p12(state)?["mutated"] as? Bool == true', wait)
        pick = test.index('try choose("Split Right", caseName: step, negative: true)', mutation)
        self.assertNotIn('if step == "focus"', test[setup:pick])
        self.assertLess(pick, test.index('try fixture("current")', pick))
        choose = body(swift, "private func choose(")
        self.assertNotIn("sleep(7)", choose)

    def test_the_app_marks_each_fixture_and_counts_its_setup_end(self):
        rust = (HERE.parents[1] / "crates/yebisu/src/native_menus_qa.rs").read_text()
        table = re.search(r"const FIXTURES: \[\(&str, &str\); 13\] = \[(.*?)\];", rust, re.S).group(1)
        rows = re.findall(r'\("P12 (\w+)", "(\w+)"\)', table)
        self.assertEqual([step for _, step in rows], re.findall(r'\("(\w+)", "qa\.p12\.\w+"\)', SWIFT.split("private static let modalControls")[0]),
                         "the panel order is the test's order")
        self.assertTrue(all(label.lower() == step for label, step in rows))
        for _, step in rows:
            with self.subTest(step=step):
                self.assertIn('"%s" => crate::qa_ax::mark(ids::P12_%s, label),' % (step, step.upper()), rust)
        self.assertIn(".children(fixture_mark(case, label))", rust)
        self.assertIn("crate::qa_ax::mark(crate::qa_ax::ids::P12_EMPTY, EMPTY)", rust)
        # p12.setup counts exactly the p12-setup-end records, right after the record is written.
        end = rust.index('"kind":"p12-setup-end"')
        self.assertLess(end, rust.index("*self.p12_qa.setup_ends.entry(case).or_default() += 1;"))
        self.assertEqual(rust.count("setup_ends.entry("), 1)
        self.assertIn('crate::qa_ax::report("p12"', rust)
        self.assertIn('"pending":pending', rust)
        self.assertIn('if pending { "P12 Pending" } else { "P12 Idle" }', rust)

    def test_the_peer_reports_only_the_fence_to_qa_state(self):
        peer = (HERE.parents[1] / "crates/yebisu/src/mock_peer.rs").read_text()
        branch = peer[peer.index("if p12_observing() {"):peer.index('return record_peer(')]
        self.assertIn("crate::qa_ax::peer::input(", branch)
        self.assertIn('ClientPaneInputEvent::Paste(text) if text == "p12-fence" => Some(text.as_str())', branch)

    def test_a_touch_reaches_gpui_before_the_first_fixture_press(self):
        swift = code(SWIFT)
        test = body(swift, "func testInstalledTerminalMenu(")
        self.assertLess(test.index("try touchReady()"), test.index("try fixture(remote)"))
        ready = body(swift, "private func touchReady(")
        self.assertIn("$0.presses(Self.emptySpace) > before.presses(Self.emptySpace)", ready)
        self.assertIn('"kind": "touch-ready", "ready": true', ready)
        self.assertIn("XCTFail(", ready)
        self.assertIn("touchReadyPresses = 8", swift)

    def test_the_dismiss_point_is_the_empty_strip_found_by_identifier(self):
        point = body(code(SWIFT), "private func dismissPoint(")
        self.assertIn("qa.find(Self.emptySpace", point)
        self.assertIn("empty.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))", point)
        self.assertIn("XCTAssertTrue(clear,", point)
        self.assertIn('emptySpace = "qa.p12.empty"', SWIFT)

    def test_the_reveal_and_receipt_waits_are_not_shortened(self):
        self.assertIn("revealTimeout: TimeInterval = 10", SWIFT)
        self.assertIn("receiptTimeout: TimeInterval = 5", SWIFT)

    def test_a_reveal_is_repeated_once_and_the_assertion_after_it_is_kept(self):
        reveal = body(code(SWIFT), "private func revealMenuBar(")
        choose = body(code(SWIFT), "private func choose(")
        self.assertIn("if position != nil || attempt == 2", reveal)
        self.assertIn('XCTFail("OS menu bar not revealed (class B)', choose)
        self.assertEqual(reveal.count('"kind": "reveal-retry"'), 1)
        self.assertEqual(reveal.count('"kind": "reveal-result"'), 1)

    def test_a_fixture_tap_is_repeated_once_and_must_then_be_received(self):
        self.assertEqual(SWIFT.count('"kind": "fixture-retry"'), 1)
        self.assertIn("XCTAssertTrue(received,", SWIFT)
        # QAAx.press presses once more only when the first press reached nothing, and logs why.
        qaax = (HERE / "smoke-qa/Tests/QAAx.swift").read_text()
        self.assertIn("for attempt in 1...2 {", qaax)
        self.assertIn('session.retries.append("\\(id): \\(reason)")', qaax)
        self.assertIn("session.dropFirstPress.remove(id) != nil", qaax)

    def test_events_survive_a_failed_assertion(self):
        # A failed assertion skips `defer`; the events are attached in tearDown.
        self.assertIn("override func tearDown()", SWIFT)
        self.assertNotIn("defer {", SWIFT)

    def test_a_full_screen_window_is_dragged_out_of_full_screen_before_the_fixtures(self):
        """yebisu#242: a window that fills its screen hides the status bar, whose app name the iPadOS 27
        reveal taps; P12 drags the window down by touch, as a user would, before any frame is kept."""
        swift = code(SWIFT)
        for test in ("func testInstalledTerminalMenu(", "func testRenameMenus("):
            with self.subTest(test=test):
                method = body(swift, test)
                self.assertLess(method.index("try windowForTheMenuBar()"), method.index("try locateFixtures()"))
        window = body(swift, "private func windowForTheMenuBar(")
        self.assertIn("guard revealGesture == .appNameTap else { return }", window)
        self.assertIn("guard Self.needsWindow(gesture: revealGesture, fillsScreen: fills, nameShown: shown) else {", window)
        self.assertLess(window.index("Self.needsWindow("), window.index(".press(forDuration: 0.2, thenDragTo:"))
        self.assertIn("withVelocity: .slow, thenHoldForDuration: 0.5)", window)
        self.assertEqual(window.count('"kind": "window-mode"'), 1)
        self.assertIn("(class W)", window)
        self.assertIn("throw NSError(", window)
        self.assertNotIn("hover", window)
        needs = body(swift, "static func needsWindow(")
        self.assertIn("gesture == .appNameTap && fillsScreen && !nameShown", needs)

    def test_a_drag_that_left_the_window_filling_the_screen_is_done_again(self):
        """yebisu#242 main run 45907938365: one drag sprang back to full screen. The drag is repeated
        while the window still fills the screen with no app name, at most windowDragAttempts times."""
        swift = code(SWIFT)
        window = body(swift, "private func windowForTheMenuBar(")
        loop = window.index("for attempt in 1...Self.windowDragAttempts {")
        self.assertLess(loop, window.index(".press(forDuration: 0.2, thenDragTo:"))
        self.assertLess(window.index("named = name.waitForExistence(timeout: Self.revealTimeout)"),
                        window.index("guard Self.dragsAgain(attempt: attempt, fillsScreen: fillsAfter, nameShown: named) else { break }"))
        self.assertIn('let short = attempt == 1 && faults.remove("short-drag") != nil', window)
        self.assertIn('record["drags"] = drags', window)
        self.assertLess(window.index('record["drags"] = drags'), window.index("guard named else {"))
        self.assertIn("static let windowDragAttempts = 3", swift)
        again = body(swift, "static func dragsAgain(")
        self.assertIn("attempt < windowDragAttempts && fillsScreen && !nameShown", again)

    def test_the_rename_cancel_tap_lands_left_of_the_p12_panel(self):
        """yebisu#242: in the dragged 899 pt window the fixed (0.7, 0.15) point of the app element (whose
        frame stays the screen's) fell above the window, so S9-tab's field never closed. The point is
        found before any field opens, from the window's frame and the P12 panel's empty strip."""
        method = body(code(SWIFT), "func testRenameMenus(")
        found = method.index("let strip = try qa.find(Self.emptySpace, timeout: 10).frame")
        self.assertLess(method.index("try touchReady()"), found)
        self.assertLess(found, method.index("for (step, menu, title) in"))
        self.assertIn("let window = app.windows.firstMatch.frame", method)
        self.assertIn("CGVector(dx: strip.minX - 80 - origin.x, dy: window.minY + window.height * 0.15 - origin.y)", method)
        self.assertIn("app.coordinate(withNormalizedOffset: .zero).withOffset(cancel).tap()", method)
        self.assertNotIn("CGVector(dx: 0.7, dy: 0.15)", method)

    def test_the_p12_fixture_sends_no_zoom_of_its_own(self):
        """yebisu#242: in the dragged window the column is narrower than a split needs, and L2c would
        send pane.zoom; P12's peer holds the first requests for its cases and the oracle allows only
        the two pane.split requests, so the fixture skips the automatic zoom (Simulator only)."""
        rust = code((HERE.parents[1] / "crates/yebisu/src/shell/single_pane.rs").read_text())
        guard = rust.index('std::env::var_os("YEBISU_P12_QA").is_some()')
        self.assertLess(rust.index("if self.auto_zoom_would_discard_input() {"), guard)
        self.assertLess(guard, rust.index("let Some(request) = herdr1_zoom_request("))
        self.assertIn('if cfg!(all(target_os = "ios", target_abi = "sim"))', rust[guard - 120:guard])

    def test_the_modal_test_ends_with_the_fifo_fence_before_the_app_stops(self):
        """Review F2: testModalMenus presses Finish (the same fence step as the main pass, which waits until
        the fence reached the peer in qa.state) before its final screenshot, so a request or input still in
        flight reaches the peer file before p12-check.py stops the app."""
        method = body(SWIFT, "func testModalMenus()")
        self.assertLess(method.index("for (modal, open, after) in"), method.index('try fixture("finish")'))
        self.assertLess(method.index('try fixture("finish")'), method.index('screenshot("p12-modal-finished")'))
        self.assertIn('("finish", "qa.p12.finish")', SWIFT[SWIFT.index("modalControls"):])
        rust = code((HERE.parents[1] / "crates/yebisu/src/native_menus_qa.rs").read_text())
        self.assertIn('("P12 Find Closed", "modal-find-after"),\n    ("P12 Finish", "finish"),\n];', rust)

    def test_the_final_verdict_counts_the_modal_pass_resends_and_retries(self):
        """Review F5: modal_pass returns its resends, checks them against its logged retries and the
        verdict's resends is the main and the modal pass together."""
        source = code((HERE / "p12-check.py").read_text())
        modal = source[source.index("def modal_pass("):source.index("def main(")]
        self.assertIn('resends = resend_budget.record("p12-check-modal", tested.stdout)', modal)
        self.assertIn('detail["retries"]', modal)
        self.assertIn('"resends": len(resends)', modal)
        self.assertIn("resends=len(resends) + modal_resends", source)
        self.assertIn("modal_resends=modal_resends", source)


if __name__ == "__main__":
    unittest.main()
