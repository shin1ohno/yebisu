//! The cells a Herdr 1 daemon sends: its panes with borders and scrollbar
//! gutters on one frame, as a full surface or as the rows that changed.
use super::tree::Node;
use crate::device_check::practice::pane::Pane;
use sheprd_client::protocol::{
    CellData, ClientShellPopupSurface, ClientSurfaceSize, FrameData, PaneSurfaceFrame,
    PaneSurfacePane, PaneSurfacePatch, PaneSurfacePatchRow, PaneSurfaceScrollMetrics,
    ServerMessage, SurfaceGraphicsScene, SurfaceRect,
};
use std::collections::BTreeMap;

const BORDER: u32 = 0x0100_0008;

/// Everything one viewer sees. The second cell of a wide character is empty
/// with `skip` set; the wire has two other spellings for it (`wire`).
#[derive(Clone, PartialEq)]
pub(super) struct Picture {
    cells: Vec<CellData>,
    size: ClientSurfaceSize,
    cursor: Option<sheprd_client::protocol::CursorState>,
    links: Vec<String>,
    panes: Vec<PaneSurfacePane>,
    popup: Option<Box<ClientShellPopupSurface>>,
}

/// The areas of the panes that show, borders included.
pub(super) fn areas<'a>(
    root: &'a Node,
    focused: &'a str,
    zoomed: bool,
    size: ClientSurfaceSize,
) -> Vec<(&'a str, SurfaceRect)> {
    let whole = SurfaceRect {
        x: 0,
        y: 0,
        width: size.cols,
        height: size.rows,
    };
    if zoomed {
        vec![(focused, whole)]
    } else {
        root.areas(whole)
    }
}

/// The program's cells within a pane's area: Herdr 1's defaults put a border
/// around every pane of a split, and keep the last column of a pane on the
/// primary screen for the scrollbar.
pub(super) fn inner(area: SurfaceRect, split: bool, alternate: bool) -> SurfaceRect {
    let border = u16::from(split && area.width > 3 && area.height > 2);
    let gutter = u16::from(!alternate && area.width > 2 + 2 * border);
    SurfaceRect {
        x: area.x + border,
        y: area.y + border,
        width: area.width - 2 * border - gutter,
        height: area.height - 2 * border,
    }
}

