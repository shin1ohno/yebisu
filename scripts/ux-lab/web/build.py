#!/usr/bin/env python3
"""Builds the complete app for a browser (docs/ux-lab.md, "In a browser").

  build.py --name web [--commit REV] [--quick] --out DIR

It copies the working tree or a commit, turns it into the browser tree
(tree.py), prepares the pinned third-party parts (parts.py), compiles, and
writes `yebisu.js`, `yebisu_bg.wasm` and `lab.js` to DIR (link.py). All work
lives under $YEBISU_UX_WORK: `<name>/` for a tree, `web-parts/` for what every
name shares.
"""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent)]
import lab  # noqa: E402
import link  # noqa: E402
import parts  # noqa: E402
import tree as rules  # noqa: E402

SHARED = lab.WORK / 'web-parts'
TARGET = SHARED / 'target'
TRIPLE = 'wasm32-unknown-unknown'
# What a published page may weigh, one file.
LIMIT = 32 * 2**20
FLAGS = ('--cfg ux_web --cfg getrandom_backend="wasm_js" '
         '-C link-arg=-zstack-size=4194304 -Awarnings')


def export(commit, fresh):
    """The working tree or a commit at `fresh`, with the lab's own files."""
    shutil.rmtree(fresh, ignore_errors=True)
    fresh.mkdir(parents=True)
    if commit is None:
        lab.sync(lab.ROOT, fresh, '--exclude', '/target', '--exclude', '/.git')
        return
    archive = subprocess.Popen(['git', 'archive', commit], cwd=lab.ROOT, stdout=subprocess.PIPE)
    lab.run('tar', '-x', '-C', fresh, stdin=archive.stdout)
    if archive.wait():
        sys.exit(f'no such commit: {commit}')
    lab.seams(fresh)
    entry = fresh / lab.APP / 'src/ux_lab/web.rs'
    if not entry.exists():
        sys.exit(f'{commit} has a lab without the browser entry; merge it first')


def compile_app(app, base, check):
    """Cargo's wasm file for the app, or the result of a type check."""
    tree = base / 'tree'
    fresh = base / 'browser'
    shutil.rmtree(fresh, ignore_errors=True)
    shutil.copytree(app, fresh, symlinks=True)
    rules.browser_tree(fresh, SHARED)
    parts.lock_extras(fresh)
    # Unchanged files keep their times, so Cargo builds only what changed.
    tree.mkdir(parents=True, exist_ok=True)
    lab.run('rsync', '-a', '--delete', '--checksum', '--no-times', '--exclude', '/target',
            f'{fresh}/', f'{tree}/')
    environment = dict(
        os.environ, RUSTFLAGS=FLAGS, CARGO_TARGET_DIR=str(TARGET), RUSTC_BOOTSTRAP='1',
        __CARGO_TESTS_ONLY_SRC_ROOT=str(SHARED / 'std/library'))
    command = [sys.executable, tree / 'scripts/guarded.py', 'cargo', f'+{parts.toolchain(app)}',
               'check' if check else 'build', '-j2', '--profile', 'ux-web', '--target', TRIPLE,
               '-Zbuild-std=std,panic_abort', '-p', 'yebisu', '--bin', 'yebisu']
    began = time.monotonic()
    result = subprocess.run([str(part) for part in command], cwd=tree, env=environment, text=True,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if result.returncode:
        sys.exit(result.stdout[-12000:])
    parts.check_lock(app, tree)
    print(f'cargo: {time.monotonic() - began:.0f} s')
    return TARGET / TRIPLE / 'ux-web/yebisu.wasm'


def build(arguments):
    base = lab.WORK / arguments.name
    commit = arguments.commit and subprocess.check_output(
        ['git', 'rev-parse', '--verify', f'{arguments.commit}^{{commit}}'], cwd=lab.ROOT, text=True).strip()
    lab.WORK.mkdir(parents=True, exist_ok=True)
    app = base / 'export'
    export(commit, app)
    programs = parts.programs(SHARED)
    with lab.slot():
        parts.prepare(app, SHARED, TARGET)
        source = compile_app(app, base, arguments.check)
        if arguments.check:
            print('no errors')
            return
        ready = base / 'ready'
        shutil.rmtree(ready, ignore_errors=True)
        link.bind(source, ready, 'yebisu', programs, optimise=not arguments.quick,
                  instrument_all=arguments.instrument_all, work=base / 'link')
    size = (ready / 'yebisu_bg.wasm').stat().st_size
    if size > LIMIT:
        sys.exit(f'yebisu_bg.wasm is {size:,} bytes, over the page limit of {LIMIT:,}')
    # Only a finished build replaces the one before.
    out = Path(arguments.out).resolve()
    shutil.copytree(ready, out, dirs_exist_ok=True)
    print(out)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--name', default='web', help='the folder under $YEBISU_UX_WORK')
    parser.add_argument('--commit', help='a commit instead of the working tree')
    parser.add_argument('--out', help='where the files for the page go')
    parser.add_argument('--quick', action='store_true', help='without the final optimisation (2 to 3 minutes)')
    parser.add_argument('--check', action='store_true', help='type-check only')
    parser.add_argument('--instrument-all', action='store_true',
                        help='let every function wait: over the size limit, but it proves link.py\'s list')
    arguments = parser.parse_args()
    if not arguments.out and not arguments.check:
        parser.error('--out is required')
    try:
        build(arguments)
    except rules.Misfit as misfit:
        sys.exit(f'the app no longer fits tree.py: {misfit}')


if __name__ == '__main__':
    main()
