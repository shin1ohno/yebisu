#!/usr/bin/env python3
"""A throw-away host on the owner's own machine: two private sshds with host keys of
their own, one that offers a Herdr 1 (x1) and one that offers a Herdr 2 (x2), each with
a home directory of its own.

Everything is below one directory. Nothing of it runs as another user, asks for a
password, or reads or writes the owner's `~/.ssh`, his Herdr or its sockets: the two
sshds run a wrapper that gives every command the throw-away home, and the programs are
copies that lie in it. `remove` ends every process that runs from that directory and no
other, and then deletes it.

In front of each sshd is a relay that counts what comes in. Its log has the time, the
number of the connection and the number of bytes, no address and no content. The shell of
x1 is a program that writes down the bytes it got and over which connection.

No address, no name of the machine and no key is printed or written anywhere but into the
directory itself and the file that `--out` names, which belongs into `target/`.
"""
import argparse
import getpass
import json
import os
from pathlib import Path
import shlex
import shutil
import signal
import socket
import stat
import subprocess
import sys
import time

# A link in it would make another path of the one that is typed on the iPad, and a
# socket's path has room for about 100 characters.
ROOT = Path("/private/tmp/yb" if sys.platform == "darwin" else "/tmp/yb")
MARKER = ".yebisu-prepared-host"
# One space, two in a row, and a hyphen, as the gesture about the path asks for.
TYPED = "a b  c-d.json"
NAMES = ("x1", "x2")
PORTS = {"x1": 4722, "x2": 4723}
PROGRAMS = {"x1": ("herdr",), "x2": ("hc", "herdr-core")}
KEY_KINDS = ("ecdsa-sha2-nistp256", "ssh-ed25519")
WAIT = 10.0
# For the sockets of a Herdr and for what is uploaded.
OWN_DIRECTORIES = ("rt", "tmp")


class Refused(Exception):
    """Something the owner has to change; the text says what."""


def now():
    return int(time.time() * 1000)


def private(path, text):
    """Writes a file that nobody else reads."""
    with os.fdopen(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "w") as out:
        out.write(text)


def quoted(path):
    return '"%s"' % str(path).replace("\\", "\\\\").replace('"', '\\"')


# The directory and whose it is.

def is_ours(root):
    """Whether `root` is a directory that `prepare` made for this user."""
    try:
        found = os.lstat(root)
        marker = os.lstat(root / MARKER)
    except OSError:
        return False
    return (stat.S_ISDIR(found.st_mode) and stat.S_ISREG(marker.st_mode)
            and found.st_uid == os.getuid() == marker.st_uid)


def make_root(root):
    if os.path.lexists(root):
        if is_ours(root):
            raise Refused("a prepared host is there already; run `host.sh remove` first")
        raise Refused("%s exists and is not this script's" % root)
    os.mkdir(root, 0o700)
    private(root / MARKER, "yebisu\n")


# What the two hosts are made of.

def find_program(names, given):
    """The program as a file of its own. A shim that picks a version by the directory it
    is called in does not work from a copy, so the file behind it is asked for."""
    path = Path(given) if given else next(
        (Path(found) for found in map(shutil.which, names) if found), None)
    if path is None:
        return None
    path = path.resolve()
    if not path.is_file() or not os.access(path, os.X_OK):
        raise Refused("%s cannot be run" % path)
    if "shims" in path.parts:
        raise Refused("%s is a shim; name the program itself" % path)
    return path


def key_lines(files):
    """The public keys in `files`, which are checked and never printed."""
    lines = []
    for file in files:
        for line in Path(file).read_text().splitlines():
            line = line.strip()
            if not line or line.startswith("#"):
                continue
            if "PRIVATE KEY" in line:
                raise Refused("a private key was given; the public line is wanted")
            if not any(kind in line.split() for kind in KEY_KINDS):
                raise Refused("a line of %s is no key that yebisu makes" % Path(file).name)
            if line not in lines:
                lines.append(line)
    if not lines:
        raise Refused("no public key was given: --key FILE, such as the key.pub of a session")
    return lines


def collected_keys(sessions):
    """The keys that the newest sessions on this machine brought along."""
    found = []
    for name in ("key.pub", "old-key.pub"):
        files = sorted(Path(sessions).glob("*/" + name))
        found.extend(files[-1:])
    return found


