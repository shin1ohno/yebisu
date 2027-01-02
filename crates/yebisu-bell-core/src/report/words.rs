//! The words and numbers of the printed report.

use super::{Broken, Class, Ended, Fault, LIMIT_MS, Reason, Row, Span, What};
use crate::{
    desk::{Closed, Outcome},
    record::{Proof, PushStatus},
};

/// Year, month and day of a day counted from 1970-01-01, by the usual
/// arithmetic over 400-year eras that begin in March.
pub(super) fn civil(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// A length of time, cut and never rounded up to the next unit.
pub(super) fn length(ms: i64) -> String {
    let second = ms / 1_000;
    match second {
        ..100 => format!("{second}.{}s", (ms % 1_000).abs() / 100),
        100..6_000 => format!("{}m{:02}s", second / 60, second % 60),
        6_000..172_800 => format!("{}h{:02}m", second / 3_600, second / 60 % 60),
        _ => format!("{}d{:02}h", second / 86_400, second / 3_600 % 24),
    }
}

/// A length with its error; tenths of a second are as fine as the table goes.
pub(super) fn measured(span: Span) -> String {
    let error = span.error_ms();
    if error > LIMIT_MS {
        format!("{} ±?", length(span.ms))
    } else if error == 0 {
        length(span.ms)
    } else {
        let tenths = (error + 99) / 100;
        format!("{} ±{}.{}", length(span.ms), tenths / 10, tenths % 10)
    }
}

pub(super) const fn class(class: Class) -> &'static str {
    match class {
        Class::Arrived => "arrived",
        Class::Late => "LATE",
        Class::Twice => "TWICE",
        Class::Never => "NEVER",
        Class::Uncertain => "uncertain",
        Class::NotNeeded => "not needed",
    }
}

pub(super) const fn apple(status: PushStatus) -> &'static str {
    match status {
        PushStatus::Accepted => "accepted",
        PushStatus::Gone => "gone",
        PushStatus::Limited => "limited",
        PushStatus::Rejected => "rejected",
        PushStatus::Unreachable => "unreachable",
        PushStatus::Skipped => "skipped",
    }
}

pub(super) const fn ended(by: Ended) -> &'static str {
    match by {
        Ended::Device => "device",
        Ended::Terminal => "terminal",
        Ended::Expiry => "expiry",
        Ended::AgentGone => "agent gone",
        Ended::NoRoom => "no room",
        Ended::Program => "program",
    }
}

pub(super) const fn outcome(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Applied => "applied",
        Outcome::Started => "started",
        Outcome::Lost => "lost",
        Outcome::Unknown => "unknown",
        Outcome::Closed(Closed::Answered) => "late: answered",
        Outcome::Closed(Closed::AnsweredAtTerminal) => "late: terminal",
        Outcome::Closed(Closed::Expired) => "late: expired",
        Outcome::Closed(Closed::Withdrawn) => "late: withdrawn",
        Outcome::Closed(Closed::UnknownQuestion) => "late: unknown",
        Outcome::Changed => "changed",
        Outcome::NotOffered => "not offered",
        Outcome::NeedsMoreTrust => "needs trust",
        Outcome::Unauthorized => "unauthorized",
        Outcome::Malformed => "malformed",
        Outcome::HostUnreachable => "unreachable",
    }
}

/// The result a device got, and what the agent said about it later.
pub(super) fn decision(decided: Outcome, proved: Option<Proof>) -> String {
    let later = match proved {
        Some(Proof::Applied) => ", applied",
        Some(Proof::Lost) => ", lost",
        None => "",
    };
    format!("{}{later}", outcome(decided))
}

