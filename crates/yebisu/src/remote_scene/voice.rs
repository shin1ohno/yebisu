//! What VoiceOver can read of the picture: its lines of text, and what can be
//! pressed, by the host's notes about the frame on the screen.
//!
//! Each becomes an element of GPUI with a role, a label and a place, and nothing
//! else: it paints nothing and hears nothing. A press by VoiceOver is GPUI's own
//! click in its middle, so it takes the way of any other press on the picture.
//! They are made only while GPUI says that somebody listens
//! (`Window::is_a11y_active`).
//!
//! On iPadOS nobody does yet: the pinned herdr-uikit has none of the calls by which
//! GPUI's tree gets to UIKit (docs/remote-scene.md, "VoiceOver").
use super::{RemoteSurface, notice::shortened, paint::bounds_of};
use gpui::{AnyElement, Role, Window, div, prelude::*};
use std::collections::BTreeMap;
use yebisu_scene_client::Placement;
use yebisu_scene_wire::{Area, Kinds, Notes};

/// More is not read out; nobody listens to so much.
const MAX_SPOKEN: usize = 400;
/// What may be pressed on more than this part of the window is its ground.
const GROUND: u64 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Spoken {
    pub(super) label: String,
    pub(super) area: Area,
    pub(super) is_button: bool,
}

fn size(area: Area) -> u64 {
    u64::from(area.w) * u64::from(area.h)
}

fn holds(area: Area, x: u32, y: u32) -> bool {
    let within = |start: u16, length: u16, at: u32| {
        (u32::from(start)..u32::from(start) + u32::from(length)).contains(&at)
    };
    within(area.x, area.w, x) && within(area.y, area.h, y)
}

fn middle(area: Area) -> (u32, u32) {
    (
        u32::from(area.x) + u32::from(area.w) / 2,
        u32::from(area.y) + u32::from(area.h) / 2,
    )
}

/// What is under the picture, in the order of reading. A line belongs to the
/// smallest thing around it that can be pressed.
pub(super) fn spoken(notes: &Notes, window: Area) -> Vec<Spoken> {
    let pressable = Kinds::CLICK | Kinds::PRESS;
    let mut buttons: Vec<Area> = notes
        .regions
        .iter()
        .filter(|region| region.kinds.has_any(pressable))
        .map(|region| region.area)
        .filter(|area| size(*area) * GROUND <= size(window))
        .collect();
    buttons.sort_by_key(|area| (size(*area), area.y, area.x));
    buttons.dedup();
    // The smallest are looked through first, and no more than are read out.
    buttons.truncate(MAX_SPOKEN);
    let mut words: BTreeMap<usize, Vec<(Area, String)>> = BTreeMap::new();
    let mut all = Vec::new();
    for line in notes.lines.iter().take(4 * MAX_SPOKEN) {
        let label = shortened(&line.text);
        if label.is_empty() {
            continue;
        }
        let (x, y) = middle(line.area);
        match buttons.iter().position(|button| holds(*button, x, y)) {
            Some(button) => words.entry(button).or_default().push((line.area, label)),
            None => all.push(Spoken {
                label,
                area: line.area,
                is_button: false,
            }),
        }
    }
    for (at, area) in buttons.iter().enumerate() {
        let mut lines = words.remove(&at).unwrap_or_default();
        lines.sort_by_key(|(area, _)| (area.y, area.x));
        let lines: Vec<String> = lines.into_iter().map(|(_, words)| words).collect();
        let label = if lines.is_empty() {
            // An icon. The host does not say what it is.
            "Unnamed button".to_owned()
        } else {
            lines.join(" ")
        };
        all.push(Spoken {
            label,
            area: *area,
            is_button: true,
        });
    }
    all.sort_by_key(|one| (one.area.y, one.area.x));
    all.truncate(MAX_SPOKEN);
    all
}

impl RemoteSurface {
    /// Whether somebody hears what is made here.
    #[cfg_attr(not(test), allow(clippy::unused_self, reason = "tests listen too"))]
    fn is_heard(&self, window: &Window) -> bool {
        #[cfg(test)]
        if self.test_listens {
            return true;
        }
        window.is_a11y_active()
    }

    /// The window in front, for VoiceOver.
    pub(super) fn render_voice(&self, window: &Window) -> Vec<AnyElement> {
        let front = self.screen.front().filter(|_| self.is_heard(window));
        let Some((front, fit)) = front.zip(self.fit.as_ref()) else {
            return Vec::new();
        };
        if self.gate.is_open() || self.sheet_is_shown() {
            return Vec::new();
        }
        let scene = front.scene();
        let place = Placement::new(fit, scene);
        let whole = Area::window(scene.width, scene.height);
        let things = spoken(front.notes(), whole).into_iter().enumerate();
        things
            .map(|(at, one)| {
                let bounds = bounds_of(place.to_window(one.area));
                let role = if one.is_button {
                    Role::Button
                } else {
                    Role::Label
                };
                div()
                    .id(("remote-voice", at))
                    .debug_selector(move || format!("remote-voice-{at}"))
                    .role(role)
                    .aria_label(one.label)
                    .absolute()
                    .left(bounds.origin.x)
                    .top(bounds.origin.y)
                    .w(bounds.size.width)
                    .h(bounds.size.height)
                    .into_any_element()
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "voice_tests.rs"]
mod tests;
