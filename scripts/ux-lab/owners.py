#!/usr/bin/env python3
"""Made-up owners: does `fit.py` find the numbers a person really has?

  owners.py table --lab DIR --site DIR            what the lab's person does between two touches
  owners.py test --lab DIR --site DIR --owners N  draw owners, let them play the page's tasks, fit them
  owners.py replay --runs FILE --lab DIR ...      do the fitted ones need the owners' times in the lab?
  owners.py film --lab DIR --out DIR              a screen film with known touches, for recording.py

The comparison page's own tasks (`web/site/fleets.js`, read with node) are
played by the lab's person on the complete app. `table` writes `gaps.json`,
which `fit.py` needs; the owner's Mac needs neither the lab nor node.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import math
import os
from pathlib import Path
import random
import re
import subprocess
import sys
import tempfile

from fit import person_of
import fitting
import foretell
import gaps
import lab

ANSI = re.compile(r'\x1b\[[0-9;]*m')
WARM_UP = 3.0
# The challenger the page showed when this was written.
NEW = {'inbox': 'sidebar', 'answer_on_card': True, 'next_bar': True, 'question_lines': 3}


def page_fleets(site, wanted):
    """`makeFleet(job, number)` of the page for each (job, number)."""
    code = ("import {makeFleet} from %s; const all = %s;"
            "console.log(JSON.stringify(all.map(([job, number]) => makeFleet(job, number))));")
    source = code % (json.dumps((Path(site).resolve() / 'fleets.js').as_uri()), json.dumps(wanted))
    done = subprocess.run(['node', '--input-type=module', '-e', source], check=True, capture_output=True, text=True)
    return [made['fleet'] for made in json.loads(done.stdout)]


def command_of(question):
    """The command a question is about: the words an owner decides by."""
    lines = [ANSI.sub('', line).strip() for line in question['screen']]
    for line in lines:
        if line.startswith('$ '):
            return line[2:]
    rest = [line for line in lines if line]
    return rest[1] if len(rest) > 1 else rest[0]


def setup_of(job, fleet):
    """The page's task as a file of `Job::setup` (`tasks/mod.rs`)."""
    asks, agents, first = [], [], None
    for host in fleet['hosts']:
        host['rtt_ms'] = round(host.get('rtt_ms', 40))
        tabs = [tab for space in host['spaces'] for tab in space['tabs']]
        for index, tab in enumerate(tabs):
            first = first or tab[0]['title']
            for step in tab[0]['plan']:
                if step['do'] == 'ask':
                    options = [ANSI.sub('', option) for option in step['options']]
                    asks.append({'after_reading': [command_of(step)], 'option': options[step['want'] - 1]})
                    agents.append([host['name'], f't{index + 1}'])
    goal = {'goal': 'answer', 'count': len(asks), 'reading': first if job == 'one' else None, 'meant': asks}
    return {'fleet': fleet, 'goal': goal, 'limit_seconds': 420.0, 'warm_up_seconds': WARM_UP,
            'truth': {'agents': agents, 'states': [], 'text': ''}}


