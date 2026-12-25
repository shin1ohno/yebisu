"""Prints numbered lines and notes when it did, for whoever asks what was lost.

witness.py LOG idle|trickle|busy|screen|still

idle: three lines, and then nothing. trickle: one line in three seconds.
busy: five lines in twenty milliseconds. screen: a full-screen program that
writes one line over the other, one in three seconds. still: one that takes the
mouse and only shows something at its start.

LOG has a number and the milliseconds since 1970 just before it was printed.
"""
import os
import sys
import time

log = os.open(sys.argv[1], os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
style = sys.argv[2]
number = 0


def say(count, before=b"", after=b"\n"):
    global number
    now = int(time.time() * 1000)
    numbers = range(number + 1, number + count + 1)
    number += count
    os.write(log, b"".join(b"%d %d\n" % (one, now) for one in numbers))
    # Long enough for three of them to be known again.
    text = b"W%08d is said by a program that counts its lines"
    os.write(1, b"".join(before + text % one + after for one in numbers))


if style in ("screen", "still"):
    os.write(1, b"\x1b[?1049h\x1b[2J" + (b"\x1b[?1000h" if style == "still" else b""))
    say(3, b"\x1b[5;1H", b"\x1b[7;1Hand this is what stands below it all the time")
else:
    say(3)
while True:
    if style in ("idle", "still"):
        time.sleep(60)
    elif style == "busy":
        time.sleep(0.02)
        say(5)
    else:
        time.sleep(3)
        say(1, *((b"\x1b[5;1H", b"") if style == "screen" else ()))
