//! Web addresses a terminal pane shows, opened by a tap or pointer click
//! with Command held (L66). Modified from shin1ohno/herdr-gpui
//! crates/sheprd-gpui/src/terminal/links.rs at
//! 398c132a06723a0cc1494842a34666d173ec0200 (`pane_link_at`,
//! `pane_hyperlink_at`, `frame_link`, `plain_url`) and links/wrap.rs.
//!
//! Terminal content is untrusted. Only an `http` or `https` address opens,
//! and the address opened is the text the pane shows, or the target an
//! explicit hyperlink names, byte for byte: nothing is resolved, completed or
//! run. Any other scheme, and any file path, opens nothing; the press says
//! why in the status line. Unlike the fork, which opens files and some other
//! schemes on the machine that runs the pane, this client runs on an iPad
//! and the panes run elsewhere, so those are refused here.
use crate::terminal::{HIDDEN, in_rect};
use sheprd_client::protocol::{CellData, FrameData, PaneSurfaceFrame};
use std::ops::{Range, RangeInclusive};

mod copy;
mod file;
mod hover;
mod list;
pub(crate) mod localhost;
pub(crate) mod menu;
mod open;
pub(crate) mod plain;
mod preview;
#[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
pub(crate) mod qa;
mod repeat;
pub(crate) mod resolve;
mod terminal;
pub(crate) mod touch;
mod wrap;

use wrap::Joins;

use crate::handoff::cells::continuations;
pub(crate) use copy::{all_shown, percent_decoded};
pub(crate) use hover::Hover;
pub(crate) use list::ScreenLink;
pub(crate) use touch::UrlActions;

/// `value` when it is a web address a tap may open: the check every link of
/// a pane passes, for text that names its addresses in another way.
pub(crate) fn web_address(value: &str) -> Option<String> {
    plain::web(value)
}

/// What the link `url` in a mod's text opens, with the refusals of a link in
/// a pane.
fn named_target(url: &str) -> Target {
    plain::web(url).map_or(Target::Refused(Refusal::Malformed), plain::target)
}

/// The web address `text` starts with, read as in a pane, but ended by the
/// signs of formatted text too.
pub(crate) fn web_token(text: &str) -> Option<&str> {
    let after = text
        .strip_prefix("http://")
        .or_else(|| text.strip_prefix("https://"))?;
    let head = text.get(..text.floor_char_boundary(plain::MAX_URL_BYTES))?;
    // Its host first: a text of many addresses without one is not read to
    // the end again for each of them.
    let start = text.len() - after.len();
    let host = head.get(start..)?.find(['/', '?', '#']);
    plain::host(host.map_or(head, |at| head.get(..start + at).unwrap_or(head)))?;
    let ends = |c: char| plain::separates(c) || matches!(c, '*' | ']' | '|');
    let head = head.split(ends).next()?;
    let (range, _) = plain::plain_url(head, 0)?;
    let address = head.get(range)?;
    plain::web(address)?;
    text.starts_with(address).then_some(address)
}

/// The most bytes of text read around a press, as in the fork.
const MAX_ROW_BYTES: usize = 32768;

/// sheprd-terminal's `SOFT_WRAP` (fork crates/sheprd-terminal/src/lib.rs):
/// set on a Herdr 2 row's last cell when the emulator wrapped the row into
/// the next one. Herdr 1 frames never carry it.
pub(crate) const SOFT_WRAP: u16 = 1 << 9;

/// yebisu's own mark, never on the wire: the Herdr 2 composer
/// (`core/screen.rs`) sets it on the first cell of each row of a pane whose
/// emulator frame is not the pane's width yet, so that pane's soft-wrap
/// marks prove nothing.
pub(crate) const UNMARKED: u16 = 1 << 15;

/// What a link in a pane points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    /// An `http` or `https` address with a host, exactly as shown or named.
    Web(String),
    /// The address of another live Herdr 2 terminal of this host
    /// (`terminal.rs`); reading a frame alone never gives it.
    Terminal(String),
    /// A link that opens nothing here, and why.
    Refused(Refusal),
}

