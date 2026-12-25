#!/usr/bin/env python3
"""Reads a screen recording of the iPad and writes only timings.

  recording.py VIDEO --out timings.json [--hold-back 0.25 --sealed held.json]

The video shows terminal text, so it never leaves your machine: this program
opens no connection, saves no picture and no part of one, reads no words, and
refuses to write anything but the numbers below. The output is a small JSON
file with one entry a line; read it before you send it.

  touches   [ms, kind, x, y, region, seen, ms off, points off]
            kind is tap, key or scroll; seen is 1 when the finger is drawn in
            the video and 0 when it was inferred from what the screen did next.
            Of a key only the moment is told, never which key.
  changes   [ms, ms long, region, from the top, to, percent of the region]
  pauses    [ms, ms]: from and until when nothing moved for two seconds
  parts     the parts of the recording this file covers, in ms

Work with yebisu over the whole screen: places are read by its known layout.
Regions are the parts of the app: sidebar, tabs, terminal, status, keyboard,
screen. File name, date, device and sound are not looked at.

--hold-back puts a share of the recording aside for the sealed runner: every
so many minutes, chosen by the length alone before a picture is decoded.
Nothing of that part is printed. Needs ffmpeg and numpy.
"""
import argparse
import json
import math
from pathlib import Path
import shutil
import subprocess
import sys

try:
    import numpy
except ImportError:  # told in main(), after --help
    numpy = None

WHAT = 'yebisu touch timings'
ABOUT = 'Times and places of touches and of changes of the screen. No text, no pictures.'
REGIONS = ('sidebar', 'tabs', 'terminal', 'status', 'keyboard', 'screen')
KINDS = ('tap', 'key', 'scroll')
# Points of the iPads the app runs on, landscape.
IPADS = ((1376, 1032), (1366, 1024), (1210, 834), (1194, 834), (1180, 820), (1080, 810), (1024, 768), (1133, 744))
RATE = 30
# The layout of the app, points (`crates/yebisu/src/layout.rs`).
SIDEBAR, RAIL, TOP, STATUS = 300, 72, 60, 64
# A change of this many grey levels is no noise of the video.
CHANGED = 12
TILE = 4  # pixels of the small picture, two points each
QUIET = 2.0
PART = 120.0


class NotTimings(Exception):
    """The document holds something else than timings."""


# What may be written.

def number(value, low, high, name):
    if isinstance(value, bool) or not isinstance(value, int) or not low <= value <= high:
        raise NotTimings(f'{name}: not a whole number from {low} to {high}')


def one_of(value, allowed, name):
    if value not in allowed:
        raise NotTimings(f'{name}: not one of {", ".join(allowed)}')


def only_timings(document):
    """Raises `NotTimings` unless every value is one this program may write:
    whole numbers in their range and words of a fixed list, nothing else."""
    if list(document) != ['what', 'about', 'version', 'window', 'parts', 'touches', 'changes', 'pauses']:
        raise NotTimings('unknown or missing entries')
    if document['what'] != WHAT or document['about'] != ABOUT or document['version'] != 1:
        raise NotTimings('the heading')
    day = 24 * 3600 * 1000
    for side in document['window']:
        number(side, 100, 5000, 'window')
    for name, length in (('window', 2),):
        if len(document[name]) != length:
            raise NotTimings(name)
    for name in ('parts', 'pauses'):
        for entry in document[name]:
            if len(entry) != 2:
                raise NotTimings(name)
            for value in entry:
                number(value, 0, day, name)
    for entry in document['touches']:
        if len(entry) != 8:
            raise NotTimings('touches')
        ms, kind, x, y, region, seen, late, far = entry
        number(ms, 0, day, 'touches')
        one_of(kind, KINDS, 'touches')
        one_of(region, REGIONS, 'touches')
        number(seen, 0, 1, 'touches')
        for value in (late, far):
            number(value, 0, 5000, 'touches')
        for value in (x, y):
            if value is not None:
                number(value, 0, 5000, 'touches')
        if (kind == 'key' or region == 'keyboard') and (x, y) != (None, None):
            raise NotTimings('the place of a key would tell the text')
    for entry in document['changes']:
        if len(entry) != 6:
            raise NotTimings('changes')
        ms, long, region, top, bottom, share = entry
        for value, high in ((ms, day), (long, day), (top, 5000), (bottom, 5000), (share, 100)):
            number(value, 0, high, 'changes')
        one_of(region, REGIONS, 'changes')


def write(document, path):
    only_timings(document)
    lines = ['{']
    for name, value in document.items():
        end = '' if name == 'pauses' else ','
        if isinstance(value, list) and value and isinstance(value[0], list):
            lines.append(f' {json.dumps(name)}: [')
            lines += [f'  {json.dumps(entry)}{"," if at < len(value) - 1 else ""}' for at, entry in enumerate(value)]
            lines.append(f' ]{end}')
        else:
            lines.append(f' {json.dumps(name)}: {json.dumps(value)}{end}')
    Path(path).write_text('\n'.join([*lines, '}']) + '\n', encoding='utf-8')


