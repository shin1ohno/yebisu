"""install, uninstall, list and status."""

import argparse
import difflib
import hashlib
import json
import os
import signal
import subprocess
import sys
import time

from .appserver import control_socket
from .check import hook_runs, reach
from .core import Core, default_socket
from .files import CoreError, config, programs, state_dir, write_file
from .hold import CHECKED, TIMEOUT
from .slots import everything
from .versions import CHECKED_FROM, HARMED, LASTING_FROM, LASTING_TO, OLDEST, parsed, shown, takes_lasting
from .watch import owner


def claude_settings():
    return os.path.join(os.environ.get("CLAUDE_CONFIG_DIR") or os.path.expanduser("~/.claude"), "settings.json")


def codex_hooks():
    return os.path.join(os.environ.get("CODEX_HOME") or os.path.expanduser("~/.codex"), "hooks.json")


def program():
    """Where the installed helper lives. Updates change this file and never the hook that names it."""
    return os.path.join(os.path.expanduser("~"), ".local", "share", "yebisu-ask", "yebisu-ask")


def hook_line():
    """Frozen: a changed line would be a new hook to the agent. The same on every host, because hosts may share their
    settings file. A missing helper means the terminal asks."""
    return ("/bin/sh -c 'p=\"$HOME/.local/share/yebisu-ask/yebisu-ask\"; "
            "[ -r \"$p\" ] && exec python3 -I \"$p\" hook claude; exit 0'")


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


