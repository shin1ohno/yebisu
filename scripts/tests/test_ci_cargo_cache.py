"""ci.yml's cargo cache: every job that compiles Rust keeps only its own cargo outputs, keyed per job.
A pull request only restores (plan 4a): its save step is skipped and a restore-only step with the same inputs runs.

problems() is the check; the negative controls below show that each rule it states fails a workflow that
breaks it, so a later edit cannot quietly widen what is cached or share one job's entry with another."""
import os
from pathlib import Path
import re
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
CI = (ROOT / '.github/workflows/ci.yml').read_text()
TESTFLIGHT = (ROOT / '.github/workflows/testflight.yml').read_text()

RUST_JOBS = ['edit-menu', 'simulator-smoke', 'check-ios', 'check-mac-tests', 'layout-smoke']
# Compile without a cache: a cold Linux build takes about 2 minutes, and an entry would evict macOS ones from the 10 GB.
UNCACHED_JOBS = ['check-linux', 'p12-mutations', 'layout-mutations']
# Read another job's entries and save none: a job that runs on a dispatch only must not evict an entry of main.
BORROWING_JOBS = {'device-session': 'edit-menu'}
TOOLCHAIN = 'python3 scripts/guarded.py rustup show active-toolchain'
FETCH = 'just guarded cargo fetch --locked'
# Downloaded sources, and the compiled dependencies of each target directory a job's cargo commands write.
# Everything else under target/ (the .app bundle.sh writes beside the executable, XCTest and Simulator
# output, evidence) stays out.
ALLOWED_PATH = re.compile(r'~/\.cargo/(registry/index|registry/cache|git/db)/'
                          r'|target/(debug|aarch64-apple-ios/debug|aarch64-apple-ios-sim/debug)/(deps|build|\.fingerprint)/')
FORBIDDEN = ('.app', '.ipa', '.p12', '.p8', '.mobileprovision', 'CoreSimulator', 'Library/', 'target/ios-', 'evidence',
             'secrets.', 'Keychain')
KEY_PARTS = ('${{ runner.os }}', '${{ github.job }}', "hashFiles('rust-toolchain.toml')",
             '${{ steps.cargo-cache-key.outputs.xcode }}', "hashFiles('Cargo.lock')",
             "hashFiles('Cargo.toml', 'crates/*/Cargo.toml', '.cargo/config.toml')")
# The parts restore-keys must keep, so a miss falls back only to an entry of the same job and toolchain.
PREFIX_PARTS = KEY_PARTS[:4]


def jobs(workflow):
    found = {}
    for match in re.finditer(r'^  ([a-z][a-z0-9-]*):\n(.*?)(?=^  [a-z][a-z0-9-]*:\n|\Z)',
                             workflow.split('\njobs:\n', 1)[1], re.S | re.M):
        found[match.group(1)] = match.group(2)
    return found


def steps(job):
    body = re.sub(r'^\s*#.*\n', '', job.split('\n    steps:\n', 1)[1], flags=re.M)
    return [{'text': part, 'name': part.split('\n', 1)[0]} for part in re.split(r'^      - ', body, flags=re.M)[1:]]


def position(found, needle):
    hits = [i for i, step in enumerate(found) if needle in step['text']]
    return hits[0] if len(hits) == 1 else None


def field(step, name):
    match = re.search(rf'^          {name}: (.*)$', step, re.M)
    return match.group(1) if match else None


def block(step, name):
    match = re.search(rf'^          {name}: \|\n((?:            .*\n)+)', step, re.M)
    return [line.strip() for line in match.group(1).splitlines()] if match else []


