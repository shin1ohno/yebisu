"""The runner against made-up programs: crashes, stand-stills, time limits."""
from pathlib import Path
import sys
import tempfile
import time
import unittest

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent)]

import fake_lab  # noqa: E402
import genome  # noqa: E402
import jobs as work  # noqa: E402

BAD = {'inbox': 'main'}


def plan(count, design=None, task='answer', program='lab'):
    key = genome.design_id(design or {})
    return [work.job(program, key, design, (task, 'pro13', 'desk_expert', seed)) for seed in range(count)]


class Order(unittest.TestCase):
    def shards(self, designs, settings, count):
        """Which (design, setting) pairs each shard gets; the baseline is `None`."""
        jobs = [work.job(program, key, {}, (f't{at % 10}', 'x', 'p', at)) for at in range(settings)
                for program, key in [('baseline', None), *(('lab', key) for key in range(designs))]]
        made = [work.shard_of(jobs, index, count) for index in range(1, count + 1)]
        self.assertEqual({work.key_of(one) for shard in made for one in shard}, {work.key_of(one) for one in jobs})
        self.assertLessEqual(max(map(len, made)) - min(map(len, made)), max(map(len, made)) * 0.35)
        return [{(one['id'], one['seed']) for one in shard} for shard in made]

    def test_a_lost_shard_of_many_designs_costs_whole_designs(self):
        for lost in self.shards(100, 4, 20):
            self.assertEqual(len({key for key, _ in lost} - {None}), 5)
            self.assertEqual(len({pair for pair in lost if pair[0] is not None}), 20)
        # Every baseline run is there twice.
        shards = self.shards(100, 4, 20)
        self.assertEqual(sum((None, 0) in shard for shard in shards), 2)

    def test_a_lost_shard_of_many_settings_costs_whole_settings_of_every_task(self):
        for lost in self.shards(12, 80, 20):
            seeds = {seed for _, seed in lost}
            self.assertEqual((len(seeds), len(lost)), (4, 4 * 13))
            self.assertEqual(len({seed % 10 for seed in seeds}), 4)

    def test_a_shard_that_is_not_there(self):
        with self.assertRaises(ValueError):
            work.shard_of([], 0, 3)

    def test_a_batch_has_one_program_and_nothing_overtakes(self):
        jobs = [*plan(5, program='baseline'), *plan(5)]
        made = list(work.batches(jobs, 3))
        self.assertEqual([one for batch in made for one in batch], jobs)
        self.assertEqual([len(batch) for batch in made], [3, 2, 3, 2])
        for batch in made:
            self.assertEqual(len({one['program'] for one in batch}), 1)

    def test_a_public_reason_names_no_folder(self):
        output = ['running 1 test', "thread 'x' panicked at /home/owner/src/yebisu/crates/a/src/b.rs:3:4:", 'no such row',
                  'note: run with `RUST_BACKTRACE=1`']
        self.assertEqual(work.reason(output), "thread 'x' panicked at b.rs:3:4: no such row")
        self.assertEqual(work.reason([]), 'no output')


class Programs(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.lab = Path(folder.name) / 'lab'

    def run_jobs(self, jobs, **options):
        records = []
        lost = work.Runner({'lab': self.lab}, workers=2, **options).run(jobs, records.append)
        return {work.key_of(one): one for one in records}, lost, len(records)

    def test_every_job_gives_its_record(self):
        fake_lab.install(self.lab)
        jobs = plan(11)
        records, lost, count = self.run_jobs(jobs, batch=4)
        self.assertEqual((set(records), lost, count), ({work.key_of(one) for one in jobs}, 0, 11))
        self.assertTrue(all(one['id'] == jobs[0]['id'] and one['wall'] >= 0 for one in records.values()))

    def test_repeated_questions_are_asked_for_in_every_job_or_in_none(self):
        fake_lab.install(self.lab)
        for options, share in (({}, None), ({'repeats': 0.4}, 0.4)):
            records, _, count = self.run_jobs(plan(3), **options)
            self.assertEqual(([one.get('repeats') for one in records.values()], count), ([share] * 3, 3))

    def test_a_crash_fails_one_design_and_the_rest_goes_on(self):
        fake_lab.install(self.lab, crash=BAD)
        good, bad = plan(6), plan(2, BAD)
        records, lost, count = self.run_jobs([*good[:3], *bad, *good[3:]], batch=8)
        self.assertEqual((lost, count), (0, 8))
        failed = {key for key, one in records.items() if 'failed' in one}
        self.assertEqual(failed, {work.key_of(one) for one in bad})
        why = records[work.key_of(bad[0])]['failed']
        self.assertIn('panicked at view.rs:9:5: index out of bounds', why)
        self.assertNotIn('secret', why)

    def test_a_job_the_lab_calls_broken_fails_without_a_second_try(self):
        fake_lab.install(self.lab, broken=BAD)
        records, lost, count = self.run_jobs([*plan(2), *plan(1, BAD)])
        self.assertEqual((lost, count), (0, 3))
        bad = records[work.key_of(plan(1, BAD)[0])]
        self.assertEqual((bad['failed'], bad['done']), ('design: no such thing', False))

    def test_a_standstill_fails_after_its_time(self):
        fake_lab.install(self.lab, hang=BAD)
        begun = time.monotonic()
        records, lost, count = self.run_jobs([*plan(1), *plan(1, BAD), *plan(3)[1:]], batch=8, job_seconds=1.5)
        self.assertEqual((lost, count), (0, 4))
        self.assertEqual([one['failed'] for one in records.values() if 'failed' in one], ['no record within 2 s'])
        self.assertLess(time.monotonic() - begun, 20)

    def test_a_process_that_dies_now_and_then_loses_nothing(self):
        fake_lab.install(self.lab, stop_after=2)
        records, lost, count = self.run_jobs(plan(7), batch=7)
        self.assertEqual((lost, count), (0, 7))
        self.assertFalse(any('failed' in one for one in records.values()))
        self.assertTrue(any('retried' in one for one in records.values()))

    def test_what_the_time_does_not_allow_is_not_a_failure(self):
        fake_lab.install(self.lab, hang=BAD)
        jobs = [*plan(2), *plan(5, BAD)]
        records, lost, count = self.run_jobs(jobs, batch=1, minutes=2 / 60)
        self.assertEqual((count, lost), (2, 5))
        self.assertFalse(any('failed' in one for one in records.values()))

    def test_a_program_that_is_not_there_ends_the_run(self):
        self.lab.mkdir()
        with self.assertRaisesRegex(RuntimeError, 'the runner broke'):
            self.run_jobs(plan(1))


if __name__ == '__main__':
    unittest.main()
