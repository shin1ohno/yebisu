#!/usr/bin/env python3
"""remote-scene-check.py on a disposable iPad Simulator of the hosted runner.

Keeps what the check wrote and the reports of crashes meanwhile, and deletes the Simulator
whatever came of it.
"""
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import time

HERE = Path(__file__).resolve().parent
OUT = HERE.parents[1] / 'target/ios-remote-scene'


def load(name):
    spec = importlib.util.spec_from_file_location(name.replace('-', '_'), HERE / f'{name}.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def main():
    started = time.time()
    listing = subprocess.check_output(['xcrun', 'simctl', 'list', '--json', 'devices', 'available'], text=True)
    device_type, runtime = load('ci-smoke').select_template(json.loads(listing)['devices'])
    device = subprocess.check_output(['xcrun', 'simctl', 'create', 'yebisu remote scene', device_type, runtime],
                                     text=True).strip()
    print(f'CI REMOTE simulator={device} type={device_type} runtime={runtime}', flush=True)
    try:
        check = subprocess.run([sys.executable, str(HERE / 'remote-scene-check.py'), '--out', str(OUT), '--label', 'ci'],
                               env={**os.environ, 'HERDR_IOS_SIMULATOR': device}, check=False)
    finally:
        copied = load('crash_reports').copy_since(started, OUT / 'crash-reports')
        print('CI REMOTE crash reports', len(copied), *copied, flush=True)
        subprocess.run(['xcrun', 'simctl', 'shutdown', device], check=False)
        subprocess.run(['xcrun', 'simctl', 'delete', device], check=True)
        print(f'CI REMOTE deleted simulator={device}', flush=True)
    return check.returncode


if __name__ == '__main__':
    sys.exit(main())
