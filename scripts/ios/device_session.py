"""Take the guided device session's files from a copy of the app's container, and
keep what only the Mac knows of it: the install that started it.

Standard library only; run with `python3 -I -B`.

    collect COPY TARGET [--log LOG] [--apps APPS]
        Put every session of COPY into TARGET, one directory each, and print
        one line per session. COPY is what `devicectl device copy from` made
        of Documents/device-check: the sessions, or one directory named
        device-check that holds them. A session already in TARGET is replaced
        as a whole; others stay. The owner's settings, which a session keeps
        beside its files while it runs, are left out. Exit 1 when COPY holds
        no session. The session that the install on record started gets the
        Mac's facts as mac.json: from TARGET/install.json, from what that
        `device.sh --session` printed into LOG (target/disk.log) and, for the apps
        that are on the iPad now, from APPS.
    install TARGET --app APP --out OUT --commit SHA --device NAME [--before APPS]
            [--after APPS] [--devices DEVICES] [--main SHA]
        After an install: keep its facts in TARGET/install.json.
    old-app TARGET BUNDLE_ID [BUNDLE]
        Say once which app yebisu replaces, and where its last signed bundle is.
        Kept in TARGET, which no commit holds.
    mac TARGET --log LOG
        On the owner's Mac, after `just mac`: what its runs did, and four
        questions about the dialogs of macOS (mac_runs.py).

What is kept are answers: yes, no, a status, a process number, a commit, the name
of the iPad's model. No UDID, no name of a device, no team and no identifier of
the old app. docs/device-session.md describes the files.
"""

import argparse
import json
from pathlib import Path
import plistlib
import re
import shlex
import shutil
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import devicectl  # noqa: E402
import mac_runs  # noqa: E402

YEBISU = "com.shin1ohno.yebisu"

RESULTS = "results.json"
EVENTS = "events.jsonl"
OWNER = "owner"
INSTALL = "install.json"
OLD_APP = "old-app.json"
MAC = "mac.json"
OLD_KEY = "old-key.pub"
# Where device.sh puts the app's log, from the repository's root.
LOG = ("target", "ios-device", "yebisu", "yebisu.jsonl")


# What scripts/device_check/host.sh puts beside a session.
HOSTS = ("host_keys", "host_log.json")


def sessions(copy):
    """The session directories in COPY, oldest first: their names are start times."""
    inner = copy / "device-check"
    root = inner if inner.is_dir() else copy
    return sorted(path for path in root.iterdir()
                  if path.is_dir() and (path / EVENTS).is_file())


def describe(session):
    """One line about a session, from its results; says when they cannot be read."""
    try:
        results = json.loads((session / RESULTS).read_text(encoding="utf-8"))
        build, items = results["build"], results["items"]
        counts = {}
        for item in items:
            counts[item["status"]] = counts.get(item["status"], 0) + 1
        state = "finished" if results["finished"] else "unfinished"
        tally = ", ".join(f"{count} {status}" for status, count in sorted(counts.items()))
        return (f"{session.name}: {state}, {build['environment']}, commit {build['commit'][:12]}, "
                f"{tally or 'no result yet'}")
    except (OSError, ValueError, KeyError, TypeError) as error:
        return f"{session.name}: results unreadable ({type(error).__name__})"


def collect(copy, target):
    found = sessions(copy)
    target.mkdir(parents=True, exist_ok=True)
    for session in found:
        pending = target / f".{session.name}.pending"
        shutil.rmtree(pending, ignore_errors=True)
        shutil.copytree(session, pending, ignore=shutil.ignore_patterns(OWNER, "*.pending"))
        # What the prepared host saw is on this Mac only (`host.sh log --into`).
        for name in HOSTS:
            if (target / session.name / name).is_file():
                shutil.copy2(target / session.name / name, pending / name)
        shutil.rmtree(target / session.name, ignore_errors=True)
        pending.rename(target / session.name)
    return [target / session.name for session in found]


def read(path):
    """A JSON file, or None when there is none that can be read."""
    try:
        return json.loads(Path(path).read_text(encoding="utf-8"))
    except (OSError, ValueError, TypeError):
        return None


def state_of(output):
    """What the summary of an install says of the process, such as `running (pid 7)`."""
    return next((line.split(None, 1)[1] for line in output if line.startswith("state:") and " " in line), "")


