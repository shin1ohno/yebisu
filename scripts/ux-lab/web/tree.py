"""Turns a copy of the app into the tree that is compiled for a browser.

The browser build is neither iOS nor a test, so most of the app would be
compiled out. `cfg(ux_web)` therefore joins the predicates that already let
the host tests build the app's own code. That is done by rules over the cfg
predicates, not by line edits, so it keeps working while the app changes.
What no rule can decide is a small edit in `edits()`, and every edit stops the
build when it no longer fits.
"""
import re
import tomllib

BINDGEN = '0.2.128'  # the program must be the same version (parts.py)
CFG = re.compile(r'(#!?\[\s*(?:cfg|cfg_attr)|\bcfg!)\s*\(')
IOS = ('=', 'target_os', '"ios"')
SIM = ('=', 'target_abi', '"sim"')
TEST = ('test',)
WEB = ('ux_web',)
LAB = ('ux_lab',)
NOT_IOS = ('not', IOS)
HOST_TEST = {TEST, NOT_IOS}
TOKEN = re.compile(r'\s*([A-Za-z_]\w*|"(?:[^"\\]|\\.)*"|[(),=])')
ITEM = re.compile(r'(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)')
# A module of tests or of what only tests use, by its name.
TEST_MODULE = re.compile(r'(?:^|_)tests?(?:_|$)|_support$|^seams$|^steps$')
USE_OF_TESTS = re.compile(r'use\s+(?:super::|self::)*(\w*tests)::(\w+);')
GPUI = re.compile(r'^gpui-pre = \{ git = "([^"]+)", rev = "([0-9a-f]{40})" \}$', re.M)
SOCKET = 'os::unix::net::UnixStream'
# Files whose test-only items stand in for UIKit or for a host: the browser
# has neither, so it needs them too.
STAND_INS = (
    'launch_restore.rs', 'launch_restore/auto_connect.rs', 'settings_pages/window_report.rs',
    'shell/search.rs', 'text_scale.rs')


class Misfit(Exception):
    """The app changed so that a rule or an edit no longer fits."""


# cfg predicates

def parse(text):
    """A predicate as nested tuples, for example ('any', ('test',), IOS)."""
    tokens = TOKEN.findall(text)

    def node(at):
        name = tokens[at]
        following = tokens[at + 1] if at + 1 < len(tokens) else ''
        if following == '=':
            return ('=', name, tokens[at + 2]), at + 3
        if following != '(':
            return (name,), at + 1
        children, at = [], at + 2
        while tokens[at] != ')':
            child, at = node(at)
            children.append(child)
            if tokens[at] == ',':
                at += 1
        return (name, *children), at + 1

    return node(0)[0]


def show(node):
    if node[0] == '=':
        return f'{node[1]} = {node[2]}'
    if len(node) == 1:
        return node[0]
    return f'{node[0]}({", ".join(map(show, node[1:]))})'


def names_ios(node):
    """`node` is iOS or its Simulator, but not the device alone and not one
    of the fixtures behind the test-support feature."""
    if node == IOS:
        return True
    return node[0] == 'all' and IOS in node[1:] and all(child in (IOS, SIM) for child in node[1:])


def joined(node, host_tests, lab):
    """`node` with ux_web wherever the browser stands in for iOS or a test."""
    kind, children = node[0], node[1:]
    if kind in ('=',) or not children:
        return node
    if kind == 'any' and TEST in children and any(map(names_ios, children)):
        rest = [child for child in children if child != TEST]
        return ('any', WEB, TEST, *(joined(child, host_tests, lab) for child in rest))
    if kind == 'any' and TEST not in children and any('feature' in show(child) for child in children):
        return node
    if kind == 'all' and set(children) == HOST_TEST and host_tests:
        return ('all', ('any', WEB, TEST), NOT_IOS)
    if kind == 'all' and set(children) == {TEST, LAB} and lab:
        return ('any', WEB, node)
    return (kind, *(joined(child, host_tests, lab) for child in children))


def predicates(text):
    """The (start, end, attribute start) of every cfg predicate in `text`."""
    for found in CFG.finditer(text):
        line = text.rfind('\n', 0, found.start()) + 1
        before = text[line:found.start()]
        if '//' in before or before.count('"') % 2:
            continue  # a comment or a string
        depth, at, quoted = 1, found.end(), False
        end = None
        while depth:
            char = text[at]
            if quoted:
                quoted = char != '"'
            elif char == '"':
                quoted = True
            elif char == '(':
                depth += 1
            elif char == ')':
                depth -= 1
            elif char == ',' and depth == 1 and end is None and 'cfg_attr' in found.group(1):
                end = at
            at += 1
        yield found.end(), end if end is not None else at - 1, found


