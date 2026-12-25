//! Reads an editor's screen: which program it is, where the caret's window
//! stands, what its rows say and which mode it is in.

use super::{
    habits::{Habits, Kind},
    lay::{Area, Looks, Numbers, Wrap},
    text::{After, Page, Place, Text, class},
};
use crate::{
    Hint, Style,
    boxfind::{self, Sight},
    grid::Grid,
    line::Glyph,
    sym::Sym,
};
use std::{
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    sync::Arc,
};

/// What a screen shows about the mode, beside the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Sign {
    pub(crate) banner: Banner,
    /// The cursor's shape and the bracketed paste mode: many setups change
    /// one of them with the mode.
    shape: u8,
    paste: Option<bool>,
    /// The first word of the status row, hashed.
    word: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Banner {
    None,
    Insert,
    Normal,
    Replace,
    Visual,
    /// A shell or another mode in which letters are not this engine's.
    Other,
}

/// Programs that run an editor and keep their own name in front.
fn hides_editor(name: &str) -> bool {
    matches!(
        name,
        "bash"
            | "crontab"
            | "doas"
            | "fish"
            | "gh"
            | "git"
            | "hg"
            | "jj"
            | "ssh"
            | "sudo"
            | "svn"
            | "tmux"
            | "visudo"
            | "zsh"
    )
}

/// The program that draws this screen, if its keys are known.
pub(crate) fn kind(grid: &Grid, hint: Hint<'_>, before: Option<Kind>) -> Option<Kind> {
    if hint.alternate_screen == Some(false) {
        return None;
    }
    let name = hint
        .program
        .map(|name| name.rsplit('/').next().unwrap_or(name));
    let named = name.and_then(|name| match name {
        "nvim" => Some(Kind::Nvim),
        "vi" | "view" | "vimdiff" | "rvim" => Some(Kind::Vim),
        "nano" | "rnano" | "pico" => Some(Kind::Nano),
        "less" | "man" => Some(Kind::Less),
        name if name == "vim" || name.starts_with("vim.") => Some(Kind::Vim),
        _ => None,
    });
    if named.is_some() {
        return named;
    }
    // The program's name comes late, and `git` or `sudo` hides it.
    let title = grid.row_text(0);
    if title.trim_start().starts_with("GNU nano") {
        return Some(Kind::Nano);
    }
    let last = grid.rows.saturating_sub(1);
    // In a split only the first window's marks stand at the edge.
    let fills = |y: u16| {
        grid.slot(0, y).is_some_and(|slot| slot.sym.as_str() == "~")
            && (1..grid.cols.min(6)).all(|x| grid.blank(x, y))
    };
    let filled = (0..last).rev().take(4).filter(|&y| fills(y)).count() >= 2;
    // The mode line alone is not enough: an agent's input box has one too.
    let hides = name.is_some_and(hides_editor);
    if filled || hides && banner(grid) == Banner::Insert {
        // Neovim asks for a cursor shape as it starts, vim does not.
        let shaped = grid.caret.is_some_and(|caret| caret.shape != 0);
        return Some(match before {
            Some(before) if before.vi() => before,
            _ if shaped => Kind::Nvim,
            _ => Kind::Vim,
        });
    }
    // An agent can follow an editor with no screen seen between them.
    let agent = !hides
        && grid
            .caret
            .is_some_and(|caret| matches!(boxfind::find(grid, caret), Sight::Open(_)));
    before.filter(|_| hint.alternate_screen == Some(true) && !agent)
}

fn banner(grid: &Grid) -> Banner {
    for y in (grid.rows.saturating_sub(2)..grid.rows).rev() {
        let text = grid.row_text(y);
        let text = text.trim_start();
        let Some(word) = text.strip_prefix("-- ") else {
            continue;
        };
        if word.starts_with("INSERT --") {
            return Banner::Insert;
        }
        if word.starts_with("REPLACE --") {
            return Banner::Replace;
        }
        if word.starts_with("VISUAL") {
            return Banner::Visual;
        }
        if word.contains(" --") {
            return Banner::Other;
        }
    }
    Banner::None
}

/// The last row says where the caret is in the file: `12,5-9   40%`.
pub(crate) fn ruler(grid: &Grid) -> bool {
    let text = grid.row_text(grid.rows.saturating_sub(1));
    let mut words = text.split_whitespace().rev();
    let place = |word: &str| {
        word.split_once(',').is_some_and(|(line, column)| {
            !line.is_empty()
                && line.chars().all(|c| c.is_ascii_digit())
                && column.starts_with(|c: char| c.is_ascii_digit())
        })
    };
    let part = words.next().unwrap_or("");
    matches!(part, "All" | "Top" | "Bot") && words.next().is_some_and(place)
        || part.ends_with('%') && words.next().is_some_and(place)
}

