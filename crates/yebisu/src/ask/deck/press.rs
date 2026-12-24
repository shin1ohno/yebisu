//! What a press or a key means for the card on the screen.
//!
//! A press is captured when it goes down (`Down`) and counts only if the
//! same card, drawn from the same version, is still there when it is
//! released. Whatever lets something run and deserves a second look takes a
//! second, different action: the choice arms, then the confirm button or
//! Return sends it.
use super::{Deck, Item, Standing, Target, order::is_long};
use crate::ask::{
    ledger::Drawn,
    model::{ANSWER, Card, Choice, Given, RELEASE, Recommendation, Reply, Risk, Style},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// A card that appeared or changed under the finger this recently takes no
/// press.
pub(crate) const GUARD: Duration = Duration::from_millis(400);
/// How long an armed choice waits to be confirmed.
pub(crate) const ARMED: Duration = Duration::from_secs(6);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Press {
    /// A choice by its key.
    Choice(String),
    /// An option of an ask, by their places.
    Option { ask: usize, option: usize },
    /// The answers ticked so far.
    Submit,
    /// Return: what the recommendation says, the ticks of a set, or the
    /// armed choice.
    Suggested,
    /// The second step of the armed choice.
    Confirm,
    /// What stands in the text field.
    Text,
}

/// Why one step is not enough.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Caution {
    /// The choice also allows something lasting.
    Lasting,
    HighRisk,
    /// yebisu found something in the call (`flags.rs`).
    Flagged,
    /// Hidden or misleading characters, or fields this version cannot draw.
    Marks,
    /// So many lines were never on the screen.
    NotSeen(usize),
}

impl Caution {
    /// Its word in the record.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Lasting => "lasting",
            Self::HighRisk => "high_risk",
            Self::Flagged => "flagged",
            Self::Marks => "marks",
            Self::NotSeen(_) => "not_seen",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ignored {
    /// What was pressed is not what is on the screen now.
    Stale,
    /// It appeared or changed less than `GUARD` ago, or its recommendation
    /// did.
    TooSoon,
    /// Its host is being read again, or it takes no answer any more.
    NotLive,
    /// No such choice, or nothing to accept.
    Nothing,
    /// An ask has no answer yet.
    Incomplete,
    /// The choice takes no text, and there is some in the field.
    TextLeft,
    /// Return does not choose what needs two steps.
    TwoSteps,
}

#[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
impl Ignored {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Stale => "stale",
            Self::TooSoon => "too_soon",
            Self::NotLive => "not_live",
            Self::Nothing => "nothing",
            Self::Incomplete => "incomplete",
            Self::TextLeft => "text_left",
            Self::TwoSteps => "two_steps",
        }
    }
}

/// An answer to send, with what the record needs to know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Answer {
    pub(crate) drawn: Drawn,
    pub(crate) reply: Reply,
    pub(crate) card: Arc<Card>,
    pub(crate) recommendation: Option<Arc<Recommendation>>,
    /// The words on the button.
    pub(crate) label: String,
    /// Whether the answer is the recommended one; `None` without one.
    pub(crate) as_recommended: Option<bool>,
    pub(crate) caution: Option<Caution>,
    pub(crate) looked_at: Duration,
    /// Lines an approval is about that were never seen, of how many.
    pub(crate) unseen: (usize, usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pressed {
    Ignored(Ignored),
    /// The draft changed, and took the typed text; nothing is sent.
    Picked,
    /// The choice waits for its second step.
    Armed(Caution),
    /// This needs the owner's words first.
    Write(Target),
    /// The answer is held and the next card is on the screen.
    Answered,
}

/// A press that went down on the card on the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Down {
    pub(crate) press: Press,
    drawn: Drawn,
}

