"""The statistics of docs/ux-lab.md.

Every number compares a design with the baseline program (commit 2c5fd08 in
its own lab) on the same task, device, person and seed. The seed is the unit
that repeats: all runs of one seed stay together when the bootstrap draws.
Bounds are one-sided 90 % bounds.
"""
import math
import random
from statistics import NormalDist

LEVEL = 0.90
#: The owner's goal: a third of the time, half the taps.
GOAL = {'time': math.log(1 / 3), 'taps': math.log(1 / 2)}
#: A run that did not reach its goal counts as this many times the baseline,
#: and as one error. It must never look fast because it gave up early.
UNFINISHED = 3.0
#: "No more errors" can only be shown within a margin: per run, so 0.05 is one
#: more error in twenty tasks.
MARGIN = 0.05
#: In the rank rounds a design is only taken out on much stronger evidence: a
#: few unlucky runs must not end a good one. The score has the errors as well.
EARLY_LEVEL = 0.99
METRICS = ('time', 'taps', 'errors', 'missed', 'unfinished')
RATIOS = ('time', 'taps')
ERRORS = ('wrong_answer', 'wrong_agent', 'stray_keys')


def finished(record):
    return bool(record.get('done')) and not record.get('failed')


def touches(record):
    """Taps and software keys: both are taps to the owner."""
    return record.get('taps', 0) + record.get('keys', 0)


def seconds(record):
    """The time a design can change: without `idle_seconds`, in which nobody
    waited yet and there was nothing to do."""
    return record.get('seconds', 0.0) - record.get('idle_seconds', 0.0)


def errors(record):
    counts = record.get('errors', {})
    return sum(counts.get(name, 0) for name in ERRORS) + (not finished(record))


def doable(weights, records):
    """The weights without the tasks that nobody finished with any design: the
    simulated user cannot do them, so they say nothing of a design. Kept in,
    each would pull every ratio towards 1."""
    done = {record['task'] for record in records if finished(record)}
    return {task: weight if task in done else 0.0 for task, weight in weights.items()}


def compare(record, base):
    """One run against the baseline's run of the same setting, by METRICS."""
    ends, base_ends = finished(record), finished(base)

    def ratio(mine, theirs, least):
        if ends:
            return math.log(max(mine, least) / max(theirs, least))
        if not base_ends:
            return 0.0  # neither arrived: no evidence for either
        return math.log(max(mine / max(theirs, least), UNFINISHED))

    return (ratio(seconds(record), seconds(base), 0.1),
            # Nobody can tap less than not at all: none counts as half a tap.
            ratio(touches(record), touches(base), 0.5),
            float(errors(record) - errors(base)),
            float(record.get('missed', 0) - base.get('missed', 0)),
            float(base_ends - ends))


def t_factor(clusters, level=LEVEL):
    """How much wider a bound must be with few seeds: Student's t against the
    normal, and the bootstrap's own missing degree of freedom."""
    if clusters < 2:
        return math.inf
    z, v = NormalDist().inv_cdf(level), clusters - 1
    t = (z + (z**3 + z) / (4 * v) + (5 * z**5 + 16 * z**3 + 3 * z) / (96 * v**2)
         + (3 * z**7 + 19 * z**5 + 17 * z**3 - 15 * z) / (384 * v**3))
    return t / z * math.sqrt(clusters / v)


class Sample:
    """The compared runs of one design: `rows` is `[(task, seed, values)]`."""

    def __init__(self, rows, weights):
        self.runs = len(rows)
        self.seeds = sorted({seed for _, seed, _ in rows})
        self.tasks = sorted({task for task, _, _ in rows})
        total = sum(weights.get(task, 1.0) for task in self.tasks) or 1.0
        self.weights = {task: weights.get(task, 1.0) / total for task in self.tasks}
        width = len(METRICS)
        self.cells = {seed: {} for seed in self.seeds}
        for task, seed, values in rows:
            cell = self.cells[seed].setdefault(task, [0, [0.0] * width])
            cell[0] += 1
            for index in range(width):
                cell[1][index] += values[index]
        self.mean = self.estimate(self.seeds)

    def estimate(self, seeds):
        """The weighted mean over tasks, of the mean over the runs of a task."""
        counts, sums = dict.fromkeys(self.tasks, 0), {task: [0.0] * len(METRICS) for task in self.tasks}
        for seed in seeds:
            for task, (count, values) in self.cells[seed].items():
                counts[task] += count
                total = sums[task]
                for index, value in enumerate(values):
                    total[index] += value
        present = [task for task in self.tasks if counts[task]]
        whole = sum(self.weights[task] for task in present) or 1.0
        return [sum(self.weights[task] / whole * sums[task][index] / counts[task] for task in present)
                for index in range(len(METRICS))]

    def draws(self, count, rng):
        """Bootstrap estimates, drawing whole seeds."""
        shapes = {tuple(sorted((task, cell[0]) for task, cell in self.cells[seed].items())) for seed in self.seeds}
        size = len(self.seeds)
        if len(shapes) > 1:
            return [self.estimate(rng.choices(self.seeds, k=size)) for _ in range(count)]
        # Every seed ran the same tasks: the estimate is the mean of the seeds' own.
        own = [self.estimate([seed]) for seed in self.seeds]
        return [[sum(column) / size for column in zip(*rng.choices(own, k=size))] for _ in range(count)]


def quantile(ordered, share):
    at = share * (len(ordered) - 1)
    low = math.floor(at)
    high = min(low + 1, len(ordered) - 1)
    return ordered[low] + (ordered[high] - ordered[low]) * (at - low)


def spread(estimate, values, clusters, level=LEVEL):
    """(low, high): each a one-sided bound at `level`."""
    if clusters < 2:
        return -math.inf, math.inf
    ordered = sorted(value - estimate for value in values)
    factor = t_factor(clusters, level)
    return estimate + factor * quantile(ordered, 1 - level), estimate + factor * quantile(ordered, level)


