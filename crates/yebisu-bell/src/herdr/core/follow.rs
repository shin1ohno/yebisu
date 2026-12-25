//! Follows one run of a herdr-core server. As with Herdr 1, events only wake
//! this task, and the state comes from a fresh `terminal.list`.

use super::{
    link::{Link, Notices},
    wire::{List, Notice, Status, Terminal},
};
use crate::herdr::{
    Error, Result, boot,
    directory::{Directory, Kind, MAX_AGENTS, Seen, Server, Told, key},
    discover::{Contact, Place, shown_place},
};
use crate::source::AgentKey;
use serde_json::json;
use std::{collections::HashMap, convert::Infallible, path::PathBuf, time::Duration};
use tokio::time::Instant;
use yebisu_bell_core::fleet::AgentState;

const GAP: Duration = Duration::from_millis(60);
/// herdr-core sends a heartbeat every 15 seconds.
const SILENCE: Duration = Duration::from_secs(40);
const MAX_ADDRESS: usize = 64;

/// Runs until the server is gone, and says why.
pub(in crate::herdr) async fn run(
    place: &Place,
    directory: &Directory,
    contact: &mut Contact,
) -> Result<Infallible> {
    let boot = boot::of(&place.socket).await?;
    let link = Link {
        socket: &place.socket,
        pid: boot.pid,
    };
    let kind = Kind::Core(link.hello().await?.core.id);
    let mut notices = link.subscribe().await?;
    let mut reports = HashMap::new();
    loop {
        let read_at = Instant::now();
        let list: List = link.call("terminal.list", json!({})).await?;
        reports.retain(|address: &String, _| {
            list.terminals.iter().any(|known| known.address == *address)
        });
        let agents = list
            .terminals
            .iter()
            .filter(|terminal| here(terminal))
            .filter_map(|terminal| {
                let agent = terminal.agent()?;
                let reports = reports.get(&terminal.address).copied().unwrap_or_default();
                let key = key(&kind, &place.session, &boot, &terminal.address);
                Some(seen(terminal, key, agent, reports, &place.session))
            })
            .take(MAX_AGENTS)
            .collect();
        directory.publish(Server {
            kind: kind.clone(),
            session: place.session.clone(),
            boot: boot.clone(),
            socket: place.socket.clone(),
            agents,
        });
        contact.made();
        while !count(&next(&mut notices).await?, &mut reports) {}
        tokio::time::sleep_until(read_at + GAP).await;
        while let Ok(notice) = tokio::time::timeout(Duration::ZERO, notices.next()).await {
            count(&notice?, &mut reports);
        }
    }
}

async fn next(notices: &mut Notices) -> Result<Notice> {
    tokio::time::timeout(SILENCE, notices.next())
        .await
        .map_err(|_| Error::Timeout)?
}

/// Whether a notice can change what is shown. Status reports are counted: a
/// second question can follow the first without any other trace.
fn count(notice: &Notice, reports: &mut HashMap<String, u64>) -> bool {
    match notice.method.as_str() {
        "event" => {}
        "missed" => return true,
        _ => return false,
    }
    let change = &notice.params;
    if change.kind == "status" && change.terminal.len() <= MAX_ADDRESS {
        *reports.entry(change.terminal.clone()).or_default() += 1;
    }
    matches!(
        change.kind.as_str(),
        "created" | "finished" | "foreground" | "lost" | "removed" | "restarted" | "status"
    )
}

/// Live terminals of this machine. Another machine's have a companion of their
/// own; listing them here would ask every question twice.
fn here(terminal: &Terminal) -> bool {
    terminal.state == "live"
        && !terminal.address.contains('/')
        && !terminal.address.is_empty()
        && terminal.address.len() <= MAX_ADDRESS
}

fn seen(terminal: &Terminal, key: AgentKey, name: String, reports: u64, session: &str) -> Seen {
    let status = terminal.effective();
    let foreground = terminal
        .foreground
        .as_ref()
        .map_or("", |program| &program.cwd);
    let folder = [foreground, &terminal.cwd]
        .into_iter()
        .find(|folder| !folder.is_empty())
        .map(PathBuf::from);
    Seen {
        key,
        name,
        place: shown_place(
            session,
            terminal.name.as_deref().unwrap_or_default(),
            folder.as_deref(),
        ),
        state: status.map_or(AgentState::Unknown, state),
        turn: terminal.status_ms.unwrap_or_default(),
        reports,
        told: status.map(|status| Told {
            kind: status.kind.clone(),
            title: status.title.clone(),
            message: status.msg.clone(),
        }),
        folder,
        session: None,
    }
}

fn state(status: &Status) -> AgentState {
    match status.state.as_str() {
        "blocked" => AgentState::Waiting,
        // An agent that stopped with an error has also finished its turn.
        "done" | "error" => AgentState::Finished,
        "idle" => AgentState::Idle,
        "working" => AgentState::Working,
        _ => AgentState::Unknown,
    }
}
