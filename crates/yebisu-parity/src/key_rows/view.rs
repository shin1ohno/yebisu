//! What each surface draws, in the shape of the app's keyboard bar model.

use super::{
    Mods,
    catalog::{self, Action},
    config::{Entry, KeyRows, Surface, Zone},
};
use std::borrow::Cow;
use unicode_segmentation::UnicodeSegmentation as _;
use unicode_width::UnicodeWidthStr as _;

/// The ⋯ button's item id; a press of it opens the menu and sends no key.
pub const MORE_ID: u32 = u32::MAX;
/// The item id of `Edit keys…`, which the app adds to the ⋯ menu.
pub const EDIT_ID: u32 = u32::MAX - 1;

/// The shortcuts bar's keys up to here are its leading group.
const BAR_LEADING_KEYS: usize = 4;

// The compact row's widths in points (crates/yebisu key_band/mod.rs).
const SQUARE_KEY: f32 = 44.0;
const ARROW_KEY: f32 = 48.0;
const WIDE_KEY: f32 = 52.0;
/// The cells that fit in `WIDE_KEY`, and the room for each one more.
const WIDE_KEY_CELLS: usize = 6;
const CELL: f32 = 12.0;

/// One key to draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Button {
    /// The item id that `press` takes.
    pub id: u32,
    /// What QA identifiers end in, such as `ctrl` or `custom-1000`.
    pub name: Cow<'static, str>,
    /// The label; empty on Hide, which draws its symbol everywhere.
    pub label: Cow<'static, str>,
    /// The SF Symbol for the shortcuts bar; `None` shows the label.
    pub symbol: Option<&'static str>,
    /// What VoiceOver says, and the key's title in the ⋯ menu.
    pub accessibility_label: Cow<'static, str>,
    /// What a press does.
    pub action: Action,
    /// Whether the latch is drawn on the key.
    pub selected: bool,
}

impl Button {
    /// The key's width on the compact row, in points.
    pub fn width(&self) -> f32 {
        if matches!(self.action, Action::Key("left" | "up" | "down" | "right")) {
            return ARROW_KEY;
        }
        if self.label.graphemes(true).count() == 1 {
            return SQUARE_KEY;
        }
        let more = self.label.width().saturating_sub(WIDE_KEY_CELLS);
        WIDE_KEY + CELL * more as f32
    }
}

/// One item of a surface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// A key.
    Key(Button),
    /// The flick arrow key: up, down, left and right.
    Arrows(Box<[Button; 4]>),
    /// The ⋯ button; `SurfaceView::menu` has its entries.
    More,
}

/// What one surface draws. No group is empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SurfaceView {
    /// The shortcuts bar's leading group, or a row's groups from the left.
    pub leading: Vec<Vec<Item>>,
    /// The shortcuts bar's trailing groups.
    pub trailing: Vec<Vec<Item>>,
    /// The ⋯ menu's entries, also when the surface has no ⋯ button.
    pub menu: Vec<Button>,
}

impl SurfaceView {
    /// Every item of every group, in order.
    pub fn items(&self) -> impl Iterator<Item = &Item> {
        self.leading.iter().chain(&self.trailing).flatten()
    }
}

/// What `surface` draws, with `latch` drawn on its keys.
pub fn view(rows: &KeyRows, surface: Surface, latch: Mods) -> SurfaceView {
    let items = |zone| -> Vec<Item> {
        let entries = rows.entries(surface, zone).into_iter();
        entries
            .filter_map(|entry| item(rows, entry, latch))
            .collect()
    };
    let mut keys = items(Zone::Keys);
    let (leading, trailing, menu) = match surface {
        Surface::Compact => (vec![keys, items(Zone::Menu)], Vec::new(), Vec::new()),
        Surface::Row => (vec![keys], Vec::new(), items(Zone::Menu)),
        Surface::Bar => {
            let rest = keys.split_off(keys.len().min(BAR_LEADING_KEYS));
            let trailing = rest.into_iter().map(|item| vec![item]).collect();
            (vec![keys], trailing, items(Zone::Menu))
        }
    };
    SurfaceView {
        leading: leading
            .into_iter()
            .filter(|group: &Vec<Item>| !group.is_empty())
            .collect(),
        trailing,
        menu: menu
            .into_iter()
            .filter_map(|item| match item {
                Item::Key(button) => Some(button),
                Item::Arrows(_) | Item::More => None,
            })
            .collect(),
    }
}

impl KeyRows {
    /// The face of one key; `None` for the arrow key, ⋯ and a key that is gone.
    pub fn button(&self, entry: Entry, latch: Mods) -> Option<Button> {
        match entry {
            Entry::Builtin(id) => built_in(id, latch),
            Entry::Custom(id) => self.custom(id).map(|key| Button {
                id,
                name: format!("custom-{id}").into(),
                label: key.label().to_owned().into(),
                symbol: None,
                accessibility_label: key.name().to_owned().into(),
                action: Action::Custom(id),
                selected: false,
            }),
            Entry::Arrows | Entry::More => None,
        }
    }
}

fn built_in(id: u32, latch: Mods) -> Option<Button> {
    let key = catalog::by_id(id)?;
    Some(Button {
        id,
        name: key.name.into(),
        label: key.label.into(),
        symbol: key.symbol,
        accessibility_label: key.accessibility_label.into(),
        action: key.action,
        selected: match key.action {
            Action::Control => latch.ctrl,
            Action::Alt => latch.alt,
            Action::Shift => latch.shift,
            Action::Command => latch.cmd,
            _ => false,
        },
    })
}

fn item(rows: &KeyRows, entry: Entry, latch: Mods) -> Option<Item> {
    match entry {
        Entry::Builtin(_) | Entry::Custom(_) => rows.button(entry, latch).map(Item::Key),
        Entry::Arrows => {
            let arrow = |index| built_in(catalog::id(index), latch);
            let [up, down, left, right] = catalog::ARROWS.map(arrow);
            Some(Item::Arrows(Box::new([up?, down?, left?, right?])))
        }
        Entry::More => Some(Item::More),
    }
}
