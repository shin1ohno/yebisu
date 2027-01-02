//! Rule: a Herdr 1 tab whose panes are too low for text draws one pane.
use super::support::{connected, ready, snapshot, zoom_requests};
use gpui::{Bounds, TestAppContext, point, px, size};
use sheprd_client::protocol::{PaneSurfacePane, SurfaceRect};
use std::sync::Arc;

/// `(x, y, columns, rows)` of each pane, in the daemon's cells.
type Rects<'a> = &'a [(u16, u16, u16, u16)];

fn panes(rects: Rects) -> Vec<PaneSurfacePane> {
    rects
        .iter()
        .enumerate()
        .map(|(index, &(x, y, width, height))| {
            let rect = SurfaceRect {
                x,
                y,
                width,
                height,
            };
            PaneSurfacePane {
                pane_id: format!("w1:p{}", index + 1),
                content_revision: 1,
                rect,
                inner_rect: rect,
                scrollbar_rect: None,
                scroll: None,
                focused: index == 0,
                mouse_reporting: false,
                sgr_pixel_mouse: false,
                alternate_screen_active: false,
                pixel_width: 0,
                pixel_height: 0,
            }
        })
        .collect()
}

/// Draws `rects` in a column of `width` x `height` points with 10 x 20 pt
/// cells, and applies the rule.
fn enforce(this: &mut crate::app::Smoke, rects: Rects, width: f32, height: f32) {
    let shown = snapshot(rects.len(), false);
    let mut surface = this
        .terminal
        .live
        .surface
        .as_deref()
        .cloned()
        .unwrap_or_else(|| panic!("surface"));
    surface.boot_id = shown.boot_id.clone();
    surface.projection_revision = shown.revision;
    surface.frame.width = rects.iter().map(|r| r.0 + r.2).max().unwrap_or(1);
    surface.frame.height = rects.iter().map(|r| r.1 + r.3).max().unwrap_or(1);
    let blank = surface.frame.cells[0].clone();
    surface.frame.cells =
        vec![blank; usize::from(surface.frame.width) * usize::from(surface.frame.height)];
    surface.panes = panes(rects);
    this.terminal.live.pending_snapshot = None;
    this.terminal.live.snapshot = Some(Arc::new(shown));
    this.terminal.live.surface = Some(Arc::new(surface));
    this.terminal.geometry.grid = Bounds::new(point(px(0.), px(0.)), size(px(width), px(height)));
    this.terminal.geometry.cell_width = 10.;
    this.terminal.geometry.cell_height = 20.;
    assert_eq!(
        this.terminal
            .coherent_frame()
            .map(|(_, surface)| surface.panes.len()),
        Some(rects.len()),
        "the frame does not belong to the snapshot"
    );
    this.enforce_herdr1(width);
}

/// `[ left | 25 / 13 / 6 / 3 / 3 rows ]`: the newest pane split down again
/// and again.
const REPEATED: Rects = &[
    (0, 0, 60, 50),
    (60, 0, 60, 25),
    (60, 25, 60, 13),
    (60, 38, 60, 6),
    (60, 44, 60, 3),
    (60, 47, 60, 3),
];
const EVEN: Rects = &[(0, 0, 60, 50), (60, 0, 60, 25), (60, 25, 60, 25)];

#[gpui::test]
fn issue_1962_repeated_splits_never_leave_panes_of_three_rows(cx: &mut TestAppContext) {
    let peer = connected(cx);
    peer.view.update(cx, |this, _| {
        enforce(this, REPEATED, 1200., 1000.);
        this.enforce_herdr1(1200.);
    });
    let sent = zoom_requests(&peer);
    assert_eq!(sent.len(), 1, "{sent:?}");
    ready(&peer.view, cx);
    // Zoomed, the frame shows one pane: the measured split still counts, so
    // the zoom is not given back.
    peer.view.update(cx, |this, _| {
        this.terminal.live.pending_snapshot = None;
        this.terminal.live.snapshot = Some(Arc::new(snapshot(REPEATED.len(), true)));
        if let Some(surface) = this.terminal.live.surface.as_mut() {
            Arc::make_mut(surface).panes.truncate(1);
        }
        this.enforce_herdr1(1200.);
    });
    assert!(zoom_requests(&peer).is_empty(), "the zoom flaps");
}

#[gpui::test]
fn issue_1962_an_unequal_stack_is_judged_by_its_lowest_pane(cx: &mut TestAppContext) {
    let peer = connected(cx);
    peer.view.update(cx, |this, _| {
        // Two panes that would fit if they were equal.
        enforce(this, &[(0, 0, 120, 45), (0, 45, 120, 5)], 1200., 1000.);
    });
    assert_eq!(zoom_requests(&peer).len(), 1);
}

#[gpui::test]
fn issue_1962_panes_with_room_for_text_stay_split(cx: &mut TestAppContext) {
    let peer = connected(cx);
    peer.view
        .update(cx, |this, _| enforce(this, EVEN, 1200., 1000.));
    assert!(zoom_requests(&peer).is_empty());
    // Panes side by side are not stacked: a low column (the keyboard is up)
    // does not hide one of them.
    peer.view.update(cx, |this, _| {
        enforce(this, &[(0, 0, 60, 10), (60, 0, 60, 10)], 1200., 200.);
    });
    assert!(zoom_requests(&peer).is_empty());
}

