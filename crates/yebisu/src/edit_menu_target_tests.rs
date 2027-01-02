//! Paste chosen from a menu opened over a pane without the focus: a real
//! secondary click, the menu's recorded presentation, and what each pane's
//! program received.
use super::{GONE, PendingPaste, WAIT};
use crate::{
    app::Smoke,
    core::Command,
    core_mock::{Host, paste::Probe},
    edit_menu::{Availability, EditAction, MenuPresenter, MenuToken},
    mock_peer,
};
use gpui::{
    AnyWindowHandle, ClipboardItem, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext,
    VisualTestContext, point, px, size,
};
use sheprd_client::protocol::{ClientMessage, ClientPaneInputEvent};
use sheprd_core_client::CoreBackend;
use std::{
    sync::mpsc::{Receiver, Sender},
    time::{Duration, Instant},
};

#[path = "edit_menu_target_tests/notices.rs"]
mod notices;

const TOKEN: MenuToken = MenuToken::Recorded(1);

/// A menu that shows and stays until it is dismissed.
struct Shown;
impl MenuPresenter for Shown {
    fn publish(&mut self, _: AnyWindowHandle, _: Option<Availability>) {}
    fn present(&mut self, _: AnyWindowHandle, _: Point<Pixels>) -> Option<MenuToken> {
        Some(TOKEN)
    }
    fn dismiss(&mut self, _: AnyWindowHandle, _: MenuToken) {}
    fn revoked(&self, _: AnyWindowHandle, _: MenuToken) -> Option<String> {
        None
    }
}

fn pump(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    mut done: impl FnMut(&mut Smoke) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        crate::core::paste_test_support::pump();
        cx.run_until_parked();
        if view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            this.refresh_terminal_input();
            done(this)
        }) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Two drawn panes of a Herdr 2 tab, the second focused.
fn herdr2(cx: &mut TestAppContext) -> (Entity<Smoke>, Probe, &mut VisualTestContext) {
    let (view, probe, _, cx) = herdr2_line(cx);
    (view, probe, cx)
}

/// The same with the line, to end it.
fn herdr2_line(
    cx: &mut TestAppContext,
) -> (Entity<Smoke>, Probe, CoreBackend, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    let probe = Probe::default();
    let (backend, _wire) = Host::default()
        .with_paste(false, probe.clone())
        .unwrap_or_else(|e| panic!("peer: {e}"));
    let line = backend.clone();
    view.update(cx, |this, cx| {
        this.shell
            .single_pane
            .set_mailbox(crate::shell::single_pane::Mailbox::detached());
        this.edit_menu.presenter = Box::new(Shown);
        this.select_host("menu-panes");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    pump(&view, cx, "connected", |this| this.terminal.input.ready);
    view.update(cx, |this, _| this.core_command(Command::Split));
    pump(&view, cx, "two panes", |this| {
        this.terminal.input.ready && ids(this).len() == 2
    });
    prepare(&view, cx);
    (view, probe, line, cx)
}

fn prepare(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    cx.write_to_clipboard(ClipboardItem::new_string("to-pressed".into()));
    cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            cx.notify();
        });
    });
    pump(view, cx, "a drawn frame", |this| {
        this.terminal.input.ready && this.handoff.stamp.is_some()
    });
}

fn ids(this: &Smoke) -> Vec<String> {
    this.terminal
        .live
        .surface
        .iter()
        .flat_map(|surface| surface.panes.iter().map(|pane| pane.pane_id.clone()))
        .collect()
}

fn focused(this: &Smoke) -> Option<String> {
    this.terminal
        .live
        .snapshot
        .as_ref()?
        .focused_pane_id
        .clone()
}

/// A drawn pane that has the focus or not, and its middle.
fn pane(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    with_focus: bool,
) -> (String, Point<Pixels>) {
    view.read_with(cx, |this, _| {
        let surface = this
            .terminal
            .live
            .surface
            .as_ref()
            .unwrap_or_else(|| panic!("surface"));
        let pane = surface
            .panes
            .iter()
            .find(|pane| (Some(&pane.pane_id) == focused(this).as_ref()) == with_focus)
            .unwrap_or_else(|| panic!("pane"));
        let rect = pane.inner_rect;
        let frame = (surface.frame.width, surface.frame.height);
        let at = this.terminal.geometry.frame_point(
            frame,
            f32::from(rect.x) + f32::from(rect.width) / 2.,
            f32::from(rect.y) + f32::from(rect.height) / 2.,
        );
        (pane.pane_id.clone(), at)
    })
}