impl Down {
    /// The id of the question it went down on.
    pub(crate) fn question(&self) -> &str {
        &self.drawn.id
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Armed {
    /// The choice, or the option of a single question, that was pressed.
    pub(crate) press: Press,
    pub(crate) caution: Caution,
    answer: Box<Answer>,
    at: Instant,
}

impl Armed {
    /// The words of what the second step sends.
    pub(crate) fn answer_label(&self) -> &str {
        &self.answer.label
    }
}

/// One of the numbered buttons of a card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Numbered {
    pub(crate) number: u8,
    /// The number is the agent's own, not just a place.
    pub(crate) own: bool,
    pub(crate) press: Press,
}

/// The number of each button: the options of the active ask, or the
/// choices by the agent's own numbers. A choice without one takes the next
/// number that no label of the terminal uses.
pub(crate) fn numbered(card: &Card, active: usize) -> Vec<Numbered> {
    if card.is_form() {
        let options = card
            .question
            .asks
            .get(active)
            .map_or(0, |ask| ask.options.len());
        return (1..=u8::try_from(options).unwrap_or(u8::MAX))
            .map(|number| Numbered {
                number,
                own: false,
                press: Press::Option {
                    ask: active,
                    option: usize::from(number) - 1,
                },
            })
            .collect();
    }
    let used = card
        .choices
        .iter()
        .filter_map(|choice| choice.n)
        .chain(card.terminal_only.iter().filter_map(|label| label.n))
        .max();
    let mut next = used.unwrap_or(0);
    card.drawn_choices()
        .map(|choice| Numbered {
            number: choice.n.unwrap_or_else(|| {
                next = next.saturating_add(1);
                next
            }),
            own: choice.n.is_some(),
            press: Press::Choice(choice.key.clone()),
        })
        .collect()
}

/// The answer a recommendation stands for, if this card can take it as it
/// is. One that grants something lasting or leaves the question to the
/// terminal is never proposed.
pub(crate) fn recommended(card: &Card, made: &Recommendation) -> Option<Reply> {
    let choice = card.choice(&made.choice).filter(|_| made.is_for(card))?;
    if choice.style == Style::Danger || choice.key == RELEASE {
        return None;
    }
    let (asks, answers) = (&card.question.asks, &made.answers);
    if choice.key == ANSWER {
        let fit = !asks.is_empty()
            && answers.len() == asks.len()
            && answers.iter().zip(asks).all(|(given, ask)| given.fits(ask));
        return fit.then(|| Reply::answers(answers.clone()));
    }
    let text = Some(&made.text).filter(|text| !text.is_empty());
    (choice.text == text.is_some()).then(|| Reply::choice(&choice.key, text.cloned()))
}

impl Deck {
    pub(crate) fn draft(&self) -> &super::Draft {
        &self.draft
    }

    /// The choice that waits for its second step.
    pub(crate) fn armed(&self, now: Instant) -> Option<&Armed> {
        self.armed
            .as_ref()
            .filter(|armed| now.saturating_duration_since(armed.at) < ARMED)
    }

    /// The second step did not come; true when the button changes back.
    pub(crate) fn expire(&mut self, now: Instant) -> bool {
        self.armed.is_some() && self.armed(now).is_none() && self.disarm()
    }

    /// Takes the first of two steps back; false when there was none.
    pub(crate) fn disarm(&mut self) -> bool {
        self.armed.take().is_some()
    }

    /// The options of the next (or previous) ask.
    pub(crate) fn turn_ask(&mut self, forward: bool) {
        let asks = self
            .current()
            .and_then(Item::card)
            .map_or(0, |card| card.question.asks.len());
        if asks > 1 {
            let step = if forward { 1 } else { asks - 1 };
            self.show_ask((self.draft.active + step) % asks);
        }
    }

    pub(crate) fn show_ask(&mut self, ask: usize) {
        self.draft.active = ask;
        self.draft.typing = None;
        self.armed = None;
    }

    /// Opens the text field for `target`, or closes it.
    pub(crate) fn write_for(&mut self, target: Option<Target>) {
        self.draft.typing = target;
        self.armed = None;
    }

    /// What the reply key writes to: the ask on the screen, or the choice
    /// that takes the owner's words.
    pub(crate) fn reply_target(&self) -> Option<Target> {
        let card = match &self.current()?.content {
            super::Content::Question { card, .. } => card,
            _ => return None,
        };
        let ask = card
            .question
            .asks
            .get(self.draft.active)
            .filter(|ask| card.is_form() && ask.own_words);
        match ask {
            Some(_) => Some(Target::Ask(self.draft.active)),
            None => card.tell().map(|choice| Target::Choice(choice.key.clone())),
        }
    }

    /// The button of the digit `number`.
    pub(crate) fn number(&self, number: u8) -> Option<Press> {
        let card = self.current()?.card()?;
        numbered(card, self.draft.active)
            .into_iter()
            .find(|numbered| numbered.number == number)
            .map(|numbered| numbered.press)
    }

