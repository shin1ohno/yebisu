"""The repository files that define a mutation case's named test.

p12-mutations.py and layout-mutations.py select a case on a pull request when
the diff changes one of these files, so a change to the test that kills a
mutant runs that mutant (owner decision 2026-12-04, review B1 of PR #319).

A Rust test name `a::b::tests::c::name` is resolved the way rustc finds the
module files: from crates/yebisu/src/main.rs, each `mod x;` declaration, with
its `#[path = "..."]` attribute when it has one (native_menus_tests.rs,
shell/sidebar_tests/*.rs, qa_ax_peer_tests.rs). The files that define the test
are the ones from the first `tests` module down to the module that holds the
function: `palette::tests::input::name` gives palette/tests.rs (it declares
`mod input;`) and palette/tests/input.rs. A Python test
`python:scripts.ios.test_p12_oracle.Class.method` gives its module file,
scripts/ios/test_p12_oracle.py, by name.

Pure file reads, no build. A name that does not resolve raises SystemExit, so
a pull request that moves a test away from its case fails the changes job.
"""
from functools import cache
import os
from pathlib import Path
import re

CRATE = "crates/yebisu/src"
CRATE_ROOT = "main.rs"
# `mod x;` or `mod x {`, with an optional visibility, at the start of a line.
MOD = re.compile(r"^[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?mod[ \t]+(\w+)[ \t]*([;{])", re.M)
PATH = re.compile(r'#\[path\s*=\s*"([^"]+)"\]')


@cache
def _read(path):
    return Path(path).read_text()


def _declaration(text, name):
    """(path attribute or None, inline) of `mod NAME` in TEXT, or None when TEXT does not declare it."""
    for match in MOD.finditer(text):
        if match.group(1) != name:
            continue
        # The attributes are the lines right above the declaration that start with `#[`.
        lines = text[:match.start()].splitlines()
        attributes = []
        while lines and lines[-1].strip().startswith("#["):
            attributes.append(lines.pop())
        path = next((m.group(1) for line in attributes for m in [PATH.search(line)] if m), None)
        return path, match.group(2) == "{"
    return None


def _rust_files(root, test):
    segments = test.split("::")
    modules = segments[:-1]
    if "tests" not in modules:
        raise SystemExit(f"{test}: a Rust test name needs a `tests` module")
    crate = Path(root) / CRATE
    current = crate / CRATE_ROOT
    # The directory a plain `mod x;` in the current file resolves against: a
    # mod-rs file (main.rs, mod.rs, or a file loaded through #[path]) owns its
    # own directory; any other file x.rs owns x/.
    directory = crate
    inline = []
    chain = []
    for module in modules:
        declared = _declaration(_read(current), module)
        if declared is None:
            raise SystemExit(f"{test}: {current.relative_to(root)} declares no `mod {module}`")
        path, is_inline = declared
        if is_inline:
            inline.append(module)
            chain.append(current)
            continue
        if path is not None:
            target = current.parent.joinpath(*inline, path)
            directory = target.parent
        else:
            base = directory.joinpath(*inline)
            candidates = [base / f"{module}.rs", base / module / "mod.rs"]
            target = next((candidate for candidate in candidates if candidate.is_file()), None)
            if target is None:
                raise SystemExit(f"{test}: no file for `mod {module}` under {base.relative_to(root)}")
            directory = target.parent if target.name == "mod.rs" else target.with_suffix("")
        if not target.is_file():
            raise SystemExit(f"{test}: {target.relative_to(root)} does not exist")
        current, inline = target, []
        chain.append(current)
    if not re.search(rf"\bfn[ \t]+{re.escape(segments[-1])}\b", _read(current)):
        raise SystemExit(f"{test}: {current.relative_to(root)} defines no `fn {segments[-1]}`")
    first = modules.index("tests")
    files = []
    for path in chain[first:]:
        name = os.path.normpath(str(path.relative_to(root)))
        if name not in files:
            files.append(name)
    return files


def _python_files(test):
    """`python:a.b.test_x.Class.method` is defined in a/b/test_x.py: the module is everything before
    the TestCase class, the first part that starts with a capital letter."""
    parts = test.removeprefix("python:").split(".")
    end = next((index for index, part in enumerate(parts) if part[:1].isupper()), 0)
    if end == 0:
        raise SystemExit(f"{test}: a Python test name needs a module and a TestCase class")
    return ["/".join(parts[:end]) + ".py"]


@cache
def _resolved(root, test):
    if test.startswith("python:"):
        return tuple(_python_files(test))
    return tuple(_rust_files(root, test))


def defining_files(root, test):
    """The repository-relative files that define TEST, the test file itself last."""
    return list(_resolved(Path(root), test))
