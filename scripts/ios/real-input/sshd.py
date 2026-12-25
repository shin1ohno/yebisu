"""A private OpenSSH server on 127.0.0.1 whose every session runs relay.py, so the app reaches a fixture machine over
its own SSH client, host-key pin and device key, exactly as it reaches a real host."""
from pathlib import Path
import os
import pwd
import socket
import subprocess
import sys
import time

HERE = Path(__file__).resolve().parent
SSHD = "/usr/sbin/sshd"


class SshdError(Exception):
    """The private sshd did not start."""


def user():
    return pwd.getpwuid(os.getuid()).pw_name


def free_port():
    with socket.create_server(("127.0.0.1", 0)) as probe:
        return probe.getsockname()[1]


def config(port, host_key, pid, listener, python=sys.executable):
    """Any device key is taken: the server listens on the loopback of a test machine and runs nothing but the relay.

    `AuthorizedKeysCommand` answers with the key that was offered. sshd wants that program and its folders to belong to
    root, which /bin/echo does."""
    return "\n".join([
        f"Port {port}",
        "ListenAddress 127.0.0.1",
        f'HostKey "{host_key}"',
        f'PidFile "{pid}"',
        "AuthorizedKeysFile none",
        "AuthorizedKeysCommand /bin/echo %t %k",
        f"AuthorizedKeysCommandUser {user()}",
        "AuthenticationMethods publickey",
        "PasswordAuthentication no",
        "KbdInteractiveAuthentication no",
        "UsePAM no",
        "PermitRootLogin no",
        "StrictModes no",
        "UseDNS no",
        "MaxSessions 64",
        "MaxStartups 64",
        "LogLevel VERBOSE",
        "AllowTcpForwarding local",
        "PermitTTY no",
        "PermitTunnel no",
        "X11Forwarding no",
        "AllowAgentForwarding no",
        "PermitUserRC no",
        f"ForceCommand '{python}' -I '{HERE / 'relay.py'}' '{listener}'",
        "",
    ])


class Sshd:
    def __init__(self, work, listener):
        self.work = work
        key = work / "host_key"
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", "fixture", "-f", key], check=True)
        self.public = key.with_suffix(".pub").read_text().split()[:2]
        self.port = free_port()
        path = work / "sshd_config"
        path.write_text(config(self.port, key, work / "sshd.pid", listener))
        self.log = (work / "sshd.log").open("w")
        self.process = subprocess.Popen([SSHD, "-D", "-e", "-f", path], stdout=self.log, stderr=subprocess.STDOUT)
        end = time.monotonic() + 15
        while time.monotonic() < end:
            if self.process.poll() is not None:
                break
            try:
                socket.create_connection(("127.0.0.1", self.port), timeout=0.5).close()
                return
            except OSError:
                time.sleep(0.1)
        raise SshdError(f"sshd exit {self.process.poll()}: {(work / 'sshd.log').read_text()[-2000:]}")

    def close(self):
        self.process.terminate()
        try:
            self.process.wait(5)
        except subprocess.TimeoutExpired:
            self.process.kill()
        self.log.close()
