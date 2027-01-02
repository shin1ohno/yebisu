//! Where the terminal keys show over the software keyboard (#276 layout D,
//! owner 2026-11-29), through herdr-uikit: normally a full-width row of
//! equal-width keys in the text input's `inputAccessoryView`
//! (`set_keyboard_accessory`), which UIKit puts above a docked or split
//! keyboard and at the screen's bottom below a floating one. A docked
//! keyboard in a window shorter than 800 pt (an iPad mini in landscape) gets
//! the keyboard's own shortcuts bar narrowed to seven items instead
//! (`set_keyboard_bar`), because the row's 48 pt would leave the terminal
//! under its 206 pt minimum there with Japanese input (#265). A hardware
//! keyboard alone shows neither (#229).

use super::keys;
use gpui::Modifiers;
use std::borrow::Cow;
use yebisu_parity::key_rows::{self, KeyRows};
pub(crate) use yebisu_parity::key_rows::{Button, Item};

/// The last entry of the … menu, which opens Settings › Key bar.
pub(crate) const EDIT_KEYS: &str = "Edit keys…";

/// Where the software keyboard is: herdr-uikit's `KeyboardPlacement`, as
/// a host type the tests can set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Placement {
    #[default]
    Hidden,
    Docked,
    Undocked,
    Floating,
}

/// Whether the terminal keys show now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Surface {
    /// No software keyboard, a hardware one, or a native field owns the
    /// keyboard: no keys anywhere, and a latch is spent.
    None,
    /// On the keyboard: its accessory row or its shortcuts bar (`Layout`).
    Bar,
}

/// The surface for a keyboard at `placement` whose bottom inset says a
/// software keyboard is `docked` (`fit::software_keyboard_docked`), with a
/// `hardware` keyboard attached or a `native_field` owning the keyboard.
pub(crate) fn surface(
    placement: Placement,
    docked: bool,
    hardware: bool,
    native_field: bool,
) -> Surface {
    if hardware || native_field {
        return Surface::None;
    }
    match placement {
        Placement::Docked | Placement::Undocked | Placement::Floating => Surface::Bar,
        // The inset can be up before the first frame notification is read.
        Placement::Hidden if docked => Surface::Bar,
        Placement::Hidden => Surface::None,
    }
}

/// Which UIKit surface holds the keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layout {
    /// The accessory row: every key but the menu's, one tap each.
    Row,
    /// The shortcuts bar narrowed to seven items, the symbols in its menu.
    Bar,
}

/// A window shorter than this many points gets the narrowed bar over a
/// docked keyboard: an iPad mini (A20 Pro) in landscape is 756 pt tall, the
/// A17 Pro 744 pt; an 11-inch iPad in landscape is 834 pt.
pub(crate) const BAR_WINDOW_MAX_HEIGHT: f32 = 800.0;

/// The layout for a keyboard at `placement` whose inset says a software
/// keyboard is `docked`, in a window `height` points tall; `None` for a
/// `hardware` keyboard alone. A docked keyboard in a short window gets the
/// bar; every other keyboard the row. A `Docked` placement decides alone:
/// its inset animates up from zero with the keyboard, and the row chosen
/// for that moment would be installed and taken away during the keyboard's
/// animation, after which the bar took no touches (Simulator runs r04, r09,
/// r12). herdr-uikit reports the accessory row alone at the screen's bottom
/// (a floating keyboard's frame) as not `Docked`. While no keyboard shows,
/// the inset decides, else the last layout stays (`previous`; the bar in a
/// short window before any), so a keyboard rising where it was finds its
/// keys already in place. The keyboard's language never changes the layout,
/// so the keys do not move while typing.
pub(crate) fn layout(
    placement: Placement,
    docked: bool,
    height: f32,
    previous: Option<Layout>,
    hardware: bool,
) -> Option<Layout> {
    if hardware {
        return None;
    }
    if height >= BAR_WINDOW_MAX_HEIGHT {
        return Some(Layout::Row);
    }
    Some(match placement {
        Placement::Docked => Layout::Bar,
        Placement::Hidden if docked => Layout::Bar,
        Placement::Hidden => previous.unwrap_or(Layout::Bar),
        Placement::Undocked | Placement::Floating => Layout::Row,
    })
}

