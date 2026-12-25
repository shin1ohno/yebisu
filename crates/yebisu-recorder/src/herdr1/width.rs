//! How many columns a pane has. Herdr 1 does not say; a column that is not
//! there is refused, so the edge is found by asking for single cells. Every
//! refusal is a line in the server's log, so the edge is looked for only when
//! a pane is new or its rows no longer fit.

use super::{
    api::Api,
    error::{Error, Result},
};

/// The widest terminal looked for.
const MAX_COLS: u16 = 4096;

/// The columns of the pane, looked for first at the widths in `likely`.
/// `row` is any row it has.
pub fn columns(api: &Api, pane_id: &str, row: u64, likely: &[u16]) -> Result<u16> {
    edge(likely, |col| api.has_column(pane_id, row, col))
}

/// The first column `has` refuses.
fn edge(likely: &[u16], mut has: impl FnMut(u16) -> Result<bool>) -> Result<u16> {
    // Every column before `there` exists; `missing` does not.
    let (mut there, mut missing) = (0, None::<u16>);
    for cols in likely.iter().copied().filter(|cols| *cols > 0) {
        let known = cols <= there || missing.is_some_and(|missing| cols > missing);
        if known {
            continue;
        }
        if !has(cols - 1)? {
            missing = Some(cols - 1);
            continue;
        }
        there = cols;
        if missing == Some(cols) {
            return Ok(cols);
        }
        if missing.is_none_or(|missing| missing > cols) {
            if !has(cols)? {
                return Ok(cols);
            }
            there = cols + 1;
        }
    }
    let mut step = 32;
    let mut missing = loop {
        if let Some(missing) = missing {
            break missing;
        }
        let next = there.saturating_add(step).min(MAX_COLS);
        if there >= MAX_COLS {
            return Err(Error::Strange("pane.selection.read"));
        }
        if has(next)? {
            there = next + 1;
        } else {
            missing = Some(next);
        }
        step = step.saturating_mul(2);
    };
    while there < missing {
        let middle = there + (missing - there) / 2;
        if has(middle)? {
            there = middle + 1;
        } else {
            missing = middle;
        }
    }
    if missing == 0 {
        return Err(Error::OutOfRange);
    }
    Ok(missing)
}

#[cfg(test)]
#[path = "width_tests.rs"]
mod tests;
