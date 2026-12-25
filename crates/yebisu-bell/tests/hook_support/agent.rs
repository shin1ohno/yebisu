//! Plays the agent: the files a Claude Code session writes, in the form that
//! version 2.1.358 was seen to write them.

use super::{Hook, State};
use serde_json::{Value, json};
use std::{
    fs::OpenOptions,
    io::Write as _,
    path::{Path, PathBuf},
    process::Command,
};

const PID: &str = "4711";

pub struct Agent {
    pub session: String,
    config: State,
    transcript: PathBuf,
}

impl Agent {
    pub fn new() -> Self {
        let config = State::new();
        std::fs::create_dir(config.path().join("sessions")).expect("a directory");
        let session = "11111111-2222-3333-4444-555555555555".to_owned();
        let transcript = config.path().join(format!("{session}.jsonl"));
        std::fs::write(&transcript, "{\"type\":\"mode\",\"mode\":\"normal\"}\n").expect("a file");
        Self {
            session,
            config,
            transcript,
        }
    }

    pub fn transcript(&self) -> &Path {
        &self.transcript
    }

    fn write(&self, line: &Value) {
        self.write_raw(&format!("{line}\n"));
    }

    pub fn write_raw(&self, text: &str) {
        let mut file = OpenOptions::new()
            .append(true)
            .open(&self.transcript)
            .expect("the transcript");
        file.write_all(text.as_bytes()).expect("written");
    }

    /// The input of a hook event about one command.
    pub fn event(&self, name: &str, command: &str) -> Value {
        let mut event = super::event(name, command);
        event["session_id"] = json!(self.session);
        event["transcript_path"] = json!(self.transcript);
        event
    }

    /// The model asks for a call. The real agent writes it down within about
    /// 100 ms of starting the hook, before or after.
    pub fn calls(&self, id: &str, command: &str) {
        let input = json!({"command": command, "description": "質問"});
        self.calls_tool(id, "Bash", &input);
    }

    pub fn calls_tool(&self, id: &str, tool: &str, input: &Value) {
        let block = json!({"type": "tool_use", "id": id, "name": tool, "input": input});
        self.write(&json!({"type": "assistant", "message": {"content": [block]}}));
    }

    pub fn starts(&self, id: &str) {
        self.write(&json!({"type": "call-started", "toolUseId": id, "name": "Bash", "input": {}}));
    }

    /// The agent took the decision of a hook.
    pub fn takes(&self, id: &str, decision: &str) {
        let taken = json!({"type": "hook_permission_decision", "decision": decision,
                           "toolUseID": id, "hookEvent": "PermissionRequest"});
        self.write(&json!({"type": "attachment", "attachment": taken}));
    }

    /// The call ended after somebody else had decided it.
    pub fn ends_by(&self, id: &str, source: &str) {
        let result = json!({"type": "tool_result", "tool_use_id": id, "content": "done"});
        self.write(&json!({"type": "user", "message": {"content": [result]},
                           "permissionDecision": {"decision": "accept", "source": source}}));
    }

    /// "No" or Esc at the terminal.
    pub fn refuses(&self, id: &str) {
        let result =
            json!({"type": "tool_result", "tool_use_id": id, "content": "no", "is_error": true});
        self.write(&json!({"type": "user", "message": {"content": [result]},
                           "toolDenialKind": "user-rejected", "toolDenialByPerson": true}));
    }

    /// What `claude agents` shows for it.
    pub fn says(&self, status: &str) {
        self.says_as(PID, status);
    }

    pub fn says_as(&self, pid: &str, status: &str) {
        let text = json!({"pid": 0, "sessionId": self.session, "status": status}).to_string();
        let file = self.config.path().join(format!("sessions/{pid}.json"));
        // Replaced whole, as Claude Code does it.
        let draft = file.with_extension("tmp");
        std::fs::write(&draft, text).expect("written");
        std::fs::rename(&draft, &file).expect("replaced");
    }

    pub fn command(&self, state: &Path) -> Command {
        self.command_of(&super::program(), state)
    }

    /// The hook of another build of the program.
    pub fn command_of(&self, program: &Path, state: &Path) -> Command {
        let mut command = Hook::command_of(program, state);
        command
            .env("CLAUDE_CONFIG_DIR", self.config.path())
            .env("CLAUDE_CODE_ENTRYPOINT", "cli")
            .env("CLAUDE_PID", PID);
        command
    }

    pub fn hook(&self, state: &Path, input: &Value) -> Hook {
        Hook::start_with(self.command(state), input.to_string().as_bytes())
    }

    /// Asks for permission as the main session does.
    pub fn asks(&self, state: &Path, id: &str, command: &str) -> Hook {
        self.calls(id, command);
        self.hook(state, &self.event("PermissionRequest", command))
    }
}
