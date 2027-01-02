"""Whole nights on made-up truths: halving, shards, fairness, the verdict."""
import json
import math
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent)]

import fake_lab  # noqa: E402
import genome  # noqa: E402
import night as nights  # noqa: E402
import report  # noqa: E402
import stats  # noqa: E402

TODAY = genome.design_id({})
# Three times faster with half the taps, but only all three together.
PLANTED = {'inbox': 'main', 'answer_on_card': True, 'auto_advance': True, 'question_lines': 6, 'button_height': 57}
GOOD = [{'when': PLANTED, 'time': 0.3, 'taps': 0.45}]
# Fast because it answers without reading.
RISKY = [{'when': {'next_bar': True, 'oldest_first': True}, 'time': 0.25, 'taps': 0.3, 'errors': 0.6}]


def wide():
    """A space with thousands of designs, most of them alike in truth."""
    fields = json.loads(json.dumps(fake_lab.SPACE))
    fields['fields']['button_height']['values'] = list(range(30, 70))
    return fields


class Folder(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)

    def plan(self, count, number=7, named=fake_lab.CONTROLS, **options):
        fields = wide()
        night = nights.plan(fields, fake_lab.DEFAULTS, fields['tasks'], number, count, named, [], 'abc12345', **options)
        nights.write(self.folder / 'night.json', night)
        return night

    def rounds(self, runner):
        number = 1
        while True:
            nights.run_shard(self.folder, number, runner)
            state = nights.merge(self.folder, number)
            if 'stopped' in state or state['rounds'][-1]['number'] == number:
                return state
            number += 1


class Settings(unittest.TestCase):
    def test_each_round_meets_every_name_and_each_task_every_pair(self):
        tasks, devices, persons = ['a', 'b', 'c', 'd', 'e'], ['x', 'y', 'z'], ['p', 'q', 'r', 's']
        two = nights.settings_for(tasks, devices, persons, [1, 2])
        self.assertEqual(len(two), 10)
        for at, names in enumerate((tasks, devices, persons)):
            self.assertEqual({setting[at] for setting in two}, set(names))
        whole = nights.settings_for(tasks, devices, persons, range(12))
        for task in tasks:
            self.assertEqual(len({(d, p) for t, d, p, _ in whole if t == task}), 12)

    def test_one_of_each_works_too(self):
        self.assertEqual(nights.settings_for(['a'], ['x'], ['p'], [3, 4]), [['a', 'x', 'p', 3], ['a', 'x', 'p', 4]])

    def test_the_first_round_has_two_tasks_on_two_devices(self):
        found = nights.first_settings(['a', 'b', 'c'], ['x', 'y', 'z'], ['p', 'q'], 7000)
        self.assertEqual({(task, device) for task, device, _, _ in found},
                         {('a', 'x'), ('a', 'y'), ('b', 'x'), ('b', 'y')})
        self.assertEqual(len({seed for *_, seed in found}), 4)
        again = nights.first_settings(['a', 'b', 'c'], ['x', 'y', 'z'], ['p', 'q', 'r', 's'], 7000, 3)
        self.assertEqual(again[:4], nights.first_settings(['a', 'b'], ['x', 'y'], ['p', 'q', 'r', 's'], 7000))
        self.assertEqual(sorted(seed for *_, seed in again), list(range(7001, 7013)))
        self.assertEqual(len({(task, device, person) for task, device, person, _ in again}), 12)


