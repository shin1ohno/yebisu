"""List what the + menu can start on this host: its shells and its agents.

REQUEST is set above this line by yebisu and is empty. The output is `ok`,
then one JSON text, NUL-terminated:
{"login": path, "shells": [path, ...], "agents": [[key, name, [word, ...]], ...]}
Shells are those of /etc/shells and a few that are often left out of it.
Agents are the ones yebisu knows, and the entries with a command of
herdr-app's programs.json; only what is installed is listed.
"""
import json
import os
import pwd
import shutil
import subprocess
import sys

SHELLS = ("bash", "elvish", "fish", "nu", "pwsh", "xonsh", "zsh")
AGENTS = (
    ("claude", "Claude Code", "claude"),
    ("codex", "Codex", "codex"),
    ("copilot", "Copilot", "copilot"),
    ("amp", "Amp", "amp"),
    ("cursor", "Cursor", "cursor-agent"),
    ("droid", "Droid", "droid"),
    ("gemini", "Gemini", "gemini"),
    ("goose", "Goose", "goose"),
    ("opencode", "OpenCode", "opencode"),
    ("pi", "Pi", "pi"),
)
PLACES = (
    "~/.local/bin",
    "~/.cargo/bin",
    "~/.bun/bin",
    "~/.npm-global/bin",
    "/opt/homebrew/bin",
    "/home/linuxbrew/.linuxbrew/bin",
    "/usr/local/bin",
    "/usr/bin",
    "/bin",
)
MOST = 40


def login():
    try:
        return pwd.getpwuid(os.getuid()).pw_shell or "/bin/sh"
    except KeyError:
        return os.environ.get("SHELL") or "/bin/sh"


def search(shell):
    """Where the person's own terminals find programs."""
    path = ""
    try:
        done = subprocess.run(
            [shell, "-lc", "printf '\\n%s' \"$PATH\""],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            timeout=3,
            check=False,
        )
        path = os.fsdecode(done.stdout).rsplit("\n", 1)[-1]
    except (OSError, subprocess.SubprocessError):
        pass
    places = [os.path.expanduser(place) for place in PLACES]
    return ":".join([path, os.environ.get("PATH", "")] + places)


def configured():
    """programs.json's own entries: key to name and command."""
    config = os.environ.get("HERDR_APP_HOME") or "~/.config/herdr-app"
    try:
        file = os.path.join(os.path.expanduser(config), "programs.json")
        with open(file, encoding="utf-8") as text:
            entries = json.load(text)
    except (OSError, ValueError):
        return {}
    found = {}
    for key, entry in entries.items() if isinstance(entries, dict) else ():
        run = entry.get("run") if isinstance(entry, dict) else None
        run = [run] if isinstance(run, str) else run
        if isinstance(run, list) and run and all(isinstance(w, str) for w in run):
            name = entry.get("name")
            found[key] = (name if isinstance(name, str) and name else key, run)
    return found


own = login()
path = search(own)
shells = {}
listed = []
try:
    with open("/etc/shells", encoding="utf-8") as text:
        listed = [line.strip() for line in text if line.startswith("/")]
except (OSError, ValueError):
    pass
for shell in [own] + listed + [shutil.which(name, path=path) for name in SHELLS]:
    name = os.path.basename(shell or "")
    if (shell == own or name in SHELLS) and name not in shells:
        if os.access(shell, os.X_OK):
            shells[name] = shell
agents = {key: (name, [word]) for key, name, word in AGENTS}
agents.update(configured())
agents = [
    [key, name, run]
    for key, (name, run) in agents.items()
    if shutil.which(os.path.expanduser(run[0]), path=path)
]
answer = {"login": own, "shells": list(shells.values()), "agents": agents[:MOST]}
sys.stdout.write("ok\0" + json.dumps(answer) + "\0")
