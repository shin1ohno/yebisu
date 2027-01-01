//! `steady_link`: the card outlives what other panes and other rows do, and
//! nothing else. Whatever changed, what opens is what the card shows.
use super::{
    gates::{edit_surface, record},
    touch::{card, connected, hold, lift, opened, tap_button},
};
use crate::{app::Smoke, terminal_links::qa};
use gpui::{Entity, TestAppContext, VisualTestContext};
use sheprd_client::protocol::{PaneSurfaceFrame, PaneSurfacePane, SurfaceRect};

/// The row of the plain address in the fixture.
const ROW: u16 = 12;

fn pane(id: &str, rect: SurfaceRect) -> PaneSurfacePane {
    PaneSurfacePane {
        pane_id: id.into(),
        content_revision: 1,
        rect,
        inner_rect: rect,
        scrollbar_rect: None,
        scroll: None,
        focused: id == "w1:p1",
        mouse_reporting: false,
        sgr_pixel_mouse: false,
        alternate_screen_active: false,
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// The links stand in the upper pane; another agent works below it.
fn two_panes(surface: &mut PaneSurfaceFrame) {
    let (width, height) = (surface.frame.width, surface.frame.height);
    let rect = |y: u16, height: u16| SurfaceRect {
        x: 0,
        y,
        width,
        height,
    };
    surface.panes = vec![
        pane("w1:p1", rect(0, 20)),
        pane("w1:p2", rect(20, height - 20)),
    ];
}

fn print(surface: &mut PaneSurfaceFrame, row: u16, text: &str) {
    let start = usize::from(row) * usize::from(surface.frame.width);
    for (cell, letter) in surface.frame.cells[start..].iter_mut().zip(text.chars()) {
        cell.symbol = letter.to_string();
    }
    surface.surface_revision += 1;
}

/// The page of the upper pane goes on by `rows`.
fn scroll(surface: &mut PaneSurfaceFrame, rows: usize) {
    let width = usize::from(surface.frame.width);
    let end = 20 * width;
    surface.frame.cells[..end].rotate_left(rows * width);
    for cell in &mut surface.frame.cells[end - rows * width..end] {
        cell.symbol = " ".into();
        cell.hyperlink = None;
    }
    surface.panes[0].content_revision += 1;
    surface.surface_revision += 1;
}

type Change = fn(&mut PaneSurfaceFrame);

/// The card of link `name` in the upper pane, steady or not, and whether it
/// is there after `change`.
fn stays<'a>(
    cx: &'a mut TestAppContext,
    (name, steady): (&str, bool),
    change: Change,
) -> (bool, Entity<Smoke>, &'a mut VisualTestContext) {
    let (view, cx, _wire) = connected(cx);
    edit_surface(&view, cx, two_panes);
    // Two panes have frames, so that the cells stand elsewhere.
    let at = view.update(cx, |this, _| {
        let (_, surface) = this.terminal.coherent_frame()?;
        let mut links = qa::targets(&surface).into_iter();
        let (_, cell) = links.find(|(found, _)| *found == name)?;
        this.terminal.geometry.cell_bounds(&surface, cell)
    });
    let at = at.unwrap_or_else(|| panic!("{name} not drawn")).center();
    hold(cx, at);
    lift(cx, at);
    assert!(card(&view, cx).is_some(), "{name}: no card");
    view.update(cx, |this, _| {
        if let Some(card) = this.terminal.url_actions.card.as_mut() {
            card.steady = steady;
        }
    });
    edit_surface(&view, cx, change);
    (card(&view, cx).is_some(), view, cx)
}

fn opens(cx: &mut TestAppContext, (name, url): (&str, &str), change: Change) {
    let (stays, view, cx) = stays(cx, (name, true), change);
    assert!(stays, "{name}: the card went");
    tap_button(cx, "url-card-open");
    assert_eq!(cx.opened_url().as_deref(), Some(url));
    assert_eq!(opened(&view, cx), 1);
}

fn goes(cx: &mut TestAppContext, what: &str, change: Change) {
    let (stays, view, cx) = stays(cx, ("plain", true), change);
    assert!(!stays, "{what}: the card stayed");
    assert_eq!(opened(&view, cx), 0, "{what}");
    assert_eq!(cx.opened_url(), None, "{what}");
}

const BELOW: Change = |surface| {
    print(surface, 22, "another agent prints this");
    surface.panes[1].content_revision += 1;
};

#[gpui::test]
fn it_stays_while_another_pane_prints(cx: &mut TestAppContext) {
    opens(cx, ("plain", qa::PLAIN), BELOW);
}

#[gpui::test]
fn without_the_switch_every_change_takes_it_away(cx: &mut TestAppContext) {
    let (stays, view, cx) = stays(cx, ("plain", false), BELOW);
    assert!(!stays && opened(&view, cx) == 0);
}

#[gpui::test]
fn it_stays_while_other_rows_of_its_pane_change(cx: &mut TestAppContext) {
    opens(cx, ("osc8", qa::OSC8), |surface| {
        print(surface, 2, "https://other.example.com/");
        surface.panes[0].content_revision += 1;
    });
}

#[gpui::test]
fn it_stays_while_its_link_goes_up_with_the_page(cx: &mut TestAppContext) {
    opens(cx, ("plain", qa::PLAIN), |surface| scroll(surface, 3));
}

/// Another address where the link was: the card names the old one, which no
/// row shows any more.
#[gpui::test]
fn it_goes_when_its_link_became_another(cx: &mut TestAppContext) {
    goes(cx, "another address", |surface| {
        let width = usize::from(surface.frame.width);
        let row = &mut surface.frame.cells[usize::from(ROW) * width..][..width];
        let plain = row.iter_mut().find(|cell| cell.symbol == "q");
        plain
            .unwrap_or_else(|| panic!("no address"))
            .symbol
            .replace_range(.., "p");
        surface.surface_revision += 1;
    });
}

#[gpui::test]
fn it_goes_with_the_last_row_of_its_link(cx: &mut TestAppContext) {
    goes(cx, "scrolled away", |surface| scroll(surface, 13));
}

/// An address that another pane shows in the same columns is not this link.
#[gpui::test]
fn another_pane_cannot_keep_it(cx: &mut TestAppContext) {
    goes(cx, "the other pane", |surface| {
        let width = usize::from(surface.frame.width);
        let from = usize::from(ROW) * width;
        let row = surface.frame.cells[from..from + width].to_vec();
        surface.frame.cells[22 * width..23 * width].clone_from_slice(&row);
        for cell in &mut surface.frame.cells[from..from + width] {
            cell.symbol = " ".into();
        }
        surface.surface_revision += 1;
    });
}

#[gpui::test]
fn it_goes_when_an_address_may_go_on_in_the_next_row(cx: &mut TestAppContext) {
    goes(cx, "may go on", |surface| {
        let width = usize::from(surface.frame.width);
        let row = &mut surface.frame.cells[usize::from(ROW) * width..][..width];
        let end = row.iter().position(|cell| cell.symbol == ".").unwrap_or(0);
        let more = row.iter_mut().skip(end + 20);
        more.for_each(|cell| cell.symbol = "a".into());
        let address = (0..width).find(|at| row[*at].symbol == "q").unwrap_or(0);
        for cell in &mut row[address..] {
            cell.symbol = "a".into();
        }
        surface.surface_revision += 1;
    });
}

#[gpui::test]
fn it_goes_with_its_pane_its_place_and_its_host(cx: &mut TestAppContext) {
    let changes: [(&str, Change); 4] = [
        ("pane", |s| s.panes[0].pane_id = "w1:p9".into()),
        ("edge", |s| s.panes[0].inner_rect.height -= 1),
        ("boot", |s| s.boot_id = "boot-v2".into()),
        ("popup", |s| {
            s.popup = Some(Box::new(sheprd_client::protocol::ClientShellPopupSurface {
                terminal_id: "popup".into(),
                title: String::new(),
                width: None,
                height: None,
                frame: s.frame.clone(),
                mouse_reporting: false,
                sgr_pixel_mouse: false,
                pixel_width: 0,
                pixel_height: 0,
            }));
        }),
    ];
    for (what, change) in changes {
        goes(&mut cx.clone(), what, change);
    }
}

/// What the app itself does to the card ends a steady one too.
#[gpui::test]
fn it_goes_with_the_connection_and_the_host_shown(cx: &mut TestAppContext) {
    type Act = fn(&mut Smoke);
    let changes: [(&str, Act); 6] = [
        ("board", |this| this.board.selection += 1),
        ("generation", |this| this.terminal.link.generation += 1),
        ("epoch", |this| this.terminal.live.input_epoch += 1),
        ("host", |this| {
            this.terminal.reconnect.target = "other".into()
        }),
        ("size", |this| this.terminal.geometry.cell_width += 0.5),
        ("select", |this| this.handoff.select_mode = true),
    ];
    for (what, change) in changes {
        let mut cx = cx.clone();
        let (_, view, cx) = stays(&mut cx, ("plain", true), |_| {});
        let token = card(&view, cx).map(|card| card.token).unwrap_or_default();
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                change(this);
                this.url_card_open(token, window, cx);
            })
        });
        assert_eq!(opened(&view, cx), 0, "{what}");
        assert_eq!(cx.opened_url(), None, "{what}");
    }
}

/// The edit menu acts on what is under the press: it opens while the link is
/// still there, and not when the page has put something else in its place.
#[gpui::test]
fn copy_and_paste_want_the_link_in_its_own_row(cx: &mut TestAppContext) {
    for (moved, change) in [
        (false, BELOW),
        (true, |s: &mut PaneSurfaceFrame| scroll(s, 3)),
    ] {
        let mut cx = cx.clone();
        let (there, view, cx) = stays(&mut cx, ("plain", true), change);
        assert!(there, "moved {moved}: the card went");
        let calls = record(&view, cx);
        tap_button(cx, "url-card-copy-paste");
        assert!(card(&view, cx).is_none());
        let menus = usize::from(!moved);
        assert_eq!(calls.borrow().presented.len(), menus, "moved {moved}");
        assert_eq!(cx.opened_url(), None);
    }
}