/// A secondary click at `at`, then the menu's Paste.
fn paste_at(view: &Entity<Smoke>, cx: &mut VisualTestContext, at: Point<Pixels>) {
    open_menu(view, cx, at);
    choose_paste(view, cx);
}

fn open_menu(view: &Entity<Smoke>, cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    assert!(view.read_with(cx, |this, _| this.edit_menu.ticket.is_some()));
}

fn choose_paste(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.native_menu_action(EditAction::Paste, Some(TOKEN), window, cx);
        })
    });
}

fn pasted(probe: &Probe) -> Vec<(String, String)> {
    let state = probe.lock();
    state
        .inputs
        .iter()
        .map(|(id, bytes)| (id.clone(), String::from_utf8_lossy(bytes).into_owned()))
        .collect()
}

#[gpui::test]
fn issue_6_paste_goes_to_the_herdr2_pane_the_menu_was_opened_on(cx: &mut TestAppContext) {
    let (view, probe, cx) = herdr2(cx);
    let (pressed, at) = pane(&view, cx, false);
    paste_at(&view, cx, at);
    pump(&view, cx, "the paste", |_| !pasted(&probe).is_empty());
    assert_eq!(pasted(&probe), [(pressed.clone(), "to-pressed".into())]);
    assert_eq!(view.read_with(cx, |this, _| focused(this)), Some(pressed));

    // Over the focused pane it goes there at once, as before.
    prepare(&view, cx);
    let (pressed, at) = pane(&view, cx, true);
    paste_at(&view, cx, at);
    pump(&view, cx, "the second paste", |_| pasted(&probe).len() == 2);
    assert_eq!(pasted(&probe)[1], (pressed, "to-pressed".into()));
}

/// The user went to another pane before the pressed one took the focus.
#[gpui::test]
fn issue_6_a_paste_whose_pane_lost_out_reaches_no_pane(cx: &mut TestAppContext) {
    let (view, probe, cx) = herdr2(cx);
    let (_, at) = pane(&view, cx, false);
    paste_at(&view, cx, at);
    view.update(cx, |this, cx| {
        assert!(this.edit_menu.paste.is_some(), "no paste waits");
        this.select_host("elsewhere");
        this.poll_terminal(cx);
        assert!(this.edit_menu.paste.is_none(), "it waits on another host");
    });
    view.update(cx, |this, _| {
        this.select_host_kind("menu-panes", crate::shell::HerdrKind::Herdr2);
        this.terminal.open = true;
    });
    pump(&view, cx, "back", |this| this.terminal.input.ready);
    std::thread::sleep(Duration::from_millis(100));
    pump(&view, cx, "settled", |_| true);
    assert_eq!(pasted(&probe), []);
}

/// Two panes of a Herdr 1 tab, drawn side by side. The peer answers a change
/// of the focus when the sender says so.
#[allow(clippy::type_complexity)]
fn herdr1(
    cx: &mut TestAppContext,
) -> (
    Entity<Smoke>,
    Receiver<ClientMessage>,
    Sender<()>,
    &mut VisualTestContext,
) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1600.), px(1000.)));
    let (client, receipts, release) =
        mock_peer::connect_controlled().unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        this.edit_menu.presenter = Box::new(Shown);
        this.select_host("menu-panes");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    pump(&view, cx, "connected", |this| this.terminal.input.ready);
    prepare(&view, cx);
    // The peer's snapshot has two panes; its frame draws them side by side.
    view.update(cx, |this, cx| {
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        surface.panes = mock_peer::split::panes(
            surface.frame.width,
            surface.frame.height,
            [true, true],
            false,
        );
        let surface = std::sync::Arc::new(surface);
        this.terminal.live.surface = Some(surface.clone());
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => live.surface = Some(surface),
            Err(_) => panic!("inbox"),
        }
        cx.notify();
    });
    cx.run_until_parked();
    (view, receipts, release, cx)
}

#[gpui::test]
fn issue_6_paste_goes_to_the_herdr1_pane_the_menu_was_opened_on(cx: &mut TestAppContext) {
    let (view, receipts, release, cx) = herdr1(cx);
    let (pressed, at) = pane(&view, cx, false);
    paste_at(&view, cx, at);
    release
        .send(())
        .unwrap_or_else(|e| panic!("release focus: {e}"));
    let mut got = Vec::new();
    pump(&view, cx, "the paste", |_| {
        while let Ok(message) = receipts.try_recv() {
            if let ClientMessage::ClientShellPaneInput { pane_id, events } = message {
                got.extend(events.into_iter().map(|event| (pane_id.clone(), event)));
            }
        }
        !got.is_empty()
    });
    assert_eq!(
        got,
        [(pressed, ClientPaneInputEvent::Paste("to-pressed".into()))]
    );
}

