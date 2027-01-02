#!/usr/bin/env python3
"""Build and run the UX lab (docs/ux-lab.md).

  lab.py build [--commit REV] [--fast]     build a lab; prints the program
      [--lab-from REV] [--jail]            for the sealed runs (sealed.py)
  lab.py run --lab DIR -- KEY=VALUE ...    run one lab process

A lab is built in its own tree, `target/ux-lab/<name>/tree`: a copy of the
working tree, or of any commit. A commit older than the lab gets the lab's
own files and its seams (`seams()`) from this checkout, so that commit 2c5fd08 and
a new design run through exactly the same laboratory. GPUI is the pinned
revision plus `gpui-lab.patch`, which only exposes what a frame drew.

With `--lab-from` the lab's files (`LAB_FILES`) come from that commit instead
of this checkout, and `--commit` gives only the product (`PRODUCT`): no other
file of it is there when the lab is built, and the compiler is the lab's. With
`--jail` the compiler, and with it the build scripts and macros of that commit,
runs in the room of jail.py: no network, no keys, no file but the sources and
the crates.
"""
import argparse
import contextlib
import fcntl
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib

import jail

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
# One place for every checkout of a machine: the dependencies are built once.
WORK = Path(os.environ.get('YEBISU_UX_WORK', ROOT / 'target' / 'ux-lab'))
APP = Path('crates/yebisu')
#: The laboratory, as paths of a commit. The configuration of Cargo is part of
#: it: that can name any program as compiler or linker.
LAB_FILES = ('scripts/ux-lab', str(APP / 'src/ux_lab'), str(APP / 'Cargo.toml'), 'Cargo.lock', '.cargo',
             'rust-toolchain.toml')
#: The product, all that a build with --lab-from takes of --commit. A file at
#: any other place could choose the compiler (`rust-toolchain`) or the words of
#: these (`.gitattributes`), and submission.py searches no other place. Its
#: sources take in the last three.
PRODUCT = ('crates', 'assets', 'Cargo.toml', 'Cargo.lock', 'LICENSE', 'NOTICE', 'scripts/ios/fixtures')
#: Its own tests of the product's insides. They run on this checkout, and an
#: older laboratory must not fail to build because the product changed them.
LAB_TESTS = ('cards', 'docked', 'facts', 'measured', 'once', 'pane_tests', 'switch', 'whole')
PIN = re.compile(r'^gpui-pre = \{ git = "([^"]+)", rev = "([0-9a-f]{40})" \}$', re.M)
# Test modules the lab does not need: without them the app builds in half the time.
TESTS = re.compile(r'#\[cfg\((test|all\(test, unix\))\)\]((?:\s*#\[[^\n]*\])*\s*mod (?:\w+_)?tests;)')
KEEP = ('/ux_lab/', '/shell/search.rs', '/shell/rename.rs',  # the lab uses their stand-ins
        '/src/forwards.rs', '/src/settings.rs', '/shell/key_band/mod.rs',  # their code names them
        '/shell/advance', '/shell/answer_pad',  # their tests need no peer
        '/core/ask', '/shell/attention', '/shell/sidebar/need.rs')  # run in the lab, which shapes them
PROFILE = '''
# The lab: dependencies fast, the app quick to build again; the debug
# selectors that name controls need debug assertions.
[profile.ux-lab]
inherits = "dev"
opt-level = {app}
debug = 0
incremental = true
debug-assertions = true

[profile.ux-lab.package."*"]
opt-level = 3
debug-assertions = true
'''


def run(*command, **options):
    return subprocess.run([str(part) for part in command], check=True, **options)


def sync(source, target, *options):
    target.mkdir(parents=True, exist_ok=True)
    run('rsync', '-a', '--delete', *options, f'{source}/', f'{target}/')


def files_of(commit, *paths):
    """The files of a commit, or of some paths of it: [(mode, object, path)]."""
    listed = subprocess.check_output(['git', 'ls-tree', '-r', '-z', '--full-tree', commit, '--', *paths], cwd=ROOT)
    entries = (entry.split('\t', 1) for entry in os.fsdecode(listed).split('\0') if entry)
    return [(*about.split(' ')[::2], path) for about, path in entries]


