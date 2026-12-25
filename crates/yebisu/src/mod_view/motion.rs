//! What moves in a mod's view: `loop(property, …)` as gpui-kit's shell at the
//! pinned host records it, with its curve and clock. A looping node keeps its
//! place in the region, and the motion layer (`crate::motion`) draws it there
//! by itself, so a step builds that node and nothing else (issue 1759).
//!
//! Its neighbours keep theirs too: a looped width or height changes the node
//! alone. A `transition` is taken and shown finished: the new value at once,
//! as Reduce Motion shows it.
use super::{
    Error, Result,
    draw::{Painter, Room},
    scene::SceneNode,
};
use crate::motion::Moving;
use gpui::{AnyElement, App, Div, Pixels, Size, Stateful, Window, prelude::*, px};
use std::time::Duration;
use yebisu_mod_wire as wire;

pub(crate) const LOOP: &str = "loop";
pub(crate) const TRANSITION: &str = "transition";
/// Between two steps of a loop: about 30 a second, as in Herdr's own app.
const STEP: Duration = Duration::from_millis(33);
/// No loop turns faster (gpui-kit's own minimum), in milliseconds.
const MIN_PERIOD: f64 = 100.;
/// No loop goes further, in points: a region is far smaller.
const MAX_VALUE: f64 = 10_000.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Property {
    Opacity,
    Width,
    Height,
    Left,
    Top,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Easing {
    Linear,
    In,
    Out,
    InOut,
}

/// A property that swings from one value to another and back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Loop {
    pub(crate) property: Property,
    from: f64,
    to: f64,
    period: f64,
    easing: Easing,
}

impl Loop {
    /// `[property, from, to, period, easing]`.
    pub(super) fn parse(args: &[wire::Argument]) -> Result<Self> {
        use wire::Argument::{Number, Text};
        let refused = || Error::StyleArgument(LOOP.into());
        let [
            Text(name),
            Number(from),
            Number(to),
            Number(period),
            Text(easing),
        ] = args
        else {
            return Err(refused());
        };
        let property = property(name).ok_or_else(refused)?;
        let within = |value: &f64| value.abs() <= MAX_VALUE;
        // A NaN is within nothing.
        if !(within(from) && within(to) && *period >= MIN_PERIOD && period.is_finite()) {
            return Err(refused());
        }
        Ok(Self {
            property,
            from: *from,
            to: *to,
            period: *period,
            easing: match easing.as_str() {
                "linear" => Easing::Linear,
                "ease-in" => Easing::In,
                "ease-out" => Easing::Out,
                _ => Easing::InOut,
            },
        })
    }

    /// The value after `ms`: there in the first half of a period, back in the
    /// second.
    pub(crate) fn value(&self, ms: f64) -> f32 {
        let phase = ms.rem_euclid(self.period) / self.period;
        let way = if phase < 0.5 {
            phase * 2.
        } else {
            2. - phase * 2.
        };
        let eased = match self.easing {
            Easing::Linear => way,
            Easing::In => way.powi(3),
            Easing::Out => 1. - (1. - way).powi(3),
            Easing::InOut if way < 0.5 => 4. * way.powi(3),
            Easing::InOut => 1. - (2. - 2. * way).powi(3) / 2.,
        };
        (self.from + (self.to - self.from) * eased) as f32
    }
}

fn property(name: &str) -> Option<Property> {
    Some(match name {
        "opacity" => Property::Opacity,
        "width" => Property::Width,
        "height" => Property::Height,
        "left" => Property::Left,
        "top" => Property::Top,
        _ => return None,
    })
}

/// `[property, duration, delay, easing]`: only checked, as nothing moves.
pub(super) fn check_transition(args: &[wire::Argument]) -> Result<()> {
    use wire::Argument::{Number, Text};
    match args {
        [Text(name), Number(_), Number(_), Text(_)] if property(name).is_some() => Ok(()),
        _ => Err(Error::StyleArgument(TRANSITION.into())),
    }
}

/// `element`, which is `node`'s, as its loops have it at `ms`. `at` is where
/// its place already is, so much less it goes to the left and down.
pub(super) fn looped(
    mut element: Stateful<Div>,
    node: &SceneNode,
    ms: f64,
    at: (f32, f32),
) -> Stateful<Div> {
    for motion in &node.loops {
        let value = motion.value(ms);
        element = match motion.property {
            Property::Opacity => element.opacity(value.clamp(0., 1.)),
            Property::Width => element.w(px(value.max(0.))),
            Property::Height => element.h(px(value.max(0.))),
            Property::Left => element.left(px(value - at.0)),
            Property::Top => element.top(px(value - at.1)),
        };
    }
    element
}

/// Looping node `index`, drawn by the motion layer in its own place.
pub(super) struct Looping {
    pub(super) painter: Painter,
    pub(super) index: usize,
    pub(super) room: Room,
}

impl Moving for Looping {
    fn draw(&self, room: Size<Pixels>, ms: f64, _: &mut Window, _: &mut App) -> AnyElement {
        let Some((node, element)) = self.painter.alone(self.index, self.room, ms) else {
            return gpui::Empty.into_any_element();
        };
        // The slot is where the node's own style puts it already.
        let at = (node.style.left.unwrap_or(0.), node.style.top.unwrap_or(0.));
        let element = element.relative().left(px(0.)).top(px(0.));
        let element = element.flex_none().w(room.width).h(room.height);
        let element = looped(element, node, ms, at);
        // A root is never moved by its own insets.
        gpui::div()
            .size_full()
            .flex()
            .flex_col()
            .items_start()
            .child(element)
            .into_any_element()
    }

    fn next(&self, _: f64) -> Duration {
        STEP
    }
}