def share(value, goal):
    """How far on the way to the goal, 1 = reached. What goes beyond the goal
    counts a quarter: it must not pay for the other half of the goal."""
    way = value / goal
    return way if way <= 1 else 1 + (way - 1) / 4


def score(values):
    """What designs are ranked by: half the way in time, half in taps, less
    what more errors and more missed agents cost (0.1 more a run: 0.2)."""
    time, taps, wrong, missed, _ = values
    return (share(time, GOAL['time']) + share(taps, GOAL['taps'])) / 2 - 2 * (max(wrong, 0) + max(missed, 0))


def judge(sample, rng, draws=2000):
    """Estimates, bounds and what they allow to say, for one design."""
    made = sample.draws(draws, rng) if len(sample.seeds) > 1 else []
    clusters = len(sample.seeds) if made else 0
    result = {'runs': sample.runs, 'seeds': len(sample.seeds), 'score': score(sample.mean)}
    result['score_low'], result['score_high'] = spread(result['score'], [score(one) for one in made], clusters)
    strict = {}
    for index, name in enumerate(METRICS):
        value, column = sample.mean[index], [one[index] for one in made]
        low, high = spread(value, column, clusters)
        if name not in RATIOS and made:
            # Runs without a single event still allow a rate of 2.3 / runs.
            high = max(high, value + math.log(1 / (1 - LEVEL)) / sample.runs)
        result[name] = {'value': value, 'low': low, 'high': high}
        strict[name] = spread(value, column, clusters, 1 - (1 - LEVEL) / 4)[0]
    result['worse'] = [name for name in ('time', 'taps', 'errors', 'missed') if strict[name] > 0]
    # Errors and missed agents together are one test, so each has half its risk.
    for veto, level in (('veto', LEVEL), ('early_veto', EARLY_LEVEL)):
        result[veto] = [name for name in ('errors', 'missed') if made and spread(
            result[name]['value'], [one[METRICS.index(name)] for one in made], clusters, 1 - (1 - level) / 2)[0] > 0]
    result['no_worse'] = all(result[name]['high'] <= MARGIN for name in ('errors', 'missed'))
    result['better'] = result['score_low'] > 0 and not result['veto']
    result['goal'] = {name: result[name]['high'] <= GOAL[name] for name in RATIOS}
    result['goal']['errors'] = result['no_worse']
    return result


#: Designs with and without a value before its effect is estimated.
LEAST = 12


def effects(designs, rows, active, level=LEVEL):
    """Which values help: a least-squares fit of the first round's results on
    the values the designs have, all fields at once.

    `designs` is `{id: design}`, `rows` is `{id: [values by METRICS]}`,
    `active` lists the (field, value) pairs to estimate. Returns one entry per
    pair with the change of each metric and its standard error.
    """
    names = [pair for pair in active
             if LEAST <= sum(designs[key].get(pair[0]) == pair[1] for key in rows) <= len(rows) - LEAST]
    size = len(names) + 1
    if len(rows) < size + 10:
        return []
    features = {key: [1.0, *(float(designs[key].get(field) == value) for field, value in names)] for key in rows}
    gram = [[0.0] * size for _ in range(size)]
    for x in features.values():
        used = [index for index, value in enumerate(x) if value]
        for i in used:
            for j in used:
                gram[i][j] += 1.0
    for index in range(1, size):
        gram[index][index] += 0.5  # a little ridge: fields that go together stay solvable
    inverse = invert(gram)
    found = [{'field': field, 'value': value,
              'designs': sum(designs[key].get(field) == value for key in rows)} for field, value in names]
    for metric, name in enumerate(METRICS):
        right = [0.0] * size
        for key, x in features.items():
            for index, value in enumerate(x):
                right[index] += value * rows[key][metric]
        beta = [sum(a * b for a, b in zip(line, right)) for line in inverse]
        middle, rest = [[0.0] * size for _ in range(size)], 0.0
        for key, x in features.items():
            used = [index for index, value in enumerate(x) if value]
            left = (rows[key][metric] - sum(beta[i] for i in used)) ** 2
            rest += left
            for i in used:
                for j in used:
                    middle[i][j] += left
        scale = len(rows) / (len(rows) - size)
        for at, entry in enumerate(found, start=1):
            line = inverse[at]
            variance = sum(line[i] * sum(middle[i][j] * line[j] for j in range(size)) for i in range(size))
            # The larger of two errors: a value that few designs have can look
            # certain only because nothing rare happened to those few.
            plain = rest / len(rows) * line[at]
            entry[name] = {'value': beta[at], 'error': math.sqrt(max(variance, plain) * scale)}
    tests = max(2 * len(found), 1)
    clear = NormalDist().inv_cdf(1 - (1 - level) / tests)
    for entry in found:
        for name in METRICS:
            part = entry[name]
            part['clear'] = part['error'] > 0 and abs(part['value']) > clear * part['error']
    return found


def invert(matrix):
    size = len(matrix)
    work = [[*row, *(float(i == j) for j in range(size))] for i, row in enumerate(matrix)]
    for column in range(size):
        pivot = max(range(column, size), key=lambda row: abs(work[row][column]))
        work[column], work[pivot] = work[pivot], work[column]
        head = work[column][column]
        work[column] = [value / head for value in work[column]]
        for row in range(size):
            if row != column and work[row][column]:
                by = work[row][column]
                work[row] = [a - by * b for a, b in zip(work[row], work[column])]
    return [row[size:] for row in work]


def seeded(*parts):
    """A random stream of its own for every purpose, the same on every machine."""
    return random.Random(':'.join(str(part) for part in parts))