def problems(workflow, testflight):
    found = []
    every = jobs(workflow)
    compiling = sorted(name for name, job in every.items() if TOOLCHAIN in job)
    expected = sorted([*RUST_JOBS, *UNCACHED_JOBS, *BORROWING_JOBS])
    if compiling != expected:
        found.append(f'jobs that install Rust are {compiling}, expected {expected}')
    found += [f'{name}: uses a cache' for name in UNCACHED_JOBS if 'actions/cache' in every.get(name, '')]
    cache_steps = {}
    for name in RUST_JOBS:
        job = every.get(name, '')
        # macOS images: the macos-* labels and xcode-27 (macOS 27 with Xcode 27).
        if not re.search(r'^    runs-on: (macos-\S+|xcode-27)$', job, re.M):
            found.append(f'{name}: not a macOS job')
            continue
        listed = steps(job)
        order = [position(listed, TOOLCHAIN), position(listed, 'id: cargo-cache-key'),
                 position(listed, 'uses: actions/cache@'), position(listed, 'uses: actions/cache/restore@'),
                 position(listed, FETCH)]
        if None in order or order != sorted(order):
            found.append(f'{name}: expected guarded toolchain, cache key, cache, restore-only cache, then guarded fetch;'
                         f' got {order}')
            continue
        key_step, cache, restore = listed[order[1]]['text'], listed[order[2]]['text'], listed[order[3]]['text']
        cache_steps[name] = key_step + cache + restore
        # Plan 4a: pull requests restore but never save, so their entries cannot evict main's.
        if "\n        if: github.event_name != 'pull_request'\n" not in cache:
            found.append(f'{name}: the saving cache step also runs on pull requests')
        if "\n        if: github.event_name == 'pull_request'\n" not in restore:
            found.append(f'{name}: the restore-only cache step does not run on pull requests')
        if not re.search(r'uses: actions/cache/restore@[0-9a-f]{40} # v\d+\.\d+\.\d+\n', restore):
            found.append(f'{name}: actions/cache/restore is not pinned to a full commit SHA')
        elif re.search(r'@([0-9a-f]{40})', restore).group(1) != (re.search(r'@([0-9a-f]{40})', cache) or [None, None])[1]:
            found.append(f'{name}: the restore-only step pins another actions/cache commit')
        if cache.split('        with:\n', 1)[-1] != restore.split('        with:\n', 1)[-1]:
            found.append(f'{name}: the restore-only step restores other paths or keys than the cache step')
        if '|| echo unknown' not in key_step:
            found.append(f'{name}: the cache key step fails when xcodebuild fails')
        if not re.search(r'uses: actions/cache@[0-9a-f]{40} # v\d+\.\d+\.\d+\n', cache):
            found.append(f'{name}: actions/cache is not pinned to a full commit SHA')
        for flag in ('fail-on-cache-miss', 'lookup-only', 'continue-on-error', 'secrets.', 'enableCrossOsArchive'):
            if flag in cache or flag in restore:
                found.append(f'{name}: the cache step sets {flag}')
        paths = block(cache, 'path')
        for path in paths:
            if not ALLOWED_PATH.fullmatch(path) or any(word in path for word in FORBIDDEN):
                found.append(f'{name}: caches {path}')
        if '~/.cargo/registry/cache/' not in paths or '~/.cargo/git/db/' not in paths:
            found.append(f'{name}: does not cache the cargo registry and git sources')
        key = field(cache, 'key') or ''
        for part in KEY_PARTS:
            if part not in key:
                found.append(f'{name}: key lacks {part}')
        fallback = block(cache, 'restore-keys')
        if len(fallback) != 1 or not key.startswith(fallback[0]) or not fallback[0].endswith('-'):
            found.append(f'{name}: restore-keys must be one prefix of the key, got {fallback}')
        elif any(part not in fallback[0] for part in PREFIX_PARTS) or 'Cargo.lock' in fallback[0]:
            found.append(f'{name}: restore-keys do not stay within the job, toolchain and Xcode')
    for name, lender in BORROWING_JOBS.items():
        job = every.get(name, '')
        lent = [step['text'] for step in steps(every[lender]) if 'uses: actions/cache/restore@' in step['text']]
        borrowed = [step['text'] for step in steps(job) if 'actions/cache' in step['text']] if job else []
        wanted = [text.split('        uses: ', 1)[1].replace('${{ github.job }}', lender) for text in lent]
        if [text.split('        uses: ', 1)[1] for text in borrowed] != wanted:
            found.append(f'{name}: does not restore exactly the entries of {lender}, or saves one')
        listed = steps(job) if job else []
        order = [position(listed, needle) for needle in (TOOLCHAIN, 'id: cargo-cache-key', 'uses: actions/cache/restore@', FETCH)]
        if None in order or order != sorted(order):
            found.append(f'{name}: expected guarded toolchain, cache key, restore-only cache, then guarded fetch; got {order}')
    if len(set(cache_steps.values())) > 1:
        found.append('the cache steps differ between jobs; github.job is what keeps their entries apart')
    if 'actions/cache' in testflight or 'cargo-cache' in testflight:
        found.append('testflight.yml uses a cache')
    return found


