"""What moved in a screen recording, for `recording.py`: small grey pictures
in, times and places out. Nothing here keeps a picture longer than the next
one needs it, except the few points under a drawn finger.

A drawn finger is a disc of one size that appears, stays or moves, and goes.
Without one a touch is inferred from what only a touch does in this app: a row
of the sidebar takes the marking of the shown agent, a list follows the
finger, a key of the software keyboard turns dark, the keyboard comes up.
"""
import numpy

from recording import (CHANGED, QUIET, RAIL, RATE, SIDEBAR, STATUS, TILE, TOP, WHAT, ABOUT, frames)

# Pixels of the small picture: two points each.
P = 2
DOT_LEAST, DOT_MOST = 20 / P, 90 / P
# How long after a touch the screen follows, and how far off that guess is, ms.
LATE_OPEN, LATE_LIST, LATE_KEY, LATE_KEYBOARD = 190, 70, 30, 150
OFF_OPEN, OFF_LIST, OFF_KEY, OFF_KEYBOARD = 120, 50, 30, 120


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
    return (left + middle[1], top + middle[0], radius, way) if abs(way) > 0.6 else None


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
        self.dot, self.gone = None, None  # a drawn finger, and where the last one was
        self.seen, self.guessed = [], []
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
        changed = numpy.abs(change) > CHANGED
        if not changed.any():
            self.settle(now)
            return
        height, width = changed.shape
        tiles = changed.reshape(height // TILE, TILE, width // TILE, TILE).sum(axis=(1, 3)) >= 3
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
        """Takes the drawn finger's own changes out of what changed."""
        if self.dot:
            x, y, radius, at, before, strength, _ = self.dot
            patch, inside = self.patch(picture, x, y, radius)
            here = (patch - before)[inside].mean() if patch.shape == before.shape else 0.0
            if abs(here) < 0.4 * abs(strength) or now - at > 3.0:
                self.dot = None
                self.gone = (x, y, radius, now)
        near = (*self.dot[:3], now) if self.dot else self.gone
        rest = []
        for piece in found:
            middle_x, middle_y = (piece[1] + piece[3]) / 2 * TILE, (piece[0] + piece[2]) / 2 * TILE
            size = max(piece[2] - piece[0], piece[3] - piece[1]) * TILE
            if near and now - near[3] < 0.35 and size <= near[2] * 3 \
                    and numpy.hypot(middle_x - near[0], middle_y - near[1]) < near[2] * 1.6:
                continue
            circle = None if self.dot else disc(changed, sign, piece)
            if circle:
                x, y, radius, way = circle
                before, inside = self.patch(last, x, y, radius)
                strength = (self.patch(picture, x, y, radius)[0] - before)[inside].mean()
                self.dot = (x, y, radius, now, before, strength, way)
                self.seen.append([now, x * P, y * P, radius * P])
                near = (x, y, radius, now)
                continue
            rest.append(piece)
        return rest

    @staticmethod
    def patch(picture, x, y, radius):
        top, left = max(0, int(y - radius)), max(0, int(x - radius))
        part = picture[top:int(y + radius) + 1, left:int(x + radius) + 1].copy()
        grid_y, grid_x = numpy.ogrid[:part.shape[0], :part.shape[1]]
        return part, numpy.hypot(grid_y - (y - top), grid_x - (x - left)) < radius * 0.8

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
                self.guessed.append([now - LATE_LIST / 1000, 'scroll', (left + right) / 2 * P, (TOP + bottom * P) / 2,
                                     name, OFF_LIST, int((bottom * P - TOP) / 2)])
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
            self.opened(now, y, int((bottom - top) / 2))
        elif region in ('tabs', 'screen') and right - left >= 24 and bottom - top >= 16:
            self.opened(now)
        self.note(now, region, top, bottom, piece[4])

    def marked(self, piece, picture, last):
        """Whether a whole row took the ground that marks what is shown."""
        top, bottom, side = piece[0] * TILE, piece[2] * TILE, self.side // P - 4
        plain = numpy.median(picture[TOP // P:, 4:side])
        ground, was = (numpy.median(p[top + 2:bottom - 2, 4:side]) for p in (picture, last))
        return abs(ground - plain) >= 4 > abs(was - plain)

    def opened(self, now, y=None, far=None):
        """Another terminal is shown: the marking of its tab or its row moved.
        A tap did that; on which row is known only when the row is marked."""
        before = self.guessed[-1] if self.guessed else None
        if before and before[1] == 'tap' and now - LATE_OPEN / 1000 - before[0] < 0.5:
            if y is not None and before[3] is None:
                before[3], before[6] = y, far
            return
        region = 'sidebar' if self.side else 'tabs'
        middle = (self.side or self.window[0]) / 2
        self.guessed.append([now - LATE_OPEN / 1000, 'tap', middle, y, region, OFF_OPEN,
                             far or int(self.window[1] / 2)])

    def key(self, now, x, y):
        """A key turns dark and light again: one press."""
        self.keys = [key for key in self.keys if now - key[0] < 0.4]
        for index, (_, was_x, was_y) in enumerate(self.keys):
            if abs(was_x - x) < 12 and abs(was_y - y) < 12:
                del self.keys[index]
                return
        self.keys.append((now, x, y))
        self.guessed.append([now - LATE_KEY / 1000, 'key', None, None, 'keyboard', OFF_KEY, 0])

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
                    self.guessed.append([begin - LATE_KEYBOARD / 1000, 'tap', None, None, 'terminal', OFF_KEYBOARD, 0])

    def finish(self):
        self.changes += self.open
        self.open = []


def clean_dots(seen):
    """Drawn fingers have one size; other round things that came do not."""
    if len(seen) < 3:
        return []
    usual = float(numpy.median([dot[3] for dot in seen]))
    kept = [dot for dot in seen if abs(dot[3] - usual) <= max(2.5, 0.12 * usual)]
    return kept if len(kept) >= 3 else []


def touches_of(watch, drawn):
    """The touches of one part: drawn ones when the video shows the finger,
    with keys, which no app can draw, always from the keyboard's own look."""
    guessed = sorted(watch.guessed, key=lambda one: one[0])
    if not drawn:
        # The keyboard comes up by itself after a tap that opened an agent.
        real = [one for one in guessed if one[2] is not None or one[1] == 'key'
                or not any(0 <= one[0] - other[0] < 1.0 for other in guessed if other is not one)]
        return [[at, kind, x, y, region, 0, late, far] for at, kind, x, y, region, late, far in real]
    found = []
    for at, x, y, _ in drawn:
        region = watch.region(x, y)
        rolled = any(0 <= moved - at < 0.5 for moved, _ in watch.moved)
        kind = 'scroll' if rolled else 'tap'
        found.append([at - 0.5 / RATE, kind, x, y, region, 1, round(500 / RATE), P])
    for at, kind, x, y, region, late, far in guessed:
        # A quick finger is gone with the list before the video shows a disc.
        alone = not any(-0.4 < at - dot[0] < 0.6 for dot in drawn)
        if kind == 'key' or kind == 'scroll' and alone:
            found.append([at, kind, x, y, region, 0, late, far])
    return sorted(found, key=lambda one: one[0])


def timings(video, window, parts):
    """The document `recording.py` writes, for these parts of the video."""
    watches = []
    for begin, end in parts:
        watch = Watch(window, begin)
        for picture in frames(video, window, begin, end):
            watch.step(picture)
        watch.finish()
        watches.append((watch, end))
    drawn = clean_dots([dot for watch, _ in watches for dot in watch.seen])
    kept = {tuple(dot) for dot in drawn}

    def ms(seconds):
        return max(0, round(seconds * 1000))
    touches, changes, pauses = [], [], []
    tiles = window[0] * window[1] / (TILE * P) ** 2
    for watch, end in watches:
        for at, kind, x, y, region, seen, late, far in touches_of(watch, [d for d in watch.seen if tuple(d) in kept]):
            if kind == 'key' or region == 'keyboard':
                kind, x, y, region = 'key', None, None, 'keyboard'
            place = [None if value is None else max(0, round(value)) for value in (x, y)]
            touches.append([ms(at), kind, *place, region, seen, late, far])
        for begin, until, region, top, bottom, count in sorted(watch.changes):
            changes.append([ms(begin), ms(until - begin), region, round(top), round(min(bottom, window[1])),
                            min(100, round(100 * count / share_of(region, watch.side, window, tiles)))])
        moments = sorted([watch.begin, end, *(time for burst in watch.changes for time in burst[:2]),
                          *(dot[0] for dot in watch.seen)])
        pauses += [[ms(a), ms(b)] for a, b in zip(moments, moments[1:])
                   if b - a >= QUIET and not any(c[0] < b and c[1] > a for c in watch.changes)]
    return {'what': WHAT, 'about': ABOUT, 'version': 1, 'window': [int(side) for side in window],
            'parts': [[ms(begin), ms(end)] for begin, end in parts], 'touches': touches, 'changes': changes,
            'pauses': pauses}


def share_of(region, side, window, tiles):
    """How many tiles a region has."""
    if region == 'sidebar':
        return max(1.0, tiles * side / window[0])
    if region in ('tabs', 'status'):
        return max(1.0, tiles * TOP / window[1])
    if region == 'terminal':
        return max(1.0, tiles * (window[0] - side) / window[0])
    return tiles * (0.4 if region == 'keyboard' else 1.0)