pub(super) fn why(reason: Reason, row: &Row) -> String {
    let fixed = match reason {
        Reason::AcceptedByApple => {
            "Apple accepted the push, but no receipt came. The device was off, offline or did not run the extension; Apple does not say which"
        }
        Reason::NoAlertReceipt => {
            "Apple accepted the push and the device displayed or answered the question, but it did not report an alert"
        }
        Reason::RefusedByApple => {
            let word = row.push_reason.as_deref().unwrap_or("no reason given");
            return format!("Apple refused the push: {word}");
        }
        Reason::AppleUnreachable => "Apple did not answer the hub",
        Reason::NoResult => "the push was sent, but no line says what Apple answered",
        Reason::NotSent => {
            let word = row.push_reason.as_deref().unwrap_or("no reason recorded");
            return format!("the hub sent no push to this device: {word}");
        }
        Reason::HubDown => "the hub was not running",
        Reason::LinkDown => "the link between this host and the hub was down",
        Reason::ProgramStopped => "the program stopped or missed changes before the push was out",
        Reason::NoRoom => "too many questions were open, and this one was not shown any more",
        Reason::NotOpened => "the device was alerted but could not open the question",
        Reason::OnlyGone => "only the note that the question had ended arrived",
        Reason::Clock => "the clocks are not exact enough to say whether it was in time",
        Reason::PushLineMissing => "a receipt came for a push whose line is missing",
        Reason::EndedBeforeSent => "the question ended before Apple had the push",
        Reason::EndedOnTheWay => "the question ended while the push was on its way",
        Reason::DeviceRevoked => "the device was removed right after the question",
        Reason::Replaces => {
            "it took the place of a question that the device already had, when somebody came back to the terminal"
        }
    };
    fixed.to_owned()
}

pub(super) const fn broken(broken: Broken) -> &'static str {
    match broken {
        Broken::WrongQuestion => "ACCEPTED FOR ANOTHER QUESTION than the device answered",
        Broken::PressUsedTwice => "one press accepted for two questions",
        Broken::NoWait => "accepted for a question that was never asked",
        Broken::AfterRestart => "accepted by a run that did not ask",
        Broken::SecondAnswer => "a second answer accepted for one question",
        Broken::AfterEnd => "accepted or handed over after the question had ended",
        Broken::AfterExpiry => "accepted after the question had expired",
        Broken::NotAnswerable => "accepted for a question devices cannot answer",
        Broken::RevokedDevice => "accepted from a removed device",
        Broken::NeverReceived => "accepted, but no device sent it",
        Broken::HandedWithoutCommit => "handed to the agent without being accepted",
        Broken::HandedOtherPress => "another press handed over than the accepted one",
        Broken::HandedTwice => "handed to the agent twice",
        Broken::AppliedWithoutCommit => "reported as applied without being accepted",
        Broken::QuestionReused => "a question identifier was used twice",
    }
}

pub(super) fn fault(fault: &Fault) -> String {
    let Fault { record, amount, .. } = fault;
    let place = fault.after_seq.map_or_else(
        || "at the start".to_owned(),
        |seq| format!("after line {seq}"),
    );
    let time = length(i64::try_from(*amount).unwrap_or(i64::MAX));
    match fault.what {
        What::Unreadable => format!("{record}: {amount} unreadable lines {place}"),
        What::Torn => {
            format!(
                "{record}: {amount} lines cut off by a crash {place}; what they said never happened"
            )
        }
        What::Unwritten => format!("{record}: the program could not write some lines {place}"),
        What::Missing => format!("{record}: {amount} lines missing {place}"),
        What::BeginsLate => format!("{record}: the first {amount} lines were not given"),
        What::Repeated => format!("{record}: {amount} lines given twice {place}, counted once"),
        What::Disorder => format!("{record}: the numbering goes back {place}"),
        What::TooMany => {
            format!("{record}: the oldest {amount} lines were not used, the record is too long")
        }
        What::ClockMoved => {
            format!("{record}: the clock moved by up to {time}, or the host slept, {place}")
        }
        What::HostClock => {
            format!(
                "{record}: its clock is at least {time} away from the hub's; its delays are uncertain"
            )
        }
        What::NoRecord => {
            format!("host {record}: its record was not given")
        }
        What::NoHub => "no hub record was given: nothing is known about devices".to_owned(),
        What::SecondHub => format!("{record}: a second hub record; its devices were not counted"),
        What::NoWait => {
            format!("{amount} questions are on record, but not when they were asked")
        }
        What::NoPairing => format!("{amount} devices without a pairing line"),
        What::StrayReceipts => format!("{amount} receipts that contradict their push, not used"),
        What::DeviceClock => {
            format!("{amount} receipts with an impossible time; the order of the lines was used")
        }
    }
}
