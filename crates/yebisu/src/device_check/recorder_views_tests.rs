//! A silent mark of a painted part is missed, and so is a silent pick in a menu
//! or a silent end of a native field: tours as in `recorder_tours_tests.rs`, in
//! front of the shell, its menus and its sheets.
use super::{
    afresh,
    rig::{Rig, h1},
    tours::{prove, turn},
};
use crate::{
    settings_pages::Page,
    shell::{
        HerdrKind,
        add_host::SheetMode,
        host_menus::MenuScope,
        rename::{FieldDismiss, FieldEvent, RenameAnchor, RenameObject, tests as rename},
        search::{DismissReason, SearchEvent, tests as search},
        sidebar::{AgentIdentity, agent_menu::AgentMenu, long_press::PressedRow, view::SidebarTap},
        tab_row::menu::TabMenu,
    },
};
use gpui::{Modifiers, TestAppContext, TouchPhase, point, px, size};
use sheprd_client::protocol::{PaneSurfacePane, PaneSurfaceScrollMetrics, SurfaceRect};
use yebisu_check::event::Event;

impl Rig<'_> {
    /// A click in the middle of what is painted as `name`.
    fn click(&mut self, name: &'static str) {
        let place = self.cx.debug_bounds(name);
        let place = place.unwrap_or_else(|| panic!("{name} is not painted"));
        self.cx.simulate_click(place.center(), Modifiers::none());
        self.cx.run_until_parked();
        self.frame();
    }

    fn change(&mut self, change: impl FnOnce(&mut crate::app::Smoke)) {
        self.ui(|this, _, cx| {
            change(this);
            cx.notify();
        });
        self.frame();
    }
}

fn agent(kind: HerdrKind, rig: &mut Rig<'_>) -> AgentMenu {
    rig.view.read_with(rig.cx, |this, _| {
        let live = &this.terminal.live;
        AgentMenu {
            id: AgentIdentity {
                kind,
                host: h1(),
                pane: "w1:p1".into(),
            },
            tap: SidebarTap::Agent {
                host: h1(),
                pane: "w1:p1".into(),
                boot: live.boot.clone().unwrap_or_default(),
                generation: this.terminal.link.generation,
            },
            at: point(px(60.), px(300.)),
        }
    })
}

#[gpui::test]
fn the_parts_of_the_sidebar_and_its_menus_are_missed(cx: &mut TestAppContext) {
    let _turn = turn();
    let files = [
        "shell/footer.rs",
        "shell/frame.rs",
        "shell/rail/menu.rs",
        "shell/rail/view.rs",
        "shell/sidebar/agent_menu.rs",
        "shell/sidebar/icons.rs",
        "shell/sidebar/long_press.rs",
        "shell/sidebar/view.rs",
        "shell/space_close.rs",
    ];
    prove(&files, &[], || {
        let mut rig = Rig::in_turn(cx, &h1());
        rig.change(|this| this.setup.hosts = vec![h1()]);
        rig.events();
        afresh();
        rig.change(|_| ());
        // A host row's menu, and a pick from it.
        rig.change(|this| {
            this.sidebar_long_press(PressedRow::Host(h1()), point(px(40.), px(200.)));
        });
        let menu = rig.cx.debug_bounds("sidebar-host-h1@practice.invalid");
        assert!(menu.is_some(), "the row of h1");
        let first = point(px(70.), px(226.));
        rig.cx.simulate_click(first, Modifiers::none());
        rig.cx.run_until_parked();
        rig.change(|this| this.shell.sidebar.long_press = None);
        // Each entry of both agents' menus.
        for (kind, entry) in [
            (HerdrKind::Herdr1, "sidebar-agent-open"),
            (HerdrKind::Herdr1, "sidebar-agent-pin"),
            (HerdrKind::Herdr1, "sidebar-agent-rename"),
            (HerdrKind::Herdr2, "sidebar-agent-open"),
        ] {
            let menu = agent(kind, &mut rig);
            rig.change(|this| this.shell.sidebar.agent_menu = Some(menu));
            rig.click(entry);
            rig.change(|this| this.shell.rename.session = None);
        }
        rig.change(|this| {
            let shown = MenuScope {
                host: h1(),
                space: Some("w2".into()),
            };
            let asked = this.begin_space_close(&shown, "two", point(px(60.), px(300.)));
            asked.unwrap_or_else(|e| panic!("close: {e}"));
        });
        rig.change(|this| this.shell.sidebar.close_confirm = None);
        rig.settle();
        // The same rows as a rail, with a menu of its own.
        rig.change(|this| this.toggle_sidebar());
        let item = rig.cx.debug_bounds("rail-item-2");
        let item = item.unwrap_or_else(|| panic!("no rail"));
        rig.cx.simulate_event(gpui::TouchEvent {
            id: gpui::TouchId(1),
            phase: TouchPhase::Started,
            position: item.center(),
            predicted_position: None,
            force: None,
        });
        let held = std::time::Duration::from_millis(501);
        rig.cx.executor().advance_clock(held);
        rig.cx.run_until_parked();
        rig.settle();
        rig.cx.run_until_parked();
        rig.frame();
        rig.click("rail-menu-open");
        rig.settle();
        rig.leave()
    });
}