/// How long a switch from the bar to the row waits for the placement that
/// asks for it to stay. Turning an iPad mini with the keyboard up passes a
/// moment of `Floating` (Simulator run r15); a row shown then and taken
/// away again left the shortcuts bar empty. A switch to the bar, or with no
/// bar shown, is at once, so a docked keyboard in a short window never shows
/// the row and leaves the terminal under its minimum.
pub(crate) const ROW_SETTLE: std::time::Duration = std::time::Duration::from_millis(400);

/// The layout to show now when the last frame showed `shown` and this one
/// asks for `wanted`, first asked for at `since`; and when a switch from
/// the bar to the row is waiting, since when. That switch waits
/// `ROW_SETTLE`; every other one is at once.
pub(crate) fn settle(
    shown: Option<Layout>,
    wanted: Option<Layout>,
    since: Option<std::time::Instant>,
    now: std::time::Instant,
) -> (Option<Layout>, Option<std::time::Instant>) {
    if shown != Some(Layout::Bar) || wanted != Some(Layout::Row) {
        return (wanted, None);
    }
    let since = since.unwrap_or(now);
    if now.saturating_duration_since(since) >= ROW_SETTLE {
        (wanted, None)
    } else {
        (shown, Some(since))
    }
}

/// The keys in herdr-uikit's shape: the accessory row's items or the bar's
/// groups, the other empty; both empty when no keys must show.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Model {
    pub(crate) layout: Option<Layout>,
    pub(crate) row: Vec<Item>,
    pub(crate) leading: Vec<Vec<Item>>,
    pub(crate) trailing: Vec<Vec<Item>>,
    /// The … menu's entries.
    pub(crate) menu: Vec<Button>,
}

impl Model {
    /// Every item of the row and the bar, in order.
    pub(crate) fn items(&self) -> impl Iterator<Item = &Item> {
        self.row
            .iter()
            .chain(self.leading.iter().chain(&self.trailing).flatten())
    }

    /// The keys drawn selected (latched), in order; only built-in keys latch.
    pub(crate) fn selected(&self) -> Vec<&'static str> {
        self.items()
            .filter_map(|item| match item {
                Item::Key(Button {
                    name: Cow::Borrowed(name),
                    selected: true,
                    ..
                }) => Some(*name),
                _ => None,
            })
            .collect()
    }

    /// How many keys the … menu has; none without its button (qa.state).
    #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
    pub(crate) fn menu_keys(&self) -> usize {
        if self.items().any(|item| *item == Item::More) {
            self.menu.len()
        } else {
            0
        }
    }

    /// Whether the … button is drawn selected: a latch is on that only its
    /// menu has, so nothing else shows that the next key is a chord.
    pub(crate) fn more_selected(&self) -> bool {
        self.menu.iter().any(|button| button.selected)
    }

    /// The … menu as UIKit shows it: the person's keys, then Edit keys….
    pub(crate) fn menu_entries(&self) -> Vec<MenuEntry> {
        self.menu
            .iter()
            .map(|button| MenuEntry {
                id: button.id,
                title: button.accessibility_label.to_string(),
                symbol: button.symbol,
                identifier: bar_id(&button.name),
            })
            .chain([MenuEntry {
                id: key_rows::EDIT_ID,
                title: EDIT_KEYS.into(),
                symbol: Some("slider.horizontal.3"),
                identifier: bar_id("edit"),
            }])
            .collect()
    }
}

/// One entry of the … menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MenuEntry {
    pub(crate) id: u32,
    pub(crate) title: String,
    pub(crate) symbol: Option<&'static str>,
    pub(crate) identifier: String,
}

/// The row's and the bar's QA identifier of the key `name`.
pub(crate) fn bar_id(name: &str) -> String {
    format!("key-bar-{name}")
}

