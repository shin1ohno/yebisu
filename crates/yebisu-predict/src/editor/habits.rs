//! How this editor, as it is set up here, answers what editors differ in:
//! learned from its own screens, never asked. Facts and counts only.

use super::lay::Wrap;
use std::collections::HashMap;

/// Right guesses in a row, unseen by the user, that clear a wrong one.
const RETRY: u32 = 3;
/// Distances from the window's edge that are remembered.
const MARGINS: usize = 16;

/// What a new line begins with, by the text above it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Above {
    Plain,
    /// The last character before the caret, where it may open a block.
    Ends(char),
    /// The first word leaves a block (`return`, `break`).
    Leaves,
    /// The caret was between two brackets.
    Between,
    /// The line begins like a comment or a list, with this character.
    Leader(char),
}

/// Something editors do differently. A guess that rests on one is drawn only
/// once it is proven, or where the program always does it that way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Act {
    // keep-sorted start
    /// An arrow key while typing.
    Arrow,
    /// A command that takes text away before typing goes on.
    Change,
    /// A command key, by its character.
    Command(char),
    /// Typing past this column, where some setups break the line.
    Cross(u16),
    /// A typed bracket that may move its line's indent.
    Dedent(char),
    /// Backspace within what was typed.
    Erase,
    /// Backspace over blanks that begin the line.
    EraseIndent,
    /// Backspace at the start of a line.
    EraseJoin,
    /// Backspace between two brackets that came together.
    ErasePair,
    /// Backspace over text that was there before.
    EraseStart,
    /// A new line that takes over its indent.
    Indent,
    /// Enter, by what stands before the caret.
    Line(Above),
    /// The window moves, this many rows from its edge.
    Margin(u8),
    /// A bracket or quote that may bring its partner.
    Open(char),
    /// `o` and `O`, by the text above.
    OpenLine(Above),
    /// A bracket or quote at the end of a line: right whether or not its
    /// partner comes too.
    Pair(char),
    /// A line grows past its row.
    Past,
    /// Pasted lines or text.
    Put,
    /// A row that is a line of its own, or the end of the one above.
    Rows,
    /// Lines come into view at the top.
    Scroll,
    /// A bracket typed where the same one stands already.
    Skip(char),
    /// Where the caret goes after a command on whole lines.
    Start,
    Tab,
    /// A typed letter.
    Type,
    // keep-sorted end
}

#[derive(Clone, Copy, Debug, Default)]
struct Record {
    bad: u32,
    streak: u32,
}

/// The programs whose keys are known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Vim,
    Nvim,
    Nano,
    Less,
}

