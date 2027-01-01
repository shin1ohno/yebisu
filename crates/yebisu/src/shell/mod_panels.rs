//! Which mod the right dock shows. This is the person's choice, kept for
//! each space of each host and apart from what the mods draw: a mod that
//! publishes, fails or is not there yet changes nothing about it.
use super::{mod_dock::Loading, mod_windows::Showing};
use crate::{
    app::Smoke,
    layout::{M2_RANGE, ModSlot, Region},
    mod_view::{ModViewState, Origin, Place, plain_name},
};
use gpui::{AppLifecyclePhase, Context, Window};

/// Mods beside the shown one, of all hosts.
const OTHERS: usize = 32;
/// Spaces whose choice is kept.
const PLACES: usize = 256;

/// The panel of one space. A space that was never visited takes over the
/// choice of the one before; the first mod of all opens by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Choice {
    open: bool,
    id: String,
}

impl Default for Choice {
    fn default() -> Self {
        Self {
            open: true,
            id: String::new(),
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Panels {
    /// The mods that are not shown, with their host. `ShellState::mod_view`
    /// is the shown one, open or not.
    others: Vec<(String, ModViewState)>,
    place: Option<Place>,
    choice: Choice,
    choices: Vec<(Place, Choice)>,
    /// The region lies over the terminal, in a window without room beside it.
    pub(super) over: bool,
    /// M2 has room beside the terminal in the window of this frame.
    fits: bool,
    /// The region was built in this frame.
    pub(super) drawn: bool,
    /// The region shows another view than the one that took the keys.
    moved: bool,
    /// The app is in the background.
    away: bool,
    pub(in crate::shell) loading: Loading,
}

/// One mod of the host, for the list, the tab row and the palette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModEntry {
    /// Empty for one that failed before it said who it is.
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) off: bool,
    /// It is the panel of this space.
    pub(crate) open: bool,
    /// It is on the screen: open, and with room for it.
    pub(crate) shown: bool,
    /// Why its latest publication was refused.
    pub(crate) reason: Option<String>,
    /// It was not loaded at this launch; the person can ask for it.
    pub(crate) skipped: bool,
}

impl Smoke {
    /// The host and space on the screen; no space while the host tells none.
    fn viewed_place(&self) -> Place {
        Place {
            host: self.terminal.reconnect.target.clone(),
            space: self.viewed_origin().space,
        }
    }

    /// The space, tab and pane the person is on.
    pub(crate) fn viewed_origin(&self) -> Origin {
        let snapshot = crate::board::snapshot(&self.terminal.live);
        if let Some(core) = self.terminal.core.as_ref() {
            let tab = self.core_tabs().into_iter().find(|tab| tab.active);
            return Origin {
                space: if core.name() == super::herdr2_frame::HERDR2_SESSION {
                    self.doc_names().and_then(|doc| doc.selected)
                } else {
                    Some(core.name().to_owned())
                },
                tab: tab.map(|tab| tab.id),
                pane: snapshot.and_then(|s| s.focused_pane_id.clone()),
            };
        }
        Origin {
            space: snapshot.and_then(|s| s.focused_workspace_id.clone()),
            tab: snapshot.and_then(|s| s.focused_tab_id.clone()),
            pane: snapshot.and_then(|s| s.focused_pane_id.clone()),
        }
    }

    /// At the start of each frame, before anything is laid out: follows the
    /// person to another space or host.
    pub(crate) fn sync_mod_panels(&mut self, window: &Window) {
        self.shell.mod_panels.drawn = false;
        if !self.terminal.open {
            return;
        }
        let origin = self.viewed_origin();
        let place = self.viewed_place();
        self.shell.mod_view.seen_from(origin.clone());
        self.go_to_mods_of(place.clone());
        // A mod behind another one can take a key too.
        for (host, state) in &mut self.shell.mod_panels.others {
            if *host == place.host {
                state.seen_from(origin.clone());
            }
        }
        if self.shell.mod_view.known() {
            let withdrawn = self.withdrawn_mod_regions(window);
            self.shell.mod_panels.fits = !withdrawn.contains(&Region::M2);
        }
    }

