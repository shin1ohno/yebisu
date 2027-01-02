//! The deck's words, from `locales/answer-deck.ftl`.
use crate::{
    ask::{
        deck::{
            Elsewhere, Ending, Flag, Note, Part,
            press::{Caution, Ignored},
        },
        flags::Flag as Found,
        ledger::NotSent,
        model::{Risk, Why},
        notice::{Blocked, Kind},
    },
    i18n,
};
use std::time::Duration;

pub(super) fn text(id: &str) -> String {
    i18n::text(id)
}

pub(super) fn with(id: &str, name: &'static str, value: &str) -> String {
    i18n::text_with(id, &[(name, value.into())])
}

pub(super) fn count(id: &str, count: usize) -> String {
    i18n::text_with(id, &[("count", count.into())])
}

/// What an ignored press says; nothing for a card that is no longer there:
/// it says itself what it is.
pub(super) fn ignored(ignored: Ignored) -> Option<String> {
    match ignored {
        Ignored::Incomplete => Some(text("answer-deck-incomplete")),
        Ignored::TextLeft => Some(text("answer-deck-text-left")),
        Ignored::TwoSteps => Some(text("answer-deck-two-steps")),
        Ignored::NotShown => Some(text("answer-deck-not-shown")),
        Ignored::Stale | Ignored::TooSoon => Some(text("answer-deck-too-soon")),
        Ignored::NotLive | Ignored::Nothing => None,
    }
}

/// `2 sending · 1 problem`.
pub(super) fn counts(sending: usize, problems: usize) -> String {
    let parts = [
        (sending, "answer-deck-sending"),
        (problems, "answer-deck-problem-count"),
    ];
    let parts = parts.into_iter().filter(|(number, _)| *number > 0);
    let parts = parts.map(|(number, id)| count(id, number));
    parts.collect::<Vec<_>>().join(" · ")
}

pub(super) fn found(flag: Found) -> String {
    text(match flag {
        Found::Destroys => "answer-deck-found-destroys",
        Found::Publishes => "answer-deck-found-publishes",
        Found::Forces => "answer-deck-found-forces",
        Found::Interprets => "answer-deck-found-interprets",
        Found::Overrides => "answer-deck-found-overrides",
        Found::Secret => "answer-deck-found-secret",
        Found::Outside => "answer-deck-found-outside",
        Found::Settings => "answer-deck-found-settings",
    })
}

/// What was decided without this device, in one line.
pub(super) fn elsewhere(decided: &Elsewhere, host: &str) -> String {
    let or = |words: &str, id: &str| {
        if words.is_empty() {
            text(id)
        } else {
            words.to_owned()
        }
    };
    let what = or(&decided.title, "answer-deck-elsewhere-unknown");
    let from = or(&decided.from, "answer-deck-elsewhere-terminal");
    let choice = or(&decided.choice, "answer-deck-elsewhere-no-choice");
    let age = age(crate::ask::now_ms().saturating_sub(decided.at_ms));
    i18n::text_with(
        "answer-deck-elsewhere-line",
        &[
            ("host", host.into()),
            ("what", what.into()),
            ("choice", choice.into()),
            ("from", from.into()),
            ("age", age.into()),
        ],
    )
}

pub(super) fn age(ms: u64) -> String {
    /// In minutes.
    const DAY: u64 = 24 * 60;
    let minutes = ms / 60_000;
    match minutes {
        0 => text("answer-deck-age-seconds"),
        1..60 => count("answer-deck-age-minutes", minutes as usize),
        DAY.. => count("answer-deck-age-days", (minutes / DAY) as usize),
        _ => i18n::text_with(
            "answer-deck-age-hours",
            &[
                ("hours", (minutes / 60).into()),
                ("minutes", (minutes % 60).into()),
            ],
        ),
    }
}

