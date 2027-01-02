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

#: These files come from the trusted lab whatever the commit has in them.
REPLACED = (f'{lab.APP}/src/ux_lab/',)
#: Files that hold words, pictures and letters.
DATA = ('.rs', '.ftl', '.json', '.md', '.png', '.svg', '.ttf', '.otf')
#: Searched in every file of Rust that the lab builds from, also in the
#: product's tests: the lab is a test program, so they can be part of it. A
#: name may stand on another line than what follows it.
RULES = {why: re.compile(pattern) for why, pattern in {
    'names the lab': r'ux_lab|YEBISU_UX|\bRECORD\b|virtual_clock',
    'goes around the compiler': r'\bunsafe\b|\b(global_|naked_)?asm\s*(!|as\b)|\bextern\b|link_section|no_mangle|export_name'
                                r'|\[\s*(used|global_allocator)\b|\bctor\b|\blibc\b|\bnix\s*::|\brustix\b|\bcfg_attr\b'
                                # The compiler passes over a first line that begins so, whatever it opens.
                                r'|\A\ufeff?#!(?!\[)',
    # Every file of Rust is searched, so a module may have any of them.
    'takes in another file': r'\binclude(_str|_bytes)?\s*(!|as\b)|\bproc_macro\b|\bpaste\s*(!|as\b)'
                             r'|\bpath\s*=\s*([bcr]+#*"|"(?![^"/\\][^"\\]*\.rs"))',
    'asks what it runs in': r'\bcfg\s*!?\s*\([^;{}\]]*?\b(test|debug_assertions|panic|target_os|target_env|feature)\b'
                            r'|\b(option_)?env\s*!|current_exe|type_name|\bbacktrace\b|location\s*!?\s*\(|\bthread\s*::\s*current\b',
    'reaches the machine': r'(?<![\w.])(env|fs|net|process|os)\s*(::|,|\}|;|as\b)|/proc|/dev/|/sys/|/tmp|\bstd\s+as\b'
                           r'|\bCommand\s*::\s*new\b|\b(File|OpenOptions|TcpStream|TcpListener|UdpSocket|UnixStream)\b',
    'prints or ends the program': r'\be?print(ln)?\s*(!|as\b)|\bdbg\s*(!|as\b)|\bstd(out|err)\b|\babort\s*\(|catch_unwind'
                                  r'|set_hook|take_hook',
}.items()}
#: A module that only a test program has. Its file is searched like any other.
TEST_MODULE = re.compile(r'#\[cfg\((?:test|all\(test, unix\))\)\]\s*(?:#\[path = "[\w/.]*\.rs"\]\s*)?'
                         r'(?:pub(?:\(crate\))?\s+)?mod \w+;')
#: What a `//` or a quote can stand in. A lifetime is no quote.
WORDS = re.compile(r"""//[^\n]*|/\*|(?<!')\b[bc]?r(?P<marks>\#*)".*?"(?P=marks)|"(?:[^"\\]|\\.)*\""""
                   r"""|'(?:[^'\\\n]|\\(?:u\{[^}\n]*\}|x..|.))'""", re.S)
#: Git writes other names in quotes, and the search below would pass them by.
PLAIN = re.compile(r'[\w./@+ -]*')


def git(*arguments):
    done = subprocess.run(['git', *arguments], cwd=lab.ROOT, capture_output=True)
    if done.returncode:
        raise vault.Refused(f'git {arguments[0]}: ' + done.stderr.decode('utf-8', 'replace').strip()[:300])
    return done.stdout.decode('utf-8', 'replace')


def links(commit):
    """Links and submodules: they would lead the build out of the commit."""
    return [path for mode, _, path in lab.files_of(commit, *lab.PRODUCT) if mode in ('120000', '160000')]


def added(trusted, commit):
    """The lines `commit` has and `trusted` has not: {path: [(row, text)]}."""
    text = git('-c', 'core.quotePath=false', 'diff', '--text', '--unified=0', '--no-color', '--no-ext-diff', '--no-textconv', '--no-renames', '--no-prefix',
               trusted, commit, '--', *lab.PRODUCT)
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


def blank(text):
    return re.sub(r'[^\n]', ' ', text)


def code(text):
    """Rust without its comments, each thing in its old place. A comment is no
    code, but it can stand between two words that only together say something,
    and what looks like one can be the end of another, or of a string."""
    text = re.sub('[\u200e\u200f]', ' ', text)  # white space to Rust, not to Python
    parts, at = [], 0
    while found := WORDS.search(text, at):
        end = found.end()
        if found[0] == '/*':
            depth = 1
            while depth and (mark := re.compile(r'/\*|\*/').search(text, end)):
                depth, end = depth + (1 if mark[0] == '/*' else -1), mark.end()
            end = end if not depth else len(text)
        whole = text[found.start():end]
        parts += [text[at:found.start()], blank(whole) if whole.startswith('/') else whole]
        at = end
    return ''.join(parts) + text[at:]


def telling(text, rows):
    """{row: why} of the added `rows` (from 1) that a rule finds something on."""
    text, found = TEST_MODULE.sub(lambda module: blank(module[0]), code(text)), {}
    for why, rule in RULES.items():
        for match in rule.finditer(text):
            first = text.count('\n', 0, match.start()) + 1
            for row in range(first, first + match[0].count('\n') + 1):
                if row in rows:
                    found.setdefault(row, why)
                    break
    return found


def to_read(trusted, commit):
    """The lines and files somebody has to look at: [(path, row, why, text)]."""
    found = []
    changed = git('diff', '--name-only', '-z', '--no-renames', trusted, commit, '--', *lab.PRODUCT).split('\0')
    if strange := [path for path in changed if not PLAIN.fullmatch(path)]:
        raise vault.Refused(f'a file name that hides something: {strange[0]!r}')
    for path in filter(None, changed):
        if path.startswith(REPLACED):
            continue
        if not path.endswith(DATA) or path.endswith('build.rs'):
            found.append((path, 0, 'decides how the program is built, or is no known kind of file', ''))
    for path, rows in added(trusted, commit).items():
        if path is None or path.startswith(REPLACED) or not path.endswith('.rs') or not rows:
            continue
        words = dict(rows)
        found += [(path, row, why, words[row].strip())
                  for row, why in telling(git('cat-file', 'blob', f'{commit}:{path}'), words).items()]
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
