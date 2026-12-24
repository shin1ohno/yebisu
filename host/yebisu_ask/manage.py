"""install, uninstall, list and status."""

import argparse
import difflib
import json
import os
import re
import shlex
import shutil
import subprocess
import sys
import time

from .core import Core, default_socket
from .files import CoreError, state_dir, write_file
from .hold import TIMEOUT
from .slots import everything

OLDEST = (2, 0, 45)  # Older versions lose their whole settings file to a hook event they do not know.


def claude_settings():
    return os.path.join(os.environ.get("CLAUDE_CONFIG_DIR") or os.path.expanduser("~/.claude"), "settings.json")


def codex_hooks():
    return os.path.join(os.environ.get("CODEX_HOME") or os.path.expanduser("~/.codex"), "hooks.json")


def program():
    """Where the installed helper lives. Updates change this file and never the hook that names it."""
    return os.path.join(os.path.expanduser("~"), ".local", "share", "yebisu-ask", "yebisu-ask")


def hook_line():
    """Frozen: a changed line would be a new hook to the agent. A missing helper means the terminal asks."""
    place = shlex.quote(program())
    return "/bin/sh -c " + shlex.quote(f"[ -r {place} ] && exec python3 -I {place} hook claude; exit 0")


def ours(hook):
    line = hook.get("command") if isinstance(hook, dict) else None
    return isinstance(line, str) and "yebisu-ask" in line and "hook c" in line


def with_hook(settings, add):
    """The same settings with this helper as the last PermissionRequest hook, or without it."""
    result = json.loads(json.dumps(settings))
    if not isinstance(result, dict) or not isinstance(result.get("hooks", {}), dict):
        raise ValueError("hooks is not an object")
    groups = result.get("hooks", {}).get("PermissionRequest", [])
    if not isinstance(groups, list):
        raise ValueError("hooks.PermissionRequest is not a list")
    entry = {"type": "command", "command": hook_line(), "timeout": TIMEOUT}
    if add and any(isinstance(g, dict) and g.get("matcher") == "*" and g.get("hooks") == [entry] for g in groups):
        return result
    kept, removed = [], False
    for group in groups:
        hooks = group.get("hooks") if isinstance(group, dict) else None
        if isinstance(hooks, list) and any(ours(hook) for hook in hooks):
            removed = True
            group = dict(group, hooks=[hook for hook in hooks if not ours(hook)])
            if not group["hooks"]:
                continue
        kept.append(group)
    if add:
        kept.append({"matcher": "*", "hooks": [entry]})
    if kept:
        result.setdefault("hooks", {})["PermissionRequest"] = kept
    elif removed:
        del result["hooks"]["PermissionRequest"]
        if not result["hooks"]:
            del result["hooks"]
    return result


def change(name, path, add, dry_run):
    """Edit one agent's settings, keeping everything else and a copy of the file as it was."""
    old = ""
    if os.path.exists(path):
        with open(path, encoding="utf-8") as source:
            old = source.read()
    try:
        settings = json.loads(old) if old.strip() else {}
        new = with_hook(settings, add)
    except ValueError as error:
        print(f"{path}: left as it is, not understood ({error})", file=sys.stderr)
        return 1
    if new == settings:
        print(f"{name}: nothing to change in {path}")
        return 0
    text = json.dumps(new, indent=2, ensure_ascii=False) + "\n"
    if dry_run:
        print("".join(difflib.unified_diff(old.splitlines(True), text.splitlines(True), path, path + " (new)")))
        return 0
    os.makedirs(os.path.dirname(path), mode=0o700, exist_ok=True)
    if old:
        backup = f"{os.path.realpath(path)}.yebisu-ask-{time.strftime('%Y%m%d-%H%M%S')}.bak"
        write_file(backup, old)
        print(f"Kept the old file as {backup}")
    write_file(path, text)
    print(f"{name}: {'hook installed in' if add else 'hook removed from'} {path}")
    return 0


def claude_version():
    found = shutil.which("claude")
    if found is None:
        return None
    try:
        said = subprocess.run([found, "--version"], capture_output=True, text=True, timeout=20, stdin=subprocess.DEVNULL).stdout
    except (OSError, subprocess.SubprocessError):
        return None
    number = re.match(r"\s*(\d+)\.(\d+)\.(\d+)", said)
    return tuple(int(part) for part in number.groups()) if number else None