class Halving(Folder):
    def test_a_planted_design_is_found_among_a_thousand(self):
        named = {**fake_lab.CONTROLS, 'planted': {'design': PLANTED, 'role': 'idea'}}
        night = self.plan(1000, named=named)
        self.assertGreaterEqual(len(night['designs']), 1000)
        runner = fake_lab.Runner(fake_lab.Truth([*fake_lab.BAD, *GOOD, *RISKY], errors=0.05))
        state = self.rounds(runner)
        value = report.make(self.folder)
        self.assertEqual(value['void'], [])
        self.assertEqual(value['ran'], len(night['designs']))
        best = value['ranking'][0]
        # It, or it with a field more that does nothing here.
        self.assertEqual(value['winner'], best['id'])
        self.assertLessEqual(PLANTED.items(), best['design'].items())
        self.assertAlmostEqual(best['time']['ratio'], 0.3, delta=0.04)
        self.assertAlmostEqual(best['taps']['ratio'], 0.45, delta=0.05)
        self.assertTrue(best['goal']['taps'])
        self.assertLess(value['today']['time']['low'], 1.05)
        # The report tells the parts that are needed from the rest.
        needed = {one['without'] for one in value['parts'] if one['needed']}
        self.assertLessEqual(set(PLANTED), needed)
        # What answers without reading went out, although it is faster.
        risky = {key for key, entry in night['designs'].items()
                 if entry['design'].get('next_bar') and entry['design'].get('oldest_first')}
        self.assertFalse(risky & set(state['rounds'][-1]['finalists']))
        clear = {one['field'] for one in value['learnt'] if one['clear']}
        self.assertEqual(clear, {'next_bar', 'oldest_first'})  # the planted one needs five fields at once
        text = (self.folder / 'report.md').read_text()
        for part in (report.STAMP, 'Best design', '| answer |', 'hidden-waiting', 'What was learnt'):
            self.assertIn(part, text)
        json.loads((self.folder / 'report.json').read_text(), parse_constant=self.fail)

    def test_ranked_and_reported_seeds_never_meet(self):
        self.plan(60, sizes=[24, 12, 6])
        state = self.rounds(fake_lab.Runner(fake_lab.Truth(fake_lab.BAD)))
        kinds = {'rank': set(), 'report': set()}
        for entry in state['rounds']:
            for part in (entry, entry.get('deep', {'settings': []})):
                kinds[entry['kind']] |= {setting[3] for setting in part['settings']}
        self.assertFalse(kinds['rank'] & kinds['report'])
        self.assertEqual([len(kinds['rank']), len(kinds['report'])], [4 + 2 + 6, 24 + 48])
        for entry in state['rounds']:
            self.assertEqual(set(state['always']) - set(entry['designs']), set())

    def test_every_design_of_a_round_meets_the_same_settings(self):
        self.plan(40, sizes=[20, 12, 6])
        runner = fake_lab.Runner(fake_lab.Truth(fake_lab.BAD))
        state = self.rounds(runner)
        for entry in state['rounds']:
            here = {tuple(setting) for setting in entry['settings']}
            further = {tuple(setting) for setting in entry.get('deep', {}).get('settings', [])}
            met = {}
            for job in nights.jobs_of(state, entry['number']):
                met.setdefault(job['id'], set()).add(tuple(job[name] for name in ('task', 'device', 'person', 'seed')))
            for key in [*entry['designs'], nights.BASELINE]:
                self.assertEqual(met[key] - further, here)
            for key in further and [TODAY, entry['finalists'][0], nights.BASELINE]:
                self.assertEqual(met[key], here | further)

    def test_a_night_of_equal_designs_seldom_has_a_winner(self):
        winners, count = 0, 60
        for number in range(1, count + 1):
            for path in self.folder.iterdir():
                shutil.rmtree(path) if path.is_dir() else path.unlink()
            self.plan(24, number=number, sizes=[12, 8, 4], seeds=(1, 2, 12))
            self.rounds(fake_lab.Runner(fake_lab.Truth(fake_lab.BAD, noise=0.5)))
            winners += report.build(self.folder)['winner'] is not None
        self.assertLessEqual(winners, count * 0.1 + 4 * math.sqrt(count * 0.09))


class Void(Folder):
    def verdict(self, rules, runner=None):
        self.plan(30, sizes=[12, 8, 4], seeds=(1, 2, 12))
        self.rounds(runner or fake_lab.Runner(fake_lab.Truth(rules)))
        return report.make(self.folder)

    def test_a_control_that_does_not_lose_voids_the_night(self):
        value = self.verdict([fake_lab.BAD[1]])
        self.assertEqual(len(value['void']), 1)
        self.assertIn('hidden-waiting is not clearly worse', value['void'][0])
        self.assertIsNone(value['winner'])
        self.assertIn('is void', (self.folder / 'report.md').read_text())

    def test_a_control_that_was_not_run_voids_the_night(self):
        self.plan(30, named={}, sizes=[12, 8, 4], seeds=(1, 2, 4))
        self.rounds(fake_lab.Runner(fake_lab.Truth()))
        self.assertEqual(len(report.build(self.folder)['void']), 2)

    def test_a_program_with_moods_voids_the_night(self):
        class Moody(fake_lab.Truth):
            def record(self, job):
                return {**super().record(job), 'taps': 5 + (job.get('id') == nights.AGAIN)}
        value = self.verdict((), fake_lab.Runner(Moody(fake_lab.BAD)))
        self.assertTrue(any('another record' in why for why in value['void']))

    def test_a_user_who_cannot_do_the_tasks_voids_the_night(self):
        class Lost(fake_lab.Truth):
            def record(self, job):
                return {**super().record(job), 'done': job['program'] != 'baseline'}
        value = self.verdict((), fake_lab.Runner(Lost(fake_lab.BAD)))
        self.assertTrue(any('did not reach the goal' in why for why in value['void']))


