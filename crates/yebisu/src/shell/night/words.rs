//! Every sentence of the night screens, in one place. The wording of a report
//! is that of `yebisu_recall::report::plain`, which keeps its functions to
//! itself: `words_tests.rs` renders each fact there too, so the two cannot
//! drift apart. No GPUI in here.
pub(super) mod beside;
pub(super) mod headline;

use chrono::{DateTime, FixedOffset, Local, Offset as _, Utc};
use yebisu_recall::{
    model::{GapCause, Moment, TerminalUid},
    report::{By, Fact, Missing, Outcome, Report, Row, Silence, Statement},
};

const MINUTE_MS: u64 = 60_000;
/// Characters of one text from a recording that are drawn at most.
pub(super) const MAX_SHOWN: usize = 600;

/// The zone times are shown in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Zone {
    /// The iPad's own, with its summer time.
    #[default]
    Local,
    /// Minutes east of UTC.
    Fixed(i32),
}

impl Zone {
    fn at(self, moment: Moment) -> Option<DateTime<FixedOffset>> {
        let utc = DateTime::<Utc>::from_timestamp_millis(i64::try_from(moment.0).ok()?)?;
        let offset = match self {
            Self::Local => utc.with_timezone(&Local).offset().fix(),
            Self::Fixed(minutes) => FixedOffset::east_opt(minutes.checked_mul(60)?)?,
        };
        Some(utc.with_timezone(&offset))
    }

    fn written(self, moment: Moment, pattern: &str) -> String {
        self.at(moment)
            .map_or_else(|| "?".into(), |time| time.format(pattern).to_string())
    }

    /// `02:14`.
    pub(crate) fn clock(self, moment: Moment) -> String {
        self.written(moment, "%H:%M")
    }

    /// `02:14:07`.
    pub(crate) fn seconds(self, moment: Moment) -> String {
        self.written(moment, "%H:%M:%S")
    }

    /// `Fri 25 Dec`.
    pub(crate) fn day(self, moment: Moment) -> String {
        self.written(moment, "%a %-d %b")
    }

    /// `02:14` when it is the same day as `now`, else with the day.
    pub(crate) fn near(self, moment: Moment, now: Moment) -> String {
        if self.day(moment) == self.day(now) && moment.0.abs_diff(now.0) < 86_400_000 {
            self.clock(moment)
        } else if self.written(moment, "%Y") == self.written(now, "%Y") {
            self.written(moment, "%-d %b %H:%M")
        } else {
            self.written(moment, "%-d %b %Y %H:%M")
        }
    }

    /// `Thu 24 Dec 23:30 to 07:02 (7 h 32 min)`.
    pub(crate) fn period(self, from: Moment, to: Moment) -> String {
        let end = if self.day(from) == self.day(to) {
            self.clock(to)
        } else {
            self.written(to, "%a %H:%M")
        };
        format!(
            "{} {} to {end} ({})",
            self.day(from),
            self.clock(from),
            length(to.since(from))
        )
    }
}

/// Text from a recording, on one line, without what would act on the reader:
/// controls and the characters that turn the order of a line around.
pub(crate) fn clean(text: &str) -> String {
    clean_to(text, MAX_SHOWN)
}

/// The same for text that a reader opened to read it whole.
pub(crate) fn clean_to(text: &str, limit: usize) -> String {
    let mut out = String::new();
    let mut left = limit;
    for c in text.chars() {
        let c = match c {
            '\t' | '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}' => ' ',
            c if acts(c) => continue,
            c => c,
        };
        if left == 0 {
            out.push('…');
            break;
        }
        left -= 1;
        out.push(c);
    }
    out
}

/// The same set as `yebisu_recall::report::words::is_unsafe`.
pub(super) fn acts(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{61c}'
                | '\u{200e}'
                | '\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{feff}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e007f}'
        )
}