#[gpui::test]
fn the_parts_around_the_terminal_are_missed(cx: &mut TestAppContext) {
    let _turn = turn();
    let files = [
        "core_view.rs",
        "edit_menu.rs@@picked",
        "edit_menu_gestures.rs",
        "shell/edit_bar.rs@@picked",
        "shell/edit_bar.rs@\"edit_bar\", none()",
        "shell/status_bar.rs",
        "shell/status_detail.rs",
        "shell/tab_row.rs",
        "shell/tab_row/menu.rs",
        "terminal_view.rs@@surface",
        "upstream/terminal_painter.rs",
    ];
    let elsewhere = [("upstream/terminal_painter.rs", "@underlined")];
    prove(&files, &elsewhere, || {
        let mut rig = Rig::in_turn(cx, &h1());
        rig.cx
            .write_to_clipboard(gpui::ClipboardItem::new_string("before".into()));
        rig.events();
        afresh();
        // A contact knows its cell, and the painter its caret.
        let at = point(px(700.), px(500.));
        for phase in [TouchPhase::Started, TouchPhase::Ended] {
            rig.cx.simulate_event(gpui::TouchEvent {
                id: gpui::TouchId(1),
                phase,
                position: at,
                predicted_position: None,
                force: None,
            });
        }
        rig.down("a", false); // a hardware keyboard is in use
        rig.change(|this| this.terminal.live.status = "Something to say".into());
        rig.click("shell-status-line");
        rig.change(|this| this.terminal.live.status.clear());
        let tab = rig.view.read_with(rig.cx, |this, _| TabMenu {
            host: h1(),
            id: "w1:t1".into(),
            boot: this.terminal.live.boot.clone().unwrap_or_default(),
            generation: this.terminal.link.generation,
            core: false,
            at: point(px(400.), px(60.)),
        });
        rig.change(|this| this.shell.rename.tab_menu = Some(tab.clone()));
        rig.change(|this| this.shell.rename.tab_menu = None);
        // Both entries of a menu from before a reconnect are refused at once.
        for entry in ["shell-tab-menu-rename", "shell-tab-menu-close"] {
            let mut old = tab.clone();
            old.generation += 1;
            rig.change(|this| this.shell.rename.tab_menu = Some(old));
            rig.click(entry);
        }
        rig.change(|this| this.terminal.live.status.clear());
        // The edit menu of UIKit, and the bar of yebisu's own.
        rig.ui(|this, window, cx| {
            this.edit_menu.presenter = Box::new(super::tours::EditMenu);
            let token = this.present_edit_menu(at, window, cx);
            let action = crate::edit_menu::EditAction::Paste;
            this.native_menu_action(action, token, window, cx);
            this.dismiss_edit_menu(window);
        });
        rig.until("the paste", |this| {
            !this.handoff.preparing && this.handoff.workers == 0
        });
        rig.select_first_word();
        rig.click("edit-bar-copy");
        rig.change(|this| this.handoff.selection = None);
        // A paste as Herdr 2 takes it.
        rig.cx
            .write_to_clipboard(gpui::ClipboardItem::new_string("pasted".into()));
        rig.ui(|this, _, cx| {
            let to = this.terminal.input.destination.clone();
            let to = to.unwrap_or_else(|| panic!("no destination"));
            this.paste_core(to, false, cx);
        });
        // The veil over the old frame, and the way back.
        rig.change(|this| {
            this.terminal.retain_frame(this.board.selection);
            this.terminal.live.surface = None;
        });
        rig.disconnect();
        // Without the veil and with its reader done, the bar offers the way
        // back.
        rig.change(|this| {
            this.terminal.retained = None;
            let drained = &this.terminal.link.drained;
            drained.store(true, std::sync::atomic::Ordering::Release);
        });
        rig.leave()
    });
}

