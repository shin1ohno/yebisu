"""Private Linux namespace for one recording worker.

Recorded agents really run what the script approves, so every worker lives in
its own mount, PID, IPC, UTS and network namespace: read-only system folders, a
throwaway /home/dev, loopback only. Needs root on Linux. Nothing outside the
worker's own folder can be read (credentials) or written (approved commands).
"""

import ctypes
import fcntl
import os
import shutil
import socket
import struct

UID = 1000
_libc = ctypes.CDLL(None, use_errno=True)
_NEWNS, _NEWUTS, _NEWIPC, _NEWPID, _NEWNET = 0x20000, 0x4000000, 0x8000000, 0x20000000, 0x40000000
_RDONLY, _NOSUID, _REMOUNT, _BIND, _REC, _PRIVATE = 1, 2, 32, 4096, 16384, 1 << 18
_ETC = ("ld.so.cache", "localtime", "ssl", "alternatives", "nsswitch.conf", "bash.bashrc", "profile", "mime.types")


# Hosts the scripts name. They lead to a closed local port, so an allowed request fails at once.
NAMES = (
    "blog.example.com",
    "docs.example.com",
    "wiki.example.com",
    "api.example.com",
    "status.example.com",
    "example.com",
    "crates.io",
    "docs.rs",
    "www.postgresql.org",
    "registry.terraform.io",
    "vitest.dev",
    "playwright.dev",
    "raw.githubusercontent.com",
    "github.com",
    "zenn.dev",
    "qiita.com",
    "www.nta.go.jp",
    "kubernetes.io",
    "pkg.go.dev",
    "pypi.org",
    "stackoverflow.com",
    "claude.ai",
    "api.anthropic.com",
    "perf-tools.example",
)


def _check(result, what):
    if result != 0:
        raise OSError(ctypes.get_errno(), f"{what}: {os.strerror(ctypes.get_errno())}")


def _mount(source, target, kind=None, flags=0, data=None):
    enc = lambda s: s.encode() if s else None
    _check(_libc.mount(enc(source), enc(target), enc(kind), flags, enc(data)), f"mount {target}")


def _bind(source, target, writable=False):
    if os.path.isdir(source):
        os.makedirs(target, exist_ok=True)
    else:
        os.makedirs(os.path.dirname(target), exist_ok=True)
        open(target, "a").close()
    _mount(source, target, None, _BIND | _REC)
    if not writable:
        _mount(None, target, None, _BIND | _REMOUNT | _RDONLY)


def _loopback_up():
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        fcntl.ioctl(s, 0x8914, struct.pack("16sh", b"lo", 0x1 | 0x40))


def run(folder, binds, body, hostname="devbox"):
    """Fork; in the child enter a fresh namespace and call body(). Returns the child's pid.

    `folder` is the worker's own folder; folder/home becomes /home/dev and
    folder/data becomes /rec-data. `binds` maps inside path -> read-only source.
    """
    pid = os.fork()
    if pid:
        return pid
    code = 1
    try:
        _libc.prctl(1, 9)  # die with the recorder
        _check(_libc.unshare(_NEWNS | _NEWUTS | _NEWIPC | _NEWPID | _NEWNET), "unshare")
        inner = os.fork()
        if inner:
            _, status = os.waitpid(inner, 0)
            os._exit(os.waitstatus_to_exitcode(status) & 0xFF)
        _enter(folder, binds, hostname)
        body()
        code = 0
    except BaseException:  # the child must never return into the parent's code
        import traceback

        traceback.print_exc()
    finally:
        os._exit(code)


def _enter(folder, binds, hostname):
    _libc.prctl(1, 9)  # die with the parent
    socket.sethostname(hostname)
    _loopback_up()
    _mount(None, "/", None, _REC | _PRIVATE)
    root = os.path.join(folder, "root")
    os.makedirs(root, exist_ok=True)
    _mount("tmpfs", root, "tmpfs", _NOSUID, "mode=755")
    for name in ("usr", "opt/node22"):
        _bind("/" + name, f"{root}/{name}")
    for name in ("bin", "sbin", "lib", "lib64", "lib32"):
        if os.path.islink("/" + name):
            os.symlink(os.readlink("/" + name), f"{root}/{name}")
        elif os.path.isdir("/" + name):
            _bind("/" + name, f"{root}/{name}")
    os.makedirs(f"{root}/etc")
    for name in _ETC:
        if os.path.isdir("/etc/" + name):
            shutil.copytree("/etc/" + name, f"{root}/etc/{name}", symlinks=True)
        elif os.path.exists("/etc/" + name):
            shutil.copy("/etc/" + name, f"{root}/etc/{name}")
    for name, text in (
        ("passwd", f"root:x:0:0:root:/root:/bin/sh\ndev:x:{UID}:{UID}:dev:/home/dev:/bin/bash\n"),
        ("group", f"root:x:0:\ndev:x:{UID}:\n"),
        ("hosts", f"127.0.0.1 localhost {hostname}\n" + "".join(f"127.0.0.1 {n}\n" for n in NAMES)),
        ("resolv.conf", "nameserver 127.0.0.1\noptions timeout:1 attempts:1\n"),
    ):
        with open(f"{root}/etc/{name}", "w") as f:
            f.write(text)
    for inside, source in binds.items():
        _bind(source, root + inside)
    for name in ("home", "data"):
        os.makedirs(f"{folder}/{name}", exist_ok=True)
        os.chown(f"{folder}/{name}", UID, UID)
    _bind(f"{folder}/home", f"{root}/home/dev", writable=True)
    _bind(f"{folder}/data", f"{root}/rec-data", writable=True)
    for name in ("tmp", "run", "var", "dev", "proc", "root"):
        os.makedirs(f"{root}/{name}", exist_ok=True)
    _mount("tmpfs", f"{root}/tmp", "tmpfs", _NOSUID, "mode=1777")
    _mount("tmpfs", f"{root}/run", "tmpfs", _NOSUID, "mode=1777")
    os.symlink("/tmp", f"{root}/var/tmp")
    _bind("/dev", f"{root}/dev", writable=True)
    _mount("devpts", f"{root}/dev/pts", "devpts", 0, "newinstance,ptmxmode=0666,mode=620")
    _mount(f"{root}/dev/pts/ptmx", f"{root}/dev/ptmx", None, _BIND)
    _mount("tmpfs", f"{root}/dev/shm", "tmpfs", _NOSUID, "mode=1777")
    _mount("proc", f"{root}/proc", "proc", 0)
    old = f"{root}/run/old"
    os.makedirs(old)
    _check(_libc.pivot_root(root.encode(), old.encode()), "pivot_root")
    os.chdir("/")
    _check(_libc.umount2(b"/run/old", 2), "umount old root")
    os.rmdir("/run/old")
