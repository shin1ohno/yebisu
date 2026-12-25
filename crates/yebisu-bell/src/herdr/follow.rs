//! Follows one run of a Herdr 1 server. Its events wake this task; the state
//! itself always comes from a fresh `session.snapshot`, which is one consistent
//! answer of about a millisecond.

use super::{
    Error, Result,
    api::{Agent, Api, Events, Snapshot, Status},
    boot::{self, Boot},
    directory::{Directory, Kind, MAX_AGENTS, Seen, Server, key},
    discover::{Contact, Place, shown_place},
};
use std::{convert::Infallible, path::PathBuf, time::Duration};
use tokio::time::Instant;
use yebisu_bell_core::{card, fleet::AgentState, text};

/// What can add, move or end an agent, besides its status.
const LIFECYCLE: &[&str] = &[
    // keep-sorted start
    "pane.agent_detected",
    "pane.closed",
    "pane.created",
    "pane.exited",
    "pane.moved",
    "workspace.closed",
    "workspace.renamed",
    // keep-sorted end
];
/// Two reads are at least this far apart, so a burst of events costs one.
const GAP: Duration = Duration::from_millis(60);
/// A read without an event, for whatever has none (a changed folder).
const SAFETY: Duration = Duration::from_secs(5);
/// Between reads where events cannot tell. Herdr looks at a followed pane ten
/// times a second itself, so following many costs more than reading all, and on
/// a laptop that goes on day and night. Measured with 0.9.5 and 8 idle agents,
/// wakeups of Herdr per second: 57 when nobody listens, 66 with the lifecycle
/// events, 268 with these and 8 followed panes; 91 with 2 reads and 146 with 5.
const POLL: Duration = Duration::from_millis(200);
/// The same while no agent works or waits. One that begins to is seen a moment
/// later, and it has to work before it can ask.
const IDLE: Duration = Duration::from_secs(1);
/// Panes whose status is followed one by one. Two of them already cost more than
/// reading everything once a second.
const FOLLOWED: usize = 1;
/// Longer names are not Herdr's.
const MAX_PANE: usize = 64;
/// The longest session identifier Herdr records.
const MAX_SESSION: usize = 512;

/// Runs until the server is gone, and says why.
pub(super) async fn run(
    place: &Place,
    directory: &Directory,
    contact: &mut Contact,
) -> Result<Infallible> {
    let boot = boot::of(&place.socket).await?;
    let follower = Follower {
        api: Api {
            socket: &place.socket,
            pid: boot.pid,
        },
        boot: boot.clone(),
        place,
        directory,
    };
    let mut panes = follower.read(contact).await?.panes;
    loop {
        let followed = if panes.len() <= FOLLOWED {
            panes.as_slice()
        } else {
            &[]
        };
        let one_by_one = followed.len() == panes.len();
        let mut events = match follower.api.subscribe(LIFECYCLE, followed).await {
            Ok(events) => Some(events),
            // One pane closed since the read refuses the whole request.
            Err(error) if error.refused("pane_not_found") => {
                tokio::time::sleep(GAP).await;
                panes = follower.read(contact).await?.panes;
                continue;
            }
            Err(error) if error.refused("invalid_request") => None,
            Err(error) => return Err(error),
        };
        // Read after subscribing: nothing watched the time in between.
        loop {
            let read_at = Instant::now();
            let now = follower.read(contact).await?;
            if now.panes != panes {
                panes = now.panes;
                break;
            }
            let pace = match (one_by_one && events.is_some(), now.busy) {
                (true, _) => SAFETY,
                (false, true) => POLL,
                (false, false) => IDLE,
            };
            wait(events.as_mut(), pace, read_at).await?;
        }
    }
}

/// Waits for a reason to read again: an event, or the time. The connection
/// also tells at once when the server ends.
async fn wait(events: Option<&mut Events>, pace: Duration, read_at: Instant) -> Result<()> {
    let Some(events) = events else {
        tokio::time::sleep(pace).await;
        return Ok(());
    };
    match tokio::time::timeout(pace, events.changed()).await {
        Ok(changed) => changed?,
        Err(_) => return Ok(()),
    }
    tokio::time::sleep_until(read_at + GAP).await;
    // Whatever else has arrived by now is covered by the coming read.
    while let Ok(changed) = tokio::time::timeout(Duration::ZERO, events.changed()).await {
        changed?;
    }
    Ok(())
}

/// What one read found.
struct Read {
    /// The panes with agents.
    panes: Vec<String>,
    /// Whether one of them works or waits.
    busy: bool,
}

struct Follower<'a> {
    api: Api<'a>,
    boot: Boot,
    place: &'a Place,
    directory: &'a Directory,
}

impl Follower<'_> {
    /// Publishes the state now.
    async fn read(&self, contact: &mut Contact) -> Result<Read> {
        let snapshot = self.api.snapshot().await?;
        let agents = self.agents(&snapshot);
        let panes = agents.iter().map(|(pane, _)| pane.clone()).collect();
        let is_busy = |seen: &Seen| matches!(seen.state, AgentState::Working | AgentState::Waiting);
        let busy = agents.iter().any(|(_, seen)| is_busy(seen));
        self.directory.publish(Server {
            kind: Kind::Herdr,
            session: self.place.session.clone(),
            boot: self.boot.clone(),
            socket: self.place.socket.clone(),
            agents: agents.into_iter().map(|(_, seen)| seen).collect(),
        });
        contact.made();
        Ok(Read { panes, busy })
    }

    fn agents(&self, snapshot: &Snapshot) -> Vec<(String, Seen)> {
        snapshot
            .agents
            .iter()
            .filter(|agent| !agent.pane_id.is_empty() && agent.pane_id.len() <= MAX_PANE)
            .take(MAX_AGENTS)
            .map(|agent| (agent.pane_id.clone(), self.seen(agent, snapshot)))
            .collect()
    }

    fn seen(&self, agent: &Agent, snapshot: &Snapshot) -> Seen {
        let folder = agent
            .foreground_cwd
            .as_ref()
            .or(agent.cwd.as_ref())
            .map(PathBuf::from);
        let label = snapshot
            .workspaces
            .iter()
            .find(|workspace| workspace.workspace_id == agent.workspace_id)
            .map_or("", |workspace| workspace.label.as_str());
        let name = [&agent.agent, &agent.display_agent]
            .into_iter()
            .flatten()
            .find(|name| !name.is_empty())
            .map_or("agent", String::as_str);
        Seen {
            key: key(
                &Kind::Herdr,
                &self.place.session,
                &self.boot,
                &agent.pane_id,
            ),
            name: text::cut(&text::clean_line(name), card::MAX_NAME).0,
            place: shown_place(&self.place.session, label, folder.as_deref()),
            state: state(agent.agent_status),
            turn: agent.state_change_seq,
            reports: 0,
            told: None,
            folder,
            session: agent
                .agent_session
                .as_ref()
                .filter(|session| session.kind == "id" && session.value.len() <= MAX_SESSION)
                .map(|session| session.value.clone()),
        }
    }
}

const fn state(status: Status) -> AgentState {
    match status {
        Status::Blocked => AgentState::Waiting,
        Status::Done => AgentState::Finished,
        Status::Idle => AgentState::Idle,
        Status::Working => AgentState::Working,
        Status::Unknown => AgentState::Unknown,
    }
}

impl From<Infallible> for Error {
    fn from(never: Infallible) -> Self {
        match never {}
    }
}
