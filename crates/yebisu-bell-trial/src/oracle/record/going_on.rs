//! The lines about an answered agent that goes on: `resumed` and `proved`.

use crate::evidence::{AskFacts, Attempt, Episode, Evidence, Micros, Winner};

use super::super::agents::is_heard;
use super::super::facts::{ask, effects_on, has_twin, is_due, life_at, result, unanswered_on};
use super::Book;
use super::times::{ms, slack};

/// The answer to this question that was told to be under way.
fn started<'a>(evidence: &'a Evidence, episode: &'a Episode) -> Option<&'a Attempt> {
    effects_on(evidence, &episode.question)
        .find(|attempt| attempt.envelope.question == episode.id && result(attempt) == "started")
}

/// The program could learn something at this time that belongs to this question,
/// and write it down. One that has started again need not know the agent.
fn could_tell(evidence: &Evidence, episode: &Episode, at: Micros) -> bool {
    is_due(evidence, at) && life_at(evidence, at) == episode.life
}

impl<'a> Book<'a> {
    /// The agent reported the tool that a device had allowed, or was seen
    /// beginning it.
    pub(super) fn resumed(&mut self, episode: &'a Episode) {
        let evidence = self.evidence;
        let ask = ask(evidence, &episode.question);
        let newer = evidence
            .episodes
            .iter()
            .any(|other| other.question == episode.question && other.life > episode.life);
        // Of two equal calls it cannot say which one ran.
        let unsure = effects_on(evidence, &episode.question)
            .any(|attempt| result(attempt) == "unknown")
            && ask.is_some_and(|ask| has_twin(evidence, ask));
        let ran = ask
            .filter(|ask| is_heard(ask) && !newer && !unsure)
            .and_then(|ask| ask.tool_ran);
        let started = started(evidence, episode);
        let due = evidence.expect_resumed
            && (ran.is_some_and(|ran| could_tell(evidence, episode, ran.to))
                || started.is_some_and(|told| could_tell(evidence, episode, told.span.to)));
        let question = Some(episode.question.as_str());
        let Some(line) = self.single("resumed", "question", &episode.id, question, due) else {
            return;
        };
        let Some(won) = ask.and_then(|ask| ask.won) else {
            let text = "resumed, but the agent still waited";
            return self.fault("record_invented", question, text);
        };
        // The agent was seen after it took a decision and before the line; the
        // one that a device was told about, before that.
        let latest = started.map(|told| ms(evidence, told.span.to));
        let latest = latest
            .unwrap_or(u64::MAX)
            .min(line.number("at_ms").unwrap_or(u64::MAX));
        let seen = line.number("seen_ms").unwrap_or_default();
        if seen + slack(evidence) < ms(evidence, won.at)
            || seen > latest.saturating_add(slack(evidence))
        {
            self.fault("record_time", question, "resumed: wrong seen_ms");
        }
    }

    /// The agent has named whose decision it took, for an answer that was told
    /// to be under way, and for no other.
    pub(super) fn proved(&mut self, episode: &'a Episode) {
        let evidence = self.evidence;
        let question = Some(episode.question.as_str());
        let started = started(evidence, episode);
        let ask: Option<&AskFacts> = ask(evidence, &episode.question);
        let named = ask
            .and_then(|ask| ask.won)
            .filter(|won| won.written.is_some());
        let reported = ask.and_then(|ask| ask.tool_ran);
        let due = started.is_some()
            && named.is_some()
            && reported.is_some_and(|ran| could_tell(evidence, episode, ran.to));
        let Some(line) = self.single("proved", "question", &episode.id, question, due) else {
            return;
        };
        let cut = unanswered_on(evidence, &episode.question)
            .find(|attempt| attempt.envelope.question == episode.id);
        let Some(told) = started.or(cut) else {
            let text = "proved, but no answer was started";
            return self.fault("record_invented", question, text);
        };
        let truth = named.map(|won| match won.by {
            Winner::Hook => "applied",
            Winner::Terminal | Winner::Nobody => "lost",
        });
        if line.text("request") != told.envelope.request || Some(line.text("result")) != truth {
            let text = format!("proved is not what the agent said, {truth:?}");
            self.fault("record_field", question, text);
        }
    }
}
