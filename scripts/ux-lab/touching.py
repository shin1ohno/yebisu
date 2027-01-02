"""From what `watching.py` saw to the touches `recording.py` writes.

Round marks are drawn fingers only in a video that draws the finger: when most
of the touches the app itself shows had a mark under them. The pointer of a
trackpad, a badge or a picture that comes and goes has not, and then no mark
counts. A mark that travels while no list follows it is a pointer in any video.

A place on a software keyboard is a letter, and a floating keyboard is not told
from the app under it. So a mark gives a touch its time and nothing else: where
it was is said only by what the app did, and only as a region of the app. A
mark that nothing large answered may be on a key, and is not told at all. Of
keys typed one after the other only the first and the last are told, because
the rhythm, the number and the ones not seen would tell of the text as well.
"""
import statistics

from recording import ABOUT, KEY, QUIET, RATE, TILE, TOP, VERSION, WHAT, frames, least
from watching import P, Watch

# A finger that wanders less still taps (the app's own rule), points; a longer
# contact is none; a mark this much before or after what the app did caused it.
WANDER, LONG = 12, 3.0
BEFORE, AFTER = 0.35, 0.6
# The share of the app's answers that need a mark for the finger to be drawn.
MOST = 0.6
# Keys this close together are one piece of typing; what the screen does this
# close to a key the key did; seconds.
TYPING, BY_KEY = 2.0, 0.3


def rolled(watch, dot):
    """The list that followed the mark, if any."""
    return next((name for moment, name in watch.moved if 0 <= moment - dot.since < 0.5), None)


def fingers(watches):
    """The marks that are drawn fingers, for each watch: none unless the video
    draws the finger."""
    likely = [[dot for dot in watch.gone if dot.until - dot.since <= LONG
               and (dot.far * P <= WANDER or rolled(watch, dot))] for watch in watches]
    sizes = [dot.radius for dots in likely for dot in dots]
    if len(sizes) < 3:
        return [[] for _ in watches]
    # Drawn fingers have one size; other round things that came do not. Keys do
    # not count, as no app can draw a finger over the software keyboard.
    usual = statistics.median(sizes)
    likely = [[dot for dot in dots if abs(dot.radius - usual) <= max(2.5, 0.12 * usual)] for dots in likely]
    told = [any(-BEFORE < guess.at - dot.since < AFTER for dot in dots)
            for watch, dots in zip(watches, likely) for guess in real(watch) if guess.kind != 'key']
    drawn = len(told) >= 3 and sum(told) >= MOST * len(told)
    return likely if drawn else [[] for _ in watches]


def answered(watch, dot):
    """Whether something larger than a key changed at the height of the mark
    soon after it came."""
    y = dot.trail[0][1] * P
    return any(burst[2] == dot.region and burst[3] - 24 <= y <= burst[4] + 24 and 0.03 < burst[0] - dot.since < 1.0
               for burst in watch.changes if is_large(watch, burst))


def real(watch):
    """The inferred touches, less those that a key did, and the keyboard that
    comes up by itself after a tap that opened an agent."""
    guesses = sorted(watch.guessed, key=lambda guess: guess.at)
    keys = [guess.at for guess in guesses if guess.kind == 'key']
    guesses = [guess for guess in guesses if guess.kind != 'tap' or all(abs(guess.at - at) > BY_KEY for at in keys)]
    return [guess for guess in guesses if guess.region != 'terminal' or guess.kind != 'tap'
            or not any(0 <= guess.at - other.at < 1.0 for other in guesses if other is not guess)]


def without_typing(touches):
    """Of keys typed one after the other the first and the last."""
    def joined(one, two):
        return one[1] == two[1] == 'key' and two[0] - one[0] < TYPING
    return [touch for before, touch, after in zip([None, *touches], touches, [*touches[1:], None])
            if not (before and after and joined(before, touch) and joined(touch, after))]


def touches_of(watch, marks):
    """The touches of one part as [seconds, kind, region, seen, ms off]:
    what the app did says which touch it was, a drawn finger when."""
    left, found = sorted(marks, key=lambda dot: dot.since), []
    for guess in real(watch):
        near = [dot for dot in left if -BEFORE < guess.at - dot.since < AFTER]
        dot = min(near, key=lambda dot: abs(guess.at - dot.since)) if near else None
        if dot:
            left.remove(dot)
        if dot and guess.kind != 'key':
            found.append([dot.since - 0.5 / RATE, guess.kind, guess.region, 1, round(500 / RATE)])
        else:
            found.append([guess.at, guess.kind, guess.region, 0, guess.off])
    for dot in left:
        name = rolled(watch, dot)
        if name or answered(watch, dot):
            kind, region = ('scroll', name) if name else ('tap', 'screen')
            found.append([dot.since - 0.5 / RATE, kind, region, 1, round(500 / RATE)])
    return without_typing(sorted(found, key=lambda touch: touch[0]))


def timings(video, window, parts):
    """The document `recording.py` writes, for these parts of the video."""
    watches = []
    for begin, end in parts:
        watch = Watch(window, begin)
        for picture in frames(video, window, begin, end):
            watch.step(picture)
        watch.finish()
        watches.append((watch, end))

    def ms(seconds):
        return max(0, round(seconds * 1000))
    touches, changes, pauses = [], [], []
    for (watch, end), marks in zip(watches, fingers([watch for watch, _ in watches])):
        touches += [[ms(at), *told] for at, *told in touches_of(watch, marks)]
        changes += [[ms(burst[0]), ms(burst[1] - burst[0]), burst[2], percent(watch, burst)]
                    for burst in sorted(watch.changes) if is_large(watch, burst)]
        moments = sorted([watch.begin, end, *(time for burst in watch.changes for time in burst[:2]),
                          *(dot.since for dot in watch.gone), *(guess.at for guess in watch.guessed)])
        pauses += [[ms(a), ms(b)] for a, b in zip(moments, moments[1:])
                   if b - a >= QUIET and not any(c[0] < b and c[1] > a for c in watch.changes)]
    return {'what': WHAT, 'about': ABOUT, 'version': VERSION, 'window': [int(side) for side in window],
            'parts': [[ms(begin), ms(end)] for begin, end in parts], 'touches': touches, 'changes': changes,
            'pauses': pauses}


def percent(watch, burst):
    """The part of its region that a change took at its widest."""
    window, region = watch.window, burst[2]
    tiles = window[0] * window[1] / (TILE * P) ** 2
    if region == 'sidebar':
        tiles *= watch.side / window[0]
    elif region in ('tabs', 'status'):
        tiles *= TOP / window[1]
    elif region == 'terminal':
        tiles *= (window[0] - watch.side) / window[0]
    elif region == 'keyboard':
        tiles *= 0.4
    return min(100, round(100 * burst[5] / max(1.0, tiles)))


def is_large(watch, burst):
    """Whether a change is too large for a key and what it types."""
    return burst[5] * (TILE * P) ** 2 >= KEY and percent(watch, burst) >= least(burst[2], watch.window)
