//! What the origin keeps beside the desk: the way back to the agent, the
//! evidence, and for a while what belonged to questions that ended.

use super::terminal::Place;
use crate::source::{Episode, HandOff, SourceName};
use std::{collections::VecDeque, sync::Arc};
use tokio::sync::oneshot;
use yebisu_bell_core::{
    card::Card,
    id::{DeviceId, QuestionId, RequestId},
    record::Proof,
};

/// All evidence in memory, in bytes. Texts are at most 512 KiB, so this holds
/// at least 64 of them; the oldest go first.
const MAX_EVIDENCE: usize = 32 * 1024 * 1024;
/// Ended questions whose evidence or later resumption is still of interest.
const MAX_ENDED: usize = 1_024;

/// Names one waiting episode among all sources.
pub(super) type EpisodeOf = (SourceName, Episode);

/// The press whose answer is being handed over.
#[derive(Clone, Debug)]
pub(super) struct Press {
    pub device: DeviceId,
    pub request: RequestId,
    pub content: String,
}

/// A question the devices know: open, or being handed over.
pub(super) struct Live {
    pub card: Card,
    pub episode: EpisodeOf,
    pub place: Place,
    pub evidence: Option<Arc<str>>,
    /// Taken by the one hand-over. Dropping it tells the source to stop waiting.
    pub channel: Option<oneshot::Sender<HandOff>>,
    pub expires_at: u64,
    pub press: Option<Press>,
    /// When the agent was seen working, if its hand-over is not reported yet;
    /// on the monotonic clock.
    pub resumed: Option<u64>,
    /// The agent has already said who allowed the call.
    pub proved: Option<Proof>,
    /// The source's end was already gone at the last look.
    pub abandoned: bool,
}

struct Ended {
    question: QuestionId,
    /// `None` once the agent was seen working again.
    episode: Option<EpisodeOf>,
    place: Place,
    evidence: Option<Arc<str>>,
    /// When place and evidence are forgotten, on the monotonic clock.
    until: u64,
}

/// An answered question whose call has started; the agent says who allowed it
/// when the call has ended, which can take hours.
struct Started {
    episode: EpisodeOf,
    question: QuestionId,
    request: RequestId,
}

/// A few hundred entries at most, so plain lists are fast enough and keep the
/// order of asking.
#[derive(Default)]
pub(super) struct Questions {
    live: Vec<Live>,
    ended: VecDeque<Ended>,
    /// What the ended ones were asked as. A source can ask again hours later.
    names: VecDeque<(EpisodeOf, QuestionId)>,
    started: VecDeque<Started>,
}

impl Questions {
    pub(super) fn open(&mut self, question: Live) {
        self.live.push(question);
        self.shed_evidence();
    }

    pub(super) fn live(&self) -> &[Live] {
        &self.live
    }

    pub(super) fn live_mut(&mut self) -> impl Iterator<Item = &mut Live> {
        self.live.iter_mut()
    }

    pub(super) fn get_mut(&mut self, question: &QuestionId) -> Option<&mut Live> {
        self.live
            .iter_mut()
            .find(|live| live.card.question == *question)
    }

    pub(super) fn find_mut(&mut self, episode: EpisodeOf) -> Option<&mut Live> {
        self.live.iter_mut().find(|live| live.episode == episode)
    }

    /// Moves a question that ended out of the live ones and returns it. Its
    /// channel closes when the caller drops it.
    pub(super) fn end(&mut self, question: &QuestionId, until: u64) -> Option<Live> {
        let index = self
            .live
            .iter()
            .position(|live| live.card.question == *question)?;
        let live = self.live.remove(index);
        self.ended.push_back(Ended {
            question: *question,
            episode: Some(live.episode),
            place: live.place.clone(),
            evidence: live.evidence.clone(),
            until,
        });
        while self.ended.len() > MAX_ENDED {
            self.ended.pop_front();
        }
        self.names.push_back((live.episode, *question));
        if self.names.len() > MAX_ENDED {
            self.names.pop_front();
        }
        Some(live)
    }

    /// The question as which an episode that has ended was asked.
    pub(super) fn asked_as(&self, episode: EpisodeOf) -> Option<QuestionId> {
        let mut names = self.names.iter();
        let found = names.find(|(known, _)| *known == episode)?;
        Some(found.1)
    }

    /// The ended question of an episode, once: an agent resumes only once.
    pub(super) fn resumed(&mut self, episode: EpisodeOf) -> Option<QuestionId> {
        let ended = self
            .ended
            .iter_mut()
            .find(|ended| ended.episode == Some(episode))?;
        ended.episode = None;
        Some(ended.question)
    }

    /// The call that `request` allowed is under way. To be called before the
    /// question ends.
    pub(super) fn started(&mut self, question: QuestionId, request: RequestId) {
        let Some(live) = self.get_mut(&question) else {
            return;
        };
        let episode = live.episode;
        self.started.push_back(Started {
            episode,
            question,
            request,
        });
        while self.started.len() > MAX_ENDED {
            self.started.pop_front();
        }
    }

    /// The started question of an episode, once: the agent names one decider.
    pub(super) fn proved(&mut self, episode: EpisodeOf) -> Option<(QuestionId, RequestId)> {
        let index = self
            .started
            .iter()
            .position(|started| started.episode == episode)?;
        let started = self.started.remove(index)?;
        Some((started.question, started.request))
    }

    pub(super) fn evidence(&self, question: &QuestionId) -> Option<Arc<str>> {
        let live = self
            .live
            .iter()
            .find(|live| live.card.question == *question)
            .map(|live| &live.evidence);
        let ended = || {
            self.ended
                .iter()
                .find(|ended| ended.question == *question)
                .map(|ended| &ended.evidence)
        };
        live.or_else(ended)?.clone()
    }

    pub(super) fn place(&self, question: &QuestionId) -> Option<Place> {
        let live = self
            .live
            .iter()
            .find(|live| live.card.question == *question)
            .map(|live| &live.place);
        let ended = || {
            self.ended
                .iter()
                .find(|ended| ended.question == *question)
                .map(|ended| &ended.place)
        };
        live.or_else(ended).cloned()
    }

    /// Forgets what is no longer needed at `now`.
    pub(super) fn forget(&mut self, now: u64) {
        while self.ended.front().is_some_and(|ended| ended.until <= now) {
            self.ended.pop_front();
        }
    }

    /// When something here has to happen next.
    pub(super) fn next(&self) -> Option<u64> {
        let expiry = self
            .live
            .iter()
            .filter(|live| live.press.is_none())
            .map(|live| live.expires_at)
            .min();
        let forgetting = self.ended.front().map(|ended| ended.until);
        expiry.into_iter().chain(forgetting).min()
    }

    fn shed_evidence(&mut self) {
        let mut total: usize = self
            .live
            .iter()
            .map(|live| &live.evidence)
            .chain(self.ended.iter().map(|ended| &ended.evidence))
            .flatten()
            .map(|evidence| evidence.len())
            .sum();
        let oldest_first = self
            .ended
            .iter_mut()
            .map(|ended| &mut ended.evidence)
            .chain(self.live.iter_mut().map(|live| &mut live.evidence));
        for evidence in oldest_first {
            if total <= MAX_EVIDENCE {
                return;
            }
            total -= evidence.take().map_or(0, |evidence| evidence.len());
        }
    }
}

#[cfg(test)]
mod tests;
