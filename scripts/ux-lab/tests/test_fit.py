"""The fit against made-up people whose numbers are known, and against runs
that no person made."""
import json
import math
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

import numpy

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE.parent)]

import fit  # noqa: E402
import fitting  # noqa: E402
import foretell  # noqa: E402
import gaps  # noqa: E402

PRIORS = json.loads(gaps.PUBLIC.read_text(encoding='utf-8'))
PUBLIC, SPREAD = fitting.public_of(PRIORS, 'desk_expert'), fitting.spread_of(PRIORS, 'desk_expert')
# Two tasks on the two designs, as gaps of the lab's table.
KINDS = {('one', 'old'): ['asked>scroll', 'scroll>open', 'open>key'], ('one', 'new'): ['asked>answer'],
         ('ten', 'old'): ['start>scroll', 'scroll>open', *['open>key', 'key>open'] * 9, 'open>key'],
         ('ten', 'new'): ['start>answer', *['answer>answer'] * 9]}


def play(theta, rounds, table, seed, noise=1.0):
    """Runs of a person whose numbers are `theta`, with the lab's own noise."""
    luck, found = numpy.random.default_rng(seed), []
    for (job, which), kinds in KINDS.items():
        for fleet in range(1, rounds + 1):
            run = gaps.Run(job, which, fleet)
            found += [gaps.Gap(1.0, kind, None, run) for kind in kinds]
    data = fitting.Data(found, table)
    middle = data.seconds(numpy.asarray(theta), PUBLIC)[0] * numpy.exp(data.shift)
    for gap, seconds, spread in zip(data.gaps, middle, data.noise):
        gap.seconds = float(seconds * math.exp(noise * spread * luck.normal()))
        gap.run.seconds += gap.seconds
    return data.gaps


# A record as the page left it when a program played it in a browser (tools/play.js).
PLAYED = {'job': 'one', 'which': 'new', 'round': 0, 'seconds': 3, 'taps': 1, 'scrolls': 0, 'wrong': 0,
          'at': '2026-12-25T09:09:40.417Z', 'size': '1273x882', 'design': 'cards-1', 'cut': 0,
          'touches': [[-16500, 'asked', None, None, 'work-pro/t2'],
                      [1357, 'tap', 32, 322, 'attention-answer-work-pro-t2-3'],
                      [2985, 'answered', None, None, 'work-pro/t2']]}


def records_of(found, table, seconds=None):
    """The gaps of `play` as records of the page; `seconds` gives a gap other
    times than the person's."""
    names = {'open': 'sidebar-core-agent-a-t1', 'answer': 'attention-answer-a-t1-1'}
    records, begun = {}, {}
    for gap in found:
        run, act = gap.run, gap.kind.split('>')[1]
        asks = table['asks'][f'{run.job}/{run.fleet}']
        if run not in records:
            begun[run] = 5000 if run.job == 'one' else 0
            touches = [[begun[run] or -900, 'asked', None, None, who] for who in asks]
            records[run] = {'job': run.job, 'which': run.which, 'round': run.fleet - 1, 'touches': touches, 'cut': 0}
        last = max(begun[run], records[run]['touches'][-1][0])
        at = last + round(1000 * (seconds(gap) if seconds else gap.seconds))
        kind = act if act in ('key', 'scroll') else 'tap'
        records[run]['touches'].append([at, kind, None, None, names.get(act, '')])
        records[run]['seconds'] = round((at - begun[run]) / 1000, 1)
    return list(records.values())


def written(folder, name, value):
    path = Path(folder) / name
    path.write_text(json.dumps(value), encoding='utf-8')
    return str(path)


def program(*arguments):
    return subprocess.run([sys.executable, str(HERE.parent / 'fit.py'), *arguments], capture_output=True, text=True)