# The parts of a recording.

def split(begin, end, share):
    """What is kept and what is held back, by time alone: blocks of about two
    minutes, the held ones spread evenly from the first to the last."""
    if share <= 0:
        return [(begin, end)], []
    count = max(math.ceil(1 / min(share, 1 - share)), round((end - begin) / PART))
    # The next number of blocks of which the share is a whole number.
    count = next((n for n in range(count, count + 12) if abs(n * share - round(n * share)) < 0.02), count)
    size = (end - begin) / count
    kept, held = [], []
    for block in range(count):
        here = held if math.floor((block + 1) * share + 0.5) > math.floor(block * share + 0.5) else kept
        piece = (begin + block * size, begin + (block + 1) * size)
        if here and abs(here[-1][1] - piece[0]) < 1e-6:
            here[-1] = (here[-1][0], piece[1])
        else:
            here.append(piece)
    return kept, held


def probe(video):
    """Seconds, width and height as they are shown."""
    done = subprocess.run(['ffprobe', '-v', 'error', '-select_streams', 'v:0', '-show_entries',
                           'stream=width,height:stream_side_data=rotation:format=duration', '-of', 'json', str(video)],
                          capture_output=True, text=True)
    if done.returncode:
        sys.exit('ffprobe cannot read this video')
    found = json.loads(done.stdout)
    stream = found['streams'][0]
    turned = any(abs(int(float(data.get('rotation', 0)))) % 180 == 90 for data in stream.get('side_data_list', []))
    sides = stream['width'], stream['height']
    return float(found['format']['duration']), *(reversed(sides) if turned else sides)


def window_of(width, height):
    """The window in points, by the shape of the picture."""
    long, short = max(width, height), min(width, height)
    exact = [size for size in IPADS if any((long, short) == (size[0] * by, size[1] * by) for by in (1, 2))]
    best = exact[0] if exact else min(IPADS, key=lambda size: round(abs(size[0] / size[1] - long / short), 2))
    if abs(best[0] / best[1] - long / short) > 0.02:
        sys.exit(f'{width} x {height} has the shape of no iPad: give --window WIDTHxHEIGHT in points')
    return best if width > height else best[::-1]


def frames(video, window, begin, end):
    """Small grey pictures, 30 a second, straight from the decoder's pipe."""
    width, height = window[0] // 2 // TILE * TILE, window[1] // 2 // TILE * TILE
    command = ['ffmpeg', '-v', 'error', '-nostdin', '-ss', f'{begin:.3f}', '-t', f'{end - begin:.3f}', '-i', str(video),
               '-an', '-sn', '-dn', '-vf', f'fps={RATE},scale={width}:{height}:flags=area,format=gray',
               '-f', 'rawvideo', '-']
    process = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    try:
        while len(raw := process.stdout.read(width * height)) == width * height:
            yield numpy.frombuffer(raw, dtype=numpy.uint8).reshape(height, width).astype(numpy.int16)
    finally:
        process.stdout.close()
        process.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('video')
    parser.add_argument('--out', required=True, help='the timings, a .json file')
    parser.add_argument('--hold-back', type=float, default=0.0, metavar='SHARE', help='for the sealed runner, 0 to 0.5')
    parser.add_argument('--sealed', help='where the held-back share goes, a .json file')
    parser.add_argument('--window', help='the size of the screen in points, such as 1376x1032')
    parser.add_argument('--from', dest='begin', type=float, default=0.0, help='seconds; leave out what came before')
    parser.add_argument('--to', dest='end', type=float, help='seconds')
    arguments = parser.parse_args()
    if numpy is None or not all(map(shutil.which, ('ffmpeg', 'ffprobe'))):
        sys.exit('needs ffmpeg and numpy: brew install ffmpeg numpy')
    outputs = [Path(path) for path in (arguments.out, arguments.sealed) if path]
    for path in outputs:
        if path.suffix != '.json' or path.exists():
            sys.exit(f'{path}: only a new .json file is written')
    if not 0 <= arguments.hold_back <= 0.5 or bool(arguments.hold_back) != bool(arguments.sealed):
        sys.exit('--hold-back takes a share up to 0.5 and needs --sealed')
    seconds, width, height = probe(arguments.video)
    window = tuple(map(int, arguments.window.split('x'))) if arguments.window else window_of(width, height)
    kept, held = split(arguments.begin, min(arguments.end or seconds, seconds), arguments.hold_back)
    from watching import timings  # the pictures are looked at only from here on
    if held:
        write(timings(arguments.video, window, held), arguments.sealed)
        print(f'{arguments.sealed}: held back, unseen')
    document = timings(arguments.video, window, kept)
    write(document, arguments.out)
    drawn = sum(touch[5] for touch in document['touches'])
    print(f'{arguments.out}: {len(document["touches"])} touches ({drawn} seen, '
          f'{len(document["touches"]) - drawn} inferred), {len(document["changes"])} changes, '
          f'{len(document["pauses"])} pauses. Read it before you send it.')


if __name__ == '__main__':
    main()
