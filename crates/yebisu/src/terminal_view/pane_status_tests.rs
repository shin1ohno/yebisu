//! The frames of a split: attention of another pane's agent, and the flat
//! shadow, read from the quads the painter drew.
use super::*;
use crate::{input_geometry::InputGeometry, mock_peer, terminal_painter::TerminalPainter};
use gpui::{
    Bounds, Empty, Pixels, TestAppContext, VisualTestContext, canvas, font, point, prelude::*, px,
    rgb, size,
};
use sheprd_client::protocol::{AgentStatus, PaneSurfaceFrame, PaneSurfacePane, SurfaceRect};

/// Two panes side by side, the right one focused.
fn split() -> PaneSurfaceFrame {
    let mut surface = mock_peer::surface(1);
    let (width, height) = (surface.frame.width, surface.frame.height);
    let half = width / 2;
    surface.panes = [(0, half + 1), (half + 1, width - half - 1)]
        .into_iter()
        .enumerate()
        .map(|(index, (x, width))| {
            let rect = SurfaceRect {
                x,
                y: 0,
                width,
                height,
            };
            PaneSurfacePane {
                pane_id: format!("pane-{index}"),
                content_revision: 1,
                rect,
                inner_rect: rect,
                scrollbar_rect: None,
                scroll: None,
                focused: index == 1,
                mouse_reporting: false,
                sgr_pixel_mouse: false,
                alternate_screen_active: false,
                pixel_width: 0,
                pixel_height: 0,
            }
        })
        .collect();
    surface
}

fn geometry() -> InputGeometry {
    let bounds = Bounds::new(point(px(0.), px(0.)), size(px(800.), px(500.)));
    InputGeometry::from_canvas(bounds, 10., 20.)
}

/// The two outlines as painted with `frames`: each one's border color, and
/// the place among all quads of the outline and of a plain quad 2 pt off it.
fn painted(
    cx: &mut VisualTestContext,
    frames: PaneFrames,
) -> Vec<(gpui::Hsla, usize, Option<usize>)> {
    let surface = split();
    let geometry = geometry();
    let outlines: Vec<Bounds<Pixels>> = geometry
        .framed_panes(&surface)
        .iter()
        .map(|placement| placement.outline)
        .collect();
    let area = geometry.canvas_bounds();
    cx.draw(area.origin, area.size, |_, _| {
        canvas(
            |_, _, _| (),
            move |_, _, window, cx| {
                let mut painter = TerminalPainter::default();
                painter.frames = frames;
                let assets = sheprd_client::SurfaceImages::default();
                for placement in geometry.framed_panes(&surface) {
                    painter.paint_framed_pane(
                        &surface,
                        placement,
                        "name",
                        crate::shell::rename::labels::ChipLook::default(),
                        10.,
                        &font("Menlo"),
                        &[],
                        (&assets, &[]),
                        None,
                        0.,
                        window,
                        cx,
                    );
                }
            },
        )
        .size_full()
    });
    cx.update(|window, _| {
        let quads = window.painted_quads();
        let scale = window.scale_factor();
        let place = |bounds: Bounds<Pixels>, shadow: bool| {
            let snap = |at: gpui::Point<Pixels>| at.map(|v| window.pixel_snap(v).scale(scale));
            let bounds = Bounds::from_corners(snap(bounds.origin), snap(bounds.bottom_right()));
            quads.iter().position(|quad| {
                quad.bounds == bounds && (!shadow || quad.background == rgb(color::RAISED).into())
            })
        };
        let each = outlines.into_iter().map(|outline| {
            let frame = place(outline, false).unwrap_or_else(|| panic!("no outline"));
            let off = Bounds::new(outline.origin + point(px(2.), px(2.)), outline.size);
            (quads[frame].border_color, frame, place(off, true))
        });
        each.collect()
    })
}

