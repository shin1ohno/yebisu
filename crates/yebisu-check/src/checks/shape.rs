//! What one value looks like: an image by its sides, a text by its one emoji.
use super::{Fact, Lack, Pattern, Seen, Verdict, facts::now, words};
use crate::event::{Event, Received};

/// A scaled picture is rounded to whole pixels on each side.
const PIXEL: f64 = 1.5;

/// Every image that came has the sides of the screen, in one of the two orientations
/// of the iPad when it was taken.
pub(super) fn image_of_the_screen(seen: &Seen<'_>) -> Verdict {
    let all = seen.before.iter().chain(seen.events);
    let screen = all.rev().find_map(|event| match &event.event {
        Event::Geometry {
            screen: Some(screen),
            ..
        } => Some((f64::from(screen.w), f64::from(screen.h))),
        _ => None,
    });
    let images: Vec<(u64, u32, u32)> = seen
        .events
        .iter()
        .filter_map(|event| match &event.event {
            Event::Received {
                what: Received::Image { width, height, .. },
                ..
            } => Some((event.seq, *width, *height)),
            _ => None,
        })
        .collect();
    let (Some((w, h)), false) = (screen, images.is_empty()) else {
        return Verdict::Pending;
    };
    for (seq, width, height) in images {
        let (width, height) = (f64::from(width), f64::from(height));
        let like = |w: f64, h: f64| (width * h / w - height).abs() <= PIXEL.max(width / w);
        if !like(w, h) && !like(h, w) {
            return Verdict::fail(
                format!("the image is {width} x {height}, the screen {w} x {h}"),
                [seq],
            );
        }
    }
    Verdict::Pass
}

/// Whether `text` is one emoji out of several signs, joined.
fn is_joined(text: &str) -> bool {
    let parts: Vec<&str> = text.split('\u{200d}').collect();
    let sign = |part: &&str| {
        let mut signs = part.chars();
        let first = signs
            .next()
            .is_some_and(|char| char.len_utf16() == 2 || matches!(char, '\u{2600}'..='\u{27bf}'));
        first && signs.all(|char| matches!(char, '\u{fe0f}' | '\u{1f3fb}'..='\u{1f3ff}'))
    };
    parts.len() > 1 && parts.iter().all(sign)
}

pub(super) fn joined_emoji(seen: &Seen<'_>, fact: &Fact, given: &Pattern) -> Verdict {
    if seen.first(given).is_none() {
        return Verdict::Pending;
    }
    match now(seen, fact).as_ref().and_then(|value| value.as_str()) {
        Some(text) if is_joined(text) => Verdict::Pass,
        // The hand may still be at it.
        _ => Verdict::Pending,
    }
}

pub(super) fn lack(seen: &Seen<'_>, fact: &Fact, given: &Pattern) -> Lack {
    match (seen.first(given), now(seen, fact)) {
        (None, _) => Lack::of(given),
        (Some(_), Some(found)) => Lack::Effect(format!("{} is {found}", words(fact))),
        (Some(_), None) => Lack::Unknown,
    }
}
