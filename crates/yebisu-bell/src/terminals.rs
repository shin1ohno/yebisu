//! An agent's terminal for the open app: its screen, and what a person types.
//!
//! Every call names the terminal by [`AgentKey`], which includes the run of
//! its server. The key is checked against the server that answers and against
//! the terminal itself before each read and each write, so a key that is out
//! of date reaches nothing. Nothing here resizes a terminal.

mod ansi;
mod keys;
mod pace;
mod runs;

use crate::{
    Error, Result,
    herdr::{
        self,
        api::{Api, Method, Pane},
        core::{
            link::Link,
            wire::{Foreground, Status, Terminal},
        },
        directory::{Directory, Kind, Server},
        process,
    },
    origin::{Input, MAX_TEXT, NO_RIGHT, Screen},
    source::{AgentKey, Right},
};
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::{sync::Semaphore, time::Instant};

/// Screens followed at once, over all devices.
const MAX_READERS: usize = 32;
/// The longest a call waits for a change, whatever it asked for.
const MAX_WAIT: Duration = Duration::from_secs(25);
const MAX_KEYS: usize = 64;
const GONE: Error = Error::NotFound("terminal");

/// The terminals of every server in a [`Directory`].
#[derive(Clone, Debug)]
pub struct Terminals {
    directory: Directory,
    typed: Arc<pace::Typed>,
    readers: Arc<Semaphore>,
}

impl Terminals {
    pub fn new(directory: Directory) -> Self {
        Self {
            directory,
            typed: Arc::default(),
            readers: Arc::new(Semaphore::new(MAX_READERS)),
        }
    }

    /// The screen of a terminal. With `since`, waits up to `wait` until its
    /// content differs from that revision; an unchanged screen comes back with
    /// the same revision.
    pub async fn screen(
        &self,
        key: &AgentKey,
        since: Option<u64>,
        wait: Duration,
    ) -> Result<Screen> {
        let _reader = self
            .readers
            .try_acquire()
            .map_err(|_| Error::Unsupported("too many screens are open"))?;
        let deadline = Instant::now() + wait.min(MAX_WAIT);
        let mut pace = self.typed.pace(key);
        loop {
            let screen = runs::screen(&self.read(key).await?);
            if since != Some(screen.rev) || Instant::now() >= deadline {
                return Ok(screen);
            }
            tokio::select! {
                () = pace.wait() => {}
                () = tokio::time::sleep_until(deadline) => {}
            }
        }
    }

    /// Types what a person typed in the open app, as long as its device has the
    /// `right` to it.
    pub async fn input(&self, key: &AgentKey, input: &Input, right: &Right) -> Result<()> {
        match input {
            Input::Keys(names) => {
                let valid = !names.is_empty()
                    && names.len() <= MAX_KEYS
                    && names.iter().all(|name| keys::valid(name));
                if !valid {
                    return Err(Error::Unsupported("those keys cannot be sent"));
                }
            }
            Input::Text(text) => {
                let typed = |character: char| !character.is_control() || character == '\n';
                if text.is_empty() || text.len() > MAX_TEXT || !text.chars().all(typed) {
                    return Err(Error::Unsupported("that text cannot be typed"));
                }
            }
        }
        let server = self.directory.server_of(key).ok_or(GONE)?;
        match (key, &server.kind) {
            (AgentKey::Herdr { pane, .. }, Kind::Herdr) => {
                herdr_input(&server, pane, input, right).await
            }
            (AgentKey::Core { address, .. }, Kind::Core(_)) => {
                core_input(&server, address, input, right).await
            }
            _ => Err(GONE),
        }?;
        self.typed.typed(key);
        Ok(())
    }

    /// The folder an agent works in, as its server knows it.
    pub fn folder(&self, key: &AgentKey) -> Option<PathBuf> {
        let server = self.directory.server_of(key)?;
        server.agent(key)?.folder.clone()
    }

