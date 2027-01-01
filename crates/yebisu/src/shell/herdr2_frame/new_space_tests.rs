use super::*;

#[gpui::test]
fn new_space_asks_for_the_host_and_the_herdr(cx: &mut gpui::TestAppContext) {
    let setup = crate::hosts::test_support::named_setup();
    let hosts = host_choices(
        &setup,
        [
            ("dev@mini.local".into(), HerdrKind::Herdr1),
            ("dev@studio.local".into(), HerdrKind::Herdr1),
            ("dev@studio.local".into(), HerdrKind::Herdr2),
        ],
    );
    let mut chooser = Chooser::new(hosts);
    assert_eq!(
        chooser.selection(),
        None,
        "the host must be chosen on every invocation"
    );
    chooser.select_host(0);
    assert_eq!(chooser.hosts[0].name.display(), "Studio Mac");
    assert_eq!(
        chooser.selection(),
        Some(("dev@studio.local", HerdrKind::Herdr2))
    );
    chooser.select_kind(HerdrKind::Herdr1);
    assert_eq!(
        chooser.selection(),
        Some(("dev@studio.local", HerdrKind::Herdr1))
    );
    assert_eq!(chooser.hosts[1].name.display(), "mini");
    chooser.select_host(1);
    chooser.select_kind(HerdrKind::Herdr2);
    assert_eq!(
        chooser.selection(),
        Some(("dev@mini.local", HerdrKind::Herdr1))
    );
    chooser.select_host(0);
    assert_eq!(
        chooser.selection(),
        Some(("dev@studio.local", HerdrKind::Herdr2))
    );

    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, cx| {
        this.setup = crate::hosts::test_support::named_setup();
        this.terminal.reconnect.target = "dev@studio.local".into();
        this.terminal.open = true;
        this.terminal.live.connected = true;
        this.shell
            .herdr2
            .confirm_session("dev@studio.local", "default");
        this.open_new_space(cx);
    });
    cx.run_until_parked();
    let row = cx
        .debug_bounds("new-space-host-0")
        .unwrap_or_else(|| panic!("host chooser must be drawn"));
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    view.read_with(cx, |this, _| {
        assert_eq!(
            this.shell
                .herdr2
                .new_space
                .as_ref()
                .and_then(Chooser::selection),
            Some(("dev@studio.local", HerdrKind::Herdr2))
        );
    });
}

const HOST: &str = "sandbox";

fn choose(view: &gpui::Entity<Smoke>, cx: &mut gpui::VisualTestContext, kind: HerdrKind) {
    view.update(cx, |this, cx| {
        this.open_new_space(cx);
        let chooser = this
            .shell
            .herdr2
            .new_space
            .as_mut()
            .unwrap_or_else(|| panic!("chooser must open"));
        chooser.hosts = vec![make_host(
            HostName::new(HOST),
            vec![HerdrKind::Herdr1, HerdrKind::Herdr2],
        )];
        chooser.select_host(0);
        chooser.select_kind(kind);
    });
    cx.run_until_parked();
}

fn click(cx: &mut gpui::VisualTestContext, name: &'static str) {
    let center = cx
        .debug_bounds(name)
        .unwrap_or_else(|| panic!("missing {name}"))
        .center();
    cx.simulate_click(center, gpui::Modifiers::none());
}