pub(crate) fn sign(grid: &Grid, area: Option<Area>, hint: Hint<'_>) -> Sign {
    let mut banner = banner(grid);
    // Drawn below the window, or below all of them.
    let last = grid.rows.saturating_sub(1);
    let below = area.map_or(last, |area| area.bottom);
    let mut hasher = DefaultHasher::new();
    for y in [below, last.saturating_sub(1)] {
        if y < below || y >= last {
            continue;
        }
        let text = grid.row_text(y);
        let word = text
            .split(|c: char| !c.is_alphanumeric() && c != '-')
            .find(|word| !word.is_empty())
            .unwrap_or("");
        // One word only: a file's name does not change with the mode, and a
        // clock would make every sign a new one.
        if word.len() <= 8 && !word.contains(|c: char| c.is_ascii_digit()) {
            word.hash(&mut hasher);
        }
        if banner == Banner::None {
            banner = match word {
                "INSERT" => Banner::Insert,
                "NORMAL" => Banner::Normal,
                "VISUAL" | "V-LINE" | "V-BLOCK" => Banner::Visual,
                "REPLACE" => Banner::Replace,
                "TERMINAL" => Banner::Other,
                _ => Banner::None,
            };
        }
    }
    Sign {
        banner,
        shape: grid.caret.map_or(0, |caret| caret.shape),
        paste: hint.bracketed_paste,
        word: hasher.finish(),
    }
}

/// The background most cells have.
fn background(grid: &Grid) -> u32 {
    let mut counts: HashMap<u32, usize> = HashMap::new();
    for y in 0..grid.rows {
        for x in (0..grid.cols).step_by(3) {
            if let Some(slot) = grid.slot(x, y)
                && !slot.style.reversed()
            {
                *counts.entry(slot.style.bg).or_default() += 1;
            }
        }
    }
    counts
        .into_iter()
        .max_by_key(|(bg, count)| (*count, u32::MAX - bg))
        .map_or(0, |(bg, _)| bg)
}

/// The caret's window on this screen.
pub(crate) fn area(grid: &Grid, kind: Kind) -> Option<Area> {
    let caret = grid.caret?;
    let last = grid.rows.checked_sub(1)?;
    let ground = background(grid);
    let marked = |x: u16, y: u16| {
        grid.slot(x, y)
            .is_some_and(|slot| slot.style.reversed() || slot.style.bg != ground)
    };
    let mut area = Area {
        left: 0,
        right: grid.cols,
        top: 0,
        bottom: last,
        gutter: 0,
        digits: 0,
        numbers: Numbers::None,
    };
    match kind {
        Kind::Less => return None,
        Kind::Nano => {
            area.top = u16::from(marked(grid.cols / 2, 0));
            let helps = |y: u16| grid.row_text(y).trim_start().starts_with('^');
            if helps(last) && last >= 3 && helps(last - 1) {
                area.bottom = last - 2;
            }
        }
        Kind::Vim | Kind::Nvim => {
            let divides = |x: u16| {
                let line = |y: u16| {
                    grid.slot(x, y)
                        .is_some_and(|slot| matches!(slot.sym.as_str(), "|" | "│" | "┃"))
                };
                if !line(caret.y) {
                    return false;
                }
                let up = (0..caret.y).rev().take_while(|&y| line(y)).count();
                let down = (caret.y + 1..last).take_while(|&y| line(y)).count();
                let end = caret.y + u16::try_from(down).unwrap_or(0) + 1;
                up + down >= 3 && (end >= last || marked(x, end))
            };
            area.left = (0..caret.x)
                .rev()
                .find(|&x| divides(x))
                .map_or(0, |x| x + 1);
            area.right = (caret.x + 1..grid.cols)
                .find(|&x| divides(x))
                .unwrap_or(grid.cols);
            let bar = |y: u16| (area.left..area.right).all(|x| marked(x, y));
            area.top = (0..caret.y).rev().find(|&y| bar(y)).map_or(0, |y| y + 1);
            area.bottom = (caret.y + 1..last).find(|&y| bar(y)).unwrap_or(last);
        }
    }
    if !area.contains(caret.x, caret.y) {
        return None;
    }
    gutter(grid, &mut area);
    Some(area)
}

