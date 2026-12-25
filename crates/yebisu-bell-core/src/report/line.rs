//! What one line may say. Agents, daemons and devices choose the texts in it,
//! so they are cut and cleaned here, before anything prints them.

use super::input::TEST_SOURCE;
use crate::{
    id::QuestionId,
    record::{Event, Line},
    text,
};

/// Times beyond this cannot be dates in JavaScript, so the line is damaged.
const MAX_TIME: u64 = 8_640_000_000_000_000;
const MAX_NAME: usize = 64;
const MAX_WORD: usize = 32;

/// Whether a question was made to try the way, not by an agent.
pub(super) fn is_test(agent: &str, source: &str) -> bool {
    source == TEST_SOURCE || word(agent) == TEST_SOURCE
}

pub(super) fn question_of(event: &Event) -> Option<QuestionId> {
    match event {
        Event::Wait { question, .. }
        | Event::AnswerReceived { question, .. }
        | Event::AnswerDecided { question, .. }
        | Event::Committed { question, .. }
        | Event::HandedOver { question, .. }
        | Event::Resolved { question, .. }
        | Event::Proved { question, .. }
        | Event::Resumed { question, .. } => Some(*question),
        Event::PushSent { question, .. } | Event::Receipt { question, .. } => *question,
        _ => None,
    }
}

pub(super) fn plausible(line: &Line) -> bool {
    let own = line.at_ms <= MAX_TIME && line.mono_ms <= MAX_TIME && line.seq <= MAX_TIME;
    own && match &line.event {
        Event::Wait {
            seen_ms,
            expires_ms,
            ..
        } => *seen_ms <= MAX_TIME && *expires_ms <= MAX_TIME,
        Event::Resumed { seen_ms, .. } => *seen_ms <= MAX_TIME,
        _ => true,
    }
}

pub(super) fn printable(mut line: Line) -> Line {
    match &mut line.event {
        Event::Start { version, .. } => *version = clean(version),
        Event::Gap { source } => *source = word(source),
        Event::Wait {
            agent,
            source,
            kind,
            ..
        } => {
            *agent = clean(agent);
            *source = word(source);
            *kind = word(kind);
        }
        Event::PushResult {
            reason: Some(reason),
            ..
        } => *reason = clean(reason),
        Event::AnswerReceived { surface, .. } | Event::Receipt { surface, .. } => {
            *surface = word(surface);
        }
        Event::DevicePaired { kind, .. } => *kind = word(kind),
        _ => {}
    }
    line
}

pub(super) fn clean(value: &str) -> String {
    text::cut(&text::clean_line(value), MAX_NAME).0
}

/// A machine word such as `claude_hook`; anything else becomes `other`.
pub(super) fn word(value: &str) -> String {
    let plain = !value.is_empty()
        && value.len() <= MAX_WORD
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
    if plain {
        value.to_ascii_lowercase().replace('-', "_")
    } else {
        "other".to_owned()
    }
}
