"""Intervals, computed here because the standard library has none."""

import math

LEVEL = 0.95


def _inside(probability, function):
    """The p in 0..1 where the falling `function` reaches `probability`."""
    low, high = 0.0, 1.0
    for _ in range(100):
        middle = (low + high) / 2
        low, high = (middle, high) if function(middle) > probability else (low, middle)
    return (low + high) / 2


def _at_most(k, n, p):
    """The chance of at most `k` in `n` tries of probability `p`."""
    if p <= 0:
        return 1.0
    if p >= 1:
        return 1.0 if k >= n else 0.0
    log_p, log_q, total = math.log(p), math.log1p(-p), 0.0
    for i in range(k + 1):
        total += math.exp(math.lgamma(n + 1) - math.lgamma(i + 1) - math.lgamma(n - i + 1) + i * log_p + (n - i) * log_q)
    return min(1.0, total)


def share(right, n):
    """The exact (Clopper-Pearson) interval of a share, both ends."""
    if n == 0:
        return 0.0, 1.0
    tail, wrong = (1 - LEVEL) / 2, n - right
    # In terms of the misses, which are few: that keeps the sums short.
    most = 1.0 if wrong == n else _inside(tail, lambda p: _at_most(wrong, n, p))
    least = 0.0 if wrong == 0 else _inside(1 - tail, lambda p: _at_most(wrong - 1, n, p))
    return 1 - most, 1 - least


def needed(goal, misses=0):
    """The smallest sample with `misses` misses whose interval lies above `goal`."""
    return _smallest(misses, lambda n: share(n - misses, n)[0] >= goal)


def _smallest(misses, enough):
    low, high = misses + 1, misses + 2
    while not enough(high):
        high *= 2
    while low < high:
        middle = (low + high) // 2
        low, high = (low, middle) if enough(middle) else (middle + 1, high)
    return low


# A person looks at the score every day and stops when it is good. The exact
# interval allows one look only. The one below holds for all looks together:
# it keeps every share that the sample does not make forty times less likely
# than a mixture of shares around the goal does (Robbins 1970, Ville 1939).

PRIOR = 0.5
EVIDENCE = math.log(2 / (1 - LEVEL))


def _log_beta(a, b):
    return math.lgamma(a) + math.lgamma(b) - math.lgamma(a + b)


def always(misses, n, goal):
    """The interval of the share of misses, however often one looks. `misses`
    and `n` need not be whole: a design effect makes both smaller."""
    if n <= 0:
        return 0.0, 1.0
    a, b = PRIOR, PRIOR / goal
    mixture = _log_beta(a + misses, b + n - misses) - _log_beta(a, b)

    def against(q):
        """How much the sample speaks against the share `q`."""
        said = (misses * math.log(q) if misses else 0.0) + ((n - misses) * math.log1p(-q) if n > misses else 0.0)
        return mixture - said

    best = min(max(misses / n, 1e-12), 1 - 1e-12)
    ends = []
    for edge in (0.0, 1.0):
        inside, outside = best, edge
        if (edge == 0.0 and not misses) or (edge == 1.0 and misses >= n):
            ends.append(edge)
            continue
        for _ in range(100):
            middle = (inside + outside) / 2
            if middle in (0.0, 1.0) or against(middle) < EVIDENCE:
                inside = middle
            else:
                outside = middle
        ends.append(outside)
    return ends[0], ends[1]


def needed_always(goal, misses=0):
    """As `needed`, for the interval that allows every look."""
    return _smallest(misses, lambda n: 1 - always(misses, n, 1 - goal)[1] >= goal)


def design_effect(clusters):
    """How many times a sample drawn in clusters `(right, count)` is worth less
    than one of single things: phrases of one terminal are lost together."""
    clusters = [cluster for cluster in clusters if cluster[1]]
    total, right = sum(n for _, n in clusters), sum(r for r, _ in clusters)
    if len(clusters) < 2 or right in (0, total):
        return 1.0
    share_ = right / total
    spread = sum((r - share_ * n) ** 2 for r, n in clusters) * len(clusters) / (len(clusters) - 1) / total ** 2
    return max(1.0, spread * total / (share_ * (1 - share_)))


def clustered(clusters, goal):
    """The interval of the share that is right, for clusters and every look."""
    total, right = sum(n for _, n in clusters), sum(r for r, _ in clusters)
    effect = design_effect(clusters)
    low, high = always((total - right) / effect, total / effect, 1 - goal)
    return 1 - high, 1 - low


def _student(t, freedom):
    """The chance that Student's t stays below `t` > 0, by Simpson's rule."""
    scale = math.exp(math.lgamma((freedom + 1) / 2) - math.lgamma(freedom / 2)) / math.sqrt(freedom * math.pi)
    steps = 2000
    width = t / steps

    def density(x):
        return (1 + x * x / freedom) ** (-(freedom + 1) / 2)

    total = density(0) + density(t) + sum((4 if i % 2 else 2) * density(i * width) for i in range(1, steps))
    return 0.5 + scale * total * width / 3


def mean(values, level=LEVEL):
    """`(mean, low, high)`; the interval is open when there is one value."""
    n = len(values)
    middle = sum(values) / n
    if n < 2:
        return middle, -math.inf, math.inf
    spread = math.sqrt(sum((value - middle) ** 2 for value in values) / (n - 1) / n)
    low, high = 0.0, 1000.0
    for _ in range(60):
        half = (low + high) / 2
        low, high = (half, high) if _student(half, n - 1) < 1 - (1 - level) / 2 else (low, half)
    return middle, middle - high * spread, middle + high * spread
