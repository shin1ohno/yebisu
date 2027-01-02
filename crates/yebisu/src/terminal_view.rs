mod caret_click;
mod clipboard_reads;
pub(crate) mod copies;
mod core_size;
mod cursor_blink;
mod empty_state;
#[cfg(all(target_os = "ios", target_abi = "sim"))]
mod input_mode_qa;
mod kept_selection;
mod loading;
pub(crate) mod off_screen;
mod own_size;
mod pane_names;
mod pane_status;
mod pointer_selection;
pub(crate) mod retained;
pub(crate) mod second_press;
pub(crate) mod selection_shape;
pub(crate) mod settle;
mod surface;
pub(crate) mod typing_pulse;

pub(crate) use clipboard_reads::ClipboardReads;
pub(crate) use pane_status::PaneFrames;
pub(crate) use selection_shape::{Shape, block_text};

use crate::{
    app::Smoke, link::Link, live::Live, settings_pages::toolbar_sync::ToolbarSetting,
    terminal_painter::TerminalPainter,
};
use gpui::{AnyElement, Context, div, prelude::*, rgb};
use sheprd_client::{ConnectOptions, ConnectTarget};

/// The accessibility label of the terminal input area's QA mark.
const TERMINAL_INPUT_LABEL: &str = "Terminal";

#[derive(Default)]
pub(crate) struct TerminalView {
    pub link: Link,
    pub core: Option<crate::core::Session>,
    pub core_mode: bool,
    #[cfg(test)]
    pub core_test_backend: Option<sheprd_core_client::CoreBackend>,
    #[cfg(test)]
    pub test_client: Option<sheprd_client::Client>,
    pub reconnect: crate::reconnect::Reconnect,
    pub live: Live,
    /// What the lists drew last while this terminal was not on screen; `None`
    /// once it was drawn itself.
    pub(crate) drawn: Option<crate::board::Drawn>,
    pub painter: TerminalPainter,
    pub open: bool,
    pub font: crate::settings::font::TerminalFont,
    pub compact: bool,
    pub(crate) margin: crate::input_geometry::TerminalMargin,
    pub size: Option<ConnectOptions>,
    /// The size a Herdr 2 space's worker was sent last (`core_size.rs`).
    pub(crate) core_size: Option<core_size::CoreSize>,
    /// Last focus report, scoped to the connection generation and server boot.
    pub(crate) surface_focus: Option<(u64, String, bool)>,
    /// The Herdr 2 connection told that this view is drawn (`off_screen.rs`).
    pub(crate) looked: Option<u64>,
    /// What the last size sent was measured for (`off_screen.rs`).
    pub(crate) fitted: Option<off_screen::Fitted>,
    pub(crate) surface_reclaim: Option<surface::Reclaim>,
    /// The last frame, drawn while the link is dialed again after
    /// Background (`retained.rs`).
    pub(crate) retained: Option<retained::RetainedFrame>,
    pub input: crate::terminal_input::TerminalInput,
    /// The pane this view waits for while it has no frame (`loading.rs`).
    pub(crate) loading: Option<loading::Loading>,
    pub geometry: crate::input_geometry::InputGeometry,
    /// The cell at the font's own size, while the tab is drawn smaller.
    pub(crate) own_size: own_size::OwnSize,
    pub(crate) blink: cursor_blink::CursorBlink,
    pub(crate) canvas_bounds: Option<gpui::Bounds<gpui::Pixels>>,
    /// Where each pane's name was painted last, on its border and above it.
    pub(crate) name_bounds: Vec<(String, gpui::Bounds<gpui::Pixels>)>,
    /// Where a tap may leave its one-cell highlight.
    pub(crate) tap_cell: pointer_selection::TapCell,
    /// What a double, triple or Option press made of the selection.
    pub(crate) shape: Shape,
    /// Copy mode was asked for and has not begun.
    pub(crate) copy_mode_asked: Option<std::time::Instant>,
    pub(crate) kept_selection: kept_selection::KeptSelection,
    pub(crate) caret_press: caret_click::CaretPress,
    pub show_options: bool,
    pub needs_focus: bool,
    /// A switch (host, tab, space, pane) or navigation finished: the next
    /// render gives the terminal its focus, text responder and input
    /// destination back (`Smoke::restore_pending_terminal_keys`).
    pub(crate) restore_keys: bool,
    pub reconnect_pending: bool,
    pub navigating: Option<crate::board::Navigation>,
    /// L66: the pointer's rest over the terminal, for the Command underline.
    pub(crate) link_hover: crate::terminal_links::Hover,
    /// Touch and hold a link: the card and its ticket (option B).
    pub(crate) url_actions: crate::terminal_links::UrlActions,
    /// Wheel and trackpad motion not yet a whole line (issue #137).
    pub(crate) wheel: crate::upstream::wheel::WheelAccumulator,
    /// The surface shown and the wheel scrolling drawn between its rows.
    pub(crate) presentation: crate::upstream::presentation::Presentation,
    /// The pane that just took typing, while Settings has the pulse on.
    pub(crate) typing_pulse: typing_pulse::TypingPulse,
    /// #139: the cursor drawn last, to tell the SDK when it moved.
    pub(crate) input_indicator: crate::input_indicator::CursorWatch,
    /// The Herdr 2 spaces this view last listed while connected: the
    /// sidebar keeps them while there is no connected session.
    pub(crate) listed: crate::shell::herdr2_frame::sidebar::Listed,
    /// The dial in flight is a tap on a row of `listed`, kept from a link
    /// that ended (`herdr2_frame/changed_core.rs`).
    pub(crate) kept_row_dial: bool,
    /// Attempts to dial this Herdr 2 view again since its link ended.
    pub(crate) redial: crate::core_redial::Redial,
    /// Opened by `launch_restore/auto_connect.rs`, not by the user, until the
    /// user selects it: it is dialed only while its server answers and is
    /// not written to the launch record.
    pub(crate) auto_connected: bool,
    /// Whether Back and Forward have a tab to go to (`shell/tab_history.rs`).
    pub(crate) visits: [bool; 2],
}
impl TerminalView {
    /// #139: the cursor cell moved since the last frame. GPUI then reports
    /// the new caret to the platform (`update_ime_position`), where the
    /// system's input mode indicator follows it; nothing else changes the
    /// terminal's selection, which stays at 0..0. One count per report.
    pub(crate) fn notify_cursor_moved(&mut self, window: &gpui::Window) {
        self.input_indicator.reported();
        let report = gpui::Window::invalidate_character_coordinates;
        #[cfg(test)]
        let report = crate::input_indicator::tests::observe(report);
        report(window);
    }