def logged(text, pid):
    """What target/disk.log says of the install of a session that launched the
    process `pid`. Another install may have been tried since. Only the lines that are
    asked for are looked at, and only whether they are there is kept."""
    found = [block for block in mac_runs.blocks(text) if "device.sh" in block[0] and "'--session'" in block[0]]
    mine = [block for block in found if f"(pid {pid})" in state_of(block[1])]
    # A process that is gone has no number there; then it has to be the last one.
    mine = mine or [block for block in found[-1:] if "(pid " not in state_of(block[1]) and state_of(block[1])]
    if not mine:
        return {}
    command, output, exit_status = mine[-1]

    def has(begins):
        return any(line.startswith(begins) for line in output)

    how = None
    for begins, name in (("Using provisioning profile", "existing"), ("Xcode provisioned", "xcode"),
                         ("error: Xcode could not provision", "failed")):
        if has(begins):
            how = name
    wanted = device_of(command)
    return {
        "recipe": is_recipe(command),
        "signed": has(f"Bundled and signed {YEBISU} "),
        "provisioned": how,
        "wanted": bool(wanted) and has(f"Using {wanted} ("),
        "installed": bool(wanted) and f"Installed {YEBISU} on {wanted}" in output,
        "state": state_of(output).split(" (")[0],
        "log_path": any(line.startswith("log:") and tuple(Path(line.split(None, 1)[1]).parts[-4:]) == LOG
                        for line in output if " " in line),
        "exit": exit_status,
    }


def arguments_of(command):
    """The words of a COMMAND line, which guarded.py writes as a Python list."""
    return re.findall(r"'([^']*)'", command)


def device_of(command):
    words = arguments_of(command)
    return words[words.index("--device") + 1] if "--device" in words[:-1] else ""


def is_recipe(command, justfile=Path(__file__).resolve().parents[2] / "justfile"):
    """Whether the call is that of `just ipad` with nothing added but --session."""
    try:
        text = justfile.read_text(encoding="utf-8")
    except OSError:
        return False
    recipe = re.search(r"^ipad:\n    (.*)$", text, re.MULTILINE)
    if not recipe:
        return False
    wanted = shlex.split(recipe.group(1))
    # guarded.py is told what comes behind its own name.
    wanted = wanted[wanted.index("scripts/guarded.py") + 1:] if "scripts/guarded.py" in wanted else wanted
    found = arguments_of(command)
    return "--session" in found and [word for word in found if word != "--session"] == wanted


def listed(apps, old):
    """Whether yebisu and the old app are in a list of installed apps. `old` is
    None while nobody has named it."""
    if apps is None:
        return None
    names = set(devicectl.find_values(apps, "bundleIdentifier"))
    return {"yebisu": YEBISU in names, "old": old in names if old else None}


def version_of(apps, bundle_id):
    for app in devicectl.find_values(apps or {}, "apps"):
        for one in app if isinstance(app, list) else []:
            if isinstance(one, dict) and one.get("bundleIdentifier") == bundle_id:
                return str(one.get("bundleVersion") or ""), str(one.get("version") or "")
    return None


def signature(bundle):
    """The entitlements a bundle was signed with, or None."""
    run = subprocess.run(["codesign", "-d", "--entitlements", "-", "--xml", str(bundle)], capture_output=True, check=False)
    try:
        return plistlib.loads(run.stdout) if run.returncode == 0 and run.stdout else None
    except (plistlib.InvalidFileException, ValueError):
        return None


def groups(entitlements):
    return set(entitlements.get("keychain-access-groups") or [])


def neutral(value, identifier, bundle_id):
    """Entitlements with the app's own identity taken out."""
    if isinstance(value, dict):
        return {key: neutral(one, identifier, bundle_id) for key, one in value.items()}
    if isinstance(value, list):
        return [neutral(one, identifier, bundle_id) for one in value]
    if isinstance(value, str):
        return value.replace(identifier, "TEAM.APP").replace(bundle_id, "APP")
    return value


def compare(own, other, old_id):
    """How yebisu's signature stands to the old app's. `other` is None without one."""
    facts = {"compared": False}
    if own is None:
        return {**facts, "why": "yebisu's signature could not be read"}
    identifier = own.get("application-identifier", "")
    facts["own_groups"] = "one" if identifier.endswith(f".{YEBISU}") and groups(own) == {identifier} else "others"
    if other is None:
        return {**facts, "why": "there is no signed bundle of the old app"}
    old = other.get("application-identifier", "")
    return {**facts, "compared": True,
            "identities_differ": bool(identifier) and bool(old) and identifier != old,
            "shared_groups": len(groups(own) & groups(other)),
            "same_but_identity": neutral(own, identifier, YEBISU) == neutral(other, old, old_id)}


def bundle_version(bundle):
    try:
        with (Path(bundle) / "Info.plist").open("rb") as file:
            info = plistlib.load(file)
        return str(info.get("CFBundleVersion") or ""), str(info.get("CFBundleShortVersionString") or "")
    except (OSError, plistlib.InvalidFileException, ValueError):
        return None


def pids_in(log):
    found = set()
    try:
        lines = Path(log).read_text(encoding="utf-8").splitlines()
    except OSError:
        return []
    for line in lines:
        try:
            found.add(int(json.loads(line)["pid"]))
        except (ValueError, KeyError, TypeError):
            continue
    return sorted(found)