    fn go_to_mods_of(&mut self, place: Place) {
        let panels = &mut self.shell.mod_panels;
        let Some(before) = panels.place.clone() else {
            self.shell.mod_view.enter(&place);
            self.shell.mod_windows.enter(&place);
            panels.place = Some(place);
            return;
        };
        let same_host = before.host == place.host;
        if before == place || same_host && place.space.is_none() {
            return;
        }
        let states = std::iter::once(&mut self.shell.mod_view).chain(
            panels
                .others
                .iter_mut()
                .filter(|(host, _)| *host == before.host)
                .map(|(_, state)| state),
        );
        if before.space.is_none() && (same_host || before.host.is_empty()) {
            // The same place; its host only now says which it is.
            for state in states {
                state.locate(&place);
            }
            for (host, _) in &mut panels.others {
                if *host == before.host {
                    host.clone_from(&place.host);
                }
            }
            self.shell.mod_windows.locate(&place);
            panels.place = Some(place);
            return;
        }
        self.shell.mod_windows.enter(&place);
        panels.choices.retain(|(known, _)| *known != before);
        if panels.choices.len() >= PLACES {
            panels.choices.remove(0);
        }
        panels.choices.push((before.clone(), panels.choice.clone()));
        let known = panels.choices.iter().find(|(known, _)| *known == place);
        panels.choice = match known {
            Some((_, choice)) => choice.clone(),
            None if same_host => panels.choice.clone(),
            None => Choice::default(),
        };
        panels.place = Some(place.clone());
        panels.over = false;
        panels.moved = true;
        let had = self.shell.mod_view.known();
        let wanted = self.shell.mod_panels.choice.id.clone();
        if !same_host {
            self.swap_mod(&before.host, &place.host, &wanted);
        } else if wanted != self.shell.mod_view.id {
            self.show_mod(&wanted);
        }
        self.shell.mod_view.enter(&place);
        for (host, state) in &mut self.shell.mod_panels.others {
            if *host == place.host {
                state.enter(&place);
            }
        }
        if had || self.shell.mod_view.known() {
            self.sync_mod_region();
        }
    }

    /// Puts the shown mod of host `from` aside, for mod `id` of host `to`,
    /// or any of its mods.
    fn swap_mod(&mut self, from: &str, to: &str, id: &str) {
        let others = &mut self.shell.mod_panels.others;
        let of_host = |(host, _): &(String, ModViewState)| host == to;
        let next = others
            .iter()
            .position(|other| of_host(other) && other.1.id == id)
            .or_else(|| others.iter().position(of_host));
        let next = next.map_or_else(ModViewState::default, |index| others.remove(index).1);
        let mut before = std::mem::replace(&mut self.shell.mod_view, next);
        self.shell.mod_view.take_region(&mut before);
        if before.known() {
            self.keep_mod(from.to_owned(), before);
        }
        self.shell.mod_panels.moved = true;
    }

    /// Shows mod `id` of this host, if there is one.
    fn show_mod(&mut self, id: &str) {
        let Some(place) = self.shell.mod_panels.place.clone() else {
            return;
        };
        let others = &self.shell.mod_panels.others;
        if others.iter().any(|(h, s)| *h == place.host && s.id == id) {
            self.swap_mod(&place.host, &place.host, id);
            self.shell.mod_view.enter(&place);
        }
    }

    fn keep_mod(&mut self, host: String, state: ModViewState) {
        let others = &mut self.shell.mod_panels.others;
        if others.len() >= OTHERS {
            // Another host's first: it publishes again when it is back.
            let index = others.iter().position(|(other, _)| *other != host);
            others.remove(index.unwrap_or(0));
        }
        others.push((host, state));
    }

    /// Takes what mod `id` published. The first mod of a host opens; a later
    /// one changes nothing about the panel.
    pub(super) fn install_mod(
        &mut self,
        id: &str,
        result: crate::mod_view::Result<crate::mod_view::Scene>,
    ) {
        self.go_to_mods_of(self.viewed_place());
        let place = self.shell.mod_panels.place.clone().unwrap_or_default();
        let shown = &mut self.shell.mod_view;
        if shown.id == id || shown.id.is_empty() || id.is_empty() {
            if !id.is_empty() {
                shown.id = id.into();
            }
            shown.install(result);
        } else {
            let others = &mut self.shell.mod_panels.others;
            let index = others
                .iter()
                .position(|(host, state)| *host == place.host && state.id == id);
            let mut state = match index {
                Some(index) => others.remove(index).1,
                None => ModViewState::of(id),
            };
            state.enter(&place);
            state.install(result);
            self.keep_mod(place.host, state);
        }
        self.sync_mod_region();
    }

    /// The mod in the dock or over the terminal, while it is there.
    pub(super) fn docked_mod(&self) -> Option<&ModViewState> {
        let wants = matches!(self.shell.fit.mod_regions.m2, ModSlot::Wants(_));
        let panels = &self.shell.mod_panels;
        (wants && (panels.fits || panels.over)).then_some(&self.shell.mod_view)
    }