/// The keys of `rows` for `layout` (none for `None`), with `latch` drawn
/// selected.
pub(crate) fn model(rows: &KeyRows, layout: Option<Layout>, latch: Modifiers) -> Model {
    let Some(layout) = layout else {
        return Model::default();
    };
    let surface = match layout {
        Layout::Row => key_rows::Surface::Row,
        Layout::Bar => key_rows::Surface::Bar,
    };
    let view = key_rows::view(rows, surface, keys::mods(latch));
    let model = Model {
        layout: Some(layout),
        menu: view.menu,
        ..Model::default()
    };
    match layout {
        Layout::Row => Model {
            row: view.leading.into_iter().flatten().collect(),
            ..model
        },
        Layout::Bar => Model {
            leading: view.leading,
            trailing: view.trailing,
            ..model
        },
    }
}

#[cfg(target_os = "ios")]
mod uikit {
    use super::{Button, Item, Model, bar_id};
    use herdr_uikit::{
        KeyboardAccessory, KeyboardArrows, KeyboardBar, KeyboardBarItem, KeyboardBarMenuEntry,
    };
    use yebisu_parity::key_rows::{
        MORE_ID,
        catalog::{ARROWS_LABEL, ARROWS_NAME, MORE_LABEL, MORE_NAME, MORE_SYMBOL, MORE_TITLE},
    };

    /// Which surface an item is for: the row shows words, the bar symbols.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum On {
        Row,
        Bar,
    }

    fn key(button: &Button, on: On) -> KeyboardBarItem {
        let symbol = match on {
            // A key without a label (Hide) shows its symbol on the row too.
            On::Row if !button.label.is_empty() => None,
            _ => button.symbol.map(Into::into),
        };
        KeyboardBarItem {
            id: button.id,
            title: button.label.to_string(),
            symbol,
            accessibility_label: button.accessibility_label.to_string(),
            identifier: bar_id(&button.name),
            selected: button.selected,
            menu: Vec::new(),
            arrows: None,
        }
    }

    fn item(item: &Item, model: &Model, on: On) -> KeyboardBarItem {
        match item {
            Item::Key(button) => key(button, on),
            Item::Arrows(arrows) => {
                let [up, down, left, right] = arrows.as_ref();
                KeyboardBarItem {
                    id: up.id,
                    title: String::new(),
                    symbol: None,
                    accessibility_label: ARROWS_LABEL.into(),
                    identifier: bar_id(ARROWS_NAME),
                    selected: false,
                    menu: Vec::new(),
                    arrows: Some(KeyboardArrows {
                        up: up.id,
                        down: down.id,
                        left: left.id,
                        right: right.id,
                    }),
                }
            }
            Item::More => KeyboardBarItem {
                id: MORE_ID,
                title: MORE_TITLE.into(),
                symbol: (on == On::Bar).then(|| MORE_SYMBOL.into()),
                accessibility_label: MORE_LABEL.into(),
                identifier: bar_id(MORE_NAME),
                selected: model.more_selected(),
                menu: model
                    .menu_entries()
                    .into_iter()
                    .map(|entry| KeyboardBarMenuEntry {
                        id: entry.id,
                        title: entry.title,
                        symbol: entry.symbol.map(Into::into),
                        identifier: entry.identifier,
                    })
                    .collect(),
                arrows: None,
            },
        }
    }

    pub(crate) fn bar(model: &Model) -> KeyboardBar {
        let groups = |groups: &[Vec<Item>]| -> Vec<Vec<KeyboardBarItem>> {
            groups
                .iter()
                .map(|group| group.iter().map(|it| item(it, model, On::Bar)).collect())
                .collect()
        };
        KeyboardBar {
            leading: groups(&model.leading),
            trailing: groups(&model.trailing),
        }
    }

    pub(crate) fn row(model: &Model) -> KeyboardAccessory {
        KeyboardAccessory {
            items: model
                .row
                .iter()
                .map(|it| item(it, model, On::Row))
                .collect(),
        }
    }
}

#[cfg(target_os = "ios")]
pub(crate) use uikit::{bar as uikit_bar, row as uikit_row};
