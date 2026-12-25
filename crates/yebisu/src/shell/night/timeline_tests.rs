use super::{
    super::{
        Screen,
        fake::{self, NOW, ZONE},
        tests::{WIDE, bounds, open, tap, window},
    },
    *,
};
use gpui::{TestAppContext, VisualTestContext, rgba};
use yebisu_recall::model::{Gap, GapCause};

fn painted(cx: &mut VisualTestContext, ink: gpui::Rgba) -> Vec<(f32, f32)> {
    let line = bounds(cx, "night-timeline");
    cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.background == ink.into())
            .map(|quad| {
                let left = quad.bounds.origin.x.as_f32() / scale;
                let top = quad.bounds.origin.y.as_f32() / scale;
                (left, top)
            })
            .filter(|(_, top)| *top >= line.top().into() && *top <= line.bottom().into())
            .collect()
    })
}

/// The gap and the busy stretches are where they were in the night.
#[gpui::test]
fn the_line_shows_gaps_and_activity_at_their_time(cx: &mut TestAppContext) {
    let (view, cx, _) = window(cx, WIDE);
    open(&view, cx, Screen::Report);
    tap(cx, "night-fact-1-0");
    let line = bounds(cx, "night-timeline");
    let track = Track::new(fake::at(12), NOW);
    let x = |minutes| {
        f32::from(line.left()) + f32::from(line.size.width) * track.fraction(fake::at(minutes))
    };
    let gaps = painted(cx, rgba((color::YELLOW << 8) | BEHIND));
    assert_eq!(gaps.len(), 1);
    assert!((gaps[0].0 - x(200)).abs() < 1.5, "{gaps:?} {}", x(200));
    // Before the moment shown the bars are the accent's, after it they are not.
    let shown = x(152);
    let before = painted(cx, rgb(color::ACCENT));
    let after = painted(cx, rgb(color::SLATE));
    assert!(before.len() > 50 && after.len() > 10);
    assert!(before.iter().all(|(left, _)| *left <= shown + 1.));
    assert!(after.iter().all(|(left, _)| *left >= shown - 1.));
}

#[test]
fn a_gap_says_when_why_and_how_much() {
    let gap = |lines| Gap {
        cause: GapCause::RecorderDown,
        from: fake::at(10),
        to: fake::at(12),
        lines,
    };
    assert_eq!(
        gap_words(&gap(Some(12)), ZONE),
        "Not recorded 23:40:00 to 23:42:00: the recorder was not running; 12 lines lost"
    );
    assert!(gap_words(&gap(Some(0)), ZONE).ends_with("nothing is missing"));
    assert!(gap_words(&gap(None), ZONE).ends_with("is not known"));
}
