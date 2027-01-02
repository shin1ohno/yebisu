"""Static guards for QAIdleGuard.swift (class C-anim): it is installed wherever SmokeQA's or P12's tests drive
the app (P13 generates a project of its own without it, and CI does not run it), and it bounds one wait only.
Swift cannot be compiled on the Linux CI host, so this reads the files as text."""
from pathlib import Path
import re
import unittest

HERE = Path(__file__).parent
TESTS = HERE / "smoke-qa/Tests"
GUARD = (TESTS / "QAIdleGuard.swift").read_text()
INSTALL = "    override class func setUp() {\n        super.setUp()\n        _ = QAIdleGuard.missing\n    }\n"


def test_classes(source):
    """The names of the XCTestCase subclasses a Swift file declares."""
    return re.findall(r"^(?:final )?class (\w+): XCTestCase \{", source, re.M)


def unguarded(files):
    """The test classes of `files` ({name: source}) that can drive the app, there or in an extension, without the guard."""
    drives = {name for source in files.values() if "XCUIApplication(" in source
              for name in test_classes(source) + re.findall(r"^extension (\w+) \{", source, re.M)}
    return [name for source in files.values() for name in test_classes(source) if name in drives and INSTALL not in source]


def code(source):
    """The Swift lines without indentation, blank lines and comment lines."""
    return [line.strip() for line in source.splitlines() if line.strip() and not line.strip().startswith("//")]


# What replaces XCTest's wait, line by line: any edit must be made here too, with a hosted run of the guard.
BOUNDED = """
let bounded: @convention(block) (NSObject, Bool, Bool, Bool) -> Void = { process, animations, activity, preEvent in
let id = pid(process, processID)
guard animations, !launched.insert(id).inserted else {
return original(process, wait, animations, activity, preEvent)
}
let before = timeout()
var started = Date()
original(process, wait, false, activity, preEvent)
if Date().timeIntervalSince(started) >= before { return }
let limit = stuck.contains(id) ? stuckLimit : firstLimit
setTimeout(limit)
started = Date()
original(process, wait, true, false, preEvent)
let waited = Date().timeIntervalSince(started)
setTimeout(before)
if waited < limit || stuck.contains(id) { return }
let late = animationsFinished(process, finished)
if !late { stuck.insert(id) }
print(String(format: "QA-IDLE-%@ {\\"pid\\": %d, \\"pre_event\\": %@, \\"waited\\": %.1f}",
late ? "LATE" : "STUCK", id, preEvent ? "true" : "false", waited))
}
let replacement = imp_implementationWithBlock(bounded)
method_setImplementation(waitMethod, replacement)
return method_getImplementation(waitMethod) == replacement ? nil : "\\(wait) was not replaced"
""".strip().splitlines()


def bounds_the_wait(source):
    """Whether `source` holds BOUNDED as its only replacement of the wait."""
    lines = code(source)
    return any(lines[at:at + len(BOUNDED)] == BOUNDED for at in range(len(lines))) and source.count("method_setImplementation(") == 1


class IdleGuardTests(unittest.TestCase):
    def files(self):
        return {path.name: path.read_text() for folder in (TESTS, HERE / "p12-qa/Tests") for path in folder.glob("*.swift")}

    def test_every_class_that_drives_the_app_installs_the_guard(self):
        files = self.files()
        self.assertEqual({name for source in files.values() if INSTALL in source for name in test_classes(source)},
                         {"SmokeQA", "EditMenuQA", "EditMenuTargetsQA", "QAAxSelfTest", "P12QA", "DeckQA"})
        self.assertEqual(unguarded(files), [])
        for name in ("P12QA.swift", "EditMenuQA.swift", "SmokeQA.swift"):
            with self.subTest(removed_from=name):
                self.assertEqual(unguarded({**files, name: files[name].replace(INSTALL, "")}), [name.removesuffix(".swift")])

    def test_the_hosted_logic_tests_fail_without_the_guard(self):
        self.assertIn("XCTAssertNil(QAIdleGuard.missing)", (TESTS / "QAAxLogicTests.swift").read_text())
        self.assertIn('"-only-testing:SmokeOracle/QAAxLogicTests"', (HERE / "p9-check.py").read_text())

    def test_both_p12_drivers_build_the_guard_into_the_copied_project(self):
        p12 = (HERE / "p12-check.py").read_text()
        copied = 'shutil.copyfile(ROOT / "scripts/ios/smoke-qa/Tests/QAIdleGuard.swift", project / "Tests/QAIdleGuard.swift")'
        self.assertLess(p12.index(copied), p12.index('run("xcodegen"'))
        self.assertIn("for helper in ('QAAx.swift', 'QAIdleGuard.swift'):", (HERE / "rename-check.py").read_text())

    def test_only_the_animation_wait_is_bounded_and_never_dropped(self):
        limits = {name: float(value) for name, value in re.findall(r"static let (\w+Limit): TimeInterval = ([\d.]+)", GUARD)}
        self.assertEqual(set(limits), {"firstLimit", "stuckLimit"})
        self.assertGreater(limits["stuckLimit"], 2.09, "the longest healthy event wait")
        self.assertGreater(limits["firstLimit"], limits["stuckLimit"])
        self.assertLess(limits["firstLimit"], 60, "shorter than XCTest's own limit, never longer")
        self.assertTrue(bounds_the_wait(GUARD))
        for line, other in (("let before = timeout()", "if stuck.contains(id) { return }\n let before = timeout()"),
                            ("? stuckLimit : firstLimit", "? firstLimit : stuckLimit"),
                            ("guard animations, !launched.insert(id).inserted", "guard animations"),
                            ("let late = animations", "let late = !animations"),
                            ("            setTimeout(before)", "            // setTimeout(before)"),
                            ("        method_setImplementation(", "        // method_setImplementation(")):
            with self.subTest(mutation=other):
                self.assertEqual(GUARD.count(line), 1)
                self.assertFalse(bounds_the_wait(GUARD.replace(line, other)))


if __name__ == "__main__":
    unittest.main()