def place_program():
    """Copy this helper, whole, to where the hook looks for it."""
    source = os.path.realpath(sys.argv[0])
    with open(source, "rb") as own:
        body = own.read()
    if b"PK\x03\x04" not in body[:64]:
        raise ValueError(f"{source} is not the one built file; run python3 host/build.py first")
    os.makedirs(os.path.dirname(program()), mode=0o700, exist_ok=True)
    if os.path.realpath(program()) != source:
        write_file(program(), body, 0o700)


def install(dry_run):
    version = claude_version()
    if version is None or version < OLDEST:
        said = "was not found on PATH" if version is None else f"is {'.'.join(map(str, version))}"
        print(f"Claude Code {said}; the hook needs {'.'.join(map(str, OLDEST))} or later. Nothing was installed.", file=sys.stderr)
        return 1
    if not dry_run:
        try:
            place_program()
        except (OSError, ValueError) as error:
            print(f"Not installed: {error}", file=sys.stderr)
            return 1
    code = change("Claude Code", claude_settings(), True, dry_run)
    if os.path.exists(codex_hooks()):  # An earlier helper used one. Codex cannot be held in a hook.
        code = max(code, change("Codex", codex_hooks(), False, dry_run))
    if code == 0 and not dry_run:
        print("Claude Code sessions that are already open may need a restart to use it.")
    return code


def uninstall(dry_run):
    code = change("Claude Code", claude_settings(), False, dry_run)
    if os.path.exists(codex_hooks()):
        code = max(code, change("Codex", codex_hooks(), False, dry_run))
    if not dry_run and code == 0 and os.path.exists(program()):
        os.unlink(program())
    return code


def show_list():
    with Core() as core:
        found = [(n, value) for n, value, _ in everything(core) if isinstance(value, dict)]
    for number, value in found:
        try:
            card = json.loads(value.get("card") or "{}")
        except ValueError:
            card = {}
        since = value.get("at_ms") or card.get("created_ms") or 0
        where = f"{card.get('session')}/{card['terminal']}" if card.get("terminal") else ""
        title = "".join(c if c.isprintable() else "?" for c in str(card.get("question", {}).get("title", "")))[:60]
        print(f"{number:02d}  {str(value.get('state')):10}  {max(0, int(time.time() - since / 1000)) // 60:4d} min  {where:16}  {title}")
    print(f"{sum(1 for _, value in found if value.get('state') == 'open')} waiting question(s)")
    return 0


def show_status():
    path, state = claude_settings(), "not installed"
    try:
        with open(path, encoding="utf-8") as source:
            groups = json.load(source).get("hooks", {}).get("PermissionRequest", [])
        hooks = [hook for group in groups for hook in group.get("hooks", []) if ours(hook)]
        if hooks:
            whole = hooks[0].get("command") == hook_line() and os.access(program(), os.R_OK)
            state = "installed" if whole else "installed, but not as this version does it; run install again"
    except FileNotFoundError:
        pass
    except (OSError, ValueError, AttributeError, TypeError):
        state = "settings not understood"
    print(f"Claude Code: {state} ({path})")
    print(f"Log: {os.path.join(state_dir(), 'log')}")
    try:
        with Core() as core:
            count = sum(1 for _, value, _ in everything(core) if isinstance(value, dict) and value.get("state") == "open")
            print(f"herdr-core: {core.host} answers at {default_socket()}, {count} waiting question(s)")
        return 0
    except CoreError as error:
        print(f"herdr-core: {error.kind} at {default_socket()}; every question stays in its terminal")
        return 1


def command(argv):
    parser = argparse.ArgumentParser(prog="yebisu-ask", description="Puts agents' waiting questions on yebisu's answer deck.")
    actions = parser.add_subparsers(dest="action", required=True)
    for name, text in (("install", "add the hook to Claude Code's settings"), ("uninstall", "take it out again")):
        action = actions.add_parser(name, help=text)
        action.add_argument("--dry-run", action="store_true", help="show the change, write nothing")
    actions.add_parser("list", help="the questions on the deck now")
    actions.add_parser("status", help="what is installed and reachable")
    actions.add_parser("hook", help="internal: what Claude Code runs")
    given = parser.parse_args(argv)
    if given.action in ("install", "uninstall"):
        return (install if given.action == "install" else uninstall)(given.dry_run)
    try:
        return show_list() if given.action == "list" else show_status()
    except CoreError as error:
        print(f"herdr-core: {error.kind}", file=sys.stderr)
        return 1
