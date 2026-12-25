//! The whole recording as one line: when it was busy, where it has gaps,
//! what is not on this iPad, and the moment shown. A finger or the pointer
//! drags the moment; away from the line it drags finer (`scrub.rs`).
use super::{
    cover::Area,
    lanes::paint_axis,
    scrub::{Track, bars},
    words,
};
use crate::{
    app::Smoke,
    recordings::play::{HoleWhy, Timeline},
    shell::style::{color, metric},
};
use gpui::{
    AnyElement, BorderStyle, Bounds, Context, DispatchPhase, HitboxBehavior, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Role, TouchDragEvent, TouchPhase, Window,
    canvas, div, fill, outline, point, prelude::*, px, rgb, rgba, size,
};
use std::{cell::Cell, rc::Rc, sync::Arc};
use yebisu_recall::model::Moment;

/// The height that takes a finger: more than a touch target, for this is
/// where the thumb stays.
pub(super) const HEIGHT: f32 = 56.;
pub(super) const AXIS: f32 = 20.;
/// The bars' height inside it.
const BARS: f32 = 36.;
const BAR: f32 = 2.;
const BAR_STEP: f32 = 3.;
const HANDLE: f32 = 3.;
const KNOB: f32 = 12.;
/// The alpha of a stretch behind the bars.
const BEHIND: u32 = 0x40;

impl Smoke {
    pub(super) fn player_timeline(&self, area: Area, cx: &mut Context<Self>) -> AnyElement {
        let view = &self.shell.night;
        let Some(player) = view.player() else {
            return div().into_any_element();
        };
        let height = HEIGHT + AXIS;
        let (Some(track), Some(at)) = (player.track(), player.at()) else {
            return div().h(px(height)).flex_shrink_0().into_any_element();
        };
        let zone = view.zone;
        let timeline = player.timeline.clone();
        let rail = Rc::clone(&player.rail);
        let label = format!(
            "Time line from {} to {}, now at {}",
            zone.clock(track.from),
            zone.clock(track.to),
            zone.seconds(at)
        );
        div()
            .h(px(height))
            .flex_shrink_0()
            .px(px(area.side()))
            .flex()
            .flex_col()
            .child(
                div()
                    .id("night-timeline")
                    .debug_selector(|| "night-timeline".into())
                    .role(Role::Slider)
                    .aria_label(label)
                    .relative()
                    .w_full()
                    .h(px(HEIGHT))
                    .child(track_canvas(timeline, track, at, rail, cx))
                    .children(crate::qa_ax::mark(
                        crate::qa_ax::ids::PLAYER_TIMELINE,
                        "Time line",
                    )),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| paint_axis(track, zone, bounds, window, cx),
                )
                .w_full()
                .h(px(AXIS)),
            )
            .into_any_element()
    }

    /// A finger on the line: UIKit sends its drag as touch phases, not as a
    /// pointer. A plain tap arrives as a start and an end.
    fn scrub_touch(&mut self, event: &TouchDragEvent, cx: &mut Context<Self>) {
        let (x, y) = (event.position.x.into(), event.position.y.into());
        self.with_player(cx, |player| {
            if player.drag.is_none() && event.phase != TouchPhase::Cancelled {
                player.grab(event.start_position.x.into());
            }
            match event.phase {
                TouchPhase::Started => {}
                TouchPhase::Moved => player.drag_to(x, y),
                TouchPhase::Ended => {
                    player.drag_to(x, y);
                    player.let_go();
                }
                TouchPhase::Cancelled => player.give_up(),
            }
        });
    }
}

fn track_canvas(
    timeline: Option<Arc<Timeline>>,
    track: Track,
    at: Moment,
    rail: Rc<Cell<Option<Bounds<Pixels>>>>,
    cx: &mut Context<Smoke>,
) -> AnyElement {
    let owner = cx.entity().downgrade();
    canvas(
        move |bounds, window, _| {
            rail.set(Some(bounds));
            window.insert_hitbox(bounds, HitboxBehavior::Normal)
        },
        move |bounds, hitbox, window, _| {
            paint_track(timeline.as_deref(), track, at, bounds, window);
            let touched = owner.clone();
            let touch = hitbox.clone();
            window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                // Where the finger came down counts: a drag goes on outside.
                if phase != DispatchPhase::Bubble
                    || !touch.is_hovered_at(event.start_position, window)
                {
                    return;
                }
                window.prevent_default();
                cx.stop_propagation();
                let _ = touched.update(cx, |this, cx| this.scrub_touch(event, cx));
            });
            let pressed = owner.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble
                    || event.button != MouseButton::Left
                    || !hitbox.is_hovered_at(event.position, window)
                {
                    return;
                }
                cx.stop_propagation();
                let _ = pressed.update(cx, |this, cx| {
                    this.with_player(cx, |player| player.grab(event.position.x.into()));
                });
            });
            // Both also outside the line, while it is dragged.
            let moved = owner.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture
                    || event.pressed_button != Some(MouseButton::Left)
                {
                    return;
                }
                let _ = moved.update(cx, |this, cx| {
                    if this.scrubbing() {
                        this.with_player(cx, |player| {
                            player.drag_to(event.position.x.into(), event.position.y.into());
                        });
                    }
                });
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                    return;
                }
                let _ = owner.update(cx, |this, cx| {
                    if this.scrubbing() {
                        this.with_player(cx, |player| {
                            player.drag_to(event.position.x.into(), event.position.y.into());
                            player.let_go();
                        });
                    }
                });
            });
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