/// Why a link opens nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// An address with another scheme, named in lower case, such as `mailto`.
    Scheme(String),
    /// A file path, or a `file:` address: the file is on the pane's host.
    Path,
    /// A web address with a user name or password before its host.
    Credentials,
    /// An explicit hyperlink whose target is no address this client reads.
    Malformed,
    /// A web address at a row edge whose end nothing proves: a Herdr 1
    /// daemon without `pane.link.resolve`, or a Herdr 2 address the frame's
    /// soft-wrap marks cannot settle (at the pane's top-left, past
    /// `MAX_WRAPPED_ROWS` rows, or in a pane not yet resized).
    Unproven,
    /// Herdr did not answer where the address ends, or answered an error.
    Unanswered,
    /// The screen changed before Herdr's answer arrived.
    Changed,
    /// Herdr found no web address under the press.
    NoAddress,
}

impl Refusal {
    /// The status line for a press on such a link: one line.
    pub(crate) fn reason(&self) -> String {
        match self {
            Self::Scheme(scheme) => {
                format!("Not opened: {scheme}: link · only http and https addresses open")
            }
            Self::Path => "Not opened: a file path is on the host · only web addresses open".into(),
            Self::Credentials => {
                "Not opened: the address has a user name or password in it".into()
            }
            Self::Malformed => "Not opened: the link names no web address".into(),
            Self::Unproven => {
                "Not opened: the address meets the line edge and may go on · Herdr cannot say where it ends".into()
            }
            Self::Unanswered => "Not opened: Herdr did not say where the address ends".into(),
            Self::Changed => "Not opened: the screen changed · press again".into(),
            Self::NoAddress => "Not opened: Herdr found no web address there".into(),
        }
    }
}

/// A link read from a pane's rows, and the frame cells it covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Link {
    pub(crate) target: Target,
    /// The first row the link covers, and its columns there.
    pub(crate) row: u16,
    pub(crate) columns: Range<u16>,
    /// The rows below `row` that a wrapped link goes on to, with the columns
    /// it covers on each; empty for a link on one row.
    pub(crate) continued: Vec<(u16, Range<u16>)>,
    /// Whether this address or path meets a row edge where the terminal may have
    /// wrapped it: read across rows, or running into the right edge of a row
    /// whose next row could go on with it. A Herdr 1 surface carries no
    /// soft-wrap flag, so there such an address is only a candidate and opens
    /// only once Herdr says where it ends (`resolve`), never as read here.
    /// Herdr 2 frames carry the emulator's soft-wrap mark, which proves a
    /// wrap or a line end; only what the mark cannot settle stays a
    /// candidate there (`wrap`).
    pub(crate) unproven: bool,
    /// Whether the rows of this path were joined although the emulator marks
    /// no wrap (`broken_path`): good enough to name it, not to copy it. Where
    /// the frame shows that its program did not break the line, the path ends
    /// at the edge and is no guess.
    pub(crate) guessed: bool,
}

impl Link {
    /// Every row the link covers, top to bottom, with its columns there.
    pub(crate) fn rows(&self) -> impl Iterator<Item = (u16, Range<u16>)> + '_ {
        std::iter::once((self.row, self.columns.clone())).chain(self.continued.iter().cloned())
    }
}

/// The columns and rows of the pane that holds frame cell (`column`, `row`),
/// which a link never leaves. A popup is never a pane, so none while one is
/// shown. A surface without panes is one pane over the whole frame.
fn pane_area(
    surface: &PaneSurfaceFrame,
    column: u16,
    row: u16,
) -> Option<(Range<u16>, Range<u16>)> {
    if surface.popup.is_some() {
        return None;
    }
    let frame = &surface.frame;
    if surface.panes.is_empty() {
        return Some((0..frame.width, 0..frame.height));
    }
    let rect = surface
        .panes
        .iter()
        .find(|pane| in_rect(pane.inner_rect, column, row))?
        .inner_rect;
    Some((
        rect.x..rect.x.saturating_add(rect.width),
        rect.y..rect.y.saturating_add(rect.height),
    ))
}

/// The columns of the pane at frame cell (`column`, `row`) and the rows of the
/// line there, joined where the terminal wrapped it; `marked` as for
/// `pane_link_at`.
pub(crate) fn pane_line_at(
    surface: &PaneSurfaceFrame,
    column: u16,
    row: u16,
    marked: bool,
) -> Option<(Range<u16>, RangeInclusive<u16>)> {
    let (columns, rows) = pane_area(surface, column, row)?;
    let area = wrap::Area::new(&surface.frame, columns.clone(), rows, Joins::of(marked));
    Some((columns, area.line(row)))
}