/// A time as `2:47`.
pub(super) fn clock(time: Duration) -> String {
    let seconds = time.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn parts(parts: &[Part]) -> String {
    parts
        .iter()
        .map(|part| {
            text(match part {
                Part::Title => "answer-deck-part-title",
                Part::Command => "answer-deck-part-command",
                Part::Files => "answer-deck-part-files",
                Part::Details => "answer-deck-part-details",
                Part::Options => "answer-deck-part-options",
                Part::Choices => "answer-deck-part-choices",
                Part::Context => "answer-deck-part-context",
                Part::Folder => "answer-deck-part-folder",
                Part::Other => "answer-deck-part-other",
            })
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) fn flag(flag: &Flag) -> String {
    match flag {
        Flag::Changed {
            parts: changed,
            answered: true,
        } if changed.is_empty() => text("answer-deck-flag-changed-same"),
        Flag::Changed {
            parts: changed,
            answered: true,
        } => with("answer-deck-flag-changed", "parts", &parts(changed)),
        Flag::Changed { parts: changed, .. } => {
            with("answer-deck-flag-changed-shown", "parts", &parts(changed))
        }
        Flag::Returned => text("answer-deck-flag-returned"),
        Flag::TakenBack => text("answer-deck-flag-taken-back"),
        Flag::MaybeDecided => text("answer-deck-flag-maybe-decided"),
        Flag::NotSent(reason) => text(match reason {
            NotSent::OldLink => "answer-deck-flag-old-link",
            NotSent::LinkLost => "answer-deck-flag-link-lost",
            NotSent::ReadFailed => "answer-deck-flag-read-failed",
            NotSent::Refused => "answer-deck-flag-refused",
            NotSent::Busy => "answer-deck-flag-busy",
            NotSent::Record => "answer-deck-flag-record",
            NotSent::Left => "answer-deck-flag-left",
            NotSent::Earlier => "answer-deck-flag-earlier",
        }),
    }
}

/// What became of an answer that no card tells of. `host` is where it was
/// given. Of an answer of an earlier run only that is known here.
pub(super) fn note(note: &Note, host: &str) -> String {
    if note.title.is_empty() {
        return with(
            match note.ending {
                Ending::Unseen => "answer-deck-note-earlier-unseen",
                Ending::Superseded(_) | Ending::Gone => "answer-deck-note-earlier",
            },
            "host",
            host,
        );
    }
    i18n::text_with(
        match note.ending {
            Ending::Superseded(Why::Terminal) => "answer-deck-note-terminal",
            Ending::Superseded(Why::Gone) => "answer-deck-note-gone-agent",
            Ending::Superseded(Why::Unused) => "answer-deck-note-unused",
            Ending::Superseded(Why::Unsaid) => "answer-deck-note-superseded",
            Ending::Gone => "answer-deck-note-not-sent",
            Ending::Unseen => "answer-deck-note-unseen",
        },
        &[
            ("choice", note.choice.as_str().into()),
            ("title", note.title.as_str().into()),
        ],
    )
}

pub(super) fn caution(caution: Caution) -> String {
    text(match caution {
        Caution::Lasting => "answer-deck-again-lasting",
        Caution::HighRisk => "answer-deck-again-high-risk",
        Caution::Flagged => "answer-deck-again-flagged",
        Caution::Marks => "answer-deck-again-marks",
        Caution::NotSaid => "answer-deck-again-not-said",
        Caution::NotSeen(lines) => return count("answer-deck-again-not-seen", lines),
    })
}

pub(super) fn risk(risk: Risk) -> String {
    text(match risk {
        Risk::Low => "answer-deck-risk-low",
        Risk::Medium => "answer-deck-risk-medium",
        Risk::High => "answer-deck-risk-high",
    })
}

pub(super) fn notice(blocked: &Blocked) -> String {
    let app = if blocked.app.is_empty() {
        text("answer-deck-notice-agent")
    } else {
        blocked.app.clone()
    };
    with(
        match blocked.kind {
            Kind::Permission => "answer-deck-notice-permission",
            Kind::Question => "answer-deck-notice-question",
            Kind::Auth => "answer-deck-notice-auth",
            Kind::Other => "answer-deck-notice-other",
        },
        "app",
        &app,
    )
}