impl Smoke {
    fn scrubbing(&self) -> bool {
        self.shell
            .night
            .player()
            .is_some_and(|player| player.drag.is_some())
    }
}

fn paint_track(
    timeline: Option<&Timeline>,
    track: Track,
    at: Moment,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    let middle = bounds.center().y;
    let base = middle + px(BARS / 2.);
    window.paint_quad(fill(
        Bounds::new(
            point(bounds.left(), base),
            size(bounds.size.width, px(metric::LINE)),
        ),
        rgb(color::SEPARATOR),
    ));
    let stretch = |from: Moment, to: Moment| {
        let left = bounds.size.width * track.fraction(from);
        let right = bounds.size.width * track.fraction(to);
        Bounds::new(
            point(bounds.left() + left, middle - px(BARS / 2.)),
            size((right - left).max(px(BAR)), px(BARS)),
        )
    };
    if let Some(timeline) = timeline {
        for hole in timeline.holes.iter() {
            let ink = match hole.why {
                HoleWhy::Fetching => color::SLATE,
                HoleWhy::Missing | HoleWhy::Unreadable => color::MUTED,
            };
            window.paint_quad(fill(stretch(hole.from, hole.to), rgba((ink << 8) | BEHIND)));
        }
        for gap in timeline.gaps.iter() {
            let block = stretch(gap.from, gap.to);
            window.paint_quad(fill(block, rgba((color::YELLOW << 8) | BEHIND)));
            window.paint_quad(outline(block, rgb(color::YELLOW), BorderStyle::Dashed));
        }
        let columns = (f32::from(bounds.size.width) / BAR_STEP).max(0.) as usize;
        let sent: Vec<u32> = timeline
            .buckets
            .iter()
            .map(|part| u32::try_from(part.bytes).unwrap_or(u32::MAX))
            .collect();
        let shown = bounds.size.width * track.fraction(at);
        for (column, share) in bars(&sent, columns).into_iter().enumerate() {
            if share <= 0. {
                continue;
            }
            let left = px(column as f32 * BAR_STEP);
            let high = px((share * BARS).max(BAR));
            window.paint_quad(fill(
                Bounds::new(
                    point(bounds.left() + left, base - high),
                    size(px(BAR), high),
                ),
                rgb(if left <= shown {
                    color::ACCENT
                } else {
                    color::SLATE
                }),
            ));
        }
    }
    let x = bounds.left() + bounds.size.width * track.fraction(at);
    let x = x.clamp(bounds.left(), bounds.right() - px(HANDLE));
    window.paint_quad(fill(
        Bounds::new(
            point(x - px(HANDLE / 2.), bounds.top() + px(KNOB / 2.)),
            size(px(HANDLE), bounds.size.height - px(KNOB)),
        ),
        rgb(color::TEXT),
    ));
    window.paint_quad(
        fill(
            Bounds::new(
                point(x - px(KNOB / 2.), bounds.top()),
                size(px(KNOB), px(KNOB)),
            ),
            rgb(color::TEXT),
        )
        .corner_radii(px(KNOB / 2.)),
    );
}

/// What a report calls a gap, for the line under the player's time.
pub(super) fn gap_words(gap: &yebisu_recall::model::Gap, zone: words::Zone) -> String {
    let lost = match gap.lines {
        Some(0) => "nothing is missing".to_owned(),
        Some(lines) => format!("{lines} lines lost"),
        None => "how much was lost is not known".into(),
    };
    format!(
        "Not recorded {} to {}: {}; {lost}",
        zone.seconds(gap.from),
        zone.seconds(gap.to),
        words::why_missing(gap.cause)
    )
}

#[cfg(test)]
#[path = "timeline_tests.rs"]
mod tests;
