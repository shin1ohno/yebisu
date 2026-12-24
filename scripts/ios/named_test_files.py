"""The repository files that define a mutation case's named test, and the
shared test helper files that test uses.

p12-mutations.py and layout-mutations.py select a case on a pull request when
the diff changes one of these files, so a change to the test that kills a
mutant runs that mutant (owner decision 2026-12-04, review B1 of PR #319), and
so does a change to a test helper that test calls (review M1 of PR #319:
palette/tests/support.rs, settings_pages/tests/support.rs,
hosts/test_support.rs).

A Rust test name `a::b::tests::c::name` is resolved the way rustc finds the
module files: from crates/yebisu/src/main.rs, each `mod x;` declaration, with
its `#[path = "..."]` attribute when it has one (native_menus_tests.rs,
shell/sidebar_tests/*.rs, qa_ax_peer_tests.rs). The files that define the test
are the ones from the first test module (`tests`, or a name ending in `_tests`
such as `hold_tests`) down to the module that holds the function:
`palette::tests::input::name` gives palette/tests.rs (it declares `mod input;`)
and palette/tests/input.rs, and `input::hold_tests::name` gives
input_hold_tests.rs (input.rs declares it with `#[path]`). A Python test
`python:scripts.ios.test_p12_oracle.Class.method` gives its module file,
scripts/ios/test_p12_oracle.py, by name.

The helper files of a Rust test: every path its defining files write, in a
`use` tree or in an expression (`super::support::connected(cx, core)`,
`crate::hosts::test_support::named_setup()`), is followed through the same
`mod` declarations to the deepest module it names. When that module builds
for the named tests and otherwise at most for a Simulator build, its file is a
helper, and the helper's own paths are followed the same way: a cfg on it or
on a module above it holds only for tests or the Simulator (`#[cfg(test)]`,
`#[cfg(all(test, ..))]`, `#[cfg(any(test, all(target_os = "ios", target_abi =
"sim")))]` as on mock_peer.rs, core_mock.rs and find/peer.rs), and every cfg
on the way holds for `cargo test` on the Linux runner. A whole file counts: a
path in any function of a defining file is followed. Production modules, and
modules that also build for a device or release build (`#[cfg(any(test,
target_os = "ios"))]`), are not helpers. A Python test has no helper files.

Pure file reads, no build. A name that does not resolve, or a path that names
a module without a file, raises SystemExit, so a pull request that moves a test
or a helper away from its case fails the changes job.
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
CFG = re.compile(r"#\[cfg\s*\((.*)\)\s*\]", re.S)
# The cfg atoms that hold for `cargo test` on the Linux runner, spaces removed.
CARGO_TEST = {"test", "unix", 'target_os="linux"', 'target_family="unix"', 'target_vendor="unknown"',
              "debug_assertions"}
# A `use` declaration, in code with comments and literals blanked.
USE = re.compile(r"\buse\s+([^;]*);")
# A path of two or more segments: `super::support::connected`, `crate::hosts::test_support`, `$crate::x`.
PATH_EXPRESSION = re.compile(r"(?<![\w:$])\$?[A-Za-z_]\w*(?:\s*::\s*[A-Za-z_]\w*)+")
# The start of a comment, a raw string, a string or a character literal (or a lifetime).
TOKEN = re.compile(r'//|/\*|(?<!\w)b?r(?P<hashes>#*)"|"|\'')
CHAR = re.compile(r"'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]{1,6}\}|.)|[^\\'\n])'")


@cache
def _read(path):
    return Path(path).read_text()


def _split(text):
    """The comma-separated terms of TEXT at bracket depth 0."""
    terms, depth, start = [], 0, 0
    for index, char in enumerate(text):
        if char in "([{":
            depth += 1
        elif char in ")]}":
            depth -= 1
        elif char == "," and depth == 0:
            terms.append(text[start:index])
            start = index + 1
    terms.append(text[start:])
    return [term.strip() for term in terms if term.strip()]


def _test_or_simulator(predicate):
    """Whether a cfg predicate holds only for `cargo test` or a Simulator build, never for a device or
    release build: `test`, `target_abi = "sim"`, an `all(..)` with such a term, or an `any(..)` whose
    every term is one. Anything else, such as `any(test, target_os = "ios")`, is not."""
    predicate = predicate.strip()
    if predicate == "test" or re.fullmatch(r'target_abi\s*=\s*"sim"', predicate):
        return True
    match = re.fullmatch(r"(all|any)\s*\((.*)\)", predicate, re.S)
    if match is None:
        return False
    terms = [_test_or_simulator(term) for term in _split(match.group(2))]
    return any(terms) if match.group(1) == "all" else bool(terms) and all(terms)


def _in_cargo_test(predicate):
    """Whether a cfg predicate holds for the named tests' `cargo test -p yebisu` on the Linux runner:
    test, unix and target_os = "linux" hold; another target, a Simulator ABI and every feature (the
    crate's default set is empty) do not."""
    predicate = predicate.strip()
    match = re.fullmatch(r"(all|any|not)\s*\((.*)\)", predicate, re.S)
    if match is None:
        return predicate in CARGO_TEST
    terms = [_in_cargo_test(term) for term in _split(match.group(2))]
    if match.group(1) == "not":
        return not terms[0]
    return all(terms) if match.group(1) == "all" else any(terms)


def _attributes(before):
    """The outer attributes right above a declaration, BEFORE being the text up to it; comment lines
    between them are skipped and an attribute may span lines."""
    attributes = []
    while True:
        before = before.rstrip()
        last = before.rpartition("\n")[2].strip()
        if last.startswith("//"):
            before = before[:len(before) - len(before.rpartition("\n")[2])]
            continue
        if not before.endswith("]"):
            return attributes
        depth = 0
        for index in range(len(before) - 1, -1, -1):
            depth += {"]": 1, "[": -1}.get(before[index], 0)
            if depth == 0:
                break
        if index == 0 or before[index - 1] != "#":
            return attributes
        attributes.append(before[index - 1:])
        before = before[:index - 1]


def _declaration(text, name):
    """(path attribute or None, inline, cfg predicates) of `mod NAME` in TEXT, or None when TEXT does
    not declare it."""
    for match in MOD.finditer(text):
        if match.group(1) != name:
            continue
        attributes = _attributes(text[:match.start()])
        path = next((m.group(1) for attribute in attributes for m in [PATH.fullmatch(attribute)] if m), None)
        cfgs = tuple(m.group(1) for attribute in attributes for m in [CFG.fullmatch(attribute)] if m)
        return path, match.group(2) == "{", cfgs
    return None


def _step(root, place, module):
    """The place of `mod MODULE` declared at PLACE, or None when it is not declared there. A place is
    (file, the directory a plain `mod x;` in it resolves against, the inline modules of the file down to
    the module, whether the module is a test helper). A module is a helper when a cfg on it or on a
    module above it holds only for tests or the Simulator (_test_or_simulator) and every cfg on the way
    holds for `cargo test` (_in_cargo_test): it builds for the named tests and never for a device or
    release build."""
    current, directory, inline, (restricted, in_test) = place
    declared = _declaration(_read(current), module)
    if declared is None:
        return None
    path, is_inline, cfgs = declared
    helper = (restricted or any(_test_or_simulator(cfg) for cfg in cfgs),
              in_test and all(_in_cargo_test(re.sub(r"\s+", "", cfg)) for cfg in cfgs))
    if is_inline:
        return current, directory, (*inline, module), helper
    # A mod-rs file (main.rs, mod.rs, or a file loaded through #[path]) owns its own directory; any
    # other file x.rs owns x/.
    if path is not None:
        target = current.parent.joinpath(*inline, path)
        directory = target.parent
    else:
        base = directory.joinpath(*inline)
        candidates = [base / f"{module}.rs", base / module / "mod.rs"]
        target = next((candidate for candidate in candidates if candidate.is_file()), None)
        if target is None:
            raise SystemExit(f"no file for `mod {module}` under {base.relative_to(root)}")
        directory = target.parent if target.name == "mod.rs" else target.with_suffix("")
    if not target.is_file():
        raise SystemExit(f"{target.relative_to(root)} does not exist")
    return target, directory, (), helper


@cache
def _place(root, modules):
    """The place of the module MODULES (a tuple of names under the crate root), None when one is not
    declared."""
    if not modules:
        crate = root / CRATE
        return crate / CRATE_ROOT, crate, (), (False, True)
    parent = _place(root, modules[:-1])
    return None if parent is None else _step(root, parent, modules[-1])


def _first_test_module(test, modules):
    """The index in MODULES of TEST's first test module: one named `tests`, or a name ending in `_tests`
    (`input::hold_tests`, declared beside `input::tests`)."""
    for index, module in enumerate(modules):
        if module == "tests" or module.endswith("_tests"):
            return index
    raise SystemExit(f"{test}: a Rust test name needs a `tests` or `*_tests` module")


def _rust_files(root, test):
    segments = test.split("::")
    modules = tuple(segments[:-1])
    first = _first_test_module(test, modules)
    chain = []
    for depth in range(1, len(modules) + 1):
        try:
            place = _place(root, modules[:depth])
        except SystemExit as error:
            raise SystemExit(f"{test}: {error}") from None
        if place is None:
            raise SystemExit(f"{test}: {chain[-1].relative_to(root) if chain else Path(CRATE) / CRATE_ROOT} "
                             f"declares no `mod {modules[depth - 1]}`")
        chain.append(place[0])
    current = chain[-1]
    if not re.search(rf"\bfn[ \t]+{re.escape(segments[-1])}\b", _read(current)):
        raise SystemExit(f"{test}: {current.relative_to(root)} defines no `fn {segments[-1]}`")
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


def _code(text):
    """TEXT with comments, string and character literals blanked (newlines kept), so every brace and
    path left is code."""
    out = list(text)
    index, end = 0, len(text)
    while True:
        token = TOKEN.search(text, index)
        if token is None:
            return "".join(out)
        index = token.start()
        if token.group(0) == "//":
            stop = text.find("\n", index)
            stop = end if stop < 0 else stop
        elif token.group(0) == "/*":
            depth, stop = 1, index + 2
            while stop < end and depth:
                if text.startswith("/*", stop):
                    depth, stop = depth + 1, stop + 2
                elif text.startswith("*/", stop):
                    depth, stop = depth - 1, stop + 2
                else:
                    stop += 1
        elif token.group("hashes") is not None:
            close = text.find('"' + token.group("hashes"), token.end())
            stop = end if close < 0 else close + 1 + len(token.group("hashes"))
        elif token.group(0) == '"':
            stop = index + 1
            while stop < end and text[stop] != '"':
                stop += 2 if text[stop] == "\\" else 1
            stop += 1
        else:
            character = CHAR.match(text, index)
            if character is None:  # a lifetime
                index += 1
                continue
            stop = character.end()
        for position in range(index, min(stop, end)):
            if out[position] != "\n":
                out[position] = " "
        index = stop


def _scope(spans, position):
    """The inline modules (outermost first) whose braces hold POSITION."""
    return tuple(name for start, stop, name in spans if start <= position < stop)


def _use_paths(tree, prefix=()):
    """The paths of a `use` tree, each a tuple of segments: `a::{b, c::*, self}` gives (a, b), (a, c, *)
    and (a,)."""
    tree = tree.strip()
    if tree.endswith("}"):
        head, _, body = tree.partition("{")
        base = prefix + tuple(segment for segment in head.split("::") if segment)
        paths = []
        for term in _split(body[:-1]):
            paths.extend([base] if term == "self" else _use_paths(term, base))
        return paths
    return [prefix + tuple(segment for segment in tree.split("::") if segment)]


def _resolve(root, scope, segments, globs):
    """The deepest module a path written in module SCOPE names, or None when the path does not start at
    a module of this crate (a type, a local, std or another crate). GLOBS are the modules SCOPE imports
    with `*`, whose child modules a bare first segment can also name."""
    head = segments[0].lstrip("$")
    if head == "crate":
        module, rest = (), segments[1:]
    elif head in ("self", "super"):
        module, rest = scope, list(segments)
        if rest[0] == "self":
            rest = rest[1:]
        while rest and rest[0] == "super":
            if not module:
                raise SystemExit(f"`{'::'.join(segments)}` goes above the crate root")
            module, rest = module[:-1], rest[1:]
    else:
        module = next((base for base in (scope, *globs) if _place(root, (*base, head)) is not None), None)
        if module is None:
            return None
        rest = segments
    for segment in rest:
        if segment == "*" or _place(root, (*module, segment)) is None:
            break
        module = (*module, segment)
    return module


@cache
def _used(root, path, module):
    """The modules the file PATH (holding module MODULE) names in its `use` trees and paths."""
    code = _code(_read(path))
    spans = []
    for match in MOD.finditer(code):
        if match.group(2) == "{":
            depth = 0
            for stop in range(match.end() - 1, len(code)):
                depth += {"{": 1, "}": -1}.get(code[stop], 0)
                if depth == 0:
                    break
            spans.append((match.start(), stop, match.group(1)))
    written = []
    for match in USE.finditer(code):
        tree = re.sub(r"\s+as\s+\w+", "", match.group(1))
        written.extend((match.start(), paths) for paths in _use_paths(re.sub(r"\s+", "", tree)))
    expressions = USE.sub(lambda use: " " * len(use.group(0)), code)
    written.extend((match.start(), tuple(re.split(r"\s*::\s*", match.group(0))))
                   for match in PATH_EXPRESSION.finditer(expressions))
    written = [((*module, *_scope(spans, position)), segments) for position, segments in written if segments]
    globs, used = {}, []
    try:
        for scope, segments in written:
            if segments[-1] == "*":
                target = _resolve(root, scope, segments, ())
                if target is not None:
                    globs.setdefault(scope, []).append(target)
        for scope, segments in written:
            target = _resolve(root, scope, segments, tuple(globs.get(scope, ())))
            if target is not None and target not in used:
                used.append(target)
    except SystemExit as error:
        raise SystemExit(f"{path.relative_to(root)}: {error}") from None
    return tuple(used)


@cache
def _helpers(root, test):
    """The test helper module files TEST's defining files name, and those files name, transitively."""
    if test.startswith("python:"):
        return ()
    defining = _rust_files(root, test)
    modules = tuple(test.split("::")[:-1])
    first = _first_test_module(test, modules)
    # Each defining file with the module the file itself holds (an inline `tests` module's file holds
    # the module above it).
    pending = []
    for depth in range(first + 1, len(modules) + 1):
        file, _, inline, _ = _place(root, modules[:depth])
        pending.append((file, modules[:depth - len(inline)]))
    seen, helpers = set(), []
    while pending:
        file, module = pending.pop(0)
        if file in seen:
            continue
        seen.add(file)
        try:
            used = _used(root, file, module)
        except SystemExit as error:
            raise SystemExit(f"{test}: {error}") from None
        for target in used:
            place = _place(root, target)
            if place[3] != (True, True):
                continue
            pending.append((place[0], target[:len(target) - len(place[2])]))
            name = os.path.normpath(str(place[0].relative_to(root)))
            if name not in defining and name not in helpers:
                helpers.append(name)
    return tuple(helpers)


@cache
def _resolved(root, test):
    if test.startswith("python:"):
        return tuple(_python_files(test))
    return tuple(_rust_files(root, test))


def defining_files(root, test):
    """The repository-relative files that define TEST, the test file itself last."""
    return list(_resolved(Path(root), test))


def helper_files(root, test):
    """The repository-relative test helper files that TEST's defining files use, other than those files,
    in the order they are found."""
    return list(_helpers(Path(root), test))


def clear_caches():
    """Forget every file read and resolution (the tests write temporary crates)."""
    for cached in (_read, _place, _used, _helpers, _resolved):
        cached.cache_clear()
