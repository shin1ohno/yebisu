"""recording.py on made-up screens: what it finds, and what it never writes."""
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

import numpy

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE.parent)]

import recording  # noqa: E402

TOOL = HERE.parent / 'recording.py'
WIDTH, HEIGHT, RATE = 1376, 1032, 30
KEYBOARD = 629
FILM = shutil.which('ffmpeg') and shutil.which('ffprobe')


def keys_of(left, top, wide, high):
    """The keys of a keyboard as boxes: four rows, a space bar and a return key."""
    keys = {}
    for row, letters in enumerate(('1234567890', 'qwertyuiop', 'asdfghjkl;', 'zxcvbnm,./')):
        for column, letter in enumerate(letters):
            x, y = left + column * wide * 1.1 + row * wide * 0.25, top + row * high * 1.15
            keys[letter] = tuple(map(int, (x, y, x + wide, y + high)))
    foot = int(top + 4 * high * 1.15)
    keys[' '] = (int(left + wide), foot, int(left + 9 * wide), int(foot + high))
    keys['\n'] = (int(left + 9.2 * wide), foot, int(left + 11.2 * wide), int(foot + high))
    return keys


# Where the keyboards lie: the docked one, and the small one that floats
# somewhere; its space bar is wide enough to be taken for a row of the sidebar.
KEYBOARDS = {'docked': keys_of(30, 645, 108, 62), 'over the terminal': keys_of(820, 640, 34, 46),
             'over the sidebar': keys_of(12, 420, 24, 46), 'over the edge': keys_of(120, 640, 34, 46),
             'over the tabs': keys_of(700, 12, 34, 46), 'over the status bar': keys_of(820, 760, 34, 46)}


