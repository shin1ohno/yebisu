//! One machine saved under two addresses (herdr-app#1987), through the lists
//! the person sees: the sidebar, the rail and Search.
use crate::{
    app::Smoke,
    core::{DocRows, Session, herdr_doc_sync},
    core_mock::Host,
    hosts::{
        SavedHosts,
        pin_support::{K1, K2, K3, Root, accounts, known, save_pinned},
    },
    live::Live,
    setup::{Job, Reply},
    shell::{
        HerdrKind,
        herdr2_frame::{CoreStatus, sidebar::CoreRow},
        inbox::actions::AgentTarget,
        search::results::{RowTable, RowTarget, build},
        sidebar::{
            AgentIdentity,
            model::{HostLink, OfflineReason},
        },
        sidebar_list::ListRow,
        single_pane::Mailbox,
    },
    terminal_view::TerminalView,
};
use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};
use sheprd_client::ClientEvent;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const LAN: &str = "me@192.0.2.10:22";
const WAN: &str = "me@198.51.100.10:2222";

/// The hosts saved and trusted with these keys, in this order.
fn save(this: &mut Smoke, hosts: &[(&str, &str)]) {
    this.setup.accounts = accounts(hosts).unwrap_or_else(|error| panic!("pins: {error}"));
    this.setup.hosts = hosts.iter().map(|(host, _)| (*host).to_owned()).collect();
}

/// A core that calls itself `id` and lists the spaces alpha and beta.
fn core(id: &str) -> Host {
    let host = Host::with_core_id(id);
    host.set_live(&["t1", "t2", "t30"]);
    let mut doc: serde_json::Value =
        serde_json::from_str(include_str!("../../fixtures/herdr-app/two-spaces.json"))
            .unwrap_or_else(|error| panic!("fixture: {error}"));
    doc["spaces"][0]["name"] = "alpha".into();
    doc["spaces"][1]["name"] = "beta".into();
    host.doc().set_silent(doc);
    host
}

