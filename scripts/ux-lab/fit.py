#!/usr/bin/env python3
# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2,<3"]
# ///
"""The lab's person, fitted to one real person (docs/ux-lab.md, "Fitting to the owner").

  uv run fit.py FILE ... --out owner.json [--like desk_expert]
  uv run fit.py FILE ... --judge owner.json     how well that person foretells files no fit has seen

FILE holds runs of the comparison page (JSON, or one record a line, as its
database gives them) or is what recording.py or `measured.py --fit` wrote. Five numbers are fitted:
the hand (a and b of Fitts' law), the speed of the eyes (reading, and passing
over rows), the time of one thought, and the time to notice. Each starts at the
public value with the published spread between people, and moves away from it
only as far as the runs say; the result carries what is still not known. Slips,
typing and the scatter of the finger stay public.

--out is a person file for the lab: a job with "person": "owner" and
"person_file": "/path/owner.json" uses it. It is written only when the fit
foretells runs it has not seen, a task and a round at a time, better than the
public person does, and the runs look like the lab's person at all; else this
program says why, writes nothing and ends with 1, unless --unchecked is given.
The file describes a person, so it is not written into a repository unless
--into-repository is given.
"""
import argparse
import collections
import datetime
import json
import math
from pathlib import Path
import sys

import fitting
from fitting import LIKE, NAMES, Z90, Data, numpy
import foretell
import gaps

TOLD = {'a': 'hand, start (s)', 'b': 'hand, way (s a bit)', 'eyes': 'eyes, speed (public = 1)',
        'mental': 'one thought (s)', 'notice': 'noticing (public = 1)'}


def person_of(fitted, public, priors, like, origin, today):
    """A person file: the public numbers with this person's in their place."""
    priors = json.loads(json.dumps(priors))
    kind = json.loads(json.dumps(priors['types'][like]))
    times = dict(zip(NAMES, numpy.exp(fitted.theta)))
    share = dict(zip(NAMES, fitted.sd))

    def put(where, name, factor, sd):
        value = where[name]['value'] * float(factor)
        where[name] = {'value': round(value, 4), 'sd': round(value * float(sd), 4), 'source': 'O1'}
    put(kind, 'a_s', times['a'], share['a'])
    put(kind, 'b_s_per_bit', times['b'], share['b'])
    put(kind, 'mental_s', times['mental'], share['mental'])
    put(kind, 'read_jp_cpm', times['eyes'], share['eyes'])
    put(kind, 'read_en_wpm', times['eyes'], share['eyes'])
    put(kind, 'text_s_per_item', 1 / times['eyes'], share['eyes'])
    shared = priors['shared']
    for name in ('similar_s_per_item', 'popout_s_per_item'):
        put(shared, name, 1 / times['eyes'], share['eyes'])
    for name in ('t_notice_colour_s', 't_notice_motion_s', 'notice_far_s'):
        # Here `sd` is the spread from one time to the next, which stays.
        of = shared[name].get('sd', 0.0)
        shared[name] = {'value': round(shared[name]['value'] * float(times['notice']), 4),
                        'sd': round(of * float(times['notice']), 4), 'source': 'O1'}
    kind['who'] = 'One person, fitted; starts from ' + like
    priors['about'] = 'The timing of one person. Private: not for a repository.'
    priors['compiled'] = today
    priors['types'] = {'owner': kind}
    priors['sources']['O1'] = origin
    return priors


def records_in(value):
    """The page's records in whatever wraps them: a list, `results`, or the
    `data` of a document of the page's database."""
    if isinstance(value, dict) and 'job' in value and 'which' in value:
        yield value
    elif isinstance(value, (dict, list)):
        for one in value.values() if isinstance(value, dict) else value:
            yield from records_in(one)