def home_address():
    """This machine's address in the home network. Nothing is sent for it."""
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as probe:
        try:
            probe.connect(("192.0.2.1", 9))
            return probe.getsockname()[0]
        except OSError:
            raise Refused("this machine has no address in a network") from None


def sshd_config(port, home, keys, pid, wrapper):
    """A private sshd behind the relay: public keys only, and every command runs in the
    throw-away home."""
    root_login = "prohibit-password" if os.getuid() == 0 else "no"
    return "\n".join([
        "Port %d" % port,
        "ListenAddress 127.0.0.1",
        "HostKey %s" % quoted(home / "host_key"),
        "PidFile %s" % quoted(pid),
        "AuthorizedKeysFile %s" % quoted(keys),
        "AuthenticationMethods publickey",
        "PasswordAuthentication no",
        "KbdInteractiveAuthentication no",
        "UsePAM no",
        "PermitRootLogin %s" % root_login,
        # The directory above belongs to everybody; ours does not.
        "StrictModes no",
        "UseDNS no",
        "AllowTcpForwarding local",
        "AllowStreamLocalForwarding no",
        "AllowAgentForwarding no",
        "X11Forwarding no",
        "PermitTunnel no",
        "PermitUserEnvironment no",
        "PrintMotd no",
        "ForceCommand %s" % shlex.quote(str(wrapper)),
        "",
    ])


def wrapper(name, home):
    """What sshd runs for every command: in the throw-away home, with nothing of the
    owner's Herdr in the environment. A herdr-core that is told no runtime directory takes
    the user's, where the owner's own core listens, and an upload goes to TMPDIR, so both
    are in the home too. Each host answers only for its own Herdr, also where the other one
    is installed for everybody."""
    other = {
        "x1": '*herdr-core-available*|*" connect --session "*) exit 127;;',
        "x2": "*remote-client-bridge*|*herdr-probe:*) exit 127;;",
    }[name]
    return """#!/bin/sh
for name in $(env | sed -n 's/^\\(HERDR_[A-Z_]*\\|HC_[A-Z_]*\\|XDG_[A-Z_]*\\|MISE_[A-Z_]*\\|ZDOTDIR\\|ENV\\|BASH_ENV\\)=.*/\\1/p'); do
    unset "$name"
done
HOME={home}
PATH={home}/bin:/usr/bin:/bin:/usr/sbin:/sbin
YEBISU_HOST={name}
XDG_RUNTIME_DIR={home}/rt
TMPDIR={home}/tmp
export HOME PATH YEBISU_HOST XDG_RUNTIME_DIR TMPDIR
cd "$HOME" || exit 1
case "$SSH_ORIGINAL_COMMAND" in
    "") exec /bin/sh -l;;
    {other}
esac
exec /bin/sh -c "$SSH_ORIGINAL_COMMAND"
""".format(home=shlex.quote(str(home)), name=name, other=other)


def shell_files(name, home, root):
    """The start files of every shell a pane may have: a prompt that names nobody, and on
    x1 the program that writes down what it gets."""
    prompt = "%s $ " % name
    receive = ""
    if name == "x1":
        receive = ("if [ -t 0 ] && [ -z \"$YEBISU_RECEIVES\" ]; then\n"
                   "    YEBISU_RECEIVES=1; export YEBISU_RECEIVES\n"
                   "    %s -I -B %s receive %s\nfi\n" % (
                       shlex.quote(sys.executable), shlex.quote(str(root / "host.py")),
                       shlex.quote(str(root))))
    plain = "PS1=%s; export PS1\n%s" % (shlex.quote(prompt), receive)
    for file in (".zshrc", ".bashrc", ".profile"):
        private(home / file, plain)
    private(home / ".bash_profile", ". \"$HOME/.bashrc\"\n")
    fish = home / ".config/fish"
    fish.mkdir(parents=True)
    private(fish / "config.fish",
            "function fish_prompt; echo -n %s; end\nset -g fish_greeting\n" % shlex.quote(prompt)
            + (("if isatty stdin; and not set -q YEBISU_RECEIVES\n"
                "    set -gx YEBISU_RECEIVES 1\n    %s -I -B %s receive %s\nend\n" % (
                    shlex.quote(sys.executable), shlex.quote(str(root / "host.py")),
                    shlex.quote(str(root)))) if receive else ""))


def fingerprint(public):
    """What `ssh-keygen -lf` says, which is what the form on the iPad shows."""
    said = subprocess.run(["ssh-keygen", "-lf", str(public)], capture_output=True, text=True,
                          check=True, stdin=subprocess.DEVNULL)
    return said.stdout.split()[1]


