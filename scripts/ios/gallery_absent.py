"""Refuse a build for the App Store that has the host's gallery in it.

The gallery screen (crates/yebisu/src/gallery.rs) is compiled in only by the Cargo feature
`gallery-list`, which no distribution build asks for. This check looks at the finished
program, so a feature that slips in another way (a default, a dependency, a script) is found:

  * the marker of the gallery module, read from its source, is not in the executable;
  * neither is the address of the official gallery, in any build: yebisu holds no catalogue
    and links to none.

Every file of the bundle is read, not only the executable: a framework or a resource could
carry it as well. A bundle, or a program, that cannot be read is refused.

Usage: python3 -I scripts/ios/gallery_absent.py [--present] PATH
  PATH       an .app bundle or a program
  --present  the opposite, for a build with the feature: the marker is there. The address
             still is not.
"""
import argparse
from pathlib import Path
import plistlib
import re
import sys

ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / 'crates/yebisu/src/gallery.rs'
ADDRESS = b'herdr.dev'
# Shorter, and the compiler may keep it in instructions instead of data.
SHORTEST = 24


def marker(source=SOURCE):
    """The string that only the gallery module has."""
    found = re.findall(r'^pub\(crate\) const MARKER: &str = "([^"\\]+)";$', source.read_text(), re.M)
    if len(found) != 1 or len(found[0]) < SHORTEST:
        raise ValueError(f'{source.name} must define one MARKER of at least {SHORTEST} letters')
    return found[0].encode()


def spellings(word):
    """A string as a program or a property list may hold it."""
    text = word.decode()
    return {word, text.encode('utf-16-le'), text.encode('utf-16-be')}


def files(path):
    if path.is_file():
        return [path]
    program = None
    if (path / 'Info.plist').is_file():
        program = plistlib.loads((path / 'Info.plist').read_bytes()).get('CFBundleExecutable')
    if not program or not (path / program).is_file():
        raise ValueError(f'{path.name} is no bundle with an executable')
    return sorted(file for file in path.rglob('*') if file.is_file())


def found(path, word):
    """The files at `path` that hold `word`."""
    words = spellings(word)
    return [file for file in files(path) if any(one in file.read_bytes() for one in words)]


def check(path, present=False, source=SOURCE):
    path = Path(path)
    address = found(path, ADDRESS)
    if address:
        raise ValueError(f'{address[0].name} names the official gallery ({ADDRESS.decode()}); yebisu must not')
    marked = found(path, marker(source))
    if present and not marked:
        raise ValueError(f'{path.name} has no gallery, or its marker does not say so any more')
    if marked and not present:
        raise ValueError(f'{marked[0].name} has the gallery in it (feature gallery-list); a build for the '
                         'App Store must not')


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('path', type=Path)
    parser.add_argument('--present', action='store_true')
    args = parser.parse_args()
    try:
        check(args.path, args.present)
    except (ValueError, OSError, plistlib.InvalidFileException) as error:
        print(f'error: {error}', file=sys.stderr)
        return 1
    print(f'{args.path.name}: {"the gallery is in it" if args.present else "no gallery"}')
    return 0


if __name__ == '__main__':
    sys.exit(main())
