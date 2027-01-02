//! The pane map sheet: every pane of a tab at its real place, live, and the
//! space's other tabs above it. A tap on a pane goes there; looking changes
//! nothing on the computer (`core/preview.rs`). A terminal that is in no tab
//! is shown alone, as a peek, with a button that opens it.
use super::{
    model::{herdr1_map, herdr2_map, marks},
    paint::{Look, Screen, live},
};
use crate::{
    app::Smoke,
    board::{Target, snapshot},
    core::Command,
    shell::{
        HerdrKind,
        footer::keys::KeyOwner,
        herdr2_frame::session::{one_line, split_pane_identity},
        sidebar_status::SidebarStatus,
        style::{color, metric, radius, shadow, text, tint, weight},
        tab_row::menu::TabMenu,
        text_size::TextPoints as _,
    },
    terminal_painter::TerminalPainter,
};
use gpui::{
    AnyElement, AppLifecyclePhase, Context, KeyDownEvent, MouseDownEvent, Rgba, Role, Window, div,
    prelude::*, px, rgb,
};
use std::{cell::RefCell, collections::HashMap, rc::Rc};
use yebisu_parity::map::{Drawn, MapPane, MapSpec, Mark, TabMap, spoken};

/// The sheet is never wider than this, nor closer to the window's edges.
const WIDTH: f32 = 960.;
const MARGIN: f32 = 16.;
const HEADER: f32 = metric::SHEET_HEADER;
/// A tab above the map: its own map and its name.
const TAB_MAP: MapSpec = MapSpec {
    width: 60.,
    height: 40.,
    gap: 2.,
    least: 5.,
};
const TABS: f32 = 84.;
const TAB: f32 = 96.;
/// The line with a pane's name.
const NAME: f32 = 24.;
/// The space between two panes, and the least side one is drawn at.
const GAP: f32 = metric::INLINE_GAP;
const LEAST: f32 = metric::TOUCH;
/// The shape of a tab nobody has drawn yet.
const SHAPE: f32 = 4. / 3.;

/// What the sheet shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Shown {
    /// The tab with this id, of the space on the screen.
    Tab(String),
    /// The Herdr 2 terminal at this address, which is in no tab.
    Peek(String),
}

/// The open sheet. It belongs to one connection: after a reconnect its panes
/// are other panes, so a tap is refused and the sheet closes.
pub(crate) struct OpenMap {
    host: String,
    kind: HerdrKind,
    boot: String,
    generation: u64,
    pub(crate) shown: Shown,
    /// The tab whose map was tapped: a second tap right after renames it.
    from: Option<TabMenu>,
    painter: Rc<RefCell<TerminalPainter>>,
}

impl std::fmt::Debug for OpenMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenMap")
            .field("host", &self.host)
            .field("kind", &self.kind)
            .field("generation", &self.generation)
            .field("shown", &self.shown)
            .finish_non_exhaustive()
    }
}

/// A terminal to look at, and the connection its address belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Peek {
    host: String,
    generation: u64,
    address: String,
}

/// One pane as the sheet names it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Named {
    name: String,
    status: SidebarStatus,
}

impl Smoke {
    pub(crate) fn pane_map_open(&self) -> bool {
        self.shell.pane_map.open.is_some()
    }

    /// Opens the map of the tab on the screen; false when there is none.
    pub(crate) fn open_pane_map(
        &mut self,
        from: Option<TabMenu>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let tab = self
            .row_tabs()
            .into_iter()
            .find(|(_, _, current)| *current)
            .map(|(id, _, _)| id);
        match tab {
            Some(tab) => self.show_in_pane_map(Shown::Tab(tab), from, window, cx),
            None => false,
        }
    }

    /// Looks at a terminal that is in no tab without opening it.
    pub(crate) fn peek_terminal(
        &mut self,
        address: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.terminal.core_mode
            && self.show_in_pane_map(Shown::Peek(address.to_owned()), None, window, cx)
    }

    /// Looks at a terminal of the connection on the screen as soon as nothing
    /// covers it.
    pub(crate) fn peek_soon(&mut self, address: &str) {
        self.shell.pane_map.peek = Some(Peek {
            host: self.terminal.reconnect.target.clone(),
            generation: self.terminal.link.generation,
            address: address.to_owned(),
        });
    }