def free_port():
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


def is_open(address, port):
    try:
        with socket.create_connection((address, port), timeout=1):
            return True
    except OSError:
        return False


def sshd_program():
    found = shutil.which("sshd", path="/usr/sbin:/usr/local/sbin:/opt/homebrew/sbin:/sbin")
    if not found:
        raise Refused("this machine has no sshd")
    return found


def start(command, log):
    """Starts a program that outlives this one."""
    with open(log, "ab") as out:
        return subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=out, stderr=out,
                                start_new_session=True, close_fds=True)


def prepare(options):
    root = Path(options.root)
    files = [Path(file) for file in options.key] or collected_keys(options.sessions)
    lines = key_lines(files)
    programs = {name: find_program(PROGRAMS[name], given)
                for name, given in (("x1", options.herdr1), ("x2", options.herdr2))}
    if not any(programs.values()):
        raise Refused("neither Herdr is installed: --herdr1 PATH, --herdr2 PATH")
    address = options.address or home_address()
    sshd = options.sshd or sshd_program()
    ports = {"x1": options.port, "x2": options.port + 1} if options.port else PORTS
    for name in NAMES:
        if programs[name] and is_open("127.0.0.1", ports[name]):
            raise Refused("port %d is taken; another one: --port" % ports[name])
    make_root(root)
    try:
        return build(options, root, lines, programs, address, sshd, ports)
    except BaseException:
        # Half a host helps nobody, and nobody would know of it.
        remove(root)
        raise


def build(options, root, lines, programs, address, sshd, ports):
    shutil.copy2(__file__, root / "host.py")
    private(root / TYPED, '{"theme": "high-contrast"}\n')
    private(root / "authorized_keys", "\n".join(lines) + "\n")
    said = {"path": str(root / TYPED)}
    for name in NAMES:
        said[name], said[name + "_key"] = "", ""
        program = programs[name]
        if program is None:
            continue
        home = root / name
        for directory in ("", "bin", *OWN_DIRECTORIES):
            (home / directory).mkdir(mode=0o700)
        # A copy runs from our directory, so it is known as ours when it has to end.
        shutil.copy2(program, home / "bin" / PROGRAMS[name][0])
        shell_files(name, home, root)
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", "",
                        "-f", str(home / "host_key")], check=True, stdin=subprocess.DEVNULL)
        behind = free_port()
        command = home / "run"
        private(command, wrapper(name, home))
        os.chmod(command, 0o700)
        config = home / "sshd_config"
        private(config, sshd_config(behind, home, root / "authorized_keys", home / "sshd.pid",
                                    command))
        if os.getuid() == 0:
            os.makedirs("/run/sshd", exist_ok=True)
        start([sshd, "-D", "-e", "-f", str(config)], home / "sshd.log")
        start([sys.executable, "-I", "-B", str(root / "host.py"), "relay", str(root), name,
               options.listen or address, str(ports[name]), str(behind)], home / "relay.err")
        wait_for("127.0.0.1", behind, name)
        wait_for(options.listen or address, ports[name], name)
        said[name] = "%s@%s:%d" % (getpass.getuser(), address, ports[name])
        said[name + "_key"] = fingerprint(home / "host_key.pub")
    private(root / "host.json", json.dumps(said, ensure_ascii=False) + "\n")
    if options.out:
        out = Path(options.out)
        out.parent.mkdir(parents=True, exist_ok=True)
        private(out, json.dumps(said, ensure_ascii=False) + "\n")
    print("Ready: %s. %d key(s) may sign in." % (
        " and ".join(name for name in NAMES if programs[name]), len(lines)))
    return 0


def wait_for(address, port, name):
    end = time.monotonic() + WAIT
    while not is_open(address, port):
        if time.monotonic() > end:
            raise Refused("%s did not begin to listen; see its log in %s" % (name, ROOT))
        time.sleep(0.05)


# The relay, and what it writes down.

class Counter:
    """One connection: what came in over it, and when."""

    def __init__(self, log, number):
        self.log, self.number, self.total = log, number, 0

    def say(self, what, **more):
        line = {"utc": now(), "connection": self.number, "what": what, "bytes": self.total, **more}
        self.log.write(json.dumps(line) + "\n")
        self.log.flush()