/// Connects `target` to `host` in the shown view; the view shown before
/// stays connected, hidden.
fn connect(target: &str, host: &Host, view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let (backend, _) = host
        .recorded(false)
        .unwrap_or_else(|error| panic!("mock: {error}"));
    view.update(cx, |this, _| {
        this.select_host_kind(target, HerdrKind::Herdr2);
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core_mode = true;
        let plan = herdr_doc_sync::DocPlan {
            source: herdr_doc_sync::DocSource::Core,
            period: Duration::from_millis(100),
        };
        this.terminal.core = Some(
            Session::start_doc(
                target.into(),
                generation,
                this.terminal.link.inbox.clone(),
                move || Ok(backend),
                None,
                Mailbox::detached(),
                plan,
            )
            .unwrap_or_else(|error| panic!("start: {error}")),
        );
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        let mut listed = this.terminal.listed.rows.iter();
        this.terminal.live.connected
            && listed.any(|row| {
                matches!(row.doc.as_ref().map(|doc| &doc.state),
                    Some(DocRows::Readable(spaces)) if spaces.len() == 2)
            })
    }) {
        assert!(Instant::now() < deadline, "{target} is not connected");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// (host rows, spaces as `host/name`) of the sidebar. The rail and Search
/// must show the same.
fn shown(this: &mut Smoke) -> (Vec<String>, Vec<String>) {
    let mut hosts = Vec::new();
    let mut spaces = Vec::new();
    for row in this.sidebar_rows("").rows {
        match row {
            ListRow::Host(host) => hosts.push(host.name.destination().to_owned()),
            ListRow::Space(space) => spaces.push(format!("{}/{}", space.host, space.entry.name)),
            _ => {}
        }
    }
    let mut rail = Vec::new();
    let mut rail_spaces = Vec::new();
    for row in this.rail_hosts() {
        let names = row.spaces.iter().map(|space| &space.label);
        rail_spaces.extend(names.map(|name| format!("{}/{name}", row.name)));
        rail.push(row.name);
    }
    rail.dedup();
    assert_eq!((&rail, &rail_spaces), (&hosts, &spaces), "the rail differs");
    let (_, targets) = build(this, "", &mut RowTable::default());
    let found = targets.iter().filter(|(_, target)| {
        matches!(
            target,
            RowTarget::Herdr2 { row, .. } if matches!(row.core(), CoreRow::Space(_))
        )
    });
    assert_eq!(found.count(), spaces.len(), "Search differs");
    (hosts, spaces)
}

fn both(host: &str) -> Vec<String> {
    vec![format!("{host}/alpha"), format!("{host}/beta")]
}

fn hosts(hosts: &[&str]) -> Vec<String> {
    hosts.iter().map(|host| (*host).to_owned()).collect()
}

/// The first space row of `host`: its identity, boot ID and generation.
fn first_space(this: &mut Smoke, host: &str) -> (String, String, u64) {
    this.sidebar_rows("")
        .rows
        .into_iter()
        .find_map(|row| match row {
            ListRow::Space(space) if space.host == host => {
                Some((space.entry.id, space.boot, space.generation))
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("{host} lists no space"))
}

#[gpui::test]
fn issue_1987_one_machine_under_two_addresses_lists_its_spaces_once(cx: &mut TestAppContext) {
    let machine = core("c0ffee");
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| save(this, &[(LAN, K1), (WAN, K1)]));
    connect(WAN, &machine, &view, cx);
    connect(LAN, &machine, &view, cx);
    view.update(cx, |this, _| {
        assert_eq!(shown(this), (hosts(&[LAN]), both(LAN)));
        // Another host on screen: the first of the Hosts order leads.
        this.select_host("me@elsewhere");
        assert_eq!(shown(this).1, both(LAN));
        // The route on screen leads, so its space can be marked current.
        this.select_host(WAN);
        assert_eq!(shown(this).1, both(WAN));
    });
}

#[gpui::test]
fn issue_1987_two_cores_stay_two_hosts_also_with_one_name(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    // A copied disk image: the same host key, but each has its own core.
    view.update(cx, |this, _| {
        this.setup.apply(Ok(Reply::Hosts(
            SavedHosts {
                targets: hosts(&[LAN, WAN]),
                selected: LAN.into(),
                names: [LAN, WAN].map(|host| (host.into(), "box".into())).into(),
                ssh_options: Default::default(),
            },
            String::new(),
        )));
        save(this, &[(LAN, K1), (WAN, K1)]);
        assert_eq!(this.setup.host_name(LAN).to_string(), "box");
    });
    connect(WAN, &core("beef"), &view, cx);
    connect(LAN, &core("c0ffee"), &view, cx);
    view.update(cx, |this, _| {
        let all = [both(LAN), both(WAN)].concat();
        assert_eq!(shown(this), (hosts(&[LAN, WAN]), all));
    });
}

/// The core on `target` lists these terminals with these processes.
fn runs(this: &mut Smoke, target: &str, pids: &[(&str, i32)]) {
    let mut views = this.board.terminals_mut(&mut this.terminal);
    let view = views
        .find(|view| view.reconnect.target == target)
        .unwrap_or_else(|| panic!("no view of {target}"));
    let core = view.core.as_ref().unwrap_or_else(|| panic!("no core"));
    core.statuses_mailbox().publish_pids(pids);
    view.note_listed();
}

/// A machine copied with its disk has the same host key and the same core id,
/// but its terminals are other processes: hiding it would hide a machine.
#[gpui::test]
fn issue_1987_a_copied_machine_with_the_same_core_id_stays_a_host(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| save(this, &[(LAN, K1), (WAN, K1)]));
    connect(WAN, &core("c0ffee"), &view, cx);
    connect(LAN, &core("c0ffee"), &view, cx);
    view.update(cx, |this, _| {
        let all = [both(LAN), both(WAN)].concat();
        // A third machine that both added is the same one: it says nothing.
        let added = [("box/t1", 7), ("box/t2", 8), ("box/t3", 9)];
        runs(
            this,
            LAN,
            &[&[("t1", 100), ("t2", 101)][..], &added].concat(),
        );
        runs(
            this,
            WAN,
            &[&[("t1", 900), ("t2", 901)][..], &added].concat(),
        );
        assert_eq!(shown(this), (hosts(&[LAN, WAN]), all.clone()));
        // A list that failed says nothing new.
        runs(this, WAN, &[]);
        assert_eq!(shown(this), (hosts(&[LAN, WAN]), all.clone()));
        // Its rows stay, not connected, when its link ends.
        this.detach_core();
        assert_eq!(shown_sidebar(this), (hosts(&[LAN, WAN]), all));
        // One machine: a terminal started again between two lists is no other.
        runs(this, WAN, &[("t1", 100), ("t2", 555)]);
        assert_eq!(shown(this), (hosts(&[WAN]), both(WAN)));
    });
}

#[gpui::test]
fn issue_1987_a_host_that_claims_anothers_id_replaces_nothing(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    // The person trusted both, but this one proves another key.
    let claimer = "me@203.0.113.9:22";
    // Another account of the same machine: the same host key.
    let guest = "guest@192.0.2.10:22";
    let good = core("c0ffee");
    view.update(cx, |this, _| {
        save(this, &[(claimer, K2), (LAN, K1), (guest, K1)]);
    });
    connect(LAN, &good, &view, cx);
    connect(guest, &core("c0ffee"), &view, cx);
    connect(claimer, &core("c0ffee"), &view, cx);
    view.update(cx, |this, cx| {
        let all = [both(claimer), both(LAN), both(guest)].concat();
        assert_eq!(shown(this), (hosts(&[claimer, LAN, guest]), all.clone()));
        // A tap on the good host's row goes to the good host.
        let (id, boot, generation) = first_space(this, LAN);
        this.open_herdr2_row(LAN, &boot, generation, CoreRow::Space(id), cx)
            .unwrap_or_else(|error| panic!("tap: {error}"));
        assert_eq!(this.terminal.reconnect.target, LAN);
        // Nor does it take the rows over once the good host drops.
        this.detach_core();
        assert_eq!(shown(this).0, hosts(&[claimer, LAN, guest]));
        let offline = this
            .sidebar_rows("")
            .rows
            .into_iter()
            .filter(|row| matches!(row, ListRow::Space(space) if space.host == LAN));
        assert_eq!(offline.count(), 2);
    });
}

#[gpui::test]
fn issue_1987_the_other_route_takes_over_when_one_drops(cx: &mut TestAppContext) {
    let machine = core("c0ffee");
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| save(this, &[(LAN, K1), (WAN, K1)]));
    connect(WAN, &machine, &view, cx);
    connect(LAN, &machine, &view, cx);
    view.update(cx, |this, cx| {
        let (id, boot, generation) = first_space(this, LAN);
        this.detach_core();
        assert_eq!(shown(this), (hosts(&[WAN]), both(WAN)));
        // Each row is wholly of the route it goes to.
        let wan = &this.board.hidden_core[WAN];
        let theirs = (
            crate::board::snapshot(&wan.live).map(|snapshot| snapshot.boot_id.clone()),
            wan.link.generation,
        );
        let (space, wan_boot, wan_generation) = first_space(this, WAN);
        assert_eq!((Some(wan_boot.clone()), wan_generation), theirs);
        // A row drawn before the change does not reach the other route.
        let stale = CoreRow::Space(id.clone());
        assert!(
            this.open_herdr2_row(WAN, &boot, generation.wrapping_add(7), stale, cx)
                .is_err()
        );
        let tap = CoreRow::Space(space);
        this.open_herdr2_row(WAN, &wan_boot, wan_generation, tap, cx)
            .unwrap_or_else(|error| panic!("tap: {error}"));
        assert_eq!(this.terminal.reconnect.target, WAN);
        assert!(this.terminal.live.connected);
        // A Herdr 1 that did not answer at the other address adds no row.
        let mut silent = TerminalView::default();
        silent.reconnect.target = LAN.into();
        silent.live.status = "no such file".into();
        this.board.hidden.insert(LAN.into(), silent);
        assert_eq!(shown(this).0, hosts(&[WAN]));
        // Neither is connected: both addresses keep their own state and can
        // be tapped to connect, and the spaces still stand once.
        this.detach_core();
        assert_eq!(shown_sidebar(this), (hosts(&[LAN, WAN]), both(WAN)));
        let lan = this.board.hidden_core.get_mut(LAN);
        lan.unwrap_or_else(|| panic!("LAN")).live.status = "Connecting…".into();
        let detail = this
            .sidebar_rows("")
            .rows
            .into_iter()
            .find_map(|row| match row {
                ListRow::Host(host) if host.name.destination() == LAN => Some(host.connections),
                _ => None,
            });
        assert_eq!(
            detail
                .unwrap_or_default()
                .iter()
                .map(|c| (c.kind, c.link))
                .collect::<Vec<_>>(),
            [
                (
                    HerdrKind::Herdr1,
                    HostLink::Offline(OfflineReason::HerdrNotRunning)
                ),
                (HerdrKind::Herdr2, HostLink::Connecting),
            ]
        );
    });
}

/// The rail lists no space of a host that is not connected.
fn shown_sidebar(this: &mut Smoke) -> (Vec<String>, Vec<String>) {
    let mut hosts = Vec::new();
    let mut spaces = Vec::new();
    for row in this.sidebar_rows("").rows {
        match row {
            ListRow::Host(host) => hosts.push(host.name.destination().to_owned()),
            ListRow::Space(space) => spaces.push(format!("{}/{}", space.host, space.entry.name)),
            _ => {}
        }
    }
    (hosts, spaces)
}

/// Opening another space of the shown route ends its session for a moment:
/// the rows must not jump to the other address and back.
#[gpui::test]
fn issue_1987_a_change_of_space_keeps_the_rows_on_their_route(cx: &mut TestAppContext) {
    let machine = core("c0ffee");
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| save(this, &[(WAN, K1), (LAN, K1)]));
    connect(WAN, &machine, &view, cx);
    connect(LAN, &machine, &view, cx);
    let (release, held) = std::sync::mpsc::channel::<()>();
    view.update(cx, |this, _| {
        let generation = this.terminal.link.reset_for_core();
        this.terminal.live = Live::default();
        this.terminal.core = Some(
            Session::start(
                LAN.into(),
                generation,
                this.terminal.link.inbox.clone(),
                move || {
                    let _ = held.recv();
                    Err(crate::Error::CoreState)
                },
                None,
                Mailbox::detached(),
            )
            .unwrap_or_else(|error| panic!("start: {error}")),
        );
        assert_eq!(shown_sidebar(this), (hosts(&[LAN]), both(LAN)));
        let _ = release.send(());
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while !view.update(cx, |this, _| {
        this.terminal.core.as_ref().is_some_and(Session::finished)
    }) {
        assert!(Instant::now() < deadline, "the dial did not fail");
        std::thread::sleep(Duration::from_millis(5));
    }
    // It failed: the other route serves the machine.
    view.update(cx, |this, _| {
        assert_eq!(shown_sidebar(this), (hosts(&[WAN]), both(WAN)));
    });
}

/// A connected Herdr 1 whose daemon says `boot`, with its agents.
fn herdr1(boot: &str) -> Live {
    let mut snapshot: sheprd_client::protocol::ClientShellSnapshot =
        serde_json::from_str(crate::mock_peer::SNAPSHOT)
            .unwrap_or_else(|error| panic!("fixture: {error}"));
    snapshot.boot_id = boot.into();
    let mut live = Live::default();
    live.connected = true;
    live.apply(ClientEvent::Snapshot(Arc::new(snapshot)));
    live
}

#[gpui::test]
fn issue_1987_each_agent_of_a_herdr_1_stands_once(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, _| {
        save(this, &[(LAN, K1), (WAN, K1)]);
        let mut show = |target: &str, boot: &str| {
            this.select_host_kind(target, HerdrKind::Herdr1);
            this.terminal.live = herdr1(boot);
            this.terminal.note_listed();
        };
        show(LAN, "boot");
        let rows = |this: &mut Smoke| {
            let rows = this.sidebar_rows("");
            let mut agents = rows
                .agents
                .iter()
                .map(|line| line.row.identity.host.clone())
                .collect::<Vec<_>>();
            assert_eq!(agents.len(), this.rail_agent_hosts().len(), "the rail");
            agents.dedup();
            (rows.agents.len(), agents)
        };
        show(WAN, "boot");
        let (count, from) = rows(this);
        assert!(count > 0, "the fixture has agents");
        assert_eq!(from, [WAN]);
        this.terminal.live.connected = false;
        assert_eq!(rows(this), (count, vec![LAN.to_owned()]));
        assert_eq!(shown_sidebar(this).0, hosts(&[LAN]), "the dropped route");
        // Another daemon there is another host.
        this.terminal.live = herdr1("another");
        assert_eq!(rows(this).0, 2 * count);
        assert_eq!(shown_sidebar(this).0, hosts(&[LAN, WAN]));
    });
}

/// A job can change pins also when its reply is dropped, so the accounts are
/// read again after every one.
#[gpui::test]
fn issue_1987_the_accounts_are_read_again_after_every_job(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    let before = view.update(cx, |this, cx| {
        this.setup.busy = false;
        let before = this.setup.accounts_read;
        this.start_job(Job::SaveFailure, cx);
        // Cancelled.
        this.setup.epoch = this.setup.epoch.wrapping_add(1);
        before
    });
    cx.run_until_parked();
    view.update(cx, |this, _| assert!(this.setup.accounts_read > before));
}

/// A key trusted again for an address does not end the link that was dialed
/// with the old one: what that machine claims to be is not the new one's.
#[gpui::test]
fn issue_1987_a_link_dialed_under_an_older_trust_is_not_folded(cx: &mut TestAppContext) {
    let good = core("c0ffee");
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let root = Root::new("same-host-retrust").unwrap_or_else(|error| panic!("{error}"));
    let trusted = |hosts: &[(&str, &str)]| {
        save_pinned(&root, hosts).unwrap_or_else(|error| panic!("pins: {error}"));
    };
    let read = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, _| {
            this.setup.accounts = known(&root, &this.setup.accounts)
                .unwrap_or_else(|error| panic!("accounts: {error}"));
            this.setup.hosts = hosts(&[LAN, WAN]);
        });
    };
    trusted(&[(LAN, K1), (WAN, K2)]);
    read(&view, cx);
    // Another machine at WAN, which calls itself LAN's core.
    connect(WAN, &core("c0ffee"), &view, cx);
    connect(LAN, &good, &view, cx);
    let gone = root.store().delete(WAN, None);
    gone.unwrap_or_else(|error| panic!("delete: {error}"));
    trusted(&[(WAN, K1)]);
    read(&view, cx);
    view.update(cx, |this, _| {
        assert!(this.setup.accounts.same(LAN, WAN));
        assert_eq!(shown(this).0, hosts(&[LAN, WAN]), "the old machine");
    });
    // Dialed again, the address proves the key that is pinned now.
    connect(WAN, &good, &view, cx);
    // An unrelated host that is trusted changes nothing for them.
    trusted(&[("me@203.0.113.9:22", K3)]);
    read(&view, cx);
    view.update(cx, |this, _| assert_eq!(shown(this).0, hosts(&[WAN])));
}