/// The first letter large, as a sentence starts.
pub(crate) fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {
            let mut out = String::from(first.to_ascii_uppercase());
            out.push_str(chars.as_str());
            out
        }
        _ => text.to_owned(),
    }
}

/// The heading of the group a row stands in.
pub(crate) fn heading(outcome: Outcome, unknown: bool) -> &'static str {
    match outcome {
        Outcome::Unwatched => "NOBODY SUPERVISED",
        Outcome::Waits => "WAITS FOR YOU",
        Outcome::Failed => "FAILED",
        Outcome::Stopped => "STOPPED BEFORE IT WAS DONE",
        Outcome::Ended => "ENDED, RESULT NOT KNOWN",
        Outcome::Finished => "FINISHED",
        Outcome::Working if unknown => "AT WORK WHEN THE RECORDING STOPPED",
        Outcome::Working => "STILL WORKING",
        Outcome::Other => "OTHER",
    }
}

/// An agent's words without the marks for bold letters and code.
fn unmarked(text: &str) -> String {
    let text = text.trim_start_matches(['#', ' ']);
    text.replace("**", "").replace('`', "")
}

/// A point of an agent's closing words, and how many more the recorder left out
/// behind it: `The list is sorted. …+3`.
pub(super) fn point(text: &str) -> (String, u32) {
    let split = text.rsplit_once(" …+");
    let (text, left) = split
        .and_then(|(text, left)| Some((text, left.parse().ok()?)))
        .unwrap_or((text, 0));
    (unmarked(text), left)
}

/// Words behind which others are left out.
pub(super) fn and_more(text: &str, left: u32) -> String {
    // One that was cut has the sign already.
    let sign = if text.ends_with('…') { "" } else { " …" };
    match left {
        0 => text.to_owned(),
        left => format!("{text}{sign} {left} more"),
    }
}

/// The order of the rows below a heading, where it says something.
pub(crate) fn order(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Waits => ", the longest first",
        _ => "",
    }
}

/// What follows the number in the headline.
pub(crate) fn counted(outcome: Outcome, unknown: bool, count: u32) -> &'static str {
    match outcome {
        Outcome::Unwatched if count == 1 => "stretch without supervision",
        Outcome::Unwatched => "stretches without supervision",
        Outcome::Waits if count == 1 => "waits for you",
        Outcome::Waits => "wait for you",
        Outcome::Failed => "failed",
        Outcome::Stopped | Outcome::Other => "stopped before the end",
        Outcome::Ended => "ended, result unknown",
        Outcome::Finished => "finished",
        Outcome::Working if unknown => "at work when their recording stopped",
        Outcome::Working => "still working",
    }
}

