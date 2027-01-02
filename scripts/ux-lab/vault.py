"""The private folder of the sealed runs (docs/ux-lab.md, "Sealed runs").

    set.json        what the set is: the trusted lab, the settings, the secret
    setups/*.json   the situations, one file each
    baseline.jsonl  what 2c5fd08 did in them
    situations.py   the private file they were made with
    log.jsonl       one line for the set and one for each run, chained
    runs/N/         what run N recorded; never shown
    recordings/     the owner's recordings that were held back, if any

`commitment` covers everything that decides a result, with the secret mixed
in: it can be published when the set is made, and tells nobody anything. Each
line of the log holds the hash of the line before it, so whoever was given
the hash of one answer can tell whether a later log still contains it.
"""
import contextlib
import datetime
import fcntl
import hashlib
import hmac
import io
import json
import os
from pathlib import Path
import secrets
import subprocess
import tarfile

#: Runs a set allows, whatever became of them.
MOST = 5
MAGIC = b'yebisu sealed set 1\n'
FIRST = '0' * 64


class Refused(Exception):
    """The program does not do this; the text says why."""


def canonical(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(',', ':'))


def digest(value):
    return hashlib.sha256(canonical(value).encode()).hexdigest()


def now():
    return datetime.datetime.now(datetime.timezone.utc).strftime('%Y-%m-%dT%H:%M:%SZ')


def outside_repositories(path):
    """The absolute path, if no repository can pick it up by accident."""
    path = Path(path).resolve()
    for folder in (path, *path.parents):
        if (folder / '.git').exists():
            raise Refused(f'{path} is inside the repository {folder}: a private file must not be')
    return path


def write(path, text):
    """All of it or nothing, and on the disk before the next step."""
    partial = path.with_name(path.name + '.partial')
    with partial.open('w', encoding='utf-8') as file:
        file.write(text)
        file.flush()
        os.fsync(file.fileno())
    partial.replace(path)


def lines(path):
    return [json.loads(line) for line in path.read_text(encoding='utf-8').splitlines()] if path.exists() else []


class Vault:
    def __init__(self, folder):
        self.folder = Path(folder).resolve()
        self.log = self.folder / 'log.jsonl'

    # ---- the set

    @classmethod
    def create(cls, folder, value, setups, baseline, source, before=None):
        """Writes a new set. `before` is the vault whose runs still count."""
        vault = cls(folder)
        if vault.folder.exists() and any(vault.folder.iterdir()):
            raise Refused(f'{vault.folder} is not empty')
        vault.folder.mkdir(mode=0o700, parents=True, exist_ok=True)
        vault.folder.chmod(0o700)
        (vault.folder / 'setups').mkdir()
        (vault.folder / 'recordings').mkdir()
        for name, setup in setups.items():
            write(vault.folder / 'setups' / name, canonical(setup))
        write(vault.folder / 'baseline.jsonl', ''.join(canonical(record) + '\n' for record in baseline))
        write(vault.folder / 'situations.py', source)
        write(vault.folder / 'set.json', json.dumps(value, ensure_ascii=False, indent=1) + '\n')
        if before:
            write(vault.log, before.log.read_text(encoding='utf-8'))
        vault.append({'kind': 'set', 'commitment': vault.commitment(), 'lab': value['lab'],
                      'throwaway': value['throwaway'], 'situations': len(value['kinds']), 'setups': len(setups),
                      'runs_each': len(value['settings'])})
        if before:
            before.append({'kind': 'moved', 'commitment': vault.commitment()})
        return vault

    @property
    def value(self):
        return json.loads((self.folder / 'set.json').read_text(encoding='utf-8'))

    def commitment(self):
        files = [self.folder / 'set.json', self.folder / 'baseline.jsonl', *sorted((self.folder / 'setups').iterdir())]
        told = {str(path.relative_to(self.folder)): hashlib.sha256(path.read_bytes()).hexdigest() for path in files}
        return hmac.new(self.value['secret'].encode(), canonical(told).encode(), 'sha256').hexdigest()

    def check(self):
        """The log is whole, and the set is the one its last `set` line names."""
        if not (self.folder / 'set.json').exists():
            raise Refused(f'{self.folder} holds no sealed set')
        entries = self.entries()
        if entries and entries[-1]['kind'] == 'moved':
            raise Refused('the log of this set goes on in another set, made with --continues')
        made = [entry for entry in entries if entry['kind'] == 'set']
        if not made or made[-1]['commitment'] != self.commitment():
            raise Refused('the set is not the one that was made: a file of it was changed')
        return entries

    @contextlib.contextmanager
    def held(self):
        """One command at a time works on a set."""
        with (self.folder / '.lock').open('w') as file:
            try:
                fcntl.flock(file, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                raise Refused('another command works on this set') from None
            yield

    # ---- the log

    def entries(self):
        """Every line of the log, if the chain holds."""
        found, before = lines(self.log), FIRST
        for number, entry in enumerate(found):
            body = {name: value for name, value in entry.items() if name != 'hash'}
            if entry.get('before') != before or entry.get('number') != number or entry.get('hash') != digest(body):
                raise Refused(f'the log was changed: line {number + 1} does not follow from the one before')
            before = entry['hash']
        return found

    def append(self, entry):
        entries = self.entries()
        entry = {'number': len(entries), 'time': now(), 'before': entries[-1]['hash'] if entries else FIRST, **entry}
        entry['hash'] = digest(entry)
        write(self.log, ''.join(canonical(one) + '\n' for one in (*entries, entry)))
        return entry

    @staticmethod
    def count(entries):
        """The runs that were used up."""
        return sum(entry['kind'] == 'run' for entry in entries)

    def begin(self, entries, commit, design):
        """The folder of a new run. It counts from its first record on."""
        folder = self.folder / 'runs' / str(self.count(entries) + 1)
        folder.mkdir(parents=True)
        write(folder / 'run.json', canonical({'commit': commit, 'design': design, 'begun': now()}))
        return folder

    def settle(self):
        """Ends runs that were cut off: one with a record counts, without
        totals; one without never took place. Returns the log."""
        entries = self.entries()
        for folder in sorted((self.folder / 'runs').glob('*'), key=lambda path: int(path.name)):
            if int(folder.name) <= self.count(entries):
                continue
            records = folder / 'records.jsonl'
            if records.exists() and records.stat().st_size:
                begun = json.loads((folder / 'run.json').read_text(encoding='utf-8'))
                self.append({'kind': 'run', 'commit': begun['commit'], 'design': begun['design'], 'totals': None})
                entries = self.entries()
            else:
                for path in folder.iterdir():
                    path.unlink()
                folder.rmdir()
        return entries


# ---- the sealed copy

def new_key(path):
    path = Path(path)
    with os.fdopen(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), 'w') as file:
        file.write(secrets.token_hex(32) + '\n')


