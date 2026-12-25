//! AGENTS under headings (Settings › Sidebar › Group agents). The list is
//! already in its order; a group keeps it, so the agent that waits is first
//! in its group too.
use super::model::{AgentLine, HostEntry};
use crate::{hosts::HostName, settings::agent_groups::AgentGroups};

/// One heading and its agents; no heading with `AgentGroups::None`.
pub(crate) type Groups = Vec<(Option<String>, Vec<AgentLine>)>;

/// Machines come in the Hosts order; the other groups by their first agent.
pub(crate) fn group(
    lines: Vec<AgentLine>,
    by: AgentGroups,
    hosts: &[HostEntry],
    name: impl Fn(&str) -> HostName,
) -> Groups {
    if by == AgentGroups::None {
        return if lines.is_empty() {
            Vec::new()
        } else {
            vec![(None, lines)]
        };
    }
    let mut groups: Groups = Vec::new();
    let mut lines = lines;
    if by == AgentGroups::Machine {
        let rank = |line: &AgentLine| hosts.iter().position(|h| h.host == line.row.identity.host);
        lines.sort_by_key(|line| rank(line).unwrap_or(usize::MAX));
    }
    for line in lines {
        let host = name(&line.row.identity.host);
        let heading = match by {
            AgentGroups::Machine => host.to_string(),
            AgentGroups::Name => {
                let before = line.shown.split_once(':').map(|(before, _)| before.trim());
                let before = before.filter(|before| !before.is_empty());
                before.unwrap_or(line.shown.as_str()).to_owned()
            }
            AgentGroups::Space | AgentGroups::None => line.place(&host),
        };
        match groups
            .iter_mut()
            .find(|(known, _)| known.as_deref() == Some(heading.as_str()))
        {
            Some((_, agents)) => agents.push(line),
            None => groups.push((Some(heading), vec![line])),
        }
    }
    groups
}
