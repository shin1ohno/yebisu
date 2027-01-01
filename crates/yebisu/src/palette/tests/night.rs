//! The night screens as palette rows (`actions::LOCAL`): found by typing, run
//! on both hosts, and the terminal gets its keys back afterwards.
use super::support::{assert_fresh_input, connected};
use crate::shell::{
    footer::keys::KeyOwner,
    night::{Screen, fake::Fake},
};
use gpui::{Modifiers, TestAppContext};

fn from_the_palette(cx: &mut TestAppContext, core: bool) {
    let (view, cx, wire) = connected(cx, core);
    view.update(cx, |this, _| this.use_fake_night(Fake::night_of_twenty()));
    for (words, screen) in [
        ("night rep", Screen::Report),
        ("search every", Screen::Search),
    ] {
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.toggle_palette(window, cx)
                    .unwrap_or_else(|error| panic!("{error}"));
            });
        });
        cx.run_until_parked();
        cx.simulate_input(words);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        view.read_with(cx, |this, _| {
            assert!(!this.actions.palette.is_open(), "{screen:?}");
            assert_eq!(this.key_owner(), KeyOwner::Night, "{screen:?}");
            assert_eq!(
                this.actions.palette.last_activation,
                Some(match screen {
                    Screen::Report => "night_report",
                    Screen::Search => "search_everything",
                })
            );
        });
        // What is typed now is the screen's.
        cx.simulate_input("forbidden");
        cx.run_until_parked();
        cx.update(|window, cx| view.update(cx, |this, cx| this.close_night(window, cx)));
        view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            cx.notify();
        });
        cx.run_until_parked();
        assert_fresh_input(&view, cx, &wire, "forbidden");
    }
}

#[gpui::test]
fn the_palette_opens_the_night_screens_on_herdr1(cx: &mut TestAppContext) {
    from_the_palette(cx, false);
}

#[gpui::test]
fn the_palette_opens_the_night_screens_on_herdr2(cx: &mut TestAppContext) {
    from_the_palette(cx, true);
}

/// The … menu's last two rows, and a tapped notice that leads back out.
#[gpui::test]
fn the_overflow_menu_opens_them_and_a_notice_closes_them(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, false);
    view.update(cx, |this, _| this.use_fake_night(Fake::night_of_twenty()));
    for _ in Screen::ALL {
        view.update(cx, |this, cx| {
            this.shell.frame.overflow_open = true;
            cx.notify();
        });
        cx.run_until_parked();
        view.update(cx, |this, cx| {
            this.shell
                .indicators
                .overflow_menu
                .handle()
                .scroll_to_bottom();
            cx.notify();
        });
        cx.run_until_parked();
        let menu = cx
            .debug_bounds("shell-overflow-menu")
            .unwrap_or_else(|| panic!("no menu"));
        // The last row, above the menu's padding.
        let mut at = menu.center();
        at.y = menu.bottom() - gpui::px(24.);
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
        view.read_with(cx, |this, _| {
            assert!(this.night_open());
            assert!(!this.shell.frame.overflow_open);
        });
        assert!(cx.debug_bounds("night-search").is_some());
        view.update(cx, |this, cx| {
            this.open_notification("unknown", false, cx);
            assert!(!this.night_open());
        });
        cx.run_until_parked();
    }
}