def install(options):
    """Keeps the facts of the install that just ended."""
    target, out = Path(options.target), Path(options.out)
    old = read(target / OLD_APP) or {}
    after = read(options.after)
    other, why = None, None
    if old.get("bundle"):
        on_ipad = version_of(after, old["bundle_id"])
        if on_ipad is None or on_ipad != bundle_version(old["bundle"]):
            why = "the old app's bundle is of another version than the one on the iPad"
        else:
            other = signature(old["bundle"])
    facts = compare(signature(options.app), other, old.get("bundle_id", ""))
    if why:
        facts["why"] = why
    try:
        device = devicectl.resolve(read(options.devices) or {}, options.device)
    except devicectl.Unresolved:
        device = {}
    pid = devicectl.launched_pid(read(out / "launch.json") or {})
    kept = {
        "commit": options.commit,
        "main": options.main or "",
        "launched_pid": pid,
        "log_pids": pids_in(out / "yebisu.jsonl"),
        "product": {"type": device.get("product_type", ""), "name": device.get("marketing_name", "")},
        "apps": {"before": listed(read(options.before), old.get("bundle_id")),
                 "after": listed(after, old.get("bundle_id"))},
        "entitlements": facts,
    }
    target.mkdir(parents=True, exist_ok=True)
    (target / INSTALL).write_text(json.dumps(kept, indent=1) + "\n", encoding="utf-8")


def fingerprint(key):
    """What ssh-keygen prints for a public key file, without the comment."""
    run = subprocess.run(["ssh-keygen", "-lf", str(key)], capture_output=True, text=True, check=False)
    words = run.stdout.split()
    return words[1] if run.returncode == 0 and len(words) > 1 else None


def launches(session):
    found = []
    for line in (session / EVENTS).read_text(encoding="utf-8").splitlines():
        try:
            event = json.loads(line)
        except ValueError:
            continue
        if isinstance(event, dict) and event.get("k") == "launch":
            found.append(event.get("pid"))
    return found


def add_facts(collected, target, log, apps):
    """Puts mac.json beside each session. Only the one whose first process the
    install launched gets the install."""
    known = read(target / INSTALL)
    old = (read(target / OLD_APP) or {}).get("bundle_id")
    try:
        said = logged(Path(log).read_text(encoding="utf-8", errors="replace"), (known or {}).get("launched_pid")) if log else {}
    except OSError:
        said = {}
    for session in collected:
        facts = {"apps_now": listed(read(apps), old) if apps else None}
        first = launches(session)[:1]
        if known and first and first[0] == known.get("launched_pid"):
            facts["install"] = {**known, **said}
        if (session / OLD_KEY).is_file():
            facts["old_key"] = fingerprint(session / OLD_KEY)
        (session / MAC).write_text(json.dumps(facts, indent=1) + "\n", encoding="utf-8")


def parser():
    parsed = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parsed.add_subparsers(dest="command", required=True)
    one = commands.add_parser("collect")
    one.add_argument("copy", type=Path)
    one.add_argument("target", type=Path)
    one.add_argument("--log")
    one.add_argument("--apps")
    one = commands.add_parser("install")
    one.add_argument("target")
    for name in ("app", "out", "commit", "device"):
        one.add_argument(f"--{name}", required=True)
    for name in ("before", "after", "devices", "main"):
        one.add_argument(f"--{name}")
    one = commands.add_parser("old-app")
    one.add_argument("target", type=Path)
    one.add_argument("bundle_id")
    one.add_argument("bundle", nargs="?")
    one = commands.add_parser("mac")
    one.add_argument("target", type=Path)
    one.add_argument("--log", required=True)
    return parsed


def main(argv):
    try:
        options = parser().parse_args(argv)
    except SystemExit as stop:
        return 2 if stop.code else 0
    if options.command == "install":
        install(options)
        return 0
    if options.command == "old-app":
        options.target.mkdir(parents=True, exist_ok=True)
        named = {"bundle_id": options.bundle_id, "bundle": options.bundle or ""}
        (options.target / OLD_APP).write_text(json.dumps(named) + "\n", encoding="utf-8")
        return 0
    if options.command == "mac":
        folder = mac_runs.keep(options.target, options.log)
        if folder is None:
            print("error: the log has no run of just mac", file=sys.stderr)
            return 1
        print(folder)
        return 0
    copy, target = options.copy, options.target
    if not copy.is_dir():
        print("error: devicectl copied no directory", file=sys.stderr)
        return 1
    collected = collect(copy, target)
    if not collected:
        print("error: no device session is on the iPad yet", file=sys.stderr)
        return 1
    add_facts(collected, target, options.log, options.apps)
    for session in collected:
        print(describe(session))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
