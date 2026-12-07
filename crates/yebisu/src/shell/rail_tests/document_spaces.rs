//! The collapsed rail counts a Herdr 2 agent in the document space that
//! holds its tab, as the sidebar does, and keeps the agents in no tab.
use super::{canvas::show, *};
use crate::{
    app::Smoke,
    core::{Session, herdr_doc_sync},
    core_mock::Host,
    shell::{herdr2_frame::CoreStatus, single_pane::Mailbox},
};
use gpui::TestAppContext;
use std::time::{Duration, Instant};

fn blocked(address: &str) -> CoreStatus {
    CoreStatus {
        address: address.into(),
        status: serde_json::from_value(serde_json::json!({
            "app": "claude", "state": "blocked", "title": format!("agent {address}"),
        }))
        .unwrap_or_else(|e| panic!("status: {e}")),
    }
}

#[gpui::test]
fn the_rail_marks_the_document_space_of_an_agent(cx: &mut TestAppContext) {
    let root = std::env::temp_dir().join(format!("yebisu-rail-doc-{}", std::process::id()));
    let host = Host::default();
    host.set_live(&["t1", "t2", "t30"]);
    host.doc().set_silent(
        serde_json::from_str(include_str!("../../../fixtures/herdr-app/two-spaces.json"))
            .unwrap_or_else(|e| panic!("fixture: {e}")),
    );
    let (backend, _) = host.recorded(false).unwrap_or_else(|e| panic!("mock: {e}"));
    let (view, cx) = show(cx, "");
    view.update(cx, |this, _| {
        this.select_host_kind("pro-dev", HerdrKind::Herdr2);
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core_mode = true;
        this.terminal.live = crate::live::Live::default();
        this.terminal.core = Some(
            Session::start_doc(
                "pro-dev".into(),
                generation,
                this.terminal.link.inbox.clone(),
                move || Ok(backend),
                Some(root.clone()),
                Mailbox::detached(),
                herdr_doc_sync::DocPlan {
                    source: herdr_doc_sync::DocSource::Core,
                    period: Duration::from_millis(200),
                },
            )
            .unwrap_or_else(|e| panic!("start: {e}")),
        );
    });
    let spaces = |this: &Smoke| {
        rail_items(&this.rail_hosts(), &this.setup)
            .into_iter()
            .filter(|item| item.kind == RailItemKind::Space)
            .map(|item| (item.name, item.status, item.needs))
            .collect::<Vec<_>>()
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.terminal.live.connected && spaces(this).len() == 2
    }) {
        assert!(Instant::now() < deadline, "the two document spaces");
        std::thread::sleep(Duration::from_millis(5));
    }
    view.update(cx, |this, _| {
        this.terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core"))
            .statuses_mailbox()
            .publish(vec![blocked("t30"), blocked("box/t7")]);
        assert_eq!(
            spaces(this),
            [
                ("Build".to_owned(), Some(SidebarStatus::NoStatus), 0),
                ("beta".to_owned(), Some(SidebarStatus::NeedsYou), 1),
            ]
        );
        let mut agents = this
            .rail_agent_items()
            .iter()
            .map(RailItem::accessibility_label)
            .collect::<Vec<_>>();
        agents.sort();
        assert_eq!(
            agents,
            ["agent box/t7, box, Needs you", "agent t30, beta, Needs you"]
        );
        // The host's menu counts both, the one in no space included.
        assert_eq!(this.rail_host_needs("pro-dev"), 2);
        assert_eq!(this.rail_host_needs("work-pro"), 0);
        this.terminal.core.take();
    });
    let _ = std::fs::remove_dir_all(root);
}