    pub(crate) fn resize_if_ready(&mut self, options: ConnectOptions) {
        if self.navigating.is_some() || self.size == Some(options) {
            return;
        }
        if let Some(core) = &self.core {
            // An ended session has no terminal to size, and the refusal would
            // replace the reason it ended with.
            if core.finished() {
                return;
            }
            if let Ok(size) =
                sheprd_backend::Size::new(options.surface_size.cols, options.surface_size.rows)
            {
                match core.send(crate::core::Command::Resize(size)) {
                    Ok(()) => {
                        self.size = Some(options);
                        self.note_core_size(options);
                    }
                    Err(e) => self.live.status = e.to_string(),
                }
            }
            return;
        }
        if let (Some(handle), Some(snapshot)) = (&self.link.handle, &self.live.snapshot) {
            match handle.resize(&snapshot.boot_id, options) {
                Ok(()) => self.size = Some(options),
                Err(e) => self.live.status = e.to_string(),
            }
        }
    }
    pub(crate) fn restore_stop_reason(&mut self) {
        self.live.version_mismatch = self.link.stop_reason.clone();
        if let Some(reason) = self.link.stop_reason.get() {
            self.live.status = format!("Version mismatch: {reason:?}");
        }
    }
}
impl Smoke {
    pub(crate) fn connect_terminal(&mut self, cx: &mut Context<Self>) {
        self.input_transition(|this| this.connect_terminal_inner(cx))
    }
    fn connect_terminal_inner(&mut self, cx: &mut Context<Self>) {
        if self.setup.busy || self.terminal.reconnect.suspended {
            return;
        }
        let from_setup = !self.terminal.open;
        let target = if self.terminal.open {
            self.terminal.reconnect.target.clone()
        } else {
            self.setup_input.text.trim().to_owned()
        };
        if from_setup {
            self.select_host_kind(&target, crate::shell::HerdrKind::Herdr1);
        } else {
            self.select_host(&target);
        }
        self.reset_redials();
        let demo = crate::shell::demo::is(&target);
        self.start_host_connection(target, cx);
        // Nothing done in the demo reaches for the network.
        if demo {
            return;
        }
        for host in self.setup.hosts.clone() {
            if host != self.terminal.reconnect.target
                && !self.board.hidden.contains_key(&host)
                && !self.board.hidden_core.contains_key(&host)
            {
                self.start_herdr1_connection(host, cx);
            }
        }
        self.redial_ended_hidden_cores(cx);
    }
    pub(crate) fn start_host_connection(&mut self, target: String, cx: &mut Context<Self>) {
        if self.terminal.core_mode && self.terminal.reconnect.target == target {
            self.connect_core(cx);
        } else {
            self.start_herdr1_connection(target, cx);
        }
    }
    pub(crate) fn start_herdr1_connection(&mut self, target: String, cx: &mut Context<Self>) {
        self.input_transition(|this| this.start_herdr1_connection_inner(target, cx))
    }
    fn start_herdr1_connection_inner(&mut self, target: String, cx: &mut Context<Self>) {
        // The demo speaks Herdr 2 only, and never over SSH.
        if crate::shell::demo::is(&target) {
            return;
        }
        let selected = self.terminal.reconnect.target == target && !self.terminal.core_mode;
        let terminal = if selected {
            &mut self.terminal
        } else {
            self.board.hidden.entry(target.clone()).or_default()
        };
        terminal.restore_stop_reason();
        if terminal.live.version_mismatch.get().is_some() {
            terminal.reconnect_pending = false;
            return;
        }
        let Some(generation) = terminal.link.prepare_connection() else {
            terminal.reconnect_pending = terminal.link.stop_reason.get().is_none();
            terminal.restore_stop_reason();
            return;
        };
        terminal.reconnect_pending = false;
        let host_generation = terminal.reconnect.begin(target.clone());
        let host = target.clone();
        terminal.input.discard();
        terminal
            .input
            .sync(&Live::default(), terminal.link.generation, None);
        self.observation.record(serde_json::json!({"kind":"reconnect","host":host,"selected":selected,"generation":generation,"automatic":terminal.reconnect.automatic}));
        terminal.live = Live::default();
        terminal.navigating = None;
        terminal.size = None;
        terminal.open = true;
        terminal.needs_focus = true;
        #[cfg(test)]
        let test_client = terminal.test_client.take();
        let hops = crate::shell::hosts_sheet::saved_chain(&self.setup, &target);
        let options = self.first_options();
        #[cfg(test)]
        let dialed = self.shell.settle.dialed.clone();
        let work = cx.background_executor().spawn(async move {
            #[cfg(test)]
            if let Some(client) = test_client {
                let _ = dialed.set(options);
                return Ok(client);
            }
            #[cfg(all(target_os = "ios", target_abi = "sim"))]
            if std::env::var_os("YEBISU_TERMINAL_QA").is_some() {
                return if std::env::var_os("YEBISU_BOARD_QA").is_some() {
                    #[cfg(feature = "test-support")]
                    {
                        crate::p15_settings_view::entry_fixture_connect(
                            crate::p15_settings_view::entry_fixture_enabled(),
                            &target,
                            crate::mock_peer::connect_board,
                        )
                    }
                    #[cfg(not(feature = "test-support"))]
                    {
                        crate::mock_peer::connect_board()
                    }
                } else {
                    crate::mock_peer::connect()
                };
            }
            // Same P2 trust gate, through the saved route for a host with
            // jumps. The SSH bridge independently verifies pins again.
            // A routed host's failure names its jumps (C1.6).
            crate::shell::hosts_sheet::connect_scan::check(&target)?;
            let routed = |e: sheprd_client::Error| {
                crate::shell::hosts_sheet::connect_error(e, &hops, &target)
            };
            sheprd_client::connect(
                ConnectTarget::Ssh {
                    target: target.clone(),
                    session: "default".into(),
                },
                options,
            )
            .map_err(routed)
            .inspect(|_| crate::settings::key_memory::accepted(&target))
        });
        cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                let terminal = this.herdr1_terminal_mut(&host);
                if let Some(terminal) =
                    terminal.filter(|t| t.reconnect.current(&host, host_generation))
                {
                    terminal.link.install(generation, result);
                } else if let Ok(client) = result {
                    client.handle.disconnect();
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(crate) fn poll_terminal(&mut self, cx: &mut Context<Self>) {
        // #139: UIKit showed or hid the input mode indicator, which draws
        // no GPUI frame; ask for one so qa.state carries it (QA only).
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        input_mode_qa::poll(cx);
        // herdr-uikit's input receipts (Simulator QA only), before the
        // refresh so a moved counter is published by this poll.
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        crate::qa_ax::input::drain(&self.observation);
        // A qa.state counter or the mock peer moved: publish it (QA only).
        crate::qa_ax::refresh_if_wanted(cx);
        if self.terminal.typing_pulse.take_undrawn() {
            cx.notify();
        }
        // L66: Herdr's answer to where a pressed address ends.
        self.poll_link_resolve(cx);
        self.poll_url_card(cx);
        self.poll_resume_offer(cx);
        self.poll_paste_notice(std::time::Instant::now(), cx);
        self.poll_menu_paste(cx);
        let mut pending = self
            .board
            .hidden
            .iter()
            .filter(|(_, t)| t.reconnect_pending && !t.reconnect.suspended)
            .map(|(host, _)| host.clone())
            .collect::<Vec<_>>();
        if self.terminal.reconnect_pending
            && !self.terminal.reconnect.suspended
            && !self.terminal.core_mode
        {
            pending.push(self.terminal.reconnect.target.clone());
        }
        for host in pending {
            self.start_herdr1_connection(host, cx);
        }
        self.tell_shown_core();
        self.poll_hidden(cx);
        self.poll_removed_space(cx);
        self.poll_changed_core(cx);
        self.poll_core_redial(cx);
        self.poll_launch_restore(cx);
        for hidden in self.board.hidden.values_mut() {
            hidden.report_surface_focus(false);
        }
        self.sync_handoff();
        if self.terminal.reconnect.suspended {
            return;
        }
        if !self.terminal.open {
            self.terminal.report_surface_focus(false);
            // The Hosts list does not disconnect the current host. Keep draining its
            // reader exactly as a hidden host is, so a notification that arrives
            // while the terminal is closed is delivered now instead of aging out.
            if let Some(changed) = self.terminal.take_undrawn_update() {
                self.record_board(&self.terminal.reconnect.target, &self.terminal.live);
                if changed {
                    cx.notify();
                }
            }
            return;
        }
        self.thumb_follow();
        self.take_shown_output(cx);
        self.poll_second_press(cx);
        self.poll_loading(std::time::Instant::now(), cx);
    }

    /// Takes the newest state of the terminal on screen: every poll, and in
    /// between when its link says there is one (`output_wake.rs`).
    pub(crate) fn take_shown_output(&mut self, cx: &mut Context<Self>) {
        if self.terminal.reconnect.suspended || !self.terminal.open {
            return;
        }
        self.settle_copies();
        self.settle_clipboard_reads();
        if let Some(mut live) = self.terminal.link.take_update() {
            self.write_copies(&mut live, cx);
            let asks = std::mem::take(&mut live.clipboard_asks);
            self.terminal
                .input
                .sync(&live, self.terminal.link.generation, self.terminal.size);
            let earlier = std::mem::take(&mut self.terminal.live.notifications);
            live.notifications.follow(earlier);
            self.terminal.live = live;
            self.terminal.drawn = None;
            self.terminal.note_listed();
            crate::board::finish_navigation(&mut self.terminal);
            self.record_board(&self.terminal.reconnect.target, &self.terminal.live);
            self.answer_clipboard_reads(asks, cx);
            self.flush_terminal();
            cx.notify();
        } else if self.terminal.input.may_leave() {
            self.flush_terminal();
        }
    }
    pub(crate) fn terminal_paint_callback(
        &self,
        cx: &Context<Self>,
    ) -> impl FnOnce(gpui::Bounds<gpui::Pixels>, (), &mut gpui::Window, &mut gpui::App) + 'static + use<>
    {
        let input_entity = cx.entity();
        let entity = cx.entity();
        let generation = self.terminal.link.generation;
        let compact = self.terminal.compact;
        let selection = self.board.selection;
        move |bounds, _, window, cx| {
            // The canvas can extend past an ancestor's clip. Use the same
            // visible rectangle for the wire size, painting and input.
            let bounds = bounds.intersect(&window.content_mask().bounds);
            let (current, moved) = entity.update(cx,|this,cx| {
                    if !this.terminal.open || this.board.selection != selection || !this.terminal.link.current(generation) { return (false, false); }
                    this.shell.inbox.note_window(window.is_window_active());
                    let held = this.hold_resize(window, cx);
                    let (font_size,line_height) = this.terminal_font_metrics(window);
                    let face = this.terminal.font.face();
                    let search_highlights = this.find_highlights();
                    let search_highlight_count = search_highlights.len();
                    let search_receipt = this.find.as_ref().map(|bar|serde_json::json!({"query":bar.search.query,"state":format!("{:?}",bar.search.state),"result_revision":bar.search.result.as_ref().map(|r|r.content_revision),"current":bar.search.result.as_ref().and_then(|r|r.current),"pane":bar.search.scope.pane}));
                    // #139: GPUI can report the caret only when bounds_for_range answers.
                    let theme_key = this.theme_key();
                    let owns_text = !this.settings_modal && this.terminal_owns_text_input();
                    let keys_elsewhere = this.keys_elsewhere(window, cx);
                    let cursor_active = window.is_window_active() && this.terminal_focus.is_focused(window);
                    let lit = this.cursor_lit(cursor_active, cx);
                    let theme = this.terminal_theme();
                    let ground = theme.background;
                    let look = this.terminal_look;
                    let shadow = this.shell.panes.shadow;
                    let landing = this.grip_landing().map(|landing| landing.half);
                    let gripped = this.shell.panes.grip.as_ref();
                    let gripped = gripped.filter(|grip| grip.moving).map(|grip| grip.pane.clone());
                    let terminal = &mut this.terminal;
                    let (font_size, line_height) = terminal.drawn_font(bounds, (font_size, line_height), &face, window);
                    terminal.painter.frames.shadow = shadow;
                    terminal.painter.frames.held = gripped;
                    terminal.painter.frames.landing = landing;
                    terminal.painter.set_look(look, lit);
                    terminal.painter.set_appearance(font_size,line_height,theme);
                    terminal.painter.set_face_options(terminal.font.options());
                    terminal.painter.keys_elsewhere = keys_elsewhere;
                    terminal.painter.set_cursor_active(cursor_active);
                    let cell_width = terminal.painter.cell_width(&face,window,cx);
                    terminal.geometry = crate::input_geometry::InputGeometry::with_margin(bounds, cell_width, line_height, terminal.margin);
                    terminal.canvas_bounds = Some(bounds);
                    let shown = terminal.coherent_frame();
                    let retained = terminal.retained_frame(selection);
                    terminal.presentation.present(shown.as_ref().map(|(_, surface)| surface));
                    let panes = shown.as_ref().map_or_else(Vec::new, |(_, surface)| {
                        terminal.geometry.framed_panes(surface)
                    });
                    let viewport = terminal.viewport_size(&panes);
                    // The size this iPad asks for is its own, however small
                    // the computer's tab is drawn now.
                    let (viewport, (own_width, own_height)) = terminal.own_room(bounds, viewport);
                    let options = ConnectOptions {
                        surface_size: crate::terminal::viewport(f32::from(viewport.width),f32::from(viewport.height),own_width,own_height),
                        cell_width_px: (own_width*window.scale_factor()).round() as u32,
                        cell_height_px: (own_height*window.scale_factor()).round() as u32,
                    };
                    let (options, exact) = terminal.core_options(options, shown.is_some());
                    if viewport.width >= gpui::px(own_width)
                        && viewport.height >= gpui::px(own_height)
                    {
                        let resized = terminal.size != Some(options);
                        // A step of the app zoom or a moving window edge sends one size, once it settled.
                        // The Changes view only looks: its hidden keyboard resizes nothing.
                        let looks = this.text_scale.holds_resize() || this.shell.changes.is_open();
                        if exact && (!terminal.sized() || !(held || looks)) {
                            terminal.resize_if_ready(options);
                        }
                        if !held {
                            terminal.show_core();
                        }
                        if let Some((snapshot, surface)) = shown.as_ref()
                            && terminal.size == Some(options)
                        {
                            terminal.update_surface_focus(window.is_window_active(), resized, options, snapshot, surface);
                        }
                    }
                    terminal.input.guards_focus = !terminal.core_mode;
                    terminal.input.sync(&terminal.live, generation, terminal.size);
                    // A move while bounds_for_range cannot answer is not recorded, so
                    // the next frame that can answer reports it.
                    let moved = owns_text
                        && terminal.input.destination.is_some()
                        && terminal.input_indicator.moved(terminal.geometry.cursor(terminal.live.surface.as_deref()));
                    #[cfg(all(target_os = "ios", target_abi = "sim"))]
                    input_mode_qa::report(terminal, &face, window);
                    if let Some((snapshot, surface)) = shown.as_ref() {
                        let mut highlights = this.handoff.selection.as_ref()
                            .map(|selection| terminal.shape.highlights(selection, surface))
                            .unwrap_or_default();
                        highlights.extend(this.handoff.copy_mode.as_ref().and_then(|mode| mode.cursor(surface)));
                        highlights.extend(search_highlights);
                        let chip = this.shell.rename.chip(&snapshot.boot_id);
                        terminal.paint_surface((snapshot, surface), &panes, &highlights, &face, &chip, window, cx);
                        terminal.paint_link_hover(surface, &panes, window);
                        this.observation.record(serde_json::json!({"kind":"terminal","p13_search":search_receipt,"p13_highlights":search_highlight_count,"settings_modal":this.settings_modal,"theme":theme_key,"image_assets":terminal.live.surface_images.len(),"image_placements":surface.graphics.placements.len(),"host":terminal.reconnect.target,"pane":snapshot.focused_pane_id,"tab":snapshot.focused_tab_id,"tab_count":snapshot.tabs.iter().filter(|t|Some(&t.workspace_id)==snapshot.focused_workspace_id.as_ref()).count(),"pane_count":snapshot.panes.iter().filter(|p|Some(&p.tab_id)==snapshot.focused_tab_id.as_ref()).count(),"surface_marker":surface.frame.cells.first().map(|c|c.symbol.as_str()),"input_pane":terminal.input.destination.as_ref().and_then(|d|match &d.target { crate::terminal::InputTarget::Pane(id)=>Some(id), _=>None }),"generation":generation,"select_mode":this.handoff.select_mode,"selection_blocks_input":this.handoff.blocks_input(),"text_input_paused":terminal.input.requires_gesture(),"input_ready":terminal.input.ready,"boot":snapshot.boot_id,"projection":snapshot.revision,"surface":surface.surface_revision,"cols":surface.frame.width,"rows":surface.frame.height,"compact":compact,"cell_size":[options.cell_width_px,options.cell_height_px],"font_size":font_size,"line_height":line_height,"font_family":terminal.font.family,"marked":terminal.input.composition.text,"selected":[terminal.input.composition.selected.start,terminal.input.composition.selected.end],"viewport":[f32::from(bounds.size.width),f32::from(bounds.size.height)]}));
                        #[cfg(all(target_os = "ios", target_abi = "sim"))]
                        this.sh1_152_advance_e1_text(window, cx);
                    } else if let Some(frame) = retained.as_ref() {
                        terminal.paint_retained(frame, ground, &face, bounds, window, cx);
                    } else {
                        terminal.painter.release_images(window);
                    }
                    this.fit_hidden_terminals();
                    (true, moved)
                });
            if !current {
                return;
            }
            let focus = input_entity.read(cx).terminal_focus.clone();
            window.handle_input(
                &focus,
                crate::actions::herdr_keys::TerminalInputHandler::new(bounds, input_entity),
                cx,
            );
            if moved {
                entity.update(cx, |this, _| this.terminal.notify_cursor_moved(window));
            }
        }
    }
    pub(crate) fn render_terminal(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.listen_to_shown_output(window);
        if self.terminal.needs_focus && self.find.is_none() && !self.input_modal() {
            self.terminal_focus.focus(window, cx);
            self.terminal.needs_focus = false;
        }
        self.restore_pending_terminal_keys(window, cx);
        self.ask_for_page_forward(window, cx);
        // Submit once when an invalidated search hands focus back, again after
        // a NativeCallbackInFlight refusal, and again while the owner is busy
        // or moved (begin/complete_find_retirement); other refusals stay fenced.
        if self.find_handoff.needs_request && self.find.is_none() {
            self.refresh_terminal_input();
            self.request_find_retirement(window, cx);
        }
        self.enforce_pane_mode(window, cx);
        let too_small = self.render_too_small(window, cx);
        if !window.is_window_active() || too_small.is_some() {
            self.terminal.report_surface_focus(false);
        }
        if let Some(too_small) = too_small {
            if self.compact_window_at(window) {
                return self.shell_frame(too_small, window, cx);
            }
            return too_small;
        }
        let legacy = self.legacy_bands();
        let board_in_band = self.board_in_band();
        let core_band = self.core_controls_in_band();
        let compact = self.terminal.compact;
        let (font_size, line_height) = self.terminal_font_metrics(window);
        let label = format!(
            "{} {font_size}/{line_height}",
            if compact { "Compact" } else { "Standard" }
        );
        let status = self.terminal_status();
        // L66: after another app was in front, a held Command may be stale.
        self.terminal
            .link_hover
            .observe_active(window.is_window_active());
        #[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
        self.publish_link_targets();
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(crate::shell::style::color::BACKGROUND))
            .text_color(rgb(crate::shell::style::color::TEXT))
            .track_focus(&self.terminal_focus)
            .on_key_down(cx.listener(Self::terminal_key_down))
            .on_key_up(cx.listener(Self::terminal_key_up))
            // L66: on the focused terminal, where a hardware Command arrives.
            .on_modifiers_changed(
                cx.listener(|this, event, _, cx| this.terminal_modifiers_changed(event, cx)),
            )
            .when(legacy.toolbar, |view| {
                view.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(self.settings_button(cx))
                        .px_4()
                        .py_2()
                        .child(
                            div()
                                .id("terminal-back")
                                .px_4()
                                .py_2()
                                .bg(rgb(0x3b4252))
                                .child("Hosts")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    window.blur(cx);
                                    this.terminal.input.detach();
                                    this.handoff.cancel();
                                    this.board.selection = this.board.selection.wrapping_add(1);
                                    this.terminal.open = false;
                                    this.smoke_mode = false;
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .id("terminal-density")
                                .px_4()
                                .py_2()
                                .bg(rgb(0x3b4252))
                                .child(label)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.terminal.compact = !this.terminal.compact;
                                    this.terminal.font.size = None;
                                    this.toolbar_setting_changed(ToolbarSetting::Density, cx);
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .id("input-options")
                                .px_2()
                                .py_2()
                                .bg(rgb(0x3b4252))
                                .child("Input options")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.terminal.show_options ^= true;
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .id("reconnect")
                                .px_2()
                                .py_2()
                                .bg(rgb(0x3b4252))
                                .child("Reconnect")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if !this.terminal.live.connected
                                        && this.terminal.live.version_mismatch.get().is_none()
                                    {
                                        this.connect_terminal(cx);
                                    }
                                })),
                        )
                        .child(div().child(format!("P9 · {status}"))),
                )
            })
            .when(legacy.return_policy, |view| {
                view.child(
                    div()
                        .id("reconnect-policy")
                        .px_4()
                        .py_2()
                        .child(if self.terminal.reconnect.automatic {
                            "Return: Automatic"
                        } else {
                            "Return: Tap reconnect"
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.terminal.reconnect.automatic ^= true;
                            this.toolbar_setting_changed(ToolbarSetting::ReturnPolicy, cx);
                            cx.notify();
                        })),
                )
            })
            .when(
                board_in_band && !self.terminal.core_mode && !self.actions.board_hidden,
                |view| view.child(self.render_board(cx)),
            )
            .when(core_band && self.terminal.core_mode, |view| {
                view.child(self.render_core_controls(cx))
            })
            .when(legacy.input_options && self.terminal.show_options, |view| {
                view.child(self.input_options(cx))
            })
            .when(legacy.qa_controls, |view| {
                view.children(self.input_qa_controls(cx))
            })
            .when(legacy.handoff, |view| view.child(self.handoff_controls(cx)))
            .when(legacy.qa_controls, |view| {
                view.children(self.p13_qa_controls(cx))
                    .children(self.handoff_qa_controls(cx))
                    .children(self.native_edit_qa_controls(cx))
                    .children(self.edit_menu_qa_controls(cx))
                    .children(self.sh1_156_qa_controls(cx))
                    .children(self.sh1_152_controls(cx))
            })
            .child(
                div()
                    .id("terminal-input")
                    .debug_selector(|| "terminal-input".into())
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                            if this.find.is_some() {
                                return;
                            }
                            // A press outside an open link card only closes
                            // it; its release is taken too (option B).
                            // A Command press on the card's link is its button.
                            if !this.front_layers.covers(event.position, window)
                                && (this.url_card_press_again(event, window, cx)
                                    || this.url_card_outside_down(cx))
                            {
                                return;
                            }
                            // iPadOS treats a Control-click as a secondary click.
                            if crate::edit_menu_gestures::secondary_press(
                                event.button,
                                &event.modifiers,
                            ) {
                                this.secondary_click(event, window, cx);
                                return;
                            }
                            if !this.front_layers.covers(event.position, window) {
                                // L66: Command + press on a link opens it and
                                // reaches nothing else.
                                if this.command_press(event, window, cx) {
                                    return;
                                }
                                if !this.thumb_down(event) {
                                    this.terminal_press(event, window, cx);
                                }
                            }
                        }),
                    )
                    .on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                            this.secondary_click(event, window, cx);
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, event, _, cx| {
                        this.link_hover_move(event, cx);
                        this.tap_move(event);
                        this.pointer_moved(event, cx)
                    }))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        if !hovered {
                            this.link_hover_left(cx);
                        }
                    }))
                    .on_mouse_up(
                        gpui::MouseButton::Left,
                        cx.listener(|this, event: &gpui::MouseUpEvent, window, cx| {
                            if !this.url_card_outside_up() && !this.tap_up(event, window, cx) {
                                this.selection_up(window, cx);
                                this.second_press_released();
                                this.caret_click(event, cx);
                            }
                        }),
                    )
                    .on_mouse_up_out(
                        gpui::MouseButton::Left,
                        cx.listener(|this, event, window, cx| {
                            this.handoff.click = None;
                            if !this.url_card_outside_up() {
                                this.selection_up(window, cx);
                                this.second_press_released();
                                // The edit bar may cover the first rows by now.
                                this.caret_click(event, cx);
                            }
                        }),
                    )
                    .child(self.edit_menu_canvas(cx))
                    // Behind the wheel: it gets what the terminal leaves.
                    .child(crate::shell::swipe::coast_stop("terminal-coast"))
                    .child(self.terminal_wheel_canvas(cx))
                    .children(self.render_other_panes())
                    .children(self.jump_to_bottom_buttons(cx))
                    .children(self.loading_notice(cx))
                    .children(self.render_terminal_empty_state(cx))
                    // Last, so no other child's hitbox lies over it.
                    .children(crate::qa_ax::mark(
                        crate::qa_ax::ids::TERMINAL_INPUT,
                        TERMINAL_INPUT_LABEL,
                    ))
                    // It has no hitbox, and takes a press after the mark saw it.
                    .child(self.pane_grip_layer(cx)),
            )
            .into_any_element();
        self.shell_frame(body, window, cx)
    }
}

#[cfg(test)]
#[path = "terminal_view_tests.rs"]
mod tests;

#[cfg(not(all(target_os = "ios", target_abi = "sim")))]
impl Smoke {
    fn sh1_152_controls(&self, _: &mut Context<Self>) -> Option<AnyElement> {
        None
    }
}

#[cfg(test)]
#[path = "terminal_view_tests/design.rs"]
mod design_tests;

#[cfg(test)]
#[path = "terminal_view_tests/host_theme.rs"]
mod host_theme_tests;
#[cfg(test)]
#[path = "terminal_view_tests/loading.rs"]
mod loading_tests;
