"""The rows of the score, and how a number becomes a verdict."""

import math

from . import stats


def rounded(value):
    """A measured number as somebody reads it: three figures, or one decimal."""
    if not isinstance(value, float) or not math.isfinite(value):
        return value
    return round(value, 1) if abs(value) >= 100 else float(f"{value:.3g}")


class Table:
    def __init__(self):
        self.rows = []

    def add(self, name, value=None, goal=None, unit="", sample=0, of="", interval=(None, None), verdict="no goal",
            reason="", **numbers):
        low, high = (None if end is None or math.isinf(end) else round(end, 4) for end in interval)
        self.rows.append({
            "id": name, "value": None if value is None else round(value, 4), "goal": goal, "unit": unit,
            "sample": rounded(sample), "of": of,
            "low": low, "high": high, "verdict": verdict, "reason": reason,
            "numbers": {name: rounded(given) for name, given in numbers.items()}})

    def share(self, name, right, count, of):
        """A row for `right` of `count` that proves nothing by itself."""
        interval = [100 * end for end in stats.share(right, count)] if count else (None, None)
        self.add(name, 100 * right / count if count else None, None, "%", count, of, interval)

    def none(self, name, bad, sample, of, need, fail=("", {})):
        """A row about something that must not be there at all. One case is
        enough to fail; to pass, `need` have to have been looked at."""
        (reason, numbers), verdict = ("", {}), "pass"
        if bad:
            verdict, (reason, numbers) = "fail", fail
        elif sample < need:
            verdict, reason = "not enough data", "more" if sample else "none"
            numbers = {"need": need, "have": sample} if sample else {}
        self.add(name, bad, 0, "", sample, of, verdict=verdict, reason=reason, **numbers)

    def limited(self, name, percent, most, sample, of, need):
        """A row for a share that has to stay below a limit."""
        if sample and percent > most:
            self.add(name, percent, most, "%", sample, of, verdict="fail")
        elif sample >= need:
            self.add(name, percent, most, "%", sample, of, verdict="pass")
        else:
            self.add(name, percent, most, "%", sample, of, verdict="not enough data", reason="more" if sample else "none",
                     **({"need": need, "have": sample} if sample else {}))

    def grouped(self, name, clusters, of, goal, blocked=("", {}), told=("", {})):
        """A row with a goal, for a sample drawn in clusters `(right, count)`
        and looked at every day. `blocked` is a reason that forbids a pass,
        `told` what else belongs to it."""
        right, count = sum(r for r, _ in clusters), sum(n for _, n in clusters)
        if not count:
            self.add(name, None, goal, "%", verdict="not enough data", reason="none")
            return
        low, high = (100 * end for end in stats.clustered(clusters, goal / 100))
        (reason, numbers), verdict = told, "not enough data"
        if high < goal:
            verdict = "fail"
        elif low >= goal and not blocked[0]:
            verdict = "pass"
        elif low >= goal:
            reason, numbers = blocked
        else:
            effect = stats.design_effect(clusters)
            need = stats.needed_always(goal / 100, (count - right) / effect) * effect
            reason, numbers = "more", {"need": math.ceil(need), "have": count}
        self.add(name, 100 * right / count, goal, "%", count, of, (low, high), verdict, reason, **numbers)
