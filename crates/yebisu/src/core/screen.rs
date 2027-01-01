use super::{
    pane_tree::{self, Layout, Node},
    pictures::Item,
    store::Saved,
};
use crate::shell::herdr2_frame::panes::{PaneRect, tree_lines};
use crate::{
    layout::{PaneMode, herdr2_pane_mode},
    live::{Live, cursor_hold::CursorHold},
    shell::single_pane::ColumnMetrics,
    terminal_painter::PlacedReady,
};
use sheprd_backend::{FrameData, KeyReporting, ScrollPosition, Size, SurfaceUpdate};
use sheprd_client::protocol::{
    CellData, ClientShellPane, ClientShellSnapshot, PaneSurfaceFrame, PaneSurfacePane,
    PaneSurfaceScrollMetrics, SurfaceRect,
};
use std::{sync::Arc, time::Instant};

#[derive(Default)]
pub(super) struct Screen {
    pub frame: Option<FrameData>,
    pub keys: KeyReporting,
    pub ended: bool,
    /// The program's exit code, when the stream's end gave one.
    pub exit_code: Option<i32>,
    /// The terminal could not be attached; `frame` says so. `ended` is set
    /// too: the pane reads nothing and takes no input.
    pub absent: bool,
    pub title: Option<String>,
    /// Where the view is in the terminal's history (issue #137 PR 6).
    pub scroll: Option<ScrollPosition>,
    /// Whether the program reads the mouse, so the wheel reaches it.
    pub mouse_reporting: bool,
    /// Whether the program is known to draw on the alternate screen.
    pub alternate: bool,
    /// The pictures its program printed, in its own cells.
    pub pictures: Arc<[Item]>,
    /// The program's cursor while it is hidden for a moment.
    pub cursor: CursorHold,
}
impl Screen {
    /// Takes `update`; true when it changed what is drawn or how input is
    /// written. A program may repaint the same cells for hours (issue 604).
    pub fn apply(&mut self, update: SurfaceUpdate) -> bool {
        self.apply_at(update, Instant::now())
    }

    pub(super) fn apply_at(&mut self, update: SurfaceUpdate, now: Instant) -> bool {
        fn set<T: PartialEq>(slot: &mut T, next: T) -> bool {
            let changed = *slot != next;
            *slot = next;
            changed
        }
        match update {
            SurfaceUpdate::Frame(mut frame) => {
                // A frame of another size has no place for the old cursor.
                let drawn = self
                    .frame
                    .as_ref()
                    .filter(|old| (old.width, old.height) == (frame.width, frame.height))
                    .and_then(|old| old.cursor.clone());
                // Compared as drawn: a cursor held over a repaint is no change.
                frame.cursor = self.cursor.next(drawn, frame.cursor.take(), now);
                set(&mut self.frame, Some(frame))
            }
            SurfaceUpdate::Rows { cursor, rows } => {
                let Some(frame) = &mut self.frame else {
                    return false;
                };
                let mut changed = false;
                for row in rows {
                    if row.x >= frame.width || row.y >= frame.height {
                        continue;
                    }
                    let start = usize::from(row.y) * usize::from(frame.width) + usize::from(row.x);
                    let count = usize::from(frame.width - row.x).min(row.cells.len());
                    if let Some(slots) = frame.cells.get_mut(start..start + count)
                        && *slots != row.cells[..count]
                    {
                        slots.clone_from_slice(&row.cells[..count]);
                        changed = true;
                    }
                }
                let cursor = self.cursor.next(frame.cursor.clone(), cursor, now);
                set(&mut frame.cursor, cursor) | changed
            }
            SurfaceUpdate::KeyReporting(keys) => set(&mut self.keys, keys),
            SurfaceUpdate::MouseReporting(on) => set(&mut self.mouse_reporting, on),
            SurfaceUpdate::Scroll(position) => set(&mut self.scroll, Some(position)),
            SurfaceUpdate::Ended(exit) => {
                self.ended = true;
                self.exit_code = exit.code;
                true
            }
            SurfaceUpdate::Title(title) => {
                set(&mut self.title, (!title.trim().is_empty()).then_some(title))
            }
            _ => false,
        }
    }

