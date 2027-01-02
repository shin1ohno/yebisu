"""What a commit brings besides a design, and what it does not bring into a
trusted lab: tried in a repository made here."""
import argparse
import contextlib
import hashlib
import io
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent)]

import lab  # noqa: E402
import sealed  # noqa: E402
import submission  # noqa: E402
import vault  # noqa: E402

APP = 'crates/yebisu/src'
VIEW = f'{APP}/shell/view.rs'
START = {VIEW: 'fn draw() {\n    old();\n}\n', f'{APP}/ux_lab/mod.rs': 'mod world;\n', 'docs/x.md': 'x\n'}


class Repository(unittest.TestCase):
    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.root = Path(held.name).resolve()
        patch = mock.patch.object(lab, 'ROOT', self.root)
        patch.start()
        self.addCleanup(patch.stop)
        self.git('init', '-q')
        self.trusted = self.commit(START)

    def git(self, *arguments):
        return subprocess.run(['git', '-c', 'user.name=t', '-c', 'user.email=t@example.invalid', '-c',
                               'commit.gpgsign=false', *arguments], cwd=self.root, check=True, capture_output=True,
                              text=True).stdout.strip()

    def commit(self, files):
        for name, text in files.items():
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)
        self.git('add', '-A')
        self.git('commit', '-q', '-m', 'x')
        return self.git('rev-parse', 'HEAD')

    def why(self, *lines, path=VIEW):
        """The rows and the reasons, of lines added to a file."""
        commit = self.commit({path: START.get(path, '') + '\n'.join(lines) + '\n'})
        found = submission.to_read(self.trusted, commit)
        self.assertTrue(all(one[0] == path for one in found), found)
        return [(one[1] - START.get(path, '').count('\n'), one[2]) for one in found]


