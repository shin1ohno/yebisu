use super::*;
use crate::shell::{
    HerdrKind,
    digest::roster::RosterHost,
    sidebar::{
        AgentRow,
        agent_icon::AgentIcon,
        model::{AgentLine, HostLink},
    },
};

const NOW: Unix = 1_800_000_000;

pub(in crate::shell) fn member(pane: &str, name: &str, status: SidebarStatus) -> Member {
    Member {
        line: AgentLine {
            row: AgentRow {
                identity: AgentIdentity {
                    host: "studio".into(),
                    kind: HerdrKind::Herdr2,
                    pane: pane.into(),
                },
                name: name.into(),
                tab: 1,
                status,
                received: 0,
                icon: AgentIcon::Claude,
            },
            shown: name.into(),
            space: Some("yebisu".into()),
            space_id: None,
        },
        boot: "b".into(),
        generation: 1,
        folder: "/home/owner/src/yebisu".into(),
        said: format!("{name} says"),
        seq: 0,
        lost: None,
    }
}

fn roster(members: Vec<Member>) -> (Roster, Ledger) {
    let host = RosterHost {
        host: "studio".into(),
        kind: HerdrKind::Herdr2,
        link: HostLink::Connected,
        live: true,
    };
    let link = host.key();
    let roster = Roster {
        hosts: vec![host],
        members,
        ..Roster::default()
    };
    let mut ledger = Ledger::default();
    ledger.observe(&link, roster.sights(&link), NOW, true);
    (roster, ledger)
}

fn names(lines: &[Line]) -> Vec<&str> {
    lines.iter().map(|line| line.name.as_str()).collect()
}

#[test]
fn rows_are_grouped_by_need_and_keep_their_order() {
    let (roster, mut ledger) = roster(vec![
        member("t1", "docs", SidebarStatus::Done),
        member("t2", "api", SidebarStatus::NeedsYou),
        member("t3", "build", SidebarStatus::Error),
        member("t4", "calm", SidebarStatus::Working),
        member("t5", "web", SidebarStatus::NeedsYou),
        member("t6", "tests", SidebarStatus::Done),
    ]);
    let all = lines(&roster, &ledger, &[]);
    assert_eq!(names(&all), ["api", "web", "build", "docs", "tests"]);
    // `tests` came up before `docs`, `web` before `api`.
    let order: Vec<_> = ["t6", "t5", "t1", "t2"]
        .iter()
        .filter_map(|pane| roster.members.iter().find(|m| m.id().pane == *pane))
        .map(|member| member.id().clone())
        .collect();
    let all = lines(&roster, &ledger, &order);
    assert_eq!(names(&all), ["web", "api", "build", "tests", "docs"]);
    // One that was on the screen is no news; a question stays.
    ledger.see_all();
    assert_eq!(names(&lines(&roster, &ledger, &order)), ["web", "api"]);
}

#[test]
fn an_agent_of_a_lost_host_is_never_listed_as_news() {
    let mut lost = member("t1", "api", SidebarStatus::NeedsYou);
    let (_, ledger) = roster(vec![lost.clone()]);
    lost.lost = Some(NOW);
    let (roster, _) = roster(vec![lost]);
    assert!(lines(&roster, &ledger, &[]).is_empty());
}

#[test]
fn a_lost_host_says_what_it_reported_last() {
    let members = [
        member("t1", "a", SidebarStatus::NeedsYou),
        member("t2", "b", SidebarStatus::Working),
        member("t3", "c", SidebarStatus::Working),
        member("t4", "d", SidebarStatus::Idle),
    ];
    let all: Vec<&Member> = members.iter().collect();
    assert_eq!(last_known(&all), "4 agents: 1 needed you, 2 worked");
    assert_eq!(last_known(&all[3..]), "1 agent");
    assert_eq!(last_known(&[]), "No agents known");
}

#[test]
fn moments_read_as_a_person_says_them() {
    assert_eq!(clock(NOW, NOW).len(), "09:41".len());
    assert!(clock(NOW - 86_400 * 2, NOW).contains(' '));
    assert!(!clock(NOW - 86_400 * 30, NOW).contains(':'));
    assert_eq!(ago(NOW - 5 * 60, NOW), "5 min ago");
    assert_eq!(ago(NOW - 9 * 3600, NOW), "9 h ago");
    assert_eq!(ago(NOW - 3 * 86_400, NOW), "3 days ago");
}