    /// The pane of the terminal `address`, which could not be attached.
    pub fn absent(address: &str, size: Size) -> Self {
        // One cell a character: a name the host chose, in ASCII only.
        let first = match super::other_machine(address) {
            Some((machine, _)) => {
                let name = machine.chars().filter(char::is_ascii_graphic);
                format!("{} is not reachable", name.take(40).collect::<String>())
            }
            None => "This terminal did not open".into(),
        };
        let lines = [first.as_str(), "", "Trying again by itself"];
        let (width, height) = (size.cols(), size.rows());
        let cells = (0..usize::from(height) * usize::from(width)).map(|at| {
            let (row, column) = (at / usize::from(width), at % usize::from(width));
            let symbol = lines.get(row).and_then(|line| line.chars().nth(column));
            CellData {
                symbol: symbol.unwrap_or(' ').to_string(),
                ..blank()
            }
        });
        Self {
            frame: Some(FrameData {
                width,
                height,
                cells: cells.collect(),
                cursor: None,
                hyperlinks: vec![],
                graphics: vec![],
            }),
            ended: true,
            absent: true,
            ..Self::default()
        }
    }

    /// The terminal is attached again: its next frame replaces the last.
    pub fn rejoined(&mut self) {
        *self = Self {
            frame: self.frame.take(),
            title: self.title.take(),
            pictures: std::mem::take(&mut self.pictures),
            ..Self::default()
        };
    }

    /// Hides a cursor the program has kept hidden for long enough; true when
    /// that changed the frame.
    pub fn hide_held_cursor(&mut self, now: Instant) -> bool {
        let Some(frame) = &mut self.frame else {
            return false;
        };
        let hidden = self.cursor.expired(now);
        let changed = hidden.is_some();
        frame.cursor = hidden.or(frame.cursor.take());
        changed
    }
}

fn blank() -> CellData {
    CellData {
        symbol: " ".into(),
        fg: 0,
        bg: 0,
        modifier: 0,
        skip: false,
        hyperlink: None,
    }
}

/// A tab's panes as drawn in one frame: the frame's size, the tree's cell
/// layout, and whether one pane takes the whole frame.
pub(super) struct Arranged {
    pub(super) frame: Size,
    pub(super) layout: Layout,
    pub(super) single: bool,
}

/// Lays out the tab's tree in `size` and decides whether the panes share the
/// column (plan v2 6, N panes). They do not when the tab is zoomed or its
/// document layout is one yebisu cannot edit; when the column is narrower
/// than two panes need; or when the tree divides it so far that a pane
/// would fall under the 280 x 206 pt minimum along a divided axis. The drawn
/// pane then gets the whole column, and every other pane keeps its size.
///
/// Each pane's size is its tree rect, which counts the one line cell between
/// neighbours (plan v2 7.14), so this rule, the size sent and the rect drawn
/// agree. A frame too small to hold the panes and their lines, or to give
/// each `LEAST_COLUMNS`, is one pane, also before the column is measured.
pub(super) fn arrange(size: Size, saved: &Saved, column: Option<ColumnMetrics>) -> Arranged {
    watched(saved, column).unwrap_or_else(|| fitted(size, saved, column))
}

