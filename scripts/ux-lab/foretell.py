"""How well a fitted person foretells runs that the fit has not seen, and when
its numbers are not to be used."""
import json
import math
from pathlib import Path
import sys

import fitting
from fitting import NAMES, Data, fit, numpy, predict
import gaps

# Times that scatter this much more than the lab's person's, and steps of runs
# foretold this badly (a log), are no person's of the lab: 24 made-up owners
# stayed below 1.1 and 0.17 (`owners.py test`); eight runs with times drawn at
# random, or a person's own in another order, scatter 1.6 and more.
UNSTEADY, FAR = 1.5, 0.5


def steps_of(found, table, theta, public, kinds=None):
    """Adds up the steps of each run that the lab's person knows, without late
    questions and breaks: run -> (played, foretold)."""
    data, runs = Data(found, table), {}
    for gap, expected in zip(data.gaps, predict(data, theta, public, kinds)):
        if gap.run is not None:
            played, foretold = runs.get(gap.run, (0.0, 0.0))
            runs[gap.run] = (played + gap.seconds, foretold + float(expected))
    return runs


def whole_of(found, table, theta, public, kinds=None):
    """The seconds of each run as the page showed them, late questions and
    breaks among them: run -> (played, foretold). What nobody can foretell
    counts as played: steps of an unknown kind, and the app's last answer."""
    data = Data(found, table, whole=True)
    runs = {gap.run: [gap.run.seconds, gap.run.rest] for gap in found if gap.run is not None and gap.run.seconds > 0}
    for gap in data.unknown:
        if gap.run in runs:
            runs[gap.run][1] += gap.seconds
    for gap, expected in zip(data.gaps, predict(data, theta, public, kinds)):
        if gap.run in runs:
            runs[gap.run][1] += float(expected)
    return {run: (played, foretold) for run, (played, foretold) in runs.items() if foretold > 0}


def errors(runs):
    """The sizes of the log errors, one for each run, and their mean with the sign."""
    logs = [math.log(foretold / played) for played, foretold in runs.values()]
    return [abs(one) for one in logs], sum(logs) / len(logs) if logs else 0.0


def mean(sizes):
    return sum(sizes) / len(sizes)


def leave_out(found, table, public, spread, start=None, part='job'):
    """Each task (`job`) or each round (`fleet`) foretold by a fit that never
    saw it. Returns, by task or round, the errors of the public person and of
    the fitted one, on the steps of the runs and on their whole seconds."""
    def of(gap):
        return getattr(gap.run, part) if gap.run else None
    names = sorted({of(gap) for gap in found} - {None})
    checked, begin = {}, numpy.zeros(len(NAMES)) if start is None else start
    for name in names if len(names) > 1 else []:
        rest, left = Data([gap for gap in found if of(gap) != name], table), [gap for gap in found if of(gap) == name]
        if not len(rest) or not len(Data(left, table)):
            continue
        fitted = fit(rest, public, spread, start)
        people = {'public': (begin, None), 'fitted': (fitted.theta, fitted.kinds)}
        checked[name] = {who: {'steps': errors(steps_of(left, table, theta, public, kinds)),
                               'whole': errors(whole_of(left, table, theta, public, kinds))}
                         for who, (theta, kinds) in people.items()}
    return checked


def doubts(fitted, tasks, rounds):
    """Why these numbers should not be used, in words; empty when nothing
    speaks against them. All runs that were left out once count together."""
    said = []
    if fitted.scale > UNSTEADY:
        said.append(f'the times of the page scatter {fitted.scale:.1f} times as much as the lab\'s person\'s: these runs do not look '
                    'like the lab\'s person at all')
    if not tasks:
        said.append('no check: runs of at least two tasks are needed to leave one out')
        return said
    own, public = (mean([size for part in (tasks, rounds) for one in part.values() for size in one[who]['steps'][0]])
                   for who in ('fitted', 'public'))
    if own > FAR:
        said.append(f'runs it has not seen are foretold only within {100 * own:.0f} %')
    if own >= public:
        said.append(f'it foretells runs it has not seen no better ({100 * own:.0f} %) than the public person does '
                    f'({100 * public:.0f} %)')
    return said


def numbers_of(priors, name, public):
    """The five numbers of a type of a person file, as logs against `public`."""
    kind, own = priors['types'][name], fitting.public_of(priors, name)
    base = json.loads(gaps.PUBLIC.read_text(encoding='utf-8'))
    own['eyes'] = kind['read_jp_cpm']['value'] / base['types'][fitting.LIKE]['read_jp_cpm']['value']
    own['notice'] = priors['shared']['t_notice_colour_s']['value'] / base['shared']['t_notice_colour_s']['value']
    return fitting.rescale(own, public)


def judge(person, found, table):
    """Totals only: this is also what the sealed runner says of held-back files."""
    priors = json.loads(Path(person).read_text(encoding='utf-8'))
    public = fitting.public_of(json.loads(gaps.PUBLIC.read_text(encoding='utf-8')), fitting.LIKE)
    data = Data(found, table)
    if not len(data):
        sys.exit('no gap between touches in these files: nothing to foretell')
    lines = [f'{len(data)} gaps']
    for name, theta in (('public', numpy.zeros(len(NAMES))), ('fitted', numbers_of(priors, 'owner', public))):
        gap = numpy.median(numpy.abs(numpy.log(predict(data, theta, public)) - data.y))
        line = f'{name} person: half of the gaps foretold within {100 * gap:.0f} %'
        steps, whole = (errors(of(found, table, theta, public))[0] for of in (steps_of, whole_of))
        if steps:
            line += f', the steps of {len(steps)} runs within {100 * mean(steps):.0f} %'
        if whole:
            line += f', their whole seconds within {100 * mean(whole):.0f} %'
        lines.append(line)
    return '\n'.join(lines)
