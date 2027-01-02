//! A mod beside the terminal takes room and nothing else (issue 1809).
use super::*;
use crate::{
    settings::{SettingsHost, Values},
    text_scale::TextScale,
    theme_picker::{Palette, SUPPORTED},
};
use gpui::EntityInputHandler as _;
use std::path::{Path, PathBuf};

/// What the person chose, as the window draws it.
fn look(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> ((f32, f32), Palette, u16) {
    cx.update(|window, cx| {
        view.update(cx, |this, _| {
            (
                this.terminal_font_metrics(window),
                this.local_theme,
                this.text_scale.shown().percent(),
            )
        })
    })
}

fn settle(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_settings(cx);
        this.settings.as_ref().is_some_and(SettingsHost::ready)
    }) {
        assert!(Instant::now() < deadline, "settings did not settle");
        std::thread::sleep(Duration::from_millis(2));
    }
    redraw(view, cx);
}

fn with_settings<'a>(
    root: &Path,
    cx: &'a mut TestAppContext,
) -> (Entity<Smoke>, &'a mut VisualTestContext) {
    let host = SettingsHost::open(root.to_path_buf()).unwrap_or_else(|e| panic!("{e}"));
    let (view, cx) = terminal(cx);
    view.update(cx, |this, _| this.settings = Some(host));
    settle(&view, cx);
    (view, cx)
}

#[gpui::test]
fn issue_1809_a_docked_mod_keeps_the_text_the_colours_and_the_zoom(cx: &mut TestAppContext) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../target/mod-dock-look-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let theme = SUPPORTED
        .iter()
        .copied()
        .find(|palette| *palette != Palette::default())
        .unwrap_or_else(|| panic!("one theme only"));
    let chosen = {
        let (view, cx) = with_settings(&root, cx);
        view.update(cx, |this, cx| {
            let mut values: Values = this.settings_values();
            values.font.size = Some(15.);
            values.theme = theme;
            values.text_scale =
                TextScale::from_percent(125).unwrap_or_else(|| panic!("no 125% step"));
            this.apply_settings(values, cx);
        });
        settle(&view, cx);
        let chosen = look(&view, cx);
        assert_eq!((chosen.0.0, chosen.1, chosen.2), (15., theme, 125));
        let bare = view.read_with(cx, |this, _| this.terminal.geometry.grid);
        view.update(cx, |this, _| {
            this.install_mod_scene(Fixture::Counter.adopt())
        });
        redraw(&view, cx);
        assert_eq!(look(&view, cx), chosen, "docking changed the look");
        let beside = view.read_with(cx, |this, _| this.terminal.geometry.grid);
        assert_eq!(bare.size.width - beside.size.width, px(M2_RANGE.default));
        settle(&view, cx);
        chosen
    };
    let (view, cx) = with_settings(&root, cx);
    view.update(cx, |this, _| {
        this.install_mod_scene(Fixture::Counter.adopt())
    });
    redraw(&view, cx);
    assert_eq!(look(&view, cx), chosen, "a restart lost the look");
    let _ = std::fs::remove_dir_all(&root);
}

/// The rectangle the terminal draws in is the one its program is told, a
/// press is read in and the input method's candidates stand in.
#[gpui::test]
fn issue_1809_the_terminal_ends_where_the_dock_starts(cx: &mut TestAppContext) {
    let (view, receipts, cx) = recorded_terminal(cx);
    let slot = |cx: &mut VisualTestContext| {
        cx.debug_bounds("shell-terminal")
            .unwrap_or_else(|| panic!("no terminal"))
    };
    let wide = slot(cx);
    let columns = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| {
            let size = this.terminal.size.unwrap_or_else(|| panic!("no size"));
            size.surface_size
        })
    };
    let before = columns(&view, cx);
    view.update(cx, |this, _| {
        this.install_mod_scene(Fixture::Counter.adopt())
    });
    redraw(&view, cx);
    let dock = cx
        .debug_bounds("shell-mod-dock")
        .unwrap_or_else(|| panic!("no dock"));
    let narrow = slot(cx);
    assert_eq!(narrow.right(), dock.left());
    assert_eq!(narrow.origin, wide.origin);
    // The tab row still spans both.
    let tabs = cx
        .debug_bounds("shell-tab-row")
        .unwrap_or_else(|| panic!("no tab row"));
    assert_eq!(tabs.right(), dock.right());
    let after = columns(&view, cx);
    assert!(after.cols < before.cols, "{before:?} to {after:?}");
    assert_eq!(after.rows, before.rows);
    let told = std::iter::from_fn(|| receipts.recv_timeout(Duration::from_secs(5)).ok()).find_map(
        |message| match message {
            ClientMessage::ClientShellResize { surface_size, .. } if surface_size == after => {
                Some(surface_size)
            }
            _ => None,
        },
    );
    assert_eq!(told, Some(after), "the program still has the wide size");
    let deadline = Instant::now() + Duration::from_secs(5);
    while view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.terminal.coherent_frame().map(|(_, s)| s.frame.width) != Some(after.cols)
    }) {
        assert!(Instant::now() < deadline, "no frame at the narrow size");
        std::thread::sleep(Duration::from_millis(5));
    }
    redraw(&view, cx);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            let geometry = this.terminal.geometry;
            let surface = this.terminal.live.surface.clone();
            let surface = surface.unwrap_or_else(|| panic!("surface"));
            assert!(geometry.grid.right() <= dock.left());
            assert_eq!(geometry.cell_at(&surface, dock.center(), None), None);
            let caret = this
                .bounds_for_range(0..0, Bounds::default(), window, cx)
                .unwrap_or_else(|| panic!("no caret"));
            assert_eq!(caret, geometry.cursor(Some(&surface)));
            assert!(caret.right() <= dock.left());
        })
    });
}
