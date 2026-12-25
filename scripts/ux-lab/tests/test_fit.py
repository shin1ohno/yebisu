"""The fit against made-up people whose numbers are known."""
import json
import math
from pathlib import Path
import sys
import tempfile
import unittest

import numpy

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE.parent)]

import fit  # noqa: E402
import gaps  # noqa: E402

PRIORS = json.loads(gaps.PUBLIC.read_text(encoding='utf-8'))
PUBLIC, SPREAD = fit.public_of(PRIORS, 'desk_expert'), fit.spread_of(PRIORS, 'desk_expert')
# Two tasks on the two designs, as gaps of the lab's table.
KINDS = {('one', 'old'): ['asked>scroll', 'scroll>open', 'open>key'], ('one', 'new'): ['asked>answer'],
         ('ten', 'old'): ['start>scroll', 'scroll>open', *['open>key', 'key>open'] * 9, 'open>key'],
         ('ten', 'new'): ['start>answer', *['answer>answer'] * 9]}


def play(theta, rounds, table, seed, noise=1.0):
    """Runs of a person whose numbers are `theta`, with the lab's own noise."""
    luck, found = numpy.random.default_rng(seed), []
    for (job, which), kinds in KINDS.items():
        for round_ in range(1, rounds + 1):
            for kind in kinds:
                found.append(gaps.Gap(1.0, kind, None, (job, which, round_)))
    data = fit.Data(found, table)
    middle = data.seconds(numpy.asarray(theta), PUBLIC)[0] * numpy.exp(data.shift)
    for gap, seconds, spread in zip(data.gaps, middle, data.noise):
        gap.seconds = float(seconds * math.exp(noise * spread * luck.normal()))
    return data.gaps


class Fit(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.table = gaps.load_table()

    def fitted(self, found):
        return fit.fit(fit.Data(found, self.table), PUBLIC, SPREAD)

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

    def test_intervals_hold_what_they_say(self):
        luck = numpy.random.default_rng(1)
        inside, off = [], []
        for owner in range(60):
            theta = luck.normal(size=5) * SPREAD
            fitted = self.fitted(play(theta, 3, self.table, owner))
            inside.append(numpy.abs(fitted.theta - theta) <= fit.Z90 * fitted.sd)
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
        checked = fit.leave_out(found, self.table, PUBLIC, SPREAD)
        self.assertEqual(set(checked), {'one', 'ten'})
        for task, one in checked.items():
            self.assertLess(one['fitted'][0], one['public'][0], task)


class Files(unittest.TestCase):
    def test_a_person_file_has_every_number_the_lab_reads(self):
        table = gaps.load_table()
        fitted = fit.fit(fit.Data(play([0.0, 0.0, -0.3, 0.3, 0.0], 3, table, 2), table), PUBLIC, SPREAD)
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
            found, runs, minutes = fit.load([one, two])
        self.assertEqual((len(found), runs, minutes), (4, 2, 0))


class Gaps(unittest.TestCase):
    def test_noticing_begins_with_the_question(self):
        run = {'job': 'one', 'which': 'old', 'round': 1, 'touches': [
            [1000, 'scroll', 150, 400, ''], [4000, 'asked', None, None, 'a/t1'],
            [9000, 'tap', 150, 300, 'sidebar-core-agent-a-t1'], [13000, 'key', None, None, '']]}
        found = gaps.gaps_of(run)
        self.assertEqual([(gap.kind, gap.seconds) for gap in found], [('asked>open', 5.0), ('open>key', 4.0)])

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


if __name__ == '__main__':
    unittest.main()