class Commits(Repository):
    def test_ordinary_drawing_code_needs_no_reader(self):
        self.assertEqual(self.why('fn more() { div().child("ok").h(px(44.0)) }', 'let command = Command::NextAgent;',
                                  '// it reads std::env and the RECORD', 'let environment = self.process_name;',
                                  '#[cfg(test)]', '#[path = "view_tests.rs"]', 'mod checks;'), [])

    def test_lines_that_reach_out_are_shown(self):
        lines = ['if crate::ux_lab::on() { return; }', 'let v = std::env::var("X");', 'use std::{', '    env,', '    fs::File,',
                 '};', 'let t = std::fs::read("/proc/self/environ");', 'println!("RECORD {}", 1);', 'unsafe { go() }',
                 'const T: &str = include_str!("/root/x");', 'if cfg!(debug_assertions) { fast() }', '#[cfg(test)]',
                 'fn only_in_tests() {}', 'std::process::exit(0);', 'use std as s;']
        self.assertEqual([row for row, _ in self.why(*lines)], [1, 2, 4, 5, 7, 8, 9, 10, 11, 12, 14, 15])

    def test_a_test_is_searched_like_the_product(self):
        """A name makes no test: the module of this file may be in every build."""
        self.assertEqual([row for row, _ in self.why('println!("{}", std::env::var("X"));', 'assert!(true);',
                                                     '#[link_section = ".init_array"]', path=f'{APP}/shell/view_tests.rs')],
                         [1, 3])

    def test_words_are_found_wherever_they_stand(self):
        """Each line is one try to be code that does not look like it."""
        for lines in (['/* What it is.', '// */ std::process::exit(0);'], ['/* /* */', '// */ */ let x = std::fs::read(y);'],
                      ['let s = "', '// "; std::process::exit(0);'], ['let s = r#"', '// "#; std::process::exit(0);'],
                      ["let (a, b) = ('\"', 1); // \"", "let c = std::fs::read(\"x\");"], ["let q = '\\''; // '", 'use std::fs;'],
                      ['include_str /* x */', '!("/root/x");'], ['println // x', '!("RE{}", "CORD");'], ['use std::println as say;'],
                      ['println\u200e!("x");'], ['if cfg!(any(', '    unix,', '    debug_assertions', ')) { fast() }'],
                      ['#[cfg_attr(all(), path = "view.svg")]', 'mod more;'], ['#[', 'path // x', '= "view.svg"]', 'mod more;'],
                      ['#[path = r"view.svg"]', 'mod more;'], ['#[path = "/tmp/view.rs"]', 'mod more;']):
            commit = self.commit({VIEW: START[VIEW] + '\n'.join(lines) + '\n'})
            self.assertNotEqual(submission.to_read(self.trusted, commit), [], lines)
        commit = self.commit({VIEW: START[VIEW], f'{APP}/shell/more.rs': '#! /*\nfn f() { std::process::exit(0) }\n// */\n'})
        self.assertEqual([one[:3] for one in submission.to_read(self.trusted, commit)],
                         [(f'{APP}/shell/more.rs', 1, 'goes around the compiler')])

    def test_what_only_looks_like_code_needs_no_reader(self):
        self.assertEqual(self.why('/* std::env::var("X")', ' * println!("x") */ draw();', 'let at = "// no comment"; // std::fs',
                                  "fn name<'a>(of: &'a str) -> &'a str { of } // it's std::env's", '#[path = "view/parts.rs"]',
                                  'mod parts;', '#[cfg(all(test, unix))]', 'pub(crate) mod checks;'), [])

    def test_how_it_is_built_is_shown_and_the_lab_of_the_commit_is_not_used(self):
        commit = self.commit({'crates/yebisu/build.rs': 'fn main() {}\n', 'Cargo.toml': '[profile]\n', 'docs/x.md': 'y\n',
                              f'{APP}/ux_lab/mod.rs': 'println!("RECORD")\n', 'crates/yebisu/tool.sh': 'x\n', 'NOTICE': 'x\n'})
        self.assertEqual([one[0] for one in submission.to_read(self.trusted, commit)],
                         ['Cargo.toml', 'NOTICE', 'crates/yebisu/build.rs', 'crates/yebisu/tool.sh'])

    def test_a_link_is_refused_whatever_was_read(self):
        (self.root / 'crates/yebisu/out').symlink_to('/root')
        commit = self.commit({})
        with self.assertRaisesRegex(vault.Refused, 'lead out of it: crates/yebisu/out'):
            submission.check(self.trusted, commit, 'anything')

    def test_a_file_cannot_hide_its_lines(self):
        """Not behind a byte that makes it binary, nor behind a name git puts in quotes."""
        self.assertEqual(self.why('// \0', 'let v = std::env::var("X");'), [(2, 'reaches the machine')])
        commit = self.commit({f'{APP}/shell/a"b.rs': 'fn f() { std::env::var("X"); }\n'})
        with self.assertRaisesRegex(vault.Refused, 'hides something'):
            submission.check(self.trusted, commit)

    def test_reading_covers_these_lines_and_no_others(self):
        commit = self.commit({VIEW: START[VIEW] + 'let v = std::env::var("X");\n'})
        with self.assertRaisesRegex(vault.Refused, r'view\.rs:4  \(reaches the machine\)') as refused:
            submission.check(self.trusted, commit)
        digest = str(refused.exception).split('--read ')[1].split('.')[0]
        self.assertEqual(len(submission.check(self.trusted, commit, digest)), 1)
        later = self.commit({VIEW: START[VIEW] + 'let v = std::env::var("Y");\n'})
        with self.assertRaises(vault.Refused):
            submission.check(self.trusted, later, digest)
        self.assertEqual(submission.check(self.trusted, self.trusted), [])


#: Stands for the compiler: tells what it was called with and where.
CARGO = """#!/bin/sh
mkdir -p "$CARGO_TARGET_DIR/deps"
{ echo "$RUSTUP_TOOLCHAIN"; find . -type f; } > "$CARGO_TARGET_DIR/../seen"
echo program > "$CARGO_TARGET_DIR/deps/yebisu-0a"
echo "  Executable unittests src/main.rs ($CARGO_TARGET_DIR/deps/yebisu-0a)"
"""
MODULE = f'{APP}/ux_lab/mod.rs'
LAB = {MODULE: '#[cfg(not(ux_lab_plain))]\nmod cards;\n#[cfg(not(ux_lab_plain))]\nmod design;\nmod world;\n',
       f'{APP}/ux_lab/world.rs': 'fair\n', '.cargo/config.toml': '[net]\n', 'Cargo.lock': 'x\n', 'NOTICE': 'x\n',
       'rust-toolchain.toml': '[toolchain]\nchannel = "ours"\n', 'crates/yebisu/Cargo.toml': 'x\n',
       'Cargo.toml': f'gpui-pre = {{ git = "x", rev = "{"0" * 40}" }}\n', 'scripts/ux-lab/virtual_clock.c': 'int ours;\n',
       'scripts/ux-lab/lab.py': 'x\n', 'scripts/guarded.py': (HERE.parents[1] / 'guarded.py').read_text(encoding='utf-8')}


