#!/usr/bin/env python3
"""The lab's person, fitted to one real person (docs/ux-lab.md, "Fitting to the owner").

  fit.py FILE ... --out owner.json [--like desk_expert]
  fit.py FILE ... --judge owner.json     how well that person foretells files no fit has seen

FILE is either a list of runs of the comparison page (JSON, or one record a
line) or what recording.py wrote. Five numbers are fitted: the hand (a and b of
Fitts' law), the speed of the eyes (reading, and passing over rows), the time
of one thought, and the time to notice. Each starts at the public value with
the published spread between people, and moves away from it only as far as the
runs say; the result carries what is still not known. Slips, typing and the
scatter of the finger stay public.

--out is a person file for the lab: a job with "person": "owner" and
"person_file": "/path/owner.json" uses it. It describes a person, so it is not
written into a repository unless --into-repository is given.
"""
import argparse
import datetime
import json
import math
from pathlib import Path
import sys

import gaps

try:
    import numpy
except ImportError:  # told in main(), after --help
    numpy = None

NAMES = ('a', 'b', 'eyes', 'mental', 'notice')
TOLD = {'a': 'hand, start (s)', 'b': 'hand, way (s a bit)', 'eyes': 'eyes, speed (public = 1)',
        'mental': 'one thought (s)', 'notice': 'noticing (public = 1)'}
# How far people differ in noticing: no source gives it (judgement).
NOTICE_SPREAD = 0.35
# How far a kind of gap may differ from what the lab's person does in it, as a
# log: on the page's tasks, in gaps written by hand, and in real work, whose
# questions the page's do not resemble.
KIND, KIND_BY_HAND, KIND_AT_WORK = 0.12, 0.4, 0.7
# Gaps in which something else happened as well: on the page, in real work, and
# from a question on, which some people do not see before they look around.
ASTRAY, ASTRAY_AT_WORK, ASTRAY_UNSEEN = 0.05, 0.3, 0.3
FREEDOM = 4.0
Z90 = 1.645
# The type whose numbers the table was made with.
LIKE = 'desk_expert'


class Data:
    """Gaps as arrays, each with its row of the table."""

    def __init__(self, found, table):
        rows, self.kinds, spread, astray, self.unknown = [], [], [], [], 0
        for gap in found:
            key, row = gaps.row_for(table, gap)
            if row is None:
                self.unknown += 1
                continue
            work = gap.run is None
            limit = KIND_AT_WORK if work else KIND_BY_HAND if not row['n'] else KIND
            rows.append((gap, row))
            self.kinds.append('work ' + gap.kind if work else gap.kind if row['n'] else 'by hand ' + key)
            spread.append(limit)
            unseen = gap.kind.startswith('asked')
            astray.append(ASTRAY_AT_WORK if work else ASTRAY_UNSEEN if unseen else ASTRAY)
        self.gaps = [gap for gap, _ in rows]

        def column(get):
            return numpy.array([get(gap, row) for gap, row in rows], dtype=float)
        self.y = column(lambda gap, row: math.log(gap.seconds))
        self.wait = column(lambda gap, row: row['wait'] if gap.wait is None else gap.wait)
        self.eyes = column(lambda gap, row: row['read'] + row['search'])
        self.think = column(lambda gap, row: row['think'])
        self.notice = column(lambda gap, row: row['notice'])
        self.taps = column(lambda gap, row: row['taps'])
        self.bits = column(lambda gap, row: row['bits'] if gap.bits is None else gap.bits)
        self.shift = column(lambda gap, row: row['log'])
        self.noise = column(lambda gap, row: math.hypot(row['sd'], gap.blur / gap.seconds))
        self.astray = numpy.array(astray)
        names = sorted(set(self.kinds))
        self.kind = numpy.array([names.index(kind) for kind in self.kinds], dtype=int)
        self.limits = numpy.array([spread[self.kinds.index(name)] for name in names])

    def __len__(self):
        return len(self.y)

    def seconds(self, theta, public):
        """The middle of each gap, and what each number changes in its log."""
        a, b = public['a'] * math.exp(theta[0]), public['b'] * math.exp(theta[1])
        parts = numpy.stack([self.taps * a, self.taps * b * self.bits, self.eyes * math.exp(-theta[2]),
                             self.think * math.exp(theta[3]), self.notice * math.exp(theta[4])], axis=1)
        total = self.wait + parts.sum(axis=1)
        slopes = parts / total[:, None]
        slopes[:, 2] *= -1.0
        return total, slopes


