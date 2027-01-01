"""What `just mac` and `just mac-register` did on the owner's Mac, from what they
printed into target/disk.log, and the four things only the owner saw: the dialogs
of macOS. Standard library only; device_session.py calls it.

What is kept are answers and counts. The number of the Mac, the path of its
profile and the names of other apps are read here and never written.
"""
import json
from pathlib import Path
import subprocess
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
import mac  # noqa: E402

YEBISU = "com.shin1ohno.yebisu"
ROOT = Path(__file__).resolve().parents[2]
# What macOS answers an app that may not control another one.
NOT_ALLOWED = "(-1743)"
# The owner reads these, so they are in his language. Each answer is yes, no or none.
QUESTIONS = {
    "asked_first": "初めて just mac が以前の yebisu を移したとき、「Finderを制御」の許可を求める画面が出ましたか",
    "asked_again": "2回目からの just mac でも、「Finderを制御」の許可を求める画面が出ましたか",
    "authenticated": "以前の yebisu を移すたびに、Touch ID かパスワードを求められましたか",
    "did_more": "その認証のほかに、起動までに自分で何か操作しましたか",
}


def blocks(text):
    """(command, output, exit status) of each guarded command. The status is None
    when another command wrote in between, for then nobody can say whose line is whose."""
    found, ended = [], True
    for line in text.splitlines():
        if line.startswith("COMMAND "):
            found.append([line, [], None])
            ended = False
        elif line.startswith("EXIT ") and found:
            # A second end: the command before this one was still running.
            found[-1][2] = None if ended else int(line.split()[1])
            ended = True
        elif found and not ended:
            found[-1][1].append(line)
    return found


def run_of(command, output, status):
    """One run of mac.sh in answers."""
    def has(begins, ends=""):
        return sum(line.startswith(begins) and line.endswith(ends) for line in output)

    failed = next((line.split("at step ", 1)[1].split(":", 1)[0] for line in output
                   if line.startswith("error: just mac failed at step ")), None)
    moved = has("Moving ", "to the Trash; macOS asks you to authenticate")
    left = has("error: just mac failed at step install: Finder did not move ")
    still = any("is still installed after Finder reported success" in line for line in output)
    return {
        "register": "'--register-only'" in command,
        "exit": status,
        "failed_at": failed,
        "signed": bool(has(f"Bundled and signed {YEBISU} ")),
        "moved": moved - left - still,
        "not_moved": left,
        "still_there": still,
        "not_allowed": any(NOT_ALLOWED in line for line in output),
        "installed": bool(has(f"Installed {YEBISU} as ")),
    }


def lists_this_mac(output):
    """Whether the profile that a registration printed lists this Mac. None when
    the profile is not there any more."""
    using = "Using this Mac (Provisioning UDID "
    number = next((line[len(using):].rstrip(")") for line in output if line.startswith(using)), None)
    path = next((line.split(" ", 1)[1] for line in reversed(output) if line.startswith("profile: ")), None)
    if not number or not path or not Path(path).is_file():
        return None
    try:
        return mac.lists_device(mac.profile.decode(path), number) is None
    except (mac.profile.ProfileError, OSError):
        return None


def runs(text):
    """Each run of mac.sh in the log, oldest first."""
    found = []
    for command, output, status in blocks(text):
        if "'scripts/ios/mac.sh'" not in command:
            continue
        one = run_of(command, output, status)
        if one["register"]:
            one["lists_this_mac"] = lists_this_mac(output)
        found.append(one)
    return found


def in_the_trash():
    """How many things of yebisu's name Finder has in the Trash, or None."""
    script = 'tell application "Finder" to count (every item of trash whose name starts with "yebisu")'
    try:
        run = subprocess.run(["osascript", "-e", script], capture_output=True, text=True, check=False, timeout=60)
    except (OSError, subprocess.TimeoutExpired):
        return None
    said = run.stdout.strip()
    return int(said) if run.returncode == 0 and said.isdigit() else None


def ask(question, answer=input):
    """True, False, or None for anything else: nobody has to remember."""
    try:
        said = answer(f"{question} (y/n、覚えていなければ Enter): ").strip().lower()
    except EOFError:
        return None
    return {"y": True, "yes": True, "n": False, "no": False}.get(said)


def build():
    """The commit that is checked out and this Mac, as a session's results name them."""
    def said(*command):
        try:
            run = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, check=False)
        except OSError:
            return ""
        return run.stdout.strip() if run.returncode == 0 else ""

    dirty = "-dirty" if said("git", "status", "--porcelain", "--untracked-files=no") else ""
    return {"environment": "mac", "commit": said("git", "rev-parse", "HEAD") + dirty,
            "model": said("sysctl", "-n", "hw.model"), "os": said("sysctl", "-n", "kern.osproductversion")}


def keep(target, log, answer=input, now=None):
    """Writes a directory as a session has it, for ingest.py. Returns it, or None
    when the log has no run of `just mac`."""
    try:
        found = runs(Path(log).read_text(encoding="utf-8", errors="replace"))
    except OSError:
        found = []
    if not found:
        return None
    answers = {name: ask(question, answer) for name, question in QUESTIONS.items()}
    start = time.strftime("%Y%m%dT%H%M%SZ", time.gmtime(now))
    folder = Path(target) / start
    folder.mkdir(parents=True, exist_ok=True)
    results = {"build": build(), "session": start, "catalog": "", "finished": True, "items": [], "claims": []}
    facts = {"runs": found, "trash": in_the_trash(), "answers": answers}
    for name, value in (("results.json", results), ("mac.json", facts)):
        (folder / name).write_text(json.dumps(value, indent=1) + "\n", encoding="utf-8")
    return folder