/// One fact as a sentence, without its first letter raised.
pub(crate) fn fact(fact: &Fact, zone: Zone) -> String {
    match fact {
        Fact::Unwatched {
            from,
            to,
            back,
            why,
            said,
            helpers,
        } => {
            let end = if *back {
                ""
            } else {
                " and has shown nothing since"
            };
            let said = if said.is_empty() {
                String::new()
            } else {
                format!(" ({said})")
            };
            format!(
                "showed nothing for {} while {} worked{end}: {}{said}",
                length(to.since(*from)),
                listed(helpers),
                silence(*why)
            )
        }
        Fact::Blocked { kind, said } => {
            let wants = match kind.as_deref() {
                Some("permission") => "wants permission",
                Some("question") => "asks a question",
                Some("auth") => "wants to be signed in",
                _ => "is blocked",
            };
            with(wants, said)
        }
        Fact::Asks { question, choices } if choices.is_empty() => format!("asks: {question}"),
        Fact::Asks { question, choices } => format!("asks: {question} [{}]", choices.join(" / ")),
        Fact::Error { said } => format!("error: {said}"),
        Fact::Limit { said } => format!("hit a limit: {said}"),
        Fact::Exited { code } => format!("exit code {code}"),
        Fact::Closed { code } => format!("was closed before its turn was over (exit code {code})"),
        Fact::Ended {
            signal: Some(signal),
            reason,
        } => format!("ended by signal {signal} ({reason})"),
        Fact::Ended {
            signal: None,
            reason,
        } => format!("ended: {reason}"),
        Fact::Interrupted => "a person interrupted it".into(),
        Fact::Tests {
            tool,
            ok: true,
            passed: Some(0),
            ..
        } => format!("{tool} ran no test at all"),
        Fact::Tests {
            tool,
            ok,
            passed,
            failed,
            ..
        } => tests(tool, *ok, *passed, *failed),
        Fact::RanAgain { command } => {
            format!("ran again later, with a result that was not on the screen: {command}")
        }
        Fact::Build { tool, ok: true, .. } => format!("{tool} built it"),
        Fact::Build {
            tool,
            ok: false,
            errors: Some(errors),
        } => format!("{tool} failed with {}", many(*errors, "error")),
        Fact::Build { tool, .. } => format!("{tool} failed"),
        Fact::Commit { id, subject } => match commit(id, subject) {
            Some(commit) => format!("committed {commit}"),
            None => "made a commit".into(),
        },
        Fact::PullRequest { url, merged: true } => format!("merged {url}"),
        Fact::PullRequest { url, .. } => format!("pull request {url}"),
        Fact::Said { text } => {
            let (text, left) = point(text);
            format!("said: {}", and_more(&text, left))
        }
        Fact::SaidNotDone { text } => format!("said it is not done: {text}"),
        Fact::Done => "reported that it is done".into(),
        Fact::Idle => "went idle without a result".into(),
        Fact::Returned => "the prompt came back; a shell shows no exit code".into(),
        Fact::Working { doing, progress } => {
            let progress = progress.map_or_else(String::new, |percent| format!(", {percent}%"));
            with(&format!("at work{progress}"), doing)
        }
        Fact::Silent { since, whole } => {
            let known = if *whole {
                ""
            } else {
                ", as far as it was recorded"
            };
            format!(
                "nothing new on its screen since {}{known}",
                zone.clock(*since)
            )
        }
        Fact::Other => "something this version cannot word".into(),
    }
}

fn with(what: &str, said: &str) -> String {
    if said.is_empty() {
        what.to_owned()
    } else {
        format!("{what}: {said}")
    }
}

fn tests(tool: &str, ok: bool, passed: Option<u32>, failed: Option<u32>) -> String {
    let result = if ok { "passed" } else { "failed" };
    let counts: Vec<String> = [(failed, "failed"), (passed, "passed")]
        .into_iter()
        .filter_map(|(count, word)| count.map(|count| format!("{count} {word}")))
        .collect();
    with(&format!("{tool} tests {result}"), &counts.join(", "))
}

/// What the row adds below a sentence: the words on the screen, unless the
/// sentence says all that they do, and who said so when no screen shows it. That it
/// is the agent's record or Git is only told when `all` is.
pub(super) fn proof(said: &str, statement: &Statement, all: bool) -> Option<String> {
    let evidence = &statement.evidence;
    let quote = evidence.quote.as_str();
    let quote = (!quote.is_empty() && !said.contains(quote) && !says_all(&statement.fact))
        .then(|| format!("“{}”", clean(quote)));
    let source = match evidence.by {
        By::Screen => return quote,
        // That a program asks is its own word, whoever noticed it.
        By::Status if matches!(statement.fact, Fact::Blocked { .. }) => None,
        By::Status => Some("by its own report"),
        By::Record if all => Some("by the agent's own record"),
        By::Git if all => Some("by Git"),
        _ => None,
    };
    match (source, quote) {
        (None, None) => None,
        (Some(source), None) => Some(source.into()),
        (None, Some(quote)) => Some(format!("on the screen: {quote}")),
        (Some(source), Some(quote)) => Some(format!("{source}; on the screen: {quote}")),
    }
}

