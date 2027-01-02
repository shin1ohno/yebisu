"""From Cargo's wasm file to the files a page loads.

wasm-bindgen writes the JavaScript side. Asyncify lets a blocked thread of the
app leave its wasm stack and come back (patches/std.patch, `green.rs`).
"""
from pathlib import Path
import re
import shutil
import subprocess
import time

FEATURES = ('bulk-memory', 'bulk-memory-opt', 'sign-ext', 'nontrapping-float-to-int', 'mutable-globals',
            'multivalue', 'extended-const')
# Drawing, text, images, shaders and views run only on the browser's own
# stack, so Asyncify may leave them alone: with them the file is over the
# page's limit. The names are judged, not proved: `tools/stacks.js` compares
# the list with the real stacks of waiting threads.
UI_CRATES = '''
alacritty_terminal async_task bincode blake2 chrono cosmic_text crypto_secretbox etagere exr fdeflate flate2
fluent fluent_bundle fluent_syntax fontdb gif glow gpui gpui_pre gpui_web gpui_wgpu half harfrust i18n_embed
image image_webp js_sys lyon lyon_path lyon_tessellation miniz_oxide naga png qoi read_fonts regex
regex_automata regex_syntax resvg roxmltree rustybuzz skrifa svgtypes swash taffy tiff tiny_skia
tiny_skia_path ttf_parser unicode_bidi usvg web_sys wgpu wgpu_core wgpu_hal wgpu_types yazi zeno zune_core
zune_jpeg'''.split()
UI_MODULES = '''
action_view app find_view handoff_view mod_view notification_view p15_settings_view::view palette qa_ax
settings_pages settings_sheet settings_view shell terminal_controls terminal_view theme_picker
ux_lab::search_view'''.split()
THREADS = re.compile(r'thread|spawn|worker|sync4mpsc|sync4mpmc|5green|Mutex|Condvar|6lock|call_once|5scope|crossbeam')
ALWAYS_UI = re.compile(r'4gpui|wgpu|naga|cosmic|taffy')


def mangled(path):
    """`a::b` as it stands inside a mangled symbol."""
    return ''.join(f'{len(part)}{part}' for part in path.split('::'))


def unsigned(data, at):
    value = shift = 0
    while True:
        byte = data[at]
        at += 1
        value |= (byte & 127) << shift
        shift += 7
        if byte < 128:
            return value, at


def sections(data):
    """(kind, name of a custom section, start, body start, end)."""
    at = 8
    while at < len(data):
        start, kind = at, data[at]
        size, body = unsigned(data, at + 1)
        at = end = body + size
        name = None
        if kind == 0:
            length, body = unsigned(data, body)
            name, body = bytes(data[body:body + length]), body + length
        yield kind, name, start, body, end


def without(data, dropped):
    """The module without one custom section."""
    kept = [data[start:end] for _, name, start, _, end in sections(data) if name != dropped]
    return data[:8] + b''.join(kept)


def functions(data):
    """(size, symbol) of every function with a body."""
    imports, sizes, names = 0, [], {}
    for kind, name, _, at, end in sections(data):
        if kind == 2:
            imports = imported_functions(data, at)
        elif kind == 10:
            count, at = unsigned(data, at)
            for _ in range(count):
                size, at = unsigned(data, at)
                sizes.append(size)
                at += size
        elif name == b'name':
            while at < end:
                part = data[at]
                size, at = unsigned(data, at + 1)
                following = at + size
                if part == 1:
                    count, at = unsigned(data, at)
                    for _ in range(count):
                        index, at = unsigned(data, at)
                        length, at = unsigned(data, at)
                        names[index] = data[at:at + length].decode('utf8', 'replace')
                        at += length
                at = following
    return [(size, names.get(index + imports, '')) for index, size in enumerate(sizes)]


def imported_functions(data, at):
    count, at = unsigned(data, at)
    found = 0
    for _ in range(count):
        for _ in range(2):
            length, at = unsigned(data, at)
            at += length
        kind = data[at]
        at += 1
        if kind == 0:
            found += 1
            _, at = unsigned(data, at)
        elif kind == 3:
            at += 2
        else:  # a table or a memory: its limits
            at += kind == 1
            limits, at = unsigned(data, at)
            for _ in range(1 + (limits & 1)):
                _, at = unsigned(data, at)
    return found


def never_waits(names):
    """The functions that are never on a waiting thread's stack."""
    marks = [mangled(crate) for crate in UI_CRATES] + ['6yebisu' + mangled(module) for module in UI_MODULES]
    for name in names:
        if ',' in name or not any(mark in name for mark in marks):
            continue
        if THREADS.search(name) and not ALWAYS_UI.search(name):
            continue
        yield name


def bind(source, folder, name, programs, optimise, instrument_all, work):
    """Writes `<name>.js`, `<name>_bg.wasm` and `lab.js` to `folder`."""
    folder.mkdir(parents=True, exist_ok=True)
    work.mkdir(parents=True, exist_ok=True)
    plain = work / f'{name}.wasm'
    # Asyncify cannot keep references to JavaScript values in locals.
    plain.write_bytes(without(source.read_bytes(), b'target_features'))
    subprocess.run([programs['wasm-bindgen'], '--target', 'web', '--no-typescript', '--no-demangle',
                    '--out-dir', folder, '--out-name', name, plain], check=True)
    bound, module = folder / f'{name}_bg.wasm', work / f'{name}.async.wasm'
    listed = functions(bound.read_bytes())
    skipped = [] if instrument_all else list(never_waits(symbol for _, symbol in listed))
    skipped_set = set(skipped)
    print(f'bound: {bound.stat().st_size:,} bytes; {len(skipped):,} of {len(listed):,} functions never wait '
          f'({sum(size for size, symbol in listed if symbol in skipped_set):,} bytes)')
    removed = work / f'{name}.never-waits'
    removed.write_text('\n'.join(skipped))
    optimiser = [programs['wasm-opt'], *(f'--enable-{feature}' for feature in FEATURES)]
    began = time.monotonic()
    # The names stay for tools/stacks.js; the last step drops them.
    subprocess.run([*optimiser, '--asyncify', '--pass-arg=asyncify-imports@lab.none',
                    *([f'--pass-arg=asyncify-removelist@@{removed}'] if skipped else []),
                    '-g', bound, '-o', module], check=True)
    print(f'asyncify: {module.stat().st_size:,} bytes in {time.monotonic() - began:.0f} s')
    began = time.monotonic()
    level = ['-O2'] if optimise else ['--strip-debug']
    subprocess.run([*optimiser, *level, module, '-o', bound], check=True)
    print(f'final: {bound.stat().st_size:,} bytes in {time.monotonic() - began:.0f} s')
    script = folder / f'{name}.js'
    text = script.read_text()
    text = re.sub(r'^import \* as (\w+) from "asyncify";?$', r'const \1 = {};', text, flags=re.M)
    text = text.replace('from "lab"', 'from "./lab.js"')
    script.write_text(text)
    shutil.copy(Path(__file__).with_name('lab.js'), folder / 'lab.js')
