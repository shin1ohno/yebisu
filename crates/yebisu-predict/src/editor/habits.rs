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
    /// What moves down begins with a closing bracket.
    Closes,
    /// In code with braces, a line that does not end a statement.
    Open,
}

/// Something editors do differently. A guess that rests on one is drawn only
/// once it is proven, or where the program always does it that way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Act {
    /// An arrow key while typing.
    Arrow,
    /// A line under one that opens or leaves a block, as deep as the window
    /// shows it elsewhere.
    Block(Above, i16),
    /// A command that takes text away before typing goes on.
    Change,
    /// A command key, by its character.
    Command(char),
    /// Typing past this column, where some setups break the line.
    Cross(u16),
    /// A typed bracket that may move its line's indent.
    Dedent,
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
    /// A line fills its last row.
    Full,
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
    /// The window slides sideways.
    Side,
    /// A bracket typed where the same one stands already.
    Skip(char),
    /// Where the caret goes after a command on whole lines.
    Start,
    Tab,
    /// A typed letter.
    Type,
    /// Backspace takes this many blanks, a level of the code's indent.
    Unindent(u8),
}

/// `o` indents as enter does. Only the sign of a comment may differ.
fn twin(act: Act) -> Option<Act> {
    match act {
        Act::Line(Above::Leader(_)) | Act::OpenLine(Above::Leader(_)) => None,
        Act::Line(above) => Some(Act::OpenLine(above)),
        Act::OpenLine(above) => Some(Act::Line(above)),
        _ => None,
    }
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
    /// Shows line numbers, a ruler or a status row: somebody set it up.
    pub(crate) dressed: bool,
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
    /// Whether a typed bracket or quote brings its partner, once one was
    /// seen; and the ones that do it differently.
    pub(crate) pairs: Option<bool>,
    pub(crate) unlike: HashMap<char, bool>,
    /// The column behind which a line is broken at a blank.
    pub(crate) width: Option<u16>,
    /// Columns between tab stops, and whether backspace takes that many.
    pub(crate) tab: u16,
    pub(crate) erases_tab: bool,
    /// A command on lines puts the caret on the first character that is not
    /// blank; otherwise it keeps its column.
    pub(crate) starts: bool,
    /// A row that slides does so by half a window, not by one column.
    pub(crate) leaps: bool,
    /// Rows kept between the caret and the window's edge: at least the
    /// first, less than the second.
    pub(crate) margin: (u8, u8),
    /// The sign shown for a blank at the end of a line.
    pub(crate) trail: Option<char>,
    /// The caret jumps to the partner of a closing bracket for a moment.
    pub(crate) glances: bool,
    /// Arrow keys leave the insert mode and are read as `O` and a letter.
    pub(crate) raw_arrows: bool,
    records: HashMap<Act, Record>,
}

impl Habits {
    pub(crate) fn new(kind: Kind) -> Self {
        Self {
            kind,
            modern: !matches!(kind, Kind::Vim),
            dressed: !matches!(kind, Kind::Vim),
            wrap: None,
            leaves: false,
            past_start: true,
            joins: true,
            dollar: false,
            indents: matches!(kind, Kind::Nvim),
            after: HashMap::new(),
            leaders: HashMap::new(),
            closes: true,
            pairs: None,
            unlike: HashMap::new(),
            width: None,
            tab: 8,
            erases_tab: false,
            leaps: false,
            starts: !matches!(kind, Kind::Nvim),
            margin: (0, u8::try_from(MARGINS).unwrap_or(u8::MAX)),
            trail: None,
            glances: false,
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

    /// New lines get their indent from the language, not only from the line
    /// above.
    pub(crate) fn smart(&self) -> bool {
        matches!(self.kind, Kind::Nvim) || self.after.values().any(|more| *more != 0)
    }

    /// The bracket or quote that comes with a typed `open`.
    pub(crate) fn partner(&self, open: char) -> Option<char> {
        let close = match open {
            '(' => ')',
            '[' => ']',
            '{' => '}',
            '"' | '\'' | '`' => open,
            _ => return None,
        };
        let pairs = self.unlike.get(&open).copied().or(self.pairs);
        pairs.unwrap_or(false).then_some(close)
    }

    /// Whether this program does it one way unless it was seen otherwise.
    fn usual(&self, act: Act) -> bool {
        match act {
            Act::Arrow | Act::Change | Act::Erase => self.modern,
            Act::EraseStart | Act::EraseJoin => self.dressed,
            Act::Command(_) | Act::Pair(_) | Act::Type => true,
            Act::Line(Above::Plain) | Act::OpenLine(Above::Plain) => true,
            Act::Line(_) => matches!(self.kind, Kind::Nano),
            Act::Open(_) | Act::Skip(_) => matches!(self.kind, Kind::Nano) || self.pairs.is_some(),
            Act::Dedent => matches!(self.kind, Kind::Nano),
            Act::Full | Act::Past => self.wrap.is_some(),
            Act::Cross(width) => !matches!(width, 72 | 78),
            Act::Indent => matches!(self.kind, Kind::Nvim),
            Act::Block(..) | Act::Unindent(_) => self.smart(),
            Act::Start => true,
            Act::Margin(rows) => matches!(self.kind, Kind::Nano) || rows > 8,
            _ => false,
        }
    }

    /// Whether a guess that rests on `act` may be drawn.
    pub(crate) fn trusted(&self, act: Act) -> bool {
        if matches!(act, Act::Line(Above::Open) | Act::OpenLine(Above::Open)) {
            // It depends on the language how a statement goes on.
            return false;
        }
        match self.records.get(&act) {
            None => self.usual(act),
            Some(record) => record.bad == 0,
        }
    }

    pub(crate) fn right(&mut self, act: Act) {
        if matches!(act, Act::Rows | Act::Full) {
            // One such row says nothing about the next.
            return;
        }
        if let Act::Block(above, more) = act {
            self.after.insert(above, more);
            return self.right(Act::Line(above));
        }
        if let Some(twin) = twin(act) {
            let known = self.seen(twin);
            let record = Record { bad: 0, streak: 1 };
            if !known {
                self.records.insert(twin, record);
            }
        }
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

    /// Seen once to be done another way than guessed: known from now on,
    /// unless it was done as guessed before. Then it depends on something
    /// that is not modelled.
    pub(crate) fn learned(&mut self, act: Act) {
        let act = match act {
            Act::Block(above, _) => Act::Line(above),
            Act::Unindent(_) => Act::EraseIndent,
            act => act,
        };
        let known = self.seen(act);
        let record = Record {
            bad: u32::from(known),
            streak: u32::from(!known),
        };
        for act in [Some(act), twin(act)].into_iter().flatten() {
            self.records.insert(act, record);
        }
    }

    pub(crate) fn seen(&self, act: Act) -> bool {
        self.records
            .get(&act)
            .is_some_and(|record| record.streak > 0)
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