    /// The app leaves the front (`terminal_controls/unfinished.rs`).
    pub(crate) fn end_unfinished_mod_selections(&mut self) {
        self.shell.mod_view.end_unfinished_selection();
        self.shell.mod_windows.end_unfinished_selections();
    }

    /// Asks the layout for M2 while a mod is open there.
    fn sync_mod_region(&mut self) {
        let shown = &self.shell.mod_view;
        let choice = &mut self.shell.mod_panels.choice;
        choice.id.clone_from(&shown.id);
        let open = choice.open && shown.known() && !shown.off;
        self.shell.fit.mod_regions.m2 = if open {
            ModSlot::Wants(M2_RANGE.default)
        } else {
            ModSlot::Empty
        };
    }

    /// The mods of this host, by name.
    pub(crate) fn mod_entries(&self) -> Vec<ModEntry> {
        let panels = &self.shell.mod_panels;
        let host = panels.place.as_ref().map(|place| place.host.as_str());
        let others = panels.others.iter();
        let others = others
            .filter(|(other, _)| Some(other.as_str()) == host)
            .map(|(_, state)| entry(state, false, false));
        let shown = Some(&self.shell.mod_view).filter(|state| state.known());
        let shown = shown.map(|state| entry(state, panels.choice.open, panels.fits || panels.over));
        let mut entries: Vec<_> = shown.into_iter().chain(others).collect();
        entries.sort_by(|a, b| (&a.label, &a.id).cmp(&(&b.label, &b.id)));
        entries
    }

    /// The mod regions that do not fit this window.
    pub(crate) fn withdrawn_mod_regions(&self, window: &Window) -> Vec<Region> {
        if !self.compact_window_at(window) {
            return self.frame_layout(window).withdrawn;
        }
        // The compact frame has no dock at all.
        let regions = self.requested_mod_regions(self.fit_now());
        let docked = matches!(regions.m2, ModSlot::Wants(_));
        docked.then_some(Region::M2).into_iter().collect()
    }

    /// One action for each panel: opens mod `id`, goes to it from another
    /// one, or closes it. Without room beside the terminal it opens over it.
    pub(crate) fn toggle_mod_panel(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.shell.fit.mods_open = false;
        cx.notify();
        let withdrawn = |this: &Self| this.withdrawn_mod_regions(window).contains(&Region::M2);
        let showing = self.shell.mod_view.id == id
            && matches!(self.shell.fit.mod_regions.m2, ModSlot::Wants(_));
        if showing && !withdrawn(self) {
            self.shell.mod_panels.choice.open = false;
            self.sync_mod_region();
            return;
        }
        if self.shell.mod_view.id != id {
            self.show_mod(id);
        }
        self.shell.mod_view.off = false;
        self.shell.mod_panels.choice.open = true;
        self.sync_mod_region();
        if withdrawn(self) {
            self.shell.mod_panels.over = true;
            self.shell.mod_panels.moved = false;
            // Keys must not go to a terminal nobody sees.
            let focus = self.shell.mod_view.focus_handle(cx);
            focus.focus(window, cx);
            window.dismiss_virtual_keyboard();
        }
    }

    /// Takes the region off the terminal. The panel stays the one of this
    /// space, for when the window has room.
    pub(crate) fn uncover_terminal(&mut self, cx: &mut Context<Self>) {
        self.shell.mod_panels.over = false;
        cx.notify();
    }

    /// Turns mod `id` off or on. One that is off keeps publishing into its
    /// last scene, but takes no room and gets no input.
    pub(crate) fn switch_mod(&mut self, id: &str, off: bool, cx: &mut Context<Self>) {
        let host = self
            .shell
            .mod_panels
            .place
            .as_ref()
            .map(|place| &place.host);
        if self.shell.mod_view.id == id {
            self.shell.mod_view.off = off;
        } else if let Some((_, state)) = self
            .shell
            .mod_panels
            .others
            .iter_mut()
            .find(|(other, state)| Some(other) == host && state.id == id)
        {
            state.off = off;
        }
        self.sync_mod_region();
        cx.notify();
    }

    /// The mods of this host whose windows show in this space, in the dock or
    /// not.
    pub(super) fn mods_with_windows(&self) -> Vec<Showing> {
        let panels = &self.shell.mod_panels;
        let host = panels.place.as_ref().map(|place| &place.host);
        let others = panels.others.iter();
        let others = others.filter(|(other, _)| Some(other) == host);
        let states = std::iter::once(&self.shell.mod_view).chain(others.map(|(_, state)| state));
        states
            .filter(|state| !state.off && state.is_of_here())
            .filter_map(|state| {
                Some(Showing {
                    copy: state.id.clone(),
                    scene: state.scene.clone()?,
                    refused: state.error.is_some(),
                })
            })
            .collect()
    }

