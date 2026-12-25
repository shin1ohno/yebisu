//! Keys pressed while a dead key waits for its letter.
use yebisu_input_lab::{
    app::App,
    fresh::Fresh,
    ghost::Fault,
    sim::{Event, Sim},
    uikit::Timing,
    web,
};

/// Every fault of `order`, and of what follows it by itself.
fn faults(order: &str, timing: Timing) -> Vec<Fault> {
    let mut sim = Sim::<Fresh>::new(App::default(), timing);
    sim.ghost.accents = true;
    let mut faults = Vec::new();
    for word in order.split(' ') {
        let Some(step) = web::step(word) else {
            panic!("no step {word}");
        };
        assert!(
            sim.steps().contains(&step),
            "{order}: {word} is not possible"
        );
        faults.extend(sim.apply(step).into_iter().filter_map(|event| match event {
            Event::Fault(fault) => Some(fault),
            _ => None,
        }));
    }
    faults.extend(sim.probe());
    faults
}

/// An accent followed by Return already works.
#[test]
fn return_arrives_behind_an_open_accent() {
    for order in [
        "press:accent press:return",
        "open:find press:accent press:return",
    ] {
        assert_eq!(faults(order, Timing::Pad), [], "{order}");
    }
}

/// UIKit gets these keys, because text is marked, and does nothing with them
/// that anybody could see: Escape has no callback at all (docs/uikit-facts.md
/// F34). The person pressed a key and the program never hears of it.
#[test]
#[ignore = "a loss of the present core: recordings are to decide how it is mended"]
fn every_key_arrives_behind_an_open_accent() {
    let mut lost = Vec::new();
    for place in ["", "open:find "] {
        for key in ["escape", "arrow", "control"] {
            let order = format!("{place}press:accent press:{key}");
            let found = faults(&order, Timing::Pad);
            if !found.is_empty() {
                lost.push(format!("{order}: {found:?}"));
            }
        }
    }
    assert!(lost.is_empty(), "{lost:#?}");
}
