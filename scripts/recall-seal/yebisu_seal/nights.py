"""`choose`: sets real nights aside at random, before anyone has looked."""

import datetime
import random

from .home import night_bounds
from .say import Refusal, say


def now_ms():
    return int(datetime.datetime.now().timestamp() * 1000)


def choose(home, count, ahead, past, start, end):
    """Draws `count` nights from the next `ahead` ones, or from the last `past`.

    A night drawn from the past may have been looked at, so it is marked and
    the score tells how many of those there are.
    """
    try:
        night_bounds("2026-01-01", start, end)
    except ValueError as error:
        raise Refusal("bad_time") from error
    now, today = now_ms(), datetime.date.today()
    # Tonight has begun when its start has passed, so it is not ahead any more.
    days = [-n for n in range(1, past + 1)] if past else range(0, ahead)
    keys = [(today + datetime.timedelta(days=day)).isoformat() for day in days]
    kept = home.get("nights.json") or {"start": start, "end": end, "nights": []}
    start, end = kept["start"], kept["end"]
    have = {night["key"] for night in kept["nights"]}
    free = [key for key in keys if key not in have and (past or night_bounds(key, start, end)[0] > now)]
    drawn = random.SystemRandom().sample(free, min(count, len(free)))
    for key in sorted(drawn):
        first, last = night_bounds(key, start, end)
        kept["nights"].append({"key": key, "from": first, "to": last, "chosen": now})
    home.put("nights.json", kept)
    say("chosen", new=len(drawn), total=len(kept["nights"]),
        before=sum(1 for night in kept["nights"] if night["chosen"] < night["from"]))


def ready(home, periods, now):
    """The nights that can be scored now: over, never scored, and recorded
    whole by the present build of the recorder."""
    kept = home.get("nights.json")
    if not kept:
        raise Refusal("not_chosen")
    used = {row["night"] for row in home.rows("results/started.jsonl")}
    begins = periods[-1]["from"] if periods else 0
    return [night for night in kept["nights"]
            if night["to"] < now and night["key"] not in used and night["from"] >= begins]
