"""The five numbers of a person, and the most likely ones for the gaps of
`gaps.py`: the model behind `fit.py`, stated in docs/ux-lab.md."""
import math

try:
    import numpy
except ImportError:  # told by fit.py, after --help
    numpy = None

import gaps

NAMES = ('a', 'b', 'eyes', 'mental', 'notice')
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
    """Gaps as arrays, each with its row of the table. Late questions and
    breaks tell nothing of the person's numbers and are counted only. `whole`
    takes them in, to foretell all of a run: then the lab says whether a
    question is one that is found late, not the run itself."""

    def __init__(self, found, table, whole=False):
        rows, self.kinds, spread, astray, self.unknown, self.out = [], [], [], [], [], []
        for gap in found:
            if gap.out and not whole:
                self.out.append(gap)
                continue
            key, row = gaps.row_for(table, gap, whole)
            if row is None:
                self.unknown.append(gap)
                continue
            work = gap.run is None
            limit = KIND_AT_WORK if work else KIND_BY_HAND if not row['n'] else KIND
            rows.append((gap, row))
            kind = key.split('/')[-1]  # `late` where the question is foretold so
            self.kinds.append('work ' + kind if work else kind if row['n'] else 'by hand ' + key)
            spread.append(limit)
            unseen = gap.kind.startswith(gaps.QUESTION)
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
        self.work = numpy.array([gap.run is None for gap in self.gaps], dtype=int)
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
    """The numbers as logs against the public ones, how far they may be off,
    and by how much the times scatter more than the lab's person's: on the page
    (`scale`) and, apart from it, in real work."""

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
    kind of gap may be longer or shorter than the lab's person makes it. Real
    work scatters by itself, as nobody knows what was read, and must not blur
    the page's gaps. The curvature at the best point gives the spread of what
    is not known."""
    start = numpy.zeros(len(NAMES)) if start is None else start
    count, many = len(data), len(data.limits)
    theta, kinds, scales = start.copy(), numpy.zeros(many), numpy.array([1.2, 1.2])
    prior = numpy.concatenate([spread ** -2.0, data.limits ** -2.0])
    if not count:
        return Fitted(theta, numpy.diag(spread ** 2), {}, scales[0], spread, 0)
    members = numpy.zeros((count, many))
    members[numpy.arange(count), data.kind] = 1.0
    hessian = numpy.diag(prior)
    for _ in range(rounds):
        total, slopes = data.seconds(theta, public)
        error = data.y - numpy.log(total) - data.shift - kinds[data.kind]
        noise = data.noise * scales[data.work]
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
        for work in (0, 1):
            here = data.work == work
            scales[work] = math.sqrt((numpy.sum((weight * (error / data.noise) ** 2)[here]) + 20.0 * 1.2 ** 2)
                                     / (numpy.sum(belongs[here]) + 20.0))
        if numpy.max(numpy.abs(step)) < 1e-6:
            break
    cover = numpy.linalg.inv(hessian)[:len(NAMES), :len(NAMES)]
    names = {kind: float(kinds[data.kind[index]]) for index, kind in enumerate(data.kinds)}
    return Fitted(theta, cover, names, scales[0], spread, count)


def predict(data, theta, public, kinds=None):
    """The expected seconds of each gap: a mean, so that a run's gaps add up."""
    total, _ = data.seconds(theta, public)
    extra = numpy.array([(kinds or {}).get(kind, 0.0) for kind in data.kinds])
    return total * numpy.exp(data.shift + extra + 0.5 * numpy.minimum(data.noise, 0.8) ** 2)