def export(commit, target, *paths):
    """A commit, or some paths of it, byte for byte. `git archive` would let a
    `.gitattributes` of the commit write other words into its files than those
    that `git diff` shows. A link becomes a file that says where it led."""
    files = [one for one in files_of(commit, *paths) if one[0] != '160000']
    with tempfile.TemporaryFile() as names:
        names.write(''.join(f'{name}\n' for _, name, _ in files).encode())
        names.seek(0)
        with subprocess.Popen(['git', 'cat-file', '--batch'], cwd=ROOT, stdin=names, stdout=subprocess.PIPE) as git:
            for mode, _, path in files:
                data = git.stdout.read(int(git.stdout.readline().split()[2]))
                git.stdout.read(1)
                if {'', '.', '..', '.git'} & set(path.split('/')):
                    sys.exit(f'{commit} has a file that leads out of it: {path!r}')
                file = Path(target, path)
                file.parent.mkdir(parents=True, exist_ok=True)
                with file.open('xb') as made:  # a commit that has a name twice ends here
                    made.write(data)
                file.chmod(0o755 if mode == '100755' else 0o644)


def commit_of(revision):
    return subprocess.check_output(['git', 'rev-parse', '--verify', '--end-of-options', f'{revision}^{{commit}}'],
                                   cwd=ROOT, text=True).strip()


def lab_of(revision):
    """The folder the lab's own files come from: this checkout, or a commit."""
    if revision is None:
        return ROOT
    target = WORK / 'labs' / commit_of(revision)
    if not target.exists():
        fresh = target.with_suffix('.partial')
        shutil.rmtree(fresh, ignore_errors=True)
        fresh.mkdir(parents=True)
        export(target.name, fresh, *LAB_FILES)
        fresh.rename(target)
    return target


def stamp_of(revision):
    """A short name for the laboratory of a commit, as far as it is built in:
    the same name, the same program."""
    built = [f'scripts/ux-lab/{name}' for name in ('gpui-lab.patch', 'virtual_clock.c', 'lab.py')]
    listed = subprocess.check_output(['git', 'ls-tree', commit_of(revision), *built, *LAB_FILES[1:]], cwd=ROOT)
    return hash_of(listed)[:8]


def gpui(url, revision, files):
    """The pinned GPUI with the lab's patch, made once per revision and patch."""
    patch = (files / 'scripts/ux-lab/gpui-lab.patch').read_bytes()
    stamp = f'{revision} {hash_of(patch)}'
    target = WORK / 'gpui-pre'
    if (target / '.lab').exists() and (target / '.lab').read_text() == stamp:
        return target
    cached = Path(os.environ.get('CARGO_HOME', Path.home() / '.cargo')) / 'git' / 'checkouts'
    found = [path for path in cached.glob(f'gpui-pre-*/{revision[:7]}') if (path / 'Cargo.toml').exists()]
    if not found:
        run('cargo', 'fetch', '--locked', cwd=ROOT)
        found = list(cached.glob(f'gpui-pre-*/{revision[:7]}'))
    if not found:
        sys.exit(f'gpui-pre {revision} is not in the Cargo cache ({url})')
    sync(found[0], target, '--exclude', '.git', '--exclude', 'target')
    run('patch', '-p1', '-s', '-i', files / 'scripts/ux-lab/gpui-lab.patch', cwd=target)
    (target / '.lab').write_text(stamp)
    return target


def hash_of(data):
    import hashlib
    return hashlib.sha256(data).hexdigest()


def replace(path, old, new):
    text = path.read_text()
    if old not in text:
        sys.exit(f'{path}: the lab seam does not fit: {old.strip().splitlines()[0]}')
    path.write_text(text.replace(old, new, 1))


