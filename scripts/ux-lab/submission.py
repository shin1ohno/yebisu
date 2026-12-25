"""What a submitted commit brings besides a design (docs/ux-lab.md, "Sealed runs").

The product and the lab are one program, so product code that wants to can
find out that it is in a lab, and code that goes far enough can change the
record of its own run. No room keeps it from that. What helps is that every
line is public, and that somebody reads the ones that could: this file lists
them. It points, it does not prove: whoever hides a purpose in ordinary
drawing code is not found by it.
"""
import re
import subprocess

import lab
import vault

#: What the compiler gets from the submitted commit. The rest of the
#: repository can only reach it through a macro that is listed.
PRODUCT = ('crates', 'assets', 'Cargo.toml', 'Cargo.lock')
#: These files come from the trusted lab whatever the commit has in them.
REPLACED = (f'{lab.APP}/src/ux_lab/',)
#: Files that hold words, pictures and letters.
DATA = ('.rs', '.ftl', '.json', '.md', '.png', '.svg', '.ttf', '.otf')
#: Runs or acts without being called, or by a name the reader does not see.
ALWAYS = {
    'names the lab': r'ux_lab|YEBISU_UX|\bRECORD\b|virtual_clock',
    'goes around the compiler': r'\bunsafe\b|\basm!|\bextern\b|link_section|no_mangle|export_name|#!?\[\s*(path|used|global_allocator)'
                                r'|\bctor\b|\blibc\b|\bnix::|\brustix\b',
    'takes in another file': r'\binclude(_str|_bytes)?!|\bproc_macro\b|\bpaste!',
}
#: Ordinary in a test, not in what an iPad draws.
PRODUCT_CODE = {
    'asks what it runs in': r'\bcfg(_attr)?!?\s*\(.*\b(test|debug_assertions|panic|target_os|target_env|feature)\b'
                            r'|\b(option_)?env!|current_exe|type_name|\bbacktrace\b|location!?\(',
    'reaches the machine': r'(?<![\w.])(env|fs|net|process|os)\s*(::|,|\}|;| as )|/proc|/dev/|/sys/|/tmp|\bstd\s+as\b'
                           r'|\bCommand::new\b|\b(File|OpenOptions|TcpStream|TcpListener|UdpSocket|UnixStream)\b',
    'prints or ends the program': r'\be?print(ln)?!|\bdbg!|\bstd(out|err)\b|\babort\s*\(|catch_unwind|set_hook|take_hook',
}
TESTS = re.compile(r'(^|/)(\w+_)?tests?(\.rs$|/)')
#: Whatever its name says, the file of the module is searched as well.
TEST_MODULE = re.compile(r'^\s*(pub(\(crate\))?\s+)?mod \w+;$')
TEST_ONLY = re.compile(r'^\s*#\[(cfg\((test|all\(test, unix\))\)|path = "[\w/]*tests?\.rs")\]$')


#: Git writes other names in quotes, and the search below would pass them by.
PLAIN = re.compile(r'[\w./@+ -]*')


def git(*arguments):
    done = subprocess.run(['git', *arguments], cwd=lab.ROOT, capture_output=True)
    if done.returncode:
        raise vault.Refused(f'git {arguments[0]}: ' + done.stderr.decode('utf-8', 'replace').strip()[:300])
    return done.stdout.decode('utf-8', 'replace')


def links(commit):
    """Links and submodules: they would lead the build out of the commit."""
    entries = (entry.split('\t', 1) for entry in git('ls-tree', '-r', '-z', commit).split('\0') if entry)
    return [path for about, path in entries if about.split(' ')[0] in ('120000', '160000')]


def added(trusted, commit):
    """The lines `commit` has and `trusted` has not: {path: [(row, text)]}."""
    text = git('-c', 'core.quotePath=false', 'diff', '--text', '--unified=0', '--no-color', '--no-ext-diff', '--no-textconv', '--no-renames', '--no-prefix',
               trusted, commit, '--', *PRODUCT)
    found, path, row, left = {}, None, 0, 0
    for line in text.split('\n'):
        if left and line[:1] in ('+', '-'):
            if line[0] == '+':
                found[path].append((row, line[1:]))
                row += 1
            left -= 1
        elif line.startswith('+++ '):
            path = line[4:].rstrip('\t')
        elif match := re.match(r'@@ -\d+(?:,(\d+))? \+(\d+)(?:,(\d+))? @@', line):
            row = int(match[2])
            left = sum(1 if count is None else int(count) for count in (match[1], match[3]))
            found.setdefault(path, [])
    return found


def to_read(trusted, commit):
    """The lines and files somebody has to look at: [(path, row, why, text)]."""
    found = []
    changed = git('diff', '--name-only', '-z', '--no-renames', trusted, commit, '--', *PRODUCT).split('\0')
    if strange := [path for path in changed if not PLAIN.fullmatch(path)]:
        raise vault.Refused(f'a file name that hides something: {strange[0]!r}')
    for path in filter(None, changed):
        if path.startswith(REPLACED):
            continue
        if not path.endswith(DATA) or path.endswith('build.rs'):
            found.append((path, 0, 'decides how the program is built, or is no known kind of file', ''))
    for path, rows in added(trusted, commit).items():
        if path is None or path.startswith(REPLACED) or not path.endswith('.rs'):
            continue
        rules = ALWAYS if TESTS.search(path) else {**ALWAYS, **PRODUCT_CODE}
        for index, (row, text) in enumerate(rows):
            if text.lstrip().startswith('//'):
                continue
            rest = (after for _, after in rows[index:] if not TEST_ONLY.match(after))
            if TEST_ONLY.match(text) and TEST_MODULE.match(next(rest, '')):
                continue
            found += [(path, row, why, text.strip()) for why, pattern in rules.items() if re.search(pattern, text)][:1]
    return sorted(found)


def digest(found):
    return vault.digest([list(one) for one in found])[:16]


def check(trusted, commit, read=None):
    """Refuses what must not be built, and what nobody has looked at yet.
    `read` is the digest that the list was shown with."""
    if outside := links(commit):
        raise vault.Refused('the commit has links or submodules, which can lead out of it: ' + ', '.join(outside[:5]))
    found = to_read(trusted, commit)
    if found and read != digest(found):
        rows = [f'  {path}{f":{row}" if row else ""}  ({why})' + (f'\n      {text[:160]}' if text else '')
                for path, row, why, text in found]
        raise vault.Refused(
            f'{len(found)} lines or files of the commit could tell the lab from an iPad, or change a record. '
            'Read each one in its place:\n' + '\n'.join(rows) +
            f'\nIf all of them serve the product, run again with --read {digest(found)}. Nothing was counted.')
    return found