#[track_caller]
fn wait(
    view: &gpui::Entity<Smoke>,
    cx: &mut gpui::VisualTestContext,
    condition: impl Fn(&Smoke) -> bool,
) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        condition(this)
    }) {
        assert!(std::time::Instant::now() < until, "peer did not settle");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn open_herdr1(
    view: &gpui::Entity<Smoke>,
    cx: &mut gpui::VisualTestContext,
) -> std::sync::mpsc::Receiver<sheprd_client::protocol::ClientMessage> {
    let (client, receipts) = crate::mock_peer::connect_recorded(1)
        .unwrap_or_else(|error| panic!("Herdr 1 peer: {error}"));
    view.update(cx, |this, _| {
        this.select_host(HOST);
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
    });
    wait(view, cx, |this| this.terminal.live.surface.is_some());
    cx.run_until_parked();
    receipts
}

fn workspace_peer() -> crate::Result<(
    sheprd_client::Client,
    std::sync::mpsc::Receiver<sheprd_client::protocol::ClientMessage>,
)> {
    use sheprd_client::{
        ConnectOptions, ConnectTarget, Stream,
        protocol::{endpoint::*, *},
    };

    let (local, mut peer) = Stream::pair()?;
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(
        move || -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
            peer.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
            let _: ClientMessage = read_message(&mut peer, MAX_FRAME_SIZE)?;
            let mut welcome: serde_json::Value =
                serde_json::from_str(include_str!("../../../fixtures/endpoint-welcome-v1.json"))?;
            welcome["server_version"] = sheprd_client::MIN_HERDR_VERSION.into();
            welcome["methods"] = serde_json::json!(["workspace.create"]);
            for (kind, data) in [
                (ENDPOINT_WELCOME_KIND, welcome.to_string()),
                (
                    ENDPOINT_SNAPSHOT_KIND,
                    crate::mock_peer::SNAPSHOT.to_owned(),
                ),
            ] {
                write_message(
                    &mut peer,
                    &ServerMessage::EndpointControl {
                        kind: kind.into(),
                        data,
                    },
                    MAX_FRAME_SIZE,
                )?;
            }
            write_message(
                &mut peer,
                &ServerMessage::PaneSurface(crate::mock_peer::surface(7)),
                MAX_FRAME_SIZE,
            )?;
            loop {
                let message: ClientMessage = read_message(&mut peer, MAX_FRAME_SIZE)?;
                let done = matches!(message, ClientMessage::ClientShellEndpointRequest { .. });
                send.send(message)?;
                if done {
                    return Ok(());
                }
            }
        },
    );
    let client = sheprd_client::connect_with_connector(
        ConnectTarget::Local,
        ConnectOptions::default(),
        true,
        move |_, _| Ok(local),
    )
    .map_err(|error| crate::Error::Ssh(error.to_string()))?;
    Ok((client, receive))
}

#[gpui::test]
fn new_space_create_sends_herdr1_workspace_request(cx: &mut gpui::TestAppContext) {
    use sheprd_client::protocol::ClientMessage;

    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, receipts) =
        workspace_peer().unwrap_or_else(|error| panic!("workspace peer: {error}"));
    view.update(cx, |this, _| {
        this.select_host(HOST);
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
    });
    wait(&view, cx, |this| {
        this.terminal.live.surface.is_some()
            && crate::actions::catalog(&this.terminal)
                .iter()
                .any(|row| row.available && row.info.command == sheprd_commands::Command::Workspace)
    });
    choose(&view, cx, HerdrKind::Herdr1);
    view.update(cx, |this, _| this.setup.busy = true);
    click(cx, "new-space-create-0");
    view.update(cx, |this, _| {
        assert!(this.new_space_open(), "setup must block Workspace creation");
        assert!(this.terminal.live.status.contains("host setup"));
        this.setup.busy = false;
    });
    click(cx, "new-space-create-0");
    view.read_with(cx, |this, _| assert!(!this.new_space_open()));
    loop {
        match receipts.recv_timeout(std::time::Duration::from_secs(3)) {
            Ok(ClientMessage::ClientShellEndpointRequest { request, .. }) => {
                let request: serde_json::Value = serde_json::from_str(&request)
                    .unwrap_or_else(|error| panic!("workspace request: {error}"));
                assert_eq!(request["method"], "workspace.create");
                break;
            }
            Ok(
                ClientMessage::ClientShellResize { .. } | ClientMessage::ClientShellFocus { .. },
            ) => {}
            message => panic!("expected workspace.create, received {message:?}"),
        }
    }
}

