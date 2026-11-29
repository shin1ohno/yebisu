import importlib.util
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

path = Path(__file__).resolve().parents[1] / "offline-doc-mutations.py"
spec = importlib.util.spec_from_file_location("offline_doc_mutations", path)
module = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = module
spec.loader.exec_module(module)


def result(output, code=1):
    return subprocess.CompletedProcess([], code, stdout=output)


class MutationRunnerTests(unittest.TestCase):
    def test_anchor_must_occur_once(self):
        for text in ("missing", "anchor anchor"):
            with self.assertRaises(ValueError): module.checked_replacement(text, "anchor", "mutant")
        self.assertEqual(module.checked_replacement("one anchor", "anchor", "mutant"), "one mutant")

    def test_zero_tests_and_compiler_errors_do_not_kill_mutants(self):
        for output in ("running 0 tests\ntest result: ok", "error: could not compile yebisu"):
            with self.assertRaises(ValueError): module.verdict(result(output), "named", "test.rs", True)

    def test_named_assertion_failure_is_a_kill(self):
        output = "running 1 test\ntest module::named ... FAILED\nthread 'named' panicked at test.rs:4:2:\nassertion failed"
        module.verdict(result(output), "named", "test.rs", True)
        with self.assertRaises(ValueError): module.verdict(result(output), "named", "other.rs", True)

    def test_restores_after_timeout_or_subprocess_failure(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "source.rs"
            source.write_text("anchor")
            case = module.Case("example", "source.rs", "anchor", "changed", "named", "test.rs")
            for error in (subprocess.TimeoutExpired("cargo", 1), RuntimeError("failure")):
                def fail(_): raise error
                with self.assertRaises(type(error)): module.run_case(case, fail, root)
                self.assertEqual(source.read_text(), "anchor")

    def test_timeout_terminates_the_spawned_process_tree(self):
        code = "import subprocess,sys,time; child=subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(30)']); print(child.pid, flush=True); time.sleep(30)"
        with self.assertRaises(subprocess.TimeoutExpired) as caught:
            module.run_bounded([sys.executable, "-c", code], timeout=2)
        output = caught.exception.output
        if isinstance(output, bytes):
            output = output.decode()
        child = int(output.strip().splitlines()[0])
        stat = Path(f"/proc/{child}/stat")
        try:
            state = stat.read_text().split()[2]
        except FileNotFoundError:
            return
        self.assertEqual(state, "Z", "descendant is still running")

    def test_successful_mutant_is_restored(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "source.rs"
            source.write_text("anchor")
            case = module.Case("example", "source.rs", "anchor", "changed", "named", "test.rs")
            def killed(_):
                self.assertEqual(source.read_text(), "changed")
                return result("running 1 test\ntest module::named ... FAILED\nthread 'named' panicked at test.rs:1:2:\nassertion failed")
            module.run_case(case, killed, root)
            self.assertEqual(source.read_text(), "anchor")


if __name__ == "__main__": unittest.main()