#[gpui::test]
fn the_parts_of_the_sheets_are_missed(cx: &mut TestAppContext) {
    let _turn = turn();
    let files = [
        "settings_sheet/view.rs",
        "shell/hosts_sheet/view.rs",
        "shell/overflow_menu.rs",
    ];
    let elsewhere = [
        // What it finds is never recorded: `auto_hosts_tests` looks for it.
        ("shell/hosts_sheet/view.rs", "host_row"),
        ("shell/overflow_menu.rs", "Pane {}"),
        ("shell/overflow_menu.rs", "&label"),
    ];
    prove(&files, &elsewhere, || {
        let mut rig = Rig::in_turn(cx, &h1());
        rig.events();
        rig.ui(|this, window, cx| {
            this.settings_page = Page::Input;
            this.begin_settings_modal(window, cx);
        });
        rig.frame();
        rig.ui(|this, window, cx| this.end_settings_modal(window, cx));
        rig.ui(|this, _, cx| this.hosts_open_add(SheetMode::Add, "", cx));
        rig.frame();
        rig.change(|this| this.shell.hosts_sheet.close());
        rig.change(|this| this.shell.frame.overflow_open = true);
        rig.click("shell-overflow-item-Paste");
        rig.leave()
    });
}

#[gpui::test]
fn the_parts_of_a_narrow_window_are_missed(cx: &mut TestAppContext) {
    let _turn = turn();
    let files = [
        "shell/compact/panels.rs",
        "shell/fit.rs",
        "shell/key_band/mod.rs@check_part!",
    ];
    prove(&files, &[], || {
        let mut rig = Rig::in_turn(cx, &h1());
        rig.events();
        afresh();
        rig.cx.simulate_resize(size(px(320.), px(834.)));
        rig.frame();
        rig.settle();
        rig.click("shell-compact-menu");
        rig.cx.simulate_resize(size(px(200.), px(180.)));
        rig.frame();
        rig.leave()
    });
}

/// Each way the two fields of yebisu's own close by themselves.
#[gpui::test]
fn the_end_of_an_own_field_is_missed(cx: &mut TestAppContext) {
    let _turn = turn();
    prove(&["palette/controller.rs"], &[], || {
        let mut rig = Rig::in_turn(cx, &h1());
        rig.events();
        rig.down("cmd-shift-p", false);
        rig.frame();
        rig.down("escape", false);
        rig.leave()
    });
    for click in [false, true] {
        let files = if click {
            ["find_view.rs@close_button"]
        } else {
            ["find_view.rs@\"escape\""]
        };
        prove(&files, &[], || {
            let peer = crate::find::peer::connect().unwrap_or_else(|e| panic!("peer: {e}"));
            let mut rig = Rig::with(cx, &h1(), peer);
            rig.events();
            rig.ui(|this, window, cx| this.open_find(window, cx));
            rig.frame();
            if click {
                let close = gpui::ClickEvent::default();
                rig.ui(|this, window, cx| this.close_find_click(&close, window, cx));
            } else {
                rig.down("escape", false);
            }
            rig.leave()
        });
    }
}

