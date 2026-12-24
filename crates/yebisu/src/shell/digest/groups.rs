//! The rows of the summary: what each agent has to say, by need. Plain data.
use super::{
    ledger::{Ledger, News, Unix},
    roster::{Member, Roster},
};
use crate::shell::{sidebar::AgentIdentity, sidebar_status::SidebarStatus};
use chrono::{Local, TimeZone as _};

/// One agent of the summary.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Line {
    pub(crate) id: AgentIdentity,
    pub(crate) news: News,
    pub(crate) name: String,
    pub(crate) said: String,
    pub(crate) space: Option<String>,
    /// When it began, if this iPad was connected then.
    pub(crate) since: Option<Unix>,
}

impl News {
    pub(crate) const ALL: [Self; 3] = [Self::Waits, Self::Failed, Self::Finished];

    pub(crate) const fn heading(self) -> &'static str {
        match self {
            Self::Waits => "WAITING FOR YOU",
            Self::Failed => "FAILED",
            Self::Finished => "FINISHED",
        }
    }

    /// The same state as the lists name and colour it.
    pub(crate) const fn status(self) -> SidebarStatus {
        match self {
            Self::Waits => SidebarStatus::NeedsYou,
            Self::Failed => SidebarStatus::Error,
            Self::Finished => SidebarStatus::Done,
        }
    }

    /// "3 failed" in the heading of the page.
    pub(crate) const fn verb(self) -> &'static str {
        match self {
            Self::Waits => "waiting",
            Self::Failed => "failed",
            Self::Finished => "finished",
        }
    }
}

/// Every agent that waits, failed or finished without having been on the
/// screen since: by need, then in `order`, then as AGENTS lists them.
pub(crate) fn lines(roster: &Roster, ledger: &Ledger, order: &[AgentIdentity]) -> Vec<Line> {
    let mut lines: Vec<Line> = roster
        .members
        .iter()
        .filter(|member| member.lost.is_none())
        .filter_map(|member| {
            let entry = ledger.get(member.id())?;
            let news = entry.news?;
            (news == News::Waits || !entry.seen).then(|| Line {
                id: member.id().clone(),
                news,
                name: member.line.shown.clone(),
                said: member.said.clone(),
                space: member.line.space.clone(),
                since: entry.since,
            })
        })
        .collect();
    lines.sort_by_key(|line| {
        let at = order.iter().position(|id| *id == line.id);
        (line.news, at.unwrap_or(usize::MAX))
    });
    lines
}

/// What a lost host reported last: "10 agents: 2 needed you, 1 failed".
pub(crate) fn last_known(members: &[&Member]) -> String {
    let count = |status| {
        let mut n = 0;
        for member in members {
            n += usize::from(member.line.row.status == status);
        }
        n
    };
    let agents = match members.len() {
        0 => return "No agents known".into(),
        1 => "1 agent".to_owned(),
        n => format!("{n} agents"),
    };
    let parts: Vec<String> = [
        (count(SidebarStatus::NeedsYou), "needed you"),
        (count(SidebarStatus::Error), "failed"),
        (count(SidebarStatus::Working), "worked"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, what)| format!("{n} {what}"))
    .collect();
    if parts.is_empty() {
        agents
    } else {
        format!("{agents}: {}", parts.join(", "))
    }
}

/// A moment as the owner reads it: "09:41", "Thu 23:12", "3 Dec".
pub(crate) fn clock(at: Unix, now: Unix) -> String {
    let local = |at: Unix| Local.timestamp_opt(i64::try_from(at).ok()?, 0).single();
    let Some((then, today)) = local(at).zip(local(now)) else {
        return String::new();
    };
    let days = (today.date_naive() - then.date_naive()).num_days();
    let form = match days {
        ..=0 => "%H:%M",
        1..=6 => "%a %H:%M",
        _ => "%-d %b",
    };
    then.format(form).to_string()
}

/// "9 h ago", for an absence.
pub(crate) fn ago(at: Unix, now: Unix) -> String {
    match now.saturating_sub(at) / 60 {
        minutes @ 0..60 => format!("{minutes} min ago"),
        minutes @ 60..2880 => format!("{} h ago", minutes / 60),
        minutes => format!("{} days ago", minutes / 1440),
    }
}

#[cfg(test)]
#[path = "groups_tests.rs"]
pub(in crate::shell) mod checks;