class Fitted:
    def __init__(self, theta, cover, kinds, scale, spread, count):
        self.theta, self.cover, self.kinds, self.scale, self.count = theta, cover, kinds, scale, count
        self.sd = numpy.sqrt(numpy.diag(cover))
        self.learned = 1.0 - (self.sd / spread) ** 2


def public_of(priors, like):
    kind = priors['types'][like]
    return {'a': kind['a_s']['value'], 'b': kind['b_s_per_bit']['value'], 'eyes': 1.0,
            'mental': kind['mental_s']['value'], 'notice': 1.0}


def spread_of(priors, like):
    """The published spread between people, as logs."""
    kind = priors['types'][like]

    def share(name):
        return math.sqrt(math.log(1.0 + (kind[name]['sd'] / kind[name]['value']) ** 2))
    eyes = (share('read_jp_cpm') + share('read_en_wpm')) / 2
    return numpy.array([share('a_s'), share('b_s_per_bit'), eyes, share('mental_s'), NOTICE_SPREAD])


def rescale(public, table_public):
    """The table was made with one type; another starts from its own numbers."""
    return numpy.array([math.log(public[name] / table_public[name]) for name in NAMES])


def fit(data, public, spread, start=None, rounds=60):
    """The most likely numbers, given the public ones and the gaps.

    The log of a gap has a heavy-tailed error (Student's t, four degrees of
    freedom) around the sum of its parts; some gaps are astray altogether. A
    kind of gap may be longer or shorter than the lab's person makes it. The
    curvature at the best point gives the spread of what is not known."""
    start = numpy.zeros(len(NAMES)) if start is None else start
    count, many = len(data), len(data.limits)
    theta, kinds, scale = start.copy(), numpy.zeros(many), 1.2
    prior = numpy.concatenate([spread ** -2.0, data.limits ** -2.0])
    if not count:
        return Fitted(theta, numpy.diag(spread ** 2), {}, scale, spread, 0)
    members = numpy.zeros((count, many))
    members[numpy.arange(count), data.kind] = 1.0
    hessian = numpy.diag(prior)
    for _ in range(rounds):
        total, slopes = data.seconds(theta, public)
        error = data.y - numpy.log(total) - data.shift - kinds[data.kind]
        noise = data.noise * scale
        z = error / noise
        near = (1.0 - data.astray) * (1.0 + z ** 2 / FREEDOM) ** (-(FREEDOM + 1) / 2) * 0.375 / noise
        far = data.astray * numpy.exp(-0.5 * ((error - 0.7) / 1.2) ** 2) / (1.2 * 2.5066)
        belongs = near / (near + far)
        weight = belongs * (FREEDOM + 1) / (FREEDOM + z ** 2)
        design = numpy.concatenate([slopes, members], axis=1)
        precision = weight / noise ** 2
        hessian = design.T @ (design * precision[:, None]) + numpy.diag(prior)
        pull = design.T @ (precision * error) - prior * numpy.concatenate([theta - start, kinds])
        step = numpy.linalg.solve(hessian, pull)
        step = numpy.clip(step, -0.5, 0.5)
        theta, kinds = theta + step[:len(NAMES)], kinds + step[len(NAMES):]
        # The person's own unsteadiness, held near the lab's.
        scale = math.sqrt((numpy.sum(weight * (error / data.noise) ** 2) + 20.0 * 1.2 ** 2)
                          / (numpy.sum(belongs) + 20.0))
        if numpy.max(numpy.abs(step)) < 1e-6:
            break
    cover = numpy.linalg.inv(hessian)[:len(NAMES), :len(NAMES)]
    names = {kind: float(kinds[data.kind[index]]) for index, kind in enumerate(data.kinds)}
    return Fitted(theta, cover, names, scale, spread, count)


