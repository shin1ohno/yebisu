//! What the owner task does when something runs out: the disk, or the places for
//! open questions. Both would otherwise look like a quiet phone.

use super::{
    OriginEvent,
    admit::{Admitted, admit},
    questions::Live,
    task::{Owner, millis, resolved_by},
    terminal::Place,
};
use crate::{
    random,
    record::Disk,
    source::{Episode, SourceName},
};
use yebisu_bell_core::{
    ask::{Ask, Stamp},
    card::{Kind, Reply},
    desk::Closed,
    id::QuestionId,
    record::{EndedBy, Event},
    report::TEST_SOURCE,
};

/// The agent's name on a notice of this program.
const SELF: &str = "yebisu-bell";
const LOW: &str = "このホストのディスクに空きがありません。質問を届けられるのはあと少しの間だけです。\
                   空きを作ってください。";
const FAILING: &str = "このホストは記録を書けないため、新しい質問を届けられません。\
                       エージェントには端末で答えてください。空きができると元に戻ります。";

/// What the devices were last told of the disk.
#[derive(Default)]
pub(super) struct Care {
    told: Option<(Disk, QuestionId)>,
    /// When to try again to write what is owed.
    retry_at: u64,
    /// Numbers for the notices, as a source gives them to its questions.
    notices: u64,
}

impl Owner {
    /// Tells the devices once when the record has no room any more, and takes
    /// that back once it has.
    pub(super) async fn look_at_disk(&mut self) {
        let mut disk = self.journal.disk();
        let now = self.now();
        let later = now.saturating_add(millis(self.limits.sweep));
        if disk != Disk::Failing {
            self.care.retry_at = later;
        } else if now >= self.care.retry_at {
            self.care.retry_at = later;
            self.journal.settle().await;
            disk = self.journal.disk();
        }
        if let Some((told, question)) = self.care.told {
            if told == disk && self.desk.is_open(&question) {
                return;
            }
            self.care.told = None;
            self.close(question, Closed::Withdrawn).await;
        }
        let text = match disk {
            Disk::Fine => return,
            Disk::Low => LOW,
            Disk::Failing => FAILING,
        };
        self.care.told = self.notice(text).map(|question| (disk, question));
    }

    /// A notice of this program itself, shown like the question of an agent that
    /// only the terminal can answer. The one kind of card that a device may see
    /// before its line is in the record, because that is what it is about. The
    /// report leaves it out.
    fn notice(&mut self, text: &str) -> Option<QuestionId> {
        let question = random::question().ok()?;
        let (now, wall) = (self.now(), self.clock.wall_ms());
        let name = self.name.borrow().clone();
        let ask = Ask {
            agent: SELF.to_owned(),
            place: String::new(),
            kind: Kind::Text,
            title: SELF.to_owned(),
            body: text.to_owned(),
            parts: Vec::new(),
            reply: Reply::None,
            evidence: text.to_owned(),
        };
        let stamp = Stamp {
            question,
            host: self.host,
            host_name: &name,
            asked_ms: wall,
            expires_ms: wall.saturating_add(self.lifetime_ms),
        };
        let Admitted { card, evidence, .. } = admit(ask, false, stamp).ok()?;
        let expires_at = now.saturating_add(self.lifetime_ms);
        self.desk.open(card.clone(), expires_at).ok()?;
        self.journal.owe(vec![Event::Wait {
            question,
            host: self.host,
            agent: card.agent.clone(),
            source: TEST_SOURCE.to_owned(),
            kind: card.kind.name().to_owned(),
            answerable: false,
            seen_ms: wall,
            expires_ms: card.expires_ms,
            held_ms: 0,
        }]);
        // Counted down, so it never meets the number of a test question.
        self.care.notices += 1;
        let episode = Episode(u64::MAX - self.care.notices);
        self.questions.open(Live {
            card: card.clone(),
            episode: (SourceName::AskTest, episode),
            place: Place::default(),
            evidence: Some(evidence),
            channel: None,
            expires_at,
            press: None,
            resumed: None,
            proved: None,
            abandoned: false,
        });
        self.send(OriginEvent::asked(card));
        self.merge_agents();
        Some(question)
    }

    /// Makes a place for a new question when all are taken. One that no device
    /// can answer goes first, and among those the end of a turn: a session that
    /// was left open must not keep an agent's call from its owner.
    pub(super) async fn make_room(&mut self) {
        if !self.desk.is_full() {
            return;
        }
        let shown_only = self.questions.live().iter().filter(|live| {
            live.press.is_none() && live.channel.is_none() && live.episode.0 != SourceName::AskTest
        });
        let ended_turn = |live: &&Live| live.card.kind == Kind::Text;
        let victim = shown_only
            .clone()
            .find(ended_turn)
            .or_else(|| shown_only.clone().next())
            .map(|live| live.card.question);
        // Not "withdrawn": a question that follows one of the same agent would
        // then be taken for the same one again and wake nobody.
        let reason = Closed::Expired;
        if let Some(question) = victim
            && self.desk.close(&question, reason)
        {
            self.signs.no_room();
            let line = resolved_by(question, EndedBy::NoRoom, reason);
            self.journal.note(vec![line]).await;
            self.forget_live(question, reason, None, false);
        }
    }
}
