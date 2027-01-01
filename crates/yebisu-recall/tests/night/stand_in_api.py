"""A local stand-in for the Messages API: it answers from a script, so a real
Claude Code draws its real screens and runs real tools without an account.

    python3 stand_in_api.py PORT SCRIPT.json
"""
import http.server
import json
import sys
import time

PORT, SCRIPT = int(sys.argv[1]), json.load(open(sys.argv[2]))
taken = []


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def reply(self, body, kind="application/json", status=200, headers=()):
        self.send_response(status)
        for name, value in headers:
            self.send_header(name, value)
        self.send_header("content-type", kind)
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_HEAD(self):
        self.reply(b"")

    def do_GET(self):
        self.reply(b"{}")

    def do_POST(self):
        asked = json.loads(self.rfile.read(int(self.headers.get("content-length", 0))) or b"{}")
        if "count_tokens" in self.path:
            return self.reply(b'{"input_tokens":10}')
        if not asked.get("tools"):
            # The small request that names the conversation.
            return self.answer(asked, {"text": json.dumps({"title": SCRIPT["title"]})})
        step = SCRIPT["steps"][min(len(taken), len(SCRIPT["steps"]) - 1)]
        taken.append(step)
        time.sleep(step.get("wait", 0.5))
        if "status" in step:
            return self.reply(json.dumps(step["body"]).encode(), status=step["status"], headers=step.get("headers", {}).items())
        self.answer(asked, step)

    def answer(self, asked, step):
        blocks = []
        if "text" in step:
            blocks.append({"type": "text", "text": step["text"]})
        if "tool" in step:
            blocks.append({"type": "tool_use", "id": f"toolu_{len(taken)}", "name": step["tool"], "input": step["input"]})
        stop = "tool_use" if "tool" in step else "end_turn"
        message = {
            "id": f"msg_{len(taken)}", "type": "message", "role": "assistant", "model": asked.get("model"),
            "content": [], "stop_reason": None, "stop_sequence": None, "usage": {"input_tokens": 10, "output_tokens": 5},
        }
        if not asked.get("stream"):
            return self.reply(json.dumps(dict(message, content=blocks, stop_reason=stop)).encode())
        events = [("message_start", {"message": message})]
        for index, block in enumerate(blocks):
            if block["type"] == "text":
                empty, delta = dict(block, text=""), {"type": "text_delta", "text": block["text"]}
            else:
                empty, delta = dict(block, input={}), {"type": "input_json_delta", "partial_json": json.dumps(block["input"])}
            events += [
                ("content_block_start", {"index": index, "content_block": empty}),
                ("content_block_delta", {"index": index, "delta": delta}),
                ("content_block_stop", {"index": index}),
            ]
        events += [
            ("message_delta", {"delta": {"stop_reason": stop, "stop_sequence": None}, "usage": {"output_tokens": 20}}),
            ("message_stop", {}),
        ]
        body = "".join(f"event: {name}\ndata: {json.dumps(dict(data, type=name))}\n\n" for name, data in events)
        self.reply(body.encode(), kind="text/event-stream")


http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