def unmeasured(app):
    """A commit that does not have `crate::measure` yet gets a lab that does
    not ask for it; the cfg itself is never set, for Cargo would build all anew."""
    run = app / 'src/ux_lab/tasks/run.rs'
    if run.exists() and not (app / 'src/measure.rs').exists():
        run.write_text(run.read_text().replace('cfg(not(ux_lab_unmeasured))', 'cfg(any())')
                       .replace('cfg(ux_lab_unmeasured)', 'cfg(all())'))


def seams(tree, files=ROOT, tests=False):
    """Adds the lab of `files` to a commit, whether it has one or not, with its
    own `tests` only when they are asked for. By content: size and time of a
    file are what its commit says they are."""
    app = tree / APP
    if files != ROOT:
        sync(files / '.cargo', tree / '.cargo', '--checksum')
        shutil.copy(files / 'rust-toolchain.toml', tree / 'rust-toolchain.toml')
    if (app / 'src/ux_lab').exists():
        # A commit with a lab of its own gets this one's files as well: two
        # commits are only comparable when the same tasks and people meet them.
        sync(files / APP / 'src/ux_lab', app / 'src/ux_lab', '--checksum')
        unmeasured(app)
        if files != ROOT or not tests:
            module = app / 'src/ux_lab/mod.rs'
            text = module.read_text()
            for name in LAB_TESTS:
                text = text.replace(f'#[cfg(not(ux_lab_plain))]\nmod {name};', f'#[cfg(any())]\nmod {name};')
            module.write_text(text)
        return
    sync(files / APP / 'src/ux_lab', app / 'src/ux_lab')
    if not (app / 'src/shell/design.rs').exists():
        module = app / 'src/ux_lab/mod.rs'
        module.write_text(module.read_text().replace('#[cfg(not(ux_lab_plain))]', '#[cfg(any())]'))
    unmeasured(app)
    main = app / 'src/main.rs'
    main.write_text(main.read_text() + '\n#[cfg(all(test, ux_lab))]\nmod ux_lab;\n')
    ours = (files / APP / 'Cargo.toml').read_text()
    block = re.search(r"\[target\.'cfg\(ux_lab\)'\.dev-dependencies\]\n(?:.+\n)+", ours).group(0)
    manifest = app / 'Cargo.toml'
    manifest.write_text(manifest.read_text() + '\n' + block)
    shutil.copy(files / 'Cargo.lock', tree / 'Cargo.lock')
    replace(app / 'src/core_view.rs', '    #[cfg(not(target_os = "ios"))]\n    {\n        Err(',
            '    #[cfg(all(test, ux_lab))]\n    if let Some(backend) = crate::ux_lab::dial(host) {\n'
            '        return backend;\n    }\n    #[cfg(not(target_os = "ios"))]\n    {\n        Err(')
    # The iPad keeps the open space and tab in a folder; so does each lab run.
    replace(app / 'src/core_view.rs', '        #[cfg(not(target_os = "ios"))]\n        let root = None;\n',
            '        let root = crate::ux_lab::root();\n')
    # Only the cost of a run: what the worker composed there without an upload
    # was thrown away. Every later commit has it as product code.
    if 'fn waiting(&self)' not in (app / 'src/core/paste.rs').read_text():
        replace(app / 'src/core/paste.rs', 'impl Uploads {\n',
                'impl Uploads {\n    pub fn waiting(&self) -> bool {\n        !self.pending.is_empty()\n    }\n')
        replace(app / 'src/core/worker.rs',
                '        if let Some(saved) = active_layout(&workspace) {\n            let current = screen::publish(',
                '        if uploads.waiting()\n            && let Some(saved) = active_layout(&workspace)\n        {\n'
                '            let current = screen::publish(')
    for name, kind in (('status.rs', 'Status'), ('herdr_doc_sync.rs', 'Doc')):
        replace(app / 'src/core' / name, f'            #[cfg(test)]\n            source: {kind}Source::Off,',
                f'            #[cfg(test)]\n            source: if cfg!(ux_lab) {{ {kind}Source::Core }}'
                f' else {{ {kind}Source::Off }},')


