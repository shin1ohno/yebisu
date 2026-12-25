"""Programs for a real core in the tests: they print made-up sentences the way
agents, builds and full-screen programs do.  python3 fake/programs.py KIND SEED"""

import os
import random
import sys
import time
from pathlib import Path

if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from fake.world import broken, sentence


def out(text):
    data = text.encode()
    while data:
        data = data[os.write(1, data):]


def main(kind, seed):
    dice, turn = random.Random(int(seed)), 0
    if kind == "screen":
        out("\x1b[?1049h")
    while True:
        turn += 1
        japanese, cols = turn % 2 == 0, os.get_terminal_size(1)[0]
        if kind == "lines":
            out(sentence(dice, japanese) + "\r\n")
        elif kind == "wrapped":
            out("".join(sentence(dice, japanese) + ("" if japanese else " ") for _ in range(8)) + "\r\n")
        elif kind == "broken":
            text = ("" if japanese else " ").join(sentence(dice, japanese) for _ in range(9))
            out("\r\n".join(broken(text, cols)) + "\r\n\r\n")
        elif kind == "screen":
            out("\x1b[H" + "".join(f"\x1b[{row};3H\x1b[2K{sentence(dice, japanese)}" for row in range(2, 20)))
            time.sleep(1.5)
        elif kind == "burst":
            out("".join(sentence(dice, japanese) + "\r\n" for _ in range(500)))
            time.sleep(4)
        time.sleep(1.2)


if __name__ == "__main__":
    main(*sys.argv[1:])