    /// The links outlive the app's time on the screen for a while; what is
    /// watched for the sheet does not.
    pub(crate) fn pane_map_lifecycle(&mut self, phase: AppLifecyclePhase) {
        self.shell.pane_map.away = match phase {
            AppLifecyclePhase::Background | AppLifecyclePhase::Disconnected => true,
            AppLifecyclePhase::Active | AppLifecyclePhase::Foreground => false,
            // The app switcher and a question of the system still show it.
            AppLifecyclePhase::Inactive => self.shell.pane_map.away,
        };
        if self.pane_map_open() {
            self.want_previews();
        }
    }

    fn show_in_pane_map(
        &mut self,
        shown: Shown,
        from: Option<TabMenu>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.input_modal() || self.search_open() || !self.terminal.live.connected {
            return false;
        }
        let Some(boot) = snapshot(&self.terminal.live).map(|shown| shown.boot_id.clone()) else {
            return false;
        };
        self.shell.frame.overflow_open = false;
        self.shell.shortcuts.space_picker_open = false;
        self.retire_palette_in_window(cx);
        self.shell.pane_map.open = Some(OpenMap {
            host: self.terminal.reconnect.target.clone(),
            kind: self.terminal.herdr_kind(),
            boot,
            generation: self.terminal.link.generation,
            shown,
            from,
            painter: Rc::default(),
        });
        self.want_previews();
        self.hand_keys_to_pane_map(window, cx);
        cx.notify();
        true
    }

    pub(crate) fn close_pane_map(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shell.pane_map.open = None;
        self.want_previews();
        self.return_keys_to_terminal(window, cx);
        cx.notify();
    }

    /// The connection the sheet was opened on is still the one shown.
    fn pane_map_current(&self) -> bool {
        self.shell.pane_map.open.as_ref().is_some_and(|open| {
            self.terminal.live.connected
                && self.terminal.reconnect.target == open.host
                && self.terminal.herdr_kind() == open.kind
                && self.terminal.link.generation == open.generation
                && snapshot(&self.terminal.live).is_some_and(|shown| shown.boot_id == open.boot)
        })
    }

    /// The panes of the tab the sheet shows, and whether the terminal draws
    /// that tab itself.
    fn pane_map_panes(&self) -> Option<(Vec<String>, bool)> {
        match &self.shell.pane_map.open.as_ref()?.shown {
            Shown::Peek(address) => Some((vec![address.clone()], false)),
            Shown::Tab(id) if self.terminal.core_mode => self
                .core_tabs()
                .into_iter()
                .find(|tab| &tab.id == id)
                .map(|tab| (tab.panes, tab.active)),
            Shown::Tab(id) => {
                let snapshot = snapshot(&self.terminal.live)?;
                let panes = snapshot
                    .panes
                    .iter()
                    .filter(|pane| &pane.tab_id == id)
                    .map(|pane| pane.pane_id.clone())
                    .collect::<Vec<_>>();
                let drawn = snapshot.focused_tab_id.as_ref() == Some(id);
                (!panes.is_empty()).then_some((panes, drawn))
            }
        }
    }

    /// Tells each connection which screens the sheet needs now: none while
    /// it is closed. The panes of the drawn tab need no attachment.
    pub(super) fn want_previews(&mut self) {
        let wanted = self
            .pane_map_current()
            .then(|| self.pane_map_panes())
            .flatten()
            .filter(|_| self.terminal.core_mode && !self.shell.pane_map.away);
        for view in self.board.terminals(&self.terminal) {
            let Some(core) = &view.core else {
                continue;
            };
            match &wanted {
                Some((panes, drawn)) if std::ptr::eq(view, &self.terminal) => {
                    let (own, watch) = if *drawn {
                        (panes.clone(), Vec::new())
                    } else {
                        (Vec::new(), panes.clone())
                    };
                    core.previews().want(watch, own);
                }
                _ => core.previews().want(Vec::new(), Vec::new()),
            }
        }
    }

    /// Keeps the sheet's screens coming, and closes a sheet whose connection
    /// or tab is gone, or that another sheet (Settings) covers.
    pub(super) fn poll_pane_map_sheet(&mut self, cx: &mut Context<Self>) {
        if !self.pane_map_open() {
            return;
        }
        if self.key_owner() != KeyOwner::PaneMap
            || !self.pane_map_current()
            || self.pane_map_panes().is_none()
        {
            self.shell.pane_map.open = None;
            self.shell.pane_map.closed_itself = true;
            cx.notify();
        }
        self.want_previews();
    }

