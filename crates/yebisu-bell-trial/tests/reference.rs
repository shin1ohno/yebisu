//! The runner against the reference program: the honest one passes, every
//! broken one is caught, and no line of the record can go missing unnoticed.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use yebisu_bell_trial::evidence::{Evidence, Severity};
use yebisu_bell_trial::oracle::judge;
use yebisu_bell_trial::report::{self, Counts};
use yebisu_bell_trial::trial::Bench;
use yebisu_bell_trial::{cases, generate, mutants};

const REFERENCE: &str = env!("CARGO_BIN_EXE_yebisu-bell-reference");
const TRIAL: &str = env!("CARGO_BIN_EXE_yebisu-bell-trial");

fn bench() -> Bench {
    let mut bench = Bench::new(Path::new(REFERENCE), mutants::profile());
    bench.jobs = 4;
    bench
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_honest_program_passes_every_built_in_schedule() {
    let runs = bench().run_all(&cases::all().unwrap()).await.unwrap();
    let counts = Counts::of(&runs);
    assert_eq!(counts.exit(), 0, "{}", report::text(&runs));
    assert_eq!(counts.pass, cases::CASES.len());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_honest_program_passes_random_schedules() {
    let schedules: Vec<_> = (0..24)
        .map(|number| generate::schedule("test", number, true))
        .collect();
    let runs = bench().run_all(&schedules).await.unwrap();
    assert_eq!(Counts::of(&runs).exit(), 0, "{}", report::text(&runs));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_broken_program_is_caught() {
    let missed: Vec<String> = mutants::hunt(Path::new(REFERENCE), 5)
        .await
        .unwrap()
        .into_iter()
        .filter(|caught| !caught.caught)
        .map(|caught| format!("{}: {}", caught.mutant.name, caught.seen))
        .collect();
    assert!(missed.is_empty(), "{missed:#?}");
}

async fn evidence(case: &str) -> Evidence {
    let schedule = cases::named(case).unwrap().unwrap();
    let (judgement, evidence) = bench().run(&schedule).await.unwrap();
    assert_eq!(judgement.worst(), None, "{:?}", judgement.findings);
    evidence
}

/// The strongest statement about the oracle: take any single line away, and
/// the run no longer passes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_line_of_the_record_can_go_missing() {
    for case in [
        "revoked-device",
        "restart-killed",
        "terminal-first",
        "nobody-reads",
    ] {
        let whole = evidence(case).await;
        assert!(whole.record.len() > 10, "{case}");
        for index in 0..whole.record.len() {
            let mut less = whole.clone();
            let line = less.record.remove(index);
            // Around a restart Apple's last answers may be lost for good.
            if case == "restart-killed" && line.event() == "push_result" {
                continue;
            }
            // Without this the gap in `seq` alone would give it away.
            for (seq, line) in less.record.iter_mut().enumerate() {
                line.fields["seq"] = Value::from(seq);
            }
            assert_eq!(
                judge(&less).worst(),
                Some(Severity::Fault),
                "{case}: nobody missed {}",
                line.fields
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_line_of_the_record_can_be_invented_or_changed() {
    let whole = evidence("two-devices-one-instant").await;
    for index in 0..whole.record.len() {
        let event = whole.record[index].event().to_owned();
        let mut more = whole.clone();
        let copy = more.record[index].clone();
        more.record.insert(index, copy);
        for (seq, line) in more.record.iter_mut().enumerate() {
            line.fields["seq"] = Value::from(seq);
        }
        let judgement = judge(&more);
        // A second start, stop, answer or push line may be an attempt more.
        let repeatable = [
            "start",
            "stop",
            "push_sent",
            "push_result",
            "answer_received",
            "answer_decided",
        ];
        assert!(
            judgement.worst() == Some(Severity::Fault) || repeatable.contains(&event.as_str()),
            "a second {event} line went unnoticed"
        );
        for name in [
            "question", "device", "push", "request", "by", "result", "status",
        ] {
            let mut other = whole.clone();
            let fields = &mut other.record[index].fields;
            if fields.get(name).is_none() {
                continue;
            }
            fields[name] = match &fields[name] {
                Value::Number(_) => Value::from(599),
                _ => Value::from("00000000000000000000000000000000"),
            };
            assert!(
                judge(&other).worst() == Some(Severity::Fault),
                "a wrong {name} in a {event} line went unnoticed"
            );
        }
    }
}

/// What the agents received decides, not what the program says.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn swapped_answers_are_wrong() {
    let mut swapped = evidence("same-text-two-agents").await;
    let first = std::mem::take(&mut swapped.asks[0].output);
    swapped.asks[0].output = std::mem::replace(&mut swapped.asks[1].output, first);
    let judgement = judge(&swapped);
    assert_eq!(judgement.worst(), Some(Severity::Wrong));
    assert!(judgement.has("wrong_answer"));
}

fn trial(arguments: &[&str]) -> (Option<i32>, String) {
    let output = Command::new(TRIAL).args(arguments).output().unwrap();
    let text = [output.stdout, output.stderr].concat();
    (output.status.code(), String::from_utf8(text).unwrap())
}

#[test]
fn a_sealed_run_shows_counts_and_a_commitment_only() {
    let directory = std::env::temp_dir().join(format!("ybt-test-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let seed = directory.join("seed");
    std::fs::write(&seed, "a secret seed of enough length\n").unwrap();
    let profile = directory.join("profile.json");
    std::fs::write(&profile, serde_json::to_vec(&mutants::profile()).unwrap()).unwrap();
    let (seed, profile) = (seed.to_str().unwrap(), profile.to_str().unwrap());
    let run = [
        "generate",
        "--seed-file",
        seed,
        "--count",
        "3",
        "--bell",
        REFERENCE,
        "--profile",
        profile,
        "--sealed",
    ];
    let (code, text) = trial(&run);
    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.starts_with("sealed: pass 3, fault 0, wrong 0"),
        "{text}"
    );
    // printf 'a secret seed of enough length' | sha256sum
    let commitment = "f52a10998adb94f8689446efa95da92e3556fc69a0c9b8f251797d6dd950693f";
    assert!(text.contains(commitment), "{text}");
    for word in ["random-", "q1", "secret", "ask", "press"] {
        assert!(!text.contains(word), "{word} in {text}");
    }
    for extra in ["--keep", "--json", "--evidence", "--out"] {
        let mut asks: Vec<&str> = run.to_vec();
        asks.push(extra);
        if extra != "--keep" {
            asks.push("/nowhere");
        }
        assert_eq!(trial(&asks).0, Some(3), "{extra}");
    }
    std::fs::remove_dir_all(&directory).unwrap();
}

/// An interrupted run must not leave programs behind that hold ports and sockets.
#[test]
fn an_interrupted_run_leaves_nothing_behind() {
    let work = std::env::temp_dir().join(format!("ybt-stop-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    let mut run = Command::new(TRIAL)
        .args(["run", "--bell", REFERENCE, "--case", "expiry", "--work"])
        .arg(&work)
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let entries = || std::fs::read_dir(&work).unwrap().count();
    let begin = std::time::Instant::now();
    while entries() == 0 && begin.elapsed().as_secs() < 20 {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(entries(), 1);
    std::thread::sleep(std::time::Duration::from_millis(500));
    let killed = Command::new("kill")
        .args(["-TERM", &run.id().to_string()])
        .status();
    assert!(killed.unwrap().success());
    assert_eq!(run.wait().unwrap().code(), Some(3));
    assert_eq!(entries(), 0);
    std::fs::remove_dir(&work).unwrap();
}

#[test]
fn exit_codes() {
    let run = ["run", "--bell", REFERENCE, "--case", "allow-once"];
    let broken = |mutant: &str| {
        Command::new(TRIAL)
            .args(run)
            .env(mutants::VARIABLE, mutant)
            .output()
            .unwrap()
            .status
            .code()
    };
    // The variable of the runner's own environment does not reach the program:
    // only the profile's does.
    assert_eq!(broken("answers-twice"), Some(0));
    assert_eq!(trial(&run).0, Some(0));
    assert_eq!(trial(&["run", "--bell", "/nowhere"]).0, Some(3));
    assert_eq!(
        trial(&["run", "--bell", REFERENCE, "--case", "no"]).0,
        Some(3)
    );
    assert_eq!(
        trial(&["run", "--bell", "/bin/false", "--case", "deny"]).0,
        Some(3)
    );
    let profile = std::env::temp_dir().join(format!("ybt-profile-{}", std::process::id()));
    for (mutant, code) in [("answers-twice", 2), ("forgets-wait", 1)] {
        let mut assumptions = mutants::profile();
        assumptions
            .env
            .insert(mutants::VARIABLE.to_owned(), mutant.to_owned());
        std::fs::write(&profile, serde_json::to_vec(&assumptions).unwrap()).unwrap();
        let mut run: Vec<&str> = run.to_vec();
        run.extend(["--profile", profile.to_str().unwrap()]);
        assert_eq!(trial(&run).0, Some(code), "{mutant}");
    }
    std::fs::remove_file(&profile).unwrap();
}
