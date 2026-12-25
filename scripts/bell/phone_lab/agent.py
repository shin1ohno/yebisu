"""A pretended Claude Code: it runs the real `yebisu-bell hook claude` as version
2.1.358 does, and takes the first decision it gets, the hook's or the terminal's.

What it took is the truth about an answer. The shapes of the events and of the
transcript are those of crates/yebisu-bell-trial (prompts.rs, transcript.rs).
"""

from __future__ import annotations

import datetime
import json
import secrets
import subprocess
import threading
import time
import uuid
from pathlib import Path
from typing import Any

Json = dict[str, Any]
REFUSED = "The user doesn't want to proceed with this tool use."


def heard(output: str) -> Json | None:
    """The decision in a hook's output; `None` when it has no opinion."""
    if not output.strip():
        return None
    said = json.loads(output)["hookSpecificOutput"]
    if said["hookEventName"] != "PermissionRequest" or said["decision"]["behavior"] not in ("allow", "deny"):
        raise ValueError("this is no decision about a permission")
    return said["decision"]


def option(label: str, about: str) -> Json:
    return {"label": label, "description": about}


def bash(command: str) -> tuple[str, Json]:
    return "Bash", {"command": command, "description": "作り物のコマンド"}


def question(text: str, header: str, *options: Json) -> tuple[str, Json]:
    return "AskUserQuestion", {"questions": [
        {"question": text, "header": header, "options": list(options), "multiSelect": False}]}


class Agent:
    """One session in one folder."""

    def __init__(self, program: Path, env: dict[str, str], folder: Path):
        folder.mkdir(parents=True)
        self.folder, self.session, self.prompt = folder, str(uuid.uuid4()), str(uuid.uuid4())
        self.command = [str(program), "hook", "claude"]
        # As in a terminal: `sdk-cli` here would mean `claude -p`, which is never held.
        self.env = {**env, "CLAUDE_CODE_ENTRYPOINT": "cli", "CLAUDE_PROJECT_DIR": str(folder)}
        self.transcript = folder / "transcript.jsonl"
        self.noise: list[str] = []
        self.writing = threading.Lock()

    def ask(self, tool: str, given: Json) -> "Call":
        return Call(self, tool, given)

    def hook(self) -> subprocess.Popen[str]:
        return subprocess.Popen(self.command, env=self.env, cwd=self.folder, text=True, encoding="utf-8",
                                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)

    def event(self, name: str, **more: Any) -> str:
        return json.dumps({
            "session_id": self.session, "transcript_path": str(self.transcript), "cwd": str(self.folder),
            "prompt_id": self.prompt, "permission_mode": "default", "hook_event_name": name, **more})

    def tell(self, name: str, **more: Any) -> None:
        """An event whose hook has to return at once and say nothing."""
        with self.hook() as child:
            try:
                out, _ = child.communicate(self.event(name, **more), timeout=30)
            except subprocess.TimeoutExpired:
                child.kill()
                self.noise.append(f"the hook of {name} hung")
                return
        if child.returncode or out:
            self.noise.append(f"the hook of {name} failed or spoke")

    def write(self, *lines: Json) -> None:
        now = datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")
        same = {"isSidechain": False, "timestamp": now, "sessionId": self.session, "version": "2.1.358"}
        text = "".join(json.dumps({"uuid": str(uuid.uuid4()), **same, **line}, ensure_ascii=False) + "\n"
                       for line in lines)
        with self.writing, open(self.transcript, "a", encoding="utf-8") as file:
            file.write(text)


class Call:
    """One tool call that needs permission. Its hook waits until somebody decides."""

    def __init__(self, agent: Agent, tool: str, given: Json):
        self.agent, self.tool, self.given = agent, tool, given
        self.number = f"toolu_{secrets.token_hex(12)}"
        self.output, self.answered_ns = "", 0
        self.winner = ""  # "hook" or "terminal", whoever came first
        self.first = threading.Lock()
        agent.write({"type": "assistant", "message": {"role": "assistant", "type": "message", "content": [
            {"type": "tool_use", "id": self.number, "name": tool, "input": given}]}})
        agent.tell("PreToolUse", **self._named(), tool_use_id=self.number)
        self.child = agent.hook()
        assert self.child.stdin is not None
        self.child.stdin.write(agent.event("PermissionRequest", **self._named()))
        self.child.stdin.close()
        self.child.stdin = None
        self.follower = threading.Thread(target=self._follow, daemon=True)
        self.follower.start()

    def _named(self) -> Json:
        return {"tool_name": self.tool, "tool_input": self.given}

    @property
    def waits(self) -> bool:
        return self.child.poll() is None

    def wait(self, patience: float) -> bool:
        """Until the hook has ended and the agent has gone on."""
        self.follower.join(patience)
        return not self.follower.is_alive()

    def _win(self, who: str) -> bool:
        with self.first:
            if self.winner:
                return False
            self.winner = who
            return True

    def _follow(self) -> None:
        out, _ = self.child.communicate()
        self.output, self.answered_ns = out, time.time_ns()
        try:
            decision = heard(out)
        except (ValueError, KeyError, TypeError):
            self.agent.noise.append("a hook printed something that is no decision")
            return
        # Within the 5 s in which the program looks for a proof of the hand-over.
        if decision and self._win("hook"):
            self._obey(decision)

    def _obey(self, decision: Json) -> None:
        note = {"type": "attachment", "attachment": {
            "type": "hook_permission_decision", "decision": decision["behavior"], "toolUseID": self.number,
            "hookEvent": "PermissionRequest"}}
        if decision["behavior"] == "deny":
            self.agent.write(note, {**self._result(decision.get("message", "")), "toolDenialKind": "permission-rule",
                                    "permissionDecision": {"decision": "reject", "source": "hook", "reasonType": "hook",
                                                           "reasonCode": "hook:PermissionRequest"}})
            return
        self._started()
        self.agent.write(note, {**self._result(None), "permissionDecision": {
            "decision": "accept", "source": "hook", "reasonType": "hook", "reasonCode": "unknown"}})
        self._ran(decision.get("updatedInput", self.given))

    def _started(self) -> None:
        self.agent.write({"type": "call-started", "toolUseId": self.number, "name": self.tool, "input": self.given})

    def _result(self, denial: str | None) -> Json:
        return {"type": "user", "message": {"role": "user", "content": [{
            "tool_use_id": self.number, "type": "tool_result", "content": "done" if denial is None else denial,
            "is_error": denial is not None}]}}

    def _ran(self, given: Json) -> None:
        self.agent.tell("PostToolUse", tool_name=self.tool, tool_input=given, tool_use_id=self.number, duration_ms=1,
                        tool_response={"stdout": "done", "stderr": "", "interrupted": False})

    # --- somebody at the terminal --------------------------------------------------------------
    def allow_there(self) -> bool:
        """Enter in the terminal's dialog; false when the hook was faster."""
        if not self._win("terminal"):
            return False
        self._started()
        self.agent.write({**self._result(None), "permissionDecision": {
            "decision": "accept", "source": "user_temporary", "grantScope": "once", "reasonCode": "unknown"}})
        self._ran(self.given)
        return True

    def refuse_there(self) -> bool:
        """Esc in the terminal's dialog: Claude Code ends the hook itself."""
        if not self._win("terminal"):
            return False
        self.child.terminate()
        self.agent.write({**self._result(REFUSED), "toolUseResult": "User rejected tool use",
                          "toolDenialKind": "user-rejected"})
        self.agent.tell("Interrupt", source="user", reason="permission_denied", via="terminal")
        return True