    /// The screen's text with its colors.
    async fn read(&self, key: &AgentKey) -> Result<String> {
        let server = self.directory.server_of(key).ok_or(GONE)?;
        match (key, &server.kind) {
            (AgentKey::Herdr { pane, .. }, Kind::Herdr) => {
                let api = api(&server);
                let found = agent_pane(&api, pane).await?;
                // `visible` follows the desktop's scroll position; `recent` is
                // always the bottom, where an agent asks.
                let scrolled = found
                    .scroll
                    .filter(|scroll| scroll.offset_from_bottom > 0 && scroll.viewport_rows > 0);
                let how = match scrolled {
                    Some(scroll) => {
                        let lines = scroll.viewport_rows.min(500);
                        json!({"source": "recent", "format": "ansi", "lines": lines})
                    }
                    None => json!({"source": "visible", "format": "ansi"}),
                };
                api.read(pane, how).await.map_err(outward)
            }
            (AgentKey::Core { address, .. }, Kind::Core(_)) => {
                let link = link(&server);
                let terminal = live(&link, address).await?;
                link.screen(address, terminal.cols, terminal.rows)
                    .await
                    .map_err(outward)
            }
            _ => Err(GONE),
        }
    }

    /// What the bottom of the screen says, without styles.
    pub(crate) async fn text(&self, key: &AgentKey) -> Result<String> {
        #[derive(serde::Deserialize)]
        struct Read {
            text: String,
        }
        let server = self.directory.server_of(key).ok_or(GONE)?;
        match (key, &server.kind) {
            // The text Herdr itself decides by: the bottom, wherever the
            // desktop has scrolled to.
            (AgentKey::Herdr { pane, .. }, Kind::Herdr) => api(&server)
                .read(pane, json!({"source": "detection"}))
                .await
                .map_err(outward),
            (AgentKey::Core { address, .. }, Kind::Core(_)) => link(&server)
                .call::<Read>("terminal.read", json!({"terminal": address}))
                .await
                .map(|read| read.text)
                .map_err(outward),
            _ => Err(GONE),
        }
    }

    /// Whether the agent is blocked at this moment, and by what.
    pub(crate) async fn blocked(&self, key: &AgentKey) -> Result<Option<Blocked>> {
        let server = self.directory.server_of(key).ok_or(GONE)?;
        match (key, &server.kind) {
            (AgentKey::Herdr { pane, .. }, Kind::Herdr) => {
                let explained = api(&server).explain(pane).await.map_err(outward)?;
                let rule = explained.matched_rule.map(|rule| rule.id);
                Ok(if explained.state == "blocked" {
                    Some(Blocked::Rule(rule.unwrap_or_default()))
                } else {
                    explained.skip_state_update.then_some(Blocked::Covered)
                })
            }
            (AgentKey::Core { address, .. }, Kind::Core(_)) => {
                let terminal = live(&link(&server), address).await?;
                Ok(terminal
                    .effective()
                    .filter(|status| status.state == "blocked")
                    .cloned()
                    .map(Blocked::Said))
            }
            _ => Err(GONE),
        }
    }
}

/// Why an agent is blocked, as its server knows it.
#[derive(Clone, Debug)]
pub(crate) enum Blocked {
    /// The name of the Herdr 1 rule that matched the screen.
    Rule(String),
    /// The agent's own report.
    Said(Status),
    /// Something else is on the screen now, such as a transcript or a menu,
    /// and Herdr keeps the state from before.
    Covered,
}

fn api(server: &Server) -> Api<'_> {
    Api {
        socket: &server.socket,
        pid: server.boot.pid,
    }
}

fn link(server: &Server) -> Link<'_> {
    Link {
        socket: &server.socket,
        pid: server.boot.pid,
    }
}

/// `pane` under exactly this name, with an agent in it. A pane that moved
/// answers to its old name too, but is listed under another.
async fn agent_pane(api: &Api<'_>, pane: &str) -> Result<Pane> {
    let found = api.pane(pane).await.map_err(outward)?;
    if found.pane_id != pane || found.agent.is_none() {
        return Err(GONE);
    }
    Ok(found)
}

/// The terminal at `address`, with an agent in it.
async fn live(link: &Link<'_>, address: &str) -> Result<Terminal> {
    let terminal: Terminal = link
        .call("terminal.get", json!({"terminal": address}))
        .await
        .map_err(outward)?;
    if terminal.address != address || terminal.state != "live" || terminal.agent().is_none() {
        return Err(GONE);
    }
    Ok(terminal)
}