/// A number at the start of a row: its first and one past its last column,
/// and its value.
fn leading(grid: &Grid, area: &Area, y: u16) -> Option<(u16, u16, u32)> {
    let digit = |x: u16| {
        let mut chars = grid.slot(x, y)?.sym.as_str().chars();
        chars.next()?.to_digit(10)
    };
    // Signs of marks and errors may stand before the number.
    let from = (area.left..area.right.min(area.left + 12))
        .find(|&x| digit(x).is_some() || (x >= area.left + 4 && !grid.blank(x, y)))?;
    let mut value: u32 = 0;
    let mut x = from;
    while let Some(next) = digit(x).filter(|_| x < area.right) {
        value = value.checked_mul(10)?.checked_add(next)?;
        x += 1;
    }
    (x > from && x < area.right && grid.blank(x, y)).then_some((
        from - area.left,
        x - area.left,
        value,
    ))
}

/// Finds the column of line numbers: numbers that end in one column and
/// count up, or count away from the caret.
fn gutter(grid: &Grid, area: &mut Area) {
    let Some(caret) = grid.caret else { return };
    let rows: Vec<(u16, (u16, u16, u32))> = (area.top..area.bottom)
        .filter_map(|y| Some((y, leading(grid, area, y)?)))
        .collect();
    let mut ends: HashMap<u16, usize> = HashMap::new();
    for (_, (_, end, _)) in &rows {
        *ends.entry(*end).or_default() += 1;
    }
    let Some((end, _)) = ends
        .into_iter()
        .max_by_key(|(end, count)| (*count, u16::MAX - end))
    else {
        return;
    };
    if caret.x < area.left + end + 1 {
        return;
    }
    let others: Vec<(u16, u32)> = rows
        .iter()
        .filter(|(y, (_, at, _))| *at == end && *y != caret.y)
        .map(|(y, (_, _, value))| (*y, *value))
        .collect();
    let own = rows
        .iter()
        .find(|(y, _)| *y == caret.y)
        .map(|(_, (from, at, value))| (*from, *at, *value));
    let steps = |rows: &[(u16, u32)], up: bool| {
        rows.windows(2).all(|pair| match pair {
            [(_, a), (_, b)] if up => a.checked_add(1) == Some(*b),
            [(_, a), (_, b)] => b.checked_add(1) == Some(*a),
            _ => true,
        })
    };
    let split = others.partition_point(|(y, _)| *y < caret.y);
    let (before, behind) = others.split_at(split);
    let mut all = others.clone();
    if let Some((.., value)) = own.filter(|(_, at, _)| *at == end) {
        all.insert(split, (caret.y, value));
    }
    let colored = |y: u16| {
        let number = grid.slot(area.left + end - 1, y).map(|slot| slot.style);
        let text = grid.slot(area.right - 1, y).map(|slot| slot.style);
        number != text
    };
    let sure = all.len() >= 3 || all.first().is_some_and(|(y, _)| colored(*y));
    // The caret's row may go on from the line above: it has no number then.
    // One in another column, further left, is a relative window's.
    let absolute = steps(&all, true) && sure && own.is_none_or(|(_, at, _)| at == end);
    let near = |rows: &[(u16, u32)], last: bool| {
        let next = if last { rows.last() } else { rows.first() };
        next.is_none_or(|(_, value)| *value == 1)
    };
    let relative = !others.is_empty()
        && steps(before, false)
        && steps(behind, true)
        && near(before, true)
        && near(behind, false)
        && (others.len() >= 3 || colored(others.first().map_or(caret.y, |(y, _)| *y)));
    if relative && !(absolute && all.len() > 1) {
        area.numbers = Numbers::Relative {
            own: own.is_some_and(|(_, _, value)| value != 0),
        };
    } else if absolute {
        area.numbers = Numbers::Absolute;
    } else {
        return;
    }
    area.digits = end;
    area.gutter = end + 1;
}

/// A row behind the end of the file: a lone mark, or the mark and, some way
/// from it, a line of the greeting.
fn filler(grid: &Grid, area: &Area, y: u16) -> bool {
    grid.slot(area.left, y)
        .is_some_and(|slot| slot.sym.as_str() == "~")
        && (area.left + 1..area.right.min(area.left + 8)).all(|x| grid.blank(x, y))
}