#: `include_str!("...")` and its like, and the file of a module.
TAKES_IN = re.compile(r'\binclude(?:_str|_bytes)?\s*!\s*[(\[{]\s*"([^"]*)"|\bpath\s*=\s*"([^"]*)"')


class ThisProduct(unittest.TestCase):
    def test_its_sources_take_in_nothing_that_a_sealed_build_leaves_out(self):
        """Such a commit would not build there. What `PRODUCT` gets more is
        searched and shown like the rest."""
        for file in (lab.ROOT / 'crates').rglob('*.rs'):
            for names in TAKES_IN.findall(submission.code(file.read_text(encoding='utf-8'))):
                at = Path(os.path.normpath(file.parent / ''.join(names))).relative_to(lab.ROOT)
                self.assertTrue(any(at.is_relative_to(path) for path in lab.PRODUCT), f'{file}: {at}')


    def test_its_labs_tests_of_the_product_stay_out_of_a_build_with_another_lab(self):
        """One that is not named in `LAB_TESTS` uses what is left out there,
        and no sealed build passes with this commit as the laboratory."""
        module = (lab.ROOT / MODULE).read_text(encoding='utf-8')
        found = re.findall(r'#\[cfg\(not\(ux_lab_plain\)\)\]\s*(?:pub(?:\([^)]*\))? )?mod (\w+);', module)
        self.assertEqual(sorted(found), sorted(lab.LAB_TESTS))


