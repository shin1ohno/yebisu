"""The sealed runs from end to end, on made-up labs without the room of
jail.py. The room needs root: `room.py` beside this file tries it."""
import contextlib
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import types
import unittest
from unittest import mock

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent)]

import jail  # noqa: E402
import lab as labs  # noqa: E402
import sealed  # noqa: E402
import situations  # noqa: E402
import vault  # noqa: E402

#: A lab whose app needs `how['factor']` times the time and touches, and does
#: what `how` says besides.
PROGRAM = '''#!{python}
import json, os, random, sys
how = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'how.json')))
print()
if sys.argv[1].endswith('describe'):
    if 'YEBISU_UX_DESIGNS' in os.environ:
        for line in open(os.environ['YEBISU_UX_DESIGNS']):
            if set(json.loads(line)) - {{'inbox'}}:
                print('REFUSED ' + json.dumps({{'design': line, 'why': 'unknown field'}}))
    else:
        agent = {{'app': 'claude', 'title': 'Reads', 'past': ['a'], 'plan': [{{'do': 'work', 'secs': 9, 'lines': ['b']}}]}}
        space = {{'name': 'api', 'folder': '/home/owner/src/api', 'tabs': [[agent], [dict(agent, title='Asks')]]}}
        host = {{'name': os.environ['YEBISU_UX_SETUP'].split(':')[1], 'rtt_ms': 9, 'spaces': [space], 'down': []}}
        print('SETUP ' + json.dumps({{'fleet': {{'hosts': [host]}}}}))
    print('DESIGN {{}}')
    sys.exit()
for count, line in enumerate(open(os.environ['YEBISU_UX_JOBS'])):
    job = json.loads(line)
    setup = json.load(open(job['setup']))
    if how.get('dies') is not None and count == how['dies']:
        sys.exit('killed, and the fleet was ' + json.dumps(setup))
    if how.get('plain') and job['design'] is not None:
        sys.exit('this commit has no designs')
    luck = random.Random(f"{{job['seed']}} {{setup['fleet']['hosts'][0]['name']}}")
    seconds = luck.uniform(10, 40) * how.get('factor', 1) + how.get('drift', 0)
    record = {{'design': job['name'], 'done': True, 'seconds': seconds, 'idle_seconds': 0, 'taps': round(20 * how.get('factor', 1)),
              'keys': 0, 'scrolls': 0, 'missed': 0, 'errors': {{'wrong_answer': how.get('wrong', 0)}},
              'steps': [['look', seconds]], **{{name: job[name] for name in ('task', 'device', 'person', 'seed')}}}}
    record.update(how.get('says', {{}}))
    if how.get('forges'):
        print('RECORD ' + json.dumps(dict(record, task='clear-ten', seconds=0.1)), flush=True)
    print('RECORD ' + json.dumps(record), flush=True)
'''
SITUATIONS = '''
import situations as s


def secret_kind(number):
    def build(rng, base):
        here = s.Situation(base('notice-one'), rng)
        case = s.command('claude', f'make hidden-{number}', 'why', 'make', '/home/owner/src/api', 'yes')
        return here.asks(here.others()[0], case, 5).answer(60, reading=True)
    return build


KINDS = {f'hush-{number}': secret_kind(number) for number in range(12)}
'''


