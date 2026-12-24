"""One terminal program inside a private tmux server, read and driven like a person would."""

import collections
import re
import subprocess

from sandbox import UID

ENV = {"PATH": "/usr/bin:/bin", "HOME": "/home/dev", "LANG": "C.UTF-8", "TERM": "xterm-256color", "TMUX_TMPDIR": "/tmp"}
OPTION = re.compile(r"^[\s│|]*[❯›>]\s*(?:\d+\.\s|(?:Submit|Next)\s*$)", re.M)
PAIR = re.compile(r"^\s*(?:[❯›]\s*(?:Yes|No)\b.*\n\s+(?:Yes|No)\b.*|(?:Yes|No)\b.*\n\s*[❯›]\s*(?:Yes|No)\b.*)$", re.M)
BARE = re.compile(r"^\s*([❯›>]?)\s*(Yes\b.*|No\b.*)$")
CODEX_HEAD = re.compile(r"(Would you like to|Do you want to|Allow |Hooks need review|Do you trust|Implement this plan)")
CHOICE = re.compile(r"^[\s│|]*[❯›>]?\s*(\d+)\.\s+(.*?)\s*│?\s*$")


class Tui:
    def __init__(self, name="rec"):
        self.name = name

    def _tmux(self, *args, check=True):
        done = subprocess.run(
            ("tmux", "-L", self.name, *args), env=ENV, user=UID, group=UID, extra_groups=[], capture_output=True
        )
        if check and done.returncode:
            raise RuntimeError(f"tmux {args[0]}: {done.stderr.decode(errors='replace').strip()}")
        return done.stdout.decode(errors="replace")

    def start(self, argv, cwd, env, width, height):
        with open("/tmp/tmux.conf", "w") as f:
            f.write(
                "set -g status off\nset -g escape-time 0\nset -g remain-on-exit on\nset -g history-limit 20000\nset -g default-terminal xterm-256color\nset -ga terminal-overrides ',*:RGB'\n"
            )
        self.kill()
        clean = ["env", "-i", *(f"{k}={v}" for k, v in env.items()), *argv]
        self._tmux("-f", "/tmp/tmux.conf", "new-session", "-d", "-x", str(width), "-y", str(height), "-c", cwd, *clean)

    def capture(self, ansi=False, history=False):
        args = ["capture-pane", "-p"]
        if ansi:
            args.append("-e")
        if history:
            args += ["-S", "-"]
        return self._tmux(*args, check=False)

    def keys(self, *names):
        self._tmux("send-keys", *names)

    def text(self, value):
        self._tmux("send-keys", "-l", "--", value)

    def paste(self, value):
        subprocess.run(
            ("tmux", "-L", self.name, "load-buffer", "-"),
            input=value.encode(),
            env=ENV,
            user=UID,
            group=UID,
            extra_groups=[],
            check=True,
        )
        self._tmux("paste-buffer", "-p", "-d")

    def resize(self, width, height):
        self._tmux("resize-window", "-x", str(width), "-y", str(height))

    def pid(self):
        out = self._tmux("display", "-p", "#{pane_pid} #{pane_dead}", check=False).split()
        return int(out[0]) if len(out) == 2 and out[1] == "0" else None

    def kill(self):
        self._tmux("kill-server", check=False)


def left_pane(screen):
    """The screen without a second pane: wide terminals show the change beside the dialog."""
    lines = screen.split("\n")
    bars = collections.Counter(m.start() for line in lines for m in re.finditer("│", line) if m.start() > 40)
    if not bars:
        return screen
    column, seen = bars.most_common(1)[0]
    framed = sum(1 for line in lines if line.lstrip().startswith("│"))
    if seen < 8 or framed > seen // 2:
        return screen
    # Wide characters take two columns, so the bar is found by its cell, not by its index.
    return "\n".join(
        re.split(r"\s*│", line, maxsplit=1)[0] if "│" in line[max(0, column - 45) :] else line for line in lines
    )


def dialog_of(screen):
    """The dialog part of a screen, or None: from the last rule or frame above the selected option to the end."""
    screen = left_pane(screen)
    lines = screen.split("\n")
    found = list(OPTION.finditer(screen)) or list(PAIR.finditer(screen))
    if not found:
        # 2.1.35x: text in the input line takes the keys, and the dialog waits without a cursor.
        end = next((i for i, line in enumerate(lines) if "clear your message to answer" in line), None)
        rules = [i for i, line in enumerate(lines[:end]) if len(line) > 20 and set(line.strip()) == {"─"}]
        return "\n".join(lines[rules[-1] : end + 1]) if end and rules else None
    at = screen[: found[-1].start()].count("\n")
    if screen[found[-1].start() :].startswith("\n"):
        at += 1
    top = 0
    for i in range(at, -1, -1):
        bare = lines[i].strip()
        if len(bare) > 20 and (set(bare) <= set("─━╌╭╮▔ ") or bare.startswith("╭")) and "╌" not in bare:
            top = i
            break
        if "›" in found[-1][0] and CODEX_HEAD.match(bare):
            top = i
            break
    return "\n".join(lines[top:]).rstrip()


def bare_options(dialog):
    """(labels, index of the highlighted one) of a list without numbers, such as "❯ No / Yes"."""
    found = [m for m in map(BARE.match, (dialog or "").split("\n")) if m]
    marked = [i for i, m in enumerate(found) if m[1]]
    return ([m[2].strip() for m in found], marked[-1]) if len(found) > 1 and marked else ([], 0)


def options_of(dialog, wrapped=False):
    """[(number, label)] of the numbered choices, the last run that starts at 1.

    `wrapped` joins the lines a narrow terminal split off a label. Leave it out
    for questions, where the lines under a label are its description.
    """
    out, column = [], None
    for line in (dialog or "").split("\n"):
        m = CHOICE.match(line)
        if m:
            if m[1] == "1":
                out = []
            out.append((int(m[1]), m[2]))
            column = m.start(2)
        elif wrapped and column and line.strip(" │") and len(line) - len(line.lstrip(" │")) >= column:
            out[-1] = (out[-1][0], f"{out[-1][1]} {line.strip(' │')}")
        else:
            column = None
    return out or [(n, label) for n, label in enumerate(bare_options(dialog)[0], 1)]