def predict(data, theta, public, kinds=None):
    """The expected seconds of each gap: a mean, so that a run's gaps add up."""
    total, _ = data.seconds(theta, public)
    extra = numpy.array([(kinds or {}).get(kind, 0.0) for kind in data.kinds])
    return total * numpy.exp(data.shift + extra + 0.5 * numpy.minimum(data.noise, 0.8) ** 2)


def runs_of(data, seconds):
    """Adds up the gaps of each run: run -> (played, predicted)."""
    runs = {}
    for gap, expected in zip(data.gaps, seconds):
        if gap.run is not None:
            played, foretold = runs.get(gap.run, (0.0, 0.0))
            runs[gap.run] = (played + gap.seconds, foretold + float(expected))
    return runs


def errors(runs):
    """Mean of the size of the log error, and its mean with the sign."""
    logs = [math.log(foretold / played) for played, foretold in runs.values()]
    return sum(map(abs, logs)) / len(logs), sum(logs) / len(logs)


def leave_out(found, table, public, spread, start=None, part=0):
    """Each task (part 0 of a run's name) or each round (part 2) foretold by a
    fit that never saw it. Returns, by task or round, the errors of the public
    person and of the fitted one."""
    names = sorted({gap.run[part] for gap in found if gap.run})
    checked = {}
    for name in names if len(names) > 1 else []:
        rest = Data([gap for gap in found if gap.run is None or gap.run[part] != name], table)
        left = Data([gap for gap in found if gap.run and gap.run[part] == name], table)
        if not len(rest) or not len(left):
            continue
        fitted = fit(rest, public, spread, start)
        begin = numpy.zeros(len(NAMES)) if start is None else start
        checked[name] = {'runs': len(runs_of(left, left.y)),
                         'public': errors(runs_of(left, predict(left, begin, public))),
                         'fitted': errors(runs_of(left, predict(left, fitted.theta, public, fitted.kinds)))}
    return checked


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


def numbers_of(priors, name, public):
    """The five numbers of a type of a person file, as logs against `public`."""
    kind, own = priors['types'][name], public_of(priors, name)
    base = json.loads(gaps.PUBLIC.read_text(encoding='utf-8'))
    own['eyes'] = kind['read_jp_cpm']['value'] / base['types'][LIKE]['read_jp_cpm']['value']
    own['notice'] = priors['shared']['t_notice_colour_s']['value'] / base['shared']['t_notice_colour_s']['value']
    return rescale(own, public)


def judge(person, found, table):
    """Totals only: this is also what the sealed runner says of held-back files."""
    priors = json.loads(Path(person).read_text(encoding='utf-8'))
    public, data = public_of(json.loads(gaps.PUBLIC.read_text(encoding='utf-8')), LIKE), Data(found, table)
    if not len(data):
        sys.exit('no gap between touches in these files: nothing to foretell')
    lines = [f'{len(data)} gaps']
    for name, theta in (('public', numpy.zeros(len(NAMES))), ('fitted', numbers_of(priors, 'owner', public))):
        foretold = predict(data, theta, public)
        gap = numpy.median(numpy.abs(numpy.log(foretold) - data.y))
        runs = runs_of(data, foretold)
        line = f'{name} person: half of the gaps foretold within {100 * gap:.0f} %'
        lines.append(line + (f', {len(runs)} runs within {100 * errors(runs)[0]:.0f} %' if runs else ''))
    return '\n'.join(lines)


def load(paths):
    """The gaps of every file, and what they came from."""
    found, runs, minutes, seen = [], 0, 0.0, set()
    for path in paths:
        text = Path(path).read_text(encoding='utf-8')
        try:
            whole = json.loads(text)
        except json.JSONDecodeError:
            whole = [json.loads(line) for line in text.splitlines() if line.strip()]
        if isinstance(whole, dict) and whole.get('what') == gaps.RECORDING:
            found += gaps.gaps_at_work(whole)
            minutes += sum(until - begin for begin, until in whole['parts']) / 60
            continue
        records = whole if isinstance(whole, list) else whole.get('results', [whole])
        for record in records:
            # One result kept on the iPad and on the page is one run.
            same = json.dumps([record.get('job'), record.get('which'), record.get('round'), record.get('touches')])
            if record.get('touches') and same not in seen:
                seen.add(same)
                found += gaps.gaps_of(record)
                runs += 1
    return found, runs, minutes