/// The layout of a tab that keeps the size it has on the computer: every
/// pane at its own size, or the drawn pane alone where one pane is drawn at
/// a time. `None` for a tab of this iPad's size.
fn watched(saved: &Saved, column: Option<ColumnMetrics>) -> Option<Arranged> {
    let sizes = saved.watched.as_ref()?;
    let count = saved.ids.len();
    let narrow = column.is_some_and(|column| {
        herdr2_pane_mode(column.width, count, column.focus_only) == PaneMode::Single
    });
    let tree = saved.layout()?;
    let shared = (count > 1 && !saved.zoomed && !saved.protected && !narrow)
        .then(|| pane_tree::natural(&tree, sizes))
        .flatten();
    if let Some(natural) = shared {
        return Some(Arranged {
            frame: Size::new(natural.cols, natural.rows).ok()?,
            layout: natural.layout,
            single: false,
        });
    }
    let alone = pane_tree::natural(&Node::leaf("-"), sizes.get(saved.active..=saved.active)?)?;
    Some(Arranged {
        frame: Size::new(alone.cols, alone.rows).ok()?,
        layout: Layout {
            rects: alone.layout.rects.repeat(count),
            dividers: Vec::new(),
            fits: true,
        },
        single: count > 1,
    })
}

/// The layout of a tab that has this iPad's size.
fn fitted(size: Size, saved: &Saved, column: Option<ColumnMetrics>) -> Arranged {
    let cell = column.map(|c| (c.cell_width, c.cell_height));
    let tree = saved.layout().unwrap_or_else(|| Node::leaf("-"));
    let layout = pane_tree::layout(&tree, size.cols(), size.rows(), cell);
    let single = is_single(size, saved, (&tree, &layout), column);
    Arranged {
        frame: size,
        layout,
        single,
    }
}

fn is_single(
    size: Size,
    saved: &Saved,
    (tree, layout): (&Node, &Layout),
    column: Option<ColumnMetrics>,
) -> bool {
    let count = saved.ids.len().max(1);
    let thin = || layout.rects.iter().any(|rect| rect.cols < LEAST_COLUMNS);
    if count >= 2 && (!layout.fits || saved.zoomed || saved.protected || thin()) {
        return true;
    }
    let Some(column) = column else {
        return false;
    };
    if herdr2_pane_mode(column.width, count, column.focus_only) == PaneMode::Single {
        return true;
    }
    if count > 1 && !column.tree_fits(tree) {
        return true;
    }
    let (least_cols, least_rows) = column.minimum_cells();
    layout.rects.iter().any(|rect| {
        (rect.cols < size.cols() && rect.cols < least_cols)
            || (rect.rows < size.rows() && rect.rows < least_rows)
    })
}

/// The size to attach the tab with before any frame showed its panes: a
/// split leaves room for their borders, which `size`, the view's guess
/// without a frame, does not know (herdr-app #1276).
pub(super) fn first_size(size: Size, saved: &Saved, column: Option<ColumnMetrics>) -> Size {
    if saved.ids.len() < 2 || arrange(size, saved, column).single {
        return size;
    }
    saved
        .layout()
        .zip(column)
        .and_then(|(tree, column)| column.split_size(&tree))
        .unwrap_or(size)
}

/// The size `tab` would be asked for in the place of `drawn`, whose own is
/// `size`: the borders of a split take cells that one pane alone has.
pub(super) fn in_place_of(
    drawn: &Saved,
    size: Size,
    tab: &Saved,
    column: Option<ColumnMetrics>,
) -> Size {
    let Some(metrics) = column else {
        return size;
    };
    let asked = |saved: &Saved| match saved.layout() {
        Some(tree) if saved.ids.len() > 1 && !fitted(size, saved, column).single => {
            metrics.split_size(&tree)
        }
        _ => metrics.whole(),
    };
    let (Some(own), Some(other)) = (asked(drawn), asked(tab)) else {
        return size;
    };
    let moved =
        |now: u16, own: u16, other: u16| now.saturating_add(other).saturating_sub(own).max(1);
    let cols = moved(size.cols(), own.cols(), other.cols());
    let rows = moved(size.rows(), own.rows(), other.rows());
    Size::new(cols, rows).unwrap_or(size)
}

/// The fewest columns a terminal is given (issue 2141). In one column the
/// emulator has no room for a wide character: it panics, or never ends.
pub(super) const LEAST_COLUMNS: u16 = crate::terminal::LEAST_COLUMNS;

