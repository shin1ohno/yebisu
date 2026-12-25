"""A full-screen program with a history of its own: the wheel scrolls it.

screenful.py LINES [--idle]   With --idle nothing moves but the wheel.
"""
import os
import re
import select
import sys
import termios
import time
import tty


def main():
    lines = [f"entry {n:05d} of the transcript" for n in range(int(sys.argv[1]))]
    idle = "--idle" in sys.argv
    before = termios.tcgetattr(0)
    tty.setraw(0)
    out = sys.stdout.buffer
    out.write(b"\x1b[?1049h\x1b[?1000h\x1b[?1006h\x1b[?25l")
    back, ticks, due = 0, 0, True
    try:
        while True:
            rows = os.get_terminal_size(0).lines
            if due:
                end = len(lines) - back
                page = lines[max(0, end - rows + 1):end]
                text = "".join(f"\x1b[{at + 1};1H{line}\x1b[K" for at, line in enumerate(page))
                out.write(f"\x1b[?2026h{text}\x1b[{rows};1Htick {ticks}\x1b[K\x1b[?2026l".encode())
                out.flush()
                due = False
            if select.select([0], [], [], 3600 if idle else 0.1)[0]:
                keys = os.read(0, 4096)
                for button in re.findall(rb"\x1b\[<(\d+);\d+;\d+M", keys):
                    back += {b"64": 3, b"65": -3}.get(button, 0)
                    due = True
                back = max(0, min(back, len(lines) - rows + 1))
                if b"q" in keys:
                    break
            elif not idle:
                ticks += 1
                due = True
    finally:
        out.write(b"\x1b[?1049l")
        out.flush()
        termios.tcsetattr(0, termios.TCSADRAIN, before)


if __name__ == "__main__":
    main()
