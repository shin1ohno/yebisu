//! Which designs this lab can draw, for `scripts/ux-lab/tournament.py`.
use std::io::Read as _;

/// Prints `DESIGN {every field of Design::default()}`, `DESIGN null` for a
/// commit without designs, and one `REFUSED {..}` for each line of the file
/// `YEBISU_UX_DESIGNS` that is not a design of this commit: a thousand jobs
/// must not find that out one by one. `YEBISU_UX_SETUP=notice-one:7` adds
/// `SETUP {..}`, that task as a file of `Job::setup` holds it.
#[test]
#[ignore = "UX lab"]
fn describe() {
    let mut designs = String::new();
    if let Ok(path) = std::env::var("YEBISU_UX_DESIGNS") {
        std::fs::File::open(path)
            .and_then(|mut file| file.read_to_string(&mut designs))
            .unwrap_or_else(|e| panic!("designs: {e}"));
    }
    for line in designs.lines() {
        let refused = serde_json::from_str(line).and_then(|design| super::choose(&design));
        if let Err(error) = refused {
            let why = serde_json::json!({ "design": line, "why": error.to_string() });
            println!("REFUSED {why}");
        }
    }
    let default =
        super::choose(&serde_json::Value::Null).unwrap_or_else(|e| panic!("default: {e}"));
    println!("DESIGN {default}");
    if let Ok(wanted) = std::env::var("YEBISU_UX_SETUP") {
        let (task, seed) = wanted.split_once(':').unwrap_or((&wanted, "1"));
        let seed = seed.parse().unwrap_or_else(|e| panic!("seed: {e}"));
        let setup = super::tasks::make(task, seed, 0.0).unwrap_or_else(|| panic!("no task {task}"));
        let setup = serde_json::to_string(&setup).unwrap_or_else(|e| panic!("setup: {e}"));
        println!("SETUP {setup}");
    }
}
