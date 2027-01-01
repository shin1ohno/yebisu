#!/usr/bin/env python3
"""Programs that run in the panes of the Herdr 1 tests. Each writes to a file
of its own what it showed or received, so the test never has to trust Herdr.

  bursts TAG SECONDS OUT RATE       log lines in bursts and a spinner
  stream TAG SECONDS OUT RATE       RATE lines a second
  full TAG SECONDS OUT RATE         the same on the alternate screen
  agent SECONDS INPUT WINCH         a full-screen agent that takes the mouse
"""
import os
import random
import select
import signal
import sys
import termios
import time
import tty

WORDS = ("修正 実行 テスト 失敗 成功 build cargo test error warning 端末 記録 検索 "
         "Reading Editing src/main.rs 完了しました ✅ ｶﾞ e\u0301").split()
SPIN = "⠋⠙⠹⠸⠼⠴⠦⠧"
write = sys.stdout.write
flush = sys.stdout.flush


class Oracle:
    def __init__(self, path):
        self.file = open(path, "w", encoding="utf-8")

    def line(self, text):
        self.file.write("%d %s\n" % (time.time() * 1000, text))

    def close(self):
        self.file.close()


def bursts(tag, seconds, out, rate):
    seed = random.Random(tag)
    oracle = Oracle(out)
    end = time.time() + seconds
    due = time.time()
    count = spin = 0
    while time.time() < end:
        if time.time() >= due:
            for _ in range(1 if seed.random() < .9 else seed.randint(20, 200)):
                text = "%s-%08d %s" % (tag, count, " ".join(
                    seed.choice(WORDS) for _ in range(seed.randint(2, 28))))
                count += 1
                colour = "\x1b[3%dm" % seed.randint(1, 7) if seed.random() < .3 else ""
                write("\r\x1b[2K" + colour + text + ("\x1b[0m" if colour else "") + "\n")
                oracle.line(text)
            due += seed.expovariate(rate)
        spin += 1
        write("\r\x1b[36m%s\x1b[0m Working… (%ds · %d tokens)"
              % (SPIN[spin % 8], int(end - time.time()), count))
        flush()
        time.sleep(.1)
    write("\r\x1b[2KDONE %d\n" % count)
    flush()
    oracle.close()


def stream(tag, seconds, out, rate):
    oracle = Oracle(out)
    start = time.time()
    count = 0
    while time.time() - start < seconds:
        while count < int((time.time() - start) * rate):
            text = "%s-%08d 日本語の行 some text to fill" % (tag, count)
            write(text + "\n")
            oracle.line(text)
            count += 1
        flush()
        time.sleep(.01)
    write("DONE %d\n" % count)
    flush()
    oracle.close()


def full(tag, seconds, out, rate):
    oracle = Oracle(out)
    rows = os.get_terminal_size().lines
    write("\x1b[?1049h\x1b[?25l")
    lines = []
    start = time.time()
    while time.time() - start < seconds:
        wanted = int((time.time() - start) * rate)
        if len(lines) < wanted:
            while len(lines) < wanted:
                lines.append("%s-%08d 日本語 text" % (tag, len(lines)))
                oracle.line(lines[-1])
            write("\x1b[?2026h\x1b[H" + "\r\n".join("\x1b[2K" + x for x in lines[-(rows - 3):])
                  + "\r\n\x1b[2K> prompt\x1b[?2026l")
            flush()
        time.sleep(.033)
    time.sleep(1.5)
    write("\x1b[?25h\x1b[?1049lDONE %d\n" % len(lines))
    flush()
    oracle.close()


def agent(seconds, received, resized):
    received = open(received, "ab", 0)
    resized = open(resized, "ab", 0)
    signal.signal(signal.SIGWINCH, lambda *_: resized.write(b"WINCH\n"))
    before = termios.tcgetattr(0)
    tty.setraw(0)
    # Mouse clicks, motion and wheel, focus changes, bracketed paste.
    write("\x1b[?1049h\x1b[?1000h\x1b[?1002h\x1b[?1006h\x1b[?1004h\x1b[?2004h\x1b[2J")
    size = os.get_terminal_size()
    end = time.time() + seconds
    tick = 0
    top = 100
    while time.time() < end:
        tick += 1
        text = "\x1b[?2026h\x1b[H"
        for row in range(size.lines - 4):
            text += "\x1b[2K\x1b[3%dm transcript %d row %d\x1b[0m\r\n" % (row % 7 + 1, top, row)
        text += "\x1b[2K%s Idle (%d)\r\n\x1b[2K\x1b[48;5;236m> ask me anything %s\x1b[0m\x1b[?2026l" % (
            SPIN[tick % 8], tick, " " * 20)
        write(text)
        flush()
        ready, _, _ = select.select([0], [], [], .1)
        if ready:
            data = os.read(0, 4096)
            received.write(repr(data).encode() + b"\n")
            top += data.count(b"\x1b[<65;") - data.count(b"\x1b[<64;")
    write("\x1b[?2004l\x1b[?1004l\x1b[?1006l\x1b[?1002l\x1b[?1000l\x1b[?1049l")
    flush()
    termios.tcsetattr(0, termios.TCSADRAIN, before)
    print("DONE")


def main():
    mode, args = sys.argv[1], sys.argv[2:]
    if mode == "agent":
        agent(float(args[0]), args[1], args[2])
    else:
        {"bursts": bursts, "stream": stream, "full": full}[mode](
            args[0], float(args[1]), args[2], float(args[3]))


main()