class Files:
    """The gaps of every file, and what they came from: how many runs were
    read, how many minutes of recording, and why a run or a gap tells less
    than it could (`notes`)."""

    def __init__(self, paths, table):
        self.found, self.runs, self.minutes, self.notes = [], 0, 0.0, collections.Counter()
        seen = set()
        for path in paths:
            text = Path(path).read_text(encoding='utf-8')
            try:
                whole = json.loads(text)
            except json.JSONDecodeError:
                whole = [json.loads(line) for line in text.splitlines() if line.lstrip().startswith('{')]
            if isinstance(whole, dict) and whole.get('what') == gaps.RECORDING:
                self.recording(whole, path)
                continue
            for record in records_in(whole):
                # One result kept on the iPad and on the page is one run.
                same = json.dumps([record.get(name) for name in ('job', 'which', 'round', 'touches')])
                if same not in seen:
                    seen.add(same)
                    self.run(record, table)

    def recording(self, whole, path):
        if whole.get('version') != gaps.RECORDING_VERSION:
            sys.exit(f'{path} was made by another version of recording.py: make it again')
        found = gaps.gaps_at_work(whole)
        self.found += found
        self.minutes += sum(until - begin for begin, until in whole['parts']) / 60_000
        self.notes[f'breaks of more than {gaps.LONGEST:.0f} s in the recording, left out'] += \
            sum(gap.out == 'break' for gap in found)

    def run(self, record, table):
        found = gaps.gaps_of(record, table)
        asked = [event[0] for event in gaps.events_of(record) if event[1] == 'asked']
        if not found or not len(Data(found, table)):
            why = 'without touches' if not record.get('touches') else \
                'without a question among the touches' if record['job'] == 'one' and not asked else \
                'without a step the lab knows' if found else 'with a single touch'
            self.notes[f'runs {why}: they tell nothing'] += 1
        if not found:
            return
        self.found += found
        self.runs += 1
        note = {'runs of `one` whose question was there before the clock started: nothing of noticing in them':
                record['job'] == 'one' and any(gap.kind.startswith('ready') for gap in found),
                'questions of `one` found late, not noticed: left out of the fit': any(gap.out == 'late' for gap in found),
                f'runs with a break of more than {gaps.LONGEST:.0f} s, left out of the fit':
                any(gap.out == 'break' for gap in found),
                'runs that ask others than gaps.json knows for their round: taken as any round':
                found[0].run.other_questions,
                'runs with more touches than the page keeps': bool(record.get('cut'))}
        self.notes.update(name for name, holds in note.items() if holds)


def in_repository(path):
    return any((folder / '.git').exists() for folder in Path(path).resolve().parents)


def share_of(some, found):
    """The part that these gaps have in the seconds of the runs in `found`."""
    runs = {gap.run for gap in found if gap.run is not None and gap.run.seconds > 0}
    total = sum(run.seconds for run in runs)
    return sum(gap.seconds for gap in some if gap.run in runs) / total if total else None