/// The size `size` a terminal has, or the next one that it can be given.
pub(super) fn wide(size: Size) -> crate::Result<Size> {
    Ok(Size::new(size.cols().max(LEAST_COLUMNS), size.rows())?)
}

/// What to send each terminal of the tab (plan v2 6.3, Herdr 2): its own
/// tree rect while the panes share the column, else the whole column for
/// the drawn pane and `None` for the others, which keep the size they last
/// had, so they do not reflow every time the column crosses a threshold.
pub(super) fn sizes(
    size: Size,
    saved: &Saved,
    column: Option<ColumnMetrics>,
) -> crate::Result<Vec<Option<Size>>> {
    let arranged = fitted(size, saved, column);
    let count = saved.ids.len().max(1);
    let drawn = wide(size)?;
    let sizes = (0..count)
        .map(|index| {
            if arranged.single {
                return Ok((index == saved.active).then_some(drawn));
            }
            let rect = arranged
                .layout
                .rects
                .get(index)
                .ok_or(crate::Error::CoreState)?;
            Ok(Some(wide(Size::new(rect.cols, rect.rows)?)?))
        })
        .collect::<crate::Result<Vec<_>>>()?;
    #[cfg(test)]
    probe::record(size, count, saved.active, &sizes);
    Ok(sizes)
}

#[cfg(test)]
/// A flat row (or column) of `count` panes, the layout before N panes, for
/// the sizing rules stated by pane count.
fn flat(count: usize, vertical: bool, active: usize) -> crate::Result<Saved> {
    let ids = (0..count.max(1))
        .map(|index| sheprd_backend::TerminalId::new(format!("pane-{index}")))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Saved {
        ids,
        active,
        vertical,
        ..Saved::default()
    })
}

