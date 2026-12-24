//! Herdr 1's public interface: one JSON line, one request per connection. The
//! methods used here neither focus nor resize anything.

use super::{Error, Result, boot, error::Code, lines::Lines};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use tokio::{io::AsyncWriteExt as _, net::UnixStream};

/// Longer than the five seconds Herdr itself waits for its main loop.
const TIMEOUT: Duration = Duration::from_secs(6);
/// The longest answer read. A session of a hundred panes is about 100 KiB.
const MAX_ANSWER: usize = 4 * 1024 * 1024;

/// The methods this program calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    // keep-sorted start
    AgentExplain,
    AgentGet,
    AgentSendKeys,
    EventsSubscribe,
    PaneGet,
    PaneProcessInfo,
    PaneRead,
    PaneSendInput,
    SessionSnapshot,
    // keep-sorted end
}

impl Method {
    pub const fn name(self) -> &'static str {
        match self {
            Self::AgentExplain => "agent.explain",
            Self::AgentGet => "agent.get",
            Self::AgentSendKeys => "agent.send_keys",
            Self::EventsSubscribe => "events.subscribe",
            Self::PaneGet => "pane.get",
            Self::PaneProcessInfo => "pane.process_info",
            Self::PaneRead => "pane.read",
            Self::PaneSendInput => "pane.send_input",
            Self::SessionSnapshot => "session.snapshot",
        }
    }
}

/// What an agent does, in Herdr's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Blocked,
    /// Finished, and nobody has looked at it.
    Done,
    Idle,
    Working,
    #[serde(other)]
    Unknown,
}

