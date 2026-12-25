"""Draws as coding agents do: a transcript that scrolls away, and below it a
live region that is erased and drawn again many times a second.

inline.py SECONDS FRAMES_PER_SECOND
"""
import os
import sys
import time

SPINNER = "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏"
SAYINGS = [
    "The build passed; 128 tests, no failures.",
    "日本語の長い行も折り返されます。端末の幅より長いときは次の行へ続き、その続きも同じ一行として記録されます。" * 3,
    "wide 🎉 and joined 👩‍💻 and flagged 🇯🇵 and é (combining) and ❤️ too",
    "\x1b[1mbold\x1b[0m \x1b[38;5;208morange\x1b[0m \x1b[48;2;20;40;60mbacked\x1b[0m " + "x" * 260,
    "  1\t+ fn main() {\n  2\t+     println!(\"tabs\");\n  3\t+ }",
    "│ a box │\n├───────┤\n│ ends  │",
]


def main():
    seconds, rate = float(sys.argv[1]), float(sys.argv[2])
    out = sys.stdout
    drawn = 0
    since = time.monotonic()
    frame = 0
    while time.monotonic() - since < seconds:
        cols = os.get_terminal_size(1).columns
        text = "\x1b[?2026h" + "\x1b[1A\x1b[2K" * drawn + "\r"
        if frame % 7 == 0:
            text += SAYINGS[frame // 7 % len(SAYINGS)] + f" [{frame}]\n"
        elapsed = time.monotonic() - since
        live = [
            "",
            f"{SPINNER[frame % 10]} Thinking… ({elapsed:.1f}s · ↑ {frame * 37} tokens)",
            "─" * (cols - 1),
            "> ",
        ][: 4 - frame % 2]
        text += "\n".join(live) + "\n\x1b[?2026l"
        drawn = len(live)
        out.write(text)
        out.flush()
        frame += 1
        time.sleep(1 / rate)


if __name__ == "__main__":
    main()