async fn herdr_input(server: &Server, pane: &str, input: &Input, right: &Right) -> Result<()> {
    let api = api(server);
    agent_pane(&api, pane).await?;
    // Only this call makes Herdr look whether the agent's process is still
    // there; the pane itself says so up to half a second longer. A key meant
    // for an agent must not reach the shell underneath.
    let press = async |keys: &[String]| {
        may(right)?;
        api.call(Method::AgentSendKeys, json!({"target": pane, "keys": keys}))
            .await
            .map(drop)
            .map_err(outward)
    };
    match input {
        Input::Keys(keys) => press(keys).await,
        Input::Text(text) => {
            // No keys: only the check. The call for text has none.
            press(&[]).await?;
            may(right)?;
            let params = json!({"pane_id": pane, "text": text, "keys": []});
            let sent = api.call(Method::PaneSendInput, params).await;
            sent.map(drop).map_err(outward)
        }
    }
}

async fn core_input(server: &Server, address: &str, input: &Input, right: &Right) -> Result<()> {
    let strokes = match input {
        Input::Text(_) => Vec::new(),
        // Every name is understood before the first key is pressed.
        Input::Keys(names) => names
            .iter()
            .map(|name| keys::stroke(name))
            .collect::<Option<_>>()
            .ok_or(Error::Unsupported("those keys cannot be sent"))?,
    };
    let link = link(server);
    let terminal = live(&link, address).await?;
    let size = (terminal.cols, terminal.rows);
    let mut typist = link.typist(address, size).await.map_err(outward)?;
    let typed = async {
        if let Input::Text(text) = input {
            still_live(&terminal).await?;
            may(right)?;
            return typist.paste(text).await.map_err(outward);
        }
        let modes = typist.modes();
        for (number, stroke) in strokes.iter().enumerate() {
            if number > 0 {
                tokio::time::sleep(keys::GAP).await;
            }
            still_live(&terminal).await?;
            may(right)?;
            if let Some(bytes) = stroke.bytes(modes) {
                typist.send(&bytes).await.map_err(outward)?;
            } else {
                let params = json!({"terminal": address, "keys": [stroke.name()]});
                let pressed = link.call::<Value>("terminal.keys", params).await;
                pressed.map_err(outward)?;
            }
        }
        Ok(())
    };
    let typed = typed.await;
    // Also when it stopped halfway: only then has the core taken all of it, and
    // nothing of it is still to come.
    typist.close().await.map_err(outward)?;
    typed
}

/// The last look before anything is typed. Every other one may take a while.
fn may(right: &Right) -> Result<()> {
    right.holds().then_some(()).ok_or(NO_RIGHT)
}

/// Whether the agent that [`live`] found is there at this moment. The core
/// looks only twice a second and believes until then that an agent still runs
/// which has ended, so the last look before each key is our own. What is typed
/// for an agent must not reach the shell underneath.
async fn still_live(terminal: &Terminal) -> Result<()> {
    // Nothing looked yet at a terminal that has just started; its first
    // program is in front, or none that is known.
    let said = terminal.foreground.clone().or_else(|| {
        Some(Foreground {
            argv: terminal.argv.clone(),
            cwd: terminal.cwd.clone(),
            name: String::new(),
            pid: terminal.pid?,
        })
    });
    let foreground = process::in_front(&said.ok_or(GONE)?).await;
    let foreground = Some(foreground.ok_or(GONE)?);
    let now = Terminal {
        foreground,
        ..terminal.clone()
    };
    now.agent().map(drop).ok_or(GONE)
}

/// A server that says it has no such terminal, and one that is no longer the
/// one the key names, both mean that the terminal is gone.
fn outward(error: herdr::Error) -> Error {
    let gone = [
        "agent_not_found",
        "agent_not_ready",
        "finished",
        "not_found",
        "pane_not_found",
    ]
    .iter()
    .any(|word| error.refused(word));
    if gone || error.nobody_home() || matches!(error, herdr::Error::Replaced) {
        return GONE;
    }
    Error::Herdr(error)
}

#[cfg(test)]
#[path = "terminals/runs_tests.rs"]
mod tests;
