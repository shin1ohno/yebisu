#!/usr/bin/env python3
"""Build and run the UX lab (docs/ux-lab.md).

  lab.py build [--commit REV] [--fast]     build a lab; prints the program
  lab.py run --lab DIR -- KEY=VALUE ...    run one lab process

A lab is built in its own tree, `target/ux-lab/<name>/tree`: a copy of the
working tree, or of any commit. A commit older than the lab gets the lab's
own files and its three seams from this checkout, so that commit 2c5fd08 and
a new design run through exactly the same laboratory. GPUI is the pinned
revision plus `gpui-lab.patch`, which only exposes what a frame drew.
"""
import argparse
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
WORK = ROOT / 'target' / 'ux-lab'
APP = Path('crates/yebisu')
PIN = re.compile(r'^gpui-pre = \{ git = "([^"]+)", rev = "([0-9a-f]{40})" \}$', re.M)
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
        return
    sync(ROOT / APP / 'src/ux_lab', app / 'src/ux_lab')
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
    for name, kind in (('status.rs', 'Status'), ('herdr_doc_sync.rs', 'Doc')):
        replace(app / 'src/core' / name, f'            #[cfg(test)]\n            source: {kind}Source::Off,',
                f'            #[cfg(test)]\n            source: if cfg!(ux_lab) {{ {kind}Source::Core }}'
                f' else {{ {kind}Source::Off }},')


def prepare(commit, app_level):
    name = 'work' if commit is None else commit[:12]
    base = WORK / name
    tree = base / 'tree'
    if commit is None:
        sync(ROOT, tree, '--exclude', '/target', '--exclude', '/.git')
    else:
        fresh = base / 'export'
        shutil.rmtree(fresh, ignore_errors=True)
        fresh.mkdir(parents=True)
        archive = subprocess.Popen(['git', 'archive', commit], cwd=ROOT, stdout=subprocess.PIPE)
        run('tar', '-x', '-C', fresh, stdin=archive.stdout)
        if archive.wait():
            sys.exit(f'no such commit: {commit}')
        seams(fresh)
        # Unchanged files keep their times, so Cargo builds only what changed.
        sync(fresh, tree, '--checksum')
    manifest = tree / 'Cargo.toml'
    text = (ROOT / 'Cargo.toml' if commit is None else fresh / 'Cargo.toml').read_text()
    pinned = PIN.search(text)
    if not pinned:
        sys.exit('Cargo.toml no longer pins gpui-pre as the lab expects')
    patched = PIN.sub(f'gpui-pre = {{ path = "{gpui(*pinned.groups())}" }}', text)
    patched += PROFILE.format(app=app_level)
    if not manifest.exists() or manifest.read_text() != patched:
        manifest.write_text(patched)
    return base, tree


def build(arguments):
    commit = arguments.commit and subprocess.check_output(
        ['git', 'rev-parse', '--verify', f'{arguments.commit}^{{commit}}'], cwd=ROOT, text=True).strip()
    base, tree = prepare(commit, 2 if arguments.fast else 0)
    environment = dict(os.environ, RUSTFLAGS='--cfg ux_lab', CARGO_TARGET_DIR=str(base / 'build'))
    command = ['python3', ROOT / 'scripts/guarded.py', 'cargo', 'test', '-p', 'yebisu', '--bin', 'yebisu',
               '--no-run', '--profile', 'ux-lab', '--message-format', 'short']
    result = subprocess.run([str(part) for part in command], cwd=tree, env=environment,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    found = re.findall(r'Executable .*\((\S*/deps/yebisu-[0-9a-f]+)\)', result.stdout)
    if result.returncode or not found:
        sys.exit(result.stdout[-12000:])
    clock = base / 'virtual_clock.so'
    run('cc', '-O2', '-shared', '-fPIC', '-o', clock, HERE / 'virtual_clock.c', '-ldl', '-pthread')
    program = base / 'lab'
    program.unlink(missing_ok=True)
    os.link(tree / found[-1], program)
    print(program)


def start(lab, variables, **options):
    """One lab process: the program under the virtual clock, nothing inherited
    that could change what it draws."""
    environment = {key: os.environ[key] for key in ('PATH', 'HOME') if key in os.environ}
    environment.update(LD_PRELOAD=str(lab / 'virtual_clock.so'), TZ='Asia/Tokyo', LANG='C.UTF-8')
    environment.update(variables)
    command = [str(lab / 'lab'), 'ux_lab::tests::lab', '--exact', '--ignored', '--nocapture',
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
    command.add_argument('--fast', action='store_true', help='optimise the app too, for long runs')
    command.set_defaults(run=build)
    command = commands.add_parser('run')
    command.add_argument('--lab', required=True)
    command.add_argument('variables', nargs='*')
    command.set_defaults(run=run_one)
    arguments = parser.parse_args()
    arguments.run(arguments)


if __name__ == '__main__':
    main()
