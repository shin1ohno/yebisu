//! Regression coverage for document spaces retained across destination changes.
use super::*;
use crate::{
    app::Smoke,
    core::{DocRows, Session, herdr_doc_sync},
    core_mock::Host,
    shell::{herdr2_frame::sidebar::herdr2_hosts, single_pane::Mailbox},
};
use gpui::TestAppContext;
use std::time::{Duration, Instant};
fn switch_with_drawable_catalog(
    cx: &mut TestAppContext,
    forget_cached: bool,
    stale: Option<&str>,
    beta_kind: HerdrKind,
    via_same_host: bool,
) {
    let host = Host::default();
    host.set_live(&["t1", "t2", "t30"]);
    host.doc().set_silent(
        serde_json::from_str(include_str!("../../../fixtures/herdr-app/two-spaces.json"))
            .unwrap_or_else(|e| panic!("fixture: {e}")),
    );
    let (backend, _) = host.recorded(false).unwrap_or_else(|e| panic!("mock: {e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| {
        this.select_host("qa-alpha");
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core_mode = true;
        this.terminal.core = Some(
            Session::start_doc(
                "qa-alpha".into(),
                generation,
                this.terminal.link.inbox.clone(),
                move || Ok(backend),
                None,
                Mailbox::detached(),
                herdr_doc_sync::DocPlan {
                    source: herdr_doc_sync::DocSource::Core,
                    period: Duration::from_millis(200),
                },
            )
            .unwrap_or_else(|e| panic!("start: {e}")),
        );
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let ready = view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            this.terminal.live.connected && this.terminal.listed.rows.iter().any(|row| {
                matches!(row.doc.as_ref().map(|doc| &doc.state), Some(DocRows::Readable(spaces)) if spaces.len() == 2)
            })
        });
        if ready {
            break;
        }
        assert!(Instant::now() < deadline, "real catalog was not cached");
        std::thread::sleep(Duration::from_millis(5));
    }
    view.update(cx, |this, cx| {
        let entry = herdr2_hosts(&this.shell.sidebar, &this.terminal, &this.board.hidden_core)
            .into_iter()
            .find(|row| row.host == "qa-alpha")
            .unwrap_or_else(|| panic!("alpha row"));
        this.open_herdr2_row(
            "qa-alpha",
            &entry.boot,
            entry.generation,
            CoreRow::Space(entry.spaces[1].id.clone()),
            cx,
        )
        .unwrap_or_else(|e| panic!("select second: {e}"));
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let selected = view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            crate::board::snapshot(&this.terminal.live)
                .and_then(|surface| surface.focused_pane_id.as_deref())
                == Some("t30")
        });
        if selected {
            break;
        }
        assert!(Instant::now() < deadline, "second document surface");
        std::thread::sleep(Duration::from_millis(5));
    }
    if forget_cached {
        let mut value = host.doc().doc().0;
        value["spaces"][0]["name"] = serde_json::json!("Renamed before departure");
        host.doc().set_external(value);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let ready = view.update(cx, |this, _| {
                this.terminal.core.as_ref().is_some_and(|core| core.sessions(this.terminal.live.input_epoch).iter().any(|row| matches!(row.doc.as_ref().map(|doc| &doc.state), Some(DocRows::Readable(spaces)) if spaces.first().is_some_and(|space| space.name == "Renamed before departure"))))
            });
            if ready {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "new catalog was not published at the drawn epoch"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    view.update(cx, |this, cx| {
        let before = herdr2_hosts(&this.shell.sidebar, &this.terminal, &this.board.hidden_core)
            .into_iter()
            .find(|row| row.host == "qa-alpha")
            .unwrap_or_else(|| panic!("host"));
        let identities: Vec<_> = before
            .spaces
            .iter()
            .map(|space| (space.id.clone(), space.name.clone(), space.tabs))
            .collect();
        assert_eq!(identities.len(), 2);
        assert!(
            identities
                .iter()
                .all(|(id, _, _)| id.starts_with("default\0"))
        );
        if let Some(stale) = stale {
            let boot = crate::board::snapshot(&this.terminal.live).map_or("", |snapshot| snapshot.boot_id.as_str()).to_owned();
            let generation = this.terminal.link.generation;
            let (boot, generation) = if stale == "boot" { ("wrong-boot".to_owned(), generation) } else { (boot, generation.wrapping_add(1)) };
            assert!(this.open_herdr2_row("qa-alpha", &boot, generation, CoreRow::Space(identities[1].0.clone()), cx).is_err(), "stale connected row must be refused");
        }
        if forget_cached {
            assert!(!this.terminal.listed.rows.iter().any(|row| matches!(row.doc.as_ref().map(|doc| &doc.state), Some(DocRows::Readable(spaces)) if spaces.first().is_some_and(|space| space.name == "Renamed before departure"))));
        }
        let prior_generation = this.terminal.link.generation;
        // Leaving a host keeps it connected: Detach is what ends it here.
        this.detach_core();
        if via_same_host {
            this.select_host_kind("qa-alpha", HerdrKind::Herdr1);
        }
        this.select_host_kind("qa-beta", beta_kind);
        let hidden = this
            .board
            .hidden_core
            .get("qa-alpha")
            .unwrap_or_else(|| panic!("hidden host"));
        assert!(hidden.core.is_none());
        assert!(!hidden.live.connected);
        assert!(hidden.link.generation > prior_generation);
        let rows = this.sidebar_rows("");
        let offline = rows
            .hosts
            .iter()
            .find(|row| row.host == "qa-alpha" && row.kind == HerdrKind::Herdr2)
            .unwrap_or_else(|| panic!("offline host"));
        assert!(offline.spaces.iter().all(|space| !space.current));
        let actual: Vec<_> = offline
            .spaces
            .iter()
            .map(|space| (space.id.clone(), space.name.clone(), space.tabs))
            .collect();
        assert_eq!(
            actual, identities,
            "offline document identities must survive"
        );
        match beta_kind {
            HerdrKind::Herdr1 => {
                let (client, _) = crate::mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("beta Herdr 1: {e}"));
                let generation = this.terminal.link.reset();
                this.terminal.link.install(generation, Ok(client));
            }
            HerdrKind::Herdr2 => {
                let (backend, _) = Host::default().recorded(false).unwrap_or_else(|e| panic!("beta Herdr 2: {e}"));
                this.connect_core_using(cx, move |_| Ok(backend));
            }
        }
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let connected = view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            this.poll_hidden(cx);
            this.terminal.reconnect.target == "qa-beta"
                && this.terminal.herdr_kind() == beta_kind
                && this.terminal.live.connected
        });
        if connected {
            break;
        }
        assert!(Instant::now() < deadline, "beta did not connect");
        std::thread::sleep(Duration::from_millis(5));
    }
}
#[gpui::test]
fn offline_doc_catalog_survives_destination_switch(cx: &mut TestAppContext) {
    switch_with_drawable_catalog(cx, false, None, HerdrKind::Herdr1, false);
}
#[gpui::test]
fn offline_doc_snapshots_unnoted_drawable_catalog_on_departure(cx: &mut TestAppContext) {
    switch_with_drawable_catalog(cx, true, None, HerdrKind::Herdr1, false);
}
#[gpui::test]
fn offline_doc_refuses_connected_old_boot(cx: &mut TestAppContext) {
    switch_with_drawable_catalog(cx, false, Some("boot"), HerdrKind::Herdr1, false);
}
#[gpui::test]
fn offline_doc_refuses_connected_old_generation(cx: &mut TestAppContext) {
    switch_with_drawable_catalog(cx, false, Some("generation"), HerdrKind::Herdr1, false);
}
#[gpui::test]
fn offline_doc_switch_to_herdr2_keeps_alpha(cx: &mut TestAppContext) {
    switch_with_drawable_catalog(cx, false, None, HerdrKind::Herdr2, false);
}
#[gpui::test]
fn offline_doc_switch_via_same_host_herdr1_keeps_alpha(cx: &mut TestAppContext) {
    switch_with_drawable_catalog(cx, false, None, HerdrKind::Herdr2, true);
}
#[test]
fn offline_doc_projection_preserves_document_rows() {
    use crate::core::{DocCatalog, DocSpace, SessionInfo};
    let doc = DocCatalog {
        state: DocRows::Readable(vec![
            DocSpace {
                id: "one".into(),
                name: "First".into(),
                auto_name: true,
                unconfirmed: false,
                folder: String::new(),
                tabs: Vec::new(),
                busy: Vec::new(),
            },
            DocSpace {
                id: "two".into(),
                name: "Second".into(),
                auto_name: false,
                unconfirmed: false,
                folder: String::new(),
                tabs: Vec::new(),
                busy: Vec::new(),
            },
        ]),
        selected: Some("two".into()),
        local: Vec::new(),
        unplaced: None,
        version: 1,
        made: None,
    };
    let listed = [SessionInfo {
        name: "default".into(),
        tabs: Vec::new(),
        confirmed: true,
        core_id: None,
        statuses: Vec::new(),
        created: 0,
        doc: Some(doc),
    }];
    assert!(
        matches!(listed[0].doc.as_ref().map(|doc| &doc.state), Some(DocRows::Readable(spaces)) if spaces[0].auto_name)
    );
    let state = SidebarState::default();
    let host = crate::shell::sidebar::model::HostEntry::new(
        "alpha",
        HerdrKind::Herdr2,
        HostLink::Offline(crate::shell::sidebar::model::OfflineReason::NotConnected),
    );
    let projected = rows::host_entry(host, "default", (&[], &listed), &[], &state);
    let actual: Vec<_> = projected
        .spaces
        .iter()
        .map(|s| (s.id.as_str(), s.name.as_str(), s.tabs, s.detail.as_str()))
        .collect();
    assert_eq!(
        actual,
        [
            ("default\0one", "First", 0, "Not connected"),
            ("default\0two", "Second", 0, "Not connected")
        ]
    );
}
fn reopen_second_space(cx: &mut TestAppContext, beta_core: bool) {
    let host = Host::default();
    host.set_live(&["t1", "t2", "t30"]);
    host.doc().set_silent(
        serde_json::from_str(include_str!("../../../fixtures/herdr-app/two-spaces.json"))
            .unwrap_or_else(|e| panic!("fixture: {e}")),
    );
    let alpha_probe = crate::core_mock::paste::Probe::default();
    let beta_probe = crate::core_mock::paste::Probe::default();
    let (backend, _) = host
        .with_paste(false, alpha_probe.clone())
        .unwrap_or_else(|e| panic!("mock: {e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| {
        this.select_host("qa-alpha");
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core_mode = true;
        this.terminal.core = Some(
            Session::start_doc(
                "qa-alpha".into(),
                generation,
                this.terminal.link.inbox.clone(),
                move || Ok(backend),
                None,
                Mailbox::detached(),
                herdr_doc_sync::DocPlan {
                    source: herdr_doc_sync::DocSource::Core,
                    period: Duration::from_millis(200),
                },
            )
            .unwrap_or_else(|e| panic!("start: {e}")),
        );
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    let identity = loop {
        let result = view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            if !this.terminal.live.connected || this.terminal.listed.rows.is_empty() {
                return None;
            }
            herdr2_hosts(&this.shell.sidebar, &this.terminal, &this.board.hidden_core)
                .first()
                .and_then(|row| row.spaces.get(1))
                .map(|row| row.id.clone())
        });
        if let Some(id) = result {
            break id;
        }
        assert!(Instant::now() < deadline, "document catalog");
        std::thread::sleep(Duration::from_millis(5));
    };
    // Leaving a host keeps it connected: Detach is what ends it here.
    view.update(cx, |this, _| this.detach_core());
    if beta_core {
        let beta = Host::default();
        beta.set_live(&["t1", "t2", "t30"]);
        beta.doc().set_silent(
            serde_json::from_str(include_str!("../../../fixtures/herdr-app/two-spaces.json"))
                .unwrap_or_else(|e| panic!("fixture: {e}")),
        );
        let (peer, _) = beta
            .with_paste(false, beta_probe.clone())
            .unwrap_or_else(|e| panic!("beta mock: {e}"));
        view.update(cx, |this, _| {
            this.select_host_kind("qa-beta", HerdrKind::Herdr2);
            let generation = this.terminal.link.reset_for_core();
            this.terminal.core = Some(
                Session::start_doc(
                    "qa-beta".into(),
                    generation,
                    this.terminal.link.inbox.clone(),
                    move || Ok(peer),
                    None,
                    Mailbox::detached(),
                    herdr_doc_sync::DocPlan {
                        source: herdr_doc_sync::DocSource::Core,
                        period: Duration::from_millis(200),
                    },
                )
                .unwrap_or_else(|e| panic!("beta start: {e}")),
            );
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let ready = view.update(cx, |this, cx| {
                this.poll_terminal(cx);
                this.terminal.live.connected && this.terminal.listed.rows.iter().any(|row| matches!(row.doc.as_ref().map(|doc| &doc.state), Some(DocRows::Readable(spaces)) if spaces.iter().any(|space| space.id == "sp00000000000000000000000000000016")))
            });
            if ready {
                break;
            }
            assert!(Instant::now() < deadline, "beta connection");
            std::thread::sleep(Duration::from_millis(5));
        }
    } else {
        view.update(cx, |this, _| {
            this.select_host_kind("qa-beta", HerdrKind::Herdr1)
        });
    }
    let previous_attachments = host.doc().attachments().len();
    let (backend, _) = host
        .with_paste(false, alpha_probe.clone())
        .unwrap_or_else(|e| panic!("reopen mock: {e}"));
    view.update(cx, |this, cx| {
        let generation = this
            .board
            .hidden_core
            .get("qa-alpha")
            .unwrap_or_else(|| panic!("hidden host"))
            .link
            .generation;
        this.terminal.core_test_backend = Some(backend);
        this.open_herdr2_row("qa-alpha", "", generation, CoreRow::Space(identity), cx)
            .unwrap_or_else(|e| panic!("open: {e}"));
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let ready = view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            this.terminal.live.connected
        });
        if ready {
            break;
        }
        assert!(Instant::now() < deadline, "reopened connection");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(&host.doc().attachments()[previous_attachments..], ["t30"]);
    view.update(cx, |this, _| {
        let catalog = this
            .terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core"))
            .sessions(this.terminal.live.input_epoch);
        let doc = catalog
            .iter()
            .find_map(|row| row.doc.as_ref())
            .unwrap_or_else(|| panic!("fresh document"));
        assert_eq!(
            doc.selected.as_deref(),
            Some("sp00000000000000000000000000000016")
        );
        assert_eq!(
            crate::board::snapshot(&this.terminal.live)
                .and_then(|surface| surface.focused_pane_id.as_deref()),
            Some("t30")
        );
        let destination =
            crate::terminal_input::destination(&this.terminal.live, this.terminal.link.generation)
                .unwrap_or_else(|| panic!("destination"));
        this.terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core"))
            .send(crate::core::Command::Input(
                destination,
                sheprd_backend::ClientPaneInputEvent::TextCommit("offline-marker".into()),
            ))
            .unwrap_or_else(|e| panic!("input: {e}"));
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let found = alpha_probe.lock().inputs.iter().any(|(terminal, bytes)| {
            terminal == "t30"
                && bytes
                    .windows(b"offline-marker".len())
                    .any(|part| part == b"offline-marker")
        });
        if found {
            break;
        }
        assert!(Instant::now() < deadline, "marker did not reach alpha t30");
        std::thread::sleep(Duration::from_millis(5));
    }
    let inputs = alpha_probe.lock();
    assert_eq!(
        inputs
            .inputs
            .iter()
            .filter(|(terminal, bytes)| terminal == "t30"
                && bytes
                    .windows(b"offline-marker".len())
                    .any(|part| part == b"offline-marker"))
            .count(),
        1
    );
    assert!(beta_probe.lock().inputs.iter().all(|(_, bytes)| {
        !bytes
            .windows(b"offline-marker".len())
            .any(|part| part == b"offline-marker")
    }));
}
#[gpui::test]
fn offline_doc_reopens_second_space(cx: &mut TestAppContext) {
    reopen_second_space(cx, false);
}
#[gpui::test]
fn offline_doc_reopens_from_identical_herdr2_host(cx: &mut TestAppContext) {
    reopen_second_space(cx, true);
}
fn offline_doc_cached(
    state: DocRows,
    local_tabs: usize,
    confirmed: bool,
) -> crate::core::SessionInfo {
    crate::core::SessionInfo {
        name: "default".into(),
        tabs: Vec::new(),
        confirmed,
        core_id: Some("core".into()),
        statuses: Vec::new(),
        created: 0,
        doc: Some(crate::core::DocCatalog {
            state,
            selected: None,
            local: (0..local_tabs).map(|n| vec![format!("t9{n}")]).collect(),
            unplaced: None,
            version: 1,
            made: None,
        }),
    }
}
#[test]
fn offline_doc_resolver_rejects_malformed_and_unlisted_identities() {
    let listed = [offline_doc_cached(DocRows::Readable(Vec::new()), 0, true)];
    for identity in [
        "",
        "default",
        "default\0",
        "default\0missing",
        "other\0id",
        "default\0id\0extra",
    ] {
        assert!(
            rows::offline_target(identity, &listed).is_none(),
            "accepted {identity:?}"
        );
    }
    let unconfirmed = [offline_doc_cached(DocRows::Unreadable, 0, false)];
    assert!(rows::offline_target("default", &unconfirmed).is_none());
}
#[test]
fn offline_doc_empty_unreadable_and_local_rules() {
    use crate::shell::sidebar::model::{HostEntry, OfflineReason};
    let project = |listed: &[crate::core::SessionInfo]| {
        let host = HostEntry::new(
            "alpha",
            HerdrKind::Herdr2,
            HostLink::Offline(OfflineReason::NotConnected),
        );
        rows::host_entry(
            host,
            "default",
            (&[], listed),
            &[],
            &SidebarState::default(),
        )
        .spaces
    };
    assert!(project(&[offline_doc_cached(DocRows::Readable(Vec::new()), 0, true)]).is_empty());
    let local = [offline_doc_cached(DocRows::Readable(Vec::new()), 2, true)];
    let rendered = project(&local);
    assert_eq!(
        rendered
            .iter()
            .map(|row| (row.id.as_str(), row.tabs, row.detail.as_str()))
            .collect::<Vec<_>>(),
        [("default", 2, "Not connected")]
    );
    assert!(matches!(
        rows::offline_target("default", &local),
        Some((_, Some(crate::core::InitialDocSelection::Local)))
    ));
    let unreadable = [offline_doc_cached(DocRows::Unreadable, 0, true)];
    assert_eq!(project(&unreadable).len(), 1);
    assert!(matches!(
        rows::offline_target("default", &unreadable),
        Some((_, None))
    ));
    assert!(project(&[offline_doc_cached(DocRows::Unreadable, 0, false)]).is_empty());
}
macro_rules! offline_doc_refusal_test {
    ($name:ident, $prepare:expr, $target:expr, $generation:expr) => {
        #[gpui::test]
        fn $name(cx: &mut TestAppContext) {
            let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
            let (backend, _) = Host::default()
                .recorded(false)
                .unwrap_or_else(|e| panic!("mock: {e}"));
            view.update(cx, |this, cx| {
                this.select_host("qa-alpha");
                this.terminal.core_mode = true;
                this.terminal.open = true;
                this.setup.busy = false;
                this.terminal.listed.rows =
                    vec![offline_doc_cached(DocRows::Readable(Vec::new()), 1, true)];
                this.terminal.core_test_backend = Some(backend);
                ($prepare)(this);
                let generation = ($generation)(this.terminal.link.generation);
                let result = this.open_herdr2_row("qa-alpha", "", generation, ($target)(), cx);
                assert!(result.is_err(), "row must be refused");
                assert_eq!(this.terminal.reconnect.target, "qa-alpha");
                assert!(
                    this.terminal.core_test_backend.is_some(),
                    "must not start a dial"
                );
            });
        }
    };
}
use crate::shell::herdr2_frame::sidebar::CoreRow;
offline_doc_refusal_test!(
    offline_doc_refuses_stale_generation,
    |_: &mut Smoke| {},
    || CoreRow::Space("default".into()),
    |generation: u64| generation.wrapping_add(1)
);
offline_doc_refusal_test!(
    offline_doc_refuses_offline_agent,
    |_: &mut Smoke| {},
    || CoreRow::Agent("default".into()),
    |generation: u64| generation
);
offline_doc_refusal_test!(
    offline_doc_refuses_busy_setup,
    |this: &mut Smoke| this.setup.busy = true,
    || CoreRow::Space("default".into()),
    |generation: u64| generation
);
offline_doc_refusal_test!(
    offline_doc_refuses_suspended,
    |this: &mut Smoke| this.terminal.reconnect.suspended = true,
    || CoreRow::Space("default".into()),
    |generation: u64| generation
);
offline_doc_refusal_test!(
    offline_doc_refuses_sheet,
    |this: &mut Smoke| this.settings_modal = true,
    || CoreRow::Space("default".into()),
    |generation: u64| generation
);
offline_doc_refusal_test!(
    offline_doc_refuses_new_space,
    |this: &mut Smoke| this.shell.herdr2.new_space = Some(Default::default()),
    || CoreRow::Space("default".into()),
    |generation: u64| generation
);
offline_doc_refusal_test!(
    offline_doc_refuses_connected_stale_row,
    |this: &mut Smoke| this.terminal.live.connected = true,
    || CoreRow::Space("default".into()),
    |generation: u64| generation
);
#[gpui::test]
fn offline_doc_refuses_wrong_kind(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (backend, _) = Host::default()
        .recorded(false)
        .unwrap_or_else(|e| panic!("mock: {e}"));
    view.update(cx, |this, cx| {
        this.select_host("qa-beta");
        this.setup.busy = false;
        this.terminal.core_test_backend = Some(backend);
        let mut hidden = TerminalView::default();
        hidden.reconnect.target = "qa-alpha".into();
        hidden.listed.rows = vec![offline_doc_cached(DocRows::Readable(Vec::new()), 1, true)];
        let generation = hidden.link.generation;
        this.board.hidden_core.insert("qa-alpha".into(), hidden);
        assert!(
            this.open_herdr2_row(
                "qa-alpha",
                "",
                generation,
                CoreRow::Space("default".into()),
                cx
            )
            .is_err(),
            "wrong kind must be refused"
        );
        assert_eq!(this.terminal.reconnect.target, "qa-beta");
        assert!(
            this.terminal.core_test_backend.is_some(),
            "must not start a dial"
        );
    });
}
#[test]
fn offline_doc_refuses_suffix_on_named_session() {
    let mut row = offline_doc_cached(DocRows::Unreadable, 0, true);
    row.name = "other".into();
    row.doc = None;
    assert!(rows::offline_target("other\0id", &[row]).is_none());
}
fn offline_doc_cached_space(id: &str, local: usize) -> crate::core::SessionInfo {
    let space = crate::core::DocSpace {
        id: id.into(),
        name: "Document".into(),
        auto_name: false,
        unconfirmed: false,
        folder: String::new(),
        tabs: Vec::new(),
        busy: Vec::new(),
    };
    offline_doc_cached(DocRows::Readable(vec![space]), local, true)
}
#[test]
fn offline_doc_refuses_unknown_document_id() {
    assert!(
        rows::offline_target("default\0missing", &[offline_doc_cached_space("exists", 0)])
            .is_none()
    );
}
#[test]
fn offline_doc_refuses_default_without_local_tabs() {
    assert!(rows::offline_target("default", &[offline_doc_cached_space("exists", 0)]).is_none());
}
#[test]
fn offline_doc_refuses_empty_document_id() {
    assert!(rows::offline_target("default\0", &[offline_doc_cached_space("", 0)]).is_none());
}
#[test]
fn offline_doc_refuses_embedded_nul_document_id() {
    assert!(
        rows::offline_target(
            "default\0one\0two",
            &[offline_doc_cached_space("one\0two", 0)]
        )
        .is_none()
    );
}
#[test]
fn offline_doc_refuses_empty_session() {
    let mut row = offline_doc_cached(DocRows::Unreadable, 0, true);
    row.name.clear();
    row.doc = None;
    assert!(rows::offline_target("", &[row]).is_none());
}
#[test]
fn offline_doc_resolver_uses_confirmed_cached_session() {
    let mut old = offline_doc_cached(DocRows::Unreadable, 0, false);
    old.core_id = Some("wrong".into());
    let mut current = offline_doc_cached(DocRows::Unreadable, 0, true);
    current.core_id = Some("correct".into());
    let listed = [old, current];
    let (selected, _) =
        rows::offline_target("default", &listed).unwrap_or_else(|| panic!("confirmed row"));
    assert_eq!(selected.core_id.as_deref(), Some("correct"));
}
#[test]
fn offline_doc_forgets_cached_agent_activity() {
    use crate::shell::sidebar::{AgentIdentity, Observed};
    let state = SidebarState::default();
    let identity = AgentIdentity {
        host: "alpha".into(),
        kind: HerdrKind::Herdr2,
        pane: "t1".into(),
    };
    let status = raw("t1", Some("working"));
    state.observe(
        "alpha",
        HerdrKind::Herdr2,
        "previous",
        &[Observed {
            pane: "t1".into(),
            status: core_status_to_sidebar(Some(&status)),
            seq: 1,
        }],
    );
    state.observe(
        "alpha",
        HerdrKind::Herdr2,
        "previous",
        &[Observed {
            pane: "t1".into(),
            status: core_status_to_sidebar(Some(&status)),
            seq: 2,
        }],
    );
    assert!(state.received(&identity) > 0);
    let mut session = offline_doc_cached_space("one", 0);
    session.statuses.push(status);
    let entry = crate::shell::sidebar::model::HostEntry::new(
        "alpha",
        HerdrKind::Herdr2,
        HostLink::Offline(crate::shell::sidebar::model::OfflineReason::NotConnected),
    );
    let entry = rows::host_entry(entry, "default", (&[], &[session]), &[], &state);
    assert_eq!(state.received(&identity), 0);
    let status = raw("t1", Some("working"));
    state.observe(
        "alpha",
        HerdrKind::Herdr2,
        "herdr2-0",
        &[Observed {
            pane: "t1".into(),
            status: core_status_to_sidebar(Some(&status)),
            seq: 3,
        }],
    );
    assert_eq!(
        state.received(&identity),
        0,
        "offline status must not seed receive order"
    );
    assert!(entry.agents.is_empty());
    assert!(
        entry
            .spaces
            .iter()
            .all(|space| space.dot == SidebarStatus::NoStatus
                && !space.needs_you
                && !space.error_tag)
    );
    assert!(
        entry
            .spaces
            .iter()
            .all(|space| space.detail == "Not connected")
    );
}
fn install_offline_fixture(this: &mut Smoke) {
    this.select_host("qa-beta");
    this.terminal.open = true;
    let mut alpha = TerminalView {
        core_mode: true,
        ..TerminalView::default()
    };
    alpha.reconnect.target = "qa-alpha".into();
    alpha.listed.current = "default".into();
    alpha.listed.rows = vec![offline_doc_cached_space("one", 0)];
    this.board.hidden_core.insert("qa-alpha".into(), alpha);
}
#[gpui::test]
fn offline_doc_search_preserves_full_identity_and_rejects_stale_row(cx: &mut TestAppContext) {
    use crate::shell::search::results::{self, CoreTarget, RowTable, RowTarget};
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, cx| {
        install_offline_fixture(this);
        let mut table = RowTable::default();
        let (_, targets) = results::build(this, "Document", &mut table);
        let (id, target) = targets.iter().find(|(_, target)| matches!(target, RowTarget::Herdr2 { row: CoreTarget::Space(id), .. } if id == "default\0one")).cloned().unwrap_or_else(|| panic!("document search target"));
        table.replace(7, targets);
        assert_eq!(table.lookup(7, id), Some(&target));
        this.board.hidden_core.get_mut("qa-alpha").unwrap_or_else(|| panic!("alpha")).link.generation += 1;
        let RowTarget::Herdr2 { host, boot, generation, row } = table.lookup(7, id).cloned().unwrap_or_else(|| panic!("retained search target")) else { panic!("wrong route"); };
        assert!(this.open_herdr2_row(&host, &boot, generation, row.core(), cx).is_err(), "stale search must be refused");
        assert_eq!(this.terminal.reconnect.target, "qa-beta");
    });
}
#[gpui::test]
fn offline_doc_rows_have_sidebar_bounds(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(1000.)));
    view.update(cx, |this, cx| {
        install_offline_fixture(this);
        cx.notify();
    });
    cx.run_until_parked();
    let sidebar = cx
        .debug_bounds("sidebar-list")
        .unwrap_or_else(|| panic!("sidebar"));
    let row = cx
        .debug_bounds("sidebar-core-space-qa-alpha-default\0one")
        .unwrap_or_else(|| panic!("document row is not rendered"));
    assert!(sidebar.contains(&row.origin), "row is outside the sidebar");
}
#[gpui::test]
fn offline_doc_failed_reopen_retains_cache_then_refresh_replaces_it(cx: &mut TestAppContext) {
    let host = Host::default();
    host.set_live(&["t1", "t2", "t30"]);
    let mut value: serde_json::Value =
        serde_json::from_str(include_str!("../../../fixtures/herdr-app/two-spaces.json"))
            .unwrap_or_else(|e| panic!("fixture: {e}"));
    host.doc().set_silent(value.clone());
    let (peer, _) = host.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| {
        this.select_host("qa-alpha");
        this.terminal.core_mode = true;
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core = Some(
            Session::start_doc(
                "qa-alpha".into(),
                generation,
                this.terminal.link.inbox.clone(),
                move || Ok(peer),
                None,
                Mailbox::detached(),
                herdr_doc_sync::DocPlan {
                    source: herdr_doc_sync::DocSource::Core,
                    period: Duration::from_millis(200),
                },
            )
            .unwrap_or_else(|e| panic!("initial: {e}")),
        );
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let ready = view.update(cx, |this, cx| { this.poll_terminal(cx); this.terminal.live.connected && this.terminal.listed.rows.iter().any(|row| matches!(row.doc.as_ref().map(|doc| &doc.state), Some(DocRows::Readable(spaces)) if spaces.len() == 2)) });
        if ready {
            break;
        }
        assert!(Instant::now() < deadline, "initial document");
        std::thread::sleep(Duration::from_millis(5));
    }
    view.update(cx, |this, _| this.detach_core());
    host.doc().set_silent(
        serde_json::from_str(include_str!(
            "../../../fixtures/herdr-app/unreadable-root.json"
        ))
        .unwrap_or_else(|e| panic!("unreadable: {e}")),
    );
    let (peer, _) = host
        .recorded(false)
        .unwrap_or_else(|e| panic!("failure peer: {e}"));
    view.update(cx, |this, cx| {
        this.terminal.core_test_backend = Some(peer);
        let generation = this.terminal.link.generation;
        this.open_herdr2_row(
            "qa-alpha",
            "",
            generation,
            CoreRow::Space("default\0sp00000000000000000000000000000016".into()),
            cx,
        )
        .unwrap_or_else(|e| panic!("reopen: {e}"));
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let failed = view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            this.terminal
                .live
                .status
                .contains("Document layout unavailable")
        });
        if failed {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "unreadable selection did not fail"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    view.update(cx, |this, _| {
        assert!(!this.terminal.live.connected);
        let entry = herdr2_hosts(&this.shell.sidebar, &this.terminal, &this.board.hidden_core)
            .into_iter()
            .find(|entry| entry.host == "qa-alpha")
            .unwrap_or_else(|| panic!("offline host"));
        assert_eq!(
            entry
                .spaces
                .iter()
                .map(|space| space.name.as_str())
                .collect::<Vec<_>>(),
            ["Build", "beta"]
        );
    });
    value["spaces"][0]["name"] = serde_json::json!("Renamed");
    value["spaces"]
        .as_array_mut()
        .unwrap_or_else(|| panic!("spaces"))
        .pop();
    host.set_live(&["t1", "t2"]);
    host.doc().set_silent(value);
    let (peer, _) = host
        .recorded(false)
        .unwrap_or_else(|e| panic!("refresh peer: {e}"));
    view.update(cx, |this, _| {
        this.terminal.core.take();
        let generation = this.terminal.link.reset_for_core();
        this.terminal.live = crate::live::Live::default();
        this.terminal.core = Some(
            Session::start_doc(
                "qa-alpha".into(),
                generation,
                this.terminal.link.inbox.clone(),
                move || Ok(peer),
                None,
                Mailbox::detached(),
                herdr_doc_sync::DocPlan {
                    source: herdr_doc_sync::DocSource::Core,
                    period: Duration::from_millis(200),
                },
            )
            .unwrap_or_else(|e| panic!("refresh: {e}")),
        );
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let ready = view.update(cx, |this, cx| { this.poll_terminal(cx); this.terminal.live.connected && this.terminal.listed.rows.iter().any(|row| matches!(row.doc.as_ref().map(|doc| &doc.state), Some(DocRows::Readable(spaces)) if spaces.len() == 1 && spaces[0].name == "Renamed")) });
        if ready {
            break;
        }
        assert!(Instant::now() < deadline, "authoritative refresh");
        std::thread::sleep(Duration::from_millis(5));
    }
    view.update(cx, |this, _| {
        this.detach_core();
        let entry = herdr2_hosts(&this.shell.sidebar, &this.terminal, &this.board.hidden_core)
            .into_iter()
            .find(|entry| entry.host == "qa-alpha")
            .unwrap_or_else(|| panic!("refreshed host"));
        assert_eq!(
            entry
                .spaces
                .iter()
                .map(|space| space.name.as_str())
                .collect::<Vec<_>>(),
            ["Renamed"]
        );
    });
}
#[test]
fn offline_doc_untrusted_label_is_bounded_and_single_line() {
    let input = format!("alpha\n{}", "x".repeat(300));
    let result = rows::one_line(&input);
    assert_eq!(result.chars().count(), 160);
    assert!(result.starts_with("alpha "));
    assert!(!result.chars().any(char::is_control));
}