/// The rows and columns of the report: ten panes, each split from the one
/// before. Its last panes are too small to hold even their border.
#[gpui::test]
fn issue_1962_panes_of_one_row_or_two_columns_are_never_drawn(cx: &mut TestAppContext) {
    let along = |sizes: &[u16]| {
        let starts = sizes.iter().scan(0, |at, size| {
            let start = *at;
            *at += size;
            Some((start, *size))
        });
        starts.collect::<Vec<_>>()
    };
    // Beside a pane as high as the column, so the tab is no plain stack.
    let down = [(0, 0, 60, 50)].into_iter().chain(
        along(&[24, 12, 6, 3, 2, 1, 1, 1])
            .into_iter()
            .map(|(y, rows)| (60, y, 60, rows)),
    );
    // Below a pane as wide as the column, so it is no plain row.
    let right = [(0, 0, 120, 25)].into_iter().chain(
        along(&[60, 29, 13, 6, 4, 2, 2, 2, 2])
            .into_iter()
            .map(|(x, columns)| (x, 25, columns, 25)),
    );
    for (what, rects) in [
        ("down", down.collect::<Vec<_>>()),
        ("right", right.collect()),
    ] {
        let peer = connected(cx);
        peer.view.update(cx, |this, _| {
            enforce(this, &rects, 1200., 1000.);
        });
        assert_eq!(zoom_requests(&peer).len(), 1, "{what}");
    }
}

/// A 70/30 stack in a column of 700 points: 21 and 9 rows. The lower pane has
/// room for text, though not for a terminal of its own.
const UNEVEN: Rects = &[(0, 0, 120, 21), (0, 21, 120, 9)];

#[gpui::test]
fn start_6_an_uneven_stack_stays_split(cx: &mut TestAppContext) {
    let peer = connected(cx);
    peer.view
        .update(cx, |this, _| enforce(this, UNEVEN, 1200., 700.));
    assert!(zoom_requests(&peer).is_empty(), "nine rows are text");
}

/// Six panes below the minimum, the tab zoomed by yebisu, and the zoom taken
/// away by a person: the split stays until there is something new to decide.
#[gpui::test]
fn start_6_a_persons_unzoom_is_not_undone(cx: &mut TestAppContext) {
    let peer = connected(cx);
    let show = |this: &mut crate::app::Smoke, zoomed: bool, width: f32, height: f32| {
        enforce(this, REPEATED, width, height);
        this.terminal.live.pending_snapshot = None;
        this.terminal.live.snapshot = Some(Arc::new(snapshot(REPEATED.len(), zoomed)));
        this.enforce_herdr1(width);
    };
    peer.view
        .update(cx, |this, _| enforce(this, REPEATED, 1200., 1000.));
    assert_eq!(zoom_requests(&peer).len(), 1, "the six panes of #1962");
    ready(&peer.view, cx);
    peer.view.update(cx, |this, _| {
        this.terminal.live.pending_snapshot = None;
        this.terminal.live.snapshot = Some(Arc::new(snapshot(REPEATED.len(), true)));
        this.enforce_herdr1(1200.);
        // The person's Unzoom, and the keyboard over the lower half of it.
        show(this, false, 1200., 1000.);
        show(this, false, 1200., 600.);
        show(this, false, 1200., 1000.);
    });
    assert!(zoom_requests(&peer).is_empty(), "the Unzoom is undone");
    // Another tab in between changes nothing (its frames are its own), and
    // the person's own zoom and Unzoom leave it as it is.
    peer.view.update(cx, |this, _| {
        this.terminal.live.snapshot = Some(Arc::new(snapshot(REPEATED.len(), true)));
        this.enforce_herdr1(1200.);
        show(this, false, 1200., 1000.);
    });
    assert!(
        zoom_requests(&peer).is_empty(),
        "the second Unzoom is undone"
    );
    peer.view
        .update(cx, |this, _| show(this, false, 1100., 1000.));
    assert_eq!(zoom_requests(&peer).len(), 1, "another width decides anew");
}

/// A pane closed or split takes the zoom with it: nobody asked for the split.
#[gpui::test]
fn start_6_another_pane_count_decides_anew(cx: &mut TestAppContext) {
    let peer = connected(cx);
    peer.view
        .update(cx, |this, _| enforce(this, REPEATED, 1200., 1000.));
    assert_eq!(zoom_requests(&peer).len(), 1);
    ready(&peer.view, cx);
    peer.view.update(cx, |this, _| {
        this.terminal.live.pending_snapshot = None;
        this.terminal.live.snapshot = Some(Arc::new(snapshot(REPEATED.len(), true)));
        this.enforce_herdr1(1200.);
        enforce(this, &REPEATED[..5], 1200., 1000.);
    });
    assert_eq!(zoom_requests(&peer).len(), 1);
}

/// The Unzoom outlives a keyboard that goes, with which the split fits, and a
/// frame that comes after the list it belongs to.
#[gpui::test]
fn start_6_an_unzoom_outlives_the_keyboard_and_a_late_frame(cx: &mut TestAppContext) {
    for late in [false, true] {
        let peer = connected(cx);
        peer.view
            .update(cx, |this, _| enforce(this, UNEVEN, 1200., 350.));
        assert_eq!(zoom_requests(&peer).len(), 1, "fixture: too low for two");
        ready(&peer.view, cx);
        peer.view.update(cx, |this, _| {
            this.terminal.live.pending_snapshot = None;
            this.terminal.live.snapshot = Some(Arc::new(snapshot(UNEVEN.len(), true)));
            this.enforce_herdr1(1200.);
            if late {
                this.terminal.live.snapshot = Some(Arc::new(snapshot(UNEVEN.len(), false)));
                let frame = this.terminal.live.surface.take();
                this.enforce_herdr1(1200.);
                this.terminal.live.surface = frame;
            }
            enforce(this, UNEVEN, 1200., 350.);
            enforce(this, UNEVEN, 1200., 700.);
            enforce(this, UNEVEN, 1200., 350.);
        });
        assert!(zoom_requests(&peer).is_empty(), "late {late}");
    }
}