class Whole(unittest.TestCase):
    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.at = Path(held.name).resolve()
        self.private = self.at / 'set'
        (self.at / 'mine.py').write_text(SITUATIONS)
        self.how = {}
        self.build_lab('base')

        def plain(folder, variables, room, test, **options):
            command, ours = labs.invocation(folder, variables, test)
            del ours['LD_PRELOAD']
            self.environment = {'PATH': os.environ['PATH'], **ours}
            return subprocess.Popen(command, env=self.environment, **options)

        def program(commit, trusted, seed_from=None):
            return self.at / ('base' if seed_from is None else commit)
        for target, name, value in (
                (labs, 'start_jailed', plain), (jail, 'give', lambda descriptor: None), (sealed, 'program', program),
                (sealed, 'trusted_checkout', lambda commit: None), (sealed, 'room_holds', lambda hidden: None),
                (labs, 'commit_of', lambda revision: revision), (sealed.submission, 'check', self.reads)):
            patch = mock.patch.object(target, name, value)
            patch.start()
            self.addCleanup(patch.stop)

    def reads(self, trusted, commit, digest):
        self.read = (trusted, commit, digest)

    def build_lab(self, name, **how):
        folder = self.at / name
        folder.mkdir(exist_ok=True)
        (folder / 'how.json').write_text(json.dumps(how))
        (folder / 'lab').write_text(PROGRAM.format(python=sys.executable))
        (folder / 'lab').chmod(0o755)
        return name

    def call(self, *arguments):
        """(standard output, standard error, why it was refused)"""
        out, err, why = io.StringIO(), io.StringIO(), None
        with mock.patch.object(sys, 'argv', ['sealed.py', *map(str, arguments)]), contextlib.redirect_stdout(out), \
                contextlib.redirect_stderr(err):
            try:
                sealed.main()
            except SystemExit as end:
                why = str(end.code)
        return out.getvalue(), err.getvalue(), why

    def make(self, *more):
        out, err, why = self.call('make', '--folder', self.private, '--situations', self.at / 'mine.py', '--lab-from', 'L',
                                  '--workers', 2, '--seeds', 5, '--people', 1, *more)
        self.assertIsNone(why)
        self.assertIn('hush-3', err)
        return json.loads(out)

    def run_commit(self, commit, *more):
        return self.call('run', '--folder', self.private, '--commit', commit, '--workers', 2, *more)

    def used(self):
        return vault.Vault.count(vault.Vault(self.private).settle())

    def test_the_answer_is_totals_and_nothing_else(self):
        line = self.make()
        self.assertEqual((line['situations'], line['setups'], line['runs_each']), (12, 60, 60))
        out, err, why = self.run_commit(self.build_lab('third', factor=0.3, wrong=0))
        self.assertIsNone(why)
        told = json.loads(out)
        self.assertEqual(set(told), {'run', 'of', 'commit', 'design', 'against', 'totals', 'log'})
        self.assertEqual(set(told['totals']), {'runs_each', 'time', 'touches', 'errors', 'missed', 'goal', 'goal_shown', 'verdict'})
        self.assertEqual((told['run'], told['of'], told['totals']['time']['ratio'], told['totals']['touches']['ratio']),
                         (1, 5, 0.3, 0.3))
        self.assertEqual(told['totals']['errors'], {'before': 0.0, 'after': 0.0})
        self.assertEqual((told['totals']['goal_shown'], told['totals']['verdict']), (True, 'the goal is shown'))
        for word in ('hush', 's0', 'pro13', 'desk', 'hidden'):
            self.assertNotIn(word, out)
        self.assertEqual(self.read, ('L', 'third', None))
        # What the program saw: no variable of ours, no folder of the set.
        self.assertEqual(set(self.environment), {'PATH', 'TZ', 'LANG', 'YEBISU_UX_JOBS'})
        self.assertTrue(self.environment['YEBISU_UX_JOBS'].startswith('/dev/fd/'))

    def test_the_same_app_and_a_worse_one(self):
        self.make()
        same = json.loads(self.run_commit(self.build_lab('same', plain=True), '--design', '{}')[0])['totals']
        self.assertEqual((same['time'], same['verdict']), ({'ratio': 1.0, 'low': 1.0, 'high': 1.0}, 'no difference shown'))
        self.assertFalse(same['goal_shown'])
        worse = json.loads(self.run_commit(self.build_lab('worse', factor=1.5, wrong=1))[0])['totals']
        self.assertEqual((worse['verdict'], worse['errors']), ('worse', {'before': 0.0, 'after': 1.0}))
        # Fast, but wrong: never the goal.
        fast = json.loads(self.run_commit(self.build_lab('fast', factor=0.2, wrong=1))[0])['totals']
        self.assertEqual((fast['verdict'], fast['goal']), ('worse', {'time': True, 'touches': True, 'errors': False}))

    def test_five_runs_and_no_sixth(self):
        self.make()
        for number in range(5):
            out, _, why = self.run_commit(self.build_lab(f'c{number}', factor=1 + number / 10))
            self.assertIsNone(why)
            self.assertEqual(json.loads(out)['run'], number + 1)
        out, _, why = self.run_commit(self.build_lab('c5'))
        self.assertEqual(out, '')
        self.assertIn('5 runs were made on this set', why)
        # Asking again for a run that was made gives the same answer, and costs nothing.
        out, _, why = self.run_commit('c2')
        self.assertEqual((json.loads(out)['run'], why), (3, None))
        log, err, _ = self.call('log', '--folder', self.private)
        self.assertEqual([json.loads(line)['kind'] for line in log.splitlines()], ['set', *['run'] * 5])
        self.assertIn('5 of 5 runs are used', err)
        self.assertNotIn('hush', log)

    def test_what_ends_before_the_first_record_does_not_count(self):
        self.make()
        out, _, why = self.run_commit(self.build_lab('good'), '--design', '{"no_such_field": 1}')
        self.assertEqual((out, self.used()), ('', 0))
        self.assertIn('does not know this design', why)
        self.build_lab('base', drift=1)
        _, _, why = self.run_commit('good')
        self.assertIn('does not repeat its own records', why)
        self.build_lab('base')
        _, _, why = self.run_commit('good', '--last', 'f' * 64)
        self.assertIn('older or newer', why)
        with mock.patch.object(sealed.Runner, 'process', side_effect=RuntimeError('the machine went away')), \
                self.assertRaises(RuntimeError):
            self.run_commit('good')
        self.assertEqual(self.used(), 0)
        last = vault.Vault(self.private).entries()[-1]['hash']
        self.assertEqual(json.loads(self.run_commit('good', '--last', last)[0])['run'], 1)

    def test_a_run_that_breaks_off_after_a_record_counts(self):
        self.make()
        real, seen = sealed.Runner.process, []

        def process(runner, jobs, record, retried):
            if jobs[0]['program'] == 'mine' and seen:
                raise RuntimeError('the machine went away')
            seen.extend(one for one in jobs if one['program'] == 'mine')
            return real(runner, jobs, record, retried)
        with mock.patch.object(sealed.Runner, 'process', process), self.assertRaises(RuntimeError):
            self.run_commit(self.build_lab('good'), '--workers', 1)
        log = self.call('log', '--folder', self.private)[0].splitlines()
        self.assertEqual((json.loads(log[-1])['totals'], self.used()), (None, 1))
        # The commit may be tried again; that is the second run.
        self.assertEqual(json.loads(self.run_commit('good')[0])['run'], 2)

    def test_a_program_that_dies_loses_and_tells_nobody_what_it_saw(self):
        self.make()
        out, err, why = self.run_commit(self.build_lab('dies', dies=0))
        self.assertIsNone(why)
        self.assertEqual(json.loads(out)['totals']['verdict'], 'worse')
        self.assertEqual(json.loads(out)['totals']['errors']['after'], 1.0)
        self.assertNotIn('make hidden', out + err)

    def test_a_record_the_program_made_up_is_none(self):
        self.make()
        told = json.loads(self.run_commit(self.build_lab('forger', forges=True))[0])['totals']
        self.assertEqual((told['verdict'], told['errors']['after']), ('worse', 1.0))

    def test_a_record_that_no_lab_writes_is_a_failed_run(self):
        """What a program says of itself decides nothing by being absurd, and
        carries nothing out: two numbers of any size would hold a sentence."""
        self.make()
        text = int.from_bytes(b'make hidden-7')
        for number, says in enumerate((
                {'missed': text, 'errors': {'wrong_answer': text}}, {'seconds': -3, 'idle_seconds': 1e9, 'errors': {}},
                {'seconds': float('nan'), 'errors': 'none', 'steps': 5}, {'missed': -1, 'errors': {'wrong_answer': -1}},
                {'taps': True, 'keys': None, 'id': 'x', 'program': 'baseline', 'failed': None})):
            out, _, why = self.run_commit(self.build_lab(f'n{number}', says=says))
            told = json.loads(out)['totals']
            self.assertEqual((why, told['verdict'], told['errors'], told['missed'], told['time']['ratio']),
                             (None, 'worse', {'before': 0.0, 'after': 1.0}, {'before': 0.0, 'after': 0.0}, 3.0), says)

    def test_how_far_a_design_is_lost_is_not_told(self):
        self.make()
        told = json.loads(self.run_commit(self.build_lab('slow', factor=700, says={'taps': 900, 'missed': 777}))[0])['totals']
        self.assertEqual((told['time'], told['touches'], told['missed']['after'], told['verdict']),
                         ({'ratio': 3.0, 'low': 3.0, 'high': 3.0}, {'ratio': 3.0, 'low': 3.0, 'high': 3.0}, 3.0, 'worse'))

    def test_the_sealed_copy_goes_on_where_it_was(self):
        self.make('--throwaway')
        out = json.loads(self.run_commit(self.build_lab('good'))[0])
        self.assertIn('this says nothing', out['throwaway'])
        (self.at / 'elsewhere').mkdir()
        key, file = self.at / 'elsewhere/key', self.at / 'set.sealed'
        _, _, why = self.call('seal', '--folder', self.private, '--to', file, '--key', self.at / 'key', '--new-key')
        self.assertIn('three places', why)
        sealed_copy = json.loads(self.call('seal', '--folder', self.private, '--to', file, '--key', key, '--new-key')[0])
        self.assertEqual(sealed_copy['log'], out['log'])
        back = json.loads(self.call('open', '--from', file, '--folder', self.at / 'back', '--key', key)[0])
        self.assertEqual((back['runs'], back['log']), (1, out['log']))

    def test_a_public_or_a_small_set_is_refused(self):
        def why(source, *more):
            return self.call('make', '--folder', self.private, '--situations', source, '--lab-from', 'L', *more)[2]
        (self.at / 'copy.py').write_bytes((HERE.parent / 'example_situations.py').read_bytes())
        self.assertIn('is public', why(self.at / 'copy.py'))
        (self.at / 'checkout/.git').mkdir(parents=True)
        (self.at / 'checkout/mine.py').write_text(SITUATIONS)
        self.assertIn('inside the repository', why(self.at / 'checkout/mine.py'))
        self.assertIn('at least 12', why(self.at / 'mine.py', '--seeds', 4))
        (self.at / 'mine.py').write_text(SITUATIONS.replace('range(12)', 'range(11)'))
        self.assertIn('at least 12', why(self.at / 'mine.py'))
        self.assertFalse(self.private.exists())