class Fit(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.table = gaps.load_table()

    def fitted(self, found):
        return fitting.fit(fitting.Data(found, self.table), PUBLIC, SPREAD)

    def test_nothing_seen_is_the_public_person(self):
        fitted = self.fitted([])
        self.assertTrue(numpy.allclose(fitted.theta, 0))
        self.assertTrue(numpy.allclose(fitted.sd, SPREAD))
        self.assertTrue(numpy.allclose(fitted.learned, 0))

    def test_little_moves_little_and_much_moves_far(self):
        slow = [0.0, 0.0, -0.4, 0.5, 0.0]
        few, many = ([self.fitted(play(slow, rounds, self.table, seed)) for seed in range(12)] for rounds in (1, 20))
        eyes, thought = ([numpy.mean([one.theta[at] for one in some]) for some in (few, many)] for at in (2, 3))
        self.assertLess(-0.4, eyes[1])
        self.assertLess(eyes[1], eyes[0])
        self.assertLess(eyes[0], -0.05)
        self.assertGreater(thought[1], thought[0])
        self.assertGreater(thought[0], 0.05)
        self.assertTrue((many[0].sd <= few[0].sd + 1e-9).all())

    def test_wild_work_does_not_blur_the_page(self):
        """Real work scatters as nobody knows what was read; the runs of the
        page keep their own weight beside it."""
        page, luck = play([0.0, 0.0, -0.4, 0.5, 0.0], 3, self.table, 8), numpy.random.default_rng(8)
        work = play([0.0, 0.0, -0.4, 0.5, 0.0], 12, self.table, 9)
        for gap in work:
            gap.run, gap.seconds = None, float(gap.seconds * math.exp(luck.normal()))
        alone, both = self.fitted(page), self.fitted(page + work)
        self.assertLess(abs(both.scale - alone.scale), 0.1)
        self.assertLess(numpy.abs(both.theta - alone.theta).max(), 0.15)
        self.assertTrue((both.sd <= alone.sd * 1.05).all())

    def test_intervals_hold_what_they_say(self):
        luck = numpy.random.default_rng(1)
        inside, off = [], []
        for owner in range(60):
            theta = luck.normal(size=5) * SPREAD
            fitted = self.fitted(play(theta, 3, self.table, owner))
            inside.append(numpy.abs(fitted.theta - theta) <= fitting.Z90 * fitted.sd)
            off.append(fitted.theta - theta)
        cover = numpy.mean(inside, axis=0)
        self.assertTrue((cover >= 0.8).all(), cover)
        self.assertTrue((numpy.abs(numpy.mean(off, axis=0)) < 0.1).all(), numpy.mean(off, axis=0))

    def test_a_break_does_not_make_a_slow_person(self):
        found = play([0.0] * 5, 3, self.table, 5)
        calm = self.fitted(found).theta
        for gap in found[::12]:
            gap.seconds = 45.0
        self.assertLess(numpy.abs(self.fitted(found).theta - calm).max(), 0.12)

    def test_a_task_left_out_is_foretold_better(self):
        found = play([0.2, 0.1, -0.35, 0.4, 0.2], 4, self.table, 9)
        checked = foretell.leave_out(found, self.table, PUBLIC, SPREAD)
        self.assertEqual(set(checked), {'one', 'ten'})
        for task, one in checked.items():
            own, public = (foretell.mean(one[who]['steps'][0]) for who in ('fitted', 'public'))
            self.assertLess(own, public, task)

    def test_whole_seconds_count_what_the_steps_leave_out(self):
        """A question found after a minute is part of the page's seconds: the
        steps do not see it, the whole seconds do."""
        found = play([0.0] * 5, 2, self.table, 4)
        run = next(gap.run for gap in found if gap.run.job == 'one' and gap.run.which == 'new')
        late = next(gap for gap in found if gap.run is run)
        run.seconds += 80.0
        late.seconds, late.out = late.seconds + 80.0, 'late'
        checked = foretell.leave_out(found, self.table, PUBLIC, SPREAD)['one']['public']
        self.assertEqual(len(checked['steps'][0]) + 1, len(checked['whole'][0]))
        self.assertLess(max(checked['steps'][0]), 0.8)
        self.assertGreater(max(checked['whole'][0]), 1.5)


class Files(unittest.TestCase):
    def test_a_person_file_has_every_number_the_lab_reads(self):
        table = gaps.load_table()
        fitted = fitting.fit(fitting.Data(play([0.0, 0.0, -0.3, 0.3, 0.0], 3, table, 2), table), PUBLIC, SPREAD)
        person = fit.person_of(fitted, PUBLIC, PRIORS, 'desk_expert', 'a test', '2026-12-25')
        self.assertEqual(set(person), set(PRIORS))
        self.assertEqual(set(person['shared']), set(PRIORS['shared']))
        self.assertEqual(set(person['types']), {'owner'})
        owner, base = person['types']['owner'], PRIORS['types']['desk_expert']
        self.assertEqual(set(owner), set(base))
        self.assertLess(owner['read_jp_cpm']['value'], base['read_jp_cpm']['value'])
        self.assertGreater(owner['text_s_per_item']['value'], base['text_s_per_item']['value'])
        for number in [*owner.values(), *person['shared'].values()]:
            if isinstance(number, dict) and number['source'] not in ('judgement', 'O1'):
                self.assertLessEqual(set(number), {'value', 'sd', 'source'})
        self.assertIn('O1', person['sources'])

    def test_a_person_file_is_judged_on_runs_no_fit_has_seen(self):
        table, theta = gaps.load_table(), [0.0, 0.0, -0.5, 0.6, 0.0]
        fitted = fitting.fit(fitting.Data(play(theta, 6, table, 2), table), PUBLIC, SPREAD)
        person = fit.person_of(fitted, PUBLIC, PRIORS, 'desk_expert', 'a test', '2026-12-25')
        self.assertTrue(numpy.allclose(foretell.numbers_of(person, 'owner', PUBLIC), fitted.theta, atol=2e-3))
        with tempfile.TemporaryDirectory() as folder:
            file = written(folder, 'owner.json', person)
            said = foretell.judge(file, play(theta, 3, table, 77), table).splitlines()
        within = [int(line.split('runs within ')[1].split(' ')[0]) for line in said[1:]]
        self.assertLess(within[1], within[0], said)

    def test_a_file_is_written_when_the_check_passes(self):
        table = gaps.load_table()
        with tempfile.TemporaryDirectory() as folder:
            # As the page's database gives them: one document a line.
            records = records_of(play([0.1, 0.1, -0.5, 0.6, 0.0], 3, table, 5), table)
            runs = Path(folder) / 'runs.jsonl'
            runs.write_text(''.join(json.dumps({'id': str(at), 'data': one, 'version': 1}) + '\n'
                                    for at, one in enumerate(records)), encoding='utf-8')
            done = program(str(runs), '--out', f'{folder}/owner.json')
            self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
            self.assertNotIn('DO NOT USE', done.stdout)
            person = json.loads((Path(folder) / 'owner.json').read_text(encoding='utf-8'))
        self.assertGreater(person['types']['owner']['mental_s']['value'], 1.2)

    def test_runs_that_no_person_made_are_refused(self):
        """Times drawn at random, and a person's own in another order."""
        table, luck = gaps.load_table(), numpy.random.default_rng(3)
        found = play([0.0] * 5, 4, table, 6)
        shuffled = luck.permutation([gap.seconds for gap in found])
        for name, seconds in (('noise', lambda gap: math.exp(luck.uniform(math.log(0.3), math.log(40.0)))),
                              ('shuffled', lambda gap: shuffled[found.index(gap)])):
            with self.subTest(name), tempfile.TemporaryDirectory() as folder:
                runs, out = written(folder, 'runs.json', records_of(found, table, seconds)), f'{folder}/owner.json'
                done = program(runs, '--out', out)
                self.assertEqual(done.returncode, 1)
                self.assertIn('DO NOT USE THESE NUMBERS', done.stdout)
                self.assertFalse(Path(out).exists())
                self.assertEqual(program(runs, '--out', out, '--unchecked').returncode, 0)
                self.assertIn('UNCHECKED', Path(out).read_text(encoding='utf-8'))

    def test_without_a_second_task_nothing_is_written(self):
        table = gaps.load_table()
        found = [gap for gap in play([0.0] * 5, 3, table, 6) if gap.run.job == 'ten']
        with tempfile.TemporaryDirectory() as folder:
            done = program(written(folder, 'runs.json', records_of(found, table)), '--out', f'{folder}/owner.json')
        self.assertEqual(done.returncode, 1)
        self.assertIn('no check', done.stdout)

    def test_what_tells_nothing_is_told(self):
        """Runs that give nothing to the fit, or less than they could."""
        early = PLAYED
        late = {**PLAYED, 'seconds': 95, 'touches': [[3000, 'asked', None, None, 'work-pro/t2'],
                                                    [95000, 'tap', 32, 322, 'attention-answer-work-pro-t2-3']]}
        silent = {**PLAYED, 'touches': [[500, 'tap', 32, 322, '']]}
        bare = {'job': 'one', 'which': 'new', 'round': 3, 'seconds': 9}
        other = {**PLAYED, 'round': 3}
        table = gaps.load_table()
        with tempfile.TemporaryDirectory() as folder:
            files = fit.Files([written(folder, 'runs.json', [early, late, silent, bare, other])], table)
            done = program(written(folder, 'bare.json', [bare]))
        self.assertEqual(files.runs, 3)
        for words, count in (('before the clock started', 2), ('found late, not noticed', 1), ('without a question', 1),
                             ('without touches', 1), ('ask others than gaps.json knows', 1), ('with a break', 0)):
            self.assertEqual(sum(files.notes[note] for note in files.notes if words in note), count, words)
        self.assertEqual(done.returncode, 1)
        self.assertIn('without touches', done.stderr)

    def test_a_table_for_other_questions_or_another_person_is_told(self):
        with tempfile.TemporaryDirectory() as folder:
            page, mind = Path(folder) / 'fleets.js', Path(folder) / 'answer.rs'
            mind.write_text('one', encoding='utf-8')
            with mock.patch.object(gaps, 'FLEETS', page), mock.patch.object(gaps, 'person_code', lambda: [mind]):
                known = {'fleets': 'x', 'person_code': gaps.digest_of(mind)}
                self.assertEqual(gaps.stale(known), '', 'no page here')
                page.write_text('one', encoding='utf-8')
                known['fleets'] = gaps.digest_of(page)
                self.assertEqual(gaps.stale(known), '')
                page.write_text('two', encoding='utf-8')
                self.assertIn('questions', gaps.stale(known))
                mind.write_text('two', encoding='utf-8')
                self.assertIn('questions of the page and the simulated person', gaps.stale(known))

    def test_the_code_of_the_person_is_found(self):
        self.assertLessEqual({'priors.json', 'answer.rs', 'attend.rs', 'eyes.rs', 'motor.rs'},
                             {path.name for path in gaps.person_code()})

    def test_a_person_does_not_go_into_a_repository(self):
        self.assertTrue(fit.in_repository(HERE / 'owner.json'))
        with tempfile.TemporaryDirectory() as folder:
            self.assertFalse(fit.in_repository(Path(folder) / 'owner.json'))

    def test_one_run_kept_twice_counts_once(self):
        run = {'job': 'ten', 'which': 'new', 'round': 1, 'size': '1376x1032',
               'touches': [[-900, 'asked', None, None, 'a/t1'], [5000, 'tap', 150, 300, 'attention-answer-a-t1-1'],
                           [5200, 'answered', None, None, 'a/t1'], [9000, 'tap', 150, 380, 'attention-answer-a-t2-1']]}
        with tempfile.TemporaryDirectory() as folder:
            one, two = Path(folder) / 'a.json', Path(folder) / 'b.json'
            one.write_text(json.dumps([run]), encoding='utf-8')
            two.write_text(json.dumps(run) + '\n' + json.dumps({**run, 'round': 2}) + '\n', encoding='utf-8')
            files = fit.Files([one, two], gaps.load_table())
        self.assertEqual((len(files.found), files.runs, files.minutes), (4, 2, 0))


class Rounds(unittest.TestCase):
    """The page counts its rounds from 0 and shows `makeFleet(job, round + 1)`."""

    def test_a_record_of_the_page_finds_the_row_of_its_own_question(self):
        table = gaps.load_table()
        gap = gaps.gaps_of(PLAYED, table)[0]
        self.assertEqual((gap.run.fleet, gap.run.other_questions), (1, False))
        self.assertEqual(table['asks']['one/1'], gaps.asks_of(PLAYED))
        self.assertEqual(gaps.row_for(table, gaps.Gap(1.0, 'asked>answer', run=gap.run))[0], 'one/new/1/asked>answer')

    def test_another_question_gets_no_row_of_a_round(self):
        table = gaps.load_table()
        gap = gaps.gaps_of({**PLAYED, 'round': 1}, table)[0]
        self.assertEqual((gap.run.fleet, gap.run.other_questions), (None, True))
        self.assertEqual(gaps.row_for(table, gaps.Gap(1.0, 'asked>answer', run=gap.run))[0], 'one/new/asked>answer')

    @unittest.skipUnless(gaps.FLEETS.exists() and shutil.which('node'), 'needs the page and node')
    def test_the_table_was_made_with_the_fleets_of_the_page(self):
        import owners
        table = gaps.load_table()
        wanted = [(key.split('/')[0], int(key.split('/')[1])) for key in table['asks']]
        for (job, number), fleet in zip(wanted, owners.page_fleets(gaps.FLEETS.parent, wanted)):
            asks = [f'{host["name"]}/t{at + 1}' for host in fleet['hosts']
                    for at, tab in enumerate(tab for space in host['spaces'] for tab in space['tabs'])
                    if any(step['do'] == 'ask' for step in tab[0]['plan'])]
            self.assertEqual(sorted(asks), table['asks'][f'{job}/{number}'], (job, number))

    def test_a_round_played_on_two_ipads_is_two_runs(self):
        table = gaps.load_table()
        again = {**PLAYED, 'touches': [[one[0] + 100 if one[1] == 'tap' else one[0], *one[1:]] for one in PLAYED['touches']]}
        found = gaps.gaps_of(PLAYED, table) + gaps.gaps_of(again, table)
        self.assertEqual(len(foretell.steps_of(found, table, numpy.zeros(5), PUBLIC)), 2)


class Gaps(unittest.TestCase):
    def test_every_step_of_the_third_task_has_a_row_of_its_own(self):
        table = gaps.load_table()
        for one in ('start', 'open', 'scroll'):
            for two in ('open', 'scroll'):
                key, row = gaps.row_for(table, gaps.Gap(1.0, f'{one}>{two}', run=gaps.Run('failed', 'old', 1)))
                self.assertEqual((key, row['n']), (f'failed/{one}>{two}', 0))
        self.assertEqual(gaps.row_for(table, gaps.Gap(1.0, 'key>key', run=gaps.Run('ten', 'old', 1))), (None, None))

    def test_noticing_begins_with_the_question(self):
        run = {'job': 'one', 'which': 'old', 'round': 1, 'touches': [
            [1000, 'scroll', 150, 400, ''], [4000, 'asked', None, None, 'a/t1'],
            [9000, 'tap', 150, 300, 'sidebar-core-agent-a-t1'], [13000, 'key', None, None, '']]}
        found = gaps.gaps_of(run)
        self.assertEqual([(gap.kind, gap.seconds) for gap in found], [('asked>open', 5.0), ('open>key', 4.0)])

    def test_a_question_there_before_the_start_has_no_noticing(self):
        table = gaps.load_table()
        gap = gaps.gaps_of(PLAYED, table)[0]
        self.assertEqual((gap.kind, gap.seconds, gap.out), ('ready>answer', 1.357, None))
        _, row = gaps.row_for(table, gap)
        _, after = gaps.row_for(table, gaps.Gap(1.0, 'asked>answer', run=gap.run))
        self.assertEqual((row['notice'], row['n'], row['read']), (0.0, 0, after['read']))
        self.assertEqual(fitting.Data([gap], table).limits[0], fitting.KIND_BY_HAND)

    def test_a_question_found_late_is_marked_and_kept(self):
        table = gaps.load_table()

        def first(which, fleet, seconds, name):
            asks = table['asks'][f'one/{fleet}'][0]
            return gaps.gaps_of({'job': 'one', 'which': which, 'round': fleet - 1, 'seconds': seconds, 'touches': [
                [4000, 'asked', None, None, asks], [4000 + 1000 * seconds, *name]]}, table)[0]
        card, row = ('tap', 150, 300, 'attention-answer-a-t1-1'), ('scroll', 150, 400, '')
        self.assertIsNone(first('new', 1, 9, card).out)
        self.assertEqual(first('new', 1, 30, card).out, 'late')
        self.assertEqual(first('new', 1, 109, card).out, 'late')
        self.assertIsNone(first('old', 1, 4, row).out)
        # Some in the lab miss the row of a space on today's design, nobody a card.
        self.assertEqual(table['late']['one/new'][0], 0)
        self.assertGreater(table['late']['one/old'][0], 0)
        self.assertIsNone(first('old', 2, 4, row).out)
        # What nobody in the lab noticed was found by looking, however soon.
        table['late']['one/old/2'] = [8, 8]
        self.assertEqual(first('old', 2, 4, row).out, 'late')

    def test_a_break_is_marked_and_kept(self):
        run = {'job': 'ten', 'which': 'new', 'round': 0, 'seconds': 205, 'touches': [
            [5000, 'tap', 150, 300, 'attention-answer-a-t1-1'], [204000, 'tap', 150, 420, 'attention-answer-a-t2-1']]}
        found = gaps.gaps_of(run, gaps.load_table())
        self.assertEqual([gap.out for gap in found], [None, 'break'])
        self.assertAlmostEqual(found[0].run.rest, 1.0)

    def test_questions_may_stand_beside_the_touches(self):
        run = {'job': 'one', 'which': 'old', 'round': 1, 'asked': [[4000, 'a/t1']], 'answered': [[13100, 'a/t1', '1']],
               'touches': [[9000, 'tap', 150, 300, 'sidebar-core-agent-a-t1'], [13000, 'key', None, None, '']]}
        self.assertEqual([gap.kind for gap in gaps.gaps_of(run)], ['asked>open', 'open>key'])

    def test_the_way_of_the_finger_is_known_between_two_places(self):
        run = {'job': 'ten', 'which': 'new', 'round': 1, 'touches': [
            [5000, 'tap', 150, 300, 'attention-answer-a-t1-1'], [9000, 'tap', 150, 420, 'attention-answer-a-t2-1'],
            [12000, 'key', None, None, ''], [15000, 'tap', 150, 420, 'attention-answer-a-t3-1']]}
        first, second, third, last = gaps.gaps_of(run)
        self.assertIsNone(first.bits)
        self.assertAlmostEqual(second.bits, 2.0)
        self.assertIsNone(third.bits)
        self.assertIsNone(last.bits)

    def recording(self, touches, changes=()):
        return {'what': gaps.RECORDING, 'version': gaps.RECORDING_VERSION, 'window': [1376, 1032],
                'parts': [[0, 20000], [30000, 330000]], 'touches': touches, 'changes': list(changes), 'pauses': []}

    def test_real_work_has_no_names_and_says_how_far_off_it_is(self):
        recording = self.recording(
            [[1000, 'tap', 'sidebar', 0, 120], [5000, 'key', 'keyboard', 0, 30], [31000, 'tap', 'sidebar', 1, 17],
             [34000, 'tap', 'sidebar', 1, 17], [134000, 'tap', 'screen', 1, 17]], [[1300, 100, 'terminal', 70]])
        found = gaps.gaps_at_work(recording)
        self.assertEqual([(gap.kind, gap.seconds, gap.run, gap.out) for gap in found],
                         [('open>key', 4.0, None, None), ('open>open', 3.0, None, None),
                          ('open>other', 100.0, None, 'break')])
        self.assertAlmostEqual(found[0].wait, 0.4 + gaps.REACTION)
        self.assertAlmostEqual(found[0].blur, 0.1237, places=3)
        self.assertEqual({gap.bits for gap in found}, {None})
        with tempfile.TemporaryDirectory() as folder:
            files = fit.Files([written(folder, 'work.json', recording)], gaps.load_table())
            old = program(written(folder, 'old.json', {**recording, 'version': 1}))
        self.assertAlmostEqual(files.minutes, 320 / 60)
        self.assertEqual(sum(files.notes.values()), 1)
        self.assertIn('another version', old.stderr)

    def test_real_work_moves_the_numbers_less_than_the_page(self):
        table = gaps.load_table()
        slow = play([0.0, 0.0, -0.4, 0.5, 0.0], 4, table, 3)
        page = fitting.fit(fitting.Data(slow, table), PUBLIC, SPREAD)
        for gap in slow:
            gap.run = None
        work = fitting.fit(fitting.Data(slow, table), PUBLIC, SPREAD)
        self.assertLess(abs(work.theta[3]), abs(page.theta[3]))
        self.assertGreater(work.sd[3], page.sd[3])


if __name__ == '__main__':
    unittest.main()
