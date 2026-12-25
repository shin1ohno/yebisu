"""A room for programs that somebody else wrote (docs/ux-lab.md, "Sealed runs").

The program gets namespaces of its own: no network at all, no other process
of the machine, and a file system that is empty but for what the caller
names. It runs as a user without rights, sees no variable but those given to
it, and is gone with everything it started when the call ends. A machine that
cannot do this gets an error, never a run without the room (`check`).

It needs root, `unshare`, `mount`, `pivot_root` and `setpriv` (util-linux).
What it does not protect against: a hole in the kernel.
"""
import os
from pathlib import Path
import subprocess

#: Nobody's number on any usual system; the program owns nothing outside.
USER = 61873
#: The system's own programs, libraries, fonts and drivers. Nothing of /etc
#: but what the loader and the graphics driver look up.
SYSTEM = ('/usr', '/etc/alternatives', '/etc/ld.so.cache', '/etc/ld.so.conf', '/etc/ld.so.conf.d', '/etc/vulkan')
DEVICES = ('null', 'zero', 'full', 'random', 'urandom')
#: $1: a folder to build the room in; then `r PATH` or `w PATH` for each part
#: of the file system, `--`, the working folder and the program.
SCRIPT = r'''
set -eu
room=$1; shift
mount --make-rprivate /
mount -t tmpfs -o mode=755,size=1g room "$room"
mkdir "$room/proc" "$room/dev" "$room/tmp"
mount -t tmpfs -o mode=1777,nosuid,nodev,size=4g tmp "$room/tmp"
place() {
    case $1 in *[!A-Za-z0-9_./+@-]*|*..*) echo "jail: a path it does not take" >&2; exit 97;; esac
    if [ -e "$room$1" ]; then return; fi  # inside a folder that is here already
    mkdir -p "$room$(dirname "$1")"
    if [ -d "$1" ]; then mkdir -p "$room$1"; else : > "$room$1"; fi
}
while [ "$1" != -- ]; do
    place "$2"
    mount --bind "$2" "$room$2"
    if [ "$1" = r ]; then flags=ro,nosuid,nodev; else flags=nosuid,nodev; fi
    mount -o "remount,bind,$flags" "$room$2"
    shift 2
done
shift
for link in bin sbin lib lib64; do ln -s "usr/$link" "$room/$link"; done
mount -t proc -o nosuid,nodev,noexec proc "$room/proc"
for name in @DEVICES@; do : > "$room/dev/$name"; mount --bind "/dev/$name" "$room/dev/$name"; done
ln -s /proc/self/fd "$room/dev/fd"
ln -s /proc/self/fd/0 "$room/dev/stdin"
ln -s /proc/self/fd/1 "$room/dev/stdout"
ln -s /proc/self/fd/2 "$room/dev/stderr"
cd "$room"
mkdir old
pivot_root . old
umount -l /old
rmdir /old
mount -o remount,ro,nosuid,nodev,mode=755 /
cd "$1"; shift
exec setpriv --reuid @USER@ --regid @USER@ --clear-groups --inh-caps=-all --ambient-caps=-all \
    --bounding-set=-all --no-new-privs -- /bin/sh -c '"$@"; exit $?' program "$@"
'''.replace('@DEVICES@', ' '.join(DEVICES)).replace('@USER@', str(USER))


def command(program, variables, room, read=(), write=(), cwd='/tmp'):
    """The command line that runs `program` (a list) in the room. `room` is an
    empty folder; `read` and `write` are absolute paths that exist inside as
    they do outside."""
    parts = []
    for kind, paths in (('r', [path for path in SYSTEM if os.path.exists(path)]), ('r', read), ('w', write)):
        for path in paths:
            parts += [kind, str(path)]
    given = [f'{name}={value}' for name, value in variables.items()]
    return ['unshare', '--mount', '--pid', '--net', '--ipc', '--uts', '--fork', '--kill-child', '--',
            '/bin/sh', '-c', SCRIPT, 'jail', str(room), *parts, '--', str(cwd), '/usr/bin/env', '-i', *given, *map(str, program)]


def start(program, variables, room, read=(), write=(), cwd='/tmp', **options):
    """Starts it. The caller's own variables stay outside: they may be keys."""
    return subprocess.Popen(command(program, variables, room, read, write, cwd),
                            env={'PATH': '/usr/sbin:/usr/bin:/sbin:/bin'}, **options)


def give(descriptor):
    """Lets the user of the room open a pipe that was made outside."""
    os.fchown(descriptor, USER, USER)


#: Run inside: each line must come out as `check` expects it.
PROBE = r'''
echo "user $(id -u) $(id -G)"
echo "net $(tail -n +3 /proc/net/dev | cut -d: -f1 | tr -d ' ' | tr '\n' ' ')"
echo "names $(env | cut -d= -f1 | sort | tr '\n' ' ')"
echo "root $(ls / | tr '\n' ' ')"
echo "rights $(grep -E 'Cap(Prm|Eff|Bnd|Amb)' /proc/self/status | cut -f2 | sort -u | tr '\n' ' ')$(grep NoNewPrivs /proc/self/status | cut -f2)"
if [ -e "$HIDDEN" ]; then echo 'hidden is there'; else echo 'hidden is not there'; fi
if (echo x > "$OPEN/new") 2>/dev/null; then echo 'may write'; else echo 'may not write'; fi
echo "programs $(ls /proc | grep -c '^[0-9]')"
'''


def check(folder, hidden):
    """What keeps the room from being one, as text; None when it holds.
    `hidden` is a path that must not be seen, `folder` one for the attempt."""
    folder = Path(folder)
    room, seen = folder / 'room', folder / 'seen'
    room.mkdir(parents=True, exist_ok=True)
    seen.mkdir(exist_ok=True)
    os.environ['YEBISU_JAIL_PROBE'] = 'outside'
    try:
        done = start(['/bin/sh', '-c', PROBE], {'PATH': '/usr/bin:/bin', 'HIDDEN': hidden, 'OPEN': seen}, room,
                     read=[seen], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
        output = done.communicate()[0].decode('utf-8', 'replace')
    except OSError as error:
        return f'the room cannot be made: {error}'
    finally:
        del os.environ['YEBISU_JAIL_PROBE']
    lines = output.splitlines()
    top = str(seen).split('/')[1]
    wanted = [f'user {USER} {USER}', 'net lo ', 'names HIDDEN OPEN PATH PWD ',
              f'root {" ".join(sorted({"bin", "dev", "etc", "lib", "lib64", "proc", "sbin", "tmp", "usr", top}))} ',
              'rights 0000000000000000 1', 'hidden is not there', 'may not write']
    if done.returncode or lines[:-1] != wanted or not lines[-1].startswith('programs ') or int(lines[-1].split()[1]) > 12:
        return 'the room leaks or cannot be made:\n' + output[-1500:]
    return None
