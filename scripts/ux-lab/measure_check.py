#!/usr/bin/env python3
"""How far the app's own measure is off, with the lab's people, who are known to the millisecond.

  measure_check.py --lab W/after [--runs 8] [--workers 2] [--keep FOLDER]

The lab runs the tasks of noticing and clearing on both screens while the app
measures, and keeps what its own hands and hosts did. Both are read by
`measured.py`, so that only their moments differ. `lab.py build` makes the lab.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import math
from pathlib import Path
import statistics
import subprocess
import tempfile

import lab as labs
import measured

NEW = Path(__file__).with_name('designs') / 'facts-at-one-place.json'
DEVICES = ('pro13', 'mini', 'pro11', 'pro13-keys')
PEOPLE = ('desk_expert', 'couch_thumbs', 'interrupted', 'careful_newcomer')
NUMBERS = ('asked', 'cost', 'touches')


def jobs_of(runs, folder):
    new = json.loads(NEW.read_text(encoding='utf-8'))['design']
    for task, seeds in (('notice-one', 2 * runs), ('clear-ten', runs)):
        for at in range(seeds):
            for name, design in ((measured.NEW, new), (measured.BEFORE, None)):
                yield {'design': design, 'name': name, 'task': task, 'device': DEVICES[at % 4],
                       'person': PEOPLE[(at // 4 + at) % 4], 'seed': 1701 + at, 'touches': True,
                       'measure': str(Path(folder) / f'{task}-{at}-{name}')}


def run(lab, job):
    with tempfile.NamedTemporaryFile('w', suffix='.jsonl') as file:
        file.write(json.dumps(job) + '\n')
        file.flush()
        ran = labs.start(Path(lab), {'YEBISU_UX_JOBS': file.name}, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        told = ran.communicate()[0].decode('utf-8', 'replace')
    records = [json.loads(line[7:]) for line in told.splitlines() if line.startswith('RECORD ')]
    return records[0] if records else {'error': told[-2000:]}


def truth(record, first):
    """The same file as the hands and the hosts of the lab would write it."""
    lines, numbers, last = [], {}, None
    for at, kind, x, y, name in record['touches']:
        # A question from before the task was there when it began.
        before, at = at <= 0, max(at, 0)
        if kind in measured.HANDS:
            last = at
            lines.append({'t': at, 'e': kind, **({'n': 1} if kind == 'key' else {'x': x, 'y': y, 'on': 'qa.elsewhere'})})
            continue
        agent = numbers.setdefault(name, len(numbers) + 1)
        if kind == 'asked':
            lines.append({'t': at, 'e': 'asks', 'a': agent, **({'after': None} if before else {})})
        elif last is not None:
            lines += [{'t': last, 'e': 'sent', 'a': agent}, {'t': at, 'e': 'stops', 'a': agent, 'gone': False}]
    return [first, *sorted(lines, key=lambda line: line['t'])]


def errors_of(record, folder):
    """What was measured less what is true, for every answer in turn."""
    path, = Path(folder).glob('measure-*.jsonl')
    lines = measured.read(path)
    mine, true = ([answer for one in measured.rounds_of(path, some) for answer in one.answers]
                  for some in (lines, truth(record, lines[0])))
    if len(mine) != len(true):
        return None
    return [(one, {name: one[name] - other[name] for name in NUMBERS if None not in (one[name], other[name])}, other)
            for one, other in zip(mine, true)]


def told(name, values):
    values = sorted(values)
    far = max(map(abs, values))
    near = sorted(map(abs, values))[math.ceil(0.9 * len(values)) - 1]
    return f'  {name:8} {len(values):4}  mean {statistics.fmean(values):+.3f}, nine of ten within {near:.3f}, worst {far:.3f}'


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--lab', required=True)
    parser.add_argument('--runs', type=int, default=8)
    parser.add_argument('--workers', type=int, default=2)
    parser.add_argument('--keep', help='a folder for the files and the records')
    arguments = parser.parse_args()
    with tempfile.TemporaryDirectory() as folder:
        folder = arguments.keep or folder
        jobs = list(jobs_of(arguments.runs, folder))
        with ThreadPoolExecutor(arguments.workers) as pool:
            records = list(pool.map(lambda job: run(arguments.lab, job), jobs))
        found, odd = {}, []
        for job, record in zip(jobs, records):
            if arguments.keep:
                Path(job['measure'], 'record.json').write_text(json.dumps(record) + '\n', encoding='utf-8')
            errors = None if 'error' in record else errors_of(record, job['measure'])
            if errors is None:
                odd.append(f'{job["task"]} {job["seed"]} {job["name"]}: {record.get("error", "another number of answers")}')
            else:
                found.setdefault(job['name'], []).extend(errors)
        for name, errors in found.items():
            print(f'{measured.SCREENS[name]}: {len(errors)} answers')
            for number in NUMBERS[:2]:
                print(told(number, [error[number] for _, error, _ in errors if number in error]))
            # Of the keys of a text only four are told, whatever its length.
            for name_of, words in (('touches', False), ('of words', True)):
                if some := [error['touches'] for one, error, _ in errors if (one['kind'] == 'write') == words]:
                    print(told(name_of, some))
        ratio = {}
        for at in (0, 2):
            # The gain as it was measured, and as it is.
            means = [statistics.fmean(math.log(max(error[at]['cost'], 0.05)) for error in found[name])
                     for name in (measured.NEW, measured.BEFORE)]
            ratio[at] = math.exp(means[0] - means[1])
        print(f'the gain in seconds an answer: measured x{ratio[0]:.3f}, true x{ratio[2]:.3f}')
        print('\n'.join(odd))


if __name__ == '__main__':
    main()