/// The link of either kind, explicit or read from the text, at frame cell
/// (`column`, `row`) of a pane. `marked` says the frame carries the
/// emulator's soft-wrap marks: a Herdr 2 frame.
pub(crate) fn pane_link_at(
    surface: &PaneSurfaceFrame,
    column: u16,
    row: u16,
    marked: bool,
) -> Option<Link> {
    let (columns, rows) = pane_area(surface, column, row)?;
    frame_link(&surface.frame, column, row, columns, rows, marked)
}

/// Whether an explicit hyperlink covers the pane cell at (`column`, `row`),
/// whatever its destination, even one `pane_link_at` cannot read.
pub(crate) fn pane_hyperlink_at(surface: &PaneSurfaceFrame, column: u16, row: u16) -> bool {
    let Some((columns, rows)) = pane_area(surface, column, row) else {
        return false;
    };
    rows.contains(&row)
        && link_cell(&surface.frame, column, row, columns.start, columns.end).is_some_and(
            |(cells, selected, source)| {
                cells[selected]
                    .hyperlink
                    .or(cells[source].hyperlink)
                    .is_some()
            },
        )
}

/// The text a cell shows: a blank for concealed or empty cells.
fn shown(cell: &CellData) -> &str {
    if cell.modifier & HIDDEN != 0 || cell.symbol.is_empty() {
        " "
    } else {
        cell.symbol.as_str()
    }
}

/// The row's cells from `start` to `end`, the index of the one at `column`,
/// and the index of the cell that draws it, which for a wide glyph's
/// continuation is the glyph's own; `None` off the row or on concealed text.
fn link_cell(
    frame: &FrameData,
    column: u16,
    row: u16,
    start: u16,
    end: u16,
) -> Option<(&[CellData], usize, usize)> {
    if column < start || column >= end || end > frame.width || row >= frame.height {
        return None;
    }
    let offset = usize::from(row) * usize::from(frame.width);
    let cells = frame
        .cells
        .get(offset + usize::from(start)..offset + usize::from(end))?;
    let selected = usize::from(column - start);
    let continuing = continuations(cells);
    let source = (0..=selected).rev().find(|&i| !continuing[i]).unwrap_or(0);
    (cells.get(source)?.modifier & HIDDEN == 0).then_some((cells, selected, source))
}

/// What an explicit hyperlink's target points at.
fn explicit_target(destination: &str) -> Target {
    if let Some(url) = plain::web(destination) {
        return plain::target(url);
    }
    // Neither a drive letter nor the name in `main.rs:12:5` is a scheme.
    if (plain::windows_path(destination) && !destination.chars().any(char::is_control))
        || plain::file_position(destination)
    {
        return Target::Refused(Refusal::Path);
    }
    match plain::scheme(destination) {
        Some(scheme) if scheme.eq_ignore_ascii_case("file") => Target::Refused(Refusal::Path),
        // A web scheme that failed validation names no address.
        Some(scheme)
            if scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https") =>
        {
            Target::Refused(Refusal::Malformed)
        }
        Some(scheme) => Target::Refused(Refusal::Scheme(scheme.to_ascii_lowercase())),
        // No scheme: a path as a program names it.
        None if !destination.is_empty() && !destination.chars().any(char::is_control) => {
            Target::Refused(Refusal::Path)
        }
        None => Target::Refused(Refusal::Malformed),
    }
}