def prepare(name, commit, app_level, tests=False, files=ROOT):
    base = WORK / name
    tree = base / 'tree'
    if not (base / 'build').exists():
        # Start from another lab's dependencies; Cargo checks what still fits.
        for other in sorted(WORK.glob('*/build')):
            run('cp', '-a', other, base / 'build')
            break
    fresh = base / 'export'
    shutil.rmtree(fresh, ignore_errors=True)
    fresh.mkdir(parents=True)
    if commit is None:
        sync(ROOT, fresh, '--exclude', '/target', '--exclude', '/.git')
    else:
        export(commit, fresh, *(() if files == ROOT else PRODUCT))
        seams(fresh, files, tests)
    for path in (fresh / APP / 'src').rglob('*.rs'):
        if not tests and not any(kept in str(path) for kept in KEEP):
            text = path.read_text()
            slim = TESTS.sub(r'#[cfg(all(test, not(ux_lab)))]\2', text)
            if slim != text:
                path.write_text(slim)
    # Unchanged files keep their times, so Cargo builds only what changed.
    run('rsync', '-a', '--delete', '--checksum', '--no-times', '--exclude', '/Cargo.toml', f'{fresh}/', f'{tree}/')
    manifest = tree / 'Cargo.toml'
    text = (fresh / 'Cargo.toml').read_text()
    pinned = PIN.search(text)
    if not pinned:
        sys.exit('Cargo.toml no longer pins gpui-pre as the lab expects')
    patched = PIN.sub(f'gpui-pre = {{ path = "{gpui(*pinned.groups(), files)}" }}', text)
    patched += PROFILE.format(app=app_level)
    if not manifest.exists() or manifest.read_text() != patched:
        manifest.write_text(patched)
    return base, tree


