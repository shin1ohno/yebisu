//! A card while its pane goes on printing, and the second Command press.
use super::{
    tap::{command, finger, press, received, target},
    touch::{card, centre, connected, show},
};
use crate::{app::Smoke, terminal_links::qa};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, px};
use sheprd_client::protocol::PaneSurfaceFrame;
use std::sync::Arc;

/// The next frame of the terminal, as `edit` makes it from this one.
fn frame(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    edit: impl FnOnce(&mut PaneSurfaceFrame),
) {
    view.update(cx, |this, cx| {
        let shown = this.terminal.live.surface.as_ref();
        let mut surface = (**shown.unwrap_or_else(|| panic!("surface"))).clone();
        surface.surface_revision += 1;
        for pane in &mut surface.panes {
            pane.content_revision += 1;
        }
        edit(&mut surface);
        this.terminal.live.surface = Some(Arc::new(surface));
        cx.notify();
    });
    cx.run_until_parked();
}

/// A program prints `lines` more rows: every row goes up, with its links.
fn print(surface: &mut PaneSurfaceFrame, lines: usize) {
    let cells = lines * usize::from(surface.frame.width);
    surface.frame.cells.rotate_left(cells);
    let first = surface.frame.cells.len() - cells;
    for cell in &mut surface.frame.cells[first..] {
        (cell.symbol, cell.hyperlink) = ("x".into(), None);
    }
}

#[gpui::test]
fn start_1_a_second_command_tap_on_a_labelled_link_opens_it(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    cx.simulate_modifiers_change(command());
    let at = target(&view, cx, "osc8");
    finger(cx, at);
    assert!(card(&view, cx).is_some(), "no card");
    // The pane prints meanwhile, and the link moves with its rows.
    frame(&view, cx, |surface| print(surface, 2));
    let row = view.read_with(cx, |this, _| this.terminal.geometry.cell_height);
    finger(cx, at - gpui::point(px(0.), px(row * 2.)));
    assert_eq!(cx.opened_url().as_deref(), Some(qa::OSC8));
    assert!(card(&view, cx).is_none(), "the card stayed");
    assert_eq!(received(&view, cx, &wire), [], "the terminal got input");
}

/// Another link, or the same one without Command, is not its Open.
#[gpui::test]
fn start_1_only_command_on_the_same_link_opens_it(cx: &mut TestAppContext) {
    for (name, modifiers, next) in [
        ("plain", command(), false),
        ("wrapped", command(), false),
        ("osc8", Modifiers::default(), false),
        ("osc8", command(), true),
    ] {
        let (view, cx, _wire) = connected(cx);
        show(&view, cx, "osc8");
        let at = target(&view, cx, name);
        press(cx, at, modifiers);
        assert_eq!(cx.opened_url().is_some(), next, "{name} {modifiers:?}");
        assert!(card(&view, cx).is_none(), "{name}: the card stayed");
    }
}

#[gpui::test]
fn start_1_a_card_stays_while_its_link_is_on_the_screen(cx: &mut TestAppContext) {
    for name in ["osc8", "plain", "mailto"] {
        let (view, cx, _wire) = connected(cx);
        let shown = show(&view, cx, name);
        for lines in [0, 1, 3] {
            frame(&view, cx, |surface| {
                surface.frame.cells[0].symbol = lines.to_string();
                print(surface, lines);
            });
            let now = card(&view, cx).unwrap_or_else(|| panic!("{name}: gone at {lines}"));
            assert_eq!((now.token, now.proof), (shown.token, shown.proof.clone()));
        }
        if name != "mailto" {
            let open = centre(cx, "url-card-open");
            finger(cx, open);
            let url = if name == "osc8" { qa::OSC8 } else { qa::PLAIN };
            assert_eq!(cx.opened_url().as_deref(), Some(url));
        }
    }
}

/// The label stays and its address is another one, the text is another one,
/// or the link has scrolled away.
#[gpui::test]
fn start_1_a_card_goes_with_its_link(cx: &mut TestAppContext) {
    type Edit = fn(&mut PaneSurfaceFrame);
    let edits: [Edit; 3] = [
        |surface| surface.frame.hyperlinks = vec!["https://evil.test/".into(); 8],
        |surface| {
            for cell in &mut surface.frame.cells {
                if cell.hyperlink.is_some() {
                    cell.symbol = "z".into();
                }
            }
        },
        |surface| {
            let rows = usize::from(surface.frame.height);
            print(surface, rows);
        },
    ];
    for (case, edit) in edits.into_iter().enumerate() {
        let (view, cx, _wire) = connected(cx);
        let token = show(&view, cx, "osc8").token;
        // Before any draw could say so, and after one.
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                let shown = this.terminal.live.surface.as_ref();
                let mut surface = (**shown.unwrap_or_else(|| panic!("surface"))).clone();
                surface.surface_revision += 1;
                edit(&mut surface);
                this.terminal.live.surface = Some(Arc::new(surface));
                this.url_card_open(token, window, cx);
            });
        });
        assert_eq!(cx.opened_url(), None, "{case}");
        assert!(card(&view, cx).is_none(), "{case}");
    }
}

/// Herdr 1 tells of its panes and draws them in two messages. Between them
/// there is no frame to compare with; the card waits for it.
#[gpui::test]
fn start_1_a_card_waits_for_the_frame_of_a_newer_list(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    let shown = show(&view, cx, "osc8");
    frame(&view, cx, |surface| surface.projection_revision += 1);
    assert!(view.read_with(cx, |this, _| this.terminal.coherent_frame().is_none()));
    assert_eq!(card(&view, cx).map(|card| card.token), Some(shown.token));
    frame(&view, cx, |surface| surface.projection_revision -= 1);
    assert_eq!(card(&view, cx).map(|card| card.token), Some(shown.token));
    frame(&view, cx, |surface| surface.projection_revision += 1);
    view.update(cx, |this, cx| {
        this.terminal.link.generation += 1;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(card(&view, cx).is_none(), "it waits on another connection");
}
