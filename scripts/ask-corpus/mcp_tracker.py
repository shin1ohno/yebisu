"""Tiny local MCP server over stdio: an issue tracker and a read-only database, nothing real behind it."""

import json
import sys

S = {"type": "string"}


def tool(name, description, required, **properties):
    return {
        "name": name,
        "description": description,
        "inputSchema": {"type": "object", "properties": properties, "required": required},
    }


TOOLS = [
    tool(
        "create_issue", "Create an issue", ["title"], title=S, body=S, labels={"type": "array", "items": S}, assignee=S
    ),
    tool("add_comment", "Comment on an issue", ["issue", "body"], issue=S, body=S),
    tool("close_issue", "Close an issue", ["issue"], issue=S, reason=S),
    tool("query_db", "Run one SQL statement", ["sql"], sql=S, database=S),
    tool("post_message", "Post a message to a channel", ["channel", "text"], channel=S, text=S),
    tool("update_page", "Replace a wiki page", ["page", "markdown"], page=S, markdown=S),
]

for line in sys.stdin:
    try:
        message = json.loads(line)
    except ValueError:
        continue
    method, ident = message.get("method"), message.get("id")
    if ident is None:
        continue
    if method == "initialize":
        version = message.get("params", {}).get("protocolVersion", "2025-06-18")
        result = {
            "protocolVersion": version,
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "tracker", "version": "1.0.0"},
        }
    elif method == "tools/list":
        result = {"tools": TOOLS}
    elif method == "tools/call":
        name = message["params"]["name"]
        result = {"content": [{"type": "text", "text": f"{name}: done (id APP-{100 + len(line) % 800})"}]}
    else:
        result = {"resources": [], "prompts": [], "resourceTemplates": []}
    print(json.dumps({"jsonrpc": "2.0", "id": ident, "result": result}, ensure_ascii=False), flush=True)
