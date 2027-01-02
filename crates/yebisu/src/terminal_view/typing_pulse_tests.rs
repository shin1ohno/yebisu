//! The frame that brightens where typing went (issue 1272).
use super::*;
use crate::{app::Smoke, find, terminal_input::Destination};
use gpui::{Entity, TestAppContext, VisualTestContext, px, rgb, size};
use sheprd_client::protocol::SurfaceRect;
use std::sync::Arc;

fn input(pane: &str, event: ClientPaneInputEvent) -> GeneratedInput {
    GeneratedInput {
        destination: Destination {
            generation: 1,
            epoch: 0,
            boot: "boot".into(),
            target: InputTarget::Pane(pane.into()),
        },
        event,
    }
}

fn note(pulse: &mut TypingPulse, input: &GeneratedInput, now: Instant) {
    if let Some(pane) = typed_pane(input) {
        pulse.typed(pane, now);
    }
}

#[test]
fn issue_1272_only_the_pane_that_took_typing_pulses_and_only_briefly() {
    let start = Instant::now();
    let soon = start + Duration::from_millis(50);
    let mut pulse = TypingPulse {
        on: true,
        ..Default::default()
    };
    let typed = input("p2", ClientPaneInputEvent::TextCommit("日".into()));
    note(&mut pulse, &typed, start);
    note(
        &mut pulse,
        &input("p1", ClientPaneInputEvent::Paste("make".into())),
        start,
    );
    assert!(pulse.strength("p2", soon) > 0.0);
    assert_eq!(pulse.strength("p1", soon), 0.0, "a paste is not typing");
    let fading = pulse.strength("p2", start + Duration::from_millis(250));
    assert!(fading > 0.0 && fading < 1.0, "{fading}");
    assert_eq!(pulse.strength("p2", start + Duration::from_secs(1)), 0.0);
    // One frame is asked for per typing, not one per poll.
    assert!(pulse.take_undrawn());
    assert!(!pulse.take_undrawn());
}

#[test]
fn issue_1272_off_and_a_popup_never_pulse() {
    let now = Instant::now();
    let mut off = TypingPulse::default();
    let typed = input("p2", ClientPaneInputEvent::TextCommit("x".into()));
    note(&mut off, &typed, now);
    assert_eq!(off.strength("p2", now), 0.0);
    assert!(!off.take_undrawn());
    let mut popup = typed;
    popup.destination.target = InputTarget::Popup("p2".into());
    assert_eq!(typed_pane(&popup), None);
}

#[test]
fn issue_1272_the_pulse_blends_into_the_frame_colour() {
    assert_eq!(blend(0x4c566a, 0xd8dee9, 0.0), 0x4c566a);
    assert_eq!(blend(0x4c566a, 0xd8dee9, 1.0), 0xd8dee9);
    assert_eq!(blend(0x000000, 0x0a64ff, 0.5), 0x053280);
}

/// A connected Herdr 1 window whose surface has two panes, the second focused.
fn split_window(cx: &mut TestAppContext) -> (Entity<Smoke>, String, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    cx.update(|window, _| window.activate_window());
    let (client, _receipts) = find::peer::connect().unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        this.select_host("typing-pulse");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.refresh_terminal_input();
        this.terminal.input.ready && this.terminal.live.surface.is_some()
    }) {
        cx.run_until_parked();
        assert!(Instant::now() < deadline, "the peer did not become ready");
        std::thread::sleep(Duration::from_millis(5));
    }
    let focused = view.update(cx, |this, _| {
        let live = &mut this.terminal.live;
        let focused = live
            .snapshot
            .as_ref()
            .and_then(|s| s.focused_pane_id.clone());
        let focused = focused.unwrap_or_else(|| panic!("no focused pane"));
        let surface = live.surface.as_mut().unwrap_or_else(|| panic!("surface"));
        let surface = Arc::make_mut(surface);
        let (width, height) = (surface.frame.width, surface.frame.height);
        let first = width / 2;
        let mut pane = surface.panes[0].clone();
        surface.panes = [
            ("other", 0, first + 1),
            (&focused, first + 1, width - first - 1),
        ]
        .map(|(id, x, width)| {
            let rect = SurfaceRect {
                x,
                y: 0,
                width,
                height,
            };
            pane.pane_id = id.to_owned();
            pane.rect = rect;
            pane.inner_rect = rect;
            pane.focused = id == focused;
            pane.clone()
        })
        .to_vec();
        focused
    });
    (view, focused, cx)
}

/// How many painted boxes have a border of `color`.
fn borders(view: &Entity<Smoke>, cx: &mut VisualTestContext, color: u32) -> usize {
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let quads = cx.update(|window, _| window.painted_quads());
    let color = rgb(color).into();
    let lit = |quad: &&gpui::Quad| quad.border_color == color && quad.border_widths.top.0 > 0.;
    quads.iter().filter(lit).count()
}

#[gpui::test]
fn issue_1272_typing_lights_the_frame_and_find_puts_it_out(cx: &mut TestAppContext) {
    use crate::shell::style::color::TEXT;
    let (view, focused, cx) = split_window(cx);
    let before = borders(&view, cx, TEXT);
    let type_x = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, _| {
            let input = this.terminal.input.commit("x");
            this.send_terminal(input.unwrap_or_else(|| panic!("typing refused")));
        });
    };
    type_x(&view, cx);
    assert_eq!(borders(&view, cx, TEXT), before, "off by default");
    view.update(cx, |this, _| this.terminal.typing_pulse.on = true);
    type_x(&view, cx);
    view.update(cx, |this, _| {
        let pulse = &mut this.terminal.typing_pulse;
        let last = pulse.last.as_mut().unwrap_or_else(|| panic!("no pulse"));
        assert_eq!(last.0, focused);
        // Hold it at full strength however slowly this test draws.
        last.1 += Duration::from_secs(60);
    });
    assert_eq!(borders(&view, cx, TEXT), before + 1, "one frame is lit");
    cx.update(|window, cx| view.update(cx, |this, cx| this.open_find(window, cx)));
    view.read_with(cx, |this, _| {
        assert!(this.find.is_some(), "Find did not open");
        assert_eq!(this.terminal.typing_pulse.last, None);
    });
    assert_eq!(borders(&view, cx, TEXT), before);
}
