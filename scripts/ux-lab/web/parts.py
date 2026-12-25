"""The third-party parts of the browser build, made once per version and patch.

Every version comes from the app's own Cargo.toml, Cargo.lock and
rust-toolchain.toml; every download is checked against a sha256. A part is
made again when its source, its patch or its version changes.
"""
import hashlib
import io
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tarfile
import tomllib
import urllib.request

import tree as rules

HERE = Path(__file__).resolve().parent
CARGO = Path(os.environ.get('CARGO_HOME', Path.home() / '.cargo'))
CRATES = 'https://static.crates.io/crates/{0}/{0}-{1}.crate'
# Programs that run on the build machine, never on the page.
PROGRAMS = {
    'wasm-bindgen': (
        'https://github.com/wasm-bindgen/wasm-bindgen/releases/download/'
        f'{rules.BINDGEN}/wasm-bindgen-{rules.BINDGEN}-x86_64-unknown-linux-musl.tar.gz',
        'b51f0208fdff83515a787bd8ab9ac5865ed84dabb66d0c709957bb59793c645f'),
    'wasm-opt': (
        'https://github.com/WebAssembly/binaryen/releases/download/version_125/'
        'binaryen-version_125-x86_64-linux.tar.gz',
        '7c3bc16599c8274a04d34a504fe4be2047884f900e0e2da2f6fb9cd667183be4'),
}
# Crates only the browser build needs, beside those in the app's Cargo.lock.
EXTRA = {
    ('console_error_panic_hook', '0.1.7'): (
        'a06aeb73f470f66dcdbf7223caeebb85984942f22f1adb2a088cf9668146bbbc', ['cfg-if', 'wasm-bindgen']),
}
# The browser's GPUI platform has the version of gpui-pre.
GPUI_WEB = {'0.3.12': 'a85e775c6874257c63f9cf51d99f0aba13b3bc615ed8d47e7d5338e3b5941f6a'}


def digest(data):
    return hashlib.sha256(data).hexdigest()


def download(url, sha256, folder):
    """The file at `url`, kept in `folder`; stops when it is not the pinned one."""
    folder.mkdir(parents=True, exist_ok=True)
    kept = folder / url.rsplit('/', 1)[1]
    if not kept.exists():
        print(f'downloading {url}')
        with urllib.request.urlopen(url, timeout=300) as answer:
            data = answer.read()
        if digest(data) != sha256:
            sys.exit(f'{url}: sha256 {digest(data)}, expected {sha256}')
        kept.with_suffix('.part').write_bytes(data)
        kept.with_suffix('.part').rename(kept)
    data = kept.read_bytes()
    if digest(data) != sha256:
        sys.exit(f'{kept}: sha256 {digest(data)}, expected {sha256}; delete it')
    return data


def programs(folder):
    """The path of each build program, downloaded when missing."""
    if (platform.system(), platform.machine()) != ('Linux', 'x86_64'):
        sys.exit('the browser build has pinned programs for Linux on x86_64 only')
    found = {}
    for name, (url, sha256) in PROGRAMS.items():
        home = folder / f'{name}-{sha256[:12]}'
        program = next(home.rglob(name), None) if home.exists() else None
        if program is None:
            data = download(url, sha256, folder / 'downloads')
            shutil.rmtree(home, ignore_errors=True)
            with tarfile.open(fileobj=io.BytesIO(data)) as archive:
                archive.extractall(home, filter='data')
            program = next(home.rglob(name))
        found[name] = program
    return found


def locked(app):
    """The app's Cargo.lock as {(name, version): package}."""
    packages = tomllib.loads((app / 'Cargo.lock').read_text())['package']
    return {(package['name'], package['version']): package for package in packages}


def crate(name, version, sha256, target, downloads):
    """Unpacks a crates.io crate at `target`, from Cargo's cache or the network."""
    cached = next((CARGO / 'registry/cache').glob(f'*/{name}-{version}.crate'), None)
    data = cached.read_bytes() if cached else b''
    if digest(data) != sha256:
        data = download(CRATES.format(name, version), sha256, downloads)
    with tarfile.open(fileobj=io.BytesIO(data)) as archive:
        archive.extractall(target.parent, filter='data')
    (target.parent / f'{name}-{version}').rename(target)