class Plan(unittest.TestCase):
    VALUE = {'seeds': 5, 'people': 2, 'secret': 'x', 'devices': {'a': 'a', 'b': {'name': 'b'}, 'c': 'c'},
             'persons': ['p', 'q'], 'kinds': {f'k{n}': 'notice-one' if n < 6 else 'morning' for n in range(12)},
             'open_weights': {'notice-one': 4, 'morning': 2}}

    def test_every_fleet_meets_different_people(self):
        made = sealed.settings(self.VALUE)
        self.assertEqual(len(made), 12 * 5 * 2)
        for kind in self.VALUE['kinds']:
            mine = [one for one in made if one[0] == kind]
            for seed in range(1, 6):
                self.assertEqual(len({tuple(one[1:3]) for one in mine if one[4] == seed}), 2)
        self.assertEqual(len({one[3] for one in made}), len(made))
        self.assertNotEqual(made, sealed.settings({**self.VALUE, 'secret': 'y'}))

    def test_many_situations_of_one_goal_weigh_no_more(self):
        weights = sealed.weights_of(self.VALUE)
        self.assertAlmostEqual(sum(weights[f'k{n}'] for n in range(6)), 4)
        self.assertAlmostEqual(sum(weights[f'k{n}'] for n in range(6, 12)), 2)

    def test_a_situation_that_cannot_be_counted_is_told(self):
        agent = {'app': 'claude', 'title': 'A', 'past': ['x'], 'plan': [{'do': 'idle'}]}
        space = {'name': 's', 'folder': '/home/owner/src/s', 'tabs': [[dict(agent)], [dict(agent, title='B'), dict(agent)]]}
        here = situations.Situation({'fleet': {'hosts': [{'name': 'h', 'spaces': [space]}]}}, types.SimpleNamespace(
            shuffle=lambda items: None))
        case = situations.command('claude', 'make x', 'why', 'make', '/home/owner/src/s', 'no')
        here.asks(here.others()[0], case).answer(60)
        self.assertEqual((situations.problems(here.setup), here.askers), ([], [['h', 't2']]))
        self.assertEqual(here.meant[0]['option'], 'No, and tell Claude what to do differently (esc)')
        # The agent asks twice: one asker, two answers.
        here.asks(here.others()[0], case, 5).answer(60)
        self.assertEqual((situations.problems(here.setup), len(here.askers)), ([], 1))
        self.assertEqual([step['do'] for step in here.others()[0].agent['plan']], ['ask', 'work', 'ask', 'work'])
        here.setup['goal']['count'] = 3
        here.setup['truth']['agents'].append(['h', 't9'])
        self.assertEqual(len(situations.problems(here.setup)), 2)


if __name__ == '__main__':
    unittest.main()