def keep_copy(path, body):
    """The file as it was, under a name that no earlier copy has."""
    stem = f"{os.path.realpath(path)}.yebisu-ask-{time.strftime('%Y%m%d-%H%M%S')}"
    for name in [stem, *(f"{stem}-{n}" for n in range(1, 100))]:
        try:
            with open(os.open(name + ".bak", os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "wb") as out:
                out.write(body)
            os.chmod(name + ".bak", os.stat(path).st_mode & 0o777)
            print(f"Kept the old file as {name}.bak")
            return
        except FileExistsError:
            continue
    raise OSError("no name left for a copy")


def change(name, path, add, dry_run, first=lambda: None):
    """Edit one agent's settings, keeping everything else and a copy of the file as it was. `first` runs before anything
    is written. (exit code, whether the settings changed)"""
    try:
        old = b""
        if os.path.exists(path):
            with open(path, "rb") as source:
                old = source.read()
        settings = json.loads(old.decode("utf-8")) if old.strip() else {}
        new = with_hook(settings, add)
        text = json.dumps(new, indent=2, ensure_ascii=False) + "\n"
        body = text.encode("utf-8")
        first()
        if new == settings:
            print(f"{name}: nothing to change in {path}")
            return 0, False
        if dry_run:
            before = old.decode("utf-8").splitlines(True)
            print("".join(difflib.unified_diff(before, text.splitlines(True), path, path + " (new)")))
            return 0, True
        os.makedirs(os.path.dirname(path), mode=0o700, exist_ok=True)
        if old:
            keep_copy(path, old)
        write_file(path, body)
    except (OSError, ValueError, RecursionError) as error:
        print(f"{path}: left as it is ({type(error).__name__}: {error})", file=sys.stderr)
        return 1, False
    print(f"{name}: {'hook installed in' if add else 'hook removed from'} {path}")
    return 0, True


def blocked_by():
    """(key, file) of a setting that keeps Claude Code from running this hook. Not every source of settings is read:
    a project's own or a remotely managed one can do the same."""
    managed = "/Library/Application Support/ClaudeCode" if sys.platform == "darwin" else "/etc/claude-code"
    managed = os.path.join(managed, "managed-settings.json")
    for path, keys in ((claude_settings(), ["disableAllHooks"]), (managed, ["disableAllHooks", "allowManagedHooksOnly"])):
        try:
            with open(path, encoding="utf-8") as source:
                settings = json.load(source)
            for key in keys:
                if settings.get(key) is True:
                    return key, path
        except (OSError, ValueError, AttributeError, RecursionError):
            continue
    return None


def warn_if_blocked():
    found = blocked_by()
    if found:
        print(f'  Claude Code runs no hook of yours on this host: "{found[0]}" is set in {found[1]}. No question reaches the deck.')
    return found


def claudes():
    """[(path, version or None)] of every Claude Code found, the one on PATH first."""
    found = []
    for path in programs("claude"):
        try:
            said = subprocess.run([path, "--version"], capture_output=True, text=True, timeout=20, stdin=subprocess.DEVNULL).stdout
        except (OSError, subprocess.SubprocessError):
            said = ""
        found.append((path, parsed((said.split() or [""])[0])))
    return found


def digest(path):
    """Which build a helper file is, short enough to compare by eye."""
    try:
        with open(path, "rb") as source:
            return hashlib.sha256(source.read()).hexdigest()[:12]
    except OSError:
        return None


def place_program(dry_run):
    """Copy this helper, whole, to where the hook looks for it."""
    source = os.path.realpath(sys.argv[0])
    with open(source, "rb") as own:
        body = own.read()
    if b"PK\x03\x04" not in body[:64]:
        raise ValueError(f"{source} is not the one built file; run python3 host/build.py first")
    old, new = digest(program()), digest(source)
    if old == new:
        print(f"Helper: already this version, {new}")
        return
    if not dry_run:
        os.makedirs(os.path.dirname(program()), mode=0o700, exist_ok=True)
        write_file(program(), body, 0o700)
    print(f"Helper: {'would be ' if dry_run else ''}{f'updated from {old} to' if old else 'installed,'} {new}")


def fit_version(found):
    """Whether the Claude Code here can have the hook. Says which one was looked at: a host may have several."""
    if not found:
        print("Claude Code was not found on PATH or in the usual folders. Run install in a terminal on this host in which\n"
              "`claude` works. Nothing was installed.", file=sys.stderr)
        return False
    path, version = found[0]
    if version is None:
        print(f"Claude Code at {path} does not say its version. Nothing was installed.", file=sys.stderr)
        return False
    for other, one in found:
        # An event it does not know made old versions drop the whole settings file.
        if one is not None and one < (OLDEST if other == path else HARMED):
            print(f"Claude Code at {other} is {shown(one)}; the hook needs {shown(OLDEST)} or later. Nothing was installed.",
                  file=sys.stderr)
            return False
    print(f"Claude Code {shown(version)} at {path}")
    for other, one in found[1:]:
        print(f"  Another one, {shown(one) if one else 'of unknown version'}, is at {other}. Only the first was checked.")
    return True


def install(dry_run):
    found = claudes()
    if not fit_version(found):
        return 1
    code, changed = change("Claude Code", claude_settings(), True, dry_run, lambda: place_program(dry_run))
    if os.path.exists(codex_hooks()):  # An earlier helper used one. Codex cannot be held in a hook.
        code = max(code, change("Codex", codex_hooks(), False, dry_run)[0])
    if code == 0 and not dry_run:
        if changed:
            print("Claude Code sessions that are already open may need a restart to use it.")
        code = 0 if warn_if_blocked() else see_it_run(*found[0])
        for line in reach(default_socket()):
            print(line)
        restart_watch()
    return code


def see_it_run(path, version):
    if version < CHECKED_FROM:
        print(f"Not checked: Claude Code before {shown(CHECKED_FROM)} runs the hook only for a person at a terminal.\n"
              "Let it ask for something and look for the card.")
        return 0
    print("Asking Claude Code to run the hook once, with a stand-in for its model on this host ...")
    if hook_runs(path, CHECKED):
        print("The hook runs.")
        return 0
    print("The hook did NOT run. This host is not covered: every question stays in its terminal.", file=sys.stderr)
    return 1


def restart_watch():
    """Run `watch` from the file that was just installed."""
    running = owner()
    if running:
        os.kill(running, signal.SIGTERM)
        for _ in range(50):
            if owner() is None:
                break
            time.sleep(0.1)
    subprocess.run([sys.executable, "-I", program(), "watch", "--detach"], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                   stderr=subprocess.DEVNULL, timeout=20, check=False)
    print("Codex: `yebisu-ask watch` runs." if owner() is not None else "Codex: `yebisu-ask watch` did not start; see the log.")


def uninstall(dry_run):
    code = change("Claude Code", claude_settings(), False, dry_run)[0]
    if os.path.exists(codex_hooks()):
        code = max(code, change("Codex", codex_hooks(), False, dry_run)[0])
    if not dry_run and owner():
        os.kill(owner(), signal.SIGTERM)
    if not dry_run and code == 0 and os.path.exists(program()):
        os.unlink(program())
    return code


def plain(text, limit=60):
    """Any program of this user can write a slot, so nothing in it may steer the terminal."""
    return "".join(c if c.isprintable() else "?" for c in str(text))[:limit]


def show_list():
    with Core() as core:
        found = [(n, value) for n, value, _ in everything(core) if isinstance(value, dict)]
    for number, value in found:
        try:
            card = json.loads(value.get("card") or "{}")
            since = value.get("at_ms") or card.get("created_ms") or 0
            where = f"{card.get('session')}/{card['terminal']}" if card.get("terminal") else ""
            title, age = card.get("question", {}).get("title", ""), max(0, int(time.time() - since / 1000)) // 60
            print(f"{number:02d}  {plain(value.get('state')):10}  {age:4d} min  {plain(where):16}  {plain(title)}")
        except (ValueError, TypeError, AttributeError, OverflowError, RecursionError):
            print(f"{number:02d}  not understood")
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
    where, version = (claudes() or [(None, None)])[0]
    print(f"Claude Code {shown(version) if version else '(version not known)' if where else '(not found)'}: {state} ({path})")
    print(f"  Helper: {digest(program()) or 'none'}. Claude Code: {where or 'not on PATH or in the usual folders'}")
    warn_if_blocked()
    if version and not takes_lasting([shown(version)]):
        print(f"  Lasting permissions stay in the terminal: they are offered from {shown(LASTING_FROM)} to "
              f"{shown(LASTING_TO)}, the recorded versions.")
    asks = config()["recommend"]
    limits = f"at most {asks['max_per_day']} a day and ${asks['max_usd_per_run']:.2f} each"
    print(f"Recommendations: {'on, ' + limits if asks['enabled'] else 'off'}")
    print(f"Log: {os.path.join(state_dir(), 'log')}")
    print(f"Codex: `yebisu-ask watch` {'runs' if owner() is not None else 'does not run'}, "
          f"its daemon {'has a socket' if os.path.exists(control_socket()) else 'does not run'}")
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
    actions.add_parser("recommend", help="internal: one recommendation run, its question on standard input")
    action = actions.add_parser("watch", help="put Codex's questions on the deck; one per user")
    action.add_argument("--detach", action="store_true", help="go on in the background")
    given = parser.parse_args(argv)
    if given.action == "recommend":
        from .recommend import run
        run(sys.stdin, sys.stdout)
        return 0
    if given.action == "watch":
        from .watch import watch
        return watch(given.detach)
    if given.action in ("install", "uninstall"):
        return (install if given.action == "install" else uninstall)(given.dry_run)
    try:
        return show_list() if given.action == "list" else show_status()
    except CoreError as error:
        print(f"herdr-core: {error.kind}", file=sys.stderr)
        return 1
