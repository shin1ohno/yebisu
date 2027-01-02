//! What a press or a key means for the card on the screen.
//!
//! What a press does is worked out when it goes down (`Means`) and again
//! when it is released, and it counts only if both are the same and both are
//! in one generation (`stage.rs`). So a finger never sends what came under
//! it, whatever it is that came.
//!
//! Whatever lets something run and deserves a second look takes a second
//! action: the choice arms, then the confirm button or Return sends it. So
//! does an answer whose words were not all on the screen, and that step
//! spells them out.
use super::{Deck, Draft, Edges, Front, Item, Said, Standing, Target, order::is_long};
use crate::ask::{
    ledger::Drawn,
    model::{ANSWER, Ask, Card, Choice, Given, RELEASE, Recommendation, Reply, Risk, Style, Then},
    rows::{self, Row},
    text::{self, Kind},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use unicode_width::UnicodeWidthStr;

/// How old a generation must be to take a press.
pub(crate) const GUARD: Duration = Duration::from_millis(400);
/// Full-width characters of a suggested answer in words.
const MAX_WORDS: usize = 120;
/// How long an armed choice waits to be confirmed, from when the last of its
/// words came into sight.
pub(crate) const ARMED: Duration = Duration::from_secs(6);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Press {
    /// A choice by its key.
    Choice(String),
    /// The text field of the choice with this key, with the suggested words
    /// in it if there are some.
    Words(String),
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
    /// The words of the answer itself are not all on the screen.
    NotSaid,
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
            Self::NotSaid => "not_said",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ignored {
    /// What was pressed is not what is on the screen now.
    Stale,
    /// What is on the screen is not `GUARD` old.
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
    /// Not all of what the second step sends was on the screen yet.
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
    /// Goes on to this ask of a set: the owner has not been on it.
    GoOn(usize),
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
    /// Opens the text field for this.
    Write {
        target: Target,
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
    generation: u64,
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
    /// The answer word for word, when it has to be read first.
    rows: Vec<Row>,
    seen: Vec<Edges>,
}

impl Armed {
    pub(super) fn reply(&self) -> &Reply {
        &self.answer.reply
    }

    /// What the second step shows in the place of the card.
    pub(crate) fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub(super) fn saw(&mut self, now: Instant, rows: &[(usize, bool, bool)]) -> bool {
        let news = Edges::note(&mut self.seen, rows);
        if news {
            self.at = now;
        }
        news
    }

    /// Every word of it was on the screen.
    pub(crate) fn read(&self) -> bool {
        self.seen.iter().all(Edges::whole)
    }

    /// The words of what the second step sends.
    pub(crate) fn answer_label(&self) -> &str {
        &self.answer.label
    }
}

/// One of the numbered buttons of a card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Numbered {
    /// 0 when no digit presses it.
    pub(crate) number: u8,
    /// The number is the agent's own, not just a place.
    pub(crate) own: bool,
    pub(crate) press: Press,
}

/// The number of each button: the options of the active ask and after them
/// what answers the whole form otherwise, or the choices by the agent's own
/// numbers. A choice without one takes the next number that no label of the
/// terminal uses. The refusal behind Cancel (`cancel`) has its own button.
/// An ask without options wants text, which may begin with a digit: no
/// number refuses the form then.
pub(crate) fn numbered(card: &Card, active: usize) -> Vec<Numbered> {
    if card.is_form() {
        let asked = card.question.asks.get(active);
        let options = (0..asked.map_or(0, |ask| ask.options.len())).map(|option| Press::Option {
            ask: active,
            option,
        });
        let cancel = cancel(card).map(|choice| choice.key.as_str());
        let others = card
            .drawn_choices()
            .filter(|choice| choice.key != ANSWER && Some(choice.key.as_str()) != cancel)
            .map(|choice| Press::Choice(choice.key.clone()));
        let wants_text = asked.is_some_and(|ask| ask.options.is_empty());
        let numbers = (1..=u8::MAX).map(|number| if wants_text { 0 } else { number });
        return numbers
            .zip(options.chain(others))
            .map(|(number, press)| Numbered {
                number,
                own: false,
                press,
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

/// What answers a form with nothing: its choice that stops the agent, or else
/// the one that only refuses.
pub(crate) fn cancel(card: &Card) -> Option<&Choice> {
    let refusals = || {
        let wordless = card.drawn_choices().filter(|choice| !choice.text);
        wordless.filter(|choice| !choice.approves() && choice.key != ANSWER)
    };
    let stops = refusals().find(|choice| choice.then == Then::Stops);
    stops
        .or_else(|| refusals().next())
        .filter(|_| card.is_form())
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
        let over = self.armed.is_some() && self.armed(now).is_none();
        if over {
            self.armed = None;
            self.unarm();
        }
        over
    }

    /// Takes the first of two steps back; false when there was none.
    pub(crate) fn disarm(&mut self) -> bool {
        self.armed.take().is_some()
    }

    /// The options of the next (or previous) ask.
    pub(crate) fn turn_ask(&mut self, forward: bool) {
        let asks = self.asks();
        if asks > 1 {
            let step = if forward { 1 } else { asks - 1 };
            self.show_ask((self.draft.active + step) % asks);
        }
    }

    pub(crate) fn show_ask(&mut self, ask: usize) {
        self.write_for(None);
        self.draft.go_to(ask);
        self.page = 0;
    }

    /// Which page of the choices is shown.
    pub(crate) fn page(&self) -> usize {
        self.page
    }

    pub(crate) fn turn_page(&mut self) {
        self.page += 1;
    }

    /// Opens the text field for `target`, or closes it.
    pub(crate) fn write_for(&mut self, target: Option<Target>) {
        // Words that a set has taken over already, and suggested ones, are
        // shown to be changed. Left as they were, they are not the owner's
        // and nothing waits for them.
        if let Some(open) = self.draft.typing.clone() {
            let words = self.words_of(&open).to_owned();
            if self.offered(&open).as_deref() == Some(&words) {
                self.put_words(&open, "");
            }
            // Words that the set had and that are deleted in the field are
            // deleted.
            if let Target::Ask(place) = open
                && words.trim().is_empty()
                && self.draft.own(place).is_some()
                && let Some(asked) = self.asked(place).cloned()
            {
                self.draft.write(place, &asked, "");
            }
        }
        if let Some(target) = &target
            && self.words_of(target).trim().is_empty()
            && let Some(offered) = self.offered(target)
        {
            self.put_words(target, &offered);
        }
        if let Some(Target::Ask(place)) = target {
            self.ask_next(Some(place));
        }
        self.draft.typing = target;
        self.armed = None;
    }

    /// What the text field begins with when the owner wrote nothing yet: the
    /// words the set has, or those that are suggested.
    fn offered(&self, target: &Target) -> Option<String> {
        let made = self.current().and_then(Item::recommendation);
        match target {
            Target::Ask(place) => {
                let own = self.draft.own(*place).map(str::to_owned);
                own.or_else(|| {
                    let card = self.current()?.card()?;
                    let reply = recommended(card, made?).filter(|_| card.is_single())?;
                    own_words(&reply)
                        .filter(|_| reply.text.is_none())
                        .map(shown_words)
                })
            }
            Target::Choice(key) => made
                .filter(|made| made.choice == *key && !made.text_shown.trim().is_empty())
                .map(|made| made.text_shown.clone()),
        }
    }

    /// What the reply key writes to: the ask on the screen, or the choice
    /// that takes the owner's words.
    pub(crate) fn reply_target(&self) -> Option<Target> {
        let card = match &self.current()?.content {
            super::Content::Question { card, .. } => card,
            _ => return None,
        };
        // Words that wait come first: the button names them, and nothing is
        // sent past them.
        let active = Target::Ask(self.draft.active);
        if self.words_of(&active).trim().is_empty()
            && let Some(waiting) = self.waiting_words(None)
        {
            return Some(waiting);
        }
        let ask = card
            .question
            .asks
            .get(self.draft.active)
            .filter(|ask| card.is_form() && ask.own_words);
        match ask {
            Some(_) => Some(active),
            None => card.tell().map(|choice| Target::Choice(choice.key.clone())),
        }
    }

    /// The button of the digit `number`.
    pub(crate) fn number(&self, number: u8) -> Option<Press> {
        let card = self.current()?.card()?;
        numbered(card, self.draft.active)
            .into_iter()
            .find(|numbered| numbered.number == number)
            .map(|numbered| match numbered.press {
                // A number that wants words on one card must not send
                // somebody else's on the next: it always opens the field.
                Press::Choice(key) if card.choice(&key).is_some_and(|choice| choice.text) => {
                    Press::Words(key)
                }
                press => press,
            })
    }

    /// A finger or a key goes down for `press`.
    pub(crate) fn down(&mut self, press: Press, now: Instant) -> Result<Down, Ignored> {
        let down = self.down_on(&press, now);
        if down.is_err() {
            self.lose(Some(&press));
        }
        down
    }

    fn down_on(&self, press: &Press, now: Instant) -> Result<Down, Ignored> {
        let front = self.front.as_ref().ok_or(Ignored::Nothing)?;
        if front.standing != Standing::Live {
            return Err(Ignored::NotLive);
        }
        let drawn = front.item.drawn().ok_or(Ignored::Nothing)?.clone();
        let generation = self.ready(now).ok_or(Ignored::TooSoon)?;
        let means = self.means(front, press, now);
        Ok(Down {
            press: press.clone(),
            drawn,
            means,
            generation,
        })
    }

    /// It is released on the same button.
    pub(crate) fn up(&mut self, down: &Down, now: Instant) -> Pressed {
        use Ignored::{NotLive, Nothing, Stale, TooSoon};
        let pressed = self.up_on(down, now);
        // The others say what is missing, and stand for it.
        if let Pressed::Ignored(Stale | TooSoon | NotLive | Nothing) = pressed {
            self.lose(Some(&down.press));
        }
        pressed
    }

    fn up_on(&mut self, down: &Down, now: Instant) -> Pressed {
        // The generation it went down in and what the last reading found
        // must be one, and the press must mean what it meant.
        let stale = Pressed::Ignored(Ignored::Stale);
        let Some(front) = self.front.as_ref() else {
            return stale;
        };
        let live = self.ready(now) == Some(down.generation)
            && self.items.get(&front.item.key).and_then(Item::drawn) == Some(&down.drawn);
        if !live || !self.means(front, &down.press, now).same(&down.means) {
            return stale;
        }
        self.carry_out(down, now)
    }

    fn carry_out(&mut self, down: &Down, now: Instant) -> Pressed {
        match &down.means {
            Means::Refuse(ignored) => {
                if *ignored == Ignored::Incomplete {
                    self.ask_next(self.draft.unanswered(self.asks()));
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
                        let read = self.said_in_full(&down.press, reply);
                        let rows = if read {
                            Vec::new()
                        } else {
                            rows::spelled(&answer.card, reply)
                        };
                        // A suggestion, or the ticks of a set, that are read
                        // before they are sent are still what Return means.
                        if let Some(front) = &mut self.front {
                            front.unarmed = false;
                            front.confirms_only |=
                                !matches!(down.press, Press::Suggested | Press::Submit);
                        }
                        self.armed = Some(Armed {
                            press: down.press.clone(),
                            caution,
                            answer: Box::new(answer),
                            at: now,
                            seen: vec![Edges::default(); rows.len()],
                            rows,
                        });
                        Pressed::Armed(caution)
                    }
                }
            }
            Means::GoOn(ask) => {
                self.ask_next(Some(*ask));
                Pressed::Picked
            }
            Means::Tick { ask, option, .. } => {
                let asked = self.asked(*ask).cloned();
                if let Some(asked) = asked {
                    self.draft.pick(*ask, &asked, *option);
                    if !asked.multi {
                        self.ask_next(self.draft.untouched(self.asks()));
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
                    self.ask_next(self.draft.untouched(self.asks()));
                }
                self.armed = None;
                Pressed::Picked
            }
            Means::Write { target } => {
                self.write_for(Some(target.clone()));
                Pressed::Write(target.clone())
            }
        }
    }

    pub(super) fn asked(&self, place: usize) -> Option<&Ask> {
        self.current()?.card()?.question.asks.get(place)
    }

    fn asks(&self) -> usize {
        let card = self.current().and_then(Item::card);
        card.map_or(0, |card| card.question.asks.len())
    }

    /// The options of `ask` come on the screen, if there is one to go to.
    fn ask_next(&mut self, ask: Option<usize>) {
        if ask.is_some_and(|ask| self.draft.go_to(ask)) {
            self.page = 0;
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

    /// Whether all that `press` sends stands on the screen: on its button, or
    /// in the suggestion's box. After a press that did nothing that is not
    /// enough for what the owner did not choose by its own button just now.
    fn said_in_full(&self, press: &Press, reply: &Reply) -> bool {
        if self.reads_first(press) {
            return false;
        }
        match press {
            // The owner's own words, and a button that says what it opens.
            Press::Text | Press::Words(_) | Press::Confirm => true,
            Press::Choice(key) if key == RELEASE => true,
            Press::Choice(key) if reply.text.is_none() => {
                let card = self.current().and_then(Item::card);
                let choice = card.and_then(|card| card.choice(key));
                let lasting = choice.is_some_and(|choice| !choice.grants.is_empty());
                self.said(&Said::Choice(key.clone()))
                    && (!lasting || self.said(&Said::Grants(key.clone())))
            }
            Press::Option { ask, option } => self.said(&Said::Option(*ask, *option)),
            Press::Submit => self.said_ticks(reply),
            Press::Suggested if self.sends_ticks() => self.said_ticks(reply),
            Press::Choice(_) | Press::Suggested => {
                self.said(&Said::Suggestion) && (reply.text.is_none() || self.said(&Said::Words))
            }
        }
    }

    /// The button says these very ticks: not those of a moment ago.
    fn said_ticks(&self, reply: &Reply) -> bool {
        let card = self.current().and_then(Item::card);
        card.is_some_and(|card| self.said(&Said::Ticks(ticks(card, &reply.answers))))
    }

    /// Return sends the ticks of the set on the screen: unless nobody but
    /// the recommendation touched them and it answers otherwise.
    fn sends_ticks(&self) -> bool {
        let Some(item) = self.current() else {
            return false;
        };
        let Some(card) = item.card() else {
            return false;
        };
        let made = item.recommendation();
        let otherwise = made
            .and_then(|made| recommended(card, made))
            .is_some_and(|reply| reply.choice != ANSWER);
        card.is_form() && !card.is_single() && (self.draft.is_touched() || !otherwise)
    }

    /// What `press` does with the card of `front`.
    fn means(&self, front: &Front, press: &Press, now: Instant) -> Means {
        let nothing = Means::Refuse(Ignored::Nothing);
        let Some(card) = front.item.card() else {
            return nothing;
        };
        if let (Press::Confirm | Press::Suggested, Some(armed)) = (press, self.armed(now)) {
            if !armed.read() {
                return Means::Refuse(Ignored::NotShown);
            }
            return Means::Confirm(armed.answer.reply.clone());
        }
        if *press == Press::Suggested && front.confirms_only {
            return Means::Refuse(Ignored::TwoSteps);
        }
        let made = front.item.recommendation().map(Arc::as_ref);
        let proposed = made.and_then(|made| recommended(card, made));
        let set = card.is_form() && !card.is_single();
        let kept = self.has_words();
        let reply = match press {
            Press::Confirm => return nothing,
            Press::Words(key) => {
                let target = Target::Choice(key.clone());
                let known = card.choice(key).is_some_and(|choice| choice.text);
                return if known {
                    Means::Write { target }
                } else {
                    nothing
                };
            }
            Press::Suggested | Press::Submit if kept => {
                return Means::Refuse(Ignored::TextLeft);
            }
            Press::Submit if !set => return nothing,
            Press::Suggested | Press::Submit if *press == Press::Submit || self.sends_ticks() => {
                // Return takes what stands there and goes on, once the owner
                // began to answer: no tick of somebody else goes out on a
                // question he has not been on.
                let next = self.draft.unvisited(self.asks());
                if let Some(next) = next.filter(|_| self.draft.is_begun())
                    && *press == Press::Suggested
                {
                    return Means::GoOn(next);
                }
                if !self.draft.complete(card) {
                    return Means::Refuse(Ignored::Incomplete);
                }
                Reply::answers(self.draft.answers())
            }
            Press::Suggested | Press::Submit => match &proposed {
                None => return nothing,
                Some(reply) => reply.clone(),
            },
            Press::Choice(key) => match card.choice(key) {
                None => return nothing,
                Some(choice) if choice.text => {
                    return self.words_for(card, key, made, proposed.as_ref());
                }
                Some(_) if kept => return Means::Refuse(Ignored::TextLeft),
                Some(_) => Reply::choice(key, None),
            },
            Press::Option { ask: place, option } => {
                let asked = card.question.asks.get(*place).filter(|_| card.is_form());
                if asked.is_none_or(|ask| *option >= ask.options.len()) {
                    return nothing;
                }
                // Words for this very question would be left behind, and with
                // an answer that is sent at once any other ones too.
                let own = self.words_of(&Target::Ask(*place));
                if !own.trim().is_empty() || (kept && !set) {
                    return Means::Refuse(Ignored::TextLeft);
                }
                if set {
                    return Means::Tick {
                        ask: *place,
                        option: *option,
                        on: !self.draft.picked(*place, *option),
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
        self.send(card, press, reply, made, proposed.as_ref())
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
        let said = self.said_in_full(press, &reply);
        let caution = caution.or((!said).then_some(Caution::NotSaid));
        Means::Send { reply, caution }
    }

    /// The choice `key` that needs words: the suggestion's, when they are on
    /// the screen as they would be sent; else the text field, with them in
    /// it.
    fn words_for(
        &self,
        card: &Card,
        key: &str,
        made: Option<&Recommendation>,
        proposed: Option<&Reply>,
    ) -> Means {
        let target = Target::Choice(key.to_owned());
        let own = self.words_of(&target);
        if self.draft.typing.as_ref() == Some(&target) && !own.trim().is_empty() {
            let reply = Reply::choice(key, Some(own.to_owned()));
            return self.send(card, &Press::Text, reply, made, proposed);
        }
        let drafted = proposed.filter(|reply| reply.choice == key && !self.has_words());
        match drafted {
            Some(reply) if self.said(&Said::Suggestion) && self.said(&Said::Words) => {
                let press = Press::Choice(key.to_owned());
                self.send(card, &press, reply.clone(), made, proposed)
            }
            _ => Means::Write { target },
        }
    }

    /// The words of the text field for what it was opened for.
    fn typed(&self, card: &Card, set: bool) -> Result<Reply, Means> {
        let Some(target) = self.draft.typing.clone() else {
            return Err(Means::Refuse(Ignored::Nothing));
        };
        let words = self.words_of(&target).to_owned();
        let none = words.trim().is_empty();
        let sends = !none && !(set && matches!(target, Target::Ask(_)));
        if sends && self.waiting_words(Some(&target)).is_some() {
            return Err(Means::Refuse(Ignored::TextLeft));
        }
        match &target {
            Target::Ask(place) if set => Err(Means::Take {
                ask: *place,
                words: if none { String::new() } else { words },
            }),
            _ if none => Err(Means::Write { target }),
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

/// Words of somebody else as they are drawn: what would not be seen is
/// written out.
pub(crate) fn shown_words(words: &str) -> String {
    text::clean(words, Kind::Prose).text
}

/// The words of an answer as they are drawn, all of them. Parts are joined
/// with commas and semicolons, so one that has such a sign stands in quotes:
/// no two answers read the same.
pub(crate) fn label(card: &Card, reply: &Reply) -> String {
    if reply.choice != ANSWER {
        let choice = card.choice(&reply.choice);
        return choice.map_or_else(String::new, |choice| choice.label.clone());
    }
    ticks(card, &reply.answers)
}

/// The same for the ticks so far: an ask without an answer is a gap.
pub(crate) fn ticks(card: &Card, answers: &[Given]) -> String {
    let none = Given::default();
    let parts = card.question.asks.iter().enumerate().map(|(place, ask)| {
        let given = answers.get(place).unwrap_or(&none);
        let options = given.options.iter().filter_map(|at| ask.options.get(*at));
        let mut words = options
            .map(|option| {
                let label = &option.label;
                if label.contains([',', ';', '"', '\u{201c}', '\u{201d}']) {
                    format!("\"{label}\"")
                } else {
                    label.clone()
                }
            })
            .collect::<Vec<_>>();
        if !given.text.trim().is_empty() {
            words.push(format!("\u{201c}{}\u{201d}", shown_words(&given.text)));
        }
        if words.is_empty() {
            "\u{2026}".to_owned()
        } else {
            words.join(", ")
        }
    });
    parts.collect::<Vec<_>>().join("; ")
}

#[cfg(test)]
#[path = "press_tests.rs"]
mod tests;
