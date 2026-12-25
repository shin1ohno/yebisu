#!/usr/bin/env python3
"""Puts the comparison page together: a folder that can be published as it is.

  site.py --app DIR --out DIR [--images DIR]

DIR of --app is what build.py wrote. `tools/posters.js` takes the pictures
`old.jpg` and `new.jpg` from the finished folder; they stay when the folder is
made again, unless --images gives others.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
TERMINAL = ROOT / 'assets/fonts/SauceCodePro'
SHARED = Path(os.environ.get('YEBISU_UX_FONTS', '/usr/share/fonts/opentype')) / 'inter'
# In the order the app gets them; the terminal's own faces first (ux_lab/fonts.rs).
FONTS = [TERMINAL / f'SauceCodeProNerdFontMono-{face}.ttf' for face in ('Regular', 'Bold')] \
    + [SHARED / f'Inter-{face}.otf' for face in ('Regular', 'Medium', 'SemiBold', 'Bold')]
APP = ('yebisu_bg.wasm', 'yebisu.js', 'lab.js')
LICENCES = {
    'NOTICE': ROOT / 'NOTICE', 'NOTICE-web-build.md': HERE / 'NOTICE.md', 'LICENSE': ROOT / 'LICENSE',
    'LICENSE-SauceCodePro.txt': TERMINAL / 'LICENSE.txt',
    'LICENSE-NerdFonts.txt': TERMINAL / 'NERD-FONTS-LICENSE.txt',
}
INTER = Path('/usr/share/doc/fonts-inter/copyright')


def assemble(app, out, images):
    out.mkdir(parents=True, exist_ok=True)
    for path in out.iterdir():
        if path.is_dir() and path.name != 'img':
            shutil.rmtree(path)
        elif path.is_file():
            path.unlink()
    (out / 'app').mkdir()
    for path in sorted((HERE / 'site').iterdir()):
        shutil.copy(path, out / path.name)
    for path in [app / name for name in APP] + FONTS:
        if not path.exists():
            sys.exit(f'{path} is missing')
        shutil.copyfile(path, out / 'app' / path.name)
    loaded = [APP[0], *(path.name for path in FONTS)]
    sizes = [[name, (out / 'app' / name).stat().st_size] for name in loaded]
    (out / 'files.js').write_text(f'export const FILES = {json.dumps(sizes)};\n')
    (out / 'licences').mkdir()
    for name, path in LICENCES.items():
        shutil.copyfile(path, out / 'licences' / name)
    if INTER.exists():
        shutil.copyfile(INTER, out / 'licences/LICENSE-Inter.txt')
    if images:
        shutil.copytree(images, out / 'img', dirs_exist_ok=True)
    total = sum(path.stat().st_size for path in out.rglob('*') if path.is_file())
    print(f'{out}: {total:,} bytes, wasm {sizes[0][1]:,}')


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--app', required=True, type=Path)
    parser.add_argument('--out', required=True, type=Path)
    parser.add_argument('--images', type=Path)
    arguments = parser.parse_args()
    assemble(arguments.app, arguments.out, arguments.images)


if __name__ == '__main__':
    main()
