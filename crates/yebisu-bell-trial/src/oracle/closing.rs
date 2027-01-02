//! When and why a question stopped being open.

use crate::evidence::{AskFacts, Attempt, Episode, Evidence, Micros, Span};
use crate::schedule::Terminal;

use super::facts::{ask, effects_on, result, unanswered_on};
use super::truth::is_committed;

/// Microseconds after its lifetime in which a question may still count as open.
pub const EXPIRY_SLACK: Micros = 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// A press the agent was seen to follow.
    Device,
    /// A press that was too late: somebody at the terminal was faster.
    Overtaken,
    /// A press of which nobody knows what became.
    Unproven,
    /// A press that was committed when the program was killed. The end may be
    /// written down by that start or by the next.
    Cut,
    Terminal,
    /// The agent itself is gone.
    Gone,
    Expiry,
    Stop,
    /// The runner ended the agent to clean up.
    Sweep,
    /// The hook ended and nobody had a reason.
    Abandoned,
}

/// The words `by` and `reason` of a `resolved` line.
type Ends = &'static [(&'static str, &'static str)];

const ANSWERED: (&str, &str) = ("device", "answered");
const TERMINAL: (&str, &str) = ("terminal", "answered_at_terminal");
const EXPIRED: (&str, &str) = ("expiry", "expired");
const WITHDRAWN: (&str, &str) = ("agent_gone", "withdrawn");

pub struct Closer<'a> {
    pub span: Span,
    pub cause: Cause,
    /// The answer that closed it.
    pub by: Option<&'a Attempt>,
}

impl Closer<'_> {
    /// Words the contract allows behind `closed` for this cause.
    pub fn reasons(&self) -> &'static [&'static str] {
        match self.cause {
            Cause::Device => &["answered"],
            // While the press is handed over, others hear `answered`.
            Cause::Overtaken => &["answered_at_terminal", "answered"],
            Cause::Unproven => &["withdrawn", "answered"],
            Cause::Cut => &["answered", "withdrawn", "unknown_question"],
            Cause::Terminal => &["answered_at_terminal"],
            Cause::Gone => &["withdrawn", "answered_at_terminal"],
            Cause::Expiry => &["expired"],
            Cause::Stop => &["unknown_question", "withdrawn"],
            Cause::Sweep | Cause::Abandoned => {
                &["withdrawn", "answered_at_terminal", "expired", "answered"]
            }
        }
    }

    pub fn ends(&self) -> Ends {
        match self.cause {
            Cause::Device => &[ANSWERED],
            Cause::Overtaken | Cause::Terminal => &[TERMINAL],
            Cause::Unproven | Cause::Stop => &[WITHDRAWN],
            Cause::Cut => &[ANSWERED, TERMINAL, WITHDRAWN],
            Cause::Expiry => &[EXPIRED],
            // From outside, a hook that is killed because its agent is gone
            // looks like one that Claude Code ended, and the other way round.
            Cause::Gone | Cause::Sweep => &[WITHDRAWN, TERMINAL],
            Cause::Abandoned => &[WITHDRAWN, TERMINAL, EXPIRED],
        }
    }
}

fn cause_of(how: Terminal, turn: bool) -> Option<Cause> {
    match how {
        // The next message is the answer to the end of a turn.
        Terminal::NewPrompt if turn => Some(Cause::Terminal),
        Terminal::ToolRan | Terminal::Started | Terminal::Refuse => Some(Cause::Terminal),
        // Claude Code ends a hook with SIGTERM, and the hook can say so. One that
        // is killed outright says nothing: whether somebody has answered at the
        // terminal, or the dialog is still open there, cannot be known.
        Terminal::Kill | Terminal::Close => Some(Cause::Gone),
        // The dialog can still be open.
        Terminal::NewPrompt => None,
    }
}

/// Everything that ended this question, or tried to at the same time.
pub fn closers<'a>(evidence: &'a Evidence, episode: &'a Episode) -> Vec<Closer<'a>> {
    let mut found = Vec::new();
    for attempt in effects_on(evidence, &episode.question) {
        if attempt.envelope.question == episode.id {
            found.push(Closer {
                span: attempt.span,
                cause: match result(attempt) {
                    "lost" => Cause::Overtaken,
                    "unknown" => Cause::Unproven,
                    _ => Cause::Device,
                },
                by: Some(attempt),
            });
        }
    }
    for attempt in unanswered_on(evidence, &episode.question) {
        if attempt.envelope.question == episode.id && is_committed(evidence, attempt) {
            found.push(Closer {
                span: attempt.span,
                cause: Cause::Cut,
                by: Some(attempt),
            });
        }
    }
    let Some(ask) = ask(evidence, &episode.question) else {
        return found;
    };
    let mut close = |span, cause| {
        found.push(Closer {
            span,
            cause,
            by: None,
        });
    };
    if let Some((how, span)) = ask.terminal
        && let Some(cause) = cause_of(how, ask.turn)
    {
        // An answer that comes before the program can know of it may still be
        // handed over. The agent does not take it, see `truth`.
        let to = span.to.max(ask.known_by);
        close(Span { to, ..span }, cause);
    }
    let lives = evidence.lives_of(&episode.card.host);
    let lifetime = evidence.lifetime_ms * 1000;
    // The question was made between the hook's start and its first card. A
    // program may look for expired questions only every second.
    close(
        Span {
            from: ask.asked + lifetime,
            to: episode
                .expired
                .unwrap_or(episode.seen + lifetime + EXPIRY_SLACK),
        },
        Cause::Expiry,
    );
    if let Some((_, stop)) = lives.get(episode.life).and_then(|life| life.stop) {
        let to = lives
            .get(episode.life + 1)
            .map_or(u64::MAX, |next| next.start.to);
        close(
            Span {
                from: stop.from,
                to,
            },
            Cause::Stop,
        );
    }
    if let Some(ended) = ask.ended_at
        && ask.output.is_empty()
    {
        let span = Span {
            from: ask.swept.unwrap_or(ended),
            to: ended,
        };
        if ask.swept.is_some() {
            close(span, Cause::Sweep);
        } else if !found.iter().any(|closer| closer.span.from <= ended) {
            found.push(Closer {
                span,
                cause: Cause::Abandoned,
                by: None,
            });
        }
    }
    found.sort_by_key(|closer| closer.span.to);
    found
}

/// The closer that came first, with the ones too close to tell apart.
pub fn first<'a, 'b>(closers: &'b [Closer<'a>]) -> Vec<&'b Closer<'a>> {
    let Some(earliest) = closers.iter().map(|closer| closer.span.to).min() else {
        return Vec::new();
    };
    closers
        .iter()
        .filter(|closer| closer.span.from <= earliest)
        .collect()
}

/// One word for the report.
pub fn ended(evidence: &Evidence, ask: &AskFacts) -> &'static str {
    let Some(episode) = evidence
        .episodes
        .iter()
        .find(|episode| episode.question == ask.question)
    else {
        return "never seen";
    };
    let closers = closers(evidence, episode);
    match first(&closers).first().map(|closer| closer.cause) {
        Some(Cause::Device) => "answered",
        Some(Cause::Unproven) => "answered, without a proof",
        Some(Cause::Cut) => "answered, then the program was killed",
        Some(Cause::Terminal | Cause::Overtaken) => "answered at the terminal",
        Some(Cause::Gone) => "the agent was gone",
        Some(Cause::Expiry) => "expired",
        Some(Cause::Stop) => "ended by a restart",
        Some(Cause::Sweep) => "still open at the end",
        Some(Cause::Abandoned) => "given up by the program",
        None => "open",
    }
}
