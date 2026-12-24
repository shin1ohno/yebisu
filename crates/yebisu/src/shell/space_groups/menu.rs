//! The menus that make and change groups (#1136). A space row's long-press
//! menu gets one item: "New group…" while the host has none, else "Move to
//! group…", which opens the list of groups. A group's own menu names it or
//! takes it apart. A new group opens the rename field over its row.
use super::{CHANGED, SpaceGroups, identity, identity::Member};
use crate::{
    Error, Result,
    app::Smoke,
    shell::{
        host_menus::menu_name,
        menu_hover::MenuHover as _,
        sidebar::long_press::PressedRow,
        sidebar_list::ListSpace,
        style::{color, metric, radius},
    },
};
use gpui::{AnyElement, Context, Pixels, Point, anchored, deferred, div, prelude::*, px, rgb};

/// Items shown before the list of groups scrolls.
const VISIBLE_ITEMS: f32 = 8.5;

#[derive(Clone, Debug)]
pub(super) enum GroupMenu {
    /// Where the space of a drawn row goes.
    Move {
        space: Box<ListSpace>,
        at: Point<Pixels>,
    },
    /// A group row's own menu.
    Group {
        host: String,
        id: u64,
        at: Point<Pixels>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Item {
    Into(u64),
    New,
    Leave,
    Rename,
    Ungroup,
}

impl SpaceGroups {
    /// A long press on `row`, as it was last drawn. A space id both of the
    /// host's Herdrs use names no single row.
    pub(in crate::shell) fn press(&mut self, row: &PressedRow) {
        self.close_menu();
        let PressedRow::Space { host, id, .. } = row else {
            return;
        };
        let mut rows = self
            .drawn
            .iter()
            .filter(|space| space.host == *host && space.entry.id == *id);
        self.pressed = match (rows.next(), rows.next()) {
            (Some(space), None) => Some(space.clone()),
            _ => None,
        };
    }

    /// The groups the list shows for `host`, in order.
    fn shown(&self, host: &str) -> Vec<(u64, String)> {
        let book = self.book.borrow();
        book.groups(host)
            .iter()
            .filter(|group| {
                let mut members = group.members.iter();
                members.any(|m| {
                    self.drawn
                        .iter()
                        .any(|row| row.host == host && m.is_row(row))
                })
            })
            .map(|group| (group.id, group.name.clone()))
            .collect()
    }

    /// The items of the open menu, each with its label.
    pub(super) fn items(&self) -> Vec<(Item, String)> {
        match &self.menu {
            None => Vec::new(),
            Some(GroupMenu::Group { .. }) => vec![
                (Item::Rename, "Rename…".into()),
                (Item::Ungroup, "Ungroup".into()),
            ],
            Some(GroupMenu::Move { space, .. }) => {
                let own = self.book.borrow().group_of(space);
                let mut items = self
                    .shown(&space.host)
                    .into_iter()
                    .filter(|(id, _)| own != Some(*id))
                    .map(|(id, name)| (Item::Into(id), menu_name(&name)))
                    .collect::<Vec<_>>();
                items.push((Item::New, "New group…".into()));
                if own.is_some() {
                    items.push((Item::Leave, "Remove from group".into()));
                }
                items
            }
        }
    }
}

fn item(id: String, label: String) -> gpui::Stateful<gpui::Div> {
    let selector = id.clone();
    div()
        .id(gpui::ElementId::Name(id.into()))
        .debug_selector(move || selector.clone())
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .flex()
        .flex_none()
        .items_center()
        .h(px(metric::TOUCH))
        .px(px(metric::INSET))
        .menu_hover(true)
        .child(label)
}

impl Smoke {
    pub(super) fn open_group_menu(&mut self, menu: GroupMenu) {
        self.shell.sidebar.dismiss_menus();
        self.shell.sidebar.groups.menu = Some(menu);
    }

    /// The group item of a space row's open long-press menu.
    pub(in crate::shell) fn space_group_item(
        &self,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let groups = &self.shell.sidebar.groups;
        let space = groups.pressed.clone().filter(|_| groups.store.editable())?;
        let first = groups.shown(&space.host).is_empty();
        let label = if first {
            "New group…"
        } else {
            "Move to group…"
        };
        let row = item("sidebar-long-press-group".into(), label.into());
        Some(
            row.on_click(cx.listener(move |this, _, _, cx| {
                let space = Box::new(space.clone());
                this.open_group_menu(GroupMenu::Move { space, at });
                if first {
                    this.pick_group_item(Item::New, cx);
                }
                cx.notify();
            }))
            .into_any_element(),
        )
    }

    /// Runs `item` of the open menu and closes it; a refusal goes to the
    /// status bar.
    pub(super) fn pick_group_item(&mut self, item: Item, cx: &mut Context<Self>) {
        if let Err(error) = self.run_group_item(item) {
            self.terminal.live.status = match error {
                Error::NativeMenu(reason) => reason.into(),
                error => error.to_string(),
            };
        }
        self.flush_space_groups(cx);
    }

    fn run_group_item(&mut self, item: Item) -> Result<()> {
        let groups = &mut self.shell.sidebar.groups;
        let menu = groups.menu.take().ok_or(Error::NativeMenu(CHANGED))?;
        if !groups.store.editable() {
            return Err(Error::NativeMenu("Space groups are unavailable"));
        }
        let space = match (menu, item) {
            (GroupMenu::Group { host, id, .. }, Item::Rename) => {
                self.begin_group_rename(&host, id);
                return Ok(());
            }
            (GroupMenu::Group { id, .. }, Item::Ungroup) => {
                groups.book.get_mut().dissolve(id);
                return Ok(());
            }
            (GroupMenu::Move { space, .. }, _) => space,
            _ => return Err(Error::NativeMenu(CHANGED)),
        };
        let member = self.grouped_member(&space)?;
        let book = self.shell.sidebar.groups.book.get_mut();
        match item {
            Item::Into(id) => book.move_to(&space.host, id, member),
            Item::Leave => {
                book.remove(&space.host, &member);
                Ok(())
            }
            Item::New => match book.create(&space.host, member) {
                Ok(id) => {
                    self.begin_group_rename(&space.host, id);
                    Ok(())
                }
                Err(reason) => Err(reason),
            },
            Item::Rename | Item::Ungroup => Err(CHANGED),
        }
        .map_err(Error::NativeMenu)
    }

    /// The space of a drawn row, checked against its connection now: another
    /// connection or boot, or a closed space, is refused, so a used-again id
    /// never moves another space.
    fn grouped_member(&mut self, row: &ListSpace) -> Result<Member> {
        let view = self
            .terminal_for(&row.host, row.kind)
            .filter(|view| view.link.generation == row.generation)
            .ok_or(Error::NativeMenu(CHANGED))?;
        let spaces = identity::spaces(view);
        let whole = view.live.connected && view.core.as_ref().is_some_and(|core| core.discovered());
        let member = spaces
            .iter()
            .find(|space| space.is_row(row))
            .cloned()
            .ok_or(Error::NativeMenu(CHANGED))?;
        if whole {
            let book = self.shell.sidebar.groups.book.get_mut();
            book.drop_ended_sessions(&row.host, &spaces);
        }
        Ok(member)
    }

    pub(in crate::shell) fn render_group_menu(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let groups = &self.shell.sidebar.groups;
        let at = match groups.menu.as_ref()? {
            GroupMenu::Move { at, .. } | GroupMenu::Group { at, .. } => *at,
        };
        let mut list = div()
            .id("sidebar-group-menu")
            .w(px(metric::MENU_WIDTH))
            .max_h(px(metric::TOUCH * VISIBLE_ITEMS))
            .overflow_y_scroll()
            .py_1()
            .flex()
            .flex_col()
            .rounded(px(radius::EDIT_BAR))
            .bg(rgb(color::RAISED))
            .text_color(rgb(color::TEXT))
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.shell.sidebar.groups.close_menu();
                cx.notify();
            }));
        for (index, (pick, label)) in groups.items().into_iter().enumerate() {
            list = list.child(item(format!("sidebar-group-menu-{index}"), label).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.pick_group_item(pick, cx);
                    cx.notify();
                }),
            ));
        }
        Some(
            deferred(anchored().position(at).snap_to_window().child(list))
                .with_priority(1)
                .into_any_element(),
        )
    }
}
