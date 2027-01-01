//! What a press or a key means for the card on the screen.
//!
//! What a press does is worked out when it goes down (`Means`), from what
//! the card shows at that moment: the card, its recommendation, the ticks,
//! the words, and the armed choice. When it is released the same is worked
//! out again, and the press counts only if nothing in it is different. So a
//! finger never sends what came under it, whatever it is that came.
//!
//! Whatever lets something run and deserves a second look takes a second,
//! different action: the choice arms, then the confirm button or Return
//! sends it.
use super::{Deck, Draft, Front, Item, Standing, Target, order::is_long};
use crate::ask::{
    ledger::Drawn,
    model::{ANSWER, Ask, Card, Choice, Given, RELEASE, Recommendation, Reply, Risk, Style},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use unicode_width::UnicodeWidthStr;

/// A card that appeared or changed under the finger this recently takes no
/// press.
pub(crate) const GUARD: Duration = Duration::from_millis(400);
/// Full-width characters of a suggested answer in words.
const MAX_WORDS: usize = 120;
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
    /// The suggestion's own words are not all on the screen.
    NotShown,
}

#[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
impl Ignored {
    /// Its word in `qa.state`.
    #[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Stale => "stale",
            Self::TooSoon => "too_soon",
            Self::NotLive => "not_live",
            Self::Nothing => "nothing",
            Self::Incomplete => "incomplete",
            Self::TextLeft => "text_left",
            Self::TwoSteps => "two_steps",
            Self::NotShown => "not_shown",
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
    /// When it was pressed.
    pub(crate) pressed: Instant,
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

/// What a press does with the card as it is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Means {
    Refuse(Ignored),
    /// Sends this at once, or arms it when there is a caution.
    Send {
        reply: Reply,
        caution: Option<Caution>,
    },
    /// Sends the armed choice.
    Confirm(Reply),
    /// Ticks an option of a set, or takes the tick away.
    Tick {
        ask: usize,
        option: usize,
        on: bool,
    },
    /// Takes these words over for an ask of a set; empty ones clear it.
    Take {
        ask: usize,
        words: String,
    },
    /// Opens the text field for this, with these words if it has none.
    Write {
        target: Target,
        words: String,
    },
}

impl Means {
    /// The same, whatever number of lines is still unseen.
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Send { reply, caution },
                Self::Send {
                    reply: its,
                    caution: why,
                },
            ) => {
                let word = |caution: &Option<Caution>| caution.map(Caution::word);
                reply == its && word(caution) == word(why)
            }
            _ => self == other,
        }
    }
}

/// A press that went down on the card on the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Down {
    pub(crate) press: Press,
    drawn: Drawn,
    means: Means,
}

impl Down {
    /// The id of the question it went down on.
    pub(crate) fn question(&self) -> &str {
        &self.drawn.id
    }
}

/// What a recommendation that just came took the place of: for a moment no
/// press does anything that it would not have done before.
#[derive(Clone, Debug)]
pub(super) struct Quiet {
    pub(super) until: Instant,
    pub(super) made: Option<Arc<Recommendation>>,
    pub(super) draft: Draft,
    pub(super) words_shown: bool,
}

/// What a press is worked out from, beside the card.
struct Seen<'a> {
    made: Option<&'a Recommendation>,
    draft: &'a Draft,
    /// The suggestion's own words are on the screen as they are sent.
    words_shown: bool,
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
/// is. One that grants something lasting, leaves the question to the
/// terminal or has more words than can be read is never proposed.
pub(crate) fn recommended(card: &Card, made: &Recommendation) -> Option<Reply> {
    let choice = card.choice(&made.choice).filter(|_| made.is_for(card))?;
    if choice.style == Style::Danger || choice.key == RELEASE {
        return None;
    }
    let (asks, answers) = (&card.question.asks, &made.answers);
    if choice.key == ANSWER {
        let short = |given: &Given| UnicodeWidthStr::width(given.text.trim()) <= 2 * MAX_WORDS;
        let fit = !asks.is_empty()
            && answers.len() == asks.len()
            && answers.iter().zip(asks).all(|(given, ask)| given.fits(ask))
            && answers.iter().all(short);
        return fit.then(|| Reply::answers(answers.clone()));
    }
    // Answers beside another choice contradict it.
    let text = Some(&made.text).filter(|text| !text.is_empty());
    (answers.is_empty() && choice.text == text.is_some())
        .then(|| Reply::choice(&choice.key, text.cloned()))
}

