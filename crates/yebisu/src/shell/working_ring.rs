//! The ring that turns around a working agent's dot, with Settings › Sidebar ›
//! Working agents: Turning ring (issue 30). It is drawn by the motion layer
//! for each frame of the display, from the time alone; the dot stays the
//! row's own, and is all there is when nothing may move.
use super::{sidebar_status::SidebarStatus, style::color};
use crate::{app::Smoke, motion::Moving};
use gpui::{
    AnyElement, App, Div, PathBuilder, Pixels, Point, SharedString, Size, Window, canvas, div,
    point, prelude::*, px, rgb,
};
use std::{rc::Rc, time::Duration};

/// One turn, in milliseconds.
const TURN: f64 = 900.;
/// The part of the ring that is drawn, in degrees.
const ARC: f64 = 110.;
const RADIUS: f32 = 8.;
const STROKE: f32 = 1.5;

#[cfg(test)]
thread_local! {
    /// The angles painted on this thread, in degrees.
    pub(in crate::shell) static PAINTED: std::cell::RefCell<Vec<f64>> = const { std::cell::RefCell::new(Vec::new()) };
}

struct WorkingRing;

fn angle(ms: f64) -> f64 {
    ms.rem_euclid(TURN) / TURN * 360.
}

impl Moving for WorkingRing {
    fn draw(&self, _: Size<Pixels>, ms: f64, _: &mut Window, _: &mut App) -> AnyElement {
        let turned = angle(ms);
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let on_ring = |degrees: f64| -> Point<Pixels> {
                    let (y, x) = degrees.to_radians().sin_cos();
                    bounds.center() + point(px(x as f32 * RADIUS), px(y as f32 * RADIUS))
                };
                let mut path = PathBuilder::stroke(px(STROKE));
                path.move_to(on_ring(turned));
                let radii = point(px(RADIUS), px(RADIUS));
                path.arc_to(radii, px(0.), false, true, on_ring(turned + ARC));
                if let Ok(path) = path.build() {
                    window.paint_path(path, rgb(color::YELLOW));
                    #[cfg(test)]
                    PAINTED.with(|painted| painted.borrow_mut().push(turned));
                }
            },
        )
        .size_full()
        .into_any_element()
    }

    fn next(&self, _: f64) -> Duration {
        Duration::ZERO
    }
}

impl Smoke {
    /// `dot`, with the ring's place on it for a working agent.
    pub(super) fn agent_dot(&self, dot: Div, status: SidebarStatus, row: &str) -> Div {
        let turns = status == SidebarStatus::Working && self.sidebar_look.working_turns;
        div()
            .relative()
            .flex_none()
            .child(dot)
            .when(turns, |place| {
                let key = SharedString::from(format!("working-{row}"));
                place.child(self.motions.slot(key, false, Rc::new(WorkingRing)))
            })
    }
}
