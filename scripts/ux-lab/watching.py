"""What moved in a screen recording, for `recording.py`: small grey pictures
in, times and places out. Of the pictures only the one before is kept, and,
while a round mark lies on the screen, the one before the mark came.

A round mark is a disc that appears, stays or moves, and goes: a drawn finger
or the pointer of a trackpad; `touching.py` tells them apart. Without one a
touch is inferred from what only a touch does in this app: a row of the sidebar
takes the marking of the shown agent, a list follows the finger, a key of the
software keyboard turns dark, the keyboard comes up.
"""
from dataclasses import dataclass, field

import numpy

from recording import CHANGED, RAIL, RATE, SIDEBAR, STATUS, TILE, TOP

# Pixels of the small picture: two points each.
P = 2
DOT_LEAST, DOT_MOST = 20 / P, 90 / P
# How long after a touch the screen follows, and how far off that guess is, ms.
LATE_OPEN, LATE_LIST, LATE_KEY, LATE_KEYBOARD = 190, 70, 30, 150
OFF_OPEN, OFF_LIST, OFF_KEY, OFF_KEYBOARD = 120, 50, 30, 120
# What a tap marks stays marked; what goes back sooner was a key of a floating
# keyboard over it, seconds.
STAYS = 1.5
# How far a round mark may go from one picture to the next, small pixels.
REACH = 60


@dataclass(eq=False)
class Dot:
    """A round mark: where it is, in small pixels, since when, how far it is or
    was from where it came, and when it went."""
    since: float
    x: float
    y: float
    radius: float
    ground: object
    region: str
    strength: float = 0.0
    trail: list = field(default_factory=list)
    far: float = 0.0
    until: float | None = None

    def __post_init__(self):
        self.trail = [(self.x, self.y)]

    def goes_to(self, x, y):
        self.x, self.y = x, y
        self.trail.append((x, y))
        self.far = max(self.far, self.off(*self.trail[0]))

    def off(self, x, y):
        return float(numpy.hypot(x - self.x, y - self.y))

    def did(self, x, y):
        """Whether a change here is the mark, or the place it has just left."""
        return any(numpy.hypot(x - at[0], y - at[1]) < self.radius * 1.6 for at in self.trail[-3:])


@dataclass(eq=False)
class Guess:
    """A touch inferred from what the app did, and how far its time may be off, ms."""
    at: float
    kind: str
    region: str
    off: int


def pieces(tiles, most=8000):
    """The connected groups of changed tiles, as (top, left, bottom, right,
    count); more than `most` changed tiles count as one group."""
    left = {(int(y), int(x)) for y, x in zip(*numpy.nonzero(tiles))}
    if len(left) > most:
        ys, xs = numpy.nonzero(tiles)
        return [(int(ys.min()), int(xs.min()), int(ys.max()) + 1, int(xs.max()) + 1, len(left))]
    found = []
    while left:
        queue, count = [left.pop()], 0
        top, side, bottom, right = queue[0][0], queue[0][1], queue[0][0], queue[0][1]
        while queue:
            y, x = queue.pop()
            count += 1
            top, bottom, side, right = min(top, y), max(bottom, y), min(side, x), max(right, x)
            for near in ((y + dy, x + dx) for dy in (-1, 0, 1) for dx in (-1, 0, 1)):
                if near in left:
                    left.remove(near)
                    queue.append(near)
        found.append((top, side, bottom + 1, right + 1, count))
    return found


