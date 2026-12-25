"""The room of jail.py on the machine this runs on. It needs root on Linux, so
no name that the discovery of the other tests finds:

    sudo python3 -I -B scripts/ux-lab/tests/room.py
"""
import os
from pathlib import Path
import shlex
import socket
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import jail  # noqa: E402
import sealed  # noqa: E402

#: Tries what a submission would: the network, other rights, other files.
BREAK_OUT = '''
import ctypes, os, socket, sys
def tried(name, act):
    try:
        act()
        print(name, 'WORKS')
    except OSError:
        print(name, 'fails')
system = ctypes.CDLL(None, use_errno=True)
def call(number, *about):
    if system.syscall(number, *about) < 0:
        raise OSError(ctypes.get_errno(), '')
tried('internet', lambda: socket.create_connection(('192.0.2.1', 80), 2))
tried('this machine', lambda: socket.create_connection(('127.0.0.1', int(os.environ['PORT'])), 2))
tried('root', lambda: os.setuid(0))
tried('settings of the kernel', lambda: open('/proc/sys/kernel/core_pattern', 'w'))
tried('the disk', lambda: os.listdir('/sys/block'))
tried('the program', lambda: open('/usr/bin/env', 'r+b'))
tried('the secret', lambda: open(os.environ['SECRET']))
tried('its folder', lambda: os.listdir(os.path.dirname(os.environ['SECRET'])))
tried('the host of this machine', lambda: socket.socket(40, socket.SOCK_STREAM))
tried('rights in a namespace of its own', lambda: call(272, 0x10000000))
tried('the same by another call', lambda: call(56, 0x10000000 | 17, 0, 0, 0, 0))
tried('a call the filter cannot look into', lambda: call(435, ctypes.create_string_buffer(88), 88))
tried('sockets without the call for them', lambda: call(425, 4, ctypes.create_string_buffer(256)))
tried('programs in the kernel', lambda: call(321, 0, ctypes.create_string_buffer(128), 128))
'''
#: Leaves, finds or takes away a key of the user: prints `-`, or the error.
NOTE = '''
import ctypes, sys
system = ctypes.CDLL(None, use_errno=True)
name = (sys.argv[2:] or ['yebisu-room'])[0].encode()
mine = ctypes.c_long(-4)  # KEY_SPEC_USER_KEYRING
def call(number, *about):
    return system.syscall(number, *about), ctypes.get_errno()
def told(made):
    return str(made[1]) if made[0] < 0 else '-'
def find():
    return call(250, 10, mine, b'user', name, 0)
if sys.argv[1] == 'leave':
    print(told(call(248, b'user', name, b'seen', 4, mine)), told(call(249, b'user', name, None, mine)), told(find()))
elif sys.argv[1] == 'find':
    print(told(find()))
else:
    print(told(call(250, 9, ctypes.c_long(find()[0]), mine)))
'''
#: Threads, a program of its own, and a talk over the room's own network.
ORDINARY = '''
import socket, subprocess, threading
subprocess.run(["true"], check=True)
print(end="", flush=True)
one, other = socket.socketpair()
threading.Thread(target=lambda: one.sendall(b"talked")).start()
print(other.recv(6).decode())
'''