/// `session.snapshot`, the fields used here.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Snapshot {
    #[serde(default)]
    pub workspaces: Vec<Workspace>,
    #[serde(default)]
    pub agents: Vec<Agent>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Workspace {
    pub workspace_id: String,
    #[serde(default)]
    pub label: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Agent {
    pub pane_id: String,
    pub workspace_id: String,
    pub agent_status: Status,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub display_agent: Option<String>,
    #[serde(default)]
    pub state_change_seq: u64,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub foreground_cwd: Option<String>,
    /// Reported by Herdr's own integration for some agents.
    #[serde(default)]
    pub agent_session: Option<AgentSession>,
}

/// The agent's own session, by identifier (`id`) or file (`path`).
#[derive(Clone, Debug, Deserialize)]
pub struct AgentSession {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub value: String,
}

/// `pane.get`, the fields used here.
#[derive(Clone, Debug, Deserialize)]
pub struct Pane {
    pub pane_id: String,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub scroll: Option<Scroll>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Scroll {
    #[serde(default)]
    pub offset_from_bottom: u64,
    #[serde(default)]
    pub viewport_rows: u64,
}

/// `agent.explain`: why Herdr believes the state it shows.
#[derive(Clone, Debug, Deserialize)]
pub struct Explain {
    #[serde(default)]
    pub state: String,
    /// The screen shows something else, such as a transcript or a menu, and
    /// Herdr keeps the state it had.
    #[serde(default)]
    pub skip_state_update: bool,
    #[serde(default)]
    pub matched_rule: Option<Rule>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Rule {
    #[serde(default)]
    pub id: String,
}

/// One run of a Herdr 1 server. A call that another run would answer fails
/// before anything is sent.
#[derive(Clone, Copy, Debug)]
pub struct Api<'a> {
    pub socket: &'a Path,
    pub pid: i32,
}

impl Api<'_> {
    /// Connects and writes at once: Herdr sleeps 100 ms when it finds a
    /// connection without a request.
    async fn open(&self, method: Method, params: Value) -> Result<Lines<UnixStream>> {
        let mut stream = boot::connect(self.socket).await?;
        if boot::peer(&stream)? != self.pid {
            return Err(Error::Replaced);
        }
        let mut line =
            json!({"id": "yebisu-bell", "method": method.name(), "params": params}).to_string();
        line.push('\n');
        stream.write_all(line.as_bytes()).await?;
        Ok(Lines::new(stream, MAX_ANSWER))
    }

    pub async fn call(&self, method: Method, params: Value) -> Result<Value> {
        let exchange = async {
            let mut lines = self.open(method, params).await?;
            result(&lines.next().await?.ok_or(Error::Closed)?)
        };
        tokio::time::timeout(TIMEOUT, exchange)
            .await
            .map_err(|_| Error::Timeout)?
    }

    /// [`Api::call`], and the part of its result under `field`.
    async fn part<T: DeserializeOwned>(
        &self,
        method: Method,
        params: Value,
        field: &str,
    ) -> Result<T> {
        let mut result = self.call(method, params).await?;
        serde_json::from_value(result.get_mut(field).map_or(Value::Null, Value::take))
            .map_err(|_| Error::Response("an answer of another shape"))
    }

    pub async fn snapshot(&self) -> Result<Snapshot> {
        self.part(Method::SessionSnapshot, json!({}), "snapshot")
            .await
    }

    pub async fn pane(&self, pane: &str) -> Result<Pane> {
        self.part(Method::PaneGet, json!({"pane_id": pane}), "pane")
            .await
    }

    /// The first process of a pane, which is its shell.
    pub async fn root(&self, pane: &str) -> Result<i32> {
        #[derive(Deserialize)]
        struct Info {
            shell_pid: i32,
        }
        let params = json!({"pane_id": pane});
        let info: Info = self
            .part(Method::PaneProcessInfo, params, "process_info")
            .await?;
        Ok(info.shell_pid)
    }

    pub async fn explain(&self, pane: &str) -> Result<Explain> {
        self.part(Method::AgentExplain, json!({"target": pane}), "explain")
            .await
    }

    /// `pane.read` with these parameters besides the pane.
    pub async fn read(&self, pane: &str, how: Value) -> Result<String> {
        #[derive(Deserialize)]
        struct Read {
            text: String,
        }
        let mut params = how;
        params["pane_id"] = json!(pane);
        let read: Read = self.part(Method::PaneRead, params, "read").await?;
        Ok(read.text)
    }

    /// Follows these event types, and the status of these panes.
    pub async fn subscribe(&self, kinds: &[&str], panes: &[String]) -> Result<Events> {
        let subscriptions: Vec<Value> = kinds
            .iter()
            .map(|kind| json!({"type": kind}))
            .chain(
                panes
                    .iter()
                    .map(|pane| json!({"type": "pane.agent_status_changed", "pane_id": pane})),
            )
            .collect();
        let start = async {
            let params = json!({"subscriptions": subscriptions});
            let mut lines = self.open(Method::EventsSubscribe, params).await?;
            result(&lines.next().await?.ok_or(Error::Closed)?)?;
            Ok(Events(lines))
        };
        tokio::time::timeout(TIMEOUT, start)
            .await
            .map_err(|_| Error::Timeout)?
    }
}

/// An open subscription. Its events only say that something changed: they
/// carry no sequence, so the state is read again.
pub struct Events(Lines<UnixStream>);

impl Events {
    /// Waits for the next event. May be dropped while it waits.
    pub async fn changed(&mut self) -> Result<()> {
        let line = self.0.next().await?.ok_or(Error::Closed)?;
        // An error line ends a subscription, for example `events_lost`.
        result(&line).map(drop)
    }
}

/// The result of an answer line, or the server's refusal.
fn result(line: &[u8]) -> Result<Value> {
    let mut answer: Value =
        serde_json::from_slice(line).map_err(|_| Error::Response("a line that is not JSON"))?;
    match answer.get("error").filter(|error| !error.is_null()) {
        Some(error) => Err(Error::Refused(Code::new(
            error.get("code").and_then(Value::as_str).unwrap_or(""),
        ))),
        None => Ok(answer.get_mut("result").map_or(Value::Null, Value::take)),
    }
}