/// The popup's cells: three fifths of the surface, as far as it has room.
pub(super) fn popup_size(size: ClientSurfaceSize) -> ClientSurfaceSize {
    let part = |all: u16, least: u16| (u32::from(all) * 3 / 5).max(u32::from(least)) as u16;
    ClientSurfaceSize {
        cols: part(size.cols, 24).min(size.cols),
        rows: part(size.rows, 5).min(size.rows),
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

impl Picture {
    pub(super) fn new(
        areas: &[(&str, SurfaceRect)],
        focused: Option<&str>,
        panes: &BTreeMap<String, Pane>,
        popup: Option<(&str, &Pane)>,
        size: ClientSurfaceSize,
    ) -> Self {
        let mut picture = Self {
            cells: vec![blank(); usize::from(size.cols) * usize::from(size.rows)],
            size,
            cursor: None,
            links: Vec::new(),
            panes: Vec::new(),
            popup: None,
        };
        for (id, area) in areas {
            let Some(pane) = panes.get(*id) else {
                continue;
            };
            let front = focused == Some(*id);
            picture.pane(id, pane, *area, areas.len() > 1, front);
        }
        if let Some((id, pane)) = popup {
            // The popup owns the cursor while it shows.
            picture.cursor = None;
            let mut links = Vec::new();
            let cells = pane.screen.cells(&mut links);
            picture.popup = Some(Box::new(ClientShellPopupSurface {
                terminal_id: id.to_owned(),
                title: "練習用のポップアップ".to_owned(),
                width: None,
                height: None,
                frame: FrameData {
                    cells: cells.into_iter().map(|cell| wire(cell, " ")).collect(),
                    width: pane.screen.cols(),
                    height: pane.screen.rows(),
                    cursor: pane.screen.cursor(),
                    hyperlinks: links,
                    graphics: Vec::new(),
                },
                mouse_reporting: pane.screen.mouse(),
                sgr_pixel_mouse: false,
                pixel_width: 0,
                pixel_height: 0,
            }));
        }
        picture
    }

    fn put(&mut self, x: u16, y: u16, cell: CellData) {
        let index = usize::from(y) * usize::from(self.size.cols) + usize::from(x);
        if let Some(place) = self.cells.get_mut(index) {
            *place = cell;
        }
    }

    fn pane(&mut self, id: &str, pane: &Pane, area: SurfaceRect, split: bool, focused: bool) {
        let screen = &pane.screen;
        let inside = inner(area, split, screen.alternate());
        let own = usize::from(screen.cols());
        let cells = screen.cells(&mut self.links);
        for (y, row) in (0..inside.height).zip(cells.chunks(own)) {
            for (x, cell) in (0..inside.width).zip(row) {
                self.put(inside.x + x, inside.y + y, cell.clone());
            }
        }
        if inside.x > area.x {
            self.border(area);
        }
        if focused {
            self.cursor = screen.cursor().filter(|cursor| {
                // Another viewer's size can hold for a moment.
                cursor.x < inside.width && cursor.y < inside.height
            });
            if let Some(cursor) = &mut self.cursor {
                cursor.x += inside.x;
                cursor.y += inside.y;
            }
        }
        let primary = !screen.alternate();
        let count = |lines: usize| lines as u64;
        self.panes.push(PaneSurfacePane {
            pane_id: id.to_owned(),
            content_revision: screen.content(),
            rect: area,
            inner_rect: inside,
            scrollbar_rect: (primary && screen.history() > 0).then_some(SurfaceRect {
                x: inside.x + inside.width,
                width: 1,
                ..inside
            }),
            scroll: primary.then_some(PaneSurfaceScrollMetrics {
                offset_from_bottom: count(screen.offset()),
                max_offset_from_bottom: count(screen.history()),
                viewport_rows: u64::from(inside.height),
            }),
            focused,
            mouse_reporting: screen.mouse(),
            sgr_pixel_mouse: false,
            alternate_screen_active: !primary,
            pixel_width: 0,
            pixel_height: 0,
        });
    }

    fn border(&mut self, area: SurfaceRect) {
        let (right, bottom) = (area.x + area.width - 1, area.y + area.height - 1);
        let line = |symbol: &str| CellData {
            symbol: symbol.into(),
            fg: BORDER,
            ..blank()
        };
        for x in area.x..=right {
            self.put(x, area.y, line("─"));
            self.put(x, bottom, line("─"));
        }
        for y in area.y..=bottom {
            self.put(area.x, y, line("│"));
            self.put(right, y, line("│"));
        }
        for (x, y, corner) in [
            (area.x, area.y, "┌"),
            (right, area.y, "┐"),
            (area.x, bottom, "└"),
            (right, bottom, "┘"),
        ] {
            self.put(x, y, line(corner));
        }
    }

    fn full(&self, (boot, projection, surface): (&str, u64, u64)) -> ServerMessage {
        ServerMessage::PaneSurface(PaneSurfaceFrame {
            boot_id: boot.to_owned(),
            projection_revision: projection,
            surface_revision: surface,
            frame: FrameData {
                // Full frames spell the second cell as a blank.
                cells: (self.cells.iter().cloned())
                    .map(|cell| wire(cell, " "))
                    .collect(),
                width: self.size.cols,
                height: self.size.rows,
                cursor: self.cursor.clone(),
                hyperlinks: self.links.clone(),
                graphics: Vec::new(),
            },
            panes: self.panes.clone(),
            splits: Vec::new(),
            popup: self.popup.clone(),
            graphics: SurfaceGraphicsScene::default(),
        })
    }

    /// The rows that differ from `old`, when a patch can say it all.
    fn rows_since(&self, old: &Self) -> Option<Vec<PaneSurfacePatchRow>> {
        let places = |picture: &Self| -> Vec<_> {
            let panes = picture.panes.iter();
            panes
                .map(|pane| (pane.pane_id.clone(), pane.rect, pane.inner_rect))
                .collect()
        };
        if self.size != old.size
            || self.links != old.links
            || self.popup.is_some()
            || old.popup.is_some()
            || places(self) != places(old)
        {
            return None;
        }
        let width = usize::from(self.size.cols).max(1);
        let pairs = self.cells.chunks(width).zip(old.cells.chunks(width));
        Some(
            (0..)
                .zip(pairs)
                .filter_map(|(y, (new, old))| {
                    let differs = |(new, old): (&CellData, &CellData)| new != old;
                    let mut first = new.iter().zip(old).position(differs)?;
                    let last = width - 1 - new.iter().zip(old).rev().position(differs)?;
                    // A wide character is sent whole.
                    if new[first].skip {
                        first -= 1;
                    }
                    let end = last + 1 + usize::from(new.get(last + 1).is_some_and(|c| c.skip));
                    Some(PaneSurfacePatchRow {
                        x: u16::try_from(first).unwrap_or(0),
                        y,
                        // Patches spell the second cell as an empty one.
                        cells: (new[first..end].iter().cloned())
                            .map(|cell| wire(cell, ""))
                            .collect(),
                    })
                })
                .collect(),
        )
    }
}

/// The daemon has no `skip`: a wide character's second cell is `second`.
fn wire(cell: CellData, second: &str) -> CellData {
    if !cell.skip {
        return cell;
    }
    CellData {
        symbol: second.into(),
        skip: false,
        ..cell
    }
}

/// What one viewer has been sent.
#[derive(Default)]
pub(super) struct Sent {
    last: Option<(u64, u64, Picture)>,
}

impl Sent {
    /// The message that brings the viewer to `picture`, or `None` when it
    /// shows that already.
    pub(super) fn message(
        &mut self,
        boot: &str,
        projection: u64,
        picture: Picture,
    ) -> Option<ServerMessage> {
        let (base, rows) = match &self.last {
            Some((shown, _, last)) if *shown == projection && *last == picture => return None,
            Some((shown, base, last)) => {
                let same = *shown == projection;
                (*base, same.then(|| picture.rows_since(last)).flatten())
            }
            None => (0, None),
        };
        let revision = base + 1;
        let message = match rows {
            Some(rows) => ServerMessage::PaneSurfacePatch(PaneSurfacePatch {
                boot_id: boot.to_owned(),
                projection_revision: projection,
                base_surface_revision: base,
                surface_revision: revision,
                rows,
                panes: picture.panes.clone(),
                cursor: picture.cursor.clone(),
            }),
            None => picture.full((boot, projection, revision)),
        };
        self.last = Some((projection, revision, picture));
        Some(message)
    }
}
