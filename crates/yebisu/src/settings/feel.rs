//! How a terminal answers a finger, a trackpad and a wheel: Settings › Input.
//! The two-way choices are stored with the others (`input_options::FIELDS`),
//! the scroll speed as a number here. A missing or unusable value loads the
//! default and never fails the file; the default is not written.
use super::input_options::Field;
use gpui::{ScrollDelta, ScrollEvent};
use serde_json::{Map, Value};

/// How far a scroll moves a terminal, in percent of the finger's own way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ScrollSpeed(u16);

impl Default for ScrollSpeed {
    fn default() -> Self {
        Self(100)
    }
}

impl ScrollSpeed {
    /// The speeds Settings offers; the file may hold any in `RANGE`.
    pub(crate) const OFFERED: [(Self, &'static str); 5] = [
        (Self(50), "0.5×"),
        (Self(75), "0.75×"),
        (Self(100), "1×"),
        (Self(150), "1.5×"),
        (Self(200), "2×"),
    ];
    const RANGE: std::ops::RangeInclusive<f64> = 0.1..=5.;

    pub(crate) fn percent(self) -> u16 {
        self.0
    }

    fn from_factor(factor: f64) -> Option<Self> {
        // A NaN is in no range.
        Self::RANGE
            .contains(&factor)
            .then(|| Self((factor * 100.).round() as u16))
    }

    fn factor(self) -> f64 {
        f64::from(self.0) / 100.
    }

    /// `event` as if the finger, or the wheel, had moved this much less or
    /// more. Scaled before anything is counted, so the parts of a row it
    /// leaves are kept between events like any others.
    pub(crate) fn scaled(self, event: &ScrollEvent) -> ScrollEvent {
        let factor = self.factor() as f32;
        let mut event = event.clone();
        event.delta = match event.delta {
            ScrollDelta::Pixels(delta) => ScrollDelta::Pixels(delta * factor),
            ScrollDelta::Lines(delta) => ScrollDelta::Lines(delta * factor),
        };
        event
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Feel {
    pub scroll_speed: ScrollSpeed,
    /// A tap on the terminal puts the software keyboard away, and the next
    /// one brings it back.
    pub tap_hides_keyboard: bool,
    /// Page Up and Page Down move the history of a pane that has one.
    pub page_keys_scroll: bool,
}

pub(super) const TERMINAL_TAP: Field = Field {
    key: "terminal_tap",
    off: "keep-keyboard",
    on: "hide-keyboard",
    default: false,
    get: |values| values.feel.tap_hides_keyboard,
    set: |values, on| values.feel.tap_hides_keyboard = on,
};

pub(super) const PAGE_KEYS: Field = Field {
    key: "page_keys",
    off: "program",
    on: "scroll",
    default: false,
    get: |values| values.feel.page_keys_scroll,
    set: |values, on| values.feel.page_keys_scroll = on,
};

const SCROLL_SPEED: &str = "terminal_scroll_speed";

pub(super) fn load(document: &Value) -> ScrollSpeed {
    document
        .get(SCROLL_SPEED)
        .and_then(Value::as_f64)
        .and_then(ScrollSpeed::from_factor)
        .unwrap_or_default()
}

pub(super) fn save(document: &mut Map<String, Value>, speed: ScrollSpeed) {
    if speed == ScrollSpeed::default() {
        document.remove(SCROLL_SPEED);
    } else {
        document.insert(SCROLL_SPEED.to_owned(), Value::from(speed.factor()));
    }
}

#[cfg(test)]
#[path = "feel_tests.rs"]
mod tests;
