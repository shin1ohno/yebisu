"""What differs between the recorded CLIs: configuration, command line, answers, results."""

import glob
import json
import os
import re

HOME = "/home/dev"
HOOKS = "/rec-data/hooks"
BASE_ENV = {
    "HOME": HOME,
    "USER": "dev",
    "SHELL": "/bin/bash",
    "TERM": "xterm-256color",
    "COLORTERM": "truecolor",
    "LANG": "C.UTF-8",
    "EDITOR": "vi",
    "REC_LOG": "/rec-data/shim.log",
}


def hook_command(mode):
    return f"python3 -I /rec/ask_hook.py {HOOKS} {mode}"


def write_json(path, value):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        json.dump(value, f, ensure_ascii=False, indent=1)


class Claude:
    name = "claude"
    note_events = ("PostToolUse", "PostToolUseFailure", "PermissionDenied")

    def __init__(self, spec):
        self.spec = spec
        self.new = tuple(int(x) for x in spec["version"].split(".")) >= (2, 1, 100)

    def prepare(self, repo):
        spec, hooks = self.spec, {}
        timeout = spec.get("hook_timeout", 3600)
        # Identical commands run only once, so a second hook gets another word at its end.
        ask = [
            {"type": "command", "command": hook_command("ask") + " again" * n, "timeout": timeout}
            for n in range(spec.get("hook_count", 1))
        ]
        if spec.get("hooks", "pr") != "none":
            hooks["PermissionRequest"] = [{"matcher": "*", "hooks": ask}]
        if spec.get("hooks") == "full":
            for event in ("PostToolUse", "PostToolUseFailure")[: 2 if self.new else 1]:
                hooks[event] = [
                    {"matcher": "*", "hooks": [{"type": "command", "command": hook_command("note"), "timeout": 10}]}
                ]
        project = {
            "hasTrustDialogAccepted": not spec.get("untrusted"),
            "projectOnboardingSeenCount": 9,
            "hasCompletedProjectOnboarding": True,
            "allowedTools": [],
        }
        if spec.get("mcp"):
            project["mcpServers"] = {
                "tracker": {"type": "stdio", "command": "python3", "args": ["-I", "/rec/mcp_tracker.py"], "env": {}}
            }
        write_json(
            f"{HOME}/.claude.json",
            {
                "hasCompletedOnboarding": True,
                "theme": spec.get("theme", "dark"),
                "numStartups": 30,
                "autoUpdates": False,
                "lastOnboardingVersion": spec["version"],
                "lastReleaseNotesSeen": spec["version"],
                "tipsHistory": {},
                "projects": {repo: project},
            },
        )
        write_json(
            f"{HOME}/.claude/settings.json", {"hooks": hooks, "skipWebFetchPreflight": True, **spec.get("settings", {})}
        )

    def argv(self):
        argv = [
            f"/agents/claude-{self.spec['version']}/node_modules/.bin/claude",
            "--permission-mode",
            self.spec.get("mode", "default"),
        ]
        return argv + self.spec.get("args", []) + [self.spec["prompt"]]

    def env(self):
        return {
            **BASE_ENV,
            "ANTHROPIC_BASE_URL": "http://127.0.0.1:8940",
            "ANTHROPIC_AUTH_TOKEN": "dummy",
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1",
            "DISABLE_AUTOUPDATER": "1",
            **self.spec.get("env", {}),
        }

    def transcripts(self):
        return sorted(
            glob.glob(f"{HOME}/.claude/projects/*/*.jsonl")
            + glob.glob(f"{HOME}/.claude/projects/*/*/subagents/*.jsonl")
        )

    @staticmethod
    def hook_out(answer):
        decision = {"behavior": answer["do"]}
        for key in ("message", "interrupt", "updatedInput", "updatedPermissions"):
            if key in answer:
                decision[key] = answer[key]
        return json.dumps(
            {"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": decision}}, ensure_ascii=False
        )

    @staticmethod
    def result_id(result):
        return result.get("tool_use_id")

    @staticmethod
    def outcome(result):
        text = result.get("content")
        if isinstance(text, list):
            text = "\n".join(p.get("text", "") for p in text)
        text = text or ""
        for mark, name in (
            ("The user doesn't want to proceed", "denied"),
            ("The user doesn't want to take this action", "denied"),
            ("Permission for this tool use was denied", "denied"),
            ("The user wants to clarify", "clarify"),
            ("Request interrupted", "interrupted"),
            ("InputValidationError", "invalid_input"),
            ("failed schema validation", "bad_hook_answer"),
            ("has answered your questions", "answered"),
            ("questions have been answered", "answered"),
            ("The user answered", "answered"),
            ("User has approved your plan", "plan_approved"),
            ("has approved the plan", "plan_approved"),
            ("Tool permission request failed", "ask_failed"),
        ):
            if mark in text:
                return (
                    "denied_with_message"
                    if name == "denied" and re.search(r"the user said|To tell you how to proceed", text)
                    else name
                ), text
        return ("ran_with_error" if result.get("is_error") else "ran"), text


