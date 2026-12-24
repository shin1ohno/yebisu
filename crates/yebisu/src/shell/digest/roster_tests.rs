use super::*;
use crate::live::Live;
use gpui::TestAppContext;
use sheprd_client::{ClientEvent, protocol::AgentStatus};
use std::{sync::Arc, time::Instant};

const NOW: Unix = 1_800_000_000;

/// The recorded Herdr 1 snapshot, its one agent in `status`.
fn live(status: AgentStatus, seq: u64, label: (&str, &str)) -> Live {
    let mut shown: sheprd_client::protocol::ClientShellSnapshot =
        serde_json::from_str(crate::mock_peer::SNAPSHOT).unwrap_or_else(|e| panic!("{e}"));
    let agent = &mut shown.agents[0];
    agent.agent_status = status;
    agent.state_change_seq = seq;
    agent.state_labels = vec![(label.0.into(), label.1.into())];
    let mut live = Live::default();
    live.connected = true;
    live.apply(ClientEvent::Snapshot(Arc::new(shown)));
    live
}

#[gpui::test]
fn a_herdr1_host_is_read_and_kept_after_its_link_ended(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| {
        this.terminal.reconnect.target = "me@studio".into();
        this.terminal.live = live(AgentStatus::Done, 9, ("done", "Tests\u{202e} pass"));
        let at = Instant::now();
        let roster = this.read_roster();
        let member = &roster.members[0];
        assert_eq!(member.id().kind, HerdrKind::Herdr1);
        assert_eq!(member.folder, "/repo");
        // The daemon's words lose what could turn a line around.
        assert_eq!(member.said, "Tests pass");
        assert_eq!((member.seq, member.lost), (9, None));
        assert!(roster.hosts[0].live);
        this.shell.digest.follow(roster, NOW, at);
        let id = this.shell.digest.roster.members[0].id().clone();
        assert!(this.shell.digest.ledger.is_new(&id));

        // The reader still holds its last snapshot; it is not current.
        this.terminal.live.connected = false;
        let roster = this.read_roster();
        this.shell.digest.follow(roster, NOW + 60, at);
        let roster = this.read_roster();
        this.shell.digest.follow(roster, NOW + 90, at);
        let lost = &this.shell.digest.roster.members[0];
        assert_eq!((lost.id(), lost.lost), (&id, Some(NOW + 60)));
        assert_eq!(this.shell.digest.count(), 0);

        // Shown on another client meanwhile: idle, and no news any more.
        this.terminal.live = live(AgentStatus::Idle, 10, ("idle", ""));
        let roster = this.read_roster();
        this.shell.digest.follow(roster, NOW + 120, at);
        assert_eq!(this.shell.digest.roster.members[0].lost, None);
        assert!(!this.shell.digest.ledger.is_new(&id));
    });
}

#[gpui::test]
fn a_host_not_reached_since_launch_shows_what_the_file_remembers(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| {
        this.terminal.reconnect.target = "me@studio".into();
        this.terminal.live = live(AgentStatus::Blocked, 4, ("blocked", "Run it?"));
        let link = ("me@studio".to_owned(), HerdrKind::Herdr1);
        let roster = this.read_roster();
        let (name, sights) = (roster.members[0].line.shown.clone(), roster.sights(&link));
        // The next launch: only the ledger is there, and no link.
        this.shell.digest.ledger.observe(&link, sights, NOW, true);
        this.terminal.live = Live::default();
        let roster = this.read_roster();
        let member = &roster.members[0];
        assert_eq!(member.lost, Some(NOW));
        assert_eq!(member.line.shown, name);
        assert_eq!(member.line.row.status, SidebarStatus::NeedsYou);
        assert_eq!(member.line.row.icon, AgentIcon::Claude);
    });
}