#[gpui::test]
fn new_space_create_uses_the_default_session_and_remembers_only_ready_session(
    cx: &mut gpui::TestAppContext,
) {
    // #144 decision 10 (AC10): Herdr 2's New space is a space in the
    // `default` core's document; no `space-<ms>` session is started.
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    choose(&view, cx, HerdrKind::Herdr2);
    let (mock, _) =
        crate::core_mock::recorded(false).unwrap_or_else(|error| panic!("Herdr 2 peer: {error}"));
    view.update(cx, |this, _| this.terminal.core_test_backend = Some(mock));
    click(cx, "new-space-create-0");
    let name = view.read_with(cx, |this, _| {
        // Create closes the sheet. This peer keeps no document, so its
        // refusal, as soon as it is here, brings the sheet back (#981).
        if let Some(sheet) = &this.shell.herdr2.new_space {
            assert!(sheet.error.is_some(), "Create left the sheet open");
        }
        this.terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("Create must start Herdr 2"))
            .name()
            .to_owned()
    });
    assert_eq!(name, "default", "no space-<ms> session");
    wait(&view, cx, |this| this.terminal.live.connected);
    wait(&view, cx, |this| {
        let sheet = this.shell.herdr2.new_space.as_ref();
        sheet.is_some_and(|sheet| sheet.error.is_some())
    });
    cx.run_until_parked();
    view.update(cx, |this, cx| {
        assert_eq!(this.shell.herdr2.selected_session(HOST), name);
        this.connect_named_core(HOST.into(), "failed".into(), None, cx)
            .unwrap_or_else(|error| panic!("worker start: {error}"));
        assert_eq!(this.shell.herdr2.selected_session(HOST), name);
    });
    wait(&view, cx, |this| {
        this.terminal.live.status.contains("/failed")
    });
    view.read_with(cx, |this, _| {
        assert_eq!(this.shell.herdr2.selected_session(HOST), name);
    });
}

#[gpui::test]
fn herdr2_new_space_writes_document_space(cx: &mut gpui::TestAppContext) {
    use crate::core::herdr_doc_sync::{DocPlan, DocSource};
    let host = crate::core_mock::Host::default();
    // Every terminal the document names is live: a space whose terminals
    // ended would be taken out of it (`core/ended_spaces.rs`).
    host.set_live(&["t1", "t2", "t30"]);
    host.doc().set_silent(
        serde_json::from_str(include_str!("../../../fixtures/herdr-app/two-spaces.json"))
            .unwrap_or_else(|error| panic!("fixture: {error}")),
    );
    let (backend, _) = host
        .recorded(false)
        .unwrap_or_else(|error| panic!("Herdr 2 peer: {error}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| {
        this.select_host(HOST);
        this.terminal.reconnect.begin(HOST.into());
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core_mode = true;
        this.terminal.core = Some(
            crate::core::Session::start_doc(
                HOST.into(),
                generation,
                this.terminal.link.inbox.clone(),
                move || Ok(backend),
                None,
                crate::shell::single_pane::Mailbox::detached(),
                DocPlan {
                    source: DocSource::Core,
                    period: std::time::Duration::from_millis(200),
                },
            )
            .unwrap_or_else(|error| panic!("start: {error}")),
        );
    });
    wait(&view, cx, |this| !this.core_tabs().is_empty());
    choose(&view, cx, HerdrKind::Herdr2);
    click(cx, "new-space-create-0");
    let spaces = || host.doc().doc().0["spaces"].as_array().map_or(0, Vec::len);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while spaces() != 3 {
        assert!(std::time::Instant::now() < until, "no document space");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    view.read_with(cx, |this, _| {
        let core = this
            .terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core"));
        assert_eq!(
            core.name(),
            "default",
            "the same session, not a space-<ms> one"
        );
    });
    assert_eq!(host.doc().sets().len(), 1);
}

#[gpui::test]
fn new_space_cancel_and_escape_do_not_connect(cx: &mut gpui::TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let _peer = open_herdr1(&view, cx);
    for escape in [false, true] {
        choose(&view, cx, HerdrKind::Herdr2);
        if escape {
            view.update(cx, |this, cx| {
                this.terminal.needs_focus = true;
                cx.notify();
            });
            cx.run_until_parked();
            cx.simulate_keystrokes("escape");
        } else {
            click(cx, "new-space-cancel-0");
        }
        view.read_with(cx, |this, _| {
            assert!(!this.new_space_open());
            assert!(this.terminal.core.is_none(), "dismissal started a worker");
            assert_eq!(this.shell.herdr2.selected_session(HOST), "default");
        });
    }
}

#[gpui::test]
fn new_space_create_explains_why_connection_was_refused(cx: &mut gpui::TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    choose(&view, cx, HerdrKind::Herdr2);
    view.update(cx, |this, _| this.terminal.reconnect.suspended = true);
    click(cx, "new-space-create-0");
    view.read_with(cx, |this, _| {
        assert!(this.terminal.core.is_none());
        assert!(this.terminal.live.status.contains("Resume the app"));
        assert!(
            this.shell
                .herdr2
                .new_space
                .as_ref()
                .and_then(|chooser| chooser.error.as_deref())
                .is_some_and(|error| error.contains("Resume the app"))
        );
    });
}

#[gpui::test]
fn new_space_keeps_focus_keys_and_paste_off_the_terminal_wire(cx: &mut gpui::TestAppContext) {
    use sheprd_backend::ClientPaneInputEvent;

    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.update(|window, _| window.activate_window());
    let receipts = open_herdr1(&view, cx);
    choose(&view, cx, HerdrKind::Herdr1);
    view.update(cx, |this, cx| {
        this.terminal.input.fresh_gesture();
        this.terminal.needs_focus = true;
        cx.notify();
    });
    cx.run_until_parked();
    let terminal_focused =
        cx.update(|window, cx| view.update(cx, |this, _| this.terminal_focus.is_focused(window)));
    cx.simulate_keystrokes("up");
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("must stay local".into()));
            this.native_menu_action(crate::edit_menu::EditAction::Paste, None, window, cx);
            assert!(this.new_space_open());
            this.terminal
                .link
                .handle
                .as_ref()
                .unwrap_or_else(|| panic!("live peer handle"))
                .send_input(
                    "boot-v1",
                    "w1:p1",
                    [ClientPaneInputEvent::Paste("modal FIFO fence".into())],
                )
                .unwrap_or_else(|error| panic!("queue peer fence: {error}"));
        });
    });
    let leaked = pane_input_before_fence(&receipts, "modal FIFO fence");
    assert!(
        leaked.is_empty(),
        "input leaked before FIFO fence: {leaked:?}"
    );
    assert!(
        !terminal_focused,
        "terminal reclaimed focus behind the chooser"
    );
}