#[cfg(test)]
pub(super) fn pane_size_for(
    size: Size,
    count: usize,
    vertical: bool,
    column: Option<ColumnMetrics>,
) -> crate::Result<Size> {
    let saved = flat(count, vertical, 0)?;
    let arranged = arrange(size, &saved, column);
    if arranged.single {
        return Ok(size);
    }
    let each = arranged
        .layout
        .rects
        .first()
        .copied()
        .ok_or(crate::Error::CoreState)?;
    Ok(Size::new(each.cols, each.rows)?)
}
/// `sizes` for a flat tab of `count` panes with pane `active` drawn.
#[cfg(test)]
pub(super) fn pane_sizes(
    size: Size,
    count: usize,
    vertical: bool,
    active: usize,
    column: Option<ColumnMetrics>,
) -> crate::Result<Vec<Option<Size>>> {
    sizes(size, &flat(count, vertical, active)?, column)
}
/// The view of a session with no tab to draw.
/// `none`: it has none at all; else its tab has panes of other apps only.
pub(super) fn no_tabs(epoch: u64, none: bool) -> Live {
    let mut live = Live::default();
    live.connected = true;
    live.dirty = true;
    live.status = if none {
        "Herdr 2 · No tabs"
    } else {
        "Herdr 2 · Shown on the computer"
    }
    .into();
    live.input_epoch = epoch;
    live
}
pub(super) fn publish(
    screens: &[Screen],
    saved: &Saved,
    size: Size,
    generation: u64,
    revision: u64,
    epoch: u64,
    column: Option<ColumnMetrics>,
) -> Live {
    publish_for(screens, saved, size, (generation, revision, epoch), column)
}
/// `publish` for an explicit column measurement. A column too narrow for the
/// panes draws only `saved.active`, over the whole size.
pub(super) fn publish_for(
    screens: &[Screen],
    saved: &Saved,
    size: Size,
    (generation, revision, epoch): (u64, u64, u64),
    column: Option<ColumnMetrics>,
) -> Live {
    // The worker keeps one screen per pane; a caller with fewer screens
    // (a pane not attached yet) composes those, as a flat tab of them.
    let arranged = if screens.len() == saved.ids.len() {
        arrange(size, saved, column)
    } else {
        let mut drawn = saved.clone();
        drawn.ids.truncate(screens.len());
        drawn.tree = None;
        drawn.active = drawn.active.min(screens.len().saturating_sub(1));
        arrange(size, &drawn, column)
    };
    let single = arranged.single;
    let size = arranged.frame;
    let mut frame = FrameData {
        width: size.cols(),
        height: size.rows(),
        cells: vec![blank(); usize::from(size.cols()) * usize::from(size.rows())],
        cursor: None,
        hyperlinks: vec![],
        graphics: vec![],
    };
    // One rect per pane (L8), or the whole frame for the one drawn pane.
    let rects = if single {
        vec![
            PaneRect {
                x: 0,
                y: 0,
                cols: size.cols().max(1),
                rows: size.rows().max(1),
            };
            screens.len()
        ]
    } else {
        arranged.layout.rects.clone()
    };
    if !single {
        for line in tree_lines(&arranged.layout.dividers, saved.active) {
            let at = usize::from(line.y) * usize::from(size.cols()) + usize::from(line.x);
            if let Some(cell) = frame.cells.get_mut(at) {
                cell.symbol = line.symbol.into();
                cell.fg = line.fg;
            }
        }
    }
    for (index, screen) in screens.iter().enumerate() {
        let Some(source) = &screen.frame else {
            continue;
        };
        if single && index != saved.active {
            continue;
        }
        let Some(rect) = rects.get(index) else {
            continue;
        };
        let (x, y) = (rect.x, rect.y);
        // Each terminal numbers its hyperlinks into its own table; the
        // merged frame keeps one table, so this pane's links move past the
        // ones before it (L66). A cell naming no entry links nothing.
        let links = u32::try_from(frame.hyperlinks.len()).unwrap_or(u32::MAX);
        frame.hyperlinks.extend(source.hyperlinks.iter().cloned());
        let relink = |link: Option<u32>| {
            link.filter(|&index| (index as usize) < source.hyperlinks.len())
                .and_then(|index| index.checked_add(links))
        };
        // Clip to the pane's rect: it never leaves the frame (pane_rects).
        for row in 0..source
            .height
            .min(rect.rows)
            .min(size.rows().saturating_sub(y))
        {
            for col in 0..source
                .width
                .min(rect.cols)
                .min(size.cols().saturating_sub(x))
            {
                if let Some(cell) = source
                    .cells
                    .get(usize::from(row) * usize::from(source.width) + usize::from(col))
                {
                    let mut cell = cell.clone();
                    cell.hyperlink = relink(cell.hyperlink);
                    frame.cells
                        [usize::from(y + row) * usize::from(size.cols()) + usize::from(x + col)] =
                        cell;
                }
            }
        }
        // An emulator frame of another width (Herdr 2's first frames after a
        // reconnect are 80 x 24 until the resize) is clipped or padded, so
        // its last drawn column is not its last column and its soft-wrap
        // marks prove nothing: the link reader reads this pane unmarked.
        if source.width != rect.cols {
            for row in 0..rect.rows.min(size.rows().saturating_sub(y)) {
                let at = usize::from(y + row) * usize::from(size.cols()) + usize::from(x);
                if let Some(cell) = frame.cells.get_mut(at) {
                    cell.modifier |= crate::terminal_links::UNMARKED;
                }
            }
        }
        if index == saved.active && !screen.ended {
            frame.cursor = source.cursor.clone().map(|mut cursor| {
                cursor.x += x;
                cursor.y += y;
                cursor
            });
        }
    }
    crate::qa_ax::core::layout(screens.len(), saved.active, saved.vertical, &saved.ids);
    crate::qa_ax::core::tree(|| {
        serde_json::json!({
            "tree": saved.layout().map(|tree| tree.to_json()),
            "zoomed": saved.zoomed,
            "protected": saved.protected,
            "single": single,
            "rects": rects.iter().map(|r| [r.x, r.y, r.cols, r.rows]).collect::<Vec<_>>(),
        })
    });
    let boot = format!("core-{generation}");
    let id = saved
        .ids
        .get(saved.active)
        .filter(|_| !screens[saved.active].ended)
        .map(|id| id.as_str().to_owned());
    let snapshot = ClientShellSnapshot {
        boot_id: boot.clone(),
        revision,
        config_diagnostic: None,
        product_announcement: None,
        update_available: None,
        update_install_command: String::new(),
        server_keybindings_toml: None,
        latest_release_notes_available: false,
        integration_updates_available: false,
        worktree_directory: String::new(),
        release_notes: None,
        focused_workspace_id: Some("herdr-2".into()),
        focused_tab_id: Some("core".into()),
        focused_pane_id: id,
        tab_bar_right: vec![],
        tab_bar_right_separator: String::new(),
        agent_view_label: None,
        agent_order: vec![],
        workspaces: vec![],
        tabs: vec![],
        panes: screens
            .iter()
            .zip(&saved.ids)
            .enumerate()
            .map(|(index, (screen, pane))| ClientShellPane {
                pane_id: pane.as_str().to_owned(),
                workspace_id: "herdr-2".into(),
                tab_id: "core".into(),
                label: screen.title.clone(),
                cwd: None,
                foreground_cwd: None,
                focused: index == saved.active,
                right_click_passthrough: false,
            })
            .collect(),
        agents: vec![],
        commands: vec![],
    };
    let panes = rects
        .iter()
        .zip(&saved.ids)
        .enumerate()
        .filter(|(index, _)| !single || *index == saved.active)
        .map(|(index, (rect, pane_id))| {
            let screen = screens.get(index);
            let rect = SurfaceRect {
                x: rect.x,
                y: rect.y,
                width: rect.cols,
                height: rect.rows,
            };
            PaneSurfacePane {
                pane_id: pane_id.as_str().to_owned(),
                content_revision: revision,
                rect,
                inner_rect: rect,
                // No daemon-drawn bar column: the thumb paints in the pane's
                // last column (`Scrollbar::for_pane`), over its cells.
                scrollbar_rect: None,
                scroll: screen.and_then(|screen| screen.scroll).map(|position| {
                    PaneSurfaceScrollMetrics {
                        offset_from_bottom: position.offset as u64,
                        max_offset_from_bottom: position.history as u64,
                        viewport_rows: u64::from(position.rows),
                    }
                }),
                focused: index == saved.active,
                mouse_reporting: screen.is_some_and(|screen| screen.mouse_reporting),
                sgr_pixel_mouse: false,
                alternate_screen_active: false,
                pixel_width: 0,
                pixel_height: 0,
            }
        })
        .collect();
    let surface = PaneSurfaceFrame {
        boot_id: boot,
        projection_revision: revision,
        surface_revision: revision,
        frame,
        panes,
        splits: vec![],
        popup: None,
        graphics: Default::default(),
    };
    let mut live = Live::default();
    live.pictures = pictures(screens, saved, &rects, single);
    // The session's link, not its panes: a pane whose program ended keeps
    // its final screen and the session stays connected (input to that pane
    // is refused above, through `focused_pane_id`).
    live.connected = screens.iter().any(|s| s.frame.is_some() || s.ended);
    live.input_epoch = epoch;
    live.watching = saved.watched.is_some();
    live.alternate_screen = screens.get(saved.active).is_some_and(|s| s.alternate);
    live.snapshot = Some(Arc::new(snapshot));
    live.surface = Some(Arc::new(surface));
    live.keyboard_report_all = screens
        .get(saved.active)
        .is_some_and(|s| s.keys.every_key || s.keys.releases);
    live.status = format!(
        "Herdr 2 · {} pane(s) · active {} · {}",
        screens.len(),
        saved.active + 1,
        if single && screens.len() > 1 && saved.zoomed {
            "Zoomed"
        } else if single && screens.len() > 1 {
            "One pane"
        } else if saved.tree.as_ref().is_some_and(nested) {
            "Mixed"
        } else if saved.vertical {
            "Stacked"
        } else {
            "Side by side"
        }
    );
    for (what, absent) in [("ended", false), ("not reachable", true)] {
        let panes: Vec<_> = screens
            .iter()
            .enumerate()
            .filter(|(_, s)| s.ended && s.absent == absent)
            .map(|(index, _)| (index + 1).to_string())
            .collect();
        if !panes.is_empty() {
            live.status
                .push_str(&format!(" · {what}: {}", panes.join(", ")));
        }
    }
    live.dirty = true;
    live
}