def checkout(url, revision, target, app):
    """A copy of a pinned git dependency, from Cargo's checkouts."""
    name = url.rsplit('/', 1)[1]

    def found():
        return next((path for path in (CARGO / 'git/checkouts').glob(f'{name}-*/{revision[:7]}')
                     if (path / 'Cargo.toml').exists()), None)

    if not found():
        subprocess.run(['cargo', 'fetch', '--locked'], cwd=app, check=True)
    if not found():
        sys.exit(f'{name} {revision} is not in the Cargo cache ({url})')
    shutil.copytree(found(), target, symlinks=True, ignore=shutil.ignore_patterns('.git', 'target', 'site', 'website'))


def rust_source(channel, target):
    """A copy of the pinned toolchain's own std source."""
    command = ['rustc', f'+{channel}', '--print', 'sysroot']
    root = Path(subprocess.check_output(command, text=True).strip())
    source = root / 'lib/rustlib/src/rust/library'
    if not source.exists():
        subprocess.run(['rustup', 'component', 'add', 'rust-src', '--toolchain', channel], check=True)
    target.mkdir(parents=True)
    shutil.copytree(source, target / 'library', symlinks=True)


def toolchain(app):
    return tomllib.loads((app / 'rust-toolchain.toml').read_text())['toolchain']['channel']


def patched(folder, name, stamp, make):
    """The part `name`, made by `make` and patched unless it is already the
    one `stamp` and the patch describe. Returns whether it was made anew."""
    patch = HERE / 'patches' / f'{name}.patch'
    stamp = f'{stamp} {digest(patch.read_bytes())}'
    target, mark = folder / name, folder / f'.{name}'
    if target.exists() and mark.exists() and mark.read_text() == stamp:
        return False
    print(f'preparing {name}')
    mark.unlink(missing_ok=True)
    shutil.rmtree(target, ignore_errors=True)
    folder.mkdir(parents=True, exist_ok=True)
    make(target)
    subprocess.run(['patch', '-p1', '-s', '--fuzz=0', '-i', str(patch)], cwd=target, check=True)
    mark.write_text(stamp)
    return True


def prepare(app, folder, target):
    """Every part for the app at `app`, under `folder`; `target` is Cargo's."""
    lock = locked(app)
    pins = tomllib.loads((app / 'Cargo.toml').read_text())
    downloads = folder / 'downloads'
    gpui = pins['workspace']['dependencies']['gpui']['version'].lstrip('=')
    if gpui not in GPUI_WEB:
        sys.exit(f'parts.py has no sha256 for gpui-pre-web {gpui}; check patches/gpui-web.patch against it')
    patched(folder, 'gpui-web', gpui,
            lambda to: crate('gpui-pre-web', gpui, GPUI_WEB[gpui], to, downloads))
    (version, package), = [(key[1], value) for key, value in lock.items() if key[0] == 'alacritty_terminal']
    patched(folder, 'alacritty_terminal', version,
            lambda to: crate('alacritty_terminal', version, package['checksum'], to, downloads))
    fork = pins['patch']['crates-io']['gpui-pre']
    patched(folder, 'gpui-pre', fork['rev'], lambda to: checkout(fork['git'], fork['rev'], to, app))
    url, revision, _ = rules.herdr_gpui(pins)
    patched(folder, 'herdr-gpui', revision, lambda to: checkout(url, revision, to, app))
    channel = toolchain(app)
    if patched(folder, 'std', channel, lambda to: rust_source(channel, to)):
        # Cargo takes the std source as unchanged: make it look again.
        for old in target.glob('*/*/.fingerprint/std-*'):
            shutil.rmtree(old)
    subprocess.run(['rsync', '-a', '--delete', f'{HERE / "shims"}/', f'{folder / "shims"}/'], check=True)


def lock_extras(tree):
    """Adds the browser's few crates to the copied Cargo.lock at pinned versions."""
    path = tree / 'Cargo.lock'
    text, known = path.read_text(), locked(tree)
    for (name, version), (sha256, dependencies) in EXTRA.items():
        if (name, version) not in known:
            listed = ''.join(f' "{dependency}",\n' for dependency in dependencies)
            text += (f'\n[[package]]\nname = "{name}"\nversion = "{version}"\n'
                     'source = "registry+https://github.com/rust-lang/crates.io-index"\n'
                     f'checksum = "{sha256}"\ndependencies = [\n{listed}]\n')
    path.write_text(text)


def check_lock(app, tree):
    """Stops when Cargo chose a crate that neither lock nor EXTRA pins."""
    known = locked(app).keys() | EXTRA.keys()
    strange = [' '.join(key) for key, package in locked(tree).items()
               if key not in known and 'source' in package]
    if strange:
        sys.exit('crates that nothing pins, add them to EXTRA in parts.py: ' + ', '.join(strange))


