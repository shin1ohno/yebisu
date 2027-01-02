"""The statistics keep their promises on truths that are known."""
import math
from pathlib import Path
import random
import sys
import unittest

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent)]

import stats  # noqa: E402


def record(seconds=10.0, taps=4, keys=0, wrong=0, missed=0, done=True, **more):
    return {'seconds': seconds, 'taps': taps, 'keys': keys, 'missed': missed, 'done': done,
            'errors': {'wrong_answer': wrong, 'dead_taps': 9, 'wrong_taps': 9}, **more}


class OneRun(unittest.TestCase):
    def test_ratios_and_differences(self):
        time, taps, errors, missed, ends = stats.compare(record(5, 1, 1, 0, 1), record(10, 2, 2, 1, 0))
        self.assertAlmostEqual(math.exp(time), 0.5)
        self.assertAlmostEqual(math.exp(taps), 0.5)
        self.assertEqual((errors, missed, ends), (-1, 1, 0))

    def test_time_in_which_nothing_was_to_do_does_not_count(self):
        time = stats.compare(record(25, idle_seconds=20), record(35, idle_seconds=20))[0]
        self.assertAlmostEqual(math.exp(time), 1 / 3)

    def test_no_tap_counts_as_half_a_tap(self):
        self.assertAlmostEqual(math.exp(stats.compare(record(taps=0), record(taps=1))[1]), 0.5)
        self.assertEqual(stats.compare(record(taps=0), record(taps=0))[1], 0)

    def test_giving_up_early_is_not_fast(self):
        for lost in (record(1, done=False), {'failed': 'panicked', 'done': False}):
            time, taps, errors, _, ends = stats.compare(lost, record(10))
            self.assertAlmostEqual(math.exp(time), stats.UNFINISHED)
            self.assertAlmostEqual(math.exp(taps), stats.UNFINISHED)
            self.assertEqual((errors, ends), (1, 1))
        # Longer than the penalty stays longer.
        self.assertAlmostEqual(math.exp(stats.compare(record(50, done=False), record(10))[0]), 5)

    def test_two_lost_runs_say_nothing_and_a_rescue_counts(self):
        self.assertEqual(stats.compare(record(1, done=False), record(10, done=False))[:3], (0, 0, 0))
        time, _, errors, _, ends = stats.compare(record(5), record(10, done=False))
        self.assertAlmostEqual(math.exp(time), 0.5)
        self.assertEqual((errors, ends), (-1, -1))


class Samples(unittest.TestCase):
    def test_tasks_weigh_as_told_whatever_their_runs(self):
        rows = [('a', 1, (1.0,) * 5), ('b', 1, (0.0,) * 5), ('b', 2, (0.0,) * 5), ('a', 2, (1.0,) * 5), ('b', 2, (0.0,) * 5)]
        self.assertAlmostEqual(stats.Sample(rows, {'a': 3, 'b': 1}).mean[0], 0.75)

    def test_both_bootstraps_agree(self):
        rng = random.Random(4)
        rows = [(task, seed, tuple(rng.gauss(0.2, 1) for _ in range(5))) for seed in range(12) for task in 'ab']
        fast = stats.judge(stats.Sample(rows, {}), random.Random(1), 4000)
        # One run more on one seed takes the general way.
        slow = stats.judge(stats.Sample([*rows, ('a', 0, rows[0][2])], {}), random.Random(1), 4000)
        for bound in ('low', 'high'):
            self.assertAlmostEqual(fast['time'][bound], slow['time'][bound], delta=0.1)

    def test_one_seed_allows_no_bound(self):
        judged = stats.judge(stats.Sample([('a', 1, (-5.0, -5.0, 0, 0, 0))], {}), random.Random(1))
        self.assertFalse(judged['better'] or judged['no_worse'] or judged['veto'] or judged['worse'])

    def test_no_event_is_not_proof_of_none(self):
        rows = [('a', seed, (0.0, 0.0, 0.0, 0.0, 0.0)) for seed in range(20)]
        high = stats.judge(stats.Sample(rows, {}), random.Random(1))['errors']['high']
        self.assertAlmostEqual(high, math.log(10) / 20)