def in_repository(path):
    return any((folder / '.git').exists() for folder in Path(path).resolve().parents)


def report(fitted, public, checked, rounds, data):
    lines = ['number                      public   this person   90 % between      learned']
    for index, name in enumerate(NAMES):
        middle, sd = fitted.theta[index], fitted.sd[index]
        low, value, high = (public[name] * math.exp(middle + way * Z90 * sd) for way in (-1, 0, 1))
        lines.append(f'{TOLD[name]:26} {public[name]:7.3f} {value:12.3f}   {low:7.3f} {high:7.3f} '
                     f'{100 * fitted.learned[index]:9.0f} %')
    lines.append(f'{len(data)} gaps used, {data.unknown} of a kind the lab does not know left out; '
                 f'unsteadiness {fitted.scale:.2f} of the lab\'s person')
    for what, parts in (('the task', checked), ('round', rounds)):
        for name, one in parts.items():
            (public_size, public_sign), (own_size, own_sign) = one['public'], one['fitted']
            better = 'better' if own_size < public_size else 'NOT better'
            lines.append(f'without {what} {name} ({one["runs"]} runs), it is foretold within {100 * own_size:.0f} % '
                         f'({100 * own_sign:+.0f} %); by the public person within {100 * public_size:.0f} % '
                         f'({100 * public_sign:+.0f} %): {better}')
    if not checked:
        lines.append('no check: runs of at least two tasks are needed to leave one out')
    return '\n'.join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('files', nargs='+', help='runs of the page, or the output of recording.py')
    parser.add_argument('--out', help='the person file to write')
    parser.add_argument('--judge', metavar='PERSON', help='a person file to try instead of fitting one')
    parser.add_argument('--like', default=LIKE, help='the public type to start from')
    parser.add_argument('--into-repository', action='store_true')
    arguments = parser.parse_args()
    if numpy is None:
        sys.exit('needs numpy: brew install numpy')
    if arguments.out and in_repository(arguments.out) and not arguments.into_repository:
        sys.exit(f'{arguments.out} is in a repository, and the file describes a person: choose another place')
    priors, table = json.loads(gaps.PUBLIC.read_text(encoding='utf-8')), gaps.load_table()
    if arguments.like not in priors['types']:
        sys.exit(f'no type {arguments.like}: {", ".join(priors["types"])}')
    if gaps.is_stale(table):
        print('gaps.json was made for other questions than the page asks now: run owners.py table', file=sys.stderr)
    found, runs, minutes = load(arguments.files)
    if arguments.judge:
        print(judge(arguments.judge, found, table))
        return
    base = public_of(priors, LIKE)
    public, spread = public_of(priors, arguments.like), spread_of(priors, arguments.like)
    start = rescale(public, base)
    data = Data(found, table)
    if not len(data):
        sys.exit('no gap between touches in these files: nothing to fit')
    fitted = fit(data, base, spread, start)
    fitted.theta = fitted.theta - start  # from here on against the chosen type
    checked, rounds = (leave_out(found, table, base, spread, start, part) for part in (0, 2))
    print(report(fitted, public, checked, rounds, data))
    if arguments.out:
        origin = f'{len(data)} gaps of {runs} runs on the comparison page and {minutes:.0f} minutes of recording; fit.py'
        today = datetime.date.today().isoformat()
        person = person_of(fitted, public, priors, arguments.like, origin, today)
        Path(arguments.out).write_text(json.dumps(person, ensure_ascii=False, indent=1) + '\n', encoding='utf-8')
        print(f'wrote {arguments.out}')


if __name__ == '__main__':
    main()
