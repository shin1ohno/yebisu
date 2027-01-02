"""A made-up lab for the tests: a truth with noise instead of an app.

As a module it makes records in the process; `install` writes it as the
program of a lab folder, which reads YEBISU_UX_JOBS like the real one.
"""
import json
import math
import os
from pathlib import Path
import random
import sys
import time

DEFAULTS = {
    'inbox': 'none', 'answer_on_card': False, 'question_lines': 2, 'button_height': 44.0, 'oldest_first': False,
    'next_bar': False, 'auto_advance': False, 'hidden_waiting': False, 'tiny_targets': False,
}
SPACE = {
    'fields': {
        'inbox': {'values': ['none', 'sidebar', 'main']},
        'answer_on_card': {'values': [False, True], 'needs': {'inbox': ['sidebar', 'main']}},
        'question_lines': {'values': [1, 2, 3, 4, 6], 'needs': {'inbox': ['sidebar', 'main']}},
        'button_height': {'values': [36, 44, 52, 60], 'needs': {'answer_on_card': [True]}},
    },
    'never': ['hidden_waiting', 'tiny_targets'],
    'tasks': {'answer': 4, 'clear-ten': 3, 'catch-up': 2, 'find': 1, 'compare': 1},
    'first_round': ['answer', 'clear-ten'],
    'devices': ['pro13', 'mini', 'split'],
    'persons': ['desk_expert', 'couch_thumbs'],
}
CONTROLS = {
    'hidden-waiting': {'design': {'hidden_waiting': True}, 'role': 'control'},
    'tiny-targets': {'design': {'tiny_targets': True}, 'role': 'control'},
}
BAD = [{'when': {'hidden_waiting': True}, 'time': 1.4, 'missed': 0.8},
       {'when': {'tiny_targets': True}, 'time': 1.15, 'errors': 0.5}]
WORK = {'answer': (20, 4), 'clear-ten': (120, 24), 'catch-up': (60, 12), 'find': (15, 7), 'compare': (30, 9)}


class Truth:
    """`rules`: what a design with the fields `when` does to time and taps
    (factors) and to errors and missed agents (more a run)."""

    def __init__(self, rules=(), noise=0.25, errors=0.1):
        self.rules, self.noise, self.errors = list(rules), noise, errors

    def of(self, design):
        full = {**DEFAULTS, **(design or {})}
        result = {'time': 1.0, 'taps': 1.0, 'errors': self.errors, 'missed': 0.02}
        for rule in self.rules:
            if all(full[name] == value for name, value in rule['when'].items()):
                for name in ('time', 'taps'):
                    result[name] *= rule.get(name, 1.0)
                for name in ('errors', 'missed'):
                    result[name] += rule.get(name, 0.0)
        return result

    def record(self, job):
        setting = '/'.join(str(job[name]) for name in ('task', 'device', 'person', 'seed'))
        shared = random.Random(setting)
        text = json.dumps({**DEFAULTS, **(job['design'] or {})}, sort_keys=True)
        # Today's app in another commit is another program: it has its own luck.
        own = random.Random(f'{setting} {text} {job.get("program", "")} {job["design"] is None}')
        truth = self.of(job['design'])
        seconds, taps = WORK[job['task']]
        seconds *= truth['time'] * math.exp(shared.gauss(0, 0.4) + own.gauss(0, self.noise))
        taps = taps * truth['taps'] * math.exp(own.gauss(0, self.noise / 2))
        wrong = own.random() < truth['errors']
        return {'design': '…', 'task': job['task'], 'device': job['device'], 'person': job['person'],
                'seed': job['seed'], **({'repeats': job['repeats']} if job.get('repeats') else {}), 'done': True, 'seconds': seconds, 'taps': round(taps * 0.6),
                'keys': round(taps * 0.4), 'scrolls': 0,
                'errors': {'wrong_answer': int(wrong), 'wrong_agent': 0, 'stray_keys': 0, 'dead_taps': 1, 'wrong_taps': 0},
                'missed': int(own.random() < truth['missed']), 'notice_seconds': [1.0],
                'answers': [{'kind': 'allow', 'seconds': seconds / 2, 'touches': 2},
                            {'kind': 'write', 'seconds': seconds / 2, 'touches': 9}],
                'steps': [['look', seconds / 2], ['tap', seconds / 4], ['look', seconds / 4]]}


