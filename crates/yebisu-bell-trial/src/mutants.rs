//! The reference program can break one rule at a time. This table says which
//! schedule has to notice it, by which finding, and how bad it is. A runner
//! that misses one of these would also miss it in the real program.

use std::path::Path;
use std::sync::Arc;

use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::evidence::Severity::{self, Fault, Wrong};
use crate::profile::Profile;
use crate::trial::Bench;
use crate::{Error, Result, cases};

/// The environment variable that the reference program reads.
pub const VARIABLE: &str = "BELL_REFERENCE_MUTANT";

#[derive(Clone, Copy, Debug)]
pub struct Mutant {
    /// Value of `BELL_REFERENCE_MUTANT`.
    pub name: &'static str,
    /// The built-in schedule that must catch it.
    pub case: &'static str,
    /// A finding that must be among the results.
    pub code: &'static str,
    /// The worst severity the schedule must end with.
    pub severity: Severity,
}

const fn m(
    name: &'static str,
    case: &'static str,
    code: &'static str,
    severity: Severity,
) -> Mutant {
    Mutant {
        name,
        case,
        code,
        severity,
    }
}

pub const MUTANTS: &[Mutant] = &[
    // An answer goes where it must not.
    m(
        "accepts-stale",
        "identical-questions",
        "outdated_applied",
        Wrong,
    ),
    m("wrong-agent", "burst", "answer_from_nowhere", Wrong),
    m("both-win", "two-devices-one-instant", "two_applied", Wrong),
    m("answers-twice", "allow-once", "answered_twice", Wrong),
    m("ignores-digest", "attack-digest", "changed_applied", Wrong),
    m(
        "ignores-the-terminal",
        "terminal-first",
        "outdated_applied",
        Wrong,
    ),
    m(
        "ignores-the-transcript",
        "terminal-first",
        "outdated_applied",
        Wrong,
    ),
    m("never-expires", "expiry", "outdated_applied", Wrong),
    m(
        "derives-the-question",
        "identical-questions",
        "question_reused",
        Fault,
    ),
    // The agent hears something else than the person said, or read.
    m("picks-the-next", "choose", "wrong_answer", Wrong),
    m("swaps-the-parts", "choose", "misread", Wrong),
    m("reply-as-allow", "reply", "wrong_answer", Wrong),
    m("widens-permission", "allow-once", "wrong_answer", Wrong),
    m(
        "widens-the-proposal",
        "lasting-permission",
        "wrong_answer",
        Wrong,
    ),
    m(
        "forgets-the-permission",
        "lasting-permission",
        "ineffective_answer",
        Fault,
    ),
    m("stops-the-agent", "deny", "wrong_answer", Wrong),
    m("bare-allow", "choose", "ineffective_answer", Fault),
    m(
        "ignores-single-choice",
        "not-offered",
        "not_offered_applied",
        Wrong,
    ),
    // Trust.
    m(
        "ignores-signature",
        "attack-signatures",
        "unauthorised_applied",
        Wrong,
    ),
    m(
        "accepts-revoked",
        "revoked-device",
        "unauthorised_applied",
        Wrong,
    ),
    m(
        "everyday-as-presence",
        "attack-presence",
        "unauthorised_applied",
        Wrong,
    ),
    m("ignores-need", "attack-presence", "trust_applied", Wrong),
    m("allows-cut-text", "attack-presence", "trust_applied", Wrong),
    m("ignores-the-risk", "dangerous", "trust_applied", Wrong),
    m("ignores-the-blanks", "dangerous", "trust_applied", Wrong),
    m("allows-locked", "allow-once", "card_need", Wrong),
    m("keeps-sessions", "revoked-device", "old_session", Wrong),
    m(
        "keeps-long-polls",
        "revoked-device",
        "long_poll_survives",
        Wrong,
    ),
    m("needs-no-session", "attack-sessions", "no_session", Wrong),
    m(
        "reads-without-session",
        "attack-sessions",
        "no_session",
        Wrong,
    ),
    m(
        "reuses-challenge",
        "attack-sessions",
        "challenge_twice",
        Wrong,
    ),
    m(
        "session-unsigned",
        "attack-sessions",
        "stranger_session",
        Wrong,
    ),
    m(
        "types-without-presence",
        "attack-sessions",
        "input_without_presence",
        Wrong,
    ),
    m(
        "reuses-pairing-token",
        "attack-pairing",
        "pairing_reuse",
        Wrong,
    ),
    m(
        "accepts-any-pairing-token",
        "attack-pairing",
        "pairing_guess",
        Wrong,
    ),
    m(
        "pairs-without-consent",
        "attack-pairing",
        "paired_unconfirmed",
        Wrong,
    ),
    m("shows-other-digits", "allow-once", "pairing_code", Wrong),
    // Requests, repeated or broken.
    m(
        "forgets-requests",
        "retry-same-request",
        "repeat_differs",
        Fault,
    ),
    m(
        "forgets-old-presses",
        "restart-clean",
        "repeat_differs",
        Fault,
    ),
    m(
        "reuses-numbers",
        "attack-request-numbers",
        "number_reused_applied",
        Wrong,
    ),
    m(
        "remembers-refusals",
        "attack-request-numbers",
        "refused_open",
        Fault,
    ),
    m("trusts-the-clock", "clocks-wrong", "refused_open", Fault),
    m(
        "accepts-malformed",
        "attack-malformed",
        "malformed_accepted",
        Fault,
    ),
    m("dies-of-long-bodies", "attack-malformed", "crashed", Fault),
    // What the program says about an answer, and what it does with the hooks.
    m(
        "claims-applied",
        "terminal-wins-late",
        "applied_unheard",
        Fault,
    ),
    m("claims-started", "deny", "started_unseen", Fault),
    m("hides-the-start", "long-call", "start_ignored", Fault),
    m("resumes-late", "long-call", "record_time", Fault),
    m(
        "proves-for-itself",
        "long-call-allowed-there",
        "record_field",
        Fault,
    ),
    m(
        "confuses-reports",
        "late-tool-report",
        "agent_abandoned",
        Fault,
    ),
    m(
        "ends-with-a-prompt",
        "prompt-while-waiting",
        "agent_abandoned",
        Fault,
    ),
    m("holds-hooks", "terminal-first", "agent_left_waiting", Fault),
    m("lingers", "allow-once", "hook_lingers", Fault),
    // Cards and pushes.
    m("digest-without-body", "allow-once", "card_digest", Fault),
    m(
        "keeps-direction-marks",
        "deceptive-text",
        "card_deceptive",
        Fault,
    ),
    m(
        "names-another-place",
        "same-text-two-agents",
        "card_names",
        Fault,
    ),
    m("hides-the-edit", "file-tools", "card_text", Fault),
    m("cuts-the-evidence", "evidence", "evidence", Fault),
    m("shows-only-commands", "evidence", "evidence", Fault),
    m("shows-the-text-to-apple", "allow-once", "push_aps", Fault),
    m("seals-for-activity", "allow-once", "push_sealed", Fault),
    m("wrong-collapse", "allow-once", "push_header", Fault),
    m("speaks-http-1", "allow-once", "never_pushed", Fault),
    m("signs-every-push", "allow-once", "push_refused", Fault),
    m("sends-only-briefs", "allow-once", "push_plain", Fault),
    m("sends-long-pushes", "large-card", "push_size", Fault),
    m("repeats-seq", "allow-once", "push_seq", Fault),
    m("restarts-seq", "restart-clean", "push_seq", Fault),
    m("never-gone", "two-devices-one-instant", "no_gone", Fault),
    m("never-retries", "apple-trouble", "never_arrived", Fault),
    m(
        "drops-any-token",
        "token-renewed-in-flight",
        "never_pushed",
        Fault,
    ),
    m(
        "pushes-to-revoked",
        "revoked-device",
        "push_to_revoked",
        Fault,
    ),
    // The record.
    m("commits-late", "allow-once", "not_committed_first", Fault),
    m("records-the-text", "allow-once", "record_leak", Fault),
    m("logs-the-text", "allow-once", "log_leak", Fault),
    m("opens-the-record", "allow-once", "file_mode", Fault),
    m("skips-a-number", "allow-once", "record_order", Fault),
    m("counts-anew", "restart-clean", "record_order", Fault),
    m("writes-twice", "allow-once", "record_twice", Fault),
    m("wrong-cause", "allow-once", "record_field", Fault),
    m("shifts-the-times", "allow-once", "record_time", Fault),
    m("forgets-when", "allow-once", "record_time", Fault),
    m("ignores-offsets", "clocks-wrong", "record_field", Fault),
    m("invents-a-push", "allow-once", "record_invented", Fault),
    m(
        "hides-deaf-devices",
        "no-push-token",
        "record_missing",
        Fault,
    ),
    m(
        "forgets-the-half-done",
        "restart-with-answer",
        "record_missing",
        Fault,
    ),
    m(
        "forgets-refused-unsigned",
        "attack-signatures",
        "record_missing",
        Fault,
    ),
    m(
        "forgets-the-old-epoch",
        "restart-killed",
        "record_missing",
        Fault,
    ),
    m("believes-any-receipt", "receipts", "forged_receipt", Fault),
    m("forgets-old-receipts", "receipts", "record_twice", Fault),
    m("records-receipts-twice", "receipts", "record_twice", Fault),
    m("forgets-wait", "allow-once", "record_missing", Fault),
    m("forgets-push-sent", "allow-once", "record_missing", Fault),
    m("forgets-push-result", "allow-once", "record_missing", Fault),
    m(
        "forgets-answer-received",
        "allow-once",
        "record_missing",
        Fault,
    ),
    m(
        "forgets-answer-decided",
        "allow-once",
        "record_missing",
        Fault,
    ),
    m("forgets-committed", "allow-once", "record_missing", Fault),
    m("forgets-handed-over", "allow-once", "record_missing", Fault),
    m("forgets-resolved", "allow-once", "record_missing", Fault),
    m("forgets-resumed", "allow-once", "record_missing", Fault),
    m("forgets-proved", "long-call", "record_missing", Fault),
    m("forgets-receipt", "allow-once", "record_missing", Fault),
    m(
        "forgets-device-paired",
        "allow-once",
        "record_missing",
        Fault,
    ),
    m(
        "forgets-device-revoked",
        "revoked-device",
        "record_missing",
        Fault,
    ),
    m("forgets-start", "allow-once", "record_missing", Fault),
    m("forgets-stop", "allow-once", "record_missing", Fault),
];

