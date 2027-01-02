//! What the demo's agents say and do, step by step. Nothing here is random:
//! the same prompt at the same time always gives the same steps.
use super::line::{Line, Tone, headline, japanese, line, span};
use std::collections::VecDeque;

/// The command every test run of the demo uses.
pub(super) const TEST: &str = "cargo test -p checkout";
/// How many percent the demo's long job gains, and how often.
const PERCENT_MS: u64 = 2_000;
/// The most lines of a prompt that are repeated.
const MAX_ECHO: usize = 20;

/// Something an agent does by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Say(Vec<Line>),
    /// Reports how far it is, with a message.
    Progress(u8, String),
    /// Wants to run a command.
    Ask(&'static str),
    /// Stops working, with a message.
    Finish(String),
}

/// An act and when it is due, on the caller's clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Step {
    pub(super) at_ms: u64,
    pub(super) act: Act,
}

pub(super) type Work = VecDeque<Step>;

fn steps(now_ms: u64, acts: impl IntoIterator<Item = (u64, Act)>) -> Work {
    acts.into_iter()
        .map(|(after, act)| Step {
            at_ms: now_ms.saturating_add(after),
            act,
        })
        .collect()
}

/// `● text`, as the agents begin what they say.
fn says(tone: Tone, text: impl Into<String>) -> Line {
    vec![span(tone, "● "), span(Tone::Plain, text)]
}

/// The tests run, all of them pass, and the agent is done.
pub(super) fn run_tests(now_ms: u64) -> Work {
    let command = says(Tone::Good, format!("Bash({TEST})"));
    let result = line(Tone::Good, "  test result: ok. 12 passed; 0 failed");
    let end = says(Tone::Accent, "All 12 tests pass.");
    steps(
        now_ms,
        [
            (1_000, Act::Say(vec![command])),
            (3_000, Act::Say(vec![result])),
            (4_500, Act::Say(vec![end])),
            (5_000, Act::Finish("All 12 tests pass".into())),
        ],
    )
}

/// The site move the demo opens with, from `from` percent.
pub(super) fn long_job(now_ms: u64, from: u8) -> Work {
    let end = says(Tone::Accent, "All 10 pages use the new layout.");
    let left = u64::from(100_u8.saturating_sub(from));
    let pages = (1..left).zip(from.saturating_add(1)..).map(|(at, done)| {
        let progress = Act::Progress(done, moving(done));
        (at * PERCENT_MS, progress)
    });
    let last = [
        (left * PERCENT_MS, Act::Say(vec![end])),
        (left * PERCENT_MS, Act::Finish("Moved 10 pages".into())),
    ];
    steps(now_ms, pages.chain(last))
}

/// What the long job reports at `percent`.
pub(super) fn moving(percent: u8) -> String {
    format!("Moving pages ({} of 10)", percent / 10)
}

/// What a helper does until it is finished.
pub(super) fn helper(now_ms: u64) -> Work {
    let read = |name: &str| Act::Say(vec![says(Tone::Good, format!("Read({name})"))]);
    let end = says(Tone::Accent, "Three columns: time, sensor, value.");
    steps(
        now_ms,
        [
            (20_000, read("samples/march.csv")),
            (50_000, read("samples/april.csv")),
            (80_000, Act::Say(vec![end])),
            (90_000, Act::Finish("Read 3 files".into())),
        ],
    )
}

/// The second try after an error.
pub(super) fn retry(now_ms: u64) -> Work {
    let end = says(Tone::Accent, "The filter now ignores single spikes.");
    steps(
        now_ms,
        [
            (3_000, Act::Say(vec![end])),
            (4_000, Act::Finish("Tuned the filter".into())),
        ],
    )
}

/// Whether `prompt` has a word about tests; "latest" is none.
fn about_tests(prompt: &str) -> bool {
    let test = |word: &str| word.to_lowercase().starts_with("test");
    prompt.contains("テスト") || prompt.split(|c: char| !c.is_ascii_alphanumeric()).any(test)
}

/// The answer to what a person wrote. A prompt about tests leads to a
/// permission question, so the question can be seen again at any time.
pub(super) fn answer(prompt: &str, now_ms: u64) -> Work {
    let quote = headline(prompt, 60);
    let read = says(Tone::Good, "Read(src/cart.rs)");
    if about_tests(prompt) {
        let acts = [(1_000, Act::Say(vec![read])), (2_000, Act::Ask(TEST))];
        return steps(now_ms, acts);
    }
    let (said, more, end) = if japanese(prompt) {
        (
            format!("「{quote}」ですね。src/cart.rs を見ました。"),
            "  デモなので、実際のファイルは変わりません。",
            "デモの返事が終わりました",
        )
    } else {
        (
            format!("You wrote “{quote}”. I looked at src/cart.rs."),
            "  This is a demo, so no real file changes.",
            "Answered in the demo",
        )
    };
    let reply = vec![says(Tone::Accent, said), line(Tone::Dim, more)];
    steps(
        now_ms,
        [
            (1_000, Act::Say(vec![read])),
            (3_000, Act::Say(reply)),
            (4_500, Act::Finish(end.into())),
        ],
    )
}

/// `prompt` as the terminal repeats it above the answer.
pub(super) fn echo(prompt: &str) -> Vec<Line> {
    let all = prompt.lines().count();
    let mut lines: Vec<Line> = prompt
        .lines()
        .take(MAX_ECHO)
        .enumerate()
        .map(|(at, text)| {
            let lead = if at == 0 { "❯ " } else { "  " };
            vec![span(Tone::Accent, lead), span(Tone::Strong, text)]
        })
        .collect();
    if all > MAX_ECHO {
        let more = format!("  … {} more lines", all - MAX_ECHO);
        lines.push(line(Tone::Dim, more));
    }
    lines
}

/// What an agent had said when the demo starts.
pub(super) fn said(prompt: &str, lines: &[&str]) -> Vec<Line> {
    let said = lines.iter().map(|text| says(Tone::Accent, *text));
    echo(prompt).into_iter().chain(said).collect()
}