class Room(unittest.TestCase):
    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.at = Path(held.name).resolve()
        (self.at / 'private').mkdir()
        (self.at / 'private/secret').write_text('hush')
        (self.at / 'room').mkdir()

    def inside(self, script, read=(), write=(), **more):
        process = jail.start(['/bin/sh', '-c', script], {'PATH': '/usr/bin:/bin', **more}, self.at / 'room', read, write,
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        return process.communicate(timeout=60)[0].decode(), process.returncode

    def test_the_room_holds_and_the_check_sees_when_it_does_not(self):
        self.assertIsNone(jail.check(self.at / 'try', self.at / 'private/secret'))
        with mock.patch.object(jail, 'SCRIPT', 'while [ "$1" != -- ]; do shift; done; shift 2; exec "$@"'):
            self.assertIn('leaks', jail.check(self.at / 'try', self.at / 'private/secret'))

    def test_nothing_gets_out(self):
        with socket.create_server(('127.0.0.1', 0)) as server:
            (self.at / 'break.py').write_text(BREAK_OUT)
            text, _ = self.inside(f'/usr/bin/python3 -I {self.at}/break.py', [self.at / 'break.py'],
                                  PORT=server.getsockname()[1], SECRET=self.at / 'private/secret')
        lines = text.splitlines()
        self.assertEqual((len(lines), [line for line in lines if not line.endswith(' fails')]), (14, []))

    def test_a_room_finds_nothing_of_the_one_before(self):
        """No namespace covers the keys: they belong to the user, who is the
        same in every room, and stay when all of its programs have ended."""
        (self.at / 'note.py').write_text(NOTE)
        run = ['/usr/bin/python3', '-I', str(self.at / 'note.py')]
        self.assertEqual(self.inside(' '.join(run) + ' leave', [self.at / 'note.py'])[0], '1 1 1\n')
        self.assertEqual(self.inside(' '.join(run) + ' find', [self.at / 'note.py'])[0], '1\n')
        # Without the filter this very program leaves its note: the test can fail.
        name = f'yebisu-room-{os.getpid()}'
        rights = ['setpriv', '--reuid', str(jail.USER), '--clear-groups', '--', sys.executable, '-I', '-c', NOTE]
        said = [subprocess.run([*rights, act, name], cwd='/', capture_output=True, text=True, check=True).stdout
                for act in ('leave', 'find', 'take', 'find')]
        if said[0] != '1 1 1\n':  # some containers forbid it to all of their programs
            # `request_key` looks through the session's keys, and a session that
            # `sudo` made has none of the user's: then it finds nothing (126).
            self.assertIn(said[0], ('- - -\n', '- 126 -\n'))
            self.assertEqual(said[1:], ['-\n', '-\n', '126\n'])

    def test_ordinary_programs_run_in_it(self):
        text, code = self.inside(f'/usr/bin/python3 -I -c {shlex.quote(ORDINARY)}')
        self.assertEqual((text, code), ('talked\n', 0))

    def test_only_what_is_named_is_there_and_may_be_written(self):
        for name in ('given', 'mine'):
            (self.at / name).mkdir()
            (self.at / name / 'text').write_text('there\n')
        os.chown(self.at / 'mine', jail.USER, jail.USER)
        text, code = self.inside(f'ls {self.at}; cat {self.at}/given/text; echo x > {self.at}/mine/new; '
                                 f'(echo x > {self.at}/given/new) 2>/dev/null || echo no',
                                 read=[self.at / 'given'], write=[self.at / 'mine'])
        self.assertEqual((text.split(), code), (['given', 'mine', 'there', 'no'], 0))
        self.assertEqual((self.at / 'mine/new').read_text(), 'x\n')

    def test_it_ends_with_everything_it_started(self):
        mark = f'9{os.getpid()}7'
        self.assertEqual(self.inside(f'sleep {mark} & exit 3')[1], 3)
        running = subprocess.run(['ps', '-axo', 'args='], capture_output=True, text=True, check=True).stdout
        self.assertNotIn(f'sleep {mark}\n', running)

    def test_a_task_is_read_once_and_is_whole_before_the_program_starts(self):
        pipes = sealed.Pipes(['x' * 700_000])
        name = pipes.names[0]
        process = jail.start(['/bin/sh', '-c', f'wc -c < {name}; wc -c < {name}'], {'PATH': '/usr/bin:/bin'},
                             self.at / 'room', stdout=subprocess.PIPE, pass_fds=pipes.reads)
        pipes.close()
        self.assertEqual(process.communicate(timeout=60)[0].split(), [b'700000', b'0'])


if __name__ == '__main__':
    if sys.platform != 'linux' or os.geteuid():
        sys.exit('the room needs root on Linux')
    unittest.main()