    /// At the end of each frame: tells each mod whether it is seen, in the
    /// dock or in a window, and gives the keys back to the terminal when the region that had them is gone.
    pub(super) fn settle_mod_region(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panels = &mut self.shell.mod_panels;
        let (drawn, away) = (panels.drawn, panels.away);
        let moved = std::mem::take(&mut panels.moved);
        let panels_host = self.shell.mod_panels.place.as_ref().map(|p| p.host.clone());
        let windows = &mut self.shell.mod_windows;
        let shown = &mut self.shell.mod_view;
        shown.show((drawn || windows.shows(&shown.id)) && !away);
        let host = panels_host.as_deref();
        for (other, state) in &mut self.shell.mod_panels.others {
            let here = Some(other.as_str()) == host;
            state.show(here && windows.shows(&state.id) && !away);
        }
        if !drawn {
            // A region nobody sees holds no pictures.
            shown.pictures.release(window);
            if !(self.terminal.open && windows.any()) {
                self.mod_drawn(cx);
            }
        }
        for state in self.shell.mod_windows.take_gone() {
            state.pictures.release(window);
            let keys = |focus: &gpui::FocusHandle| focus.is_focused(window);
            if state.focus.as_ref().is_some_and(keys) {
                self.terminal_focus.focus(window, cx);
            }
        }
        let focus = self.shell.mod_view.focus.as_ref();
        if (moved || !drawn) && focus.is_some_and(|focus| focus.is_focused(window)) {
            self.terminal_focus.focus(window, cx);
        }
    }

    /// No frame is drawn in the background, so the mod is told here.
    pub(crate) fn mods_lifecycle(&mut self, phase: AppLifecyclePhase) {
        match phase {
            AppLifecyclePhase::Background | AppLifecyclePhase::Disconnected => {
                self.shell.mod_panels.away = true;
                self.shell.mod_view.show(false);
                for (_, state) in &mut self.shell.mod_panels.others {
                    state.show(false);
                }
                self.shell.mod_windows.show(false);
            }
            AppLifecyclePhase::Active | AppLifecyclePhase::Foreground => {
                self.shell.mod_panels.away = false;
                self.shell.mod_windows.show(true);
            }
            AppLifecyclePhase::Inactive => {}
        }
    }

    /// Runs a mod's own default key, if one takes `key`. The host's bindings
    /// were asked before. Whether a mod took it.
    pub(crate) fn run_mod_key(&mut self, key: &gpui::Keystroke) -> bool {
        if !self.terminal.live.connected {
            // It would run much later, when the line is back.
            return false;
        }
        let host = self.shell.mod_panels.place.as_ref().map(|p| p.host.clone());
        let others = self.shell.mod_panels.others.iter_mut();
        let others = others
            .filter(|(other, _)| Some(other) == host.as_ref())
            .map(|(_, state)| state);
        let mut states = std::iter::once(&mut self.shell.mod_view).chain(others);
        let server = self.actions.use_server_keybindings;
        let keys = &self.actions.host_keys;
        states.any(|state| {
            let action = (!state.off)
                .then(|| keys.mod_action(&self.terminal, server, key, &state.id, &state.keys));
            action.flatten().is_some_and(|name| state.command(&name))
        })
    }
}

/// What the app calls the copy `id` of a mod, everywhere.
pub(super) fn mod_label(name: Option<&str>, id: &str) -> String {
    let label = plain_name(name.unwrap_or(id));
    let label = label.trim();
    // The blank Braille pattern is a letter, and nothing is seen of it.
    if label.chars().all(|c| c.is_whitespace() || c == '\u{2800}') {
        "Mod".into()
    } else {
        label.to_owned()
    }
}

fn entry(state: &ModViewState, open: bool, room: bool) -> ModEntry {
    let name = state.scene.as_ref().and_then(|scene| scene.source.name());
    ModEntry {
        id: state.id.clone(),
        label: mod_label(name, &state.id),
        off: state.off,
        open: open && !state.off,
        shown: open && !state.off && room,
        reason: state.error.as_ref().map(crate::mod_view::reason),
        skipped: matches!(
            state.error,
            Some(crate::mod_view::Error::Skipped(_) | crate::mod_view::Error::Marker(_))
        ),
    }
}