/// A waiting Paste is dropped, not kept for later, once a third pane has the
/// focus or the time is up.
#[gpui::test]
fn issue_6_a_paste_does_not_wait_past_another_pane_or_its_time(cx: &mut TestAppContext) {
    let (view, probe, cx) = herdr2(cx);
    let (other, _) = pane(&view, cx, false);
    view.update(cx, |this, cx| {
        this.refresh_terminal_input();
        this.sync_handoff();
        let Some(stamp) = this.handoff.stamp.clone() else {
            panic!("no destination");
        };
        let later = Instant::now() + WAIT;
        let third = crate::terminal::InputTarget::Pane("third".into());
        for (from, until, waits) in [
            (stamp.destination.target.clone(), later, true),
            (stamp.destination.target.clone(), Instant::now(), false),
            (third, later, false),
        ] {
            this.edit_menu.paste = Some(PendingPaste {
                pane: other.clone(),
                from: crate::terminal_input::Destination {
                    target: from.clone(),
                    ..stamp.destination.clone()
                },
                board: stamp.selection,
                until,
            });
            this.poll_menu_paste(cx);
            assert_eq!(this.edit_menu.paste.is_some(), waits, "{from:?}");
            assert_eq!(this.terminal.live.status == GONE, !waits, "{from:?}");
        }
    });
    assert_eq!(pasted(&probe), []);
}

/// The menu's middle point is a point of the pane, not of the frame.
#[gpui::test]
fn a_menu_beside_the_terminal_names_no_pane(cx: &mut TestAppContext) {
    let (view, _probe, cx) = herdr2(cx);
    view.read_with(cx, |this, _| {
        assert_eq!(this.unfocused_pane_at(point(px(-5.), px(-5.))), None);
    });
}

/// Draws an address over the cells around `at`.
fn draw_link(view: &Entity<Smoke>, cx: &mut VisualTestContext, at: Point<Pixels>) {
    view.update(cx, |this, cx| {
        let shown = this.terminal.live.surface.as_ref();
        let mut surface = (**shown.unwrap_or_else(|| panic!("surface"))).clone();
        let cell = this.terminal.geometry.cell_at(&surface, at, None);
        let (x, y) = cell.unwrap_or_else(|| panic!("no cell"));
        let start = usize::from(y) * usize::from(surface.frame.width) + usize::from(x) - 3;
        for (index, ch) in " https://a.test/x ".chars().enumerate() {
            let cell = &mut surface.frame.cells[start + index];
            (cell.symbol, cell.hyperlink) = (ch.to_string(), None);
        }
        this.terminal.live.surface = Some(std::sync::Arc::new(surface));
        cx.notify();
    });
    cx.run_until_parked();
}

/// A secondary click on a link shows its card, whose Paste is the one the edit
/// menu had there: into the pane under the press, and off while the menu's is.
#[gpui::test]
fn start_3_the_card_of_a_link_has_paste(cx: &mut TestAppContext) {
    let (view, probe, cx) = herdr2(cx);
    for with_focus in [false, true] {
        prepare(&view, cx);
        let before = pasted(&probe).len();
        let (pressed, at) = pane(&view, cx, with_focus);
        draw_link(&view, cx, at);
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
        cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
        cx.run_until_parked();
        view.read_with(cx, |this, _| {
            assert!(this.edit_menu.ticket.is_none(), "the menu, not the card");
            assert!(this.terminal.url_actions.card.is_some(), "no card");
        });
        // While another paste is under way the menu's Paste is off.
        view.update(cx, |this, cx| {
            this.handoff.workers += 1;
            cx.notify();
        });
        tap(cx, "url-card-paste");
        view.update(cx, |this, cx| {
            this.handoff.workers -= 1;
            assert!(this.terminal.url_actions.card.is_some(), "it took a paste");
            cx.notify();
        });
        tap(cx, "url-card-paste");
        assert!(view.read_with(cx, |this, _| this.terminal.url_actions.card.is_none()));
        pump(&view, cx, "the paste", |_| pasted(&probe).len() > before);
        assert_eq!(pasted(&probe)[before..], [(pressed, "to-pressed".into())]);
    }
}

fn tap(cx: &mut VisualTestContext, selector: &'static str) {
    cx.run_until_parked();
    let bounds = cx.debug_bounds(selector);
    let bounds = bounds.unwrap_or_else(|| panic!("{selector} is not drawn"));
    cx.simulate_click(bounds.center(), Modifiers::none());
}