/// What the cores say of terminals of a machine they added, and of an agent
/// in a tab: the Inbox, the machine rows and the small maps follow the route.
#[gpui::test]
fn issue_1987_machine_rows_maps_and_the_inbox_follow_the_route(cx: &mut TestAppContext) {
    let machine = core("c0ffee");
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| save(this, &[(LAN, K1), (WAN, K1)]));
    connect(WAN, &machine, &view, cx);
    connect(LAN, &machine, &view, cx);
    let status = |address: &str, value: serde_json::Value| CoreStatus {
        address: address.into(),
        status: serde_json::from_value(value).unwrap_or_else(|error| panic!("{error}")),
    };
    let agent = serde_json::json!({"app": "claude", "state": "blocked", "title": "One"});
    let statuses = vec![
        status("t1", agent),
        status("boss/t51", serde_json::Value::Null),
    ];
    view.update(cx, |this, cx| {
        for view in this.board.terminals(&this.terminal) {
            if let Some(core) = &view.core {
                core.statuses_mailbox().publish(statuses.clone());
            }
        }
        this.note_inbox_update();
        this.poll_inbox(cx);
    });
    let seen = |this: &mut Smoke| {
        let rows = this.sidebar_rows("");
        let machines = rows.rows.iter().filter_map(|row| match row {
            ListRow::Machine(row) => Some(row.host.clone()),
            _ => None,
        });
        let machines = machines.collect::<Vec<_>>();
        let maps = this.space_maps();
        for row in &rows.rows {
            if let ListRow::Space(space) = row {
                let key = (space.host.clone(), space.kind, space.entry.id.clone());
                assert!(maps.contains_key(&key), "{key:?} has no map");
            }
        }
        let inbox = this.inbox_sections().into_iter().flat_map(|(_, rows)| rows);
        let inbox = inbox.map(|row| row.key.host).collect::<Vec<_>>();
        (machines, inbox)
    };
    let list = |host: &str| vec![format!("{host}\0default")];
    view.update(cx, |this, cx| {
        assert_eq!(seen(this), (hosts(&[LAN]), list(LAN)));
        this.detach_core();
        this.note_inbox_update();
        this.poll_inbox(cx);
        assert_eq!(seen(this), (hosts(&[WAN]), list(WAN)));
    });
}

