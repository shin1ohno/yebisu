#!/usr/bin/env python3
"""Build and run the UX lab (docs/ux-lab.md).

  lab.py build [--commit REV] [--fast]     build a lab; prints the program
  lab.py run --lab DIR -- KEY=VALUE ...    run one lab process

A lab is built in its own tree, `target/ux-lab/<name>/tree`: a copy of the
working tree, or of any commit. A commit older than the lab gets the lab's
own files and its seams (`seams()`) from this checkout, so that commit 2c5fd08 and
a new design run through exactly the same laboratory. GPUI is the pinned
revision plus `gpui-lab.patch`, which only exposes what a frame drew.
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
import time

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
# One place for every checkout of a machine: the dependencies are built once.
WORK = Path(os.environ.get('YEBISU_UX_WORK', ROOT / 'target' / 'ux-lab'))
APP = Path('crates/yebisu')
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


def gpui(url, revision):
    """The pinned GPUI with the lab's patch, made once per revision and patch."""
    patch = (HERE / 'gpui-lab.patch').read_bytes()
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
    run('patch', '-p1', '-s', '-i', HERE / 'gpui-lab.patch', cwd=target)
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


def seams(tree):
    """Adds the lab to a commit that does not have it yet."""
    app = tree / APP
    if (app / 'src/ux_lab').exists():
        # A commit with a lab of its own gets this one's files as well: two
        # commits are only comparable when the same tasks and people meet them.
        sync(ROOT / APP / 'src/ux_lab', app / 'src/ux_lab')
        return
    sync(ROOT / APP / 'src/ux_lab', app / 'src/ux_lab')
    if not (app / 'src/shell/design.rs').exists():
        module = app / 'src/ux_lab/mod.rs'
        module.write_text(module.read_text().replace('#[cfg(not(ux_lab_plain))]', '#[cfg(any())]'))
    main = app / 'src/main.rs'
    main.write_text(main.read_text() + '\n#[cfg(all(test, ux_lab))]\nmod ux_lab;\n')
    ours = (ROOT / APP / 'Cargo.toml').read_text()
    block = re.search(r"\[target\.'cfg\(ux_lab\)'\.dev-dependencies\]\n(?:.+\n)+", ours).group(0)
    manifest = app / 'Cargo.toml'
    manifest.write_text(manifest.read_text() + '\n' + block)
    shutil.copy(ROOT / 'Cargo.lock', tree / 'Cargo.lock')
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


def prepare(name, commit, app_level, tests=False):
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
        archive = subprocess.Popen(['git', 'archive', commit], cwd=ROOT, stdout=subprocess.PIPE)
        run('tar', '-x', '-C', fresh, stdin=archive.stdout)
        if archive.wait():
            sys.exit(f'no such commit: {commit}')
        seams(fresh)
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
    patched = PIN.sub(f'gpui-pre = {{ path = "{gpui(*pinned.groups())}" }}', text)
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
            return
        time.sleep(0.5)


def build(arguments):
    commit = arguments.commit and subprocess.check_output(
        ['git', 'rev-parse', '--verify', f'{arguments.commit}^{{commit}}'], cwd=ROOT, text=True).strip()
    name = arguments.name or ('work' if commit is None else commit[:12])
    (WORK / name).mkdir(parents=True, exist_ok=True)
    base, tree = prepare(name, commit, 2 if arguments.fast else 0, arguments.tests)
    environment = dict(os.environ, RUSTFLAGS='--cfg ux_lab', CARGO_TARGET_DIR=str(base / 'build'))
    # With `--bin`, a check would also take the program without its tests.
    action = ['check', '--tests'] if arguments.check else ['test', '--no-run', '--bin', 'yebisu']
    command = ['python3', ROOT / 'scripts/guarded.py', 'cargo', *action, '-p', 'yebisu', '--profile', 'ux-lab']
    with slot():
        result = subprocess.run([str(part) for part in command], cwd=tree, env=environment,
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    if arguments.check:
        errors = re.findall(r'^(?:error|warning).*?(?=^(?:error|warning)|\Z)', result.stdout, re.M | re.S)
        print(''.join(errors) or 'no errors')
        sys.exit(result.returncode)
    found = re.findall(r'Executable .*\((\S*/deps/yebisu-[0-9a-f]+)\)', result.stdout)
    if result.returncode or not found:
        sys.exit(result.stdout[-12000:])
    clock = base / 'virtual_clock.so'
    run('cc', '-O2', '-shared', '-fPIC', '-o', clock, HERE / 'virtual_clock.c', '-ldl', '-pthread')
    program = base / 'lab'
    program.unlink(missing_ok=True)
    os.link(tree / found[-1], program)
    print(program)


def start(lab, variables, test='ux_lab::tests::lab', **options):
    """One lab process: the program under the virtual clock, nothing inherited
    that could change what it draws."""
    environment = {key: os.environ[key] for key in ('PATH', 'HOME') if key in os.environ}
    environment.update(LD_PRELOAD=str(lab / 'virtual_clock.so'), TZ='Asia/Tokyo', LANG='C.UTF-8')
    environment.update(variables)
    command = [str(lab / 'lab'), test, '--exact', '--ignored', '--nocapture',
               '--test-threads=1']
    return subprocess.Popen(command, env=environment, cwd=str(lab), **options)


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
    command.set_defaults(run=build)
    command = commands.add_parser('run')
    command.add_argument('--lab', required=True)
    command.add_argument('variables', nargs='*')
    command.set_defaults(run=run_one)
    arguments = parser.parse_args()
    arguments.run(arguments)


if __name__ == '__main__':
    main()
