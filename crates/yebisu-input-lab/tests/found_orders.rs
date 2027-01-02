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
    // Found by random runs: each takes more kinds of events than one search.
    (
        Timing::Pad,
        "switch-source open:hosts press:letter turn repeat job lift:letter job-done press:delete",
    ),
    (
        Timing::Queued,
        "open:hosts press:quote turn job repeat turn turn job-done press:delete",
    ),
    (
        Timing::Pad,
        "switch-source press:letter popup popup-gone quiet turn repeat",
    ),
    (
        Timing::Pad,
        "switch-source press:letter turn press:delete turn repeat open:settings drop",
    ),
    (
        Timing::Pad,
        "switch-source press:letter press:delete switch-tab:B resign answer-failed lift:letter acquire repeat",
    ),
    (
        Timing::Queued,
        "switch-source press:letter turn press:delete turn repeat remote-focus:B",
    ),
    (
        Timing::Queued,
        "switch-source press:letter turn repeat turn press:delete turn abandon",
    ),
    (
        Timing::Queued,
        "press:quote remote-focus:B turn switch-source repeat turn press:space",
    ),
    (
        Timing::Queued,
        "switch-tab:B press:quote answer turn switch-tab:A answer-failed turn repeat turn",
    ),
    (
        Timing::Pad,
        "switch-source press:letter turn repeat lift:letter press:prefix press:interrupt",
    ),
    (
        Timing::Stalled,
        "switch-source resize press:letter turn detach soft-letter soft-delete band-control soft-letter",
    ),
    (
        Timing::Stalled,
        "switch-source soft-letter soft-letter accept-part soft-letter soft-delete band-control soft-letter abandon",
    ),
    (
        Timing::Pad,
        "open:hosts press:paste tap-field:1 press:accent detach attach tap-field:0 soft-delete quiet job",
    ),
    (
        Timing::Queued,
        "switch-source press:paste press:letter lift:paste turn repeat turn accept-part press:delete turn repeat remote-focus:B",
    ),
    (
        Timing::Queued,
        "open:find switch-korean press:letter lift:letter turn open:settings turn tap-field:0 press:letter turn close turn press:delete",
    ),
    // Korean with an accent, a job, a menu or a lost connection.
    (
        Timing::Pad,
        "switch-korean press:letter turn lift:letter switch-source press:accent lift:accent soft-delete",
    ),
    (
        Timing::Pad,
        "switch-korean soft-letter soft-letter soft-delete switch-source press:accent lift:accent switch-korean press:letter lift:letter soft-letter",
    ),
    (
        Timing::Fast,
        "switch-korean press:letter turn detach switch-source attach press:delete press:accent tap-paste",
    ),
    (
        Timing::Fast,
        "switch-korean resize soft-letter soft-letter soft-letter soft-delete menu soft-delete",
    ),
    (
        Timing::Queued,
        "switch-korean open:hosts press:letter detach turn attach job tap-paste turn close press:letter",
    ),
    (
        Timing::Queued,
        "switch-korean press:letter detach drop turn redial attach press:letter lift:letter turn acquire frame press:letter turn turn",
    ),
    (
        Timing::Queued,
        "switch-korean open:find press:letter lift:letter turn switch-source press:accent turn press:delete lift:delete turn press:quote lift:quote turn press:option",
    ),
];

/// Steps of UIKit's and the app's own: they name a moment, and not every
/// timing has it.
const OWN: [&str; 3] = ["turn", "quiet", "told:forgets"];

#[test]
fn orders_that_failed_once_arrive() {
    for (found, order) in FOUND {
        let timings = [Timing::Pad, Timing::Queued, Timing::Stalled, Timing::Fast];
        let played = timings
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
