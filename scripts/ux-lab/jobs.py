"""Runs jobs on lab programs: several processes, each with a file of jobs.

A job is one design x task x device x person x seed on one program. The lab
prints one `RECORD {json}` line per job, in order. A job whose process dies or
stands still is tried once more alone, and then counts as a failure of its
design; the jobs behind it go on in a new process. Nothing is left out in
silence: what the time did not allow is counted as not run.
"""
import itertools
import json
import os
from pathlib import Path
import queue
import re
import signal
import subprocess
import tempfile
import threading
import time

import lab

SETTING = ('task', 'device', 'person', 'seed')
PATHS = re.compile(r'(?:/[\w.@+-]+){2,}/')


def setting_of(job):
    return tuple(job[name] for name in SETTING)


def key_of(job):
    return (job['program'], job['id'], *setting_of(job))


def job(program, design_id, design, setting):
    """`design` is None for a commit that has no design to choose."""
    return {'program': program, 'id': design_id, 'design': design, **dict(zip(SETTING, setting))}


def shard_of(jobs, index, count):
    """The jobs of one shard. A lost shard must be fair to all designs, and so
    must a round cut short: with many settings a shard gets whole settings, a
    different task each time; with few it gets whole designs, and the
    baseline's runs, which everything hangs on, go to two shards."""
    if not 1 <= index <= count:
        raise ValueError(f'shard {index}/{count}')
    settings = {setting: at for at, setting in enumerate(dict.fromkeys(map(setting_of, jobs)))}
    designs = {key: at for at, key in enumerate(dict.fromkeys(one['id'] for one in jobs if one['program'] != 'baseline'))}
    mine, whole_settings = index - 1, len(settings) >= 2 * count

    def here(one):
        at = settings[setting_of(one)]
        if whole_settings:
            return (at + at // count) % count == mine
        if one['program'] == 'baseline':
            return mine in (at % count, (at + 1) % count)
        return designs[one['id']] % count == mine
    return [one for one in jobs if here(one)]


def batches(jobs, size):
    """Jobs of one program that follow each other, in the order given: what
    comes first is done first when the time runs out."""
    for _, run in itertools.groupby(jobs, key=lambda one: one['program']):
        run = list(run)
        yield from (run[at:at + size] for at in range(0, len(run), size))


def scrub(line):
    """A line of a crash for a public report: no folders of the machine."""
    return ''.join(c for c in PATHS.sub('', line) if c.isprintable()).strip()[:200]


def reason(output):
    """What a dead process said last, starting from its panic."""
    lines = [line for line in output if line.strip() and 'RUST_BACKTRACE' not in line]
    for index, line in enumerate(lines):
        if 'panicked at' in line:
            return scrub(' '.join(lines[index:index + 2]))
    return scrub(lines[-1]) if lines else 'no output'


class Runner:
    """`programs` maps a program's name to its lab folder; `repeats` is the
    share of questions that several agents ask in the same words."""

    def __init__(self, programs, workers=None, batch=8, job_seconds=600, minutes=None, repeats=0.0):
        self.programs = {name: Path(folder).resolve() for name, folder in programs.items()}
        self.workers = workers or os.cpu_count() or 1
        self.batch = batch
        self.job_seconds = job_seconds
        self.every = {'repeats': repeats} if repeats else {}
        self.deadline = time.monotonic() + minutes * 60 if minutes else None

    def left(self):
        return float('inf') if self.deadline is None else self.deadline - time.monotonic()

    def run(self, jobs, take):
        """Runs `jobs` and hands each record to `take`, one at a time.
        Returns how many were not run because the time was over."""
        work = queue.SimpleQueue()
        for batch in batches(jobs, self.batch):
            work.put(batch)
        lock = threading.Lock()
        done, broken = [0], []

        def record(one, result):
            with lock:
                take({**result, **{name: one[name] for name in ('program', 'id', *SETTING)}})
                done[0] += 1

        def serve():
            try:
                while self.left() > 0 and not broken:
                    try:
                        batch = work.get_nowait()
                    except queue.Empty:
                        return
                    self.finish(batch, record)
            except Exception as error:  # ends the run below, in the thread that waits
                broken.append(error)

        threads = [threading.Thread(target=serve) for _ in range(self.workers)]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join()
        if broken:
            raise RuntimeError(f'the runner broke: {broken[0]}') from broken[0]
        return len(jobs) - done[0]

    def finish(self, batch, record):
        """One batch to its end, however many processes that takes."""
        rest, tries = list(batch), {}
        while rest and self.left() > 0:
            first = rest[0]
            again = tries.get(key_of(first), 0)
            ran, why = self.process([first] if again else rest, record, retried=bool(again))
            rest = rest[ran:]
            if why is None:
                continue
            if not rest or why == 'time is over':
                return
            bad = rest[0]
            tries[key_of(bad)] = tries.get(key_of(bad), 0) + 1
            if tries[key_of(bad)] == 2:
                record(bad, {'failed': why, 'done': False})
                rest = rest[1:]

    def process(self, jobs, record, retried):
        """One lab process. Returns the number of jobs it recorded and why it
        ended early, None when it did all."""
        program = jobs[0]['program']
        with tempfile.TemporaryDirectory(prefix='ux-jobs-') as folder:
            path = Path(folder) / 'jobs.jsonl'
            path.write_text(''.join(
                json.dumps({'design': one['design'], **dict(zip(SETTING, setting_of(one))), **self.every}) + '\n'
                for one in jobs), encoding='utf-8')
            process = lab.start(self.programs[program], {'YEBISU_UX_JOBS': str(path)},
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL,
                                start_new_session=True)
            return self.read(process, jobs, record, retried)

    def read(self, process, jobs, record, retried):
        stopped, ran, tail = [], 0, []

        def stop(why):
            stopped.append(why)
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass

        def watch():
            left = self.left()
            late = left < self.job_seconds
            timer = threading.Timer(max(min(left, self.job_seconds), 0.01), stop,
                                    ['time is over' if late else f'no record within {self.job_seconds:.0f} s'])
            timer.daemon = True
            timer.start()
            return timer

        timer, begun = watch(), time.monotonic()
        wrong = None
        try:
            for raw in process.stdout:
                line = raw.decode('utf-8', 'replace').rstrip('\n')
                at = line.find('RECORD {')
                if at < 0:
                    tail = [*tail[-39:], line]
                    continue
                timer.cancel()
                if ran == len(jobs):
                    raise RuntimeError('the lab printed more records than it was given jobs')
                try:
                    result = json.loads(line[at + len('RECORD '):])
                except (ValueError, RecursionError):  # also numbers and lists without end
                    wrong = 'a record that is not JSON'
                    break
                asked = setting_of(jobs[ran])
                if tuple(result.get(name) for name in SETTING) != asked:
                    wrong = 'a record of another job'
                    break
                if 'error' in result:  # the lab itself says that the job broke
                    result = {'failed': scrub(str(result['error'])), 'done': False}
                now = time.monotonic()
                result['wall'] = round(now - begun, 3)
                if retried:
                    result['retried'] = True
                record(jobs[ran], result)
                ran, begun, tail = ran + 1, now, []
                timer = watch()
        except BaseException:
            stop('the runner broke')
            raise
        finally:
            timer.cancel()
            if wrong:
                stop(wrong)
            process.stdout.close()
            code = process.wait()
        if ran == len(jobs) and not wrong:
            return ran, None
        if stopped:
            return ran, stopped[0]
        return ran, f'{reason(tail)} (exit {code})'