pub(crate) fn looks(grid: &Grid, area: &Area, habits: &Habits) -> Looks {
    let mut looks = Looks::default();
    let mut buffer = [0; 4];
    looks.trail = habits
        .trail
        .map(|sign| (Sym::new(sign.encode_utf8(&mut buffer)), Style::default()));
    let caret = grid.caret.map(|caret| caret.y);
    for y in (area.top..area.bottom).rev() {
        if looks.filler.is_none() && filler(grid, area, y) {
            looks.filler = grid
                .slot(area.left, y)
                .map(|slot| (slot.sym.clone(), slot.style));
        }
        if Some(y) != caret
            && area.digits > 0
            && let Some(slot) = grid.slot(area.left + area.digits - 1, y)
            && !slot.sym.blank()
            && slot.sym.as_str() != "~"
        {
            looks.number = slot.style;
        }
    }
    let ground = (area.top..area.bottom)
        .rev()
        .filter(|&y| Some(y) != caret)
        .find_map(|y| {
            grid.slot(area.right - 1, y)
                .filter(|slot| slot.sym.blank())
                .map(|slot| slot.style)
        });
    looks.blank = ground.unwrap_or_default();
    if habits.kind == Kind::Nano {
        looks.filler = Some((Sym::new(" "), looks.blank));
    }
    looks
}

fn glyphs(grid: &Grid, y: u16, from: u16, to: u16) -> Vec<Glyph> {
    let mut glyphs = Vec::new();
    for x in from..to {
        let Some(slot) = grid.slot(x, y).filter(|slot| !slot.spacer) else {
            continue;
        };
        let text = slot.sym.as_str();
        let mut glyph = Glyph::new(if text.is_empty() { " " } else { text }, slot.style, false);
        let wide = grid.slot(x + 1, y).is_some_and(|next| next.spacer);
        glyph.width = if wide { 2 } else { 1 };
        glyphs.push(glyph);
    }
    glyphs
}

fn trim(glyphs: &mut Vec<Glyph>) {
    while glyphs.last().is_some_and(|glyph| glyph.sym.blank()) {
        glyphs.pop();
    }
}

/// A window's rows as they were read.
pub(crate) struct Read {
    pub(crate) page: Page,
    /// How long lines go on, if the window shows one that tells.
    pub(crate) wrap: Option<Wrap>,
}

