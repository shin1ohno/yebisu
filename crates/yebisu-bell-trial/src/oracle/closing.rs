//! When and why a question stopped being open.

use crate::evidence::{AskFacts, Attempt, Episode, Evidence, Micros, Span};
use crate::schedule::Terminal;

use super::facts::{ask, effects_on, result};

/// Microseconds after its lifetime in which a question may still count as open.
pub const EXPIRY_SLACK: Micros = 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    Device,
    Terminal,
    Expiry,
    Stop,
    /// The runner ended the agent to clean up.
    Sweep,
    /// The hook ended and nobody had a reason.
    Abandoned,
}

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
            // The contract does not say which of the two a vanished hook is.
            Cause::Terminal => &["answered_at_terminal", "withdrawn"],
            Cause::Expiry => &["expired"],
            Cause::Stop => &["expired", "unknown_question"],
            Cause::Sweep | Cause::Abandoned => {
                &["withdrawn", "answered_at_terminal", "expired", "answered"]
            }
        }
    }

    /// Words of the record's `by` for this cause.
    pub fn resolved_by(&self) -> &'static [&'static str] {
        match self.cause {
            Cause::Device => &["device"],
            Cause::Terminal | Cause::Sweep => &["terminal", "agentgone"],
            Cause::Expiry => &["expiry", "expired"],
            Cause::Stop => &["expiry", "expired", "agentgone", "restart"],
            Cause::Abandoned => &["terminal", "agentgone", "expiry", "expired"],
        }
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
                    "lost" => Cause::Terminal,
                    _ => Cause::Device,
                },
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
    for other in evidence
        .asks
        .iter()
        .filter(|other| other.agent == ask.agent)
    {
        // A new prompt ends everything its session waited for; a finished tool
        // ends the question about it, and nobody can tell two equal ones apart.
        let ends = match other.terminal {
            Some((Terminal::Kill, _)) => other.question == ask.question,
            Some((Terminal::ToolRan, _)) => {
                other.tool_name == ask.tool_name && other.tool_input == ask.tool_input
            }
            Some((Terminal::NewPrompt, _)) => true,
            Some((Terminal::Close, _)) | None => false,
        };
        if let Some((_, span)) = other.terminal
            && ends
            && span.from >= ask.asked
        {
            close(span, Cause::Terminal);
        }
    }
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
    if let Some((_, stop)) = evidence.lives.get(episode.life).and_then(|life| life.stop) {
        let to = evidence
            .lives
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
            from: ended,
            to: ended,
        };
        if ask.swept {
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
        Some(Cause::Terminal) => "answered at the terminal",
        Some(Cause::Expiry) => "expired",
        Some(Cause::Stop) => "ended by a restart",
        Some(Cause::Sweep) => "still open at the end",
        Some(Cause::Abandoned) => "given up by the program",
        None => "open",
    }
}
