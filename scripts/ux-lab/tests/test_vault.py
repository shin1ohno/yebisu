"""The private folder: its log, its commitment and its sealed copy."""
import json
from pathlib import Path
import sys
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent)]

import vault  # noqa: E402

VALUE = {'schema': 1, 'lab': 'a' * 40, 'secret': 's3cret', 'throwaway': False, 'kinds': {'first': 'x', 'second': 'x'},
         'settings': [['first', 'pro13', 'p', 1, 1, 0]]}


def make(folder, **options):
    return vault.Vault.create(Path(folder) / 'set', VALUE, {'s001.json': {'goal': 1}, 's002.json': {'goal': 2}},
                              [{'seconds': 1.0}], '# private', **options)


class Folder(unittest.TestCase):
    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.at = Path(held.name).resolve()

    def run_of(self, private, records, commit='c' * 40):
        folder = private.begin(private.entries(), commit, 'design')
        (folder / 'records.jsonl').write_text('{}\n' * records)
        return folder


class Log(Folder):
    def test_a_line_that_was_changed_or_taken_out_is_seen(self):
        private = make(self.at)
        for number in range(3):
            private.append({'kind': 'run', 'commit': str(number), 'design': 'd', 'totals': {'time': number}})
        self.assertEqual([entry['number'] for entry in private.check()], [0, 1, 2, 3])
        whole = private.log.read_text().splitlines(keepends=True)
        better = whole[1].replace('"time":0', '"time":9')
        self.assertNotEqual(better, whole[1])
        for changed in ([whole[0], better, *whole[2:]], [whole[0], *whole[2:]], whole[1:], [*whole, whole[-1]]):
            private.log.write_text(''.join(changed))
            with self.assertRaisesRegex(vault.Refused, 'the log was changed'):
                private.check()

    def test_the_first_line_names_the_set_and_a_changed_set_is_seen(self):
        private = make(self.at)
        entry = private.check()[0]
        self.assertEqual((entry['kind'], entry['setups'], entry['commitment']), ('set', 2, private.commitment()))
        self.assertNotIn('s3cret', private.log.read_text())
        for name in ('set.json', 'baseline.jsonl', 'setups/s002.json'):
            path = private.folder / name
            before = path.read_text()
            path.write_text(before.replace('1', '7').replace('2', '7'))
            with self.assertRaisesRegex(vault.Refused, 'not the one that was made'):
                private.check()
            path.write_text(before)
        (private.folder / 'setups/s003.json').write_text('{}')
        with self.assertRaises(vault.Refused):
            private.check()

    def test_the_commitment_hides_the_set(self):
        """Somebody who guesses the files cannot confirm it without the secret."""
        private = make(self.at)
        first = private.commitment()
        value = {**VALUE, 'secret': 'another'}
        other = vault.Vault.create(self.at / 'other', value, {'s001.json': {'goal': 1}, 's002.json': {'goal': 2}},
                                   [{'seconds': 1.0}], '# private')
        self.assertNotEqual(first, other.commitment())

    def test_a_run_that_was_cut_off_counts_from_its_first_record(self):
        private = make(self.at)
        self.run_of(private, records=0)
        self.assertEqual(private.count(private.settle()), 0)
        self.assertFalse((private.folder / 'runs/1').exists())
        self.run_of(private, records=1)
        entries = private.settle()
        self.assertEqual((private.count(entries), entries[-1]['totals'], entries[-1]['commit']), (1, None, 'c' * 40))
        self.assertEqual(len(private.settle()), 2)  # only once
        self.assertEqual(self.run_of(private, records=0).name, '2')

    def test_a_new_set_goes_on_with_the_runs_of_the_old_one(self):
        private = make(self.at)
        self.run_of(private, records=3)
        private.settle()
        later = make(self.at / 'later', before=private)
        entries = later.check()
        self.assertEqual([entry['kind'] for entry in entries], ['set', 'run', 'set'])
        self.assertEqual(later.count(entries), 1)
        with self.assertRaisesRegex(vault.Refused, 'goes on in another set'):
            private.check()

    def test_two_commands_never_work_on_one_set(self):
        private = make(self.at)
        with private.held(), self.assertRaisesRegex(vault.Refused, 'another command'):
            with vault.Vault(private.folder).held():
                pass

    def test_no_private_folder_in_a_repository(self):
        (self.at / 'checkout/.git').mkdir(parents=True)
        with self.assertRaisesRegex(vault.Refused, 'inside the repository'):
            vault.outside_repositories(self.at / 'checkout/target/set')
        self.assertEqual(vault.outside_repositories(self.at / 'set'), self.at / 'set')


class Sealed(Folder):
    def setUp(self):
        super().setUp()
        self.private = make(self.at)
        (self.private.folder / 'recordings/one.json').write_text('{"touch": 1}')
        self.key, self.file = self.at / 'key', self.at / 'set.sealed'
        vault.new_key(self.key)
        vault.seal(self.private.folder, self.file, self.key)

    def test_it_comes_back_as_it_was(self):
        back = vault.unseal(self.file, self.at / 'back', self.key)

        def files(folder):
            return {str(path.relative_to(folder)): path.read_bytes() for path in folder.rglob('*') if path.is_file()}
        self.assertEqual(files(back.folder), files(self.private.folder))
        self.assertIn('recordings/one.json', files(back.folder))
        self.assertEqual(back.check(), self.private.check())
        self.assertEqual(back.folder.stat().st_mode & 0o777, 0o700)
        with self.assertRaisesRegex(vault.Refused, 'not empty'):
            vault.unseal(self.file, self.at / 'back', self.key)

    def test_nothing_of_it_can_be_read(self):
        data = self.file.read_bytes()
        for word in (b's3cret', b'goal', b'situations', b'set.json', b'private'):
            self.assertNotIn(word, data)

    def test_another_key_or_a_changed_byte_opens_nothing(self):
        other = self.at / 'other'
        vault.new_key(other)
        with self.assertRaisesRegex(vault.Refused, 'or it was changed'):
            vault.unseal(self.file, self.at / 'back', other)
        data = bytearray(self.file.read_bytes())
        for at in (3, len(vault.MAGIC) + 4, len(data) - 5):
            changed = bytearray(data)
            changed[at] ^= 1
            self.file.write_bytes(changed)
            with self.assertRaisesRegex(vault.Refused, 'or it was changed'):
                vault.unseal(self.file, self.at / 'back', self.key)
        self.assertFalse((self.at / 'back').exists())

    def test_a_key_is_never_written_over(self):
        with self.assertRaises(FileExistsError):
            vault.new_key(self.key)
        self.assertEqual(self.key.stat().st_mode & 0o777, 0o600)
        self.key.write_text('short')
        with self.assertRaisesRegex(vault.Refused, 'not a key'):
            vault.seal(self.private.folder, self.file, self.key)


if __name__ == '__main__':
    unittest.main()
