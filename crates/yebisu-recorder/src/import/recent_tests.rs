use super::*;
use crate::import::{
    Fact, FactKind, Voice,
    facts::{MAX_ROWS, MAX_SAID},
    test_support::{
        Home, SECRET, SESSION, StandIn, answer, codex_header, codex_row, dated, ok, result,
        rollout, run, some, typed,
    },
};
use serde_json::json;
use std::time::{Duration, SystemTime};
use yebisu_recall::{extract::Line, model::Record};

/// Keeps facts, and wants nothing else.
#[derive(Default)]
struct Facts {
    all: Vec<Fact>,
    lines: usize,
    /// A record that is not wanted.
    refused: bool,
}

impl Sink for Facts {
    fn wants(&mut self, _: &Record, _: Option<&str>) -> bool {
        !self.refused
    }
    fn begin(&mut self, _: TerminalUid, _: &Record, _: u64) {}
    fn record(&mut self, _: TerminalUid, _: &Record) {}
    fn line(&mut self, _: Voice, _: Line) {
        self.lines += 1;
    }
    fn fact(&mut self, fact: Fact) {
        self.all.push(fact);
    }
    fn forget(&mut self, _: TerminalUid) {}
    fn takes_lines(&self) -> bool {
        false
    }
    fn keep(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// 2026-12-20T10:00:00.500Z, when the rows of the helpers begin.
const BEGIN: u64 = 1_797_760_800_500;
const MINUTE: u64 = 60_000;

fn facts(home: &Home, from: u64, to: u64) -> Vec<Fact> {
    let roots = Roots::of_home(home.path(), None);
    let recent = ok(Recent::open(
        HostId([7; 16]),
        &roots,
        Moment(from),
        Moment(to),
    ));
    let mut sink = Facts::default();
    for at in 0..recent.len() {
        recent.read(at, &StandIn, &mut sink);
    }
    assert_eq!(sink.lines, 0);
    sink.all
}

fn session(home: &Home) -> std::path::PathBuf {
    home.claude(&format!("{SESSION}.jsonl"))
}

fn said(facts: &[Fact]) -> Vec<&str> {
    let said = facts.iter().filter_map(|fact| match &fact.kind {
        FactKind::Said { text } => Some(text.as_str()),
        _ => None,
    });
    said.collect()
}

fn say(second: u32, text: &str) -> String {
    answer(
        second,
        Some("end_turn"),
        json!([{ "type": "text", "text": text }]),
    )
}

/// What an agent said is told whole and line by line, and a command with its last
/// rows; neither has a secret in it.
#[test]
fn a_record_in_facts_alone() {
    let home = Home::new();
    let words = format!("Both are done.\n\n- **Names**: `a.rs`\n- the key was {SECRET}");
    let output: Vec<String> = (0..400).map(|at| format!("row {at}")).collect();
    let output = format!(
        "{}\nkey={SECRET}\ntest result: ok. 9 passed",
        output.join("\n")
    );
    let rows = [
        typed(1, "Fix both"),
        run(2, "t", &format!("curl -H {SECRET}\ncargo test")),
        result(3, "t", false, &output),
        say(4, &words),
    ];
    home.write(&session(&home), rows.concat());
    let facts = facts(&home, BEGIN, u64::MAX >> 1);
    assert_eq!(said(&facts), [words.replace(SECRET, "[MASKED]")]);
    let FactKind::Command { text, output, .. } = &facts[1].kind else {
        panic!("{facts:?}");
    };
    assert_eq!(text, "curl -H [MASKED]\ncargo test");
    assert_eq!(output.len(), MAX_ROWS);
    let end: Vec<&str> = output[MAX_ROWS - 3..].iter().map(String::as_str).collect();
    assert_eq!(
        end,
        ["row 399", "key=[MASKED]", "test result: ok. 9 passed"]
    );
}

/// A key block whose beginning is not among the told rows is no less a secret.
#[test]
fn the_end_of_a_key_is_not_told() {
    let home = Home::new();
    let key: Vec<String> = (0..60)
        .map(|at| format!("MIIEowIBAAKCAQEA{at:048}"))
        .collect();
    let output = format!(
        "-----BEGIN RSA PRIVATE KEY-----\n{}\n-----END RSA PRIVATE KEY-----\ndone",
        key.join("\n")
    );
    let long = format!("{}\n{output}", "x\n".repeat(20_000));
    for output in [output, long] {
        let rows = [
            typed(1, "Show it"),
            run(2, "t", "cat key"),
            result(3, "t", false, &output),
        ];
        home.write(&session(&home), rows.concat());
        let told = format!("{:?}", facts(&home, BEGIN, u64::MAX >> 1));
        assert!(told.contains("done") && !told.contains("MIIEow"), "{told}");
    }
}

#[test]
fn what_is_very_long_is_cut() {
    let home = Home::new();
    let words = "All of it is done. ".repeat(10_000);
    home.write(&session(&home), [typed(1, "Go"), say(2, &words)].concat());
    let facts = facts(&home, BEGIN, u64::MAX >> 1);
    assert!(said(&facts)[0].len() <= MAX_SAID);
}

/// A session that runs has written its newest line a moment ago, and half of the
/// next one.
#[test]
fn a_session_that_goes_on_is_read_to_its_last_whole_line() {
    let home = Home::new();
    let path = session(&home);
    let half = say(5, "Not yet");
    home.write(
        &path,
        [
            typed(1, "Go"),
            say(2, "The first part is in."),
            half[..40].to_owned(),
        ]
        .concat(),
    );
    dated(&path, SystemTime::now());
    assert_eq!(
        said(&facts(&home, BEGIN, u64::MAX >> 1)),
        ["The first part is in."]
    );
}

/// Claude Code does not write all lines in the order of their moments.
#[test]
fn a_fact_has_its_own_moment() {
    let home = Home::new();
    let rows = [
        typed(1, "Go"),
        typed(9, "And the other one as well"),
        run(4, "t", "make"),
        result(5, "t", false, "ok"),
    ];
    home.write(&session(&home), rows.concat());
    let facts = facts(&home, BEGIN, u64::MAX >> 1);
    let FactKind::Command { began, .. } = &facts[2].kind else {
        panic!("{facts:?}");
    };
    assert_eq!(
        (*began, facts[2].place.at),
        (Moment(BEGIN + 4000), Moment(BEGIN + 5000))
    );
}

/// One row each ten minutes for some days, with outputs that make the file large.
fn days(home: &Home, rows: u64) {
    let mut all = String::new();
    let filler = "a line of some output that nobody asks for\\n".repeat(600);
    for at in 0..rows {
        let moment = BEGIN + at * 10 * MINUTE;
        let (day, rest) = (moment / 86_400_000 - 20_807, moment % 86_400_000 / 1000);
        let date = format!(
            "2026-12-{:02}T{:02}:{:02}:{:02}.500Z",
            day + 20,
            rest / 3600,
            rest / 60 % 60,
            rest % 60
        );
        let text = format!("It is part {at} of them.\\n\\n{filler}");
        all.push_str(
            &say(0, &text.replace("\\n", "\n")).replace("2026-12-20T10:00:00.500Z", &date),
        );
    }
    home.write(&session(home), all);
}

/// Of a file with days in it only those around the night are read, and nothing of
/// the night is missing.
#[test]
fn a_large_record_is_read_from_the_night_on() {
    let home = Home::new();
    let rows = 700;
    days(&home, rows);
    let size = ok(std::fs::metadata(session(&home))).len();
    assert!(size > SMALL, "{size}");
    let (from, to) = (BEGIN + 450 * 10 * MINUTE, BEGIN + 480 * 10 * MINUTE);
    let facts = facts(&home, from, to);
    let parts: Vec<u64> = said(&facts)
        .iter()
        .map(|text| {
            some(text.split(' ').nth(3))
                .parse()
                .unwrap_or_else(|e| panic!("{e}"))
        })
        .collect();
    assert!(
        parts.windows(2).all(|two| two[1] == two[0] + 1),
        "{parts:?}"
    );
    // From half a day before, or a little more, to a few lines behind the end.
    let (first, last) = (some(parts.first()), some(parts.last()));
    assert!((330..=450 - 72).contains(first), "{first}");
    assert!((480..=482).contains(last), "{last}");
}

#[test]
fn only_what_was_written_since_then_is_opened() {
    let home = Home::new();
    home.write(
        &session(&home),
        [typed(1, "Go"), say(2, "Done with it.")].concat(),
    );
    home.write(
        &home.codex(&rollout("sessions/2026/12/21")),
        [
            codex_header(),
            codex_row(
                "response_item",
                2,
                json!({ "type": "message", "role": "assistant",
                    "content": [{ "type": "output_text", "text": "Codex is done, too." }] }),
            ),
        ]
        .concat(),
    );
    assert_eq!(said(&facts(&home, BEGIN, u64::MAX >> 1)).len(), 2);
    let later = SystemTime::now() + Duration::from_secs(60);
    let later = later.duration_since(SystemTime::UNIX_EPOCH);
    let later = ok(later).as_millis() as u64;
    assert_eq!(facts(&home, later, u64::MAX >> 1), []);
}