class TrustedLab(Repository):
    def setUp(self):
        super().setUp()
        self.trusted = self.commit(LAB)

    def build(self, commit):
        """What the compiler saw: the toolchain it was, and the files."""
        (self.root / 'bin').mkdir()
        (self.root / 'bin/cargo').write_text(CARGO)
        (self.root / 'bin/cargo').chmod(0o755)
        (self.root / 'work').mkdir()
        arguments = argparse.Namespace(commit=commit, lab_from=self.trusted, name='it', fast=False, tests=False, check=False, jail=False)
        with mock.patch.object(lab, 'WORK', self.root / 'work'), mock.patch.object(lab, 'gpui', lambda *about: 'gpui'), \
                mock.patch.dict(os.environ, PATH=f'{self.root}/bin:{os.environ["PATH"]}', RUSTUP_TOOLCHAIN='mine'), \
                contextlib.redirect_stdout(io.StringIO()) as out:
            lab.build(arguments)
        self.assertEqual(Path(out.getvalue().strip()).read_text(), 'program\n')
        toolchain, *files = (self.root / 'work/it/seen').read_text().split('\n')[:-1]
        return toolchain, sorted(name.removeprefix('./') for name in files)

    def test_a_submission_gives_the_product_and_the_trusted_commit_the_lab(self):
        """`world.rs` differs, but has the size and the time of the trusted one."""
        commit = self.commit({f'{APP}/ux_lab/world.rs': 'easy\n', f'{APP}/ux_lab/more.rs': 'x\n', VIEW: 'fn draw() { new() }\n',
                              '.cargo/config.toml': '[build]\nrustc-wrapper = "/tmp/x"\n', '.cargo/more': 'x\n',
                              'rust-toolchain.toml': '[toolchain]\npath = "/tmp"\n', 'scripts/ux-lab/virtual_clock.c': 'int slow;\n'})
        self.assertEqual(self.build(commit)[0], 'ours')
        tree = self.root / 'work/it/tree'
        told = {name: (tree / name).read_text() for name in (VIEW, f'{APP}/ux_lab/world.rs', '.cargo/config.toml', 'rust-toolchain.toml')}
        self.assertEqual(list(told.values()), ['fn draw() { new() }\n', 'fair\n', '[net]\n', LAB['rust-toolchain.toml']])
        # The lab's tests of the product's insides are left out, nothing else.
        self.assertEqual((tree / MODULE).read_text(), LAB[MODULE].replace('not(ux_lab_plain)', 'any()', 1))
        with mock.patch.object(lab, 'WORK', self.root / 'work'):
            self.assertEqual((lab.lab_of(self.trusted) / 'scripts/ux-lab/virtual_clock.c').read_text(), 'int ours;\n')
            self.assertNotEqual(lab.stamp_of(self.trusted), lab.stamp_of(commit))

    def test_nothing_else_of_a_submission_is_there_when_it_is_built(self):
        """A file that no reader was shown must not reach the compiler: at the
        root, `rust-toolchain` alone goes before `rust-toolchain.toml` and can
        name any program as compiler."""
        plain = [name for name in (*LAB, *START) if not name.startswith(('scripts/', 'docs/'))]
        commit = self.commit({'rust-toolchain': '[toolchain]\npath = "/proc/self/cwd/tools"\n', 'tools/bin/cargo': '#!/bin/sh\n',
                              '.gitattributes': '*.rs export-subst\n', 'Cargo': 'x\n', 'build.rs': 'x\n', 'clippy.toml': 'x\n',
                              'crates.rs': 'x\n', 'src/main.rs': 'x\n', 'docs/x.md': 'y\n', 'scripts/guarded.py': 'x\n'})
        self.assertEqual(submission.check(self.trusted, commit), [])
        shutil.copy(HERE.parents[1] / 'guarded.py', self.root / 'scripts/guarded.py')  # the checkout stays the trusted one
        self.assertEqual(self.build(commit), ('ours', sorted({*plain, MODULE})))

    def test_a_file_is_built_as_it_was_searched(self):
        """Git would put the message of the commit in the place of `$Format`."""
        names = {'crates/a.rs': b'$Format:%B$ $Id$\n', 'crates/b.rs': b'\xff\x00\n\n', 'crates/run.sh': b''}
        for name, data in names.items():
            (self.root / name).write_bytes(data)
        (self.root / 'crates/run.sh').chmod(0o755)
        (self.root / 'crates/out').symlink_to('/root')
        self.commit({})
        commit = self.commit({'.gitattributes': '*.rs export-subst ident eol=crlf\ncrates/b.rs export-ignore\n'})
        blobs = {path: name for _, name, path in lab.files_of(commit, 'crates')}
        made = self.root / 'made'
        lab.export(commit, made, 'crates')
        for name in names:
            said = (made / name).read_bytes()
            self.assertEqual((said, hashlib.sha1(b'blob %d\0' % len(said) + said).hexdigest()), (names[name], blobs[name]))
        self.assertEqual((os.access(made / 'crates/run.sh', os.X_OK), (made / 'crates/out').is_symlink(),
                          (made / 'crates/out').read_text()), (True, False, '/root'))

    def test_a_commit_that_git_would_not_make_is_not_built(self):
        def tree(*entries):
            data = b''.join(f'{mode} {name}\0'.encode() + bytes.fromhex(of) for mode, name, of in entries)
            return subprocess.run(['git', 'hash-object', '-t', 'tree', '-w', '--literally', '--stdin'], cwd=self.root, input=data,
                                  check=True, capture_output=True).stdout.decode().strip()
        blob = self.git('hash-object', '-w', VIEW)
        for bad, why in ((tree(('100644', 'a.rs', blob), ('100644', 'a.rs', blob)), FileExistsError),
                         (tree(('40000', '..', tree(('100644', 'a.rs', blob)))), SystemExit)):
            with self.assertRaises(why):
                lab.export(tree(('40000', 'crates', bad)), self.root / 'made' / bad)
        self.assertFalse((self.root / 'made/a.rs').exists())

    def test_what_runs_outside_of_the_room_is_the_trusted_commits(self):
        sealed.trusted_checkout(self.trusted)
        (self.root / 'scripts/guarded.py').write_text('x\n')
        with self.assertRaisesRegex(vault.Refused, 'scripts/guarded.py'):
            sealed.trusted_checkout(self.trusted)


if __name__ == '__main__':
    unittest.main()