@contextlib.contextmanager
def slot():
    """At most `YEBISU_UX_BUILDS` (2) builds of this machine run at once."""
    count = int(os.environ.get('YEBISU_UX_BUILDS', '2'))
    files = [(WORK / f'.slot{index}').open('w') for index in range(count)]
    while True:
        for file in files:
            try:
                fcntl.flock(file, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                continue
            yield
            for one in files:
                one.close()
            return
        time.sleep(0.5)


def jailed(command, base, tree, variables):
    """The command line for the compiler in the room of jail.py. It may write
    to its build folder and the lock file alone (GPUI is a folder here, and
    Cargo notes that), reads the crates that this machine has, and can fetch none."""
    (base / 'build').mkdir(exist_ok=True)
    mine = [base / 'build', tree / 'Cargo.lock']
    run('chown', '-R', '-h', '-P', f'{jail.USER}:{jail.USER}', *mine)
    cargo = Path(os.environ.get('CARGO_HOME', Path.home() / '.cargo'))
    rustup = Path(os.environ.get('RUSTUP_HOME', Path.home() / '.rustup'))
    room = base / 'room'
    room.mkdir(exist_ok=True)
    variables = {**variables, 'PATH': f'{cargo}/bin:/usr/bin:/bin', 'HOME': '/tmp', 'CARGO_HOME': cargo,
                 'RUSTUP_HOME': rustup, 'CARGO_NET_OFFLINE': 'true'}
    return jail.command(command, variables, room, write=mine, cwd=tree, read=[
        tree, WORK / 'gpui-pre', rustup, *(cargo / part for part in ('bin', 'registry', 'git'))])


def build(arguments):
    if arguments.lab_from and not arguments.commit:
        sys.exit('--lab-from needs --commit: the working tree is its own laboratory')
    commit = arguments.commit and commit_of(arguments.commit)
    files = lab_of(arguments.lab_from)
    name = arguments.name or ('work' if commit is None else commit[:12])
    (WORK / name).mkdir(parents=True, exist_ok=True)
    base, tree = prepare(name, commit, 2 if arguments.fast else 0, arguments.tests, files)
    ours = {'RUSTFLAGS': '--cfg ux_lab', 'CARGO_TARGET_DIR': str(base / 'build')}
    if arguments.lab_from:  # goes before every file that names a compiler
        ours['RUSTUP_TOOLCHAIN'] = tomllib.loads((files / 'rust-toolchain.toml').read_text())['toolchain']['channel']
    # With `--bin`, a check would also take the program without its tests.
    action = ['check', '--tests'] if arguments.check else ['test', '--no-run', '--bin', 'yebisu']
    command = ['cargo', *action, '-p', 'yebisu', '--profile', 'ux-lab']
    if arguments.jail:
        command = jailed(command, base, tree, ours)
    with slot():
        result = subprocess.run(['python3', str(ROOT / 'scripts/guarded.py'), *map(str, command)], cwd=tree,
                                env=dict(os.environ, **ours), stdin=subprocess.DEVNULL,
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    if arguments.check:
        errors = re.findall(r'^(?:error|warning).*?(?=^(?:error|warning)|\Z)', result.stdout, re.M | re.S)
        print(''.join(errors) or 'no errors')
        sys.exit(result.returncode)
    found = re.findall(r'Executable .*\((\S*/deps/yebisu-[0-9a-f]+)\)', result.stdout)
    if result.returncode or not found:
        sys.exit(result.stdout[-12000:])
    made = Path(tree / found[-1])
    if made.is_symlink() or not made.resolve().is_relative_to((base / 'build').resolve()):
        sys.exit(f'the compiler names a program that it did not make: {made}')
    clock = base / 'virtual_clock.so'
    run('cc', '-O2', '-shared', '-fPIC', '-o', clock, files / 'scripts/ux-lab/virtual_clock.c', '-ldl', '-pthread')
    program = base / 'lab'
    program.unlink(missing_ok=True)
    os.link(made, program)
    print(program)


def invocation(lab, variables, test):
    """A lab process as a command line and its variables, but PATH and HOME."""
    return ([str(lab / 'lab'), test, '--exact', '--ignored', '--nocapture', '--test-threads=1'],
            {'LD_PRELOAD': str(lab / 'virtual_clock.so'), 'TZ': 'Asia/Tokyo', 'LANG': 'C.UTF-8', **variables})


def start(lab, variables, test='ux_lab::tests::lab', **options):
    """One lab process: the program under the virtual clock, nothing inherited
    that could change what it draws."""
    command, ours = invocation(lab, variables, test)
    environment = {key: os.environ[key] for key in ('PATH', 'HOME') if key in os.environ}
    return subprocess.Popen(command, env={**environment, **ours}, cwd=str(lab), **options)


def start_jailed(lab, variables, room, test='ux_lab::tests::lab', **options):
    """The same process in the room of jail.py: it sees the program, the
    clock, the fonts and what is handed to it, and nothing else."""
    command, ours = invocation(lab, variables, test)
    # The path the fonts are compiled in with goes through the app's folder.
    read = [lab / 'lab', lab / 'virtual_clock.so', lab / 'tree/assets/fonts', lab / 'tree' / APP / 'Cargo.toml']
    return jail.start(command, {'PATH': '/usr/bin:/bin', 'HOME': '/tmp', **ours}, room, read=read, **options)


def run_one(arguments):
    variables = dict(pair.split('=', 1) for pair in arguments.variables)
    sys.exit(start(Path(arguments.lab).resolve(), variables).wait())


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(required=True)
    command = commands.add_parser('build')
    command.add_argument('--commit')
    command.add_argument('--name', help='the folder under target/ux-lab')
    command.add_argument('--fast', action='store_true', help='optimise the app too, for long runs')
    command.add_argument('--check', action='store_true', help='type-check only')
    command.add_argument('--tests', action='store_true', help="keep all of the app's own tests, to run them")
    command.add_argument('--lab-from', metavar='REV', help='the laboratory of this commit; --commit gives the product')
    command.add_argument('--jail', action='store_true', help='compile without network, keys and other files; needs root')
    command.set_defaults(run=build)
    command = commands.add_parser('run')
    command.add_argument('--lab', required=True)
    command.add_argument('variables', nargs='*')
    command.set_defaults(run=run_one)
    arguments = parser.parse_args()
    arguments.run(arguments)


if __name__ == '__main__':
    main()
