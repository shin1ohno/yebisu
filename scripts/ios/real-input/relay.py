#!/usr/bin/env python3
"""The command every SSH session of the fixture host runs (ForceCommand of fixture_host.py).

It hands the command the app asked for to the fixture host, over the Unix socket named in its only argument, and
carries standard input and output. It runs nothing itself. The first line back is JSON: {"exit": N, "output":
base64} for a command that ends, {"stream": true} for one that goes on until either side closes.
"""
import base64
import json
import os
import socket
import sys
import threading


def send_input(line):
    try:
        while data := os.read(0, 65536):
            line.sendall(data)
        line.shutdown(socket.SHUT_WR)
    except OSError:
        pass


def main():
    line = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    line.connect(sys.argv[1])
    request = {"command": os.environ.get("SSH_ORIGINAL_COMMAND", "")}
    line.sendall(json.dumps(request).encode() + b"\n")
    pending = b""
    while b"\n" not in pending:
        data = line.recv(65536)
        if not data:
            return 1
        pending += data
    head, pending = pending.split(b"\n", 1)
    answer = json.loads(head)
    if "exit" in answer:
        sys.stdout.buffer.write(base64.b64decode(answer["output"]))
        sys.stdout.buffer.flush()
        return answer["exit"]
    threading.Thread(target=send_input, args=(line,), daemon=True).start()
    while True:
        if pending:
            view = memoryview(pending)
            while view:
                view = view[os.write(1, view):]
        pending = line.recv(65536)
        if not pending:
            return 0


if __name__ == "__main__":
    code = 1
    try:
        code = main()
    except OSError:
        pass
    # The input thread may still wait for data that never comes.
    os._exit(code)