def item_after(text, at):
    """The code the attribute at `at` belongs to: the text after its own and
    any further attributes and comments."""
    at = text.index('\n', at) if '\n' in text[at:] else len(text)
    while True:
        rest = text[at:].lstrip()
        at = len(text) - len(rest)
        if rest.startswith('//'):
            at += rest.index('\n')
        elif rest.startswith('#['):
            depth = 0
            for offset, char in enumerate(rest):
                depth += (char == '[') - (char == ']')
                if depth == 0 and offset:
                    break
            at += offset + 1
        else:
            return rest


def body(item, text):
    """`item` up to the line that closes it."""
    start = len(text) - len(item)
    indent = re.search(r'[ ]*$', text[:start]).group(0)
    end = re.search(rf'^{indent}[}})]', item, re.M)
    return item[:end.start()] if end else item[:400]


def test_values(text):
    """The statics of a file that exist in test builds only."""
    names = set()
    for start, end, _ in predicates(text):
        if parse(text[start:end]) == TEST:
            item = item_after(text, end)
            names.update(re.findall(r"(?<!')\bstatic (?:mut )?(\w+)\s*:", body(item, text)))
    return names


def only_for_tests(item):
    module = ITEM.match(item)
    return bool(module and TEST_MODULE.search(module.group(1)))


def convert(text, stand_ins=False):
    """The Rust source `text` for the browser."""
    # A file that also says what a build without host tests does already has
    # the browser's half: its host-test half is for tests alone.
    flat = re.sub(r'\s+', '', text)
    host_tests = not any(production in flat for production in (
        'not(all(test,not(target_os="ios")))', 'all(not(target_os="ios"),not(test))',
        'all(not(test),not(target_os="ios"))'))
    lab = 'not(ux_lab)' not in flat
    values = set() if stand_ins else test_values(text)
    parts, last = [], 0
    for start, end, attribute in predicates(text):
        before = parse(text[start:end])
        item = '' if attribute.group(1).startswith('cfg!') else item_after(text, end)
        used = USE_OF_TESTS.match(item)
        needs = values and values & set(re.findall(r'\w+', body(item, text)))
        if only_for_tests(item) or used or needs:
            after = before
        else:
            after = joined(before, host_tests, lab)
            if stand_ins and before == TEST:
                after = ('any', WEB, TEST)
            elif stand_ins and before == ('not', TEST):
                after = ('not', ('any', WEB, TEST))
        parts.append(text[last:start])
        parts.append(text[start:end] if after == before else show(after))
        last = end
    text = ''.join(parts) + text[last:]
    return sockets(borrowed(text))


def borrowed(text):
    """What a file takes from its own test module, the browser entry gives."""
    def both(found):
        return f'{found.group(0)}\n#[cfg(ux_web)]\nuse crate::ux_lab::web::{found.group(2)};'
    lines = USE_OF_TESTS.finditer(text)
    host = [found for found in lines
            if re.search(r'all\(\s*test,\s*not\(target_os = "ios"\)\s*,?\s*\)\)\]\s*$', text[:found.start()])]
    for found in reversed(host):
        text = text[:found.start()] + both(found) + text[found.end():]
    return text


def sockets(text):
    """An in-memory pair stands in for a Unix socket pair."""
    if SOCKET not in text:
        return text
    text = text.replace(f'std::{SOCKET}', 'lab_unixstream::UnixStream')
    listed = re.search(rf'^( *){SOCKET},\n', text, re.M)
    if listed:
        text = text[:listed.start()] + text[listed.end():]
        block = text.rfind('use std::{', 0, listed.start())
        if block < 0:
            raise Misfit('UnixStream is not imported in a `use std::{...}` block')
        text = f'{text[:block]}use lab_unixstream::UnixStream;\n{text[block:]}'
    return text


# The lab's own modules

def lab_modules(folder):
    """Leaves only the lab's modules the browser entry reaches: the headless
    screen, the simulated person and the tasks need a test build."""
    entry = folder / 'mod.rs'
    text = entry.read_text()
    declared = set(re.findall(r'^(?:pub(?:\([^)]*\))? )?mod (\w+);', text, re.M))
    if 'web' not in declared:
        raise Misfit('ux_lab/mod.rs no longer declares the browser entry `web`')
    body = re.sub(r'^.*\bmod \w+;$', '', text, flags=re.M)
    reached, waiting = set(), {'web'} | (declared & set(re.findall(r'\b(\w+)::', body)))
    sources = {name: ''.join(path.read_text() for path in
                             (folder / f'{name}.rs', *sorted((folder / name).rglob('*.rs')))
                             if path.exists() and not TEST_MODULE.search(path.stem))
               for name in declared}
    types = set()
    while waiting:
        name = waiting.pop()
        reached.add(name)
        types |= set(re.findall(r'\b(?:struct|enum) (\w+)', sources[name]))
        waiting |= named(sources[name]) & declared
        # A type's methods may stand in a module that nothing names.
        waiting |= {other for other in declared if types & set(re.findall(r'^impl (\w+) \{', sources[other], re.M))}
        waiting -= reached
    for name in declared - reached:
        text = re.sub(rf'^((?:pub(?:\([^)]*\))? )?mod {name};)', r'#[cfg(not(ux_web))]\n\1', text, flags=re.M)
    entry.write_text(text)
    # The whole lab is test code, so its own tests carry no cfg.
    for path in folder.rglob('*.rs'):
        text = path.read_text()
        path.write_text(re.sub(r'^( *)(mod \w*tests\w*;)', r'\1#[cfg(not(ux_web))]\n\1\2', text, flags=re.M))
    return reached