/// The Inbox knows a Herdr 2 list by its host and session: what was marked
/// moves with both.
#[gpui::test]
fn issue_1987_an_unread_agent_of_a_herdr_2_stays_unread_over_the_other_route(
    cx: &mut TestAppContext,
) {
    let machine = core("c0ffee");
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| save(this, &[(LAN, K1), (WAN, K1)]));
    connect(WAN, &machine, &view, cx);
    connect(LAN, &machine, &view, cx);
    let agent = serde_json::json!({"app": "claude", "state": "idle", "title": "One"});
    let statuses = vec![CoreStatus {
        address: "t1".into(),
        status: serde_json::from_value(agent).unwrap_or_else(|error| panic!("{error}")),
    }];
    let list = |this: &Smoke| {
        let rows = this.inbox_sections().into_iter().flat_map(|(_, rows)| rows);
        rows.map(|row| (row.key.host, row.unread))
            .collect::<Vec<_>>()
    };
    view.update(cx, |this, cx| {
        for view in this.board.terminals(&this.terminal) {
            if let Some(core) = &view.core {
                core.statuses_mailbox().publish(statuses.clone());
            }
        }
        this.note_inbox_update();
        this.poll_inbox(cx);
        assert_eq!(list(this), [(format!("{LAN}\0default"), false)]);
        let id = AgentIdentity {
            host: LAN.into(),
            kind: HerdrKind::Herdr2,
            pane: "t1".into(),
        };
        let boot = crate::board::snapshot(&this.terminal.live).map(|now| now.boot_id.clone());
        let target = AgentTarget {
            boot: boot.unwrap_or_default(),
            generation: this.terminal.link.generation,
            epoch: this.agent_epoch(&id),
            id,
        };
        this.mark_agent_unread(&target, cx)
            .unwrap_or_else(|error| panic!("mark: {error}"));
        assert_eq!(list(this), [(format!("{LAN}\0default"), true)]);
        this.detach_core();
        this.note_inbox_update();
        this.poll_inbox(cx);
        assert_eq!(list(this), [(format!("{WAN}\0default"), true)]);
    });
}

