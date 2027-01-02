//! The typed question a card draws (docs/answer-deck.md, "Card"). Every text
//! here is already safe to draw (`text.rs`), except the fields that say
//! otherwise.
use super::{rows::Evidence, segments::Segment};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum QuestionKind {
    #[default]
    Permission,
    Question,
    Plan,
}

/// What the agent does after a choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Then {
    /// The call runs.
    Runs,
    /// The call does not run and the agent goes on.
    GoesOn,
    /// The agent stops and waits for its user.
    Stops,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Style {
    Primary,
    Default,
    /// It also grants something lasting.
    Danger,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Choice {
    /// Letters, digits, `_`, `-`, `.` and `:` only (`parse.rs`).
    pub(crate) key: String,
    /// The number the agent's own dialog gives it; `None` when the words are
    /// the helper's.
    pub(crate) n: Option<u8>,
    pub(crate) label: String,
    pub(crate) then: Then,
    pub(crate) style: Style,
    /// What it also allows, word for word.
    pub(crate) grants: Vec<String>,
    /// It needs the owner's words.
    pub(crate) text: bool,
}

/// The choice key that needs `answers`, one for each of the `asks`.
pub(crate) const ANSWER: &str = "answer";
/// The choice key that gives the question back to the terminal.
pub(crate) const RELEASE: &str = "release";

impl Choice {
    /// Something runs, or lasts, because of it.
    pub(crate) fn approves(&self) -> bool {
        self.then == Then::Runs || self.style == Style::Danger
    }
}

/// A label only the agent's own dialog offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TerminalOnly {
    pub(crate) n: Option<u8>,
    pub(crate) label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AskOption {
    pub(crate) label: String,
    pub(crate) description: String,
    pub(crate) preview: String,
}

/// One question of a form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ask {
    pub(crate) question: String,
    pub(crate) header: String,
    pub(crate) multi: bool,
    /// The agent takes the owner's words for it.
    pub(crate) own_words: bool,
    pub(crate) options: Vec<AskOption>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sign {
    Same,
    Added,
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Hunk {
    pub(crate) old_start: u64,
    pub(crate) new_start: u64,
    pub(crate) lines: Vec<(Sign, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    Add,
    Edit,
    Delete,
    Move,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileChange {
    pub(crate) path: String,
    pub(crate) change: Change,
    pub(crate) note: String,
    pub(crate) hunks: Vec<Hunk>,
}

impl FileChange {
    pub(crate) fn count(&self, sign: Sign) -> usize {
        self.hunks
            .iter()
            .flat_map(|hunk| &hunk.lines)
            .filter(|line| line.0 == sign)
            .count()
    }
}

/// Something about where the call runs that no dialog can be relied on to
/// show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Warning {
    OutsideProject(String),
    OtherDirectory(String),
    /// A code this version does not know.
    Other(String, String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Question {
    pub(crate) kind: QuestionKind,
    pub(crate) tool: String,
    /// The helper's words, made from the tool's name.
    pub(crate) title: String,
    /// The agent's words about its own call.
    pub(crate) agent_note: String,
    pub(crate) command: String,
    pub(crate) body: String,
    pub(crate) files: Vec<FileChange>,
    pub(crate) asks: Vec<Ask>,
    pub(crate) grants: Vec<String>,
    pub(crate) extra: Vec<(String, String)>,
    pub(crate) warnings: Vec<Warning>,
    pub(crate) context: String,
    /// The agent's dialog as its terminal shows it; evidence only.
    pub(crate) terminal_text: String,
    pub(crate) truncated: bool,
}

/// Which questions count as the same kind: agent, tool and the command's
/// first word or the file's folder and extension.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Repeat {
    /// A digest, so a record of it holds no question text.
    pub(crate) key: String,
    /// The word or glob, to draw.
    pub(crate) label: String,
}

/// One open question, ready to draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Card {
    /// 32 lower-case hex digits.
    pub(crate) id: String,
    /// SHA-256 of `raw`, computed here.
    pub(crate) digest: String,
    /// The `card` string as it was read. Never drawn: a fence and a
    /// take-back write it again.
    pub(crate) raw: Arc<str>,
    pub(crate) created_ms: u64,
    /// When the host gives the question back to the terminal by itself.
    pub(crate) hold_until_ms: Option<u64>,
    /// The host's own name for itself.
    pub(crate) host_name: String,
    pub(crate) agent: String,
    pub(crate) agent_version: String,
    /// Which run of the agent asks: its cards keep their order.
    pub(crate) agent_session: String,
    pub(crate) session_name: String,
    /// Where the agent runs; `None` when that is not certain, and then no
    /// terminal is offered.
    pub(crate) terminal: Option<(String, String)>,
    /// The agent shows no dialog while the helper waits.
    pub(crate) dialog_hidden: bool,
    /// The command that reaches a background session.
    pub(crate) attach: String,
    /// The folder of the repository.
    pub(crate) project: String,
    pub(crate) session_cwd: String,
    pub(crate) cwd: String,
    pub(crate) question: Question,
    pub(crate) choices: Vec<Choice>,
    pub(crate) terminal_only: Vec<TerminalOnly>,
    /// Hidden or misleading characters that are written out.
    pub(crate) marks: usize,
    /// Fields of the card this version cannot draw.
    pub(crate) unknown: Vec<String>,
    /// The command, one segment a row.
    pub(crate) segments: Vec<Segment>,
    /// Lines the terminal shows between the call and its choices.
    pub(crate) terminal_says: Vec<String>,
    /// What yebisu itself found in the call (`flags.rs`).
    pub(crate) flags: Vec<super::flags::Found>,
    pub(crate) repeat: Option<Repeat>,
    /// What the card scrolls, prepared by the worker.
    pub(crate) evidence: Arc<Evidence>,
}

impl Card {
    pub(crate) fn choice(&self, key: &str) -> Option<&Choice> {
        self.choices.iter().find(|choice| choice.key == key)
    }

    /// The project in one word.
    pub(crate) fn project_name(&self) -> &str {
        let folder = self.project.trim_end_matches('/');
        folder.rsplit('/').next().unwrap_or(folder)
    }

    /// The choices drawn as buttons of their own: `release` is what Open
    /// terminal does, and `answer` sends the form.
    pub(crate) fn drawn_choices(&self) -> impl Iterator<Item = &Choice> {
        self.choices
            .iter()
            .filter(|choice| choice.key != RELEASE && !(self.is_form() && choice.key == ANSWER))
    }

    /// Its options are what is answered.
    pub(crate) fn is_form(&self) -> bool {
        !self.question.asks.is_empty() && self.choice(ANSWER).is_some()
    }

    /// One question with one answer: a press on an option sends.
    pub(crate) fn is_single(&self) -> bool {
        self.is_form() && matches!(&self.question.asks[..], [ask] if !ask.multi)
    }

    /// The choice the owner's words go with.
    pub(crate) fn tell(&self) -> Option<&Choice> {
        self.choices.iter().find(|choice| choice.text)
    }

    /// Whether the risk is high whatever the recommendation calls it.
    pub(crate) fn risky(&self) -> bool {
        !self.terminal_says.is_empty()
            || !self.question.warnings.is_empty()
            || self.question.truncated
    }

    /// How many lines the files change.
    pub(crate) fn changed_lines(&self) -> usize {
        self.question
            .files
            .iter()
            .map(|file| file.count(Sign::Added) + file.count(Sign::Removed))
            .sum()
    }
}

/// What one ask is answered with: places of its options, the owner's own
/// words, or both where several can be picked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Given {
    pub(crate) options: Vec<usize>,
    /// The owner's words; not made safe to draw when they come from a
    /// recommendation.
    pub(crate) text: String,
}

impl Given {
    /// Whether `ask` can be answered with this.
    pub(crate) fn fits(&self, ask: &Ask) -> bool {
        let text = !self.text.trim().is_empty();
        let ascending = self.options.windows(2).all(|pair| pair[0] < pair[1]);
        let count = self.options.len() + usize::from(text);
        count > 0
            && (ask.multi || count == 1)
            && (!text || ask.own_words)
            && ascending
            && self.options.iter().all(|place| *place < ask.options.len())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Risk {
    Low,
    Medium,
    High,
}

/// A place in the card the recommendation points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Look {
    pub(crate) path: String,
    pub(crate) line: u64,
    pub(crate) why: String,
}

/// A prepared answer. It never answers by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Recommendation {
    pub(crate) id: String,
    pub(crate) digest: String,
    pub(crate) choice: String,
    /// One for each of the `asks`, in their order.
    pub(crate) answers: Vec<Given>,
    /// The drafted words for the choice that needs some, exactly as they
    /// would be sent, and as they are drawn.
    pub(crate) text: String,
    pub(crate) text_shown: String,
    pub(crate) headline: String,
    pub(crate) reason: String,
    pub(crate) checked: Vec<String>,
    pub(crate) look: Vec<Look>,
    pub(crate) risk: Risk,
}

impl Recommendation {
    /// Whether it was made for exactly this question.
    pub(crate) fn is_for(&self, card: &Card) -> bool {
        self.id == card.id && self.digest == card.digest
    }
}

/// An answer as it goes into the slot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Reply {
    pub(crate) choice: String,
    pub(crate) text: Option<String>,
    /// One for each of the `asks`, in their order; empty for other choices.
    pub(crate) answers: Vec<Given>,
}

impl Reply {
    pub(crate) fn choice(choice: &str, text: Option<String>) -> Self {
        Self {
            choice: choice.to_owned(),
            text,
            answers: Vec::new(),
        }
    }

    pub(crate) fn answers(answers: Vec<Given>) -> Self {
        Self {
            choice: ANSWER.to_owned(),
            text: None,
            answers,
        }
    }
}

/// Why an answer had no effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    /// The terminal had decided.
    Terminal,
    /// The agent or its helper was gone.
    Gone,
    /// The agent took it and did something else.
    Unused,
    /// The host does not say, or says something this version does not know.
    Unsaid,
}