def named(text):
    """The names a file takes from the modules above it."""
    names = set()
    for found in re.finditer(r'\b(?:super|ux_lab)::(?:super::)*(\{|\w+)', text):
        if found.group(1) != '{':
            names.add(found.group(1))
            continue
        depth, at, word = 1, found.end(), ''
        while depth:
            char = text[at]
            depth += (char == '{') - (char == '}')
            if depth == 1 and (char.isalnum() or char == '_'):
                word += char
            elif word:
                names.add(word)
                word = ''
            if char == ':':  # the rest of this path is not a module of ours
                while text[at] not in ',{}':
                    at += 1
                at -= 1
            at += 1
        names |= {word} - {''}
    return names


# The few edits

def replace(path, old, new):
    text = path.read_text()
    if text.count(old) != 1:
        raise Misfit(f'{path}: expected once, found {text.count(old)} times: {old.strip().splitlines()[0]}')
    path.write_text(text.replace(old, new))


def manifests(tree, parts):
    """The app's manifests with the browser's dependencies and patched copies."""
    root = tree / 'Cargo.toml'
    text = root.read_text()
    pins = tomllib.loads(text)
    version = pins['workspace']['dependencies']['gpui']['version']
    with (tree / 'crates/yebisu/Cargo.toml').open('a') as manifest:
        manifest.write(f'''
[target.'cfg(target_family = "wasm")'.dependencies]
gpui.workspace = true
gpui_web = {{ package = "gpui-pre-web", version = "{version}", default-features = false }}
lab-unixstream = {{ path = "{parts}/shims/unixstream" }}
serde = {{ version = "1", features = ["derive"] }}
wasm-bindgen = "={BINDGEN}"
''')
    lines = ''.join(f'{name} = {{ path = "{parts}/{folder}" }}\n' for name, folder in (
        ('alacritty_terminal', 'alacritty_terminal'), ('gpui-pre-web', 'gpui-web'),
        ('web-time', 'shims/web-time')))
    fork = GPUI.search(text)
    if not fork or '[patch.crates-io]\n' not in text[:fork.start()]:
        raise Misfit('Cargo.toml no longer pins gpui-pre under [patch.crates-io]')
    text = GPUI.sub(f'gpui-pre = {{ path = "{parts}/gpui-pre" }}\n{lines.rstrip()}', text)
    url = herdr_gpui(pins)[0]
    text += f'\n[patch."{url}"]\n' + ''.join(
        f'{name} = {{ path = "{parts}/herdr-gpui/crates/{name}" }}\n' for name in herdr_gpui(pins)[2])
    text += '''
[profile.ux-web]
inherits = "release"
opt-level = 2
debug = 0
panic = "abort"
strip = "debuginfo"
'''
    root.write_text(text)


def herdr_gpui(pins):
    """The URL, revision and crates of herdr-gpui that Cargo.toml pins."""
    crates = {name: pin for name, pin in pins['workspace']['dependencies'].items()
              if isinstance(pin, dict) and pin.get('git', '').endswith('/herdr-gpui')}
    sources = {(pin['git'], pin['rev']) for pin in crates.values()}
    if len(sources) != 1:
        raise Misfit(f'Cargo.toml pins herdr-gpui at {len(sources)} revisions, expected one')
    return *sources.pop(), sorted(crates)


def browser_tree(tree, parts):
    """Converts the copy of the app at `tree` in place."""
    source = tree / 'crates/yebisu/src'
    lab_modules(source / 'ux_lab')
    design = source / 'shell/design.rs'
    stand_ins = {source / name for name in STAND_INS} | ({design} if design.exists() else set())
    for path in stand_ins:
        if not path.exists() or 'cfg(test)' not in path.read_text():
            raise Misfit(f'{path}: no test-only stand-in for UIKit is left here')
    for path in source.rglob('*.rs'):
        text = path.read_text()
        inside = path in stand_ins or 'ux_lab' in path.parts
        converted = convert(text, stand_ins=inside)
        if converted != text:
            path.write_text(converted)
    replace(source / 'main.rs', 'fn main() {\n', 'fn main() {\n    #[cfg(ux_web)]\n    ux_lab::web::run();\n')
    manifests(tree, parts)