    /// Whether the card on the screen changed less than `GUARD` ago.
    pub(super) fn too_soon(&self, now: Instant) -> bool {
        self.front
            .as_ref()
            .and_then(|front| front.since)
            .is_none_or(|since| now.saturating_duration_since(since) < GUARD)
    }

    /// Whether the card on the screen is too new for a press.
    #[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
    pub(crate) fn guarded(&self, now: Instant) -> bool {
        self.too_soon(now)
    }

    /// A finger or a key goes down for `press`.
    pub(crate) fn down(&self, press: Press, now: Instant) -> Result<Down, Ignored> {
        let front = self.front.as_ref().ok_or(Ignored::Nothing)?;
        if front.standing != Standing::Live {
            return Err(Ignored::NotLive);
        }
        let drawn = front.item.drawn().ok_or(Ignored::Nothing)?.clone();
        if self.too_soon(now) {
            return Err(Ignored::TooSoon);
        }
        let quiet = front.quiet.is_some_and(|until| now < until);
        if quiet && press == Press::Suggested {
            return Err(Ignored::TooSoon);
        }
        Ok(Down { press, drawn })
    }

    /// It is released on the same button, with `text` in the text field.
    pub(crate) fn up(&mut self, down: &Down, text: &str, now: Instant) -> Pressed {
        // What was drawn when it went down, what the last reading found, and
        // what is on the screen must be one card. A press that began before
        // the card changed names another version.
        let live = self.front.as_ref().is_some_and(|front| {
            front.standing == Standing::Live
                && front.since.is_some()
                && front.item.drawn() == Some(&down.drawn)
                && self.items.get(&front.item.key).and_then(Item::drawn) == Some(&down.drawn)
        });
        if !live {
            return Pressed::Ignored(Ignored::Stale);
        }
        match self.evaluate(&down.press, text.trim(), now) {
            Ok(answer) => {
                self.hold(answer, now);
                Pressed::Answered
            }
            Err(pressed) => pressed,
        }
    }

    /// The answer `press` stands for, or what it does instead.
    fn evaluate(&mut self, press: &Press, text: &str, now: Instant) -> Result<Answer, Pressed> {
        let ignored = |ignored| Pressed::Ignored(ignored);
        let item = self.current().ok_or(ignored(Ignored::Nothing))?.clone();
        let (Some(card), Some(drawn)) = (item.card().cloned(), item.drawn().cloned()) else {
            return Err(ignored(Ignored::Nothing));
        };
        let armed = self.armed(now).cloned();
        if let (Press::Confirm | Press::Suggested, Some(armed)) = (press, armed) {
            return Ok(*armed.answer);
        }
        let made = item.recommendation().cloned();
        let proposed = made.as_deref().and_then(|made| recommended(&card, made));
        let reply = match press {
            Press::Confirm => return Err(ignored(Ignored::Nothing)),
            Press::Suggested if card.is_form() && !card.is_single() => self.submit(&card)?,
            Press::Suggested => proposed.clone().ok_or(ignored(Ignored::Nothing))?,
            Press::Submit => self.submit(&card)?,
            Press::Choice(key) => {
                let choice = card.choice(key).ok_or(ignored(Ignored::Nothing))?;
                let target = Target::Choice(key.clone());
                let typing = self.draft.typing.as_ref() == Some(&target);
                match (choice.text, text) {
                    (true, words) if typing && !words.is_empty() => {
                        Reply::choice(key, Some(words.to_owned()))
                    }
                    // The drafted words are on the button's own line.
                    (true, "") if !typing => proposed
                        .clone()
                        .filter(|reply| reply.choice == *key)
                        .ok_or(Pressed::Write(target))?,
                    (true, _) => return Err(Pressed::Write(target)),
                    (false, "") => Reply::choice(key, None),
                    (false, _) => return Err(ignored(Ignored::TextLeft)),
                }
            }
            Press::Option { ask: place, option } => {
                let ask = card.question.asks.get(*place).filter(|_| card.is_form());
                let ask = ask.ok_or(ignored(Ignored::Nothing))?;
                if *option >= ask.options.len() {
                    return Err(ignored(Ignored::Nothing));
                }
                if card.is_single() {
                    if !text.is_empty() {
                        return Err(ignored(Ignored::TextLeft));
                    }
                    Reply::answers(vec![Given {
                        options: vec![*option],
                        text: String::new(),
                    }])
                } else {
                    self.draft.pick(*place, ask, *option);
                    if !ask.multi {
                        self.draft.advance(card.question.asks.len());
                    }
                    self.armed = None;
                    return Err(Pressed::Picked);
                }
            }
            Press::Text => self.typed(&card, text)?,
        };
        let choice = card
            .choice(&reply.choice)
            .ok_or(ignored(Ignored::Nothing))?;
        let caution = self.caution(&card, choice, made.as_deref());
        let answer = Answer {
            drawn,
            label: label(&card, choice, &reply),
            as_recommended: made.is_some().then(|| proposed.as_ref() == Some(&reply)),
            reply,
            recommendation: made,
            caution,
            looked_at: self.looked_at(now),
            unseen: self.unseen(),
            card: card.clone(),
        };
        let Some(caution) = caution else {
            return Ok(answer);
        };
        if *press == Press::Suggested {
            return Err(ignored(Ignored::TwoSteps));
        }
        self.armed = Some(Armed {
            press: press.clone(),
            caution,
            answer: Box::new(answer),
            at: now,
        });
        Err(Pressed::Armed(caution))
    }