/// herdr-app #655: an agent that waits in the other pane colors its frame;
/// the focused pane keeps the accent, whatever its agent does.
#[gpui::test]
fn issue_655_a_waiting_agent_colors_its_pane_until_it_is_answered(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let mut snapshot: ClientShellSnapshot =
        serde_json::from_str(mock_peer::SNAPSHOT).unwrap_or_else(|e| panic!("{e}"));
    let Some(agent) = snapshot.agents.first().cloned() else {
        panic!("the mock has an agent");
    };
    let mut inks = |left: AgentStatus, right: AgentStatus| {
        let agents = [("pane-0", left), ("pane-1", right)].map(|(pane, status)| {
            let mut agent = agent.clone();
            agent.pane_id = pane.into();
            agent.agent_status = status;
            agent
        });
        snapshot.agents = agents.to_vec();
        TerminalView::default().pane_inks(&snapshot)
    };
    for (left, ink) in [
        (AgentStatus::Blocked, color::YELLOW),
        (AgentStatus::Idle, color::SLATE),
        (AgentStatus::Done, color::GREEN),
        (AgentStatus::Working, color::SLATE),
    ] {
        for right in [AgentStatus::Working, AgentStatus::Blocked] {
            let frames = PaneFrames {
                inks: inks(left, right),
                ..PaneFrames::default()
            };
            let edges = painted(cx, frames);
            assert_eq!(edges[0].0, rgb(ink).into(), "{left:?}");
            assert_eq!(edges[1].0, rgb(color::ACCENT).into(), "{right:?}");
        }
    }
}

/// herdr-app #1517: a flat shadow 2 pt right and down, beneath each frame,
/// only when it is turned on.
#[gpui::test]
fn issue_1517_each_pane_of_a_split_has_a_flat_shadow_when_asked(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    for shadow in [true, false] {
        let frames = PaneFrames {
            shadow,
            ..PaneFrames::default()
        };
        for (_, frame, under) in painted(cx, frames) {
            assert_eq!(under.is_some(), shadow);
            assert!(under.is_none_or(|under| under < frame), "over the frame");
        }
    }
}

/// The same on Herdr 2, from what the core lists, in the drawn window; the
/// shadow choice reaches the painter too.
#[gpui::test]
fn issue_655_a_waiting_herdr2_agent_colors_its_pane(cx: &mut TestAppContext) {
    use crate::shell::{
        herdr2_frame::CoreStatus,
        shared_doc_rig::{Shared, block, redraw, tab},
    };
    use serde_json::json;
    let doc = json!({"spaces": [{"id": "sp1", "tabs": [
        tab("tb1", "row", vec![block("t1"), block("t2")]),
    ]}]});
    let (shared, cx) = Shared::open(cx, "waiting", doc, &["t1", "t2"]);
    shared.until(cx, "two panes", |this| {
        let surface = this.terminal.live.surface.as_ref();
        surface.is_some_and(|surface| surface.panes.len() == 2)
    });
    let mut frames = |state: &str, shadow: bool| {
        shared.view.update(cx, |this, cx| {
            this.shell.panes.shadow = shadow;
            let status = json!({"app": "pi", "state": state, "title": ""});
            let core = this.terminal.core.as_ref();
            let core = core.unwrap_or_else(|| panic!("core"));
            core.statuses_mailbox().publish(vec![CoreStatus {
                address: "t2".into(),
                status: serde_json::from_value(status).unwrap_or_else(|e| panic!("{e}")),
            }]);
            cx.notify();
        });
        redraw(cx);
        let frames = &shared
            .view
            .read_with(cx, |this, _| this.terminal.painter.frames.clone());
        (frames.inks.get("t2").copied(), frames.shadow)
    };
    assert_eq!(frames("blocked", true), (Some(color::YELLOW), true));
    assert_eq!(frames("error", false), (Some(color::RED), false));
    assert_eq!(frames("working", false), (None, false));
    assert_eq!(frames("done", false), (None, false), "a drawn pane is read");
}
