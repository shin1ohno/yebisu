//! The status line of a narrow window, as it is drawn.
use super::status::connected_line;
use crate::shell::{
    ChromeState,
    key_band::quick_tests::{bare, bounds, tap},
    style::weight,
    text_size::text_width,
};
use gpui::{TestAppContext, px};
use yebisu_parity::key_rows::{Edit, Entry, KeyRows, Surface, catalog};

/// While connected the host's name is whole in the narrowest windows, and a
/// line that fits says all it said before.
#[gpui::test]
fn start_9_the_name_of_a_connected_host_is_whole(cx: &mut TestAppContext) {
    for width in [320., 340.] {
        for name in ["mini", "studio-mac-02", "build-server-tokyo"] {
            let (view, cx, _replies) = bare(cx, width);
            let wide = view.update_in(cx, |this, window, cx| {
                this.terminal.reconnect.target = name.into();
                cx.notify();
                let model = this.current_status_bar_model(&ChromeState {
                    connected: true,
                    ..ChromeState::default()
                });
                let name = model.connection.clone();
                let wide = text_width(&name, weight::REGULAR, window);
                assert_eq!(connected_line(&model, wide, window), name);
                let all = format!("{name} · Herdr 1 · Connected");
                assert_eq!(connected_line(&model, 400., window), all);
                wide
            });
            cx.run_until_parked();
            let line = bounds(cx, "shell-compact-connection");
            assert!(line.size.width >= px(wide), "{width} {name}: {line:?}");
            // Enter stays, and nothing lies over the name.
            let keys = bounds(cx, "shell-status-keys");
            assert!(line.right() <= keys.left() && keys.right() <= px(width));
            let enter = bounds(cx, "status-key-enter").center();
            tap(cx, enter);
        }
    }
}

/// The arrows give way to a name only while the key row has them.
#[gpui::test]
fn start_9_arrows_that_are_on_no_row_stay(cx: &mut TestAppContext) {
    let (view, cx, _replies) = bare(cx, 340.);
    view.update(cx, |this, cx| {
        this.terminal.reconnect.target = "a-build-server-with-a-long-name".into();
        cx.notify();
    });
    cx.run_until_parked();
    let arrows = |cx: &mut gpui::VisualTestContext| cx.debug_bounds("status-key-up").is_some();
    assert!(!arrows(cx), "fixture: the name has no room");
    view.update(cx, |this, cx| {
        let mut rows = KeyRows::default();
        for name in ["up", "down", "left", "right"] {
            let id = catalog::id_of(name).unwrap_or_else(|| panic!("{name}"));
            let edit = Edit::Remove {
                surface: Surface::Compact,
                entry: Entry::Builtin(id),
            };
            rows.apply(edit).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
        this.shell.frame.key_rows = rows.into();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(arrows(cx), "no arrow is left anywhere");
}