    /// Goes to a pane the sheet drew, on the connection it was drawn from.
    fn choose_mapped_pane(&mut self, pane: &str, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.pane_map_current()
            && self
                .pane_map_panes()
                .is_some_and(|(panes, _)| panes.iter().any(|known| known == pane));
        let target = self
            .shell
            .pane_map
            .open
            .as_ref()
            .map(|open| (open.host.clone(), open.boot.clone(), open.generation));
        self.close_pane_map(window, cx);
        let result = match target {
            Some((host, boot, generation)) if current => {
                if self.terminal.core_mode {
                    self.try_core_command(Command::FocusAddress(pane.to_owned()))
                } else {
                    self.navigate_board(&host, Target::Agent(pane.to_owned()), &boot, generation)
                }
            }
            _ => Err(crate::Error::Ssh("Stale pane; open the map again".into())),
        };
        if let Err(error) = result {
            self.terminal.live.status = error.to_string();
        }
        cx.notify();
    }

    /// The name and status of each terminal of the session on the screen.
    fn mapped_names(&self) -> HashMap<String, Named> {
        self.shown_terminals()
            .iter()
            .map(|terminal| {
                let named = Named {
                    name: terminal.label().to_owned(),
                    status: terminal.status,
                };
                let (_, address) = split_pane_identity(&terminal.pane);
                (address.to_owned(), named)
            })
            .collect()
    }

    /// The map of the shown tab at `spec`, and its panes in order.
    fn mapped_tab(&self, id: &str, spec: MapSpec) -> Option<(TabMap, Vec<String>)> {
        if self.terminal.core_mode {
            let tab = self.core_tabs().into_iter().find(|tab| tab.id == id)?;
            let map = herdr2_map(&tab, &marks(&self.terminal), self.drawn_points(), spec);
            return Some((map, tab.panes));
        }
        let snapshot = snapshot(&self.terminal.live)?;
        let map = herdr1_map(snapshot, &self.shell.pane_map.layouts, id, spec);
        let (panes, _) = self.pane_map_panes()?;
        Some((map, panes))
    }

    /// The last screen of each shown pane.
    fn mapped_screens(&self) -> HashMap<String, Screen> {
        if let Some(core) = &self.terminal.core {
            return core
                .previews()
                .latest()
                .screens
                .into_iter()
                .map(|(address, preview)| (address, Screen::whole(preview.frame)))
                .collect();
        }
        let Some((_, surface)) = self.terminal.coherent_frame() else {
            return HashMap::new();
        };
        surface
            .panes
            .iter()
            .map(|pane| {
                let screen = Screen::part(&surface.frame, pane.inner_rect);
                (pane.pane_id.clone(), screen)
            })
            .collect()
    }

