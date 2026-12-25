"""The examiner's own directory: samples, questions, answers and results.

Whoever is being examined must neither find it nor read it. No message names
it, no program is started with a path inside it, and what is in it is sealed
with words that only the owner knows: a program of the same account can list
the files that `watch` has open.
"""

import base64
import datetime
import fcntl
import json
import os
import secrets
import stat
import threading
from pathlib import Path

from . import examiner
from .say import Refusal
from .sealing import ROUNDS, Broken, Plain, Sealer

VARIABLE = "YEBISU_SEAL_HOME"


def clean_environment():
    """The environment for every program the examiner starts."""
    return {name: value for name, value in os.environ.items() if name != VARIABLE}


class Home:
    def __init__(self, path, words=None, rounds=ROUNDS):
        """`words` open what is sealed. Without them everything is plain,
        which is only for generated recordings."""
        if not path:
            raise Refusal("no_home")
        self.path = Path(os.path.abspath(os.path.expanduser(path)))
        try:
            self.path.mkdir(mode=0o700, parents=True, exist_ok=True)
            info = os.lstat(self.path)
        except OSError as error:
            raise Refusal("bad_home") from error
        if not stat.S_ISDIR(info.st_mode) or info.st_uid != os.getuid() or stat.S_IMODE(info.st_mode) & 0o077:
            raise Refusal("bad_home")
        self._lock = threading.Lock()
        self._locks, self._begun, self._damaged = {}, set(), {}
        self.sealer = Plain()
        if words:
            self._unlock(words, rounds)

    def _unlock(self, words, rounds):
        """The key comes from the words; a file says which words are right."""
        path = self.path / "key.json"
        try:
            known = json.loads(path.read_bytes())
        except FileNotFoundError:
            if any(self.path.iterdir()):
                raise Refusal("not_sealed") from None
            known = {"salt": secrets.token_hex(16), "rounds": rounds}
            sealer = Sealer(words, bytes.fromhex(known["salt"]), known["rounds"])
            known["check"] = sealer.seal("check", b"yebisu-seal").hex()
            with os.fdopen(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w", encoding="ascii") as out:
                json.dump(known, out)
            self.sealer = sealer
            return
        try:
            self.sealer = Sealer(words, bytes.fromhex(known["salt"]), int(known["rounds"]))
            self.sealer.open("check", bytes.fromhex(known["check"]))
        except (Broken, KeyError, TypeError, ValueError) as error:
            raise Refusal("wrong_words") from error

    @property
    def sealed(self):
        return not isinstance(self.sealer, Plain)

    def file(self, name):
        path = self.path / name
        path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        return path

    def open(self, name, flags):
        return os.open(self.file(name), flags | os.O_CLOEXEC | os.O_NOFOLLOW, 0o600)

    def append(self, name, row):
        line = json.dumps(row, ensure_ascii=False, separators=(",", ":")).encode()
        if self.sealed:
            line = base64.b64encode(self.sealer.seal(name, line))
        with self._lock:
            handle = self.open(name, os.O_RDWR | os.O_APPEND | os.O_CREAT)
            try:
                size = os.fstat(handle).st_size if name not in self._begun else 0
                self._begun.add(name)
                # After a crash the last line has no end; ours is not to join it.
                torn = size and os.pread(handle, 1, size - 1) != b"\n"
                os.write(handle, b"\n" * bool(torn) + line + b"\n")
            finally:
                os.close(handle)

    def rows(self, name):
        """The rows of a log. A line that does not read is passed over and
        counted: a crash leaves one, and so does whoever changes the file."""
        bad = 0
        try:
            with open(self.path / name, "rb") as lines:
                for line in lines:
                    try:
                        if self.sealed:
                            line = self.sealer.open(name, base64.b64decode(line, validate=False))
                        row = json.loads(line)
                    except (Broken, ValueError):
                        bad += bool(line.strip())
                        continue
                    yield row
        except FileNotFoundError:
            return
        self._damaged[name] = bad

    def damaged(self):
        """Lines that could not be read, in the files read so far."""
        return sum(self._damaged.values())

    def put(self, name, value):
        path = self.file(name)
        fresh = path.with_name(path.name + ".new")
        with self._lock:
            handle = os.open(fresh, os.O_WRONLY | os.O_CREAT | os.O_TRUNC | os.O_CLOEXEC, 0o600)
            with os.fdopen(handle, "wb") as out:
                out.write(self.sealer.seal(name, json.dumps(value, ensure_ascii=False).encode()))
                out.flush()
                os.fsync(out.fileno())
            os.replace(fresh, path)

    def get(self, name, default=None):
        try:
            return json.loads(self.sealer.open(name, (self.path / name).read_bytes()))
        except (Broken, FileNotFoundError, ValueError):
            return default

    def only_one(self, name):
        """Two watchers in one home would count everything twice."""
        if name in self._locks:
            return
        handle = self.open(name + ".lock", os.O_RDWR | os.O_CREAT)
        try:
            fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError as error:
            os.close(handle)
            raise Refusal("busy") from error
        self._locks[name] = handle

    def salt(self):
        """Makes the random choices reproducible for us and for nobody else."""
        salt = self.get("salt.json")
        if not salt:
            salt = secrets.token_hex(32)
            self.put("salt.json", salt)
        return salt

    # Generated recordings: marked once, for good.

    def mark_generated(self):
        if not self.get("generated.json"):
            if any((self.path / "watch").glob("*")) or any((self.path / "results").glob("*")):
                raise Refusal("mark_too_late")
            self.put("generated.json", True)

    def generated(self):
        return bool(self.get("generated.json"))

    # A period is the time in which one build of the recorder was watched by
    # one build of the examiner. Nothing older enters a score, so a fix always
    # needs new recordings, and a changed rule cannot judge old ones.

    def period(self, build, now):
        """The current period, a new one when either program changed. `build`
        is None while the recorder is not running: then nobody knows."""
        rows, own = list(self.rows("periods.jsonl")), examiner.digest()
        if not rows and build is None:
            raise Refusal("not_running")
        build = rows[-1]["build"] if build is None else build
        if not rows or rows[-1]["build"] != build or rows[-1].get("examiner") != own:
            row = {"n": len(rows) + 1, "build": build, "examiner": own, "from": now}
            self.append("periods.jsonl", row)
            return row
        return rows[-1]

    def periods(self):
        return list(self.rows("periods.jsonl"))


def night_bounds(key, start, end):
    """The moments of the night that began on the local date `key`."""
    day = datetime.date.fromisoformat(key)
    first = datetime.datetime.combine(day, datetime.time.fromisoformat(start))
    last = datetime.datetime.combine(day, datetime.time.fromisoformat(end))
    if last <= first:
        last += datetime.timedelta(days=1)
    return int(first.timestamp() * 1000), int(last.timestamp() * 1000)


def day_of(at_ms):
    """Days run from noon to noon, so that a night is in one piece."""
    moment = datetime.datetime.fromtimestamp(at_ms / 1000) - datetime.timedelta(hours=12)
    return moment.date().isoformat()


def day_end(key):
    day = datetime.datetime.combine(datetime.date.fromisoformat(key), datetime.time(12))
    return int((day + datetime.timedelta(days=1)).timestamp() * 1000)