def relay(root, name, address, port, behind):
    """Passes each connection on to the sshd and counts what the iPad sent."""
    import asyncio

    log = open(Path(root) / name / "received.jsonl", "a", buffering=1)
    current = Path(root) / name / "connection"
    numbers = iter(range(1, 1 << 30))

    async def serve(reader, writer):
        try:
            there, back = await asyncio.open_connection("127.0.0.1", behind)
        except OSError:
            writer.close()
            return
        count = None
        ended = "both"

        async def inward():
            nonlocal count, ended
            while data := await reader.read(65536):
                if count is None:
                    # One that says nothing only looked whether the port is open.
                    count = Counter(log, next(numbers))
                    private(current, "%d\n" % count.number)
                    count.say("opened")
                count.total += len(data)
                count.say("received", more=len(data))
                back.write(data)
                await back.drain()
            ended = "ipad"

        async def outward():
            nonlocal ended
            while data := await there.read(65536):
                writer.write(data)
                await writer.drain()
            ended = "host"

        tasks = [asyncio.ensure_future(inward()), asyncio.ensure_future(outward())]
        done, rest = await asyncio.wait(tasks, return_when=asyncio.FIRST_COMPLETED)
        for task in rest:
            task.cancel()
        # A connection that broke has an error, which is its end.
        await asyncio.gather(*done, *rest, return_exceptions=True)
        if count is not None:
            count.say("closed", by=ended)
        for end in (writer, back):
            end.close()

    async def main():
        server = await asyncio.start_server(serve, address, port)
        async with server:
            await server.serve_forever()

    asyncio.run(main())


def receive(root):
    """The program in the panes of x1: it shows what is typed like a terminal in line mode,
    and writes down every piece of input with the connection it came over."""
    import termios
    import tty

    home = Path(root) / "x1"
    old = termios.tcgetattr(0)
    log = open(home / "input.jsonl", "a", buffering=1)
    try:
        # First of all: what is typed before would be shown by the terminal and lost here.
        tty.setraw(0)
        os.write(1, "x1: 打った文字をそのまま返します。Control+D で普通のシェルになります。\r\n".encode())
        while data := os.read(0, 4096):
            if data == b"\x04":
                break
            try:
                number = int((home / "connection").read_text())
            except (OSError, ValueError):
                number = 0
            log.write(json.dumps({"utc": now(), "connection": number, "hex": data.hex()}) + "\n")
            echo = data.replace(b"\r", b"\r\n").replace(b"\x7f", b"\b \b")
            os.write(1, echo)
    finally:
        termios.tcsetattr(0, termios.TCSADRAIN, old)


# Looking at it, and taking it away.

def processes():
    """Every process of this user, with its command line."""
    said = subprocess.run(["ps", "-axww", "-o", "pid=,uid=,command="], capture_output=True,
                          text=True, check=True, stdin=subprocess.DEVNULL)
    for line in said.stdout.splitlines():
        parts = line.split(None, 2)
        if len(parts) == 3 and parts[1] == str(os.getuid()):
            yield int(parts[0]), parts[2]


def is_ours_by_command(command, root):
    """Whether a process runs from `root`: a program that lies in it, its private sshd, or
    this script's copy. One that only looks at a file there is somebody else's."""
    inside = str(root) + "/"
    # An sshd calls itself `sshd: /usr/sbin/sshd -f FILE [listener]` once it listens.
    names = [os.path.basename(word).rstrip(":") for word in command.split()[:2]]
    return (command.startswith(inside)
            or ("sshd" in names and " -f " + inside in command)
            or " -I -B %shost.py " % inside in command)


def ours(root):
    return [pid for pid, command in processes() if is_ours_by_command(command, root)]


def remove(root):
    if not os.path.lexists(root):
        return 0
    if not is_ours(root):
        raise Refused("%s is not this script's; nothing was touched" % root)
    for how in (signal.SIGTERM, signal.SIGKILL):
        end = time.monotonic() + WAIT / 2
        for pid in ours(root):
            try:
                os.kill(pid, how)
            except ProcessLookupError:
                pass
        while ours(root) and time.monotonic() < end:
            time.sleep(0.05)
    left = ours(root)
    if left:
        raise Refused("%d of its processes did not end" % len(left))
    shutil.rmtree(root)
    return 0


def lines_of(path):
    try:
        text = Path(path).read_text()
    except OSError:
        return []
    found = []
    for line in text.splitlines():
        try:
            found.append(json.loads(line))
        except ValueError:
            # The last one may still be written.
            break
    return found