def report(fitted, public, tasks, rounds, data, files):
    lines = ['number                      public   this person   90 % between      learned']
    for index, name in enumerate(NAMES):
        middle, sd = fitted.theta[index], fitted.sd[index]
        low, value, high = (public[name] * math.exp(middle + way * Z90 * sd) for way in (-1, 0, 1))
        lines.append(f'{TOLD[name]:26} {public[name]:7.3f} {value:12.3f}   {low:7.3f} {high:7.3f} '
                     f'{100 * fitted.learned[index]:9.0f} %')
    share = share_of(data.gaps, files.found)
    lines += ['', f'{len(data)} steps from touch to touch used, of {files.runs} runs and {files.minutes:.0f} minutes of '
              'recording' + (f'; they are {100 * share:.0f} % of the runs\' seconds' if share is not None else '')]
    if data.unknown:
        lines.append(f'{len(data.unknown)} steps of a kind the lab does not know, left out')
    lines += [f'{count} {what}' for what, count in files.notes.items() if count]
    if files.runs:
        lines.append(f'the times of the page scatter {fitted.scale:.2f} times as much as the lab\'s person\'s '
                     '(its own: about 1)')
    for what, part, parts in (('the task', 'job', tasks), ('fleet', 'fleet', rounds)):
        for name, one in parts.items():
            (own, own_sign), (other, _) = one['fitted']['steps'], one['public']['steps']
            own, other = foretell.mean(own), foretell.mean(other)
            line = f'without {what} {name}, the steps of its {len(one["fitted"]["steps"][0])} runs are foretold within ' \
                f'{100 * own:.0f} % ({100 * own_sign:+.0f} %), by the public person within {100 * other:.0f} %: ' \
                f'{"better" if own < other else "NOT better"}'
            if one['fitted']['whole'][0]:
                whole = [foretell.mean(one[who]['whole'][0]) for who in ('fitted', 'public')]
                line += f'; their whole seconds within {100 * whole[0]:.0f} %, by the public person {100 * whole[1]:.0f} %'
                left = [gap for gap in files.found if gap.run and getattr(gap.run, part) == name]
                if (unknown := share_of([gap for gap in data.unknown if gap in left], left)) > 0.1:
                    line += f', but {100 * unknown:.0f} % of them are steps the lab does not know, taken as played'
            lines.append(line)
    return '\n'.join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('files', nargs='+', help='runs of the page, or the output of recording.py')
    parser.add_argument('--out', help='the person file to write')
    parser.add_argument('--judge', metavar='PERSON', help='a person file to try instead of fitting one')
    parser.add_argument('--like', default=LIKE, help='the public type to start from')
    parser.add_argument('--unchecked', action='store_true', help='write the file even when the check speaks against it')
    parser.add_argument('--into-repository', action='store_true')
    arguments = parser.parse_args()
    if numpy is None:
        sys.exit(f'{sys.executable} has no numpy. Start this with `uv run` in place of python3, which brings it '
                 '(brew install uv).')
    if arguments.out and in_repository(arguments.out) and not arguments.into_repository:
        sys.exit(f'{arguments.out} is in a repository, and the file describes a person: choose another place')
    priors, table = json.loads(gaps.PUBLIC.read_text(encoding='utf-8')), gaps.load_table()
    if arguments.like not in priors['types']:
        sys.exit(f'no type {arguments.like}: {", ".join(priors["types"])}')
    if changed := gaps.stale(table):
        print(f'gaps.json was made before {changed} changed: run owners.py table with a lab of this commit',
              file=sys.stderr)
    files = Files(arguments.files, table)
    if arguments.judge:
        print(foretell.judge(arguments.judge, files.found, table))
        return
    base = fitting.public_of(priors, LIKE)
    public, spread = fitting.public_of(priors, arguments.like), fitting.spread_of(priors, arguments.like)
    start = fitting.rescale(public, base)
    data = Data(files.found, table)
    if not len(data):
        sys.exit('\n'.join([*(f'{count} {what}' for what, count in files.notes.items() if count),
                            'no step between touches that the lab knows in these files: nothing to fit']))
    fitted = fitting.fit(data, base, spread, start)
    fitted.theta = fitted.theta - start  # from here on against the chosen type
    tasks, rounds = (foretell.leave_out(files.found, table, base, spread, start, part) for part in ('job', 'fleet'))
    print(report(fitted, public, tasks, rounds, data, files))
    doubts = foretell.doubts(fitted, tasks, rounds)
    for doubt in doubts:
        print(f'DO NOT USE THESE NUMBERS: {doubt}')
    if arguments.out and doubts and not arguments.unchecked:
        sys.exit(f'{arguments.out} is not written; --unchecked writes it all the same')
    if arguments.out:
        origin = (f'{len(data)} gaps of {files.runs} runs on the comparison page and {files.minutes:.0f} minutes of '
                  f'recording; fit.py{"; UNCHECKED: " + "; ".join(doubts) if doubts else ""}')
        today = datetime.date.today().isoformat()
        person = person_of(fitted, public, priors, arguments.like, origin, today)
        Path(arguments.out).write_text(json.dumps(person, ensure_ascii=False, indent=1) + '\n', encoding='utf-8')
        print(f'wrote {arguments.out}')


if __name__ == '__main__':
    main()
