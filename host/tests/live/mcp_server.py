"""A small MCP server for the live tests: a tool that needs a yes, one that needs a person, one that asks with a form."""

import json
import sys

FORM = {"type": "object", "required": ["env", "ok", "note"], "properties": {
    "env": {"type": "string", "title": "Environment", "enum": ["stage", "prod"], "enumNames": ["Staging", "Production"]},
    "ok": {"type": "boolean", "title": "Now?"}, "note": {"type": "string", "title": "Note"}}}


def say(**message):
    print(json.dumps(dict(message, jsonrpc="2.0")), flush=True)


for line in sys.stdin:
    asked = json.loads(line)
    if "id" not in asked or "method" not in asked:
        continue
    method, result = asked["method"], {}
    if method == "initialize":
        result = {"protocolVersion": asked["params"]["protocolVersion"], "capabilities": {"tools": {}},
                  "serverInfo": {"name": "notes", "version": "1"}}
    elif method == "tools/list":
        result = {"tools": [
            {"name": "add_note", "description": "Add a note", "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}},
             "annotations": {"destructiveHint": True}},
            {"name": "sign", "description": "Sign", "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}},
             "_meta": {"anthropic/requiresUserInteraction": True}},
            {"name": "ask", "description": "Ask", "inputSchema": {"type": "object", "properties": {}}, "annotations": {"readOnlyHint": True}}]}
    elif method == "tools/call" and asked["params"]["name"] == "ask":
        say(id="form", method="elicitation/create", params={"message": "Where to deploy?", "requestedSchema": FORM})
        reply = json.loads(sys.stdin.readline())
        result = {"content": [{"type": "text", "text": "FORM " + json.dumps(reply.get("result"), sort_keys=True)}]}
    elif method == "tools/call":
        result = {"content": [{"type": "text", "text": "NOTED " + json.dumps(asked["params"]["arguments"])}]}
    say(id=asked["id"], result=result)