/// The link at cell (`column`, `row`) of the pane that covers `columns` and
/// `rows` of `frame`, which it never leaves; `marked` as for `pane_link_at`.
fn frame_link(
    frame: &FrameData,
    column: u16,
    row: u16,
    columns: Range<u16>,
    rows: Range<u16>,
    marked: bool,
) -> Option<Link> {
    if !rows.contains(&row) {
        return None;
    }
    let (cells, selected, source) = link_cell(frame, column, row, columns.start, columns.end)?;
    let left = columns.start;
    // Cell indexes fit the row, whose width is a `u16`.
    let span = |cells: Range<usize>| left + cells.start as u16..left + cells.end as u16;
    // An explicit link is authoritative, even when its target is refused.
    if let Some(index) = cells[selected].hyperlink.or(cells[source].hyperlink) {
        let destination = frame.hyperlinks.get(index as usize)?;
        let continuing = continuations(cells);
        let on_link = |i: &usize| continuing[*i] || cells[*i].hyperlink == Some(index);
        let first = (0..=source)
            .rev()
            .take_while(on_link)
            .last()
            .unwrap_or(source);
        let last = (selected..cells.len())
            .take_while(on_link)
            .last()
            .unwrap_or(selected);
        return Some(Link {
            target: explicit_target(destination),
            row,
            columns: span(first..last + 1),
            continued: Vec::new(),
            unproven: false,
            guessed: false,
        });
    }
    text_link(frame, (row, source), columns, rows, Joins::of(marked))
}

/// The path around cell `source` of `row` when it fills its row and may go on
/// at the start of the next one, where only its program can have broken it
/// (`Joins::Program`). Its first row must already look like part of a path.
fn broken_path(
    frame: &FrameData,
    at: (u16, usize),
    columns: &Range<u16>,
    rows: &Range<u16>,
) -> Option<Link> {
    let link = text_link(frame, at, columns.clone(), rows.clone(), Joins::Program)?;
    let first = usize::from(link.row) * usize::from(frame.width);
    let begun = frame
        .cells
        .get(first + usize::from(link.columns.start)..first + usize::from(link.columns.end))?
        .iter()
        .any(|cell| matches!(shown(cell), "/" | "\\"));
    // Rows that the emulator wrapped are no guess.
    let area = wrap::Area::new(frame, columns.clone(), rows.clone(), Joins::Marks);
    let broken = !link.continued.is_empty() && !area.wraps(link.row);
    (link.target == Target::Refused(Refusal::Path) && broken && begun).then_some(Link {
        // The emulator did say that it wrapped none of these rows.
        unproven: false,
        guessed: true,
        ..link
    })
}

/// The address or word read from the text around cell `source` of `row`.
fn text_link(
    frame: &FrameData,
    (row, source): (u16, usize),
    columns: Range<u16>,
    rows: Range<u16>,
    joins: Joins,
) -> Option<Link> {
    // Most rows end their line before the right edge and are read alone;
    // an address that runs into the edge, or starts a row under one that
    // does, is read with the rows it may span, as one line.
    let area = wrap::Area::new(frame, columns.clone(), rows.clone(), joins);
    let lines = area.around(row, source);
    let run = area.read(lines.rows.clone())?;
    let found = plain::read(&run.text, run.start_of(row, source)?);
    let proven = area.marks(&lines.rows);
    // A program that breaks its own lines cuts a path without a mark. A path
    // opens nothing, so the guess only decides what is named; an address
    // never goes on without a mark.
    if proven
        && joins == Joins::Marks
        && found
            .as_ref()
            .is_none_or(|found| found.target == Target::Refused(Refusal::Path))
        && let Some(path) = broken_path(frame, (row, source), &columns, &rows)
    {
        return Some(path);
    }
    let found = found?;
    // An address that starts the pane's first row may go on from the row
    // above, which the frame does not show: marks or not, it is read as a
    // frame without them reads it (owner decision Q1-B on #141).
    if proven && *lines.rows.start() == rows.start && found.range.start == 0 {
        return text_link(frame, (row, source), columns, rows, Joins::Look);
    }
    let segments = run.segments(&found.range);
    // The address may go on past what was read: to the right edge of a row
    // whose next row is not certainly a new line, or above the rows read.
    // Without marks, also across any row edge, where the terminal may or
    // may not have wrapped; with them, every edge read was a proven wrap.
    let edge = found.open && !area.ends_line(*lines.rows.end());
    let cut = found.range.start == 0 && lines.cut_above;
    let unproven = edge || cut || (!proven && segments.len() > 1);
    let mut segments = segments.into_iter();
    let (row, columns) = segments.next()?;
    Some(Link {
        target: found.target,
        row,
        columns,
        continued: segments.collect(),
        unproven,
        guessed: false,
    })
}

#[cfg(test)]
#[path = "terminal_links_tests.rs"]
mod tests;
