//! Orders in which an earlier version of the core failed, found by searches.
//! Each one runs to its end and is probed after every step.
use yebisu_input_lab::{
    app::App,
    fresh::Fresh,
    sim::{Event, Sim},
    step::{Reset, Step},
    uikit::Timing,
    web,
};

const FOUND: &[(Timing, &str)] = &[
    // The held letter repeats into the surface that opened.
    (
        Timing::AtOnce,
        "switch-source press:letter press:second turn accept-part open:find repeat",
    ),
    // The rest of an old composition, committed in parts.
    (
        Timing::Pad,
        "switch-source press:letter lift:letter turn press:letter open:find quiet \
         remark",
    ),
    // As recorded on an iPad: text comes after the press, from a queue of
    // UIKit's own. A composition left and entered again, one that goes on
    // for another place, and commits in parts.
    (
        Timing::Pad,
        "press:open:find switch-source press:letter lift:letter turn press:letter open:settings quiet \
         remark close",
    ),
    (
        Timing::Pad,
        "switch-source press:letter lift:letter press:letter open:settings quiet remark",
    ),
    (
        Timing::Pad,
        "switch-source press:letter lift:letter press:letter turn turn accept-part press:open:find",
    ),
    (
        Timing::Pad,
        "press:open:find switch-source press:letter lift:letter open:settings quiet tap-field:0 \
         press:letter close",
    ),
    (
        Timing::Pad,
        "press:open:find press:accent open:settings close open:settings",
    ),
    // Control-C and what was typed around it.
    (Timing::Announced, "press:interrupt press:letter"),
    (Timing::Announced, "open:find press:interrupt press:escape"),
    (
        Timing::Announced,
        "switch-source press:interrupt press:letter",
    ),
    (
        Timing::Announced,
        "switch-source press:letter lift:letter turn turn press:return turn press:interrupt",
    ),
    // A key repeats while its press waits.
    (
        Timing::Announced,
        "switch-source open:settings tap-field:0 press:letter turn turn close press:second repeat",
    ),
    // A paste and a letter that both waited.
    (
        Timing::Queued,
        "switch-source open:settings tap-field:0 press:letter lift:letter turn turn close \
         press:paste told:forgets press:letter",
    ),
    // The rest of a composition is not the key a latch waits for.
    (
        Timing::AtOnce,
        "switch-source soft-letter soft-letter band-control accept-part",
    ),
    (
        Timing::AtOnce,
        "switch-source open:find press:letter lift:letter turn close press:letter lift:letter turn \
         told:forgets band-control accept-part",
    ),
    // Repeats of a key whose place was left, and the press after them.
    (
        Timing::Announced,
        "switch-source press:letter turn turn open:settings turn tap-field:0 repeat press:second",
    ),
    (
        Timing::Announced,
        "press:accent lift:accent turn press:letter turn turn turn open:settings tap-field:0 repeat \
         lift:letter turn press:accent",
    ),
];

/// Steps of UIKit's own: they name a moment, and not every timing has it.
const OWN: [&str; 3] = ["turn", "quiet", "told:forgets"];

#[test]
fn orders_that_failed_once_arrive() {
    for (found, order) in FOUND {
        for timing in [
            Timing::AtOnce,
            Timing::Pad,
            Timing::Queued,
            Timing::Announced,
        ] {
            play(timing, order, timing == *found);
        }
    }
}

/// `whole`: every step a person or the host does has to be possible.
fn play(timing: Timing, order: &str, whole: bool) {
    let mut sim = Sim::<Fresh>::new(App::default(), timing);
    for word in order.split_whitespace() {
        let Some(step) = web::step(word) else {
            panic!("no step {word}");
        };
        // The app's block and the frame come before the next thing a person
        // does.
        for own in [
            Step::Quiet,
            Step::Quiet,
            Step::Turn,
            Step::Turn,
            Step::Told(Reset::Forgets),
        ] {
            let steps = sim.steps();
            if steps.contains(&step) || !steps.contains(&own) {
                continue;
            }
            for event in sim.apply(own) {
                assert!(
                    !matches!(event, Event::Fault(_)),
                    "{timing:?} {order}: {own:?} before {word}: {event:?}"
                );
            }
        }
        if !sim.steps().contains(&step) {
            assert!(
                OWN.contains(&word) || !whole,
                "{timing:?} {order}: {word} is not possible"
            );
            if OWN.contains(&word) {
                continue;
            }
            return;
        }
        for event in sim.apply(step) {
            assert!(
                !matches!(event, Event::Fault(_)),
                "{timing:?} {order}: {word}: {event:?}"
            );
        }
        assert_eq!(sim.probe(), [], "{timing:?} {order}: after {word}");
    }
}