/// The words of its own in a recommended reply, which would go out as the
/// owner's.
pub(crate) fn own_words(reply: &Reply) -> Option<&str> {
    let given = reply.answers.iter().map(|given| given.text.as_str());
    let words = reply.text.as_deref().into_iter().chain(given);
    words.map(str::trim).find(|words| !words.is_empty())
}

impl Deck {
    pub(crate) fn draft(&self) -> &Draft {
        &self.draft
    }

    /// The choice that waits for its second step; never one of another card
    /// than the one on the screen.
    pub(crate) fn armed(&self, now: Instant) -> Option<&Armed> {
        let drawn = self.current().and_then(Item::drawn);
        self.armed.as_ref().filter(|armed| {
            now.saturating_duration_since(armed.at) < ARMED && drawn == Some(&armed.answer.drawn)
        })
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
        self.write_for(None);
        self.draft.active = ask;
    }

    /// Opens the text field for `target`, or closes it.
    pub(crate) fn write_for(&mut self, target: Option<Target>) {
        // Words that a set has taken over already, and suggested ones, are
        // shown to be changed. Left as they were, they are not the owner's
        // and nothing waits for them.
        if let Some(open) = self.draft.typing.clone() {
            let shown = match &open {
                Target::Ask(place) => self.draft.own(*place),
                Target::Choice(key) => self
                    .current()
                    .and_then(Item::recommendation)
                    .filter(|made| made.choice == *key)
                    .map(|made| made.text_shown.trim()),
            };
            if shown == Some(self.words_of(&open)) {
                self.put_words(&open, "");
            }
        }
        if let Some(Target::Ask(place)) = target
            && self.words_of(&Target::Ask(place)).is_empty()
            && let Some(own) = self.draft.own(place).map(str::to_owned)
        {
            self.put_words(&Target::Ask(place), &own);
        }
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
    pub(crate) fn too_soon(&self, now: Instant) -> bool {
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
        let means = self.means(front, &press, &self.seen(front), now);
        if let Some(quiet) = front.quiet.as_ref().filter(|quiet| now < quiet.until) {
            let before = Seen {
                made: quiet.made.as_deref(),
                draft: &quiet.draft,
                words_shown: quiet.words_shown,
            };
            if !means.same(&self.means(front, &press, &before, now)) {
                return Err(Ignored::TooSoon);
            }
        }
        Ok(Down {
            press,
            drawn,
            means,
        })
    }

    fn seen<'a>(&'a self, front: &'a Front) -> Seen<'a> {
        Seen {
            made: front.item.recommendation().map(Arc::as_ref),
            draft: &self.draft,
            words_shown: front.words_shown,
        }
    }

    /// It is released on the same button.
    pub(crate) fn up(&mut self, down: &Down, now: Instant) -> Pressed {
        // The card it went down on, what the last reading found, and what is
        // on the screen must be one, and the press must mean what it meant.
        let stale = Pressed::Ignored(Ignored::Stale);
        let Some(front) = self.front.as_ref() else {
            return stale;
        };
        let live = front.standing == Standing::Live
            && front.since.is_some()
            && front.item.drawn() == Some(&down.drawn)
            && self.items.get(&front.item.key).and_then(Item::drawn) == Some(&down.drawn);
        if !live
            || !self
                .means(front, &down.press, &self.seen(front), now)
                .same(&down.means)
        {
            return stale;
        }
        self.carry_out(down, now)
    }

    fn carry_out(&mut self, down: &Down, now: Instant) -> Pressed {
        match &down.means {
            Means::Refuse(ignored) => {
                if *ignored == Ignored::Incomplete {
                    self.next_ask();
                }
                Pressed::Ignored(*ignored)
            }
            Means::Confirm(_) => {
                let Some(armed) = self.armed(now).cloned() else {
                    return Pressed::Ignored(Ignored::Nothing);
                };
                let mut answer = *armed.answer;
                answer.pressed = now;
                self.hold(answer, now);
                Pressed::Answered
            }
            Means::Send { reply, caution } => {
                let Some(answer) = self.answer(reply, *caution, now) else {
                    return Pressed::Ignored(Ignored::Nothing);
                };
                match *caution {
                    None => {
                        self.hold(answer, now);
                        Pressed::Answered
                    }
                    Some(caution) => {
                        self.armed = Some(Armed {
                            press: down.press.clone(),
                            caution,
                            answer: Box::new(answer),
                            at: now,
                        });
                        Pressed::Armed(caution)
                    }
                }
            }
            Means::Tick { ask, option, .. } => {
                let asked = self.asked(*ask).cloned();
                if let Some(asked) = asked {
                    self.draft.pick(*ask, &asked, *option);
                    if !asked.multi {
                        self.next_ask();
                    }
                }
                self.armed = None;
                Pressed::Picked
            }
            Means::Take { ask, words } => {
                if let Some(asked) = self.asked(*ask).cloned() {
                    self.draft.write(*ask, &asked, words);
                }
                self.put_words(&Target::Ask(*ask), "");
                self.draft.typing = None;
                if !words.is_empty() {
                    self.next_ask();
                }
                self.armed = None;
                Pressed::Picked
            }
            Means::Write { target, words } => {
                if !words.is_empty() {
                    self.put_words(target, words);
                }
                self.write_for(Some(target.clone()));
                Pressed::Write(target.clone())
            }
        }
    }

    fn asked(&self, place: usize) -> Option<&Ask> {
        self.current()?.card()?.question.asks.get(place)
    }

    /// Goes to the next ask without an answer. Its options stand where those
    /// of the one before stood, so it has a first moment of its own.
    fn next_ask(&mut self) {
        let asks = self
            .current()
            .and_then(Item::card)
            .map_or(0, |card| card.question.asks.len());
        if self.draft.advance(asks)
            && let Some(front) = &mut self.front
        {
            front.since = None;
        }
    }

    fn answer(&self, reply: &Reply, caution: Option<Caution>, now: Instant) -> Option<Answer> {
        let item = self.current()?;
        let (card, drawn) = (item.card()?.clone(), item.drawn()?.clone());
        let made = item.recommendation().cloned();
        let proposed = made.as_deref().and_then(|made| recommended(&card, made));
        Some(Answer {
            drawn,
            label: label(&card, reply),
            as_recommended: made.is_some().then(|| proposed.as_ref() == Some(reply)),
            reply: reply.clone(),
            recommendation: made,
            caution,
            looked_at: self.looked_at(now),
            pressed: now,
            unseen: self.unseen(),
            card,
        })
    }

    /// What `press` does with the card of `front`, as `seen`.
    fn means(&self, front: &Front, press: &Press, seen: &Seen<'_>, now: Instant) -> Means {
        let nothing = Means::Refuse(Ignored::Nothing);
        let Some(card) = front.item.card() else {
            return nothing;
        };
        if let (Press::Confirm | Press::Suggested, Some(armed)) = (press, self.armed(now)) {
            return Means::Confirm(armed.answer.reply.clone());
        }
        let proposed = seen.made.and_then(|made| recommended(card, made));
        let set = card.is_form() && !card.is_single();
        let kept = self.has_words();
        let reply = match press {
            Press::Confirm => return nothing,
            Press::Suggested | Press::Submit if kept => {
                return Means::Refuse(Ignored::TextLeft);
            }
            Press::Suggested | Press::Submit if set => {
                if !seen.draft.complete(card) {
                    return Means::Refuse(Ignored::Incomplete);
                }
                Reply::answers(seen.draft.answers())
            }
            Press::Submit => return nothing,
            Press::Suggested => match &proposed {
                None => return nothing,
                Some(reply) if own_words(reply).is_some() && !seen.words_shown => {
                    return Means::Refuse(Ignored::NotShown);
                }
                Some(reply) => reply.clone(),
            },
            Press::Choice(key) => match card.choice(key) {
                None => return nothing,
                Some(choice) if choice.text => {
                    return self.words_for(card, key, proposed.as_ref(), seen);
                }
                Some(_) if kept => return Means::Refuse(Ignored::TextLeft),
                Some(_) => Reply::choice(key, None),
            },
            Press::Option { ask: place, option } => {
                let asked = card.question.asks.get(*place).filter(|_| card.is_form());
                if asked.is_none_or(|ask| *option >= ask.options.len()) {
                    return nothing;
                }
                // Words for this very question would be left behind.
                if !self.words_of(&Target::Ask(*place)).is_empty() {
                    return Means::Refuse(Ignored::TextLeft);
                }
                if set {
                    return Means::Tick {
                        ask: *place,
                        option: *option,
                        on: !seen.draft.picked(*place, *option),
                    };
                }
                Reply::answers(vec![Given {
                    options: vec![*option],
                    text: String::new(),
                }])
            }
            Press::Text => match self.typed(card, set) {
                Ok(reply) => reply,
                Err(means) => return means,
            },
        };
        self.send(card, press, reply, seen.made, proposed.as_ref())
    }

    fn send(
        &self,
        card: &Card,
        press: &Press,
        reply: Reply,
        made: Option<&Recommendation>,
        proposed: Option<&Reply>,
    ) -> Means {
        let Some(choice) = card.choice(&reply.choice) else {
            return Means::Refuse(Ignored::Nothing);
        };
        let caution = self.caution(card, choice, made, proposed);
        if caution.is_some() && *press == Press::Suggested {
            return Means::Refuse(Ignored::TwoSteps);
        }
        Means::Send { reply, caution }
    }

    /// The choice `key` that needs words: the suggestion's, when they are on
    /// the screen as they would be sent; else the text field, with them in
    /// it.
    fn words_for(
        &self,
        card: &Card,
        key: &str,
        proposed: Option<&Reply>,
        seen: &Seen<'_>,
    ) -> Means {
        let target = Target::Choice(key.to_owned());
        let own = self.words_of(&target);
        if self.draft.typing.as_ref() == Some(&target) && !own.is_empty() {
            return self.send(
                card,
                &Press::Text,
                Reply::choice(key, Some(own.to_owned())),
                seen.made,
                proposed,
            );
        }
        let drafted = proposed.filter(|reply| reply.choice == key && !self.has_words());
        match drafted {
            Some(reply) if seen.words_shown => Means::Send {
                reply: reply.clone(),
                caution: None,
            },
            drafted => Means::Write {
                target,
                words: drafted
                    .and(seen.made)
                    .map_or_else(String::new, |made| made.text_shown.clone()),
            },
        }
    }

    /// The words of the text field for what it was opened for.
    fn typed(&self, card: &Card, set: bool) -> Result<Reply, Means> {
        let Some(target) = self.draft.typing.clone() else {
            return Err(Means::Refuse(Ignored::Nothing));
        };
        let words = self.words_of(&target).to_owned();
        match &target {
            Target::Ask(place) if set => Err(Means::Take { ask: *place, words }),
            _ if words.is_empty() => Err(Means::Write { target, words }),
            Target::Choice(key) => Ok(Reply::choice(key, Some(words))),
            Target::Ask(_) if card.is_single() => Ok(Reply::answers(vec![Given {
                options: Vec::new(),
                text: words,
            }])),
            Target::Ask(_) => Err(Means::Refuse(Ignored::Nothing)),
        }
    }

    /// Whether `choice` needs a second step, and why. What lets nothing run
    /// takes one.
    pub(crate) fn caution(
        &self,
        card: &Card,
        choice: &Choice,
        made: Option<&Recommendation>,
        proposed: Option<&Reply>,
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
        // A recommendation that says the same read a long diff or a plan
        // before the owner did.
        let agrees = proposed.is_some_and(|reply| reply.choice == choice.key);
        let read_for_the_owner = is_long(card) && agrees;
        (unseen > 0 && !read_for_the_owner).then_some(Caution::NotSeen(unseen))
    }
}

/// The words of an answer in one line, as they are drawn.
pub(crate) fn label(card: &Card, reply: &Reply) -> String {
    if reply.choice != ANSWER {
        let choice = card.choice(&reply.choice);
        return choice.map_or_else(String::new, |choice| choice.label.clone());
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
