use super::{groups::checks::member, roster::RosterHost, *};

const NOW: Unix = 1_800_000_000;

fn roster(live: bool, members: Vec<Member>) -> Roster {
    let link = if live {
        HostLink::Connected
    } else {
        HostLink::Connecting
    };
    Roster {
        hosts: vec![RosterHost {
            host: "studio".into(),
            kind: HerdrKind::Herdr2,
            link,
            live,
        }],
        members,
        ..Roster::default()
    }
}

fn link() -> Link {
    ("studio".into(), HerdrKind::Herdr2)
}

#[test]
fn a_lost_link_keeps_what_it_listed_and_says_since_when() {
    let mut state = DigestState::default();
    let at = Instant::now();
    let agents = || vec![member("t1", "api", SidebarStatus::NeedsYou)];
    state.follow(roster(true, agents()), NOW, at);
    assert_eq!(state.count(), 1);
    // Nothing was drawn for ten minutes; then the link ends.
    state.follow(roster(false, Vec::new()), NOW + 600, at);
    assert_eq!(state.known[&link()].len(), 1);
    assert_eq!(state.ledger.live[&link()], NOW + 600);
    assert_eq!(state.count(), 0);
    // A dial that takes long makes the host unreachable, and it stays so.
    assert!(state.down.is_empty());
    state.follow(roster(false, Vec::new()), NOW + 608, at + DIALING);
    assert!(state.down.contains(&link()));
    // The time it was last live does not move while it is lost.
    assert_eq!(state.ledger.live[&link()], NOW + 600);
    state.follow(roster(true, agents()), NOW + 700, at + DIALING);
    assert!(state.down.is_empty() && state.known.is_empty());
}

#[test]
fn nobody_looks_after_five_minutes_without_a_touch() {
    let at = Instant::now();
    let state = DigestState {
        acted: Some(at),
        ..DigestState::default()
    };
    assert!(state.present(at));
    assert!(!state.present(at + PRESENT));
    assert!(!DigestState::default().present(at));
}

#[test]
fn a_deleted_host_leaves_nothing() {
    let mut state = DigestState::default();
    let at = Instant::now();
    let agents = vec![member("t1", "api", SidebarStatus::Done)];
    state.follow(roster(true, agents), NOW, at);
    state.recent = vec![state.roster.members[0].id().clone()];
    state.follow(roster(false, Vec::new()), NOW, at);
    state.forget_host("studio");
    assert!(state.known.is_empty() && state.recent.is_empty());
    assert!(state.ledger.live.is_empty());
}
