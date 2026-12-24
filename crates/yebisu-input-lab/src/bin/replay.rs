//! `cargo run --release -p yebisu-input-lab --bin replay ipad|mac|burst new|old step...`
//!
//! Plays one order, step names as in `web::step`, and prints what arrived,
//! what went wrong and what the state says after each step.
use yebisu_input_lab::{
    app::App, fresh::Fresh, legacy::Legacy, machine::Machine, sim::Sim, uikit::Timing, web,
};

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let word = |at: usize| args.get(at).map(String::as_str).unwrap_or_default();
    let timing = match word(0) {
        "mac" => Timing::Queued,
        "burst" => Timing::Announced,
        _ => Timing::AtOnce,
    };
    let steps = args.get(2..).unwrap_or_default();
    if word(1) == "old" {
        play::<Legacy>(timing, steps);
    } else {
        play::<Fresh>(timing, steps);
    }
}

fn play<M: Machine>(timing: Timing, steps: &[String]) {
    let mut sim = Sim::<M>::new(App::default(), timing);
    for name in steps {
        let Some(step) = web::step(name) else {
            eprintln!("no step {name}");
            return;
        };
        let offered = sim.steps().contains(&step);
        println!("{name}{}", if offered { "" } else { " (not offered)" });
        for event in sim.apply(step) {
            println!("    {event:?}");
        }
        println!(
            "    cursor {:?}, inside {:?}, uikit {:?} {:?}, probe {:?}",
            sim.app.cursor(),
            sim.input.describe(&sim.app),
            sim.uikit.marked,
            sim.uikit.queue,
            sim.probe()
        );
    }
}