#[gpui::test]
fn issue_1987_the_demo_is_never_another_name_of_a_real_host(cx: &mut TestAppContext) {
    let demo = yebisu_parity::demo::HOST;
    let real = "demo@192.0.2.10:22";
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    // Even if a host of the demo's name were saved with the same key.
    view.update(cx, |this, _| save(this, &[(demo, K1), (real, K1)]));
    connect(real, &core("c0ffee"), &view, cx);
    connect(demo, &core("c0ffee"), &view, cx);
    view.update(cx, |this, _| {
        assert!(this.setup.accounts.same(demo, real));
        assert_eq!(shown(this).0, hosts(&[demo, real]));
    });
}

#[gpui::test]
fn issue_1987_add_host_offers_a_look_on_the_machine_once(cx: &mut TestAppContext) {
    let machine = core("c0ffee");
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(gpui::size(gpui::px(1376.), gpui::px(2000.)));
    view.update(cx, |this, _| save(this, &[(LAN, K1), (WAN, K1)]));
    connect(WAN, &machine, &view, cx);
    connect(LAN, &machine, &view, cx);
    view.update(cx, |this, cx| {
        this.shell.hosts_sheet.over_terminal = true;
        this.hosts_open_add(crate::shell::add_host::SheetMode::Add, "", cx);
    });
    cx.run_until_parked();
    let look = cx.debug_bounds("suggest-look");
    let look = look.unwrap_or_else(|| panic!("no look")).center();
    cx.simulate_click(look, gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("suggest-look-0").is_some());
    assert!(cx.debug_bounds("suggest-look-1").is_none());
}