def _keys(path):
    """One key to hide and one to tell a changed copy, from the key kept elsewhere."""
    text = Path(path).read_text(encoding='ascii').strip()
    if len(text) != 64 or any(c not in '0123456789abcdef' for c in text):
        raise Refused(f'{path} is not a key: 64 hexadecimal digits')
    return [hmac.new(bytes.fromhex(text), use, 'sha256').hexdigest() for use in (b'hide', b'tell')]


def _cipher(data, key, *way):
    """AES-256 by openssl. The key goes through a pipe: arguments are public."""
    read, write_end = os.pipe()
    try:
        os.write(write_end, key.encode() + b'\n')
        os.close(write_end)
        done = subprocess.run(['openssl', 'enc', *way, '-aes-256-cbc', '-pbkdf2', '-pass', f'fd:{read}'], input=data,
                              capture_output=True, pass_fds=[read], env={'PATH': os.environ.get('PATH', '/usr/bin')})
    finally:
        os.close(read)
    if done.returncode:
        raise Refused('openssl: ' + done.stderr.decode('utf-8', 'replace').strip()[:300])
    return done.stdout


def seal(folder, target, key):
    """Writes the whole folder as one file that only the key opens."""
    folder, target = Path(folder).resolve(), Path(target)
    hide, tell = _keys(key)
    packed = io.BytesIO()
    with tarfile.open(fileobj=packed, mode='w:gz') as archive:
        archive.add(folder, arcname='.', filter=lambda entry: None if entry.name.endswith(('.lock', '.partial')) else entry)
    hidden = _cipher(packed.getvalue(), hide, '-e', '-salt')
    proof = hmac.new(tell.encode(), MAGIC + hidden, 'sha256').digest()
    partial = target.with_name(target.name + '.partial')
    partial.write_bytes(MAGIC + proof + hidden)
    partial.replace(target)


def unseal(source, folder, key):
    """The folder back from the file, if the file is as it was sealed."""
    folder = Path(folder).resolve()
    if folder.exists() and any(folder.iterdir()):
        raise Refused(f'{folder} is not empty')
    hide, tell = _keys(key)
    data = Path(source).read_bytes()
    proof, hidden = data[len(MAGIC):len(MAGIC) + 32], data[len(MAGIC) + 32:]
    wanted = hmac.new(tell.encode(), MAGIC + hidden, 'sha256').digest()
    if not data.startswith(MAGIC) or not hmac.compare_digest(proof, wanted):
        raise Refused('this is not a sealed set of this key, or it was changed')
    folder.mkdir(mode=0o700, parents=True, exist_ok=True)
    folder.chmod(0o700)
    with tarfile.open(fileobj=io.BytesIO(_cipher(hidden, hide, '-d')), mode='r:gz') as archive:
        archive.extractall(folder, filter='data')
    return Vault(folder)
