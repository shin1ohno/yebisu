//! What Settings › Display hides and shows of the screens in the sheet: the
//! map of the tab on the screen, the map of another tab, and a peek.
use super::sheet_tests::{draw, herdr2, tap};
use super::*;
use crate::{core_mock::Host, terminal_painter::glyphs_painted};
use gpui::{Bounds, Entity, Pixels, VisualTestContext};
use sheprd_client::protocol::{ClientPaneInputEvent, PaneSurfacePane, SurfaceRect};
use std::sync::Arc;

const CURSOR: u32 = 0xd8dee9;

/// The glyphs one whole drawing of the window paints.
fn glyphs(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> usize {
    glyphs_painted();
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    glyphs_painted()
}

/// Text hidden from others is hidden in the sheet; with it shown the sheet
/// paints more than the `behind` glyphs of the terminal under it.
fn hides(view: &Entity<Smoke>, cx: &mut VisualTestContext, behind: usize, what: &str) {
    let shown = glyphs(view, cx);
    assert!(shown > behind, "{what}: {shown} of {behind} behind it");
    view.update(cx, |this, _| this.terminal_look.text_hidden = true);
    assert_eq!(glyphs(view, cx), 0, "{what}");
    view.update(cx, |this, _| this.terminal_look.text_hidden = false);
}

fn screens(view: &Entity<Smoke>, cx: &mut VisualTestContext, addresses: usize) {
    draw(view, cx);
    wait(view, cx, "the screens", |this| {
        let core = this.terminal.core.as_ref();
        core.is_some_and(|core| {
            let latest = core.previews().latest().screens;
            latest.len() == addresses
                && latest.values().all(|screen| {
                    let mut cells = screen.frame.cells.iter();
                    cells.any(|cell| !cell.symbol.trim().is_empty())
                })
        })
    });
    draw(view, cx);
}

fn say_something(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    wait(view, cx, "ready to type", |this| this.terminal.input.ready);
    view.update(cx, |this, _| {
        let target = this.terminal.input.destination.clone();
        let target = target.unwrap_or_else(|| panic!("no destination"));
        let text = ClientPaneInputEvent::TextCommit("secret".into());
        this.try_core_command(crate::core::Command::Input(target, text))
            .unwrap_or_else(|e| panic!("type: {e}"));
    });
}

#[gpui::test]
fn issue_1166_text_hidden_from_others_is_hidden_in_every_map_and_peek(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, spawned, cx) = herdr2(cx, &host, 1200.);
    say_something(&view, cx);
    draw(&view, cx);
    let behind = glyphs(&view, cx);

    // The tab on the screen: its own screens, copied.
    tap(cx, "shell-tab-map-0");
    screens(&view, cx, 2);
    hides(&view, cx, behind, "the tab on the screen");
    // Another tab: watched.
    tap(cx, "pane-map-tab-1");
    screens(&view, cx, 1);
    hides(&view, cx, behind, "another tab");
    tap(cx, "pane-map-close");
    // A terminal in no tab.
    let mut live = view.read_with(cx, |this, _| {
        let tabs = this.core_tabs().into_iter();
        tabs.flat_map(|tab| tab.panes).collect::<Vec<_>>()
    });
    assert!(live.contains(&spawned));
    live.push("t50".into());
    host.set_live(&live.iter().map(String::as_str).collect::<Vec<_>>());
    cx.update(|window, cx| {
        assert!(view.update(cx, |this, cx| this.peek_terminal("t50", window, cx)));
    });
    screens(&view, cx, 1);
    hides(&view, cx, behind, "a peek");
}

/// Says that the panes of the tab on the screen lie one above the other: this
/// peer says nothing of them, and says that again with each frame.
fn stacked(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, cx| {
        let live = &mut this.terminal.live;
        let snapshot = live.snapshot.clone();
        let snapshot = snapshot.unwrap_or_else(|| panic!("a snapshot"));
        let panes = snapshot.panes.iter();
        let shown = panes.filter(|pane| Some(&pane.tab_id) == snapshot.focused_tab_id.as_ref());
        let ids: Vec<_> = shown.map(|pane| pane.pane_id.clone()).collect();
        let surface = live.surface.as_mut();
        let surface = Arc::make_mut(surface.unwrap_or_else(|| panic!("a surface")));
        let height = surface.frame.height / ids.len() as u16;
        let place = |(index, pane_id): (usize, String)| {
            let rect = SurfaceRect {
                x: 0,
                y: index as u16 * height,
                width: surface.frame.width,
                height,
            };
            PaneSurfacePane {
                focused: Some(&pane_id) == snapshot.focused_pane_id.as_ref(),
                pane_id,
                content_revision: 1,
                rect,
                inner_rect: rect,
                scrollbar_rect: None,
                scroll: None,
                mouse_reporting: false,
                sgr_pixel_mouse: false,
                alternate_screen_active: false,
                pixel_width: 0,
                pixel_height: 0,
            }
        };
        surface.panes = ids.into_iter().enumerate().map(place).collect();
        this.poll_pane_map(cx);
    });
}

/// Herdr 1's maps are cut from the frame on the screen.
#[gpui::test]
fn issue_1166_text_hidden_from_others_is_hidden_in_a_herdr1_map(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    draw(&view, cx);
    stacked(&view, cx);
    let behind = glyphs(&view, cx);
    tap(cx, "shell-tab-map-0");
    hides(&view, cx, behind, "a Herdr 1 map");
}

/// The cursors drawn in `tile`: the filled ones, and the sides of hollow ones.
fn cursors(cx: &mut VisualTestContext, tile: Bounds<Pixels>) -> (usize, usize) {
    cx.update(|window, _| {
        let tile = tile.scale(window.scale_factor());
        let quads = window.painted_quads();
        let inside = quads
            .iter()
            .filter(|quad| tile.contains(&quad.bounds.center()));
        let filled = gpui::rgba((CURSOR << 8) | 0x80).into();
        let line = gpui::Hsla::from(gpui::rgb(CURSOR));
        inside.fold((0, 0), |(solid, hollow), quad| {
            let solid = solid + usize::from(quad.background == filled);
            (solid, hollow + usize::from(quad.border_color == line))
        })
    })
}

/// A peek shows the screen as it is on the computer. It never had the keys
/// here, so its cursor says nothing about them, also behind another window.
#[gpui::test]
fn issue_2020_the_cursor_of_a_peek_is_never_hollow(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, _, cx) = herdr2(cx, &host, 1200.);
    tap(cx, "shell-tab-map-0");
    tap(cx, "pane-map-tab-1");
    draw(&view, cx);
    wait(&view, cx, "the other tab's screen", |this| {
        let core = this.terminal.core.as_ref();
        core.is_some_and(|core| {
            let latest = core.previews().latest().screens;
            latest.values().any(|screen| screen.frame.cursor.is_some())
        })
    });
    for active in [true, false] {
        if !active {
            cx.deactivate_window();
        }
        draw(&view, cx);
        let tile = cx.debug_bounds("pane-map-pane-1");
        let tile = tile.unwrap_or_else(|| panic!("no tile"));
        assert_eq!(cursors(cx, tile), (1, 0), "active window: {active}");
    }
}