/// The pictures of the drawn panes, each inside its pane.
fn pictures(
    screens: &[Screen],
    saved: &Saved,
    rects: &[PaneRect],
    single: bool,
) -> Arc<[PlacedReady]> {
    let mut placed = Vec::new();
    for (index, ((screen, rect), id)) in screens.iter().zip(rects).zip(&saved.ids).enumerate() {
        if screen.pictures.is_empty() || (single && index != saved.active) {
            continue;
        }
        let pane_id: Arc<str> = id.as_str().into();
        for item in screen.pictures.iter() {
            // Cells to the pane's edge that its terminal lacks stay blank.
            let (cols, rows) = screen
                .frame
                .as_ref()
                .map_or((0, 0), |frame| (frame.width, frame.height));
            let clip = item.clip.unwrap_or(SurfaceRect {
                x: 0,
                y: 0,
                width: cols,
                height: rows,
            });
            placed.push(PlacedReady {
                pane_id: pane_id.clone(),
                image: item.picture.image.clone(),
                at: [
                    f32::from(rect.x) + item.left,
                    f32::from(rect.y) + item.top,
                    item.width,
                    item.height,
                ],
                source: item.source,
                clip: SurfaceRect {
                    x: rect.x.saturating_add(clip.x),
                    y: rect.y.saturating_add(clip.y),
                    width: clip.width.min(rect.cols.saturating_sub(clip.x)),
                    height: clip.height.min(rect.rows.saturating_sub(clip.y)),
                },
                z: item.z,
            });
        }
    }
    placed.into()
}