fn pane_input_before_fence(
    receipts: &std::sync::mpsc::Receiver<sheprd_client::protocol::ClientMessage>,
    fence: &str,
) -> Vec<sheprd_backend::ClientPaneInputEvent> {
    use sheprd_backend::ClientPaneInputEvent;
    use sheprd_client::protocol::ClientMessage;

    let mut leaked = Vec::new();
    loop {
        match receipts.recv_timeout(std::time::Duration::from_secs(3)) {
            Ok(ClientMessage::ClientShellPaneInput { events, .. }) => {
                if events == [ClientPaneInputEvent::Paste(fence.into())] {
                    return leaked;
                }
                leaked.extend(events);
            }
            Ok(
                ClientMessage::ClientShellResize { .. } | ClientMessage::ClientShellFocus { .. },
            ) => {}
            message => panic!("expected FIFO fence, received {message:?}"),
        }
    }
}

#[gpui::test]
fn new_space_owns_keys_and_direct_paste_after_forced_terminal_focus(cx: &mut gpui::TestAppContext) {
    use crate::shell::footer::keys::KeyOwner;
    use sheprd_backend::ClientPaneInputEvent;

    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.update(|window, _| window.activate_window());
    let receipts = open_herdr1(&view, cx);
    choose(&view, cx, HerdrKind::Herdr1);
    let (owner, owns_text, reads) = cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            // Exercise the shared input routes before the sheet draws again.
            this.terminal_focus.focus(window, cx);
            assert!(this.terminal_focus.is_focused(window));
            this.terminal.size = None;
            this.terminal.input.fresh_gesture();
            this.terminal_key_down(
                &gpui::KeyDownEvent {
                    keystroke: gpui::Keystroke::parse("up")
                        .unwrap_or_else(|error| panic!("key fixture: {error}")),
                    is_held: false,
                    prefer_character_input: false,
                },
                window,
                cx,
            );
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("must stay local".into()));
            let before = this.handoff.clipboard_reads;
            this.start_paste(false, cx);
            this.flush_terminal();
            this.terminal
                .link
                .handle
                .as_ref()
                .unwrap_or_else(|| panic!("live peer handle"))
                .send_input(
                    "boot-v1",
                    "w1:p1",
                    [ClientPaneInputEvent::Paste(
                        "forced-focus FIFO fence".into(),
                    )],
                )
                .unwrap_or_else(|error| panic!("queue peer fence: {error}"));
            (
                this.key_owner(),
                this.terminal_owns_text_input(),
                this.handoff.clipboard_reads - before,
            )
        })
    });
    assert_eq!(
        reads, 0,
        "Paste read the terminal clipboard behind New space"
    );
    cx.run_until_parked();
    let leaked = pane_input_before_fence(&receipts, "forced-focus FIFO fence");
    assert!(
        leaked.is_empty(),
        "input reached the peer behind New space: {leaked:?}"
    );
    assert_eq!(owner, KeyOwner::NewSpaceSheet);
    assert!(!owns_text);
}