class Lab:
    """Runs jobs on a lab program, `workers` processes at a time."""

    def __init__(self, folder, workers=2, batch=6):
        self.folder, self.workers, self.batch = Path(folder).resolve(), workers, batch

    def process(self, jobs):
        with tempfile.TemporaryDirectory(prefix='ux-fit-') as folder:
            path = Path(folder) / 'jobs.jsonl'
            path.write_text(''.join(json.dumps(job) + '\n' for job in jobs), encoding='utf-8')
            process = lab.start(self.folder, {'YEBISU_UX_JOBS': str(path)}, stdout=subprocess.PIPE,
                                stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
            output = process.communicate()[0].decode('utf-8', 'replace')
        lines = [line[line.index('RECORD {') + 7:] for line in output.splitlines() if 'RECORD {' in line]
        records = [json.loads(line) for line in lines]
        if process.returncode:
            print(output[-1500:], file=sys.stderr)
        return records

    def run(self, jobs):
        parts = [jobs[at:at + self.batch] for at in range(0, len(jobs), self.batch)]
        with ThreadPoolExecutor(self.workers) as pool:
            return [record for records in pool.map(self.process, parts) for record in records]


def page_record(record):
    """The lab's record as the page would have kept it: `round` counts from 0,
    and the clock of `one` starts with its question."""
    job, which, fleet = record['task'].split('/')
    touched = [t for t in record['touches'] if t[1] in gaps.ACTS]
    asked, answered = ([t[0] for t in record['touches'] if t[1] == kind] for kind in ('asked', 'answered'))
    begin = max(0, asked[0]) if job == 'one' and asked else 0
    seconds = (answered[-1] - begin) / 1000 if answered else record['seconds']
    return {'job': job, 'which': which, 'round': int(fleet) - 1, 'seconds': round(seconds, 1),
            'taps': sum(t[1] != 'scroll' for t in touched), 'scrolls': sum(t[1] == 'scroll' for t in touched),
            'wrong': record['errors']['wrong_answer'] + record['errors']['stray_keys'],
            'size': '1376x1032', 'design': which, 'touches': record['touches'], 'cut': 0}


def plan(folder, site, numbers, designs, names=('one', 'ten')):
    """One job without a person for each task, design and number of a fleet:
    the page shows fleet 1 in its round 0."""
    wanted = [(job, number) for job in names for number in numbers]
    jobs = []
    for (job, number), fleet in zip(wanted, page_fleets(site, wanted)):
        path = Path(folder).resolve() / f'{job}-{number}.json'
        path.write_text(json.dumps(setup_of(job, fleet)), encoding='utf-8')
        jobs += [{'task': f'{job}/{which}/{number}', 'design': design, 'name': which, 'setup': str(path),
                  'touches': True, 'fresh': True} for which, design in designs.items()]
    return jobs


def person_file(path, factors, exact=True):
    """A person with known numbers: the public type times `factors`, drawn the
    same with every seed when `exact`."""
    priors = json.loads(gaps.PUBLIC.read_text(encoding='utf-8'))
    theta = fitting.numpy.array([math.log(factors.get(name, 1.0)) for name in fitting.NAMES])
    known = fitting.Fitted(theta, fitting.numpy.diag([1e-9] * len(theta)), {}, 1.0, fitting.numpy.ones(len(theta)), 0)
    priors = person_of(known, None, priors, fitting.LIKE, 'made up', '2026-12-25')
    if exact:
        for number in priors['types']['owner'].values():
            if isinstance(number, dict):
                number['sd'] = 0.0
        for name in ('drag_s', 'flick_s', 'homing_s', 'patience_s', 'popout_s_per_item', 'reaction_s',
                     'similar_s_per_item', 'skim_multiplier', 'slip_after_interruption', 'slip_label_only'):
            priors['shared'][name]['sd'] = 0.0
    Path(path).write_text(json.dumps(priors), encoding='utf-8')
    return str(Path(path).resolve())


def played(program, folder, site, owner, seed, rounds, designs, names=('one', 'ten')):
    """The page records of one made-up owner, with the lab's own ones."""
    jobs = plan(folder, site, rounds, designs, names)
    for index, job in enumerate(jobs):
        job.update(person='owner', person_file=owner, device='pro13', seed=seed * 1000 + index)
    records = [record for record in program.run(jobs) if 'error' not in record]
    return [(page_record(record), record) for record in records if record['done']]


def make_table(arguments, designs):
    if arguments.runs:
        runs = json.loads(Path(arguments.runs).read_text(encoding='utf-8'))
    else:
        program = Lab(arguments.lab, arguments.workers)
        with tempfile.TemporaryDirectory(prefix='ux-table-') as folder:
            owner = person_file(Path(folder) / 'typical.json', {})
            runs, rounds = [], range(1, 1 + arguments.rounds)
            # The page asks the same in the same round, so the table knows the
            # rounds one by one. A run of `one` has few gaps, and only it has
            # the noticing.
            for seed, names in enumerate([('one', 'ten')] * 3 + [('one',)] * 5, start=1):
                runs += played(program, folder, arguments.site, owner, seed, rounds, designs, names)
    if arguments.out:
        Path(arguments.out).write_text(json.dumps(runs), encoding='utf-8')
    runs = [(page_record(own), own) for _, own in runs]
    public = json.loads(gaps.PUBLIC.read_text(encoding='utf-8'))['types'][fitting.LIKE]
    table = {'about': 'What the lab\'s typical person does between two touches of the page\'s tasks, in seconds: '
                      'owners.py table. No data of a real person.',
             'person': fitting.LIKE, 'person_code': gaps.digest_of(*gaps.person_code()), 'runs': len(runs),
             'fleets': gaps.digest_of(Path(arguments.site) / 'fleets.js'),
             **gaps.tabulate(runs, public)}
    # One entry a line, so that a change of the table can be read.
    lines = []
    for name, value in table.items():
        rows = [f'  {json.dumps(key)}: {json.dumps(row)}' for key, row in value.items()] if isinstance(value, dict) else []
        body = '{\n' + ',\n'.join(rows) + '\n }' if rows else json.dumps(value)
        lines.append(f' {json.dumps(name)}: {body}')
    gaps.TABLE.write_text('{\n' + ',\n'.join(lines) + '\n}\n', encoding='utf-8')
    print(f'{len(runs)} runs, {len(table["kinds"])} kinds of gaps in {gaps.TABLE}')


def drawn(count, spread, seed=20261225):
    """Made-up owners from the published spread between people."""
    luck = random.Random(seed)
    return [[luck.gauss(0, sd) for sd in spread] for _ in range(count)]


def test(arguments, designs):
    """Draws owners, lets them play, fits them, and says how far off the fit
    is and how often its 90 % intervals hold the truth."""
    priors, table = json.loads(gaps.PUBLIC.read_text(encoding='utf-8')), gaps.load_table()
    public, spread = fitting.public_of(priors, fitting.LIKE), fitting.spread_of(priors, fitting.LIKE)
    owners = []
    if arguments.runs:
        owners = [json.loads(line) for line in Path(arguments.runs).read_text(encoding='utf-8').splitlines()]
    else:
        program = Lab(arguments.lab, arguments.workers, batch=4)
        for index, theta in enumerate(drawn(arguments.owners, spread)):
            with tempfile.TemporaryDirectory(prefix='ux-owner-') as folder:
                factors = {name: math.exp(value) for name, value in zip(fitting.NAMES, theta)}
                file = person_file(Path(folder) / 'owner.json', factors)
                runs = played(program, folder, arguments.site, file, 10 + index,
                              range(1, 1 + arguments.rounds), designs)
            owners.append({'theta': theta, 'runs': [record for record, _ in runs]})
            print(f'owner {index + 1}: {len(runs)} runs', file=sys.stderr, flush=True)
            if arguments.out:
                with open(arguments.out, 'a', encoding='utf-8') as file:
                    file.write(json.dumps(owners[-1]) + '\n')
    print(judged(owners, table, public, spread))
    print('The same owners, had they only been filmed on today\'s design:')
    print(judged(owners, table, public, spread, filmed=True))


def as_filmed(records, seed):
    """What `recording.py` makes of a film of today's design without a drawn
    finger, with the errors measured on the lab's films: regions in place of
    names, no questions, times some tens of ms off."""
    luck, start = random.Random(seed), 0
    filmed = {'what': gaps.RECORDING, 'version': gaps.RECORDING_VERSION, 'window': [1376, 1032], 'parts': [],
              'touches': [], 'changes': [], 'pauses': []}
    for record in records:
        if record['which'] != 'old':
            continue
        for ms, kind, *_ in gaps.events_of(record):
            if kind not in gaps.ACTS or ms < 0:
                continue
            region, late = {'tap': ('sidebar', 120), 'key': ('keyboard', 30), 'scroll': ('sidebar', 50)}[kind]
            at = max(start, round(start + ms + luck.gauss(0, late / 2)))
            filmed['touches'].append([at, kind, region, 0, late])
            if kind == 'tap':
                filmed['changes'].append([at + 190, 40, 'terminal', 60])
        end = start + round(record['touches'][-1][0]) + 1000
        filmed['parts'].append([start, end])
        start = end + 1000
    return filmed


def judged(owners, table, public, spread, filmed=False):
    """How far off the fits are, what they foretell, and which owners the
    program would refuse."""
    numpy, names = fitting.numpy, fitting.NAMES
    off, inside, scales, sizes, refused = [], [], [], {}, []
    for index, owner in enumerate(owners):
        found = [gap for record in owner['runs'] for gap in gaps.gaps_of(record, table)]
        if filmed:
            found = gaps.gaps_at_work(as_filmed(owner['runs'], index))
        fitted, truth = fitting.fit(fitting.Data(found, table), public, spread), numpy.array(owner['theta'])
        off.append(fitted.theta - truth)
        inside.append(numpy.abs(off[-1]) <= fitting.Z90 * fitted.sd)
        scales.append(fitted.scale)
        tasks, rounds = (foretell.leave_out(found, table, public, spread, part=part) for part in ('job', 'fleet'))
        refused += [] if filmed else [f'{index + 1}: {said}' for said in foretell.doubts(fitted, tasks, rounds)]
        for part, left in (('job', tasks), ('fleet', rounds)):
            for name, one in left.items():
                gone = [gap for gap in found if getattr(gap.run, part) == name]
                for what, of in (('steps', foretell.steps_of), ('whole', foretell.whole_of)):
                    known = foretell.errors(of(gone, table, truth, public))[0]
                    told = [foretell.mean(errors) for errors in (one['fitted'][what][0], one['public'][what][0], known)]
                    sizes.setdefault((f'task {name}' if part == 'job' else 'a round', what), []).append(told)
    truth, off = numpy.array([owner['theta'] for owner in owners]), numpy.array(off)
    scatter = '' if filmed else (f'; their times scatter {min(scales):.2f} to {max(scales):.2f} times as much as the '
                                 'lab\'s person\'s')
    lines = [f'{len(owners)} made-up owners, {numpy.mean([len(owner["runs"]) for owner in owners]):.1f} runs each{scatter}',
             'number   spread between people   bias   error   error of the public person   90 % holds   follows']
    for index, name in enumerate(names):
        fits = truth[:, index] + off[:, index]
        follows = numpy.corrcoef(truth[:, index], fits)[0, 1] if fits.std() > 1e-9 and len(owners) > 1 else 0.0
        lines.append(f'{name:8} {spread[index]:14.2f} {off[:, index].mean():+15.3f} '
                     f'{numpy.sqrt((off[:, index] ** 2).mean()):7.3f} '
                     f'{numpy.sqrt((truth[:, index] ** 2).mean()):15.3f} '
                     f'{100 * numpy.mean(inside, axis=0)[index]:22.0f} % {follows:9.2f}')
    for (left, what), errors in sorted(sizes.items()):
        mine, other, floor = (100 * numpy.mean(column) for column in zip(*errors))
        better = sum(own < public_ for own, public_, _ in errors)
        lines.append(f'without {left}: the {"steps of its runs" if what == "steps" else "whole seconds of its runs"} '
                     f'foretold within {mine:.0f} % by the fit, {other:.0f} % by the public person, {floor:.0f} % by the '
                     f'true numbers; the fit better for {better} of {len(errors)}')
    if not filmed:
        lines += [f'the program refuses {len({said.split(":")[0] for said in refused})} of them', *refused]
    return '\n'.join(lines)


def replay(arguments, designs):
    """The whole way round: the person files of fitted owners (--runs) play the
    tasks in the lab, with other luck; do they need the owners' times?"""
    priors, table = json.loads(gaps.PUBLIC.read_text(encoding='utf-8')), gaps.load_table()
    public, spread = fitting.public_of(priors, fitting.LIKE), fitting.spread_of(priors, fitting.LIKE)
    owners = [json.loads(line) for line in Path(arguments.runs).read_text(encoding='utf-8').splitlines()]
    program, rounds = Lab(arguments.lab, arguments.workers, batch=4), range(1, 1 + arguments.rounds)

    def seconds(records):
        """Each task on each design, as a mean of logs."""
        cells = {}
        for record in records:
            cells.setdefault((record['job'], record['which']), []).append(math.log(record['seconds']))
        return {cell: sum(logs) / len(logs) for cell, logs in cells.items()}

    with tempfile.TemporaryDirectory(prefix='ux-replay-') as folder:
        file = person_file(Path(folder) / 'public.json', {})
        typical = seconds([record for seed in (901, 902) for record, _ in
                           played(program, folder, arguments.site, file, seed, rounds, designs)])
        sizes = []
        for index, owner in enumerate(owners[:arguments.owners]):
            data = fitting.Data([gap for record in owner['runs'] for gap in gaps.gaps_of(record, table)], table)
            theta = fitting.fit(data, public, spread).theta
            file = person_file(Path(folder) / 'fitted.json', dict(zip(fitting.NAMES, map(math.exp, theta))))
            again = seconds([record for record, _ in
                             played(program, folder, arguments.site, file, 800 + index, rounds, designs)])
            real = seconds(owner['runs'])
            cells = [cell for cell in real if cell in again and cell in typical]
            sizes.append([sum(abs(one[cell] - real[cell]) for cell in cells) / len(cells) for one in (again, typical)])
            print(f'owner {index + 1}: fitted person off by {100 * sizes[-1][0]:.0f} %, '
                  f'public by {100 * sizes[-1][1]:.0f} %', flush=True)
    mine, others = (100 * sum(column) / len(column) for column in zip(*sizes))
    print(f'{len(sizes)} owners: fitted person off by {mine:.0f} %, public by {others:.0f} %')


def film(arguments, designs):
    """Round --rounds of each task and design as a screen film, with the finger
    shown and without, and the touches that really happened beside it."""
    out = Path(arguments.out or '.').resolve()
    out.mkdir(parents=True, exist_ok=True)
    program = Lab(arguments.lab, 1)
    owner = person_file(out / 'typical.json', {})
    for index, job in enumerate(plan(out, arguments.site, [arguments.rounds], designs)):
        if arguments.only and not job['task'].startswith(arguments.only):
            continue
        for dots in (True, False):
            name = f'{job["task"].replace("/", "-")}-{"dots" if dots else "plain"}'
            pipe = out / f'{name}.pipe'
            pipe.unlink(missing_ok=True)
            os.mkfifo(pipe)
            encoder = subprocess.Popen(
                ['ffmpeg', '-v', 'error', '-y', '-f', 'rawvideo', '-pix_fmt', 'rgb24', '-s', '1376x1032', '-r', '30',
                 '-i', str(pipe), '-c:v', 'libx264', '-preset', 'veryfast', '-crf', '23', '-pix_fmt', 'yuv420p',
                 str(out / f'{name}.mp4')], stdin=subprocess.DEVNULL)
            record = program.run([{**job, 'person': 'owner', 'person_file': owner, 'device': 'pro13',
                                   'seed': 7000 + 10 * arguments.rounds + index, 'film': {'path': str(pipe), 'dots': dots}}])
            encoder.wait()
            pipe.unlink()
            (out / f'{name}.truth.json').write_text(json.dumps(record), encoding='utf-8')
            print(name, record[0].get('error') or record[0]['seconds'], flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('act', choices=('table', 'test', 'replay', 'film'))
    parser.add_argument('--lab', help='the folder of a built lab')
    parser.add_argument('--site', default=str(Path(__file__).with_name('web') / 'site'), help='the page\'s folder')
    parser.add_argument('--new', default=json.dumps(NEW), help='the page\'s new design, as JSON')
    parser.add_argument('--rounds', type=int, default=2, help='how often each task is played on each design')
    parser.add_argument('--owners', type=int, default=20)
    parser.add_argument('--workers', type=int, default=2)
    parser.add_argument('--only', help='film only tasks that start so, such as ten/old')
    parser.add_argument('--runs', help='what --out kept, instead of playing')
    parser.add_argument('--out')
    arguments = parser.parse_args()
    designs = {'old': None, 'new': json.loads(arguments.new)}
    {'table': make_table, 'test': test, 'replay': replay, 'film': film}[arguments.act](arguments, designs)


if __name__ == '__main__':
    main()
