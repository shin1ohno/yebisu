"""A full-screen program that draws everything anew for a new size, and says for which.

sized.py PAUSE_MS   It also draws every so many milliseconds; 0: only for a new size.
"""
import os
import select
import signal
import sys


def main():
    pause = float(sys.argv[1]) / 1000
    heard, wake = os.pipe()
    os.set_blocking(wake, False)
    signal.set_wakeup_fd(wake, warn_on_full_buffer=False)
    signal.signal(signal.SIGWINCH, lambda *_: None)
    os.write(1, b"\x1b[?1049h\x1b[?25l")
    page = 0
    while True:
        page += 1
        size = os.get_terminal_size(0)
        rows = [f"page {page} for {size.columns}x{size.lines}."]
        rows += [f"row {row} of page {page}" for row in range(2, size.lines + 1)]
        os.write(1, "".join(f"\x1b[{at};1H{text}\x1b[K" for at, text in enumerate(rows, 1)).encode())
        if select.select([heard], [], [], pause or None)[0]:
            os.read(heard, 4096)


if __name__ == "__main__":
    main()