#[gpui::test]
fn the_end_of_a_native_field_is_missed(cx: &mut TestAppContext) {
    let _turn = turn();
    prove(&["shell/rename.rs", "shell/search.rs"], &[], || {
        let mut rig = Rig::in_turn(cx, &h1());
        rig.events();
        let fake = search::install_fake(&rig.view, rig.cx);
        search::tap_magnifier(rig.cx);
        for event in [
            SearchEvent::Opened,
            SearchEvent::Dismissed(DismissReason::Escape),
            SearchEvent::InputRestored(crate::shell::search::Restored::None),
        ] {
            search::push(&fake, rig.cx, event);
            rig.frame();
        }
        rig.change(|this| {
            this.terminal.input.fresh_gesture();
        });
        let fake = rename::install_fake(&rig.view, rig.cx);
        let space = RenameObject::Space("w1".into());
        rename::begin(&rig.view, rig.cx, space, RenameAnchor::SpaceRow);
        for event in [
            FieldEvent::Opened,
            FieldEvent::Dismissed(FieldDismiss::Escape),
        ] {
            fake.push(event);
            rig.cx.run_until_parked();
            rig.frame();
        }
        rig.leave()
    });
}

/// iPadOS's answer about a notification.
#[test]
fn the_answer_about_a_notification_is_missed() {
    let _turn = turn();
    prove(&["notification_view.rs"], &[], || {
        let tape = super::tap::Tape::start();
        crate::notification_view::tests::answer(Ok(()));
        let events = tape.take().into_iter().map(|(_, event)| event);
        events.collect::<Vec<Event>>()
    });
}

#[gpui::test]
fn the_themes_are_missed(cx: &mut TestAppContext) {
    let _turn = turn();
    prove(&["p15_settings_view.rs"], &[], || {
        let mut rig = Rig::in_turn(cx, &h1());
        rig.events();
        let root = crate::device_check::bench_tests::scratch("themes");
        rig.ui(|this, window, cx| {
            let host = crate::settings::SettingsHost::open(root);
            this.settings = Some(host.unwrap_or_else(|e| panic!("settings: {e}")));
            this.settings_page = Page::Appearance;
            this.begin_settings_modal(window, cx);
        });
        rig.frame();
        rig.leave()
    });
}

/// A new text client, asked for and given, and one that was refused.
#[gpui::test]
fn the_replacement_of_a_text_client_is_missed(cx: &mut TestAppContext) {
    let _turn = turn();
    prove(&["input_retirement.rs"], &[], || {
        let mut rig = Rig::in_turn(cx, &h1());
        rig.events();
        rig.ui(|this, _, _| {
            this.terminal.input.reject_mark("に");
            this.controlled_text_retirement();
            this.terminal.input.reject_mark("に");
            let ticket = this.begin_text_retirement(41);
            let ticket = ticket.unwrap_or_else(|| panic!("no ticket"));
            this.refuse_text_retirement(&ticket, "refused");
        });
        rig.leave()
    });
}

/// The way back to the newest row, which is there while the history is scrolled.
#[gpui::test]
fn the_way_to_the_bottom_is_missed(cx: &mut TestAppContext) {
    let _turn = turn();
    prove(&["terminal_jump.rs"], &[], || {
        let mut rig = Rig::in_turn(cx, &h1());
        rig.events();
        rig.change(|this| {
            let live = &mut this.terminal.live;
            let surface = live.surface.as_deref().cloned();
            let mut surface = surface.unwrap_or_else(|| panic!("no surface"));
            let all = SurfaceRect {
                x: 0,
                y: 0,
                width: surface.frame.width,
                height: surface.frame.height,
            };
            surface.panes = vec![PaneSurfacePane {
                pane_id: "w1:p1".into(),
                content_revision: 1,
                rect: all,
                inner_rect: all,
                scrollbar_rect: None,
                scroll: Some(PaneSurfaceScrollMetrics {
                    offset_from_bottom: 3,
                    max_offset_from_bottom: 9,
                    viewport_rows: u64::from(all.height),
                }),
                focused: true,
                mouse_reporting: false,
                sgr_pixel_mouse: false,
                alternate_screen_active: false,
                pixel_width: 0,
                pixel_height: 0,
            }];
            live.surface = Some(std::sync::Arc::new(surface));
        });
        rig.leave()
    });
}