/// A dialog's words or a line with the same numbers would only repeat these.
fn says_all(fact: &Fact) -> bool {
    matches!(
        fact,
        Fact::Blocked { .. }
            | Fact::Interrupted
            | Fact::PullRequest { .. }
            | Fact::Silent { .. }
            | Fact::Tests { ok: true, .. }
            | Fact::Tests {
                failed: Some(_),
                ..
            }
            | Fact::Unwatched {
                why: Silence::Idle | Silence::Hung,
                ..
            }
    )
}

/// The commits that a screen or a record showed, when Git does not tell them. They
/// come as the report lists them, the newest first.
pub(super) fn commits(facts: &[&Fact], all: u32) -> Vec<String> {
    let commits = facts.iter().rev().filter_map(|fact| match fact {
        Fact::Commit { id, subject } => commit(id, subject),
        _ => None,
    });
    let mut commits: Vec<String> = commits.collect();
    let more = u32::try_from(commits.len()).is_ok_and(|told| told < all);
    if let Some(first) = commits.first_mut() {
        *first = committed("", first, more);
    }
    commits
}

fn commit(id: &str, subject: &str) -> Option<String> {
    // Recorders before this one told several commits as `first..last`.
    let id = id.replace("..", " to ");
    match (id.is_empty(), subject.is_empty()) {
        (true, true) => None,
        (true, false) => Some(format!("\"{subject}\" (its id was not on the screen)")),
        (false, true) => Some(id),
        (false, false) => Some(format!("{id} {subject}")),
    }
}

/// The first of some commits that are told together; `more` when older ones are
/// not among them.
pub(super) fn committed(place: &str, first: &str, more: bool) -> String {
    let place = match place {
        "" => String::new(),
        place => format!("{place}: "),
    };
    let more = if more { "the last ones: " } else { "" };
    format!("committed {place}{more}{first}")
}

/// How a program ended after its work was done: no news about the work.
pub(super) fn left(fact: &Fact, at: Moment, zone: Zone) -> Option<String> {
    let at = zone.clock(at);
    match fact {
        Fact::Exited { .. } => Some(format!("was left at {at}, after its work")),
        Fact::Ended { .. } => Some(format!("its terminal was closed at {at}, after its work")),
        _ => None,
    }
}

/// What a supervisor said when it went on.
pub(super) fn went_on(text: &str, at: Moment, zone: Zone) -> String {
    let text = text.trim_start_matches("<hc>");
    format!("went on at {}, when it was told: {text}", zone.clock(at))
}

/// When a task was at work, or since when it waits.
pub(crate) fn when(row: &Row, zone: Zone) -> String {
    let until = match row.not_before {
        // Only the stretch without a recording is known.
        Some(earliest) => format!(
            "between {} and {}",
            zone.clock(earliest),
            zone.clock(row.until)
        ),
        None => zone.clock(row.until),
    };
    match (row.outcome, row.unknown_since) {
        (Outcome::Waits, _) => format!("since {until}"),
        (Outcome::Working, None) => format!("since {}", zone.clock(row.from)),
        _ => format!("{} to {until}", zone.clock(row.from)),
    }
}

fn silence(why: Silence) -> &'static str {
    match why {
        Silence::Waited => "it waited for a person",
        Silence::Failed => "it had stopped with an error",
        Silence::Idle => "it had finished its own turn",
        Silence::Hung => "it said it was working",
        Silence::Ended => "its program had ended",
        Silence::Unknown => "it did not say why",
    }
}

pub(crate) fn why_missing(cause: GapCause) -> &'static str {
    match cause {
        GapCause::BeforeRecording => "it ran before the recording began",
        GapCause::RecorderDown => "the recorder was not running",
        GapCause::LinkLost => "the connection to the core broke",
        GapCause::CoreRestarted => "the core restarted",
        GapCause::FellBehind => "it printed faster than the recorder read",
        GapCause::StorageFull => "the disk was full",
        GapCause::Paused => "you had paused it",
        GapCause::HostDown => "the host was off or asleep",
        GapCause::Unexplained => "the cause is not known",
        GapCause::ScreensOnly => "only its screen was read now and then, to leave its size alone",
    }
}

