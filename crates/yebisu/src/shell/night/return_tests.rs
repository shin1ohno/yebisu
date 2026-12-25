//! What the hosts see while a night screen stands in the terminal's place, and
//! what the search field keeps when something else takes the keys.
use super::{
    fake::{self, Fake},
    tests::{COMPACT, WIDE, open, settle, tap, window},
    *,
};
use crate::{
    core_mock::{Host as Core, paste::Probe},
    mock_peer,
};
use gpui::{
    AppLifecyclePhase as Phase, Entity, EntityInputHandler, KeyDownEvent, KeyUpEvent, Keystroke,
    TestAppContext, VisualTestContext, px, size,
};
use sheprd_client::protocol::ClientMessage;
use std::time::{Duration, Instant};

fn until(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&Smoke) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            this.poll_night(cx);
            cx.notify();
        });
        cx.run_until_parked();
        if view.read_with(cx, |this, _| done(this)) {
            return;
        }
        assert!(Instant::now() < end, "waited in vain until {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn frame(this: &Smoke) -> Option<(u16, u16)> {
    let surface = this.terminal.live.surface.as_ref()?;
    Some((surface.frame.width, surface.frame.height))
}

#[gpui::test]
fn coming_back_with_a_night_screen_open_resizes_no_terminal(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let core = Core::default();
    core.history().enable(100);
    let dial = |core: &Core| {
        core.with_paste(false, Probe::default())
            .unwrap_or_else(|e| panic!("peer: {e}"))
            .0
    };
    let (first, second) = (dial(&core), dial(&core));
    view.update(cx, |this, cx| {
        this.use_fake_night(Fake::night_of_twenty());
        this.select_host("private-core");
        this.connect_core_using(cx, move |_| Ok(first));
    });
    cx.update(|window, _| window.activate_window());
    until(&view, cx, "the terminal has its size", |this| {
        this.terminal.size.is_some() && frame(this).is_some_and(|frame| frame != (80, 24))
    });
    let before = view.read_with(cx, |this, _| frame(this));
    open(&view, cx, Screen::Report);
    view.update(cx, |this, cx| {
        this.terminal.core_test_backend = Some(second);
        for phase in [Phase::Inactive, Phase::Background, Phase::Disconnected] {
            this.lifecycle(phase, cx);
        }
    });
    cx.run_until_parked();
    view.update(cx, |this, cx| {
        for phase in [Phase::Foreground, Phase::Active] {
            this.lifecycle(phase, cx);
            this.night_lifecycle(phase);
        }
    });
    until(&view, cx, "it is connected again", |this| {
        this.terminal.live.connected && frame(this).is_some()
    });
    view.read_with(cx, |this, _| {
        assert!(this.night_open());
        assert_eq!(this.terminal.size, None, "nothing measured it since");
        assert_eq!(frame(this), before);
    });
}

#[gpui::test]
fn herdr_1_hears_that_nobody_looks_at_the_terminal(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let (client, wire) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        this.use_fake_night(Fake::night_of_twenty());
        this.select_host("sandbox");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    cx.update(|window, _| window.activate_window());
    let focused = |this: &Smoke| this.terminal.surface_focus.as_ref().map(|focus| focus.2);
    until(&view, cx, "the terminal has the focus", |this| {
        focused(this) == Some(true)
    });
    open(&view, cx, Screen::Report);
    until(&view, cx, "it has not", |this| focused(this) == Some(false));
    let mut last = None;
    while let Ok(message) = wire.recv_timeout(Duration::from_millis(300)) {
        if let ClientMessage::ClientShellFocus { focused, .. } = message {
            last = Some(focused);
        }
    }
    assert_eq!(last, Some(false));
    cx.update(|window, cx| view.update(cx, |this, cx| this.close_night(window, cx)));
    until(&view, cx, "it has it again", |this| {
        focused(this) == Some(true)
    });
}

#[gpui::test]
fn a_shortcut_that_is_held_down_acts_once(cx: &mut TestAppContext) {
    let (view, cx, _) = window(cx, WIDE);
    cx.run_until_parked();
    let keystroke = Keystroke::parse("cmd-shift-r").unwrap_or_else(|e| panic!("{e}"));
    for is_open in [true, false] {
        for n in 0..8 {
            cx.simulate_event(KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: n > 0,
                prefer_character_input: false,
            });
            cx.run_until_parked();
            assert_eq!(view.read_with(cx, |this, _| this.night_open()), is_open);
        }
        cx.simulate_event(KeyUpEvent {
            keystroke: keystroke.clone(),
        });
    }
}

#[gpui::test]
fn a_word_that_is_being_converted_stays_when_a_hit_is_opened(cx: &mut TestAppContext) {
    let (view, cx, fake) = window(cx, COMPACT);
    open(&view, cx, Screen::Search);
    let field = view
        .read_with(cx, |this, _| this.shell.night.search.field().cloned())
        .unwrap_or_else(|| panic!("no field"));
    cx.simulate_input("証明書の");
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_and_mark_text_in_range(None, "きげん", None, window, cx);
        });
    });
    cx.run_until_parked();
    // It is the input method's: the shortcut waits.
    cx.simulate_keystrokes("cmd-shift-r");
    assert_eq!(
        view.read_with(cx, |this, _| this.shell.night.open),
        Some(Screen::Search)
    );
    let generation = view.read_with(cx, |this, _| this.night_generation());
    fake.set_found(fake::found("証明書のきげん", generation, 5, true));
    settle(&view, cx);
    tap(cx, "night-hit-1");
    assert!(view.read_with(cx, |this, _| this.shell.night.above.is_some()));
    tap(cx, "night-back");
    cx.simulate_input("切");
    cx.run_until_parked();
    let text = field.read_with(cx, |field, _| field.text().to_owned());
    assert_eq!(text, "証明書のきげん切");
    cx.simulate_keystrokes("backspace backspace");
    let text = field.read_with(cx, |field, _| field.text().to_owned());
    assert_eq!(text, "証明書のきげ");
}

#[gpui::test]
fn a_search_narrowed_to_a_host_that_is_removed_is_wide_again(cx: &mut TestAppContext) {
    let (view, cx, fake) = window(cx, WIDE);
    open(&view, cx, Screen::Search);
    cx.simulate_input("cargo");
    let generation = view.read_with(cx, |this, _| this.night_generation());
    fake.set_found(fake::found("cargo", generation, 12, true));
    settle(&view, cx);
    tap(cx, "night-host-1");
    let mut state = fake::state();
    state.hosts.remove(1);
    fake.set_state(state);
    settle(&view, cx);
    view.read_with(cx, |this, _| {
        assert!(!this.shell.night.search.narrowed());
        assert!(
            this.night_generation() > generation + 1,
            "it is searched again"
        );
    });
}