#[gpui::test]
fn new_space_blocks_direct_core_paste_before_the_peer_fence(cx: &mut gpui::TestAppContext) {
    use crate::{core::Command, terminal_input::destination};
    use sheprd_backend::ClientPaneInputEvent;

    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (backend, receipts) =
        crate::core_mock::recorded(false).unwrap_or_else(|error| panic!("Herdr 2 peer: {error}"));
    view.update(cx, |this, cx| {
        this.terminal.core_test_backend = Some(backend);
        this.connect_named_core(HOST.into(), "sandbox".into(), None, cx)
            .unwrap_or_else(|error| panic!("start Herdr 2: {error}"));
    });
    wait(&view, cx, |this| {
        destination(&this.terminal.live, this.terminal.link.generation).is_some()
    });
    choose(&view, cx, HerdrKind::Herdr2);
    view.update(cx, |this, cx| {
        let destination = destination(&this.terminal.live, this.terminal.link.generation)
            .unwrap_or_else(|| panic!("coherent peer destination"));
        // A stale UI callback may still carry the previously displayed address.
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("must stay local".into()));
        this.terminal.input.fresh_gesture();
        this.refresh_terminal_input();
        this.paste_core(destination.clone(), false, cx);
        let core = this
            .terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core"));
        core.send(Command::Input(
            destination,
            ClientPaneInputEvent::Paste("core FIFO fence".into()),
        ))
        .unwrap_or_else(|error| panic!("queue peer fence: {error}"));
    });
    let (channel, bytes) = receipts
        .recv_timeout(std::time::Duration::from_secs(3))
        .unwrap_or_else(|error| panic!("core peer fence: {error}"));
    assert_ne!(channel, 0);
    assert_eq!(
        bytes, b"core FIFO fence",
        "input leaked before the core FIFO fence"
    );
}

impl Smoke {
    /// As the iOS-only probe of a tapped host starts (shell/demo_tests).
    pub(crate) fn new_space_probe_started(&mut self) {
        if let Some(chooser) = self.shell.herdr2.new_space.as_mut() {
            chooser.checking = true;
        }
    }
}
/// Twelve machines: one full-width row each, and the one tapped is chosen.
#[gpui::test]
fn issue_1282_twelve_machines_get_a_readable_row_each(cx: &mut gpui::TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    // Narrow enough to be tall; the second height does not hold the list.
    for height in [1133., 480.] {
        cx.simulate_resize(gpui::size(px(744.), px(height)));
        view.update(cx, |this, cx| {
            this.setup.hosts = (1..=12).map(|n| format!("studio-build-{n:02}")).collect();
            this.open_new_space(cx);
        });
        cx.run_until_parked();
        let rows = (0..12)
            .map(|n| {
                let name: &'static str = Box::leak(format!("new-space-host-{n}").into_boxed_str());
                cx.debug_bounds(name)
                    .unwrap_or_else(|| panic!("{name} is not laid out"))
            })
            .collect::<Vec<_>>();
        let list = view.read_with(cx, |this, _| {
            this.shell.indicators.new_space.handle().bounds()
        });
        for (n, row) in rows.iter().enumerate() {
            assert!(row.size.height >= px(44.), "row {n}: {row:?}");
            assert_eq!(row.left(), list.left(), "row {n}");
            assert_eq!(row.right(), list.right(), "row {n}");
            assert!(row.size.width >= px(200.), "row {n}: {row:?}");
            if n > 0 {
                assert!(
                    row.top() >= rows[n - 1].bottom(),
                    "row {n} is on its own line"
                );
            }
        }
        cx.simulate_event(gpui::ScrollEvent {
            position: list.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-2_000.))),
            modifiers: gpui::Modifiers::none(),
            touch_phase: gpui::TouchPhase::Started,
            source: gpui::ScrollSource::Touch,
        });
        cx.run_until_parked();
        let last = cx
            .debug_bounds("new-space-host-11")
            .unwrap_or_else(|| panic!("last row"));
        assert!(
            last.bottom() <= list.bottom() + px(0.5),
            "{last:?} in {list:?}"
        );
        click(cx, "new-space-host-11");
        cx.run_until_parked();
        view.update(cx, |this, cx| {
            let chooser = this
                .shell
                .herdr2
                .new_space
                .as_ref()
                .unwrap_or_else(|| panic!("chooser"));
            assert_eq!(chooser.selected_host, Some(11));
            let name = chooser.hosts[11].name.to_string();
            assert!(name.contains("studio-build-12"), "{name}");
            this.shell.herdr2.new_space = None;
            cx.notify();
        });
        cx.run_until_parked();
    }
}