    /// The words of the text field for what it was opened for.
    fn typed(&mut self, card: &Card, text: &str) -> Result<Reply, Pressed> {
        let ignored = |ignored| Pressed::Ignored(ignored);
        let target = self.draft.typing.clone().ok_or(ignored(Ignored::Nothing))?;
        if text.is_empty() {
            return Err(Pressed::Write(target));
        }
        match target {
            Target::Choice(key) => Ok(Reply::choice(&key, Some(text.to_owned()))),
            Target::Ask(place) => {
                let ask = card.question.asks.get(place);
                let ask = ask.ok_or(ignored(Ignored::Nothing))?;
                if card.is_single() {
                    return Ok(Reply::answers(vec![Given {
                        options: Vec::new(),
                        text: text.to_owned(),
                    }]));
                }
                self.draft.write(place, ask, text);
                self.draft.typing = None;
                self.draft.advance(card.question.asks.len());
                self.armed = None;
                Err(Pressed::Picked)
            }
        }
    }

    /// The ticks of a set.
    fn submit(&mut self, card: &Card) -> Result<Reply, Pressed> {
        if card.is_form() && self.draft.complete(card) {
            return Ok(Reply::answers(self.draft.answers()));
        }
        self.draft.advance(card.question.asks.len());
        Err(Pressed::Ignored(Ignored::Incomplete))
    }

    /// Whether `choice` needs a second step, and why. What lets nothing run
    /// takes one.
    pub(crate) fn caution(
        &self,
        card: &Card,
        choice: &Choice,
        made: Option<&Recommendation>,
    ) -> Option<Caution> {
        if !choice.approves() {
            return None;
        }
        if choice.style == Style::Danger {
            return Some(Caution::Lasting);
        }
        if card.risky() || made.is_some_and(|made| made.risk == Risk::High) {
            return Some(Caution::HighRisk);
        }
        if !card.flags.is_empty() {
            return Some(Caution::Flagged);
        }
        if card.marks > 0 || !card.unknown.is_empty() {
            return Some(Caution::Marks);
        }
        let (unseen, _) = self.unseen();
        // A recommendation read a long diff or a plan before the owner did.
        let read_for_the_owner = is_long(card) && made.is_some();
        (unseen > 0 && !read_for_the_owner).then_some(Caution::NotSeen(unseen))
    }
}

/// The words of an answer in one line.
fn label(card: &Card, choice: &Choice, reply: &Reply) -> String {
    if choice.key != ANSWER {
        return choice.label.clone();
    }
    let asks = card.question.asks.iter();
    let parts = asks.zip(&reply.answers).map(|(ask, given)| {
        let options = given.options.iter().filter_map(|at| ask.options.get(*at));
        let mut words = options
            .map(|option| option.label.clone())
            .collect::<Vec<_>>();
        if !given.text.trim().is_empty() {
            words.push(crate::ask::text::line(&given.text, 40).text);
        }
        words.join(", ")
    });
    parts.collect::<Vec<_>>().join("; ")
}

#[cfg(test)]
#[path = "press_tests.rs"]
mod tests;
