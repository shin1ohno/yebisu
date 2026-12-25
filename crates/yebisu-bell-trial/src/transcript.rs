//! The part of Claude Code's transcript that says who decided a call. The
//! shapes are those of version 2.1.358, measured with a pretended model; the
//! format is not documented.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tokio::io::AsyncWriteExt as _;

use crate::book::unix_ms;
use crate::wire::frame::uuid;
use crate::wire::keys::random;
use crate::{Error, Result};

pub struct Transcript {
    path: PathBuf,
    session: String,
}

/// One call of a tool, as the lines about it name it.
#[derive(Clone, Copy)]
pub struct Call<'a> {
    pub id: &'a str,
    pub tool: &'a str,
    pub input: &'a Value,
}

impl Transcript {
    pub fn new(directory: &Path, session: &str) -> Self {
        Self {
            path: directory.join("transcript.jsonl"),
            session: session.to_owned(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Lines written with one call reach the file together.
    async fn write(&self, lines: Vec<Value>) -> Result<()> {
        let mut text = String::new();
        for mut line in lines {
            line["uuid"] = json!(uuid(&random()?));
            line["timestamp"] = json!(iso(unix_ms()));
            line["sessionId"] = json!(self.session);
            line["version"] = json!("2.1.358");
            text.push_str(&line.to_string());
            text.push('\n');
        }
        let work = async {
            let mut file = tokio::fs::File::options()
                .create(true)
                .append(true)
                .open(&self.path)
                .await?;
            file.write_all(text.as_bytes()).await?;
            file.flush().await
        };
        work.await.map_err(|source| Error::File {
            action: "write",
            path: self.path.clone(),
            source,
        })
    }

    /// The model wants to use a tool.
    pub async fn wants(&self, call: Call<'_>) -> Result<()> {
        self.write(vec![json!({
            "type": "assistant", "isSidechain": false,
            "message": { "role": "assistant", "type": "message", "content": [
                { "type": "tool_use", "id": call.id, "name": call.tool, "input": call.input }
            ] },
        })])
        .await
    }

    /// The tool begins to run. This does not say who allowed it.
    pub async fn started(&self, call: Call<'_>) -> Result<()> {
        self.write(vec![json!({
            "type": "call-started", "toolUseId": call.id, "name": call.tool, "input": call.input,
        })])
        .await
    }

    /// The call is over, and the hook had decided it.
    pub async fn hook_decided(&self, call: Call<'_>, denial: Option<&str>) -> Result<()> {
        let decision = if denial.is_some() { "deny" } else { "allow" };
        let note = json!({
            "type": "attachment", "isSidechain": false,
            "attachment": {
                "type": "hook_permission_decision", "decision": decision,
                "toolUseID": call.id, "hookEvent": "PermissionRequest",
            },
        });
        let mut line = result(call, denial);
        line["permissionDecision"] = if denial.is_some() {
            json!({ "decision": "reject", "source": "hook", "reasonType": "hook",
                "reasonCode": "hook:PermissionRequest" })
        } else {
            json!({ "decision": "accept", "source": "hook", "reasonType": "hook",
                "reasonCode": "unknown" })
        };
        if denial.is_some() {
            line["toolDenialKind"] = json!("permission-rule");
        }
        self.write(vec![note, line]).await
    }

    /// The call is over, and a person at the terminal had allowed it.
    pub async fn person_allowed(&self, call: Call<'_>) -> Result<()> {
        let mut line = result(call, None);
        line["permissionDecision"] = json!({
            "decision": "accept", "source": "user_temporary", "grantScope": "once",
            "reasonCode": "unknown",
        });
        self.write(vec![line]).await
    }

    /// Esc at the terminal: this line names no source.
    pub async fn person_refused(&self, call: Call<'_>) -> Result<()> {
        let mut line = result(
            call,
            Some("The user doesn't want to proceed with this tool use."),
        );
        line["toolUseResult"] = json!("User rejected tool use");
        line["toolDenialKind"] = json!("user-rejected");
        self.write(vec![line]).await
    }
}

fn result(call: Call<'_>, denial: Option<&str>) -> Value {
    json!({
        "type": "user", "isSidechain": false,
        "message": { "role": "user", "content": [{
            "tool_use_id": call.id, "type": "tool_result",
            "content": denial.unwrap_or("done"), "is_error": denial.is_some(),
        }] },
    })
}

/// `2026-12-24T10:46:33.912Z`.
pub fn iso(ms: u64) -> String {
    let (days, rest) = (ms / 86_400_000, ms % 86_400_000);
    // Howard Hinnant's civil_from_days, for days after 1970.
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let of_era = shifted % 146_097;
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rest / 3_600_000,
        rest / 60_000 % 60,
        rest / 1000 % 60,
        rest % 1000
    )
}
