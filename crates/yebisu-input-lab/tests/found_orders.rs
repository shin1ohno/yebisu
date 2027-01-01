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
        Timing::Pad,
        "switch-source press:letter press:second turn accept-part open:find",
    ),
    // The rest of an old composition, committed in parts.
    (
        Timing::Pad,
        "switch-source press:letter lift:letter turn press:letter open:find quiet",
    ),
    // As recorded on an iPad: text comes after the press, from a queue of
    // UIKit's own. A composition left and entered again, one that goes on
    // for another place, and commits in parts.
    (
        Timing::Pad,
        "press:open:find switch-source press:letter lift:letter turn press:letter open:settings quiet close",
    ),
    (
        Timing::Pad,
        "switch-source press:letter lift:letter press:letter open:settings quiet",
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
    (Timing::Stalled, "press:interrupt press:letter"),
    (Timing::Stalled, "open:find press:interrupt press:escape"),
    (
        Timing::Stalled,
        "switch-source press:interrupt press:letter",
    ),
    (
        Timing::Stalled,
        "switch-source press:letter lift:letter turn turn press:return turn press:interrupt",
    ),
    // A key repeats while its press waits.
    (
        Timing::Stalled,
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
        Timing::Pad,
        "switch-source soft-letter soft-letter band-control soft-letter",
    ),
    // Repeats of a key whose place was left, and the press after them.
    (
        Timing::Stalled,
        "switch-source press:letter turn turn open:settings turn tap-field:0 press:second",
    ),
    (
        Timing::Stalled,
        "press:accent lift:accent turn press:letter turn turn turn open:settings tap-field:0 repeat \
         lift:letter turn press:accent",
    ),
    // A word that UIKit ended waited for the paste behind it, which fails.
    (
        Timing::Pad,
        "switch-source press:letter tap-paste resign paste-failed",
    ),
    (
        Timing::Pad,
        "switch-source press:letter tap-paste resign acquire paste-failed",
    ),
];

/// Steps of UIKit's and the app's own: they name a moment, and not every
/// timing has it.
const OWN: [&str; 3] = ["turn", "quiet", "told:forgets"];

#[test]
fn orders_that_failed_once_arrive() {
    for (found, order) in FOUND {
        let played = [Timing::Pad, Timing::Queued, Timing::Stalled]
            .into_iter()
            .filter(|timing| play(*timing, order))
            .count();
        assert!(played > 0, "{found:?} {order} is not possible any more");
    }
}

/// Whether every step a person or the host does was possible.
fn play(timing: Timing, order: &str) -> bool {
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
            if !steps.contains(&step) && steps.contains(&own) {
                apply(&mut sim, own, &format!("{timing:?} {order}: before {word}"));
            }
        }
        if !sim.steps().contains(&step) {
            if OWN.contains(&word) {
                continue;
            }
            return false;
        }
        apply(&mut sim, step, &format!("{timing:?} {order}: {word}"));
        assert_eq!(sim.probe(), [], "{timing:?} {order}: after {word}");
    }
    true
}

fn apply(sim: &mut Sim<Fresh>, step: Step, what: &str) {
    for event in sim.apply(step) {
        assert!(!matches!(event, Event::Fault(_)), "{what}: {event:?}");
    }
}
