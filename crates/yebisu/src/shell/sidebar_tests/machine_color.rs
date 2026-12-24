//! herdr-app issue 1224: machines have colours of their own.
use super::*;
use crate::{app::Smoke, shell::inbox::tests as inbox};
use gpui::{TestAppContext, VisualTestContext};
use sheprd_client::protocol::AgentStatus;

/// The colour of each agent's machine by host.
fn inks(view: &gpui::Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<(String, Option<u32>)> {
    let mut inks = view.update(cx, |this, _| {
        let agents = this.sidebar_rows("").agents.into_iter();
        let ink = |line: model::AgentLine| (line.row.identity.host, line.notes.machine);
        agents.map(ink).collect::<Vec<_>>()
    });
    inks.sort();
    inks
}

#[gpui::test]
fn issue_1224_each_machine_keeps_a_colour_of_its_own(cx: &mut TestAppContext) {
    let (view, cx) = inbox::window(cx, 1200.);
    let says = |view: &gpui::Entity<Smoke>, cx: &mut VisualTestContext, host: &str| {
        let working = inbox::agent("w1:p1", "One", AgentStatus::Working, 1);
        inbox::says(view, cx, host, &[working]);
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    };
    says(&view, cx, "pro-dev");
    assert_eq!(inks(&view, cx), [("pro-dev".into(), None)]);
    let mark = "sidebar-agent-pro-dev-w1:p1-machine";
    assert!(cx.debug_bounds(mark).is_none(), "one machine, no mark");
    says(&view, cx, "vps");
    let both = inks(&view, cx);
    assert!(both.iter().all(|(_, ink)| ink.is_some()));
    assert_ne!(both[0].1, both[1].1);
    assert!(cx.debug_bounds(mark).is_some());
    // The order of the hosts changes nothing.
    view.update(cx, |this, cx| {
        this.shell.sidebar.host_order = vec!["vps".into(), "pro-dev".into()];
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(inks(&view, cx), both);
}

/// Eight machines have eight colours, and each is readable on the sidebar.
#[test]
fn issue_1224_the_colours_differ_and_stand_out() {
    use crate::shell::style::color;
    let names = ["a", "b", "c", "box", "mini", "pro-dev", "vps", "studio"];
    let machines = names.map(str::to_owned).into();
    let inks = machine::inks(&machines);
    let distinct = inks.iter().map(|(_, ink)| *ink).collect::<BTreeSet<_>>();
    assert_eq!(distinct.len(), names.len());
    let light = |rgb: u32| {
        let part = |shift: u32, weight: f64| {
            let c = f64::from((rgb >> shift) & 0xff) / 255.;
            let c = if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            };
            c * weight
        };
        part(16, 0.2126) + part(8, 0.7152) + part(0, 0.0722)
    };
    for ink in color::MACHINES {
        let ratio = (light(ink) + 0.05) / (light(color::SURFACE) + 0.05);
        assert!(ratio >= 3., "{ink:#x}: {ratio}");
    }
}

/// A tab of a machine the core added has that machine's mark.
#[gpui::test]
fn issue_1224_a_tab_of_another_machine_is_marked(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = agent_menu::herdr2(cx, "machine");
    view.read_with(cx, |this, _| {
        assert_eq!(this.tab_machine_ink(&["t1".into()]), None, "its own");
        let pro_dev = this.with_machine_inks(Vec::new());
        assert!(pro_dev.is_empty());
    });
    let list = serde_json::json!([
        {"address": "t2", "state": "live", "status": {"state": "working", "app": "claude"}},
        {"address": "box/t7", "state": "live", "status": {"state": "working", "app": "codex"}},
    ]);
    let list: Vec<sheprd_core_client::wire::Terminal> =
        serde_json::from_value(list).unwrap_or_else(|e| panic!("{e}"));
    view.update(cx, |this, cx| {
        let core = this
            .terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core"));
        let mailbox = core.statuses_mailbox();
        let statuses = mailbox.note_now(&list);
        mailbox.publish(statuses);
        cx.notify();
        let of_tab = this.tab_machine_ink(&["box/t7".into()]);
        assert!(of_tab.is_some());
        let agents = this.sidebar_rows("").agents;
        let ink = |pane: &str| {
            let line = agents
                .iter()
                .find(|line| line.row.identity.pane.ends_with(pane));
            line.unwrap_or_else(|| panic!("{pane}")).notes.machine
        };
        assert_eq!(ink("box/t7"), of_tab, "the tab and the row agree");
        assert_ne!(ink("t2"), of_tab);
    });
    agent_menu::end_herdr2(&view, cx, &root);
}
