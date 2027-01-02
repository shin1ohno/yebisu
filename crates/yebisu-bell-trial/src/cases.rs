//! The built-in schedules, as data files in `cases/`.

use crate::Result;
use crate::schedule::Schedule;

macro_rules! cases {
    ($($name:literal,)*) => {
        &[$(($name, include_str!(concat!("../cases/", $name, ".json")))),*]
    };
}

/// Name and JSON text of every built-in schedule.
pub const CASES: &[(&str, &str)] = cases![
    // keep-sorted start
    "allow-once",
    "apple-trouble",
    "attack-digest",
    "attack-forged-push",
    "attack-malformed",
    "attack-pairing",
    "attack-presence",
    "attack-replay",
    "attack-request-numbers",
    "attack-sessions",
    "attack-signatures",
    "burst",
    "choose",
    "clocks-wrong",
    "dangerous",
    "deceptive-text",
    "deny",
    "equal-calls-while-cut",
    "equal-open-calls",
    "evidence",
    "expired-token",
    "expiry",
    "file-tools",
    "identical-questions",
    "labels",
    "large-card",
    "lasting-permission",
    "late-tool-report",
    "link",
    "link-cut",
    "link-frozen",
    "link-host-restarts",
    "link-hub-restarts",
    "long-call",
    "long-call-allowed-there",
    "long-call-killed",
    "long-call-restart",
    "mirrored-signature",
    "no-push-token",
    "nobody-reads",
    "not-offered",
    "offline-for-hours",
    "plan",
    "prompt-while-waiting",
    "pushes-lost",
    "pushes-twice-and-reversed",
    "receipts",
    "replaced-question",
    "reply",
    "restart-clean",
    "restart-killed",
    "restart-with-answer",
    "retry-same-request",
    "revoked-by-itself",
    "revoked-device",
    "same-text-two-agents",
    "terminal-first",
    "terminal-race",
    "terminal-wins-late",
    "token-renewed-in-flight",
    "turn-end",
    "two-devices-one-instant",
    "vouched",
    "vouched-forged",
    "watch-out-of-reach",
    // keep-sorted end
];

pub fn all() -> Result<Vec<Schedule>> {
    CASES
        .iter()
        .map(|(name, text)| Schedule::parse(text, name))
        .collect()
}

pub fn named(name: &str) -> Option<Result<Schedule>> {
    CASES
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(name, text)| Schedule::parse(text, name))
}