/// Whether a tree has a split inside a split.
fn nested(tree: &Node) -> bool {
    match tree {
        Node::Split { children, .. } => children
            .iter()
            .any(|child| matches!(child.node, Node::Split { .. })),
        Node::Terminal { .. } => false,
    }
}

#[cfg(test)]
#[path = "screen_tests.rs"]
mod tests;

/// Test-only record of what the worker was told to send each terminal,
/// keyed by the whole size so a test finds its own entries. It records inside
/// `pane_sizes`, which both `pane_size` and the hidden-size worker patch use.
#[cfg(test)]
pub(super) mod probe {
    use sheprd_backend::Size;
    use std::sync::{Mutex, PoisonError};

    type Call = (Size, usize, usize, Vec<Option<Size>>);
    static CALLS: Mutex<Vec<Call>> = Mutex::new(Vec::new());

    pub(super) fn record(whole: Size, count: usize, active: usize, sizes: &[Option<Size>]) {
        CALLS.lock().unwrap_or_else(PoisonError::into_inner).push((
            whole,
            count,
            active,
            sizes.to_vec(),
        ));
    }

    /// Every `pane_sizes` call for `whole` and `count`: the active pane and
    /// what each terminal is sent (`None` keeps its size), oldest first.
    pub(crate) fn calls_for(whole: Size, count: usize) -> Vec<(usize, Vec<Option<Size>>)> {
        CALLS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|(w, c, _, _)| *w == whole && *c == count)
            .map(|(_, _, active, sizes)| (*active, sizes.clone()))
            .collect()
    }

    /// The size the drawn pane was sent in each call.
    pub(crate) fn sent_for(whole: Size, count: usize) -> Vec<Size> {
        calls_for(whole, count)
            .into_iter()
            .filter_map(|(_, sizes)| sizes.into_iter().flatten().next())
            .collect()
    }
}
