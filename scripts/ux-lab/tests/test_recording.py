"""recording.py on made-up screens: what it finds, and what it never writes."""
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

import numpy

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE.parent)]

import recording  # noqa: E402

TOOL = HERE.parent / 'recording.py'
WIDTH, HEIGHT, RATE = 1376, 1032, 30
KEYBOARD = 629
FILM = shutil.which('ffmpeg') and shutil.which('ffprobe')


class Pad:
    """A drawn iPad: the app's layout with blocks for words, and a finger."""

    def __init__(self, dots):
        self.dots, self.shown, self.scrolled = dots, 0, 0
        self.keyboard, self.dark, self.finger, self.luck = False, None, None, numpy.random.default_rng(4)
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
        foot = KEYBOARD - 44 if self.keyboard else 966
        grey[foot:, :] = 29
        grey[foot, :] = 44
        grey[24:, 300] = 44
        grey[foot + 16:foot + 26, 340:520] = 200
        if self.keyboard:
            grey[KEYBOARD:, :] = 61
            for key in range(10):
                grey[690:750, 20 + 130 * key:130 + 130 * key] = 70 if self.dark == key else 120
        if self.dots and self.finger:
            y, x = numpy.ogrid[:HEIGHT, :WIDTH]
            disc = numpy.hypot(x - self.finger[0], y - self.finger[1]) <= 22
            grey[disc] = grey[disc] * 0.45 + 190 * 0.55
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


SCRIPT = [*tap(2.0, 150, 200, show(1)), *tap(5.0, 140, 330, show(3)), (7.0, lambda pad: setattr(pad, 'keyboard', True)),
          *press(9.0, 4), *press(11.0, 4), *flick(13.0), *tap(16.0, 160, 420, show(2))]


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

    def test_a_drawn_finger_is_found_where_and_when_it_was(self):
        document, made, _, _ = self.read(True)
        touches = document['touches']
        for at, x, y in ((2.0, 150, 200), (5.0, 140, 330), (16.0, 160, 420)):
            touch = self.near(touches, at, 'tap', 60)
            self.assertEqual((touch[4], touch[5]), ('sidebar', 1))
            self.assertLessEqual(max(abs(touch[2] - x), abs(touch[3] - y)), 4)
        self.assertEqual([touch[1] for touch in touches].count('tap'), 3, touches)
        self.near(touches, 13.0, 'scroll', 120)
        self.assertEqual(made, {'Private name.mp4', 'out.json'})

    def test_without_a_finger_touches_are_inferred_and_say_so(self):
        touches = self.read(False)[0]['touches']
        for at in (2.0, 5.0, 16.0):
            touch = self.near(touches, at, 'tap', 250)
            self.assertEqual(touch[5], 0)
            self.assertGreaterEqual(touch[6], 50)
        self.assertTrue(all(touch[5] == 0 for touch in touches))

    def test_a_key_is_told_without_which_one(self):
        document = self.read(True)[0]
        keys = [touch for touch in document['touches'] if touch[1] == 'key']
        self.assertEqual(len(keys), 2, keys)
        for at, key in zip((9.0, 11.0), keys):
            self.assertLessEqual(abs(key[0] - at * 1000), 80)
            self.assertEqual(key[2:5], [None, None, 'keyboard'])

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
        whole = {'what': recording.WHAT, 'about': recording.ABOUT, 'version': 1, 'window': [1376, 1032],
                 'parts': [[0, 60000]], 'touches': [[1000, 'tap', 150, 200, 'sidebar', 1, 17, 2]],
                 'changes': [[1200, 40, 'terminal', 60, 900, 70]], 'pauses': [[3000, 9000]]}
        return {**whole, **changed}

    def test_timings_pass(self):
        recording.only_timings(self.document())

    def test_anything_else_is_refused(self):
        bad = [{'note': 'cargo test'}, {'about': 'cargo test'}, {'touches': [[1000, 'tap', 1, 2, 'cargo test', 1, 1, 1]]},
               {'touches': [['cargo', 'tap', 1, 2, 'sidebar', 1, 1, 1]]}, {'changes': [[0, 1, 'terminal', 0, 9, 'x']]},
               {'pauses': [[0, 1, 2]]}, {'touches': [[1, 'tap', 1.5, 2, 'sidebar', 1, 1, 1]]},
               {'touches': [[1, 'tap', True, 2, 'sidebar', 1, 1, 1]]}, {'window': [1376, 1032, 7]},
               {'parts': [[0, 10 ** 12]]}, {'changes': [[0, 1, 'terminal', 0, 9, 5, 5]]}]
        for changed in bad:
            with self.assertRaises(recording.NotTimings, msg=changed):
                recording.only_timings(self.document(**changed))

    def test_the_place_of_a_key_is_refused(self):
        for touch in ([1, 'key', 150, 700, 'keyboard', 0, 30, 0], [1, 'tap', 150, 700, 'keyboard', 1, 30, 0],
                      [1, 'key', 150, 700, 'terminal', 0, 30, 0]):
            with self.assertRaises(recording.NotTimings):
                recording.only_timings(self.document(touches=[touch]))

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
