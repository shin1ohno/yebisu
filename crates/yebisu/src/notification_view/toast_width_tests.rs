//! L9 review S2: the notification band takes overlay O's toast width on the
//! real screen, 340 shrunk to the window width − 32 (`overlay::toast_width`
//! through `render_notification`).
use super::Toast;
use crate::{
    app::Smoke,
    layout::{OVERLAY_MARGIN, TOAST_SIZE},
};
use gpui::{TestAppContext, px, size};
use std::time::{Duration, Instant};

/// Long enough that the band wraps at its width limit, not at its text.
const TITLE: &str = "Agent review-docs on pro-dev needs you: approve the plan before it runs the \
                     migration and the long test suite";

fn band_width(cx: &mut TestAppContext, window_width: f32) -> f32 {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(window_width), px(900.)));
    view.update(cx, |this, cx| {
        this.notifications.toast = Some(Toast {
            tag: "toast-width".into(),
            title: TITLE,
            expires: Instant::now() + Duration::from_secs(60),
        });
        cx.notify();
    });
    cx.run_until_parked();
    let band = cx
        .debug_bounds("notification-panel")
        .unwrap_or_else(|| panic!("notification band not painted at {window_width}"));
    f32::from(band.size.width)
}

#[gpui::test]
fn toast_width_is_340_in_a_wide_window(cx: &mut TestAppContext) {
    let width = band_width(cx, 1200.);
    assert!(
        (width - TOAST_SIZE.width).abs() < 0.5,
        "band {width} in a 1200 window"
    );
}

#[gpui::test]
fn toast_width_shrinks_to_window_minus_32(cx: &mut TestAppContext) {
    let width = band_width(cx, 300.);
    assert!(
        width <= 300. - OVERLAY_MARGIN + 0.5,
        "band {width} overflows a 300 window"
    );
}

/// The … menu's rows that come and go stand at its end, where the band is:
/// it stands beside the open menu, or waits for it where there is no room.
#[gpui::test]
fn start_5_the_band_covers_no_row_of_the_open_menu(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = crate::shell::search::tests::terminal(cx);
    for (width, beside) in [(1200., true), (700., true), (340., false)] {
        cx.simulate_resize(size(px(width), px(600.)));
        view.update(cx, |this, cx| {
            this.notifications.toast = Some(Toast {
                tag: "toast-width".into(),
                title: TITLE,
                expires: Instant::now() + Duration::from_secs(60),
            });
            this.shell.frame.overflow_open = true;
            cx.notify();
        });
        cx.run_until_parked();
        let menu = cx
            .debug_bounds("shell-overflow-menu")
            .unwrap_or_else(|| panic!("no menu at {width}"));
        let band = cx.debug_bounds("notification-panel");
        assert_eq!(band.is_some(), beside, "{width}");
        if let Some(band) = band {
            assert!(band.right() <= menu.left(), "{band:?} {menu:?}");
            assert!(band.left() >= px(0.), "{band:?}");
        }
        view.update(cx, |this, cx| {
            this.shell.frame.overflow_open = false;
            cx.notify();
        });
        cx.run_until_parked();
        let band = cx.debug_bounds("notification-panel");
        let band = band.unwrap_or_else(|| panic!("the band is gone at {width}"));
        assert_eq!(band.right(), px(width));
    }
}

/// What came while the menu was open is there to read when it closes.
#[gpui::test]
fn start_5_a_message_does_not_end_behind_the_menu(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = crate::shell::search::tests::terminal(cx);
    cx.simulate_resize(size(px(340.), px(600.)));
    for (open, left) in [(true, true), (false, false)] {
        view.update(cx, |this, cx| {
            this.shell.frame.overflow_open = open;
            this.refuse_paste("no room", cx);
            this.notifications.toast = Some(Toast {
                tag: "late".into(),
                title: TITLE,
                expires: Instant::now(),
            });
            this.collect_notifications(cx);
            let later = Instant::now() + Duration::from_secs(20);
            this.poll_paste_notice(later, cx);
            assert_eq!(this.notifications.toast.is_some(), left, "open {open}");
            assert_eq!(this.paste_notice_text().is_some(), left, "open {open}");
        });
        cx.run_until_parked();
        let notice = cx.debug_bounds("paste-notice");
        assert!(notice.is_none(), "it covers the menu, or is over");
    }
}