class Promises(unittest.TestCase):
    """Rates over many made-up nights, with a margin of four standard errors."""

    def rate(self, make, says, seeds, nights=700):
        rng = random.Random(seeds)
        hits = 0
        for night in range(nights):
            rows = []
            for seed in range(seeds):
                luck = rng.gauss(0, 0.2)  # what the tasks of one seed share
                rows += [(task, seed, make(rng, luck)) for task in 'abc']
            hits += says(stats.judge(stats.Sample(rows, {'a': 3}), random.Random(night), 300))
        return hits / nights

    def at_most(self, rate, level, nights=700):
        self.assertLessEqual(rate, level + 4 * math.sqrt(level * (1 - level) / nights))

    @staticmethod
    def null(rng, luck):
        wrong = float((rng.random() < 0.15) - (rng.random() < 0.15))
        return (luck + rng.gauss(0, 0.4), luck / 2 + rng.gauss(0, 0.3), wrong, 0.0, 0.0)

    def test_a_null_design_is_not_better_more_often_than_stated(self):
        for seeds in (6, 24):
            self.at_most(self.rate(self.null, lambda one: one['better'], seeds), 0.10)

    def test_each_bound_holds_as_often_as_stated(self):
        for seeds in (6, 24):
            for name in ('time', 'errors'):
                for says in (lambda one: one[name]['high'] < 0, lambda one: one[name]['low'] > 0):
                    self.at_most(self.rate(self.null, says, seeds), 0.10)

    def test_an_equal_design_is_seldom_taken_out(self):
        for seeds in (6, 24):
            self.at_most(self.rate(self.null, lambda one: bool(one['veto']), seeds), 0.10)
            self.at_most(self.rate(self.null, lambda one: bool(one['early_veto']), seeds), 0.02)

    def test_worse_on_any_of_four_metrics_is_one_test(self):
        self.at_most(self.rate(self.null, lambda one: bool(one['worse']), 24), 0.10)

    def test_real_differences_are_seen(self):
        def fast(rng, luck):
            return (math.log(0.7) + luck + rng.gauss(0, 0.4), math.log(0.8) + rng.gauss(0, 0.3), 0.0, 0.0, 0.0)

        def careless(rng, luck):
            return (luck - 1 + rng.gauss(0, 0.4), -1.0, float(rng.random() < 0.3), 0.0, 0.0)
        self.assertGreater(self.rate(fast, lambda one: one['better'], 24, 100), 0.95)
        self.assertGreater(self.rate(careless, lambda one: one['veto'] == ['errors'], 24, 100), 0.95)
        self.assertLess(self.rate(careless, lambda one: one['better'], 24, 100), 0.05)


class Scores(unittest.TestCase):
    def test_the_goal_is_one_and_errors_cost(self):
        goal = (stats.GOAL['time'], stats.GOAL['taps'], 0, 0, 0)
        self.assertAlmostEqual(stats.score(goal), 1)
        self.assertAlmostEqual(stats.score((*goal[:2], 0.1, 0.05, 0)), 0.7)
        self.assertAlmostEqual(stats.score((*goal[:2], -0.5, -0.5, 0)), 1)  # fewer errors buy no speed

    def test_taps_beyond_the_goal_do_not_pay_for_time(self):
        lopsided = (math.log(0.6), math.log(0.2), 0, 0, 0)
        balanced = (math.log(0.4), math.log(0.5), 0, 0, 0)
        self.assertLess(stats.score(lopsided), stats.score(balanced))


class Effects(unittest.TestCase):
    def test_the_right_fields_get_the_credit(self):
        rng = random.Random(8)
        designs, rows = {}, {}
        for index in range(600):
            design = {name: True for name in ('good', 'idle', 'risky') if rng.random() < 0.5}
            # `twin` mostly goes with `good`, but does nothing itself.
            if rng.random() < (0.8 if 'good' in design else 0.2):
                design['twin'] = True
            designs[index] = design
            time = math.log(0.8) * ('good' in design) + rng.gauss(0, 0.2)
            rows[index] = [time, 0.0, 0.2 * ('risky' in design) + rng.gauss(0, 0.2), 0.0, 0.0]
        found = {one['field']: one for one in
                 stats.effects(designs, rows, [(name, True) for name in ('good', 'idle', 'risky', 'twin', 'never')])}
        self.assertEqual(set(found), {'good', 'idle', 'risky', 'twin'})
        self.assertAlmostEqual(math.exp(found['good']['time']['value']), 0.8, delta=0.04)
        clear = {(name, metric) for name in found for metric in stats.METRICS if found[name][metric]['clear']}
        self.assertEqual(clear, {('good', 'time'), ('risky', 'errors')})

    def test_too_few_designs_say_nothing(self):
        self.assertEqual(stats.effects({1: {'a': True}}, {1: [0.0] * 5}, [('a', True)]), [])


if __name__ == '__main__':
    unittest.main()
