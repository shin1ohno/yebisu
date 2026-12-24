//! What other setups do: tried when a screen shows none of the guesses.

use super::{
    habits::{Above, Act, Habits, Kind},
    lay::Wrap,
};
use crate::grid::Grid;

/// Indents tried for a new line whose own was not foreseen.
const INDENTS: [i16; 10] = [4, 2, 8, 3, 1, -4, -2, -8, 6, 0];

/// A sign before the caret that may stand for a blank at a line's end.
pub(super) fn trailing(grid: &Grid) -> Option<char> {
    let caret = grid.caret?;
    let slot = grid.slot(caret.x.checked_sub(1)?, caret.y)?;
    let sign = slot.sym.as_str().chars().next()?;
    matches!(
        sign,
        '·' | '•' | '∙' | '⋅' | '␣' | '×' | '-' | '.' | '_' | '~'
    )
    .then_some(sign)
}

/// What other setups do where `act` was guessed one way.
pub(super) fn others(habits: &Habits, act: Act) -> Vec<Habits> {
    let mut found = Vec::new();
    let mut other = |change: &dyn Fn(&mut Habits)| {
        let mut habits = habits.clone();
        change(&mut habits);
        found.push(habits);
    };
    match act {
        // Other editors move the caret and erase in two writes.
        Act::Erase if habits.kind == Kind::Vim => {
            other(&|habits| habits.leaves = !habits.leaves);
        }
        Act::EraseStart => other(&|habits| habits.past_start = !habits.past_start),
        Act::EraseJoin => other(&|habits| habits.joins = !habits.joins),
        Act::EraseIndent | Act::Unindent(_) => {
            for tab in [4, 2, 8, 3] {
                other(&|habits| {
                    habits.erases_tab = true;
                    habits.tab = tab;
                });
            }
            other(&|habits| habits.erases_tab = false);
            if habits.kind == Kind::Vim {
                other(&|habits| habits.leaves = !habits.leaves);
            }
        }
        Act::Indent => other(&|habits| habits.indents = !habits.indents),
        Act::Block(above, _) | Act::Line(above) | Act::OpenLine(above) => {
            for columns in INDENTS {
                other(&|habits| {
                    habits.indents = true;
                    habits.after.insert(above, columns);
                });
            }
            if let Above::Leader(c) = above {
                let now = habits.leaders.get(&c) == Some(&true);
                other(&|habits| {
                    habits.indents = true;
                    habits.leaders.insert(c, !now);
                });
            }
        }
        Act::Cross(width) => {
            let now = habits.width.is_some();
            other(&|habits| habits.width = (!now).then_some(width));
        }
        Act::Open(c) | Act::Pair(c) | Act::Skip(c) => {
            let open = match c {
                ')' => '(',
                ']' => '[',
                '}' => '{',
                quote => quote,
            };
            let now = habits.partner(open).is_some();
            other(&|habits| {
                if habits.pairs.is_none() {
                    habits.pairs = Some(!now);
                } else {
                    habits.unlike.insert(open, !now);
                }
            });
        }
        Act::Dedent => other(&|habits| habits.closes = !habits.closes),
        Act::Margin(rows) => {
            other(&|habits| habits.margin = (rows + 1, habits.margin.1.max(rows + 1)))
        }
        Act::Rows => other(&|habits| habits.wrap = Some(Wrap::Word { indent: false })),
        Act::Side => other(&|habits| habits.leaps = !habits.leaps),
        Act::Full if habits.kind == Kind::Nano => {
            for wrap in [Wrap::Char, Wrap::Slide] {
                other(&|habits| habits.wrap = Some(wrap));
            }
        }
        Act::Full => {
            for leaps in [false, true] {
                other(&|habits| {
                    habits.wrap = Some(Wrap::Side);
                    habits.leaps = leaps;
                });
            }
        }
        Act::Past => {
            let nano = habits.kind == Kind::Nano;
            let ways: &[Wrap] = if nano {
                &[Wrap::Char, Wrap::Slide]
            } else {
                &[
                    Wrap::Word { indent: false },
                    Wrap::Word { indent: true },
                    Wrap::Char,
                ]
            };
            for &wrap in ways {
                other(&|habits| habits.wrap = Some(wrap));
            }
        }
        Act::Tab => {
            for tab in [4, 2, 8, 3] {
                other(&|habits| habits.tab = tab);
            }
        }
        Act::Arrow => other(&|habits| habits.raw_arrows = !habits.raw_arrows),
        Act::Change => other(&|habits| habits.dollar = !habits.dollar),
        Act::Start => other(&|habits| habits.starts = !habits.starts),
        Act::Erase | Act::ErasePair | Act::Command(_) | Act::Put | Act::Scroll | Act::Type => {}
    }
    found
}
