use super::*;
use crate::{
    hosts::HostName,
    shell::{sidebar::model::HostLink, sidebar_list::ListHost},
};
use std::collections::BTreeMap;

fn terminal(host: &str, address: &str) -> MachineTerminal {
    MachineTerminal {
        host: host.into(),
        boot: "b".into(),
        generation: 3,
        machine: "boss".into(),
        pane: address.into(),
    }
}

fn host(name: &str, terminals: &[&str]) -> HostEntry {
    let mut entry = HostEntry::new(name, HerdrKind::Herdr2, HostLink::Connected);
    entry.machine_terminals = terminals.iter().map(|a| terminal(name, a)).collect();
    entry
}

fn row(name: &str) -> ListRow {
    ListRow::Host(ListHost {
        name: HostName::new(name),
        connections: Vec::new(),
        selected: false,
    })
}

#[test]
fn a_machine_connected_here_too_lists_its_terminals_once() {
    let listed = |address: &str, pid| {
        (
            "default".to_owned(),
            BTreeMap::from([(address.into(), pid)]),
        )
    };
    let rows = |pid| {
        let processes = Processes::from([
            ("pro-dev".to_owned(), listed("boss/t51", pid)),
            ("me@boss".to_owned(), listed("t51", 900)),
        ]);
        let mut hosts = [host("pro-dev", &["boss/t51"]), host("me@boss", &[])];
        drop_relisted(&mut hosts, &processes);
        hosts[0].machine_terminals.len()
    };
    assert_eq!(rows(900), 0);
    assert_eq!(rows(901), 1, "the same address on another machine");
}

#[test]
fn a_machines_name_draws_no_controls_and_reorders_nothing() {
    let row = terminal("pro-dev", "space-1\0bo\u{1b}[31mss\u{202e}/t\n1");
    assert_eq!(row.name(), "boss/t 1");
}

#[test]
fn a_long_list_stays_short_in_the_sidebar_and_says_how_many_more() {
    let addresses = (0..9).map(|n| format!("boss/t{n}")).collect::<Vec<_>>();
    let many = addresses.iter().map(String::as_str).collect::<Vec<_>>();
    let hosts = [host("pro-dev", &many), host("work", &["boss/t1"])];
    let rows = with_machines(vec![row("pro-dev"), row("work")], &hosts);
    assert_eq!(rows.len(), 12, "the search gets every one");
    let drawn = bounded(rows);
    assert_eq!(drawn.len(), 1 + SHOWN + 2);
    assert_eq!(
        drawn.iter().map(|(_, more)| *more).collect::<Vec<_>>(),
        [0, 0, 0, 0, 0, 0, 3, 0, 0]
    );
}

const HOST: &str = "me@pro-dev.invalid";

/// Two plain terminals: this core's own and one of `boss`.
fn statuses() -> Vec<CoreStatus> {
    ["t1", "boss/t51"]
        .map(|address| CoreStatus {
            address: address.into(),
            status: None,
        })
        .into()
}

/// herdr-app#1702: a tap opens the terminal in the session of the host that
/// reaches it, and nothing makes the machine an SSH host.
#[gpui::test]
fn issue_1702_a_tap_opens_the_terminal_through_its_host(cx: &mut gpui::TestAppContext) {
    use std::time::{Duration, Instant};
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(gpui::size(px(1376.), px(1032.)));
    let core = crate::core_mock::Host::default();
    let backend = core.recorded(false).unwrap_or_else(|e| panic!("{e}")).0;
    view.update(cx, |this, cx| {
        this.setup.hosts = vec![HOST.into()];
        this.terminal.core_test_backend = Some(backend);
        this.connect_named_core(HOST.into(), "default".into(), None, cx)
            .unwrap_or_else(|e| panic!("{e}"));
    });
    let mut until = |what: &str, done: &dyn Fn(&mut Smoke) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            let met = view.update(cx, |this, cx| {
                this.poll_terminal(cx);
                cx.notify();
                done(this)
            });
            if met {
                cx.run_until_parked();
                break;
            }
            assert!(Instant::now() < deadline, "timed out: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let listed = |this: &mut Smoke, query: &str| {
        let rows = this.sidebar_rows(query).rows;
        rows.iter()
            .any(|row| matches!(row, ListRow::Machine(row) if row.name() == "boss/t51"))
    };
    until("the first tab", &|this| {
        this.terminal.live.surface.is_some()
    });
    // What the status poll of a device publishes.
    core.set_live(&["t1", "boss/t51"]);
    until("the row", &|this| {
        if let Some(core) = &this.terminal.core {
            core.statuses_mailbox().publish(statuses());
        }
        listed(this, "")
    });
    let row = "sidebar-machine-me@pro-dev.invalid-boss/t51";
    view.update(cx, |this, _| {
        assert!(listed(this, "BOSS") && !listed(this, "zzz"), "the filter");
        let mut table = crate::shell::search::results::RowTable::default();
        let (found, _) = crate::shell::search::results::build(this, "t51", &mut table);
        let titles = found.sections.iter().map(|section| section.title.as_str());
        assert_eq!(titles.collect::<Vec<_>>(), ["TERMINALS"]);
        assert!(found.empty.is_none());
    });
    let bounds = cx
        .debug_bounds(row)
        .unwrap_or_else(|| panic!("no row drawn"));
    cx.simulate_click(bounds.center(), gpui::Modifiers::default());
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        let shown = view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            let panes = this.terminal.live.surface.as_ref().map(|surface| {
                let ids = surface.panes.iter().map(|pane| pane.pane_id.clone());
                ids.collect::<Vec<_>>()
            });
            panes.is_some_and(|panes| panes == ["boss/t51"]) && !listed(this, "")
        });
        if shown {
            break;
        }
        assert!(Instant::now() < deadline, "boss/t51 never opened");
        std::thread::sleep(Duration::from_millis(5));
    }
    view.update(cx, |this, _| {
        assert_eq!(this.setup.hosts, [HOST]);
        assert_eq!(this.terminal.reconnect.target, HOST);
        this.terminal.core.take();
    });
}
