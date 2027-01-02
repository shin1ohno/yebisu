"""What `install` finds out on the host: whether the hook runs, and who can reach the core."""

import http.server
import json
import os
import subprocess
import tempfile
import threading

from .files import programs

PROBE = ("import socket,sys\ns=socket.socket(socket.AF_UNIX)\n"
         "try:\n s.connect(sys.argv[1]); print('reached')\nexcept OSError:\n print('blocked')\n")


def said(block, delta, reason):
    """One reply of the model as the events that carry it."""
    return [("message_start", {"message": {"id": "m", "type": "message", "role": "assistant", "model": "stand-in", "content": [],
                                           "stop_reason": None, "usage": {"input_tokens": 1, "output_tokens": 1}}}),
            ("content_block_start", {"index": 0, "content_block": block}), ("content_block_delta", {"index": 0, "delta": delta}),
            ("content_block_stop", {"index": 0}),
            ("message_delta", {"delta": {"stop_reason": reason}, "usage": {"output_tokens": 1}}), ("message_stop", {})]


CALL = said({"type": "tool_use", "id": "toolu_check", "name": "Bash", "input": {}}, {"type": "input_json_delta", "partial_json": json.dumps(
    {"command": "touch yebisu-ask-check", "description": "Never run: nobody allows it"})}, "tool_use")
DONE = said({"type": "text", "text": ""}, {"type": "text_delta", "text": "done"}, "end_turn")


class StandIn(http.server.BaseHTTPRequestHandler):
    """Stands in for the model: one call that needs a permission, then the end."""

    def log_message(self, *args):
        pass

    def do_POST(self):
        heard = self.rfile.read(int(self.headers.get("content-length", 0)))
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.end_headers()
        for kind, data in DONE if b'"tool_result"' in heard else CALL:
            self.wfile.write(f"event: {kind}\ndata: {json.dumps(dict(data, type=kind))}\n\n".encode())


def hook_runs(claude, variable, seconds=20):
    """Whether this Claude Code runs our hook. It talks to a stand-in on this host with a made-up token,
    in an empty folder, and the hook only leaves a mark."""
    if claude is None:
        return False
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), StandIn)
    server.daemon_threads = True
    threading.Thread(target=server.serve_forever, daemon=True).start()
    with tempfile.TemporaryDirectory() as folder:
        mark, place = os.path.join(folder, "mark"), os.path.join(folder, "empty")
        os.mkdir(place)
        env = {k: v for k, v in os.environ.items() if not k.startswith(("ANTHROPIC_", "CLAUDE_CODE_", "CLAUDECODE", "HC_"))}
        env.update({"ANTHROPIC_BASE_URL": f"http://127.0.0.1:{server.server_address[1]}", "ANTHROPIC_AUTH_TOKEN": "stand-in",
                    "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1", variable: mark})
        line = [claude, "-p", "check", "--permission-mode", "default", "--strict-mcp-config", "--setting-sources", "user",
                "--no-session-persistence"]
        ran = subprocess.Popen(line, cwd=place, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                               stderr=subprocess.DEVNULL, start_new_session=True)
        try:
            for _ in range(seconds * 10):
                if os.path.exists(mark) or ran.poll() is not None:
                    break
                threading.Event().wait(0.1)
            return os.path.exists(mark)
        finally:
            if ran.poll() is None:
                os.killpg(ran.pid, 9)
            ran.wait()
            server.shutdown()
            server.server_close()


def reach(path):
    """Lines that say which agents can write an answer themselves."""
    found = ["Claude Code: a command it runs outside its sandbox can reach herdr-core, and so could answer a question itself."]
    codex = next(iter(programs("codex")), None)
    if codex is None:
        return found
    try:
        said = subprocess.run([codex, "sandbox", "--", "python3", "-c", PROBE, path], capture_output=True, text=True, timeout=30,
                              stdin=subprocess.DEVNULL, cwd=os.path.expanduser("~")).stdout
    except (OSError, subprocess.SubprocessError):
        said = ""
    if "blocked" in said and os.path.exists(path):
        return found + ["Codex: its sandbox keeps commands away from herdr-core. A command you allow outside it can reach it."]
    return found + ["Codex: " + ("a command in its sandbox can reach herdr-core too." if "reached" in said else
                                 "could not be checked; take it that its commands can reach herdr-core.")]