class CargoCacheTests(unittest.TestCase):
    def test_the_workflows_pass(self):
        self.assertEqual(problems(CI, TESTFLIGHT), [])

    def test_the_longest_key_fits_and_has_no_comma(self):
        cache = steps(jobs(CI)['simulator-smoke'])
        key = field(next(s['text'] for s in cache if 'uses: actions/cache@' in s['text']), 'key')
        expanded = re.sub(r'\$\{\{[^}]*\}\}', lambda m: 'simulator-smoke' if 'github.job' in m.group(0) else 'f' * 64, key)
        self.assertLessEqual(len(expanded), 512)  # actions/cache rejects a longer key and fails the step
        self.assertNotIn(',', expanded)

    def test_the_key_step_writes_an_xcode_digest_even_without_xcodebuild(self):
        key_step = next(s['text'] for s in steps(jobs(CI)['check-ios']) if 'id: cargo-cache-key' in s['text'])
        command = re.search(r'^        run: (.*)$', key_step, re.M).group(1)
        with tempfile.TemporaryDirectory() as directory:
            stub = Path(directory) / 'xcodebuild'
            output = Path(directory) / 'output'
            for body, label in (('exit 1', 'missing'), ('echo "Xcode 26.1"; echo "Build version 17B55"', 'present')):
                with self.subTest(xcodebuild=label):
                    stub.write_text(f'#!/bin/sh\n{body}\n')
                    stub.chmod(0o755)
                    output.write_text('')
                    env = {**os.environ, 'PATH': f'{directory}:{os.environ["PATH"]}', 'GITHUB_OUTPUT': str(output)}
                    subprocess.run(['bash', '--noprofile', '--norc', '-eo', 'pipefail', '-c', command], env=env, check=True)
                    self.assertRegex(output.read_text(), r'^xcode=[0-9a-f]{16}\n$')