impl Kind {
    pub(crate) fn vi(self) -> bool {
        matches!(self, Self::Vim | Self::Nvim)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Habits {
    pub(crate) kind: Kind,
    /// Seen to say its mode: not set up like the old vi.
    pub(crate) modern: bool,
    /// A long line's way on, once one was seen.
    pub(crate) wrap: Option<Wrap>,
    /// Erased characters stay on the screen until something replaces them.
    pub(crate) leaves: bool,
    /// Backspace goes past where the insertion began, past the start of the
    /// line, past an indent the editor made.
    pub(crate) past_start: bool,
    pub(crate) joins: bool,
    /// A change marks the end of what it takes with `$` and leaves it.
    pub(crate) dollar: bool,
    /// A new line takes over the indent of the one above.
    pub(crate) indents: bool,
    /// Columns more (or fewer) than that, by the text above.
    pub(crate) after: HashMap<Above, i16>,
    /// The comment sign that is repeated on a new line.
    pub(crate) leaders: HashMap<char, bool>,
    /// A closing bracket that is the first on its line goes under the line
    /// that opened its block.
    pub(crate) closes: bool,
    /// The bracket or quote that comes with a typed one.
    pub(crate) partner: HashMap<char, Option<char>>,
    /// The column behind which a line is broken at a blank.
    pub(crate) width: Option<u16>,
    /// Columns between tab stops, and whether backspace takes that many.
    pub(crate) tab: u16,
    pub(crate) erases_tab: bool,
    /// A command on lines puts the caret on the first character that is not
    /// blank; otherwise it keeps its column.
    pub(crate) starts: bool,
    /// Rows kept between the caret and the window's edge: at least the
    /// first, less than the second.
    pub(crate) margin: (u8, u8),
    /// The sign shown for a blank at the end of a line.
    pub(crate) trail: Option<char>,
    /// Arrow keys leave the insert mode and are read as `O` and a letter.
    pub(crate) raw_arrows: bool,
    records: HashMap<Act, Record>,
}

impl Habits {
    pub(crate) fn new(kind: Kind) -> Self {
        Self {
            kind,
            modern: !matches!(kind, Kind::Vim),
            wrap: None,
            leaves: false,
            past_start: true,
            joins: true,
            dollar: false,
            indents: matches!(kind, Kind::Nvim),
            after: HashMap::new(),
            leaders: HashMap::new(),
            closes: true,
            partner: HashMap::new(),
            width: None,
            tab: 8,
            erases_tab: false,
            starts: !matches!(kind, Kind::Nvim),
            margin: (0, u8::try_from(MARGINS).unwrap_or(u8::MAX)),
            trail: None,
            raw_arrows: false,
            records: HashMap::new(),
        }
    }

    pub(crate) fn wrap(&self) -> Wrap {
        self.wrap.unwrap_or(match self.kind {
            Kind::Nano => Wrap::Slide,
            _ => Wrap::Char,
        })
    }

    /// Whether this program does it one way unless it was seen otherwise.
    fn usual(&self, act: Act) -> bool {
        let modern = matches!(self.kind, Kind::Nvim | Kind::Nano);
        match act {
            Act::Arrow | Act::Change | Act::Erase => self.modern,
            Act::EraseStart | Act::EraseJoin => modern,
            Act::Command(_) | Act::Pair(_) | Act::Type => true,
            Act::Line(Above::Plain) | Act::OpenLine(Above::Plain) => true,
            Act::Line(_) => matches!(self.kind, Kind::Nano),
            Act::Open(_) | Act::Skip(_) | Act::Dedent(_) => matches!(self.kind, Kind::Nano),
            Act::Cross(width) => !matches!(width, 72 | 78),
            Act::Indent => matches!(self.kind, Kind::Nvim),
            Act::Start => true,
            Act::Margin(rows) => matches!(self.kind, Kind::Nano) || rows > 8,
            _ => false,
        }
    }

    /// Whether a guess that rests on `act` may be drawn.
    pub(crate) fn trusted(&self, act: Act) -> bool {
        match self.records.get(&act) {
            None => self.usual(act),
            Some(record) => record.bad == 0,
        }
    }

    pub(crate) fn right(&mut self, act: Act) {
        let record = self.records.entry(act).or_default();
        record.streak = record.streak.saturating_add(1);
        if record.streak >= RETRY.saturating_mul(record.bad) {
            record.bad = 0;
        }
    }

    pub(crate) fn wrong(&mut self, act: Act) {
        let record = self.records.entry(act).or_default();
        record.bad = record.bad.saturating_add(1);
        record.streak = 0;
    }

    /// Seen once to be done another way than guessed: known from now on.
    pub(crate) fn learned(&mut self, act: Act) {
        self.records.insert(act, Record { bad: 0, streak: 1 });
    }

    pub(crate) fn seen(&self, act: Act) -> bool {
        self.records.get(&act).is_some_and(|record| record.streak > 0)
    }

    /// The window did (or did not) move with the caret `rows` rows from its
    /// edge.
    pub(crate) fn moved(&mut self, rows: u8, moved: bool) {
        if moved {
            self.margin.0 = self.margin.0.max(rows + 1);
            self.margin.1 = self.margin.1.max(self.margin.0);
        } else {
            self.margin.1 = self.margin.1.min(rows);
            self.margin.0 = self.margin.0.min(self.margin.1);
        }
    }
}