class Codex:
    name = "codex"
    note_events = ()

    def __init__(self, spec):
        self.spec = spec

    def prepare(self, repo):
        spec = self.spec
        lines = [
            f'model = "{spec.get("model", "gpt-5-codex")}"',
            'model_provider = "mock"',
            f'approval_policy = "{spec.get("approval", "on-request")}"',
            f'sandbox_mode = "{spec.get("sandbox", "workspace-write")}"',
            "check_for_update_on_startup = false",
            'cli_auth_credentials_store = "file"',
            *spec.get("config", []),
            "[model_providers.mock]",
            'name = "mock"',
            'base_url = "http://127.0.0.1:8940/v1"',
            'wire_api = "responses"',
            f'[projects."{repo}"]',
            f'trust_level = "{"untrusted" if spec.get("untrusted") else "trusted"}"',
            "[tui]",
            "screen_reader_detection_done = true",
            "[notice]",
            "hide_full_access_warning = true",
            '"hide_gpt-5.1-codex-max_migration_prompt" = true',
            "hide_gpt5_1_migration_prompt = true",
        ]
        if spec.get("mcp"):
            lines += ["[mcp_servers.tracker]", 'command = "python3"', 'args = ["-I", "/rec/mcp_tracker.py"]']
        features = spec.get("features", [])
        if features:
            lines += ["[features]", *features]
        if spec.get("hooks", "pr") != "none":
            write_json(
                f"{HOME}/.codex/hooks.json",
                {
                    "hooks": {
                        "PermissionRequest": [
                            {
                                "matcher": "*",
                                "hooks": [
                                    {
                                        "type": "command",
                                        "command": hook_command("ask"),
                                        "timeout": spec.get("hook_timeout", 3600),
                                    }
                                ],
                            }
                        ]
                    }
                },
            )
            if spec.get("trust_state"):
                lines.append(spec["trust_state"])
        os.makedirs(f"{HOME}/.codex", exist_ok=True)
        with open(f"{HOME}/.codex/config.toml", "w") as f:
            f.write("\n".join(lines) + "\n")

    def argv(self):
        return [
            f"/agents/codex-{self.spec['version']}/node_modules/.bin/codex",
            *self.spec.get("args", []),
            self.spec["prompt"],
        ]

    def env(self):
        return {**BASE_ENV, "CODEX_HOME": f"{HOME}/.codex", **self.spec.get("env", {})}

    def transcripts(self):
        return sorted(glob.glob(f"{HOME}/.codex/sessions/*/*/*/rollout-*.jsonl"))

    @staticmethod
    def hook_out(answer):
        decision = {"behavior": answer["do"]}
        if "message" in answer:
            decision["message"] = answer["message"]
        return json.dumps(
            {"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": decision}}, ensure_ascii=False
        )

    @staticmethod
    def result_id(result):
        return result.get("call_id")

    @staticmethod
    def outcome(result):
        text = result.get("output")
        if isinstance(text, dict):
            text = text.get("content", "")
        if isinstance(text, list):
            text = "\n".join(p.get("text", "") for p in text)
        text = text or ""
        low = text.lower()
        if text.startswith("plan "):
            return ("plan_approved" if text.startswith("plan implemented") else "denied_with_message"), text
        if '"answers"' in text:
            return "answered", text
        if "aborted by user" in low or "turn aborted" in low:
            return "interrupted", text
        if (
            "rejected by user" in low
            or "denied" in low
            and "permission denied" not in low
            or "user rejected" in low
            or "rejected(" in low
            or "declined" in low
            or "blocked by" in low
        ):
            return "denied", text
        if "unsupported call" in low or "failed to parse function arguments" in low:
            return "invalid_input", text
        m = re.search(r"exit(?:ed with)? code (\d+)|Exit code: (\d+)|\"exit_code\":(\d+)", text)
        if m:
            return ("ran" if next(g for g in m.groups() if g) == "0" else "ran_with_error"), text
        return "ran", text


AGENTS = {"claude": Claude, "codex": Codex}