def tiles_of(changed):
    """Which tiles of a map of changed pixels changed."""
    height, width = changed.shape
    return changed.reshape(height // TILE, TILE, width // TILE, TILE).sum(axis=(1, 3)) >= 3


def disc(changed, sign, piece):
    """The middle and radius of a disc that came or went as one, else None."""
    top, left, bottom, right = (side * TILE for side in piece[:4])
    part = changed[top:bottom, left:right]
    ys, xs = numpy.nonzero(part)
    if not len(ys):
        return None
    y0, y1, x0, x1 = ys.min(), ys.max() + 1, xs.min(), xs.max() + 1
    height, width = y1 - y0, x1 - x0
    if not (DOT_LEAST <= height <= DOT_MOST and DOT_LEAST <= width <= DOT_MOST) or abs(height - width) > 5:
        return None
    radius, middle = (height + width) / 4, ((y0 + y1 - 1) / 2, (x0 + x1 - 1) / 2)
    grid_y, grid_x = numpy.ogrid[:part.shape[0], :part.shape[1]]
    far = numpy.hypot(grid_y - middle[0], grid_x - middle[1])
    inside, outside = far < radius * 0.9, (far > radius * 1.1) & (far < radius * 1.45)
    if part[inside].mean() < 0.8 or (outside.any() and part[outside].mean() > 0.15):
        return None
    way = sign[top:bottom, left:right][inside].mean()
    return (left + middle[1], top + middle[0], radius) if abs(way) > 0.6 else None


def shift(before, after, most=70):
    """How many pixels the rows of a region moved down (up is negative), and
    None when it did not move as a whole."""
    height, width = before.shape
    cut = width // 6 * 6
    if height < 40 or not cut:
        return None
    a = before[:, :cut].reshape(height, 6, -1).mean(axis=2)
    b = after[:, :cut].reshape(height, 6, -1).mean(axis=2)
    still = numpy.abs(a - b).mean()
    if still < 0.8:
        return None
    best, way = still, 0
    for step in range(1, min(most, height // 2)):
        for sign in (step, -step):
            one, two = (a[:-step], b[step:]) if sign > 0 else (a[step:], b[:-step])
            error = numpy.abs(one - two).mean()
            if error < best:
                best, way = error, sign
    return way if way and best < 0.45 * still else None


def keyboard_top(picture):
    """Where the software keyboard begins, points: an edge between two strips
    that are each of one grey from side to side, the app's status bar and the
    keyboard. The bar's own upper edge can look the same; it lies 44 points
    above the real one, or too low for a keyboard."""
    height, thick = picture.shape[0], 3
    start, end = int(height * 0.45), int(height * 0.9)

    def plain(rows):
        middle = numpy.median(rows)
        return middle, (numpy.abs(rows - middle) <= 4).mean() >= 0.9
    edges = []
    for y in range(start, end):
        (above, one), (below, two) = plain(picture[y - thick - 1:y - 1]), plain(picture[y + 1:y + 1 + thick])
        if one and two and abs(above - below) > 5 and (not edges or y - edges[-1] > 4):
            edges.append(y)
    bar = (STATUS - 20) // P
    edges = [y for y in edges if not any(abs(other - y - bar) <= 2 for other in edges)]
    return edges[0] * P if edges else None


class Watch:
    """Follows one part of a recording from picture to picture."""

    def __init__(self, window, begin):
        self.window, self.begin = window, begin
        self.last, self.count = None, 0
        self.side = 0  # the width of the sidebar, points
        self.keyboard = None  # the keyboard's top, points
        self.dots, self.gone = [], []  # the round marks on the screen, and those that went
        self.guessed = []
        self.doubted = []  # guesses from a small part of the screen, until it has stayed as it is
        self.back = []  # the parts that went back with this picture
        self.open, self.changes, self.moved = [], [], []
        self.rolling, self.keys = {}, []
        self.moved_in = -9.0  # when the terminal took another size

    def now(self):
        return self.begin + self.count / RATE

    # Where things are

    def region(self, x, y):
        if self.keyboard is not None and y >= self.keyboard:
            return 'keyboard'
        if x < self.side:
            return 'sidebar'
        if y < TOP:
            return 'tabs'
        return 'status' if y >= (self.keyboard or self.window[1]) - STATUS else 'terminal'

    def look_around(self, picture):
        """Finds the sidebar's edge and the keyboard's top by their lines."""
        height, width = picture.shape
        was = (self.side, self.keyboard)
        self.keyboard = keyboard_top(picture)
        body = picture[TOP // P:min(height * 5 // 6, (self.keyboard or 9999) // P - STATUS // P)]
        for side in (SIDEBAR, RAIL):
            at = side // P
            if at + 3 < width:
                lines = numpy.abs(body[:, at - 2:at + 3] - body[:, at - 3:at + 2])
                if (lines.max(axis=1) >= 4).mean() > 0.8:
                    self.side = side
                    break
        else:
            self.side = 0 if self.window[0] < 700 else self.side
        if was != (self.side, self.keyboard):
            self.moved_in = self.now()

    # One picture

    def step(self, picture):
        self.count += 1
        last, self.last = self.last, picture
        if last is None:
            self.look_around(picture)
            return
        now, change = self.now(), picture - last
        self.reconsider(now, picture)
        changed = numpy.abs(change) > CHANGED
        if not changed.any():
            self.settle(now)
            return
        tiles = tiles_of(changed)
        found = pieces(tiles)
        found = self.fingers(now, picture, last, changed, numpy.sign(change), found)
        self.lists(now, picture, last, tiles)
        keys = [self.is_key(piece) for piece in found]
        for piece, key in zip(found, keys):
            # One finger darkens one key, and may open a sign over it.
            if key and sum(keys) <= 2:
                self.key(now, (piece[1] + piece[3]) / 2 * TILE * P, (piece[0] + piece[2]) / 2 * TILE * P)
            else:
                self.piece(now, piece, picture, last)
        if tiles.mean() > 0.12:
            self.look_around(picture)
        self.settle(now)

    def fingers(self, now, picture, last, changed, sign, found):
        """Takes what round marks changed out of what changed: a drawn finger
        or a pointer that comes, moves or goes."""
        for dot in list(self.dots):
            if not self.follow(dot, picture):
                dot.until, dot.ground = now, None
                self.dots.remove(dot)
                self.gone.append(dot)
        rest = []
        for piece in found:
            middle_x, middle_y = (piece[1] + piece[3]) / 2 * TILE, (piece[0] + piece[2]) / 2 * TILE
            size = max(piece[2] - piece[0], piece[3] - piece[1]) * TILE
            if any(size <= dot.radius * 3 and dot.did(middle_x, middle_y)
                   for dot in [*self.dots, *(dot for dot in self.gone[-4:] if now - dot.until < 0.35)]):
                continue
            circle = disc(changed, sign, piece)
            if circle and len(self.dots) < 4:
                x, y, radius = circle
                # Over text a mark that travels is lost and found again.
                dot = next((old for old in self.gone[-4:] if now - old.until < 0.1 and old.off(x, y) < 2 * REACH
                            and abs(old.radius - radius) <= 0.25 * radius), None)
                if dot:
                    self.gone.remove(dot)
                    dot.goes_to(x, y)
                    dot.until, dot.ground = None, last
                else:
                    dot = Dot(now, x, y, radius, last, self.region(x * P, y * P))
                dot.strength = self.differs(dot, picture)
                self.dots.append(dot)
                continue
            rest.append(piece)
        return rest

    @staticmethod
    def differs(dot, picture):
        """How much lighter than before the mark came its place is."""
        top, left = max(0, int(dot.y - dot.radius)), max(0, int(dot.x - dot.radius))
        part = numpy.s_[top:int(dot.y + dot.radius) + 1, left:int(dot.x + dot.radius) + 1]
        change = picture[part] - dot.ground[part]
        grid_y, grid_x = numpy.ogrid[:change.shape[0], :change.shape[1]]
        inside = numpy.hypot(grid_y - (dot.y - top), grid_x - (dot.x - left)) < dot.radius * 0.8
        return float(change[inside].mean()) if inside.any() else 0.0

    def follow(self, dot, picture):
        """Whether the mark is still there, at its place or near it."""
        if abs(self.differs(dot, picture)) >= 0.4 * abs(dot.strength):
            return True
        top, left = (max(0, int(side - REACH) // TILE * TILE) for side in (dot.y, dot.x))
        part = numpy.s_[top:top + 2 * REACH // TILE * TILE, left:left + 2 * REACH // TILE * TILE]
        change = picture[part] - dot.ground[part]
        changed = numpy.abs(change) > CHANGED
        for piece in pieces(tiles_of(changed)):
            circle = disc(changed, numpy.sign(change), piece)
            if circle and abs(circle[2] - dot.radius) <= 0.25 * dot.radius:
                dot.goes_to(left + circle[0], top + circle[1])
                return True
        return False

    def lists(self, now, picture, last, tiles):
        """A list that follows the finger; output of an agent moves up by
        itself, so in the terminal only the way down tells of a finger."""
        bottom = int((self.keyboard or self.window[1]) - STATUS) // P
        for name, left, right in (('sidebar', 0, self.side // P),
                                  ('terminal', self.side // P, picture.shape[1])):
            box = numpy.s_[TOP // P:bottom, left:right]
            part = tiles[TOP // P // TILE:bottom // TILE, left // TILE:right // TILE]
            if right - left < 20 or part.size == 0 or part.mean() < 0.02:
                continue
            way = shift(last[box], picture[box])
            if way is None and name == 'terminal' and now - self.moved_in > 0.6:
                # Other lines from top to bottom, and not the old ones moved.
                lines = numpy.array_split(part.any(axis=1), 3)
                if all(third.mean() > 0.3 for third in lines):
                    self.opened(now)
            if way is None or (name == 'terminal' and way < 0):
                continue
            # A second flick makes a rolling list quicker, which it never does alone.
            since, usual, flicked = self.rolling.get(name, (-9.0, 0.0, -9.0))
            again = abs(way) > 1.5 * usual + 2 and now - flicked > 0.35
            if now - since > 0.3 or again:
                flicked, usual = now, abs(way)
                self.guessed.append(Guess(now - LATE_LIST / 1000, 'scroll', name, OFF_LIST))
            self.rolling[name] = (now, 0.5 * usual + 0.5 * abs(way), flicked)
            self.moved.append((now, name))

    def is_key(self, piece):
        """Whether a change has the size and the place of a key."""
        top, left, bottom, right = (side * TILE * P for side in piece[:4])
        return self.keyboard is not None and top >= self.keyboard and 24 <= right - left <= 700 \
            and 24 <= bottom - top <= 110

    def piece(self, now, piece, picture, last):
        """One change: what it says of a touch, and where it belongs."""
        top, left, bottom, right = (side * TILE * P for side in piece[:4])
        x, y = (left + right) / 2, (top + bottom) / 2
        whole = piece[4] * (TILE * P) ** 2 / (self.window[0] * self.window[1])
        region = 'screen' if whole > 0.7 else self.region(x, y)
        if region == 'sidebar' and right - left >= self.side * 0.6 and 24 <= bottom - top <= 96 \
                and now - self.rolling.get('sidebar', (-9.0,))[0] > 0.3 and self.marked(piece, picture, last):
            self.opened(now, piece, last)
        elif region == 'screen':
            self.opened(now)
        elif region == 'tabs' and right - left >= 24 and bottom - top >= 16:
            self.opened(now, piece, last)
        self.note(now, region, top, bottom, piece[4])

    def marked(self, piece, picture, last):
        """Whether a whole row took the ground that marks what is shown."""
        top, bottom, side = piece[0] * TILE, piece[2] * TILE, self.side // P - 4
        plain = numpy.median(picture[TOP // P:, 4:side])
        ground, was = (numpy.median(p[top + 2:bottom - 2, 4:side]) for p in (picture, last))
        return abs(ground - plain) >= 4 > abs(was - plain)

    def opened(self, now, piece=None, last=None):
        """Another terminal is shown: the marking of its tab or its row moved,
        which is this piece of the screen, or all of the terminal changed. A
        tap did that."""
        if piece is not None:
            top, left, bottom, right = (side * TILE for side in piece[:4])
            box = numpy.s_[top:bottom, left:right]
            if any(top < one[0].stop and bottom > one[0].start and left < one[1].stop and right > one[1].start
                   for one in self.back):
                return
        before = self.guessed[-1] if self.guessed else None
        if before and before.kind == 'tap' and now - LATE_OPEN / 1000 - before.at < 0.5:
            if piece is None:
                self.doubted = [doubt for doubt in self.doubted if doubt[0] is not before]
            return
        guess = Guess(now - LATE_OPEN / 1000, 'tap', 'sidebar' if self.side else 'tabs', OFF_OPEN)
        self.guessed.append(guess)
        if piece is not None:
            self.doubted.append((guess, now, box, last[box].copy()))

    def reconsider(self, now, picture):
        """Drops the guesses whose mark went back to what was there before."""
        self.back = []
        for doubt in list(self.doubted):
            guess, since, box, was = doubt
            back = (numpy.abs(picture[box] - was) > CHANGED).mean() < 0.05
            if back:
                self.guessed.remove(guess)
                self.back.append(box)
            if back or now - since > STAYS:
                self.doubted.remove(doubt)

    def key(self, now, x, y):
        """A key turns dark and light again: one press."""
        self.keys = [key for key in self.keys if now - key[0] < 0.4]
        for index, (_, was_x, was_y) in enumerate(self.keys):
            if abs(was_x - x) < 12 and abs(was_y - y) < 12:
                del self.keys[index]
                return
        self.keys.append((now, x, y))
        self.guessed.append(Guess(now - LATE_KEY / 1000, 'key', 'keyboard', OFF_KEY))

    def note(self, now, region, top, bottom, count):
        """Adds a change to the one going on at its place, or begins one."""
        for burst in self.open:
            if burst[2] == region and now - burst[1] < 0.25 \
                    and (region != 'sidebar' or (top < burst[4] + 8 and bottom > burst[3] - 8)):
                burst[1], burst[3], burst[4] = now, min(burst[3], top), max(burst[4], bottom)
                burst[5] = max(burst[5], count)
                return
        self.open.append([now, now, region, top, bottom, count])

    def settle(self, now):
        """Closes changes that ended, and sees the keyboard come and go."""
        ended = [burst for burst in self.open if now - burst[1] >= 0.25]
        if ended:
            self.open = [burst for burst in self.open if now - burst[1] < 0.25]
            self.changes += ended
            if any(burst[2] in ('screen', 'terminal', 'status', 'keyboard') and burst[4] > self.window[1] * 0.75
                   for burst in ended):
                was = self.keyboard
                self.look_around(self.last)
                if self.keyboard and not was:
                    begin = min(burst[0] for burst in ended)
                    self.guessed.append(Guess(begin - LATE_KEYBOARD / 1000, 'tap', 'terminal', OFF_KEYBOARD))

    def finish(self):
        self.changes += self.open
        for dot in self.dots:
            dot.until, dot.ground = self.now(), None
        self.gone += self.dots
        self.open, self.dots = [], []
