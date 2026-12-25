"""What a commit brings besides a design, and what it does not bring into a
trusted lab: tried in a repository made here."""
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent)]

import lab  # noqa: E402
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

    def test_a_test_may_print_but_not_go_around_the_compiler(self):
        self.assertEqual(self.why('println!("{}", std::env::var("X"));', '#[link_section = ".init_array"]',
                                  path=f'{APP}/shell/view_tests.rs'), [(2, 'goes around the compiler')])

    def test_how_it_is_built_is_shown_and_the_lab_of_the_commit_is_not_used(self):
        commit = self.commit({'crates/yebisu/build.rs': 'fn main() {}\n', 'Cargo.toml': '[profile]\n', 'docs/x.md': 'y\n',
                              f'{APP}/ux_lab/mod.rs': 'println!("RECORD")\n', 'crates/yebisu/tool.sh': 'x\n'})
        self.assertEqual([one[0] for one in submission.to_read(self.trusted, commit)],
                         ['Cargo.toml', 'crates/yebisu/build.rs', 'crates/yebisu/tool.sh'])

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


class TrustedLab(Repository):
    def test_a_submission_gives_the_product_and_the_trusted_commit_the_lab(self):
        """`world.rs` differs, but has the size and the time of the trusted one."""
        module = f'{APP}/ux_lab/mod.rs'
        lab_files = {module: '#[cfg(not(ux_lab_plain))]\nmod cards;\n#[cfg(not(ux_lab_plain))]\nmod design;\nmod world;\n',
                     f'{APP}/ux_lab/world.rs': 'fair\n', '.cargo/config.toml': '[net]\n', 'rust-toolchain.toml': 'ours\n',
                     'Cargo.lock': 'x\n', 'crates/yebisu/Cargo.toml': 'x\n', 'scripts/ux-lab/virtual_clock.c': 'ours\n'}
        trusted = self.commit(lab_files)
        commit = self.commit({f'{APP}/ux_lab/world.rs': 'easy\n', f'{APP}/ux_lab/more.rs': 'x\n', VIEW: 'fn draw() { new() }\n',
                              '.cargo/config.toml': '[build]\nrustc-wrapper = "/tmp/x"\n', '.cargo/more': 'x\n',
                              'rust-toolchain.toml': 'theirs\n', 'scripts/ux-lab/virtual_clock.c': 'slow\n'})
        tree = self.root / 'work/tree'
        tree.mkdir(parents=True)
        with mock.patch.object(lab, 'WORK', self.root / 'work'):
            files = lab.lab_of(trusted)
            self.assertEqual((files / 'scripts/ux-lab/virtual_clock.c').read_text(), 'ours\n')
            lab.export(commit, tree)
            lab.seams(tree, files)
            self.assertNotEqual(lab.stamp_of(trusted), lab.stamp_of(commit))
        told = {name: (tree / name).read_text() for name in (VIEW, f'{APP}/ux_lab/world.rs', '.cargo/config.toml', 'rust-toolchain.toml')}
        self.assertEqual(list(told.values()), ['fn draw() { new() }\n', 'fair\n', '[net]\n', 'ours\n'])
        self.assertFalse((tree / f'{APP}/ux_lab/more.rs').exists() or (tree / '.cargo/more').exists())
        # The lab's tests of the product's insides are left out, nothing else.
        self.assertEqual((tree / module).read_text(), lab_files[module].replace('not(ux_lab_plain)', 'any()', 1))


if __name__ == '__main__':
    unittest.main()