class NegativeControls(unittest.TestCase):
    def assert_caught(self, workflow, expected, testflight=TESTFLIGHT):
        self.assertNotEqual(workflow, CI, 'the mutation did not apply')
        self.assertTrue(any(expected in problem for problem in problems(workflow, testflight)),
                        problems(workflow, testflight))

    def test_a_whole_target_directory_is_caught(self):
        self.assert_caught(CI.replace('target/aarch64-apple-ios-sim/debug/deps/', 'target/aarch64-apple-ios-sim/debug/'),
                           'caches target/aarch64-apple-ios-sim/debug/')

    def test_a_simulator_directory_is_caught(self):
        self.assert_caught(CI.replace('            ~/.cargo/git/db/\n', '            ~/.cargo/git/db/\n            target/ios-smoke/\n'),
                           'caches target/ios-smoke/')

    def test_a_tag_instead_of_a_sha_is_caught(self):
        self.assert_caught(re.sub(r'actions/cache@[0-9a-f]{40}', 'actions/cache@v6', CI), 'not pinned')

    def test_a_fallback_shared_between_jobs_is_caught(self):
        self.assert_caught(CI.replace("cargo-v1-${{ runner.os }}-${{ runner.arch }}-${{ github.job }}-${{ hashFiles('rust-toolchain.toml') }}-xcode-${{ steps.cargo-cache-key.outputs.xcode }}-\n",
                                      'cargo-v1-${{ runner.os }}-\n'), 'restore-keys')

    def test_a_key_without_the_lockfile_is_caught(self):
        self.assert_caught(CI.replace("-${{ hashFiles('Cargo.lock') }}", ''), "key lacks hashFiles('Cargo.lock')")

    def test_a_cache_restored_after_the_fetch_is_caught(self):
        job = jobs(CI)['layout-smoke']
        fetch = f'      - name: Fetch\n        run: {FETCH}\n'
        cache = re.search(r'      - name: Cargo cache key\n.*?(?=      - name: Fetch\n)', job, re.S).group(0)
        moved = job.replace(cache, '').replace(fetch, fetch + cache)
        self.assert_caught(CI.replace(job, moved), 'layout-smoke: expected guarded toolchain')

    def test_a_job_failing_on_a_miss_is_caught(self):
        self.assert_caught(CI.replace('          restore-keys: |\n', '          fail-on-cache-miss: true\n          restore-keys: |\n', 1),
                           'fail-on-cache-miss')

    def test_a_job_left_without_the_cache_is_caught(self):
        job = jobs(CI)['edit-menu']
        cache = re.search(r'      - name: Cargo cache key\n.*?(?=      - name: Fetch\n)', job, re.S).group(0)
        self.assert_caught(CI.replace(job, job.replace(cache, '')), 'edit-menu: expected guarded toolchain')

    def test_a_pull_request_that_saves_is_caught(self):
        self.assert_caught(CI.replace("      - name: Cargo cache\n        if: github.event_name != 'pull_request'\n",
                                      "      - name: Cargo cache\n", 1), 'the saving cache step also runs on pull requests')

    def test_a_job_without_the_restore_only_step_is_caught(self):
        job = jobs(CI)['check-ios']
        restore = re.search(r"      - name: Cargo cache \(restore only\)\n.*?(?=      - name: Install just\n)", job, re.S).group(0)
        self.assert_caught(CI.replace(job, job.replace(restore, '')), 'check-ios: expected guarded toolchain')

    def test_a_restore_with_other_inputs_is_caught(self):
        job = jobs(CI)['check-mac-tests']
        restore = re.search(r"      - name: Cargo cache \(restore only\)\n.*?(?=      - name: Install just\n)", job, re.S).group(0)
        other = restore.replace('            target/debug/deps/\n', '', 1)
        self.assert_caught(CI.replace(job, job.replace(restore, other)), 'check-mac-tests: the restore-only step restores other')

    def test_a_restore_that_runs_outside_pull_requests_is_caught(self):
        self.assert_caught(CI.replace("      - name: Cargo cache (restore only)\n        if: github.event_name == 'pull_request'\n",
                                      "      - name: Cargo cache (restore only)\n", 1),
                           'the restore-only cache step does not run on pull requests')

    def test_a_cache_in_the_linux_job_is_caught(self):
        job = jobs(CI)['check-linux']
        cached = job.replace('      - name: Fetch\n', '      - uses: actions/cache@' + 'a' * 40 + ' # v6.1.0\n      - name: Fetch\n')
        self.assert_caught(CI.replace(job, cached), 'check-linux: uses a cache')

    def test_a_borrowing_job_that_saves_is_caught(self):
        job = jobs(CI)['device-session']
        self.assert_caught(CI.replace(job, job.replace('actions/cache/restore@', 'actions/cache@')),
                           'device-session: does not restore exactly the entries of edit-menu, or saves one')

    def test_a_borrowing_job_with_entries_of_its_own_is_caught(self):
        job = jobs(CI)['device-session']
        self.assert_caught(CI.replace(job, job.replace('-edit-menu-', '-${{ github.job }}-')),
                           'device-session: does not restore exactly the entries of edit-menu')

    def test_a_cache_in_testflight_is_caught(self):
        self.assertEqual(problems(CI, TESTFLIGHT), [])
        self.assertIn('testflight.yml uses a cache',
                      problems(CI, TESTFLIGHT + '      - uses: actions/cache@' + 'a' * 40 + ' # v6.1.0\n'))


if __name__ == '__main__':
    unittest.main()