class Undone(Folder):
    def test_a_task_nobody_can_do_dilutes_nothing_and_is_named(self):
        class Clumsy(fake_lab.Truth):
            def record(self, job):
                lost = {'done': False, 'seconds': 0.0, 'taps': 0, 'keys': 0} if job['task'] in ('find', 'compare') else {}
                return {**super().record(job), **lost}
        named = {**fake_lab.CONTROLS, 'planted': {'design': PLANTED, 'role': 'idea'}}
        self.plan(30, named=named, sizes=[12, 8, 4], seeds=(1, 2, 12, 24))
        self.rounds(fake_lab.Runner(Clumsy([*fake_lab.BAD, *GOOD], errors=0.05)))
        value = report.make(self.folder)
        self.assertEqual(value['undone_tasks'], ['find', 'compare'])
        self.assertAlmostEqual(value['ranking'][0]['time']['ratio'], 0.3, delta=0.04)
        text = (self.folder / 'report.md').read_text()
        self.assertIn('finishes them with no design: find, compare.', text)
        self.assertEqual(text.count('| not measured | '), 4)


class Losses(Folder):
    def test_shards_give_the_same_night_as_one_machine(self):
        self.plan(40, sizes=[12, 8, 4])
        truth = fake_lab.Truth(fake_lab.BAD)
        nights.run_shard(self.folder, 1, fake_lab.Runner(truth))
        whole = nights.merge(self.folder, 1)
        shutil.rmtree(self.folder / 'round-1')
        for index in (3, 1, 2):
            nights.run_shard(self.folder, 1, fake_lab.Runner(truth), index, 3)
        self.assertEqual(nights.merge(self.folder, 1), whole)

    def test_a_silent_shard_is_named_and_the_others_still_compare(self):
        self.plan(40, sizes=[12, 8, 4])
        for index in (1, 3):
            nights.run_shard(self.folder, 1, fake_lab.Runner(fake_lab.Truth(fake_lab.BAD)), index, 3)
        state = nights.merge(self.folder, 1)
        notes = ' '.join(state['rounds'][0]['notes'])
        self.assertIn('no word from shard 2', notes)
        self.assertIn('were not run', notes)

    def test_a_night_cut_short_compares_whole_settings_only(self):
        night = self.plan(50, sizes=[12, 8, 4])
        last = night['rounds'][0]['settings'][-1][3]
        late = set(list(night['designs'])[25:])

        def lose(job):  # the time ends in the middle of the last setting
            return job['seed'] == last and job['id'] in late
        nights.run_shard(self.folder, 1, fake_lab.Runner(fake_lab.Truth(fake_lab.BAD), lose=lose))
        entry = nights.merge(self.folder, 1)['rounds'][0]
        self.assertEqual(len(entry['used']), 3)
        self.assertEqual(entry['partly'], [])
        self.assertIn('compared on 3 of 4 settings', ' '.join(entry['notes']))
        self.assertEqual(entry['counts']['not_run'], 25)

    def test_a_design_without_all_runs_is_listed_not_ranked(self):
        night = self.plan(50, sizes=[12, 8, 4])
        unlucky = list(night['designs'])[-1]
        nights.run_shard(self.folder, 1, fake_lab.Runner(
            fake_lab.Truth(fake_lab.BAD), lose=lambda job: job['id'] == unlucky and job['task'] == 'answer'))
        entry = nights.merge(self.folder, 1)['rounds'][0]
        self.assertEqual(entry['partly'], [unlucky])
        self.assertNotIn(unlucky, {one['id'] for one in entry['ranking']})
        self.assertEqual(len(entry['used']), 4)

    def test_crashes_count_against_their_design_and_are_listed(self):
        named = {**fake_lab.CONTROLS, 'planted': {'design': PLANTED, 'role': 'idea'}}
        self.plan(40, named=named, sizes=[12, 8, 4])
        key = genome.design_id(PLANTED)
        state = self.rounds(fake_lab.Runner(fake_lab.Truth([*fake_lab.BAD, *GOOD]), fail=lambda job: job['id'] == key))
        self.assertIn(key, state['rounds'][0]['designs'])
        self.assertNotIn(key, state['rounds'][1]['designs'])
        lost = {one['id']: one for one in report.make(self.folder)['failed']}
        self.assertEqual(list(lost), [key])
        self.assertGreaterEqual(lost[key]['failed'], 4)
        self.assertEqual(lost[key]['why'], 'panicked')

    def test_a_round_without_records_stops_the_night_and_says_so(self):
        self.plan(20, sizes=[12, 8, 4])
        nights.run_shard(self.folder, 1, fake_lab.Runner(fake_lab.Truth(), lose=lambda job: True))
        state = nights.merge(self.folder, 1)
        self.assertEqual(len(state['rounds']), 1)
        value = report.make(self.folder)
        self.assertIn(state['stopped'], value['void'])
        self.assertEqual((value['ran'], value['winner'], value['ranking']), (0, None, []))
        self.assertIn('round 1 has no setting', (self.folder / 'report.md').read_text())

    def test_a_shard_started_again_goes_on(self):
        self.plan(20, sizes=[12, 8, 4])
        first = fake_lab.Runner(fake_lab.Truth(), lose=lambda job: job['seed'] % 2 == 0)
        nights.run_shard(self.folder, 1, first)
        path = self.folder / 'round-1' / 'shard-001.jsonl'
        path.write_text(path.read_text() + '{"half a li')  # stopped while writing
        second = fake_lab.Runner(fake_lab.Truth())
        nights.run_shard(self.folder, 1, second)
        self.assertEqual(len(second.jobs), len(first.jobs) // 2)
        self.assertEqual(nights.merge(self.folder, 1)['rounds'][0]['counts']['not_run'], 0)


class CommandLine(Folder):
    """tournament.py itself, with made-up programs as processes."""

    def setUp(self):
        super().setUp()
        self.lab = fake_lab.install(self.folder / 'lab', [*fake_lab.BAD, *GOOD])
        self.old = fake_lab.install(self.folder / 'old', plain=True)
        (self.folder / 'space.json').write_text(json.dumps(wide()))
        (self.folder / 'named').mkdir()
        for name, entry in {**fake_lab.CONTROLS, 'planted': {'design': PLANTED}}.items():
            (self.folder / 'named' / f'{name}.json').write_text(json.dumps(entry))

    def call(self, *arguments, fails=False):
        command = [sys.executable, '-B', str(HERE.parent / 'tournament.py'), *map(str, arguments)]
        result = subprocess.run(command, capture_output=True, text=True, timeout=300)
        self.assertEqual(result.returncode != 0, fails, result.stdout + result.stderr)
        return result.stdout + result.stderr

    def programs(self):
        return '--lab', self.lab, '--baseline-lab', self.old, '--folder', self.folder / 'night'

    def options(self):
        return ('--space', self.folder / 'space.json', '--named', self.folder / 'named', '--night', 3,
                '--sizes', '6,4,3', '--seeds', '1,2,12,30')

    def test_a_small_night_from_plan_to_report(self):
        self.call('night', *self.programs(), *self.options(), '--designs', 12, '--workers', 4)
        value = json.loads((self.folder / 'night' / 'report.json').read_text())
        self.assertEqual((value['asked'], value['ran']), (12, 12))
        self.assertEqual(value['winner'], genome.design_id(PLANTED))
        best = json.loads((self.folder / 'night' / 'best.json').read_text())
        self.assertEqual(best['designs'][0], genome.number(PLANTED))
        # The next night starts from it.
        self.call('plan', '--lab', self.lab, '--baseline-lab', self.old, '--folder', self.folder / 'next',
                  *self.options(), '--designs', 12, '--previous', self.folder / 'night' / 'best.json')

    def test_names_the_lab_does_not_know_stop_before_the_night(self):
        space = {**wide(), 'tasks': {'answer': 1, 'dance': 1}}
        (self.folder / 'space.json').write_text(json.dumps(space))
        said = self.call('plan', *self.programs(), *self.options(), '--designs', 12, fails=True)
        self.assertIn('no task dance', said)
        self.assertFalse((self.folder / 'night' / 'night.json').exists())

    def test_values_the_lab_does_not_know_are_left_out_and_named(self):
        space = wide()
        space['fields']['inbox']['values'].append('dock')
        (self.folder / 'space.json').write_text(json.dumps(space))
        self.call('plan', *self.programs(), *self.options(), '--designs', 40)
        night = nights.read(self.folder / 'night' / 'night.json')
        self.assertIn('inbox = "dock" was not tried: unknown inbox', night['notes'])
        self.assertNotIn('dock', {entry['design'].get('inbox') for entry in night['designs'].values()})

    def test_two_commits_compared(self):
        self.call('compare', '--before-lab', self.old, '--after-lab', self.lab, '--before', '2c5fd08', '--after',
                  'abc12345', '--folder', self.folder / 'two', '--space', self.folder / 'space.json', '--seeds', 6,
                  '--design', json.dumps(PLANTED))
        value = json.loads((self.folder / 'two' / 'report.json').read_text())
        self.assertEqual(value['kind'], 'compare')
        self.assertAlmostEqual(value['compared']['time']['ratio'], 0.3, delta=0.08)
        self.assertEqual([one['task'] for one in value['tasks']], list(fake_lab.SPACE['tasks']))
        # Each kind of question by itself; a kind nobody asked is left out.
        self.assertEqual([one['kind'] for one in value['kinds']], ['allow', 'write'])
        self.assertEqual(value['kinds'][1]['after']['touches'], 9)
        text = (self.folder / 'two' / 'report.md').read_text()
        for part in (report.STAMP, 'Each pair is 2c5fd08 → abc12345', 'Modelled, not real', '| write an answer |'):
            self.assertIn(part, text)


if __name__ == '__main__':
    unittest.main()