def connections(received):
    """One entry for each connection: when it began, when the last byte came, how many came
    in all, and who ended it."""
    found = {}
    for line in received:
        one = found.setdefault(line["connection"], {"connection": line["connection"],
                                                    "opened": line["utc"]})
        one["bytes"] = line["bytes"]
        if line["what"] == "received":
            one["last"] = line["utc"]
        elif line["what"] == "closed":
            one["closed"], one["by"] = line["utc"], line["by"]
    return [found[number] for number in sorted(found)]


def gather(root):
    """What the host saw, for the results: no address, no name and no key. `made` tells
    this host from one of another day."""
    told = {"made": (root / MARKER).stat().st_mtime_ns, "connections": {},
            "input": lines_of(root / "x1" / "input.jsonl")}
    for name in NAMES:
        home = root / name
        if home.is_dir():
            told["connections"][name] = connections(lines_of(home / "received.jsonl"))
    return told


def check_session(into, told):
    """Whether the log may go to this session. It is followed by `remove`, so one that goes
    beside another session is lost for the one that it is about."""
    if not any(told["connections"].values()):
        return
    if not any(line.get("key") == "dialed.prepared" for line in lines_of(into / "events.jsonl")):
        raise Refused("the newest collected session never dialed the prepared host; collect the "
                      "right one first (just ipad-session-results). The host is still there")
    before = into / "host_log.json"
    if before.is_file() and json.loads(before.read_text()).get("made") != told["made"]:
        raise Refused("that session has the log of another host already; collect the right one "
                      "first (just ipad-session-results). The host is still there")


def log(options):
    root = Path(options.root)
    if not is_ours(root):
        raise Refused("no prepared host is here")
    told = gather(root)
    if options.into:
        into = Path(options.into)
        check_session(into, told)
        private(into / "host_log.json", json.dumps(told) + "\n")
        # The Mac compares the two lines with what yebisu wrote down as its own.
        shutil.copyfile(root / "authorized_keys", into / "host_keys")
        os.chmod(into / "host_keys", 0o600)
    for name, all_of in told["connections"].items():
        print("%s: %d connection(s), %d bytes" % (
            name, len(all_of), sum(one["bytes"] for one in all_of)))
    print("x1 got %d piece(s) of input" % len(told["input"]))
    return 0


def status(options):
    root = Path(options.root)
    if not is_ours(root):
        print("no prepared host")
        return 1
    print("%d process(es)" % len(ours(root)))
    return 0


def main(arguments):
    parser = argparse.ArgumentParser(prog="host.sh", description=__doc__.split("\n\n")[0])
    parser.add_argument("--root", default=str(ROOT), help=argparse.SUPPRESS)
    commands = parser.add_subparsers(dest="command", required=True)
    one = commands.add_parser("prepare", help="make the host and start it")
    one.add_argument("--key", action="append", default=[], metavar="FILE",
                     help="a public key that may sign in; without one the newest that the "
                          "sessions brought along")
    one.add_argument("--sessions", default="target/device-check", help=argparse.SUPPRESS)
    one.add_argument("--address", help="this machine in the home network")
    one.add_argument("--listen", help=argparse.SUPPRESS)
    one.add_argument("--sshd", help=argparse.SUPPRESS)
    one.add_argument("--port", type=int, help="the first of the two ports")
    one.add_argument("--herdr1", metavar="PATH")
    one.add_argument("--herdr2", metavar="PATH")
    one.add_argument("--out", metavar="FILE", help="what the app has to know, below target/")
    commands.add_parser("status", help="whether it runs")
    one = commands.add_parser("log", help="what it received")
    one.add_argument("--into", metavar="DIR", help="the directory of a collected session")
    commands.add_parser("remove", help="end it and delete all of it")
    one = commands.add_parser("relay")
    for name in ("directory", "name", "address", "port", "behind"):
        one.add_argument(name)
    commands.add_parser("receive").add_argument("directory")
    options = parser.parse_args(arguments)
    try:
        if options.command == "prepare":
            return prepare(options)
        if options.command == "status":
            return status(options)
        if options.command == "log":
            return log(options)
        if options.command == "remove":
            remove(Path(options.root))
            print("Nothing of it is left.")
            return 0
        if options.command == "relay":
            relay(options.directory, options.name, options.address, int(options.port),
                  int(options.behind))
        else:
            receive(options.directory)
        return 0
    except Refused as error:
        print("host.sh: %s" % error, file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