/// A stretch that was not recorded: when, why, whose, and how much is lost.
/// `name` says what a terminal is called.
pub(crate) fn missing(
    one: &Missing,
    name: &dyn Fn(TerminalUid) -> String,
    zone: Zone,
) -> (String, Option<String>) {
    if one.is_late_start() {
        let was = if one.stretches == 1 {
            "it was"
        } else {
            "they were"
        };
        let began = many(one.stretches, "terminal");
        let ms = one.ms;
        return (
            format!("{began} began up to {ms} ms before {was} recorded"),
            None,
        );
    }
    let long = if one.stretches > 1 {
        format!(
            "{} of {} in all",
            many(one.stretches, "gap"),
            length(one.ms)
        )
    } else {
        length(one.ms)
    };
    let whose = match one.uids.as_slice() {
        [] => "the whole host".to_owned(),
        [uid] => name(*uid),
        uids => format!("{} terminals", uids.len()),
    };
    let lost = match one.lines {
        Some(lines) => format!("{lines} lines lost"),
        None => "how much was lost is not known".into(),
    };
    (
        format!(
            "{} to {}, {long}: {}",
            zone.clock(one.from),
            zone.clock(one.to),
            why_missing(one.cause)
        ),
        Some(format!("{whose}; {lost}")),
    )
}

/// A fact as one sentence, as the report lists it.
pub(crate) fn said(stated: &Fact, zone: Zone) -> String {
    sentence(&clean(&fact(stated, zone)))
}

/// All gaps of the night in one line; `None` when there is none of a second or more.
pub(crate) fn gaps(report: &Report) -> Option<String> {
    let gaps = headline::interruptions(report).into_iter();
    let gaps = gaps.filter(|one| !one.is_late_start());
    let stretches = gaps.fold(0_u32, |sum, one| sum.saturating_add(one.stretches.max(1)));
    (stretches > 0).then(|| format!("Not everything was recorded: {}", many(stretches, "gap")))
}

pub(crate) fn many(count: u32, what: &str) -> String {
    format!("{count} {what}{}", if count == 1 { "" } else { "s" })
}

fn listed(names: &[String]) -> String {
    match names {
        [] => "a helper".to_owned(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// `45 s`, `12 min`, `2 h 05 min`.
pub(crate) fn length(ms: u64) -> String {
    let minutes = ms.saturating_add(MINUTE_MS / 2) / MINUTE_MS;
    match (minutes / 60, minutes % 60) {
        (0, 0) => format!("{} s", ms / 1000),
        (0, minutes) => format!("{minutes} min"),
        (hours, minutes) => format!("{hours} h {minutes:02} min"),
    }
}

/// `just now`, `12 min ago`, `3 h 05 min ago`, `4 days ago`.
pub(crate) fn ago(ms: u64) -> String {
    match ms {
        0..MINUTE_MS => "just now".into(),
        _ if ms >= 48 * 60 * MINUTE_MS => format!("{} days ago", ms / 86_400_000),
        _ => format!("{} ago", length(ms)),
    }
}

/// `512 KB`, `1.4 MB`, `23 GB`.
pub(crate) fn bytes(count: u64) -> String {
    let (unit, word) = match count {
        0..1_000_000 => (1_000, "KB"),
        1_000_000..1_000_000_000 => (1_000_000, "MB"),
        _ => (1_000_000_000, "GB"),
    };
    let tenths = count.saturating_mul(10) / unit;
    if tenths < 100 {
        format!("{}.{} {word}", tenths / 10, tenths % 10)
    } else {
        format!("{} {word}", tenths / 10)
    }
}

#[cfg(test)]
#[path = "words_tests.rs"]
mod tests;