/// A slot in another state than `open`: which question, and the answer it
/// names, if there was one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Settled {
    pub(crate) id: String,
    /// The writer's mark on its answer. Only an own one means that this
    /// device's answer is meant.
    pub(crate) answer_id: Option<String>,
    pub(crate) digest: Option<String>,
    pub(crate) choice: Option<String>,
    /// Who says to have answered; a claim, no proof.
    pub(crate) from: Option<String>,
    pub(crate) at_ms: Option<u64>,
}

/// What one read of a slot found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Body {
    Free,
    Open(Arc<Card>),
    Answered(Settled),
    Received(Settled),
    Applied(Settled),
    Superseded(Settled, Why),
    /// Not a document this version can draw: shown as such, never answered.
    Unreadable(super::parse::Refusal),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Slot {
    pub(crate) version: u64,
    pub(crate) body: Body,
}

impl Slot {
    pub(crate) fn card(&self) -> Option<&Arc<Card>> {
        match &self.body {
            Body::Open(card) => Some(card),
            _ => None,
        }
    }

    pub(crate) fn settled(&self) -> Option<&Settled> {
        match &self.body {
            Body::Answered(settled)
            | Body::Received(settled)
            | Body::Applied(settled)
            | Body::Superseded(settled, _) => Some(settled),
            Body::Free | Body::Open(_) | Body::Unreadable(_) => None,
        }
    }

    /// The question the slot is about, whatever its state.
    pub(crate) fn id(&self) -> Option<&str> {
        match self.card() {
            Some(card) => Some(&card.id),
            None => self.settled().map(|settled| settled.id.as_str()),
        }
    }
}
