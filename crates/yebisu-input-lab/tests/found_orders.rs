//! Orders in which an earlier version of the core failed, found by searches.
//! Each one runs to its end and is probed after every step.
use yebisu_input_lab::{
    app::App,
    fresh::Fresh,
    sim::{Event, Sim},
    uikit::Timing,
    web,
};

const FOUND: &[(Timing, &str)] = &[
    // The held letter repeats into the surface that opened.
    (
        Timing::AtOnce,
        "switch-source press:letter press:second turn accept-part open:find repeat",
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
    // Part of an old composition reaches the place that came after it.
    (
        Timing::Announced,
        "press:open:find switch-source close press:letter lift:letter turn press:letter \
         lift:open:find turn press:open:find turn turn turn accept-part",
    ),
    // A key repeats while its press waits.
    (
        Timing::Queued,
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
        "press:accent turn press:letter turn turn turn open:settings tap-field:0 repeat \
         lift:letter turn press:accent",
    ),
];

#[test]
fn orders_that_failed_once_arrive() {
    for (timing, order) in FOUND {
        let mut sim = Sim::<Fresh>::new(App::default(), *timing);
        for word in order.split_whitespace() {
            let Some(step) = web::step(word) else {
                panic!("no step {word}");
            };
            assert!(
                sim.steps().contains(&step),
                "{order}: {word} is not possible"
            );
            for event in sim.apply(step) {
                assert!(
                    !matches!(event, Event::Fault(_)),
                    "{order}: {word}: {event:?}"
                );
            }
            assert_eq!(sim.probe(), [], "{order}: after {word}");
        }
    }
}