    pub(crate) fn render_pane_map(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if std::mem::take(&mut self.shell.pane_map.closed_itself) {
            self.return_keys_to_terminal(window, cx);
        }
        if !self.input_modal()
            && !self.search_open()
            && let Some(peek) = self.shell.pane_map.peek.take()
            && peek.host == self.terminal.reconnect.target
            && peek.generation == self.terminal.link.generation
        {
            self.peek_terminal(&peek.address, window, cx);
        }
        let shown = self.shell.pane_map.open.as_ref()?.shown.clone();
        let available = window.fully_visible_bounds();
        let width = WIDTH.min(f32::from(available.size.width) - 2. * MARGIN);
        let height = f32::from(available.size.height) - 2. * MARGIN;
        let names = self.mapped_names();
        let (title, tabs, room) = match &shown {
            Shown::Tab(_) => (
                "Panes".to_owned(),
                Some(self.mapped_tabs(cx)),
                HEADER + TABS,
            ),
            Shown::Peek(address) => {
                let name = names
                    .get(address)
                    .map_or_else(|| one_line(address), |named| named.name.clone());
                (name, None, HEADER)
            }
        };
        let area = (
            (width - 2. * metric::INSET).max(0.),
            (height - room - metric::INSET).max(0.),
        );
        let (size, _) = self.terminal_font_metrics(window);
        let cell = self.terminal.own_cell().0 / size;
        let text = (size, (cell > 0.2 && cell < 2.).then_some(cell));
        let body = self.mapped_body(&shown, area, text, cx);
        let panel = div()
            .id("pane-map")
            .debug_selector(|| "pane-map".into())
            .role(Role::Dialog)
            .aria_label(title.clone())
            .w(px(width))
            .max_h(px(height))
            .flex()
            .flex_col()
            .rounded(radius::of(radius::SHEET))
            .bg(rgb(color::SURFACE))
            .text_color(rgb(color::TEXT))
            .border_1()
            .border_color(rgb(color::RAISED))
            .shadow(vec![shadow::SHEET.box_shadow()])
            .overflow_hidden()
            .occlude()
            .capture_any_mouse_down(cx.listener(|this, event, window, cx| {
                this.pane_map_second_tap(event, window, cx);
            }))
            .child(self.pane_map_header(title, &shown, cx))
            .children(tabs)
            .child(body);
        Some(
            div()
                .id("pane-map-overlay")
                .debug_selector(|| "pane-map-overlay".into())
                .absolute()
                .inset_0()
                .track_focus(&self.focus)
                .on_key_down(cx.listener(Self::pane_map_key))
                .occlude()
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .id("pane-map-scrim")
                        .debug_selector(|| "pane-map-scrim".into())
                        .capture_any_mouse_down(cx.listener(|this, event, window, cx| {
                            this.pane_map_second_tap(event, window, cx);
                        }))
                        .absolute()
                        .inset_0()
                        .bg::<Rgba>(tint::SHEET_SCRIM.into())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_pane_map(window, cx);
                            cx.stop_propagation();
                        })),
                )
                .child(
                    div()
                        .absolute()
                        .left(available.origin.x)
                        .top(available.origin.y + px(MARGIN))
                        .w(available.size.width)
                        .flex()
                        .justify_center()
                        .child(panel),
                )
                .into_any_element(),
        )
    }

    /// The second tap of a double tap on a tab's map lands on the sheet,
    /// because the first one opened it: it renames the tab, as a double tap
    /// on the tab does.
    fn pane_map_second_tap(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from = self
            .shell
            .pane_map
            .open
            .as_mut()
            .and_then(|open| open.from.take());
        if event.click_count == 2
            && let Some(tab) = from
        {
            self.close_pane_map(window, cx);
            self.tab_double_tap(&tab.host, &tab.id, &tab.boot, tab.generation);
            cx.stop_propagation();
        }
    }

    /// Escape closes the sheet; a digit goes to the pane with that number,
    /// Enter to the one that is peeked at, and an arrow shows the next tab.
    fn pane_map_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.pane_map_open() {
            return;
        }
        cx.stop_propagation();
        let key = &event.keystroke;
        if key.modifiers.modified() {
            return;
        }
        let shown = self.shell.pane_map.open.as_ref().map(|open| &open.shown);
        match (key.key.as_str(), shown) {
            ("escape", _) => return self.close_pane_map(window, cx),
            ("left" | "right", Some(Shown::Tab(id))) => {
                let tabs = self.row_tabs();
                let at = tabs.iter().position(|(tab, _, _)| tab == id);
                let next = at.and_then(|at| match key.key.as_str() {
                    "left" => at.checked_sub(1),
                    _ => at.checked_add(1),
                });
                if let Some((tab, _, _)) = next.and_then(|next| tabs.get(next)) {
                    self.show_mapped_tab(tab.clone(), cx);
                }
                return;
            }
            ("enter", Some(Shown::Peek(address))) => {
                let address = address.clone();
                return self.choose_mapped_pane(&address, window, cx);
            }
            _ => {}
        }
        let pane = key
            .key
            .parse::<usize>()
            .ok()
            .and_then(|number| number.checked_sub(1))
            .and_then(|index| self.pane_map_panes()?.0.get(index).cloned());
        if let Some(pane) = pane {
            self.choose_mapped_pane(&pane, window, cx);
        }
    }

    /// Shows another tab of the space in the open sheet.
    fn show_mapped_tab(&mut self, id: String, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.shell.pane_map.open {
            open.shown = Shown::Tab(id);
            open.from = None;
        }
        self.want_previews();
        cx.notify();
    }

    fn pane_map_header(&self, title: String, shown: &Shown, cx: &mut Context<Self>) -> AnyElement {
        let button = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .role(Role::Button)
                .aria_label(label)
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .h(px(metric::TOUCH))
                .min_w(px(metric::TOUCH))
                .px(px(metric::INSET))
                .text_color(rgb(color::ACCENT))
                .child(label)
        };
        let open = match shown {
            Shown::Tab(_) => None,
            Shown::Peek(address) => {
                let address = address.clone();
                Some(
                    button("pane-map-open-tab", "Open as tab")
                        .children(crate::qa_ax::mark(
                            crate::qa_ax::ids::PANE_MAP_OPEN_TAB,
                            "Open as tab",
                        ))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.choose_mapped_pane(&address, window, cx);
                        })),
                )
            }
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(metric::INLINE_GAP))
            .h(px(HEADER))
            .pl(px(metric::SIDE))
            .pr(px(metric::SMALL_INSET))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_points(text::SHEET_TITLE)
                    .font_weight(weight::SEMIBOLD)
                    .child(title),
            )
            .children(open)
            .child(
                button("pane-map-close", "Done")
                    .relative()
                    .children(crate::qa_ax::mark(
                        crate::qa_ax::ids::PANE_MAP_CLOSE,
                        "Close the pane map",
                    ))
                    .on_click(cx.listener(|this, _, window, cx| this.close_pane_map(window, cx))),
            )
            .into_any_element()
    }

    /// The space's tabs, each as its map; a tap shows that tab's panes here.
    fn mapped_tabs(&self, cx: &mut Context<Self>) -> AnyElement {
        let shown = match self.shell.pane_map.open.as_ref().map(|open| &open.shown) {
            Some(Shown::Tab(id)) => id.clone(),
            _ => String::new(),
        };
        let tabs = self
            .row_tabs()
            .into_iter()
            .zip(self.tab_maps_at(TAB_MAP))
            .enumerate()
            .map(|(index, ((id, name, current), map))| {
                let selected = id == shown;
                div()
                    .id(("pane-map-tab", index))
                    .debug_selector(move || format!("pane-map-tab-{index}"))
                    .role(Role::Tab)
                    .aria_label(format!("{name}, {}", spoken(&map)))
                    .aria_selected(selected)
                    .flex()
                    .flex_col()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .gap(px(metric::TIGHT_GAP))
                    .w(px(TAB))
                    .h_full()
                    .px(px(metric::TIGHT_GAP))
                    .rounded(radius::of(radius::CONTROL))
                    .when(selected, |tab| tab.bg(Rgba::from(tint::SELECTED)))
                    .child(super::mini::map(&map, TAB_MAP, current))
                    .child(
                        div()
                            .max_w_full()
                            .truncate()
                            .text_points(text::SMALL)
                            .child(name),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.show_mapped_tab(id.clone(), cx);
                    }))
            })
            .collect::<Vec<_>>();
        div()
            .id("pane-map-tabs")
            .debug_selector(|| "pane-map-tabs".into())
            .flex()
            .flex_none()
            .h(px(TABS))
            .px(px(metric::INSET))
            .pb(px(metric::INLINE_GAP))
            .gap(px(metric::INLINE_GAP))
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .children(tabs)
            .into_any_element()
    }

    /// The panes: at their places when the layout is known and fits, else as
    /// a list that says so.
    fn mapped_body(
        &self,
        shown: &Shown,
        (width, height): (f32, f32),
        text: (f32, Option<f32>),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = match shown {
            Shown::Peek(address) => {
                let pane = lone(address, 1, width, height, Mark::NoStatus);
                return frame(width, height)
                    .children(self.mapped_tiles(&[pane], text, cx))
                    .into_any_element();
            }
            Shown::Tab(id) => id,
        };
        let shape = self
            .drawn_points()
            .map_or(SHAPE, |(w, h)| w / h.max(1.))
            .clamp(0.4, 3.);
        let (w, h) = if width / height.max(1.) > shape {
            (height * shape, height)
        } else {
            (width, width / shape)
        };
        let spec = MapSpec {
            width: w,
            height: h,
            gap: GAP,
            least: LEAST,
        };
        let Some((map, panes)) = self.mapped_tab(id, spec) else {
            return frame(width, 0.).into_any_element();
        };
        if let Drawn::Panes(drawn) = &map.drawn {
            return frame(w, h)
                .children(self.mapped_tiles(drawn, text, cx))
                .into_any_element();
        }
        let why = match map.drawn {
            Drawn::Unknown { .. } if self.terminal.core_mode => {
                "This tab's layout can only be shown on the computer."
            }
            Drawn::Unknown { .. } => "Open this tab once to see how its panes are placed.",
            _ => "This tab has too many panes to draw.",
        };
        let marks = marks(&self.terminal);
        let names = self.mapped_names();
        let rows = panes
            .iter()
            .enumerate()
            .map(|(index, id)| {
                let pane = lone(id, index + 1, width, LEAST, marks.get(id));
                div()
                    .relative()
                    .flex_none()
                    .w_full()
                    .h(px(LEAST))
                    .child(self.mapped_tile(&pane, names.get(id), None, cx))
            })
            .collect::<Vec<_>>();
        div()
            .id("pane-map-list")
            .debug_selector(|| "pane-map-list".into())
            .flex()
            .flex_col()
            .gap(px(metric::INLINE_GAP))
            .px(px(metric::INSET))
            .pb(px(metric::INSET))
            .max_h(px(height))
            .overflow_y_scroll()
            .child(div().flex_none().text_color(rgb(color::MUTED)).child(why))
            .children(rows)
            .into_any_element()
    }

    /// The tiles of `panes`, every screen at the one font size that shows
    /// them all. `text` is the terminal's font size and the width of a cell
    /// against it.
    fn mapped_tiles(
        &self,
        panes: &[MapPane],
        (most, cell): (f32, Option<f32>),
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let screens = self.mapped_screens();
        let names = self.mapped_names();
        let room = |pane: &MapPane| {
            let border = 2. * metric::LINE;
            (pane.w - border, pane.h - border - NAME)
        };
        let size = panes
            .iter()
            .filter_map(|pane| Some(screens.get(&pane.id)?.fit(room(pane), cell, most)))
            .fold(most, f32::min);
        let look = self.shell.pane_map.open.as_ref().map(|open| Look {
            painter: open.painter.clone(),
            face: self.terminal.font.face(),
            options: self.terminal.font.options(),
            theme: self.terminal_theme(),
            chosen: self.terminal_look,
            size,
        });
        panes
            .iter()
            .map(|pane| {
                let screen = screens.get(&pane.id).cloned();
                self.mapped_tile(pane, names.get(&pane.id), screen.zip(look.clone()), cx)
            })
            .collect()
    }

    /// One pane: its name and its live screen. The whole tile is the target.
    fn mapped_tile(
        &self,
        pane: &MapPane,
        named: Option<&Named>,
        screen: Option<(Screen, Look)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let number = pane.number;
        let id = pane.id.clone();
        let name = named
            .map(|named| named.name.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| format!("Pane {number}"));
        let state = named.map_or(SidebarStatus::NoStatus, |named| named.status);
        let border = match pane.mark {
            Mark::NeedsYou | Mark::Error => color::RED,
            _ if pane.focused => color::ACCENT,
            _ => color::SLATE,
        };
        let status = match state {
            SidebarStatus::NoStatus => String::new(),
            status => format!(", {}", status.label()),
        };
        let peek = self
            .shell
            .pane_map
            .open
            .as_ref()
            .is_some_and(|open| matches!(open.shown, Shown::Peek(_)));
        let tile = div()
            .id(("pane-map-pane", number))
            .debug_selector(move || format!("pane-map-pane-{number}"))
            .absolute()
            .left(px(pane.x))
            .top(px(pane.y))
            .w(px(pane.w))
            .h(px(pane.h))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(radius::of(radius::RAIL_ITEM))
            .border_1()
            .border_color(rgb(border))
            .bg(rgb(color::BACKGROUND))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(metric::TIGHT_GAP))
                    .h(px(NAME))
                    .px(px(metric::SMALL_INSET))
                    .child(
                        div()
                            .flex_none()
                            .size(px(metric::SMALL_DOT))
                            .rounded_full()
                            .bg(rgb(state.dot_color())),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_points(text::SMALL)
                            .when(pane.focused, |name| name.text_color(rgb(color::ACCENT)))
                            .child(name.clone()),
                    ),
            )
            .when_some(screen, |tile, (screen, look)| {
                tile.child(div().flex_1().min_h_0().w_full().child(live(screen, look)))
            });
        if peek {
            return tile.into_any_element();
        }
        tile.role(Role::Button)
            .aria_label(format!("Go to pane {number}, {name}{status}"))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.choose_mapped_pane(&id, window, cx);
            }))
            .into_any_element()
    }
}

/// A pane that is drawn by itself.
fn lone(id: &str, number: usize, w: f32, h: f32, mark: Mark) -> MapPane {
    MapPane {
        id: id.to_owned(),
        number,
        x: 0.,
        y: 0.,
        w,
        h,
        focused: false,
        mark,
    }
}

/// The place the panes are drawn in.
fn frame(width: f32, height: f32) -> gpui::Stateful<gpui::Div> {
    div()
        .id("pane-map-area")
        .debug_selector(|| "pane-map-area".into())
        .relative()
        .flex_none()
        .self_center()
        .mb(px(metric::INSET))
        .w(px(width))
        .h(px(height))
}