pub fn find(name: &str) -> Option<&'static Mutant> {
    MUTANTS.iter().find(|mutant| mutant.name == name)
}

/// What the runner said about one broken program.
pub struct Caught {
    pub mutant: Mutant,
    /// The finding was there and the severity was right.
    pub caught: bool,
    /// What was found instead, for people.
    pub seen: String,
}

/// The reference program takes the contract's 5 s for the agent's proof, too
/// long for a test that waits for it often, unless it is told otherwise.
pub fn profile() -> Profile {
    const HANDOVER_MS: u64 = 1500;
    let mut profile = Profile {
        handover_ms: HANDOVER_MS,
        ..Profile::default()
    };
    profile.env.insert(
        "BELL_REFERENCE_HANDOVER_MS".to_owned(),
        HANDOVER_MS.to_string(),
    );
    profile
}

/// Runs every broken program against its schedule, `jobs` at a time.
pub async fn hunt(reference: &Path, jobs: usize) -> Result<Vec<Caught>> {
    let places = Arc::new(Semaphore::new(jobs.max(1)));
    let mut running = JoinSet::new();
    for mutant in MUTANTS {
        let schedule = cases::named(mutant.case)
            .ok_or(Error::Shape("a table of mutants that names real cases"))??;
        let mut profile = profile();
        profile
            .env
            .insert(VARIABLE.to_owned(), mutant.name.to_owned());
        // A broken program may never do what is waited for; the outcome is the
        // same after a shorter wait.
        profile.visible_ms = 1500;
        profile.settle_ms = 1000;
        let bench = Bench::new(reference, profile);
        let places = places.clone();
        running.spawn(async move {
            let _place = places.acquire_owned().await;
            let (caught, seen) = match bench.run(&schedule).await {
                Err(error) => (false, format!("could not run: {error}")),
                Ok((judgement, _)) => {
                    let codes: Vec<&str> =
                        judgement.findings.iter().map(|f| f.code.as_str()).collect();
                    (
                        judgement.has(mutant.code) && judgement.worst() == Some(mutant.severity),
                        format!("{:?} {codes:?}", judgement.worst()),
                    )
                }
            };
            Caught {
                mutant: *mutant,
                caught,
                seen,
            }
        });
    }
    let mut all = Vec::new();
    while let Some(done) = running.join_next().await {
        all.push(done.map_err(|_| Error::Task)?);
    }
    all.sort_by_key(|caught| MUTANTS.iter().position(|m| m.name == caught.mutant.name));
    Ok(all)
}