class Pad:
    """A drawn iPad: the app's layout with blocks for words, and a finger."""

    def __init__(self, dots):
        self.dots, self.shown, self.scrolled, self.pointer = dots, 0, 0, None
        self.keyboard, self.dark, self.finger, self.luck = False, None, None, numpy.random.default_rng(4)
        self.floating, self.typed = None, ''
        self.words = self.luck.integers(60, 230, size=(80, 24))
        self.page = self.luck.integers(60, 200, size=(40, 100))

    def picture(self):
        grey = numpy.full((HEIGHT, WIDTH), 20, dtype=float)
        grey[24:, :300] = 29
        for row in range(60):
            top = 70 + 44 * row - self.scrolled
            if not 60 <= top < 920:
                continue
            for word in range(3):
                left = 30 + 80 * word
                grey[top + 12:top + 22, left:left + int(self.words[row, word]) // 4] = 200
        grey[24:60, 301:] = 29
        grey[24:60, 301 + 54 * self.shown:355 + 54 * self.shown] = 60
        page = numpy.roll(self.page, self.shown * 7)
        for line in range(26):
            ink = page[line] > 110
            grey[80 + 20 * line:92 + 20 * line, 320:1320] = numpy.where(numpy.repeat(ink, 10), 180, 20)
        for index, letter in enumerate(self.typed):
            # Another picture for every letter, as in a terminal.
            rows = numpy.unpackbits(numpy.array([ord(letter) * 7 % 256, ord(letter) * 13 % 256], dtype=numpy.uint8))
            grey[600:616, 330 + 10 * index:338 + 10 * index] = numpy.where(rows, 200, 20)[:, None]
        foot = KEYBOARD - 44 if self.keyboard else 966
        grey[foot:, :] = 29
        grey[foot, :] = 44
        grey[24:, 300] = 44
        grey[foot + 16:foot + 26, 340:520] = 200
        if self.keyboard:
            grey[KEYBOARD:, :] = 61
        if self.floating:
            boxes = numpy.array(list(KEYBOARDS[self.floating].values()))
            left, top, right, bottom = *(boxes[:, :2].min(axis=0) - 10), *(boxes[:, 2:].max(axis=0) + 10)
            grey[top:bottom, max(0, left):right] = 61
        if board := self.floating or self.keyboard and 'docked':
            for letter, (left, top, right, bottom) in KEYBOARDS[board].items():
                grey[top:bottom, left:right] = 70 if self.dark == letter else 120
        for place, radius, shade in ((self.dots and self.finger, 22, 190), (self.pointer, 11, 150)):
            if place:
                y, x = numpy.ogrid[:HEIGHT, :WIDTH]
                disc = numpy.hypot(x - place[0], y - place[1]) <= radius
                grey[disc] = grey[disc] * 0.4 + shade * 0.6
        return grey.astype(numpy.uint8)


def act(pad, script, seconds, path):
    """Films `script`: (second, change of the pad)."""
    encoder = subprocess.Popen(['ffmpeg', '-v', 'error', '-y', '-f', 'rawvideo', '-pix_fmt', 'gray', '-s',
                                f'{WIDTH}x{HEIGHT}', '-r', str(RATE), '-i', '-', '-c:v', 'libx264', '-preset',
                                'ultrafast', '-pix_fmt', 'yuv420p', str(path)], stdin=subprocess.PIPE)
    script = sorted(script, key=lambda step: step[0])
    drawn = None
    for frame in range(int(seconds * RATE)):
        due = [step for step in script if step[0] <= frame / RATE + 1e-9]
        script = script[len(due):]
        for _, change in due:
            change(pad)
        if due or drawn is None:
            drawn = pad.picture().tobytes()
        encoder.stdin.write(drawn)
    encoder.stdin.close()
    encoder.wait()


def tap(at, x, y, then):
    def down(pad):
        pad.finger = (x, y)

    def up(pad):
        pad.finger = None
    return [(at, down), (at + 0.1, up), (at + 0.2, then)]


def show(which):
    return lambda pad: setattr(pad, 'shown', which)


def press(at, key):
    return [(at, lambda pad: setattr(pad, 'dark', key)), (at + 0.1, lambda pad: setattr(pad, 'dark', None))]


def flick(at):
    def move(step):
        return lambda pad: setattr(pad, 'scrolled', pad.scrolled + 22 - 2 * step)
    return [(at + step / RATE, move(step)) for step in range(10)]


def type_on(board, text, dots):
    """Somebody opens three agents and types `text` within 3.6 seconds; the
    keyboard is up already."""
    pad, script = Pad(dots), [*tap(0.8, 270, 110, show(1)), *tap(1.6, 270, 154, show(3)), *tap(2.4, 270, 110, show(2))]
    pad.keyboard, pad.floating = board == 'docked', None if board == 'docked' else board
    for index, letter in enumerate(text):
        left, top, right, bottom = KEYBOARDS[board][letter]
        at, place = 3.5 + 3.6 * index / (len(text) - 1), ((left + right) / 2, (top + bottom) / 2)
        script += [(at, lambda pad, letter=letter, place=place: pad.__dict__.update(dark=letter, finger=place)),
                   (at + 0.1, lambda pad: pad.__dict__.update(dark=None, finger=None)),
                   (at + 0.15, lambda pad, letter=letter: setattr(pad, 'typed', pad.typed + letter))]
    return pad, script


def pointed(at, x, y):
    """The pointer of a trackpad comes, waits, goes elsewhere and is gone."""
    def to(place):
        return lambda pad: setattr(pad, 'pointer', place)
    way = [(at + 0.4 + step / RATE, to((x + 9 * step, y + 4 * step))) for step in range(1, 16)]
    return [(at, to((x, y))), *way, (at + 1.6, to(None))]


SCRIPT = [*tap(2.0, 150, 200, show(1)), *tap(5.0, 140, 330, show(3)), (7.0, lambda pad: setattr(pad, 'keyboard', True)),
          *press(9.0, 't'), *press(11.0, 't'), *flick(13.0), *tap(16.0, 160, 420, show(2))]
TAPS = (2.0, 5.0, 16.0)


def read(video, *options):
    """What recording.py makes of a video: the file and what it said."""
    with tempfile.TemporaryDirectory() as folder:
        out = Path(folder) / 'out.json'
        done = subprocess.run([sys.executable, str(TOOL), str(video), '--out', str(out), *options],
                              capture_output=True, text=True, cwd=folder)
        if done.returncode:
            raise AssertionError(done.stderr)
        return json.loads(out.read_text(encoding='utf-8'))


@unittest.skipUnless(FILM, 'needs ffmpeg')
class Films(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.films = Path(cls.enterClassContext(tempfile.TemporaryDirectory()))
        for dots in (True, False):
            act(Pad(dots), list(SCRIPT), 18.0, cls.films / f'{dots}.mp4')

    def read(self, dots, *options):
        folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        video = folder / 'Private name.mp4'
        shutil.copy(self.films / f'{dots}.mp4', video)
        done = subprocess.run([sys.executable, str(TOOL), str(video), '--out', str(folder / 'out.json'), *options],
                              capture_output=True, text=True, cwd=folder)
        self.assertEqual(done.returncode, 0, done.stderr)
        made = {path.name for path in folder.iterdir()}
        return json.loads((folder / 'out.json').read_text(encoding='utf-8')), made, folder, done.stdout

    def near(self, found, at, kind, slack):
        """The touch of this kind that is told nearest to `at` seconds."""
        same = [touch for touch in found if touch[1] == kind]
        best = min(same, key=lambda touch: abs(touch[0] - at * 1000))
        self.assertLessEqual(abs(best[0] - at * 1000), slack, (at, kind, found))
        return best

    def test_a_drawn_finger_tells_when_and_the_app_where(self):
        document, made, _, _ = self.read(True)
        touches = document['touches']
        for at in TAPS:
            self.assertEqual(self.near(touches, at, 'tap', 60)[2:4], ['sidebar', 1])
        self.assertEqual([touch[1] for touch in touches].count('tap'), 3, touches)
        self.near(touches, 13.0, 'scroll', 120)
        self.assertEqual(made, {'Private name.mp4', 'out.json'})

    def test_without_a_finger_touches_are_inferred_and_say_so(self):
        touches = self.read(False)[0]['touches']
        for at in TAPS:
            self.assertGreaterEqual(self.near(touches, at, 'tap', 250)[4], 50)
        self.assertTrue(all(touch[3] == 0 for touch in touches))

    def test_a_key_is_told_without_which_one(self):
        document = self.read(True)[0]
        keys = [touch for touch in document['touches'] if touch[1] == 'key']
        self.assertEqual(len(keys), 2, keys)
        for at, key in zip((9.0, 11.0), keys):
            self.assertLessEqual(abs(key[0] - at * 1000), 80)
            self.assertEqual(key[2], 'keyboard')

    def test_the_pointer_of_a_trackpad_is_no_finger(self):
        script = [*SCRIPT, *pointed(3.2, 700, 100), *pointed(10.0, 900, 350), *pointed(14.2, 1348, 420)]
        alone = self.read(False)[0]['touches']
        for dots in (False, True):
            act(Pad(dots), script, 18.0, self.films / 'pointer.mp4')
            touches = read(self.films / 'pointer.mp4')['touches']
            self.assertEqual([touch[1:3] for touch in touches], [touch[1:3] for touch in alone], (dots, touches))
            self.assertEqual({touch[3] for touch in touches if touch[1] == 'tap'}, {int(dots)})

    def test_what_a_pointer_presses_is_inferred(self):
        """Somebody works with a trackpad: the pointer comes just before each
        tap, travels to it and rests there."""
        script = list(SCRIPT)
        for at, x, y in ((2.0, 150, 200), (5.0, 140, 330), (16.0, 160, 420)):
            for step in range(7):
                place = (x + 300 - 50 * step, y + 120 - 20 * step)
                script.append((at - 0.3 + step / RATE, lambda pad, place=place: setattr(pad, 'pointer', place)))
            script.append((at + 0.6, lambda pad: setattr(pad, 'pointer', None)))
        act(Pad(False), script, 18.0, self.films / 'trackpad.mp4')
        self.assertEqual(read(self.films / 'trackpad.mp4')['touches'], self.read(False)[0]['touches'])

    def test_marks_that_the_app_never_answers_are_no_fingers(self):
        # The second comes just before a tap, by chance.
        script = list(SCRIPT)
        for at, x, y in ((3.0, 1348, 300), (4.8, 1348, 350), (10.0, 1348, 420), (14.4, 1348, 200)):
            script += [(at, lambda pad, x=x, y=y: setattr(pad, 'pointer', (x, y))),
                       (at + 0.3, lambda pad: setattr(pad, 'pointer', None))]
        act(Pad(False), script, 18.0, self.films / 'marks.mp4')
        self.assertEqual(read(self.films / 'marks.mp4')['touches'], self.read(False)[0]['touches'])

    def test_no_text_can_be_told_from_another(self):
        """Two texts typed in the same time leave the same file, on every
        keyboard, with and without a drawn finger; none tells how many keys."""
        for board, dots in (('docked', False), ('over the terminal', True), ('over the sidebar', True),
                            ('over the sidebar', False), ('over the edge', True), ('over the tabs', False),
                            ('over the status bar', False)):
            documents = []
            for text in ('hunter2 it', 'qp 0z;a', 'a b\nc'):
                pad, script = type_on(board, text, dots)
                act(pad, script, 7.5, self.films / 'typed.mp4')
                documents.append(read(self.films / 'typed.mp4'))
            with self.subTest(board=board, dots=dots):
                self.assertEqual(documents[0], documents[1])
                self.assertEqual(documents[0], documents[2])
                self.assertEqual([touch[1:4] for touch in documents[0]['touches']],
                                 [['tap', 'sidebar', int(dots)]] * 3
                                 + [['key', 'keyboard', 0]] * (2 if board == 'docked' else 0))

    def test_the_held_share_is_apart_and_unseen(self):
        document, made, folder, said = self.read(True, '--hold-back', '0.25', '--sealed', 'held.json')
        held = json.loads((folder / 'held.json').read_text(encoding='utf-8'))
        self.assertEqual(made, {'Private name.mp4', 'out.json', 'held.json'})
        self.assertAlmostEqual(sum(b - a for a, b in held['parts']) / 18000, 0.25, places=2)
        both = sorted([*document['parts'], *held['parts']])
        self.assertEqual((both[0][0], both[-1][1]), (0, 18000))
        self.assertTrue(all(one[1] == two[0] for one, two in zip(both, both[1:])))
        for file, parts in ((document, document['parts']), (held, held['parts'])):
            for touch in file['touches']:
                self.assertTrue(any(a - 200 <= touch[0] <= b for a, b in parts))
        line = next(line for line in said.splitlines() if 'held.json' in line)
        self.assertNotRegex(line, r'\d')


class Written(unittest.TestCase):
    def document(self, **changed):
        whole = {'what': recording.WHAT, 'about': recording.ABOUT, 'version': recording.VERSION, 'window': [1376, 1032],
                 'parts': [[0, 60000]], 'touches': [[1000, 'tap', 'sidebar', 1, 17], [2000, 'key', 'keyboard', 0, 30]],
                 'changes': [[1200, 40, 'terminal', 70]], 'pauses': [[3000, 9000]]}
        return {**whole, **changed}

    def test_timings_pass(self):
        recording.only_timings(self.document())

    def test_anything_else_is_refused(self):
        bad = [{'note': 'cargo test'}, {'about': 'cargo test'}, {'touches': [[1000, 'tap', 'cargo test', 1, 1]]},
               {'touches': [['cargo', 'tap', 'sidebar', 1, 1]]}, {'changes': [[0, 1, 'terminal', 'x']]},
               {'pauses': [[0, 1, 2]]}, {'touches': [[1.5, 'tap', 'sidebar', 1, 1]]}, {'version': 1},
               {'touches': [[True, 'tap', 'sidebar', 1, 1]]}, {'window': [1376, 1032, 7]},
               {'parts': [[0, 10 ** 12]]}, {'changes': [[0, 1, 'terminal', 50, 5]]}]
        for changed in bad:
            with self.assertRaises(recording.NotTimings, msg=changed):
                recording.only_timings(self.document(**changed))

    def test_what_could_tell_a_key_is_refused(self):
        bad = [{'touches': [[1, 'tap', 'terminal', 1, 17, 1034, 780]]}, {'touches': [[1, 'key', 'terminal', 0, 30]]},
               {'touches': [[1, 'tap', 'keyboard', 1, 17]]}, {'changes': [[1, 1, 'terminal', 1]]},
               {'changes': [[1, 1, 'keyboard', 7]]}, {'changes': [[1, 1, 'status', 11]]},
               {'changes': [[1, 1, 'tabs', 11]]}, {'changes': [[1, 1, 'terminal', 696, 752, 70]]}]
        for changed in bad:
            with self.assertRaises(recording.NotTimings, msg=changed):
                recording.only_timings(self.document(**changed))

    def test_what_is_lacking_is_told_with_the_way_to_get_it(self):
        self.assertEqual(recording.lacking() if FILM else '', '')
        with mock.patch.object(recording, 'numpy', None):
            self.assertIn(sys.executable, recording.lacking())
            self.assertIn('uv run', recording.lacking())
            self.assertNotIn('ffmpeg', recording.lacking() if FILM else '')
        with mock.patch.object(shutil, 'which', return_value=None):
            self.assertIn('brew install ffmpeg', recording.lacking())
            self.assertNotIn('numpy', recording.lacking())

    def test_only_a_new_json_file_is_written(self):
        with tempfile.TemporaryDirectory() as folder:
            video = Path(folder) / 'a.mp4'
            video.write_bytes(b'not to be touched')
            there = Path(folder) / 'there.json'
            there.write_text('{}', encoding='utf-8')
            for out in (video, there, Path(folder) / 'a.png'):
                done = subprocess.run([sys.executable, str(TOOL), str(video), '--out', str(out)],
                                      capture_output=True, text=True)
                self.assertNotEqual(done.returncode, 0)
            self.assertEqual(video.read_bytes(), b'not to be touched')
            self.assertEqual(len(list(Path(folder).iterdir())), 2)

    def test_the_help_says_what_leaves(self):
        said = subprocess.run([sys.executable, str(TOOL), '--help'], capture_output=True, text=True).stdout
        for words in ('writes only timings', 'opens no connection', 'saves no picture', 'read it before you send it'):
            self.assertIn(words, ' '.join(said.split()))


class Parts(unittest.TestCase):
    def test_parts_depend_on_the_length_alone(self):
        for seconds in (30.0, 600.0, 1800.0, 1799.5):
            for share in (0.1, 0.25, 0.5):
                kept, held = recording.split(0.0, seconds, share)
                total = sum(b - a for a, b in held)
                self.assertAlmostEqual(total / seconds, share, delta=0.07)
                both = sorted([*kept, *held])
                self.assertEqual(both[0][0], 0.0)
                self.assertAlmostEqual(both[-1][1], seconds)
                for one, two in zip(both, both[1:]):
                    self.assertAlmostEqual(one[1], two[0])
        self.assertEqual(recording.split(5.0, 65.0, 0.0), ([(5.0, 65.0)], []))
        self.assertGreater(len(recording.split(0.0, 1800.0, 0.25)[1]), 2)

    def test_the_shape_of_the_picture_tells_the_ipad(self):
        for size, window in (((2752, 2064), (1376, 1032)), ((2064, 2752), (1032, 1376)), ((2420, 1668), (1210, 834)),
                             ((1376, 1032), (1376, 1032)), ((2266, 1488), (1133, 744)), ((1920, 1440), (1376, 1032))):
            self.assertEqual(recording.window_of(*size), window)


if __name__ == '__main__':
    unittest.main()
