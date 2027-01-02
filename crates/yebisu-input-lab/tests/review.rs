//! Orders from an independent review of the core that the searches called clean
//! before the model had the recorded behaviour of UIKit. Each stands for the
//! findings whose numbers it has, and runs to its end.
use yebisu_input_lab::{
    app::App,
    fresh::Fresh,
    sim::{Event, Sim},
    step::{Step, Tongue},
    uikit::Timing,
    web,
};

struct Order {
    findings: &'static str,
    timing: Timing,
    set: fn(&mut App),
    steps: &'static str,
    /// More letters than a search types.
    long: bool,
}

const fn order(findings: &'static str, steps: &'static str) -> Order {
    Order {
        findings,
        timing: Timing::Pad,
        set: |_| {},
        steps,
        long: false,
    }
}

const fn with(findings: &'static str, set: fn(&mut App), steps: &'static str) -> Order {
    Order {
        set,
        ..order(findings, steps)
    }
}

const fn on(findings: &'static str, timing: Timing, steps: &'static str) -> Order {
    Order {
        timing,
        ..order(findings, steps)
    }
}

const FILLED: fn(&mut App) = |app| app.filled = true;
const PINYIN: fn(&mut App) = |app| app.tongue = Tongue::Pinyin;
const ZHUYIN: fn(&mut App) = |app| app.tongue = Tongue::Zhuyin;
const ALT: fn(&mut App) = |app| app.option_is_alt = true;
const COMMAND: fn(&mut App) = |app| app.command_is_control = true;

const ORDERS: &[Order] = &[
    // Korean on its way takes text of the field that opened.
    with(
        "1 16 24 33",
        FILLED,
        "switch-korean press:letter lift:letter press:letter open:search quiet",
    ),
    with(
        "1 24 33",
        FILLED,
        "switch-korean open:hosts press:letter lift:letter press:letter tap-field:1 quiet",
    ),
    // A Delete on its way does.
    with(
        "35",
        FILLED,
        "switch-korean press:letter turn press:delete open:search turn quiet",
    ),
    // A dead key and Space.
    order(
        "13 22",
        "press:accent lift:accent press:space lift:space press:letter",
    ),
    order(
        "13 22",
        "open:find press:accent lift:accent press:space lift:space press:letter",
    ),
    // Pinyin's comma accepts the word as its place is left.
    with(
        "14",
        PINYIN,
        "switch-source press:letter lift:letter turn press:comma open:find quiet",
    ),
    // Typed fast, a syllable stays whole.
    Order {
        long: true,
        ..on(
            "15",
            Timing::Fast,
            "switch-korean press:letter lift:letter turn press:letter lift:letter turn \
             press:letter lift:letter turn press:letter lift:letter press:letter lift:letter turn \
             quiet press:letter lift:letter turn",
        )
    },
    // An accent stays where it was typed.
    order("17", "press:accent lift:accent popup press:letter"),
    order(
        "34",
        "press:accent lift:accent told:forgets drop redial frame press:letter",
    ),
    on(
        "34",
        Timing::Queued,
        "press:accent lift:accent turn drop redial frame turn press:letter turn",
    ),
    order(
        "31 44",
        "open:find press:accent lift:accent close told:forgets open:find press:arrow",
    ),
    order(
        "36",
        "open:find press:accent lift:accent told:forgets close open:find press:return",
    ),
    order(
        "36",
        "popup press:accent lift:accent told:forgets popup-gone popup press:return",
    ),
    // Pinyin's gaps stay in its marked text.
    with(
        "18",
        PINYIN,
        "switch-source press:letter lift:letter turn press:letter lift:letter turn open:find quiet",
    ),
    with(
        "18",
        PINYIN,
        "switch-source press:letter lift:letter turn press:letter lift:letter turn press:open:find quiet",
    ),
    with(
        "19",
        ZHUYIN,
        "switch-source press:letter press:escape quiet",
    ),
    order("20", "press:accent lift:accent press:letter repeat repeat"),
    // A dead key that was used as a key.
    order("23", "band-control press:accent lift:accent press:letter"),
    with("23", ALT, "press:alt-dead lift:alt-dead press:letter"),
    // One Delete behind a space is one.
    order(
        "25",
        "switch-source press:space press:delete lift:delete turn turn press:letter",
    ),
    order(
        "26",
        "switch-source press:space press:delete lift:delete popup quiet",
    ),
    order(
        "27",
        "switch-source press:space press:delete turn turn lift:delete",
    ),
    // A key that waited stays the key it was.
    order("28 39", "soft-letter band-control press:letter popup quiet"),
    order(
        "28 39",
        "dictate band-control press:delete remote-focus:B quiet",
    ),
    order("29", "soft-letter press:option popup quiet"),
    order("29", "soft-letter press:return popup quiet"),
    with("30", COMMAND, "soft-letter press:command popup quiet"),
    // First responder goes while a key waits.
    order("40", "switch-source press:letter press:escape resign quiet"),
    order("40", "switch-source press:letter press:return resign quiet"),
    order(
        "40",
        "switch-source press:letter press:interrupt resign quiet",
    ),
    order(
        "42",
        // A repeat into the field, which UIKit does not make once it was told
        // (F60).
        "switch-source press:letter lift:letter turn press:delete lift:delete press:letter open:find \
         quiet quiet",
    ),
    // State that looks as if nothing needed it.
    // The latch ends the word now, so that nothing is left to be accepted.
    order(
        "48",
        "switch-source press:letter lift:letter turn band-control press:letter turn",
    ),
    order(
        "51",
        "switch-source press:letter turn press:delete lift:delete popup popup-gone quiet press:return",
    ),
    on(
        "51",
        Timing::Fast,
        "switch-korean press:letter lift:letter press:letter press:delete lift:letter lift:delete \
         press:letter turn turn turn press:delete open:find quiet",
    ),
    // Found by walks at random through the same review.
    order("walk", "soft-letter press:option remote-focus:B"),
    order(
        "walk",
        "soft-letter band-control press:return remote-focus:B",
    ),
    order("walk", "popup press:accent popup-gone switch-source popup"),
    order("walk", "switch-source press:letter popup resign popup-gone"),
    order(
        "walk",
        "soft-letter press:interrupt remote-focus:B remote-focus:A quiet repeat",
    ),
    order("walk", "band-control resign press:accent"),
    order("walk", "switch-source press:letter press:return resign"),
    on(
        "walk",
        Timing::Stalled,
        "soft-letter drop press:open:find press:return",
    ),
    on(
        "walk",
        Timing::Stalled,
        "switch-source press:letter popup press:return popup-gone",
    ),
];