/// The New space button of the sidebar: painted at a full touch target and
/// opening the chooser.
fn tap_new_space_button(view: &gpui::Entity<Smoke>, cx: &mut gpui::VisualTestContext) {
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let button = cx
        .debug_bounds("shell-footer-new-space")
        .unwrap_or_else(|| panic!("no New space button without a space"));
    assert_eq!(button.size, gpui::size(px(44.), px(44.)));
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(view.read_with(cx, |this, _| this.new_space_open()));
}

/// After the last space closed, the wide layout still makes a new one.
#[gpui::test]
fn issue_1620_the_wide_layout_makes_a_space_after_the_last_one_closed(
    cx: &mut gpui::TestAppContext,
) {
    use crate::core::{
        Command,
        herdr_doc_sync::{DocPlan, DocSource},
    };
    let host = crate::core_mock::Host::default();
    host.set_live(&["t1", "t2"]);
    let mut value: serde_json::Value =
        serde_json::from_str(include_str!("../../../fixtures/herdr-app/two-spaces.json"))
            .unwrap_or_else(|error| panic!("fixture: {error}"));
    if let Some(spaces) = value["spaces"].as_array_mut() {
        spaces.truncate(1);
    }
    let space = value["spaces"][0]["id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    host.doc().set_silent(value);
    let (backend, _) = host
        .recorded(false)
        .unwrap_or_else(|error| panic!("Herdr 2 peer: {error}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(gpui::size(px(1376.), px(1032.)));
    view.update(cx, |this, _| {
        this.setup.hosts = vec![HOST.into()];
        this.select_host(HOST);
        this.terminal.reconnect.begin(HOST.into());
        this.terminal.open = true;
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core_mode = true;
        this.terminal.core = Some(
            crate::core::Session::start_doc(
                HOST.into(),
                generation,
                this.terminal.link.inbox.clone(),
                move || Ok(backend),
                None,
                crate::shell::single_pane::Mailbox::detached(),
                DocPlan {
                    source: DocSource::Core,
                    period: std::time::Duration::from_millis(200),
                },
            )
            .unwrap_or_else(|error| panic!("start: {error}")),
        );
    });
    wait(&view, cx, |this| this.core_tabs().len() == 2);
    view.update(cx, |this, _| {
        this.try_core_command(Command::CloseDocSpace(space.clone()))
            .unwrap_or_else(|error| panic!("close: {error}"));
    });
    wait(&view, cx, |this| this.core_tabs().is_empty());
    let spaces = || {
        let (value, _) = host.doc().doc();
        value["spaces"].as_array().cloned().unwrap_or_default()
    };
    assert_eq!(spaces(), [] as [serde_json::Value; 0]);
    tap_new_space_button(&view, cx);
    click(cx, "new-space-host-0");
    cx.run_until_parked();
    view.update(cx, |this, _| {
        let chooser = this
            .shell
            .herdr2
            .new_space
            .as_mut()
            .unwrap_or_else(|| panic!("chooser"));
        chooser.select_kind(HerdrKind::Herdr2);
        assert_eq!(chooser.selection(), Some((HOST, HerdrKind::Herdr2)));
    });
    cx.run_until_parked();
    click(cx, "new-space-create-0");
    wait(&view, cx, |this| this.core_tabs().len() == 1);
    assert_eq!(spaces().len(), 1);
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(cx.debug_bounds("shell-tab-0").is_some(), "its tab is drawn");
    view.update(cx, |this, _| {
        this.terminal.core.take();
    });
}

type Receipts = std::sync::mpsc::Receiver<sheprd_client::protocol::ClientMessage>;

/// A wide window on a Herdr 1 host that lists no workspace any more.
fn without_workspaces(
    cx: &mut gpui::TestAppContext,
) -> (gpui::Entity<Smoke>, Receipts, &mut gpui::VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(gpui::size(px(1376.), px(1032.)));
    let (client, receipts) =
        workspace_peer().unwrap_or_else(|error| panic!("workspace peer: {error}"));
    view.update(cx, |this, _| {
        this.setup.hosts = vec![HOST.into()];
        this.select_host(HOST);
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    wait(&view, cx, |this| this.terminal.live.surface.is_some());
    view.update(cx, |this, _| {
        let empty = |live: &mut crate::live::Live| {
            let snapshot = live.snapshot.as_mut().unwrap_or_else(|| panic!("snapshot"));
            let snapshot = std::sync::Arc::make_mut(snapshot);
            snapshot.workspaces.clear();
            snapshot.tabs.clear();
            snapshot.panes.clear();
            snapshot.agents.clear();
            snapshot.focused_workspace_id = None;
            snapshot.focused_tab_id = None;
            snapshot.focused_pane_id = None;
        };
        empty(&mut this.terminal.live);
        let mut inbox = this
            .terminal
            .link
            .inbox
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        empty(&mut inbox);
    });
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    (view, receipts, cx)
}

/// The methods the host was asked for.
fn requested(receipts: &Receipts) -> Vec<serde_json::Value> {
    use sheprd_client::protocol::ClientMessage;
    let mut requests = Vec::new();
    while let Ok(message) = receipts.recv_timeout(std::time::Duration::from_secs(1)) {
        if let ClientMessage::ClientShellEndpointRequest { request, .. } = message {
            let request: serde_json::Value =
                serde_json::from_str(&request).unwrap_or_else(|error| panic!("request: {error}"));
            requests.push(request["method"].clone());
        }
    }
    requests
}

/// The same on Herdr 1, whose host lists no workspace any more.
#[gpui::test]
fn issue_1620_the_wide_layout_makes_a_workspace_after_the_last_one_closed(
    cx: &mut gpui::TestAppContext,
) {
    let (view, receipts, cx) = without_workspaces(cx);
    tap_new_space_button(&view, cx);
    click(cx, "new-space-host-0");
    cx.run_until_parked();
    click(cx, "new-space-create-0");
    assert_eq!(requested(&receipts), ["workspace.create"]);
}

/// The tab row's + with no space open is drawn, and starts a space.
#[gpui::test]
fn issue_1899_the_new_tab_button_starts_a_space_when_none_is_open(cx: &mut gpui::TestAppContext) {
    let (_view, receipts, cx) = without_workspaces(cx);
    click(cx, "shell-new-tab");
    assert_eq!(requested(&receipts), ["workspace.create"]);
}

/// Refusals of a space that come after the sheet closed.
#[path = "new_space_tests/refused.rs"]
mod refused;
/// Opens New space and taps `host`.
fn open_and_pick(view: &gpui::Entity<Smoke>, cx: &mut gpui::VisualTestContext, host: &'static str) {
    view.update(cx, |this, cx| this.open_new_space(cx));
    cx.run_until_parked();
    click(cx, host);
    cx.run_until_parked();
}

fn selection(
    view: &gpui::Entity<Smoke>,
    cx: &mut gpui::VisualTestContext,
) -> Option<(String, HerdrKind)> {
    view.read_with(cx, |this, _| {
        let chooser = this.shell.herdr2.new_space.as_ref()?;
        let (host, kind) = chooser.selection()?;
        Some((host.to_owned(), kind))
    })
}

type Answers = std::rc::Rc<std::cell::RefCell<Vec<gpui::Task<Checked>>>>;

/// A window with the hosts Studio Mac (index 0) and mini (index 1), whose
/// probes give `answers`, last one first, or never answer. Returns the
/// destinations asked.
fn probed(
    cx: &mut gpui::TestAppContext,
) -> (
    gpui::Entity<Smoke>,
    &mut gpui::VisualTestContext,
    Answers,
    std::rc::Rc<std::cell::RefCell<Vec<String>>>,
) {
    let answers = Answers::default();
    let asked = std::rc::Rc::<std::cell::RefCell<Vec<String>>>::default();
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let executor = cx.background_executor.clone();
    view.update(cx, |this, _| {
        this.setup = crate::hosts::test_support::named_setup();
        let (answers, asked) = (answers.clone(), asked.clone());
        this.shell.herdr2.test_check = Some(TestCheck(Box::new(move |host| {
            asked.borrow_mut().push(host.to_owned());
            let answer = answers.borrow_mut().pop();
            answer.unwrap_or_else(|| executor.spawn(std::future::pending()))
        })));
    });
    (view, cx, answers, asked)
}

const STUDIO: &str = "dev@studio.local";

/// Issue 292: a host already connected needs no answer to be used, and its
/// probe is not started again while it runs.
#[gpui::test]
fn issue_292_a_known_herdr_can_be_chosen_while_the_host_is_asked(cx: &mut gpui::TestAppContext) {
    let (view, cx, _, asked) = probed(cx);
    view.update(cx, |this, _| {
        this.terminal.reconnect.target = STUDIO.into();
        this.terminal.open = true;
        this.terminal.live.connected = true;
        this.shell.herdr2.confirm_session(STUDIO, "default");
        // Herdr 1 is not known: the panel still asks for it.
        this.terminal.core_mode = true;
    });
    for _ in 0..2 {
        open_and_pick(&view, cx, "new-space-host-0");
        assert_eq!(
            selection(&view, cx),
            Some((STUDIO.to_owned(), HerdrKind::Herdr2))
        );
        view.read_with(cx, |this, _| {
            let chooser = this.shell.herdr2.new_space.as_ref();
            assert!(chooser.is_some_and(|chooser| chooser.checking));
        });
        assert!(cx.debug_bounds("new-space-kind-1").is_some(), "Herdr 2");
        assert_eq!(*asked.borrow(), [STUDIO], "asked once");
        click(cx, "new-space-cancel-0");
        cx.run_until_parked();
    }
    // Create answers at once: here it says why it cannot, with setup busy.
    open_and_pick(&view, cx, "new-space-host-0");
    view.update(cx, |this, _| this.setup.busy = true);
    click(cx, "new-space-create-0");
    view.read_with(cx, |this, _| {
        assert!(this.terminal.live.status.contains("host setup"));
    });
}

#[gpui::test]
fn issue_292_a_hosts_answer_is_kept_for_a_minute(cx: &mut gpui::TestAppContext) {
    let (view, cx, answers, asked) = probed(cx);
    let ready = |kinds: &[HerdrKind]| gpui::Task::ready(Ok(kinds.to_vec()));
    // Out of reach first: that answer is not kept.
    answers.borrow_mut().extend([
        ready(&[HerdrKind::Herdr1]),
        ready(&[HerdrKind::Herdr1]),
        ready(&[]),
    ]);
    open_and_pick(&view, cx, "new-space-host-0");
    assert_eq!(selection(&view, cx), None);
    for _ in 0..3 {
        click(cx, "new-space-cancel-0");
        open_and_pick(&view, cx, "new-space-host-0");
        assert_eq!(
            selection(&view, cx),
            Some((STUDIO.to_owned(), HerdrKind::Herdr1))
        );
        assert_eq!(asked.borrow().len(), 2);
    }
    cx.executor().advance_clock(check::KEPT);
    click(cx, "new-space-cancel-0");
    open_and_pick(&view, cx, "new-space-host-0");
    assert_eq!(asked.borrow().len(), 3, "asked again after a minute");
}

/// An answer that comes late adds a choice; it does not change the one made,
/// nor the host picked meanwhile.
#[gpui::test]
fn issue_292_a_late_answer_leaves_the_choice_alone(cx: &mut gpui::TestAppContext) {
    let (view, cx, answers, asked) = probed(cx);
    let executor = cx.executor();
    let clock = executor.clone();
    let slow = executor.spawn(async move {
        clock.timer(std::time::Duration::from_secs(2)).await;
        Ok(vec![HerdrKind::Herdr1, HerdrKind::Herdr2])
    });
    answers.borrow_mut().push(slow);
    view.update(cx, |this, _| {
        this.terminal.reconnect.target = STUDIO.into();
        this.terminal.live.connected = true;
    });
    open_and_pick(&view, cx, "new-space-host-0");
    let first = selection(&view, cx);
    assert_eq!(first, Some((STUDIO.to_owned(), HerdrKind::Herdr1)));
    assert!(cx.debug_bounds("new-space-kind-1").is_none());
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    assert_eq!(selection(&view, cx), first, "still Herdr 1");
    assert!(cx.debug_bounds("new-space-kind-1").is_some(), "now offered");
    view.read_with(cx, |this, _| {
        let chooser = this.shell.herdr2.new_space.as_ref();
        assert!(chooser.is_some_and(|chooser| !chooser.checking));
    });
    // The answer is fresh: another tap starts nothing.
    click(cx, "new-space-host-0");
    assert_eq!(asked.borrow().len(), 1);
}