class Runner:
    """Takes the place of `jobs.Runner`, without processes. `lose(job)` says
    which runs the time does not allow, `fail(job)` which crash."""

    def __init__(self, truth, lose=lambda job: False, fail=lambda job: False):
        self.truth, self.lose, self.fail = truth, lose, fail
        self.jobs = []

    def run(self, jobs, take):
        lost = 0
        for job in jobs:
            self.jobs.append(job)
            if self.lose(job):
                lost += 1
                continue
            record = {'failed': 'panicked', 'done': False} if self.fail(job) else self.truth.record(job)
            take({**record, **{name: job[name] for name in ('program', 'id', 'task', 'device', 'person', 'seed')}})
        return lost


def install(folder, rules=(), plain=False, crash=None, hang=None, broken=None, stop_after=None):
    """Writes the program `folder/lab`. `crash`, `hang` and `broken` are designs
    (JSON objects) that end so on every run; `stop_after`: the process dies after so
    many records, whatever the job."""
    folder = Path(folder)
    folder.mkdir(parents=True, exist_ok=True)
    (folder / 'truth.json').write_text(json.dumps(
        {'rules': list(rules), 'plain': plain, 'crash': crash, 'hang': hang, 'broken': broken,
         'stop_after': stop_after}))
    program = folder / 'lab'
    program.write_text(f'#!{sys.executable}\nimport sys\nsys.path.insert(0, {str(Path(__file__).parent)!r})\n'
                       'import fake_lab\nfake_lab.program()\n')
    program.chmod(0o755)
    return folder


def program():
    truth = json.loads(Path('truth.json').read_text())
    print('\nrunning 1 test')
    if sys.argv[1] == 'ux_lab::describe::describe':
        print(f'test {sys.argv[1]} ... ', end='')
        for line in Path(os.environ['YEBISU_UX_DESIGNS']).read_text().splitlines():
            design = json.loads(line)
            unknown = set(design) - set(DEFAULTS)
            if unknown or design.get('inbox') == 'dock':
                print('REFUSED ' + json.dumps({'design': line, 'why': f'unknown {min(unknown, default="inbox")}'}))
        print('DESIGN ' + ('null' if truth['plain'] else json.dumps(DEFAULTS)))
        return
    made = Truth(truth['rules'])
    jobs = [json.loads(line) for line in Path(os.environ['YEBISU_UX_JOBS']).read_text().splitlines()]
    for index, job in enumerate(jobs):
        if truth['plain'] and job['design'] is not None:
            sys.exit('design: this commit has no designs')
        if job['task'] not in WORK:
            sys.exit(f"thread 'ux_lab::tests::lab' panicked at crates/yebisu/src/ux_lab/tasks/mod.rs:9:5:\n"
                     f"no task {job['task']}")
        if job['design'] and job['design'] == truth['crash']:
            sys.exit("thread 'ux_lab::tests::lab' panicked at /root/secret/place/src/view.rs:9:5:\n"
                     'index out of bounds\nnote: run with `RUST_BACKTRACE=1`')
        if job['design'] and job['design'] == truth['hang']:
            time.sleep(60)
        if index == truth['stop_after']:
            sys.exit('killed')
        print('drawing something')
        if job['design'] and job['design'] == truth['broken']:
            print('RECORD ' + json.dumps({**job, 'error': 'design: no such thing'}), flush=True)
            continue
        print('RECORD ' + json.dumps(made.record(job)), flush=True)
    print('ok')