/// Steps of UIKit's and the app's own: they name a moment, and the core need
/// not have asked for one.
const OWN: [&str; 3] = ["turn", "quiet", "told:forgets"];

/// What goes wrong in `order`, or which step a person cannot take in it.
fn play(order: &Order) -> Vec<String> {
    let mut app = App::default();
    (order.set)(&mut app);
    let mut sim = Sim::<Fresh>::new(app, order.timing);
    let mut wrong = Vec::new();
    for word in order.steps.split_whitespace() {
        let Some(step) = web::step(word) else {
            panic!("no step {word}");
        };
        // What UIKit and the app do by themselves comes before the next thing a
        // person does.
        for _ in 0..6 {
            let steps = sim.steps();
            let own = [Step::Quiet, Step::Turn];
            let next = own.into_iter().find(|own| steps.contains(own));
            if let Some(own) = next.filter(|_| !steps.contains(&step) && !OWN.contains(&word)) {
                apply(&mut sim, own, &format!("before {word}"), &mut wrong);
            }
        }
        if !sim.steps().contains(&step) && !(order.long && step.is_by_hand()) {
            if !OWN.contains(&word) {
                wrong.push(format!("{word} is not possible"));
            }
            continue;
        }
        apply(&mut sim, step, word, &mut wrong);
    }
    wrong.extend(
        sim.probe()
            .iter()
            .map(|fault| format!("afterwards: {}", fault.name())),
    );
    wrong
}

fn apply(sim: &mut Sim<Fresh>, step: Step, word: &str, wrong: &mut Vec<String>) {
    for event in sim.apply(step) {
        if let Event::Fault(fault) = event {
            wrong.push(format!("{word}: {}", fault.name()));
        }
    }
}

#[test]
fn the_orders_of_the_review_arrive() {
    let wrong: Vec<_> = ORDERS
        .iter()
        .map(|order| (order, play(order)))
        .filter(|(_, wrong)| !wrong.is_empty())
        .map(|(order, wrong)| {
            format!(
                "{} {:?} {}: {wrong:?}",
                order.findings, order.timing, order.steps
            )
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "{} of {}: {wrong:#?}",
        wrong.len(),
        ORDERS.len()
    );
}

/// Steps the lab knows, so that a test names what it means.
#[test]
fn every_step_has_a_name() {
    for order in ORDERS {
        for word in order.steps.split_whitespace() {
            assert!(
                web::step(word).is_some_and(|step: Step| !step.kind().is_empty()),
                "{word}"
            );
        }
    }
}
