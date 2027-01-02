//! A process for each test. The tape, the practice hosts and the record's clock
//! belong to the process, so hands in one process would have to take turns.
use std::{process::Command, time::Duration};

/// Names the one test a child process runs.
const ALONE: &str = "YEBISU_HAND_ALONE";
/// Far longer than a whole session takes on a busy machine. A hand that hangs must
/// fail.
const STUCK: Duration = Duration::from_secs(600);

/// Runs the test `name` (its path with the crate) again in a process of its
/// own. `true` in that process; in the first one it returns `false` once the
/// other passed.
#[track_caller]
pub(super) fn alone(name: &str) -> bool {
    let name = name.split_once("::").map_or(name, |(_, path)| path);
    if std::env::var(ALONE).is_ok_and(|test| test == name) {
        std::thread::spawn(|| {
            std::thread::sleep(STUCK);
            eprintln!("the hand hangs");
            std::process::abort();
        });
        return true;
    }
    let test = std::env::current_exe().unwrap_or_else(|error| panic!("{error}"));
    let run = Command::new(test)
        .args(["--exact", name, "--nocapture"])
        .env(ALONE, name)
        .output()
        .unwrap_or_else(|error| panic!("{name}: {error}"));
    let said = String::from_utf8_lossy(&run.stdout);
    // Captured like the test's own words, unless it runs with --nocapture.
    eprint!("{}", String::from_utf8_lossy(&run.stderr));
    // A name that no test has runs none of them, and that succeeds too.
    assert!(
        run.status.success() && said.contains("1 passed"),
        "{name} failed on its own:\n{said}"
    );
    false
}