/// Reads the rows of `area` from row `from` on as lines. Which rows belong
/// together the line numbers say, or a row that is full to its edge.
pub(crate) fn page(grid: &Grid, area: &Area, habits: &Habits, from: u16) -> Option<Read> {
    let (kind, known) = (habits.kind, habits.wrap);
    let caret = grid.caret?;
    let start = area.left + area.gutter;
    let numbered = area.numbers != Numbers::None;
    let mut bottom = area.bottom;
    let mut after = After::More;
    let empty = |y: u16| (area.left..area.right).all(|x| grid.blank(x, y));
    let ends = |y: u16| {
        y != caret.y && (filler(grid, area, y) || (numbered || kind == Kind::Nano) && empty(y))
    };
    while bottom > from && ends(bottom - 1) {
        bottom -= 1;
        after = After::End;
    }
    if kind == Kind::Nano && after == After::End && !numbered && !empty(bottom.max(1) - 1) {
        // nano keeps an empty line at the end of the file.
        bottom = (bottom + 1).min(area.bottom);
    }
    let mut lines: Vec<Text> = Vec::new();
    let mut wrap = None;
    let mut place = None;
    let mut number = None;
    let mut open = false;
    let width = usize::from(area.width());
    // A window that slides has done so when the caret is at its edge: what
    // stands further left was not seen.
    let slid = known == Some(Wrap::Side) && caret.x + 1 >= area.right;
    let shift = if slid { width } else { 0 };
    for y in from..bottom {
        let first = grid.slot(area.left, y).map(|slot| slot.sym.as_str());
        let dangling = |x: u16| grid.slot(x, y).is_some_and(|slot| slot.sym.as_str() == "@");
        if y != caret.y
            && first == Some("@")
            && (area.left + 3..area.right).all(|x| grid.blank(x, y))
            || y + 1 == area.bottom && (1..=3).all(|x| dangling(area.right - x))
        {
            after = After::More;
            break;
        }
        let row_number = leading(grid, area, y).filter(|_| numbered);
        let goes_on = if numbered {
            row_number.is_none() && !lines.is_empty()
        } else {
            open && known != Some(Wrap::Side) && kind != Kind::Nano
        };
        if let (Some((_, _, value)), None, Numbers::Absolute) = (row_number, number, area.numbers) {
            number = value.checked_sub(u32::try_from(lines.len()).unwrap_or(0));
        }
        if let (Some((_, _, value)), Numbers::Relative { own: true }) = (row_number, area.numbers)
            && y == caret.y
        {
            number = value.checked_sub(u32::try_from(lines.len()).unwrap_or(0));
        }
        let mut row = glyphs(grid, y, start, area.right);
        let last = row.last().cloned();
        let mut cut = false;
        if kind == Kind::Nano
            && last
                .as_ref()
                .is_some_and(|glyph| glyph.sym.as_str() == ">" && glyph.style.reversed())
        {
            row.pop();
            cut = true;
            if kind == Kind::Nano {
                wrap = Some(Wrap::Slide);
            }
        }
        // The caret's row in nano may have slid by a page.
        let mut lead = 0;
        if kind == Kind::Nano
            && y == caret.y
            && row
                .first()
                .is_some_and(|glyph| glyph.sym.as_str() == "<" && glyph.style.reversed())
        {
            row.remove(0);
            lead = width.saturating_sub(8) + 1;
            if row
                .first()
                .is_some_and(|glyph| glyph.sym.as_str() == "]" && glyph.style.reversed())
            {
                row.remove(0);
                lead += 1;
            }
            wrap = Some(Wrap::Slide);
        }
        let filled = last.as_ref().is_some_and(|glyph| !glyph.sym.blank());
        if open && row_number.is_some() && kind.vi() {
            // A row full to its edge, and then another line.
            wrap = wrap.or(Some(Wrap::Side));
        }
        cut |= filled && known == Some(Wrap::Side);
        // Without numbers, a row after one that has no room for its first
        // word may belong to the line above.
        let mut shown = row.clone();
        trim(&mut shown);
        let used: u16 = shown.iter().map(|glyph| u16::from(glyph.width)).sum();
        let next = if numbered || filled || !kind.vi() || y + 1 >= bottom {
            Vec::new()
        } else {
            let mut next = glyphs(grid, y + 1, start, area.right);
            trim(&mut next);
            next
        };
        let goes = next.first().is_some_and(|glyph| !glyph.sym.blank());
        let tight = goes
            && match known {
                None | Some(Wrap::Word { .. }) => {
                    used * 2 > area.width() && used + 1 + super::lay::chunk(&next, 0) > area.width()
                }
                // A blank was the last letter that fitted.
                Some(Wrap::Char) => used + 1 == area.width(),
                _ => false,
            };
        let doubt = tight && known.is_none();
        open = filled || tight && !doubt;
        if let Some(sign) = habits.trail {
            let mut buffer = [0; 4];
            let sign = sign.encode_utf8(&mut buffer);
            for glyph in row
                .iter_mut()
                .rev()
                .skip_while(|glyph| glyph.sym.blank())
                .take_while(|glyph| glyph.sym.as_str() == sign)
            {
                glyph.sym = Sym::new(" ");
            }
        }
        trim(&mut row);
        let mut skip = 0;
        let mut base = 0;
        if goes_on && let Some(line) = lines.last_mut() {
            let blanks = row.iter().take_while(|glyph| glyph.sym.blank()).count();
            let columns = line.column(line.len()) % width.max(1);
            let gap = line.len() > 0 && columns != 0;
            let inside = class(line.glyphs.last(), false) == 2 && class(row.first(), false) == 2;
            if gap {
                // One blank may have been at the edge of either kind of row.
                let word = width - columns > 1
                    || known.is_some_and(|wrap| matches!(wrap, Wrap::Word { .. }));
                if word {
                    skip = if blanks == line.indent() { blanks } else { 0 };
                    if width - columns > 1 {
                        wrap = Some(Wrap::Word { indent: skip > 0 });
                    }
                }
                line.glyphs.push(Glyph::new(" ", Style::default(), false));
                row.drain(..skip);
            } else if (inside || kind == Kind::Nano) && wrap.is_none() {
                wrap = Some(Wrap::Char);
            }
            base = line.len();
            line.glyphs.append(&mut row);
            line.cut = cut;
            line.doubt = doubt;
        } else {
            let mut text = Text::of(row);
            text.cut = cut;
            text.doubt = doubt;
            text.lead = lead.max(shift);
            lines.push(text);
        }
        if y == caret.y {
            let index = lines.len() - 1;
            let line = lines.last_mut()?;
            let column = usize::from(caret.x.checked_sub(start)?);
            let mut x = skip
                + if lead > 0 {
                    lead - width.saturating_sub(8)
                } else {
                    0
                };
            let mut at = base;
            while x < column {
                if at >= line.len() {
                    line.glyphs.push(Glyph::new(" ", Style::default(), false));
                }
                x += line
                    .glyphs
                    .get(at)
                    .map_or(1, |glyph| usize::from(glyph.width));
                at += 1;
            }
            place = Some(Place { line: index, at });
        }
    }
    if lines.is_empty() && from == area.top {
        lines.push(Text::of(Vec::new()));
    }
    Some(Read {
        page: Page {
            top: number == Some(1),
            lines: lines.into_iter().map(Arc::new).collect(),
            number,
            after,
            caret: place.unwrap_or_default(),
            stale: 0,
            shift,
            follow: false,
        },
        wrap,
    })
}
