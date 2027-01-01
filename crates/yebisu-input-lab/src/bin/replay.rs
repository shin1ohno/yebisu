//! `cargo run --release -p yebisu-input-lab --bin replay ipad|fast|stall|mac|once new|old step...`
//!
//! Plays one order, step names as in `web::step`, and prints what arrived,
//! what went wrong and what the state says after each step. With
//! YEBISU_LAB_STATE set it prints the whole state of the input code too.
//! YEBISU_LAB_TONGUE=pinyin or zhuyin composes in Chinese. With YEBISU_LAB_ALT
//! set Option is Alt, and with YEBISU_LAB_TIGHT the window has no room for the
//! terminal beside the keyboard.
use yebisu_input_lab::{
    app::App, fresh::Fresh, legacy::Legacy, machine::Machine, sim::Sim, step::Tongue,
    uikit::Timing, web,
};

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let word = |at: usize| args.get(at).map(String::as_str).unwrap_or_default();
    let timing = match word(0) {
        "mac" => Timing::Queued,
        "fast" => Timing::Fast,
        "stall" => Timing::Stalled,
        "once" => Timing::AtOnce,
        _ => Timing::Pad,
    };
    let steps = args.get(2..).unwrap_or_default();
    if word(1) == "old" {
        play::<Legacy>(timing, steps);
    } else {
        play::<Fresh>(timing, steps);
    }
}

fn play<M: Machine + std::fmt::Debug>(timing: Timing, steps: &[String]) {
    let app = App {
        tongue: match std::env::var("YEBISU_LAB_TONGUE").as_deref() {
            Ok("pinyin") => Tongue::Pinyin,
            Ok("zhuyin") => Tongue::Zhuyin,
            _ => Tongue::Japanese,
        },
        option_is_alt: std::env::var_os("YEBISU_LAB_ALT").is_some(),
        tight: std::env::var_os("YEBISU_LAB_TIGHT").is_some(),
        ..App::default()
    };
    let mut sim = Sim::<M>::new(app, timing);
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
        for token in &sim.ghost.tokens {
            println!(
                "    typed {:?} at {:?}: {:?}",
                token.what, token.spot, token.state
            );
        }
        if !sim.ghost.due.is_empty() {
            println!("    due {:?}", sim.ghost.due);
        }
        if std::env::var_os("YEBISU_LAB_STATE").is_some() {
            println!("    {:?}", sim.input);
        }
    }
}
