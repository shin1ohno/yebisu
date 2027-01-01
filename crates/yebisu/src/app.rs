use crate::shell::text_size::TextPoints as _;
use crate::{input::Input, observation::Observation};
#[cfg(target_os = "ios")]
use gpui::App;
use gpui::{
    AnyElement, Context, Entity, FocusHandle, RenderImage, Window, canvas, div, img, prelude::*,
    rgb,
};
use std::{sync::Arc, time::Duration};

const TITLE: &str = "yebisu · GPUI 0.3.12 · P0";
/// The P0 tap control's text, also its QA accessibility label.
const P0_TAP_LABEL: &str = "Tap / type";

pub(crate) struct Smoke {
    pub(crate) find: Option<crate::find_view::FindBar>,
    pub(crate) find_handoff: crate::find::retirement::Handoff,
    /// A Find request the busy reader mailbox refused, submitted again from
    /// the next draw (find_view.rs `open_find`).
    pub(crate) find_open_retry: Option<crate::find_view::OpenRetry>,
    /// The search to repeat in the terminal chosen from the list of all matches.
    pub(crate) find_jump: Option<crate::find::everywhere::Jump>,
    pub(crate) forwards: crate::forwards::Forwards,
    /// The iPad's Background grace (`background_grace.rs`).
    pub(crate) grace: crate::background_grace::BackgroundGrace,
    pub(crate) copies: crate::terminal_view::copies::Copies,
    pub(crate) clipboard_reads: crate::terminal_view::ClipboardReads,
    /// The iPad app on a Mac, where a minimised window stays connected
    /// (`reconnect.rs`).
    pub(crate) on_mac: bool,
    /// A Mac's Background came and no Active since: the return asks again
    /// for hosts without a view (other Active phases only redial).
    pub(crate) minimised: bool,
    pub(crate) notifications: crate::notification_view::State,
    #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
    pub(crate) observer: crate::p11_observer::Harness,
    pub(crate) settings: Option<crate::settings::SettingsHost>,
    pub(crate) settings_modal: bool,
    #[cfg(any(target_os = "ios", test))]
    pub(crate) host_entry: crate::p15_settings_view::editor::Coordinator,
    #[cfg(any(target_os = "ios", test))]
    pub(crate) host_entry_field: Option<Entity<crate::p15_settings_view::field::PathField>>,
    #[cfg(any(target_os = "ios", test))]
    pub(crate) host_entry_subscription: Option<gpui::Subscription>,
    #[cfg(any(target_os = "ios", test))]
    pub(crate) host_entry_focus: Option<FocusHandle>,
    #[cfg(any(target_os = "ios", test))]
    pub(crate) host_entry_fence: Option<crate::p15_settings_view::publication::Fence>,
    #[cfg(any(target_os = "ios", test))]
    pub(crate) host_entry_generation: u64,
    #[cfg(any(target_os = "ios", test))]
    pub(crate) host_entry_invalid: bool,
    #[cfg(any(target_os = "ios", test))]
    pub(crate) host_entry_marked: bool,
    #[cfg(any(target_os = "ios", test))]
    pub(crate) host_entry_connected: bool,
    #[cfg(any(target_os = "ios", test))]
    pub(crate) host_entry_suspended: bool,
    #[cfg(any(target_os = "ios", test))]
    pub(crate) host_entry_diagnostic: Option<crate::host_settings::Error>,
    #[cfg(any(target_os = "ios", test))]
    pub(crate) host_entry_read_count: u64,
    pub(crate) settings_focus: FocusHandle,
    pub(crate) settings_shortcut: Option<gpui::Subscription>,
    pub(crate) settings_page: crate::settings_pages::Page,
    pub(crate) feedback: crate::settings_sheet::FeedbackState,
    pub(crate) settings_fonts: Vec<String>,
    pub(crate) settings_fonts_loading: bool,
    pub(crate) settings_family: crate::settings_sheet::FamilyPicker,
    pub(crate) key_ticket: Option<crate::settings::key_ops::Ticket>,
    pub(crate) local_theme: crate::theme_picker::Palette,
    pub(crate) host_theme: crate::theme_picker::ghostty::HostTheme,
    pub(crate) ghostty_import: crate::theme_picker::ghostty::read::Import,
    pub(crate) terminal_look: crate::settings::terminal_look::TerminalLook,
    pub(crate) text_scale: crate::text_scale::TextScaleState,
    pub(crate) look: crate::settings::look::Look,
    pub(crate) theme_import: crate::p15_settings_view::imported::ThemeImport,
    pub(crate) settings_error: Option<String>,
    pub(crate) focus: FocusHandle,
    pub(crate) terminal_focus: FocusHandle,
    pub(crate) input: Input,
    pub(crate) setup_input: Input,
    pub(crate) key: String,
    pub(crate) setup: crate::setup::Setup,
    pub(crate) smoke_mode: bool,
    pub(crate) terminal: crate::terminal_view::TerminalView,
    pub(crate) board: crate::board::Board,
    pub(crate) handoff: crate::handoff::Handoff,
    pub(crate) feel: crate::settings::feel::Feel,
    pub(crate) sidebar_look: crate::settings::sidebar_look::SidebarLook,
    pub(crate) motions: crate::motion::Motions,
    pub(crate) edit_menu: crate::edit_menu::EditMenu,
    #[cfg(all(target_os = "ios", target_abi = "sim"))]
    pub(crate) menu_qa: crate::edit_menu_qa_sh1_152::MenuQa,
    pub(crate) front_layers: crate::front_layer::FrontLayers,
    pub(crate) keep_awake: crate::keep_awake::KeepAwake,
    pub(crate) actions: crate::actions::Actions,
    pub(crate) native_menus: crate::native_menus::NativeMenus,
    #[cfg(all(target_os = "ios", target_abi = "sim"))]
    pub(crate) p12_qa: crate::native_menus_qa::MenuQa,
    pub(crate) retirement: crate::input_retirement::Retirement,
    /// The last `accepts_text_input` answer the diagnostics recorded.
    pub(crate) text_gate: crate::text_gate::Recorder,
    // SH1-157 per-stream state; the streams read it from Wave 1 on.
    #[allow(dead_code)]
    pub(crate) shell: crate::shell::ShellState,
    ticks: u64,
    pub(crate) taps: u64,
    image: Arc<RenderImage>,
    pub(crate) observation: Observation,
    #[cfg(all(target_os = "ios", not(target_abi = "sim")))]
    pub(crate) history_qa: Option<Arc<crate::history_device::HistoryQa>>,
    /// Cold-launch restore of what was open, and its record.
    pub(crate) launch: crate::launch_restore::LaunchRestore,
    /// Links other apps ask yebisu to open (`deep_link.rs`).
    pub(crate) deep_links: crate::deep_link::DeepLinks,
    pub(crate) paste_notice: Option<crate::paste_notice::PasteNotice>,
    /// Whether ended Herdr 2 links are dialed again on their own.
    pub(crate) redial: crate::core_redial::Policy,
    /// Wakes this window for the shown terminal's output.
    pub(crate) output: crate::output_wake::OutputWake,
    /// `follow_lifecycle`; ends with the view.
    _lifecycle_events: Option<gpui::Subscription>,
}

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
pub(crate) fn history_lifecycle(phase: gpui::AppLifecyclePhase) {
    if matches!(
        phase,
        gpui::AppLifecyclePhase::Background | gpui::AppLifecyclePhase::Disconnected
    ) && let Some(qa) = crate::history_device::current()
    {
        if let Err(error) =
            qa.record(serde_json::json!({"kind":"qa-background", "phase":format!("{phase:?}")}))
        {
            tracing::warn!(%error, "history background receipt failed");
        }
        crate::history_device::invalidate_reconnect(&qa.launch_id);
    }
}

impl Smoke {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let on_mac = crate::reconnect::on_mac();
        let mut pixels = image::RgbaImage::from_fn(32, 32, |x, y| {
            if (x / 8 + y / 8) % 2 == 0 {
                image::Rgba([235, 203, 139, 255])
            } else {
                image::Rgba([180, 142, 173, 255])
            }
        });
        // RenderImage uploads BGRA bytes; the source constants above are RGBA.
        for pixel in pixels.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        cx.spawn(async |weak, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if weak
                    .update(cx, |this, cx| {
                        this.ticks += 1;
                        crate::shell::swipe::motion::follow_reduce_motion(cx);
                        #[cfg(all(target_os = "ios", target_abi = "sim"))]
                        crate::animation_qa::sample(&this.observation);
                        // Simulator QA: a stalled main thread leaves a gap.
                        #[cfg(all(target_os = "ios", target_abi = "sim"))]
                        crate::qa_ax::input::heartbeat(&this.observation, this.ticks);
                        // Simulator QA (#277): split the keyboard on request.
                        #[cfg(all(target_os = "ios", target_abi = "sim"))]
                        crate::split_keyboard_qa::tick(
                            &this.observation,
                            this.shell.fit.keyboard_placement,
                        );
                        if this.smoke_mode {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(33))
                    .await;
                if weak
                    .update(cx, |this, cx| {
                        #[cfg(all(target_os = "ios", target_abi = "sim"))]
                        crate::animation_qa::sample_transitions(
                            &this.observation,
                            this.actions.palette.is_open(),
                        );
                        #[cfg(all(target_os = "ios", target_abi = "sim"))]
                        if this.p12_qa.deadline.is_some() {
                            cx.notify();
                        }
                        this.poll_settings(cx);
                        this.poll_find(cx);
                        #[cfg(any(target_os = "ios", test))]
                        this.poll_host_entry(cx);
                        this.poll_terminal(cx);
                        this.poll_deep_link(cx);
                        this.poll_forwards(cx);
                        this.poll_changes(cx);
                        this.poll_files_sheet(cx);
                        this.collect_notifications(cx);
                        this.poll_inbox(cx);
                        this.poll_compose(cx);
                        this.poll_pane_map(cx);
                        // After the polls, so it sees each host's latest status.
                        this.sync_keep_awake(cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            find: None,
            find_handoff: Default::default(),
            find_open_retry: None,
            find_jump: None,
            forwards: crate::forwards::Forwards::new(on_mac),
            grace: Default::default(),
            copies: Default::default(),
            clipboard_reads: Default::default(),
            on_mac,
            minimised: false,
            notifications: Default::default(),
            #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
            observer: Default::default(),
            settings: None,
            settings_modal: false,
            #[cfg(any(target_os = "ios", test))]
            host_entry: Default::default(),
            #[cfg(any(target_os = "ios", test))]
            host_entry_field: None,
            #[cfg(any(target_os = "ios", test))]
            host_entry_subscription: None,
            #[cfg(any(target_os = "ios", test))]
            host_entry_focus: None,
            #[cfg(any(target_os = "ios", test))]
            host_entry_fence: None,
            #[cfg(any(target_os = "ios", test))]
            host_entry_generation: 0,
            #[cfg(any(target_os = "ios", test))]
            host_entry_invalid: false,
            #[cfg(any(target_os = "ios", test))]
            host_entry_marked: false,
            #[cfg(any(target_os = "ios", test))]
            host_entry_connected: false,
            #[cfg(any(target_os = "ios", test))]
            host_entry_suspended: false,
            #[cfg(any(target_os = "ios", test))]
            host_entry_diagnostic: None,
            #[cfg(any(target_os = "ios", test))]
            host_entry_read_count: 0,
            settings_focus: cx.focus_handle(),
            settings_shortcut: None,
            settings_page: crate::settings_pages::Page::Fonts,
            feedback: Default::default(),
            settings_fonts: Vec::new(),
            settings_fonts_loading: false,
            settings_family: Default::default(),
            key_ticket: None,
            settings_error: None,
            local_theme: crate::theme_picker::Palette::default(),
            host_theme: Default::default(),
            ghostty_import: Default::default(),
            terminal_look: Default::default(),
            text_scale: Default::default(),
            look: Default::default(),
            theme_import: Default::default(),
            focus,
            terminal_focus: cx.focus_handle(),
            input: Input::default(),
            setup_input: Input::default(),
            key: String::new(),
            setup: crate::setup::Setup::default(),
            smoke_mode: std::env::var_os("YEBISU_SMOKE_OBSERVE").is_some(),
            terminal: Default::default(),
            board: Default::default(),
            actions: Default::default(),
            native_menus: Default::default(),
            retirement: Default::default(),
            text_gate: Default::default(),
            shell: Default::default(),
            handoff: crate::handoff::Handoff {
                drag_select: crate::qa_ax::launch_drag_select(),
                ..Default::default()
            },
            feel: Default::default(),
            sidebar_look: Default::default(),
            motions: Default::default(),
            edit_menu: Default::default(),
            #[cfg(all(target_os = "ios", target_abi = "sim"))]
            menu_qa: Default::default(),
            #[cfg(all(target_os = "ios", target_abi = "sim"))]
            p12_qa: Default::default(),
            front_layers: Default::default(),
            keep_awake: Default::default(),
            ticks: 0,
            taps: 0,
            image: Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])),
            observation: Observation::new(),
            #[cfg(all(target_os = "ios", not(target_abi = "sim")))]
            history_qa: None,
            launch: Default::default(),
            deep_links: Default::default(),
            paste_notice: None,
            redial: Default::default(),
            output: crate::output_wake::OutputWake::new(cx),
            _lifecycle_events: None,
        }
    }

    /// Answers the app's lifecycle phases for as long as this view lives. The
    /// view keeps the subscription, so a closed window's view answers none
    /// after a new window has taken its place.
    pub(crate) fn follow_lifecycle(&mut self, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        self._lifecycle_events = Some(cx.on_app_lifecycle(move |phase, cx| {
            #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
            history_lifecycle(phase);
            let _ = weak.update(cx, |this, cx| {
                if matches!(
                    phase,
                    gpui::AppLifecyclePhase::Inactive
                        | gpui::AppLifecyclePhase::Background
                        | gpui::AppLifecyclePhase::Disconnected
                ) {
                    this.host_entry_suspended = true;
                    this.retire_host_entry(cx);
                    // Not when only inactive: the question for the microphone
                    // makes the app inactive too.
                    if phase != gpui::AppLifecyclePhase::Inactive {
                        this.pause_compose(cx);
                    }
                } else {
                    this.host_entry_suspended = false;
                }
                crate::motion::follow_system(cx);
                this.lifecycle(phase, cx)
            });
        }));
    }
}

impl Render for Smoke {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Simulator QA (palette idle probe): renders per second after a palette close.
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        crate::animation_qa::count_render();
        #[cfg(any(target_os = "ios", test))]
        self.reconcile_host_entry(cx);
        self.sync_text_scale(window);
        self.look.apply_to_frame();
        self.install_text_scale_keys(window, cx);
        self.install_settings_shortcut(window, cx);
        self.install_agent_keys(window, cx);
        #[cfg(target_os = "ios")]
        self.bind_text_retirement(window, cx);
        // #229: where the keyboard is, and the terminal keys on its bar.
        self.sync_keyboard_keys(window, cx);
        // A draw has begun: a retired search field is no longer GPUI's input
        // handler, so it stops forwarding (find/field.rs).
        self.find_handoff.frames = self.find_handoff.frames.wrapping_add(1);
        self.actions.palette.frames = self.actions.palette.frames.wrapping_add(1);
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        self.p12_tick(window, cx);
        self.front_layers.clear();
        self.motions.clear();
        if self.edit_menu.activation.is_none() {
            self.edit_menu.activation =
                Some(cx.observe_window_activation(window, |this, window, _| {
                    this.shell.inbox.note_window(window.is_window_active());
                    if !window.is_window_active() {
                        this.drop_closing_press();
                        this.actions.host_keys.clear_press();
                        this.dismiss_edit_menu(window);
                        // Before any late callback: a link card never
                        // outlives the scene's activity (option B).
                        this.revoke_url_card(None);
                    }
                }));
        }
        self.prepare_new_space(window, cx);
        self.schedule_find_open_retry(window, cx);
        self.schedule_page_retry(window, cx);
        self.schedule_find_jump(window, cx);
        self.reconcile_palette(window, cx);
        self.prepare_close_question(window, cx);
        // Check the selection against the frame this draw shows before the
        // edit bar is built for it. publish_native_edits checks it again
        // after the screen; a selection it ended there left the bar drawn
        // with nothing to act on, and nothing asked for another frame.
        self.sync_handoff();
        self.sync_mod_panels(window);
        self.settle_host_keys(window);
        self.note_shown_tab();
        let rendered = self.render_screen(window, cx);
        self.publish_native_edits(window);
        let screen = div()
            .relative()
            .size_full()
            .child(rendered)
            .child(self.render_notification(window, cx))
            .children(self.render_paste_notice(window, cx))
            .children(self.render_palette(window, cx))
            .children(self.render_hosts_sheet(window, cx))
            .children(self.render_forward_sheet(window, cx))
            .children(self.render_changes(window, cx))
            .children(self.render_prompt(window, cx))
            .children(self.render_files_sheet(window, cx))
            .children(self.render_mods_overlay(window, cx))
            .children(self.render_new_space(cx))
            .children(self.render_close_picker(cx))
            .children(self.render_close_question(cx))
            .children(self.render_pane_map(window, cx))
            .children(self.render_compose(window, cx))
            .into_any_element();
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        let screen = div()
            .relative()
            .size_full()
            .child(screen)
            .children(self.p12_qa_controls(cx))
            .into_any_element();
        self.install_native_menus(window, cx);
        // Every root below draws unsized text at the canvas body size
        // (shell/style.rs), not GPUI's 16; sized text keeps its own size.
        let root_text = crate::shell::style::text::BASE;
        let screen = div()
            .size_full()
            .text_points(root_text)
            .on_action(cx.listener(Self::native_command_action))
            // Before any handler: a close pressed now notes itself after this.
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.note_person()))
            .capture_key_down(cx.listener(|this, event, window, cx| {
                this.note_person();
                this.compose_key_down(event, window, cx);
            }))
            // Whatever has the focus: Option held numbers the agents (#890).
            .on_modifiers_changed(cx.listener(|this, event, _, cx| this.option_changed(event, cx)))
            // A mouse's side buttons, before anything under the pointer.
            .capture_any_mouse_down(cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                if this.side_button(event.button, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_any_mouse_up(cx.listener(|_, event: &gpui::MouseUpEvent, _, cx| {
                if let gpui::MouseButton::Navigate(_) = event.button {
                    cx.stop_propagation();
                }
            }))
            // First, so that it sees a press before what is on the screen.
            .child(self.link_repeats(cx))
            .child(screen)
            // QA accessibility layer: qa.state from the first frame (qa_ax.rs).
            .children(self.qa_ax_root(cx))
            .into_any_element();
        if self.settings_modal {
            let sheet = self.render_settings_sheet(window, cx);
            // The P12 modal fixture's panel stays above the sheet, so the
            // step that closes Settings and the tap that closes the OS menu
            // remain reachable (native_menus_qa.rs).
            #[cfg(all(target_os = "ios", target_abi = "sim"))]
            let panel = self.p12_modal_panel(cx);
            #[cfg(not(all(target_os = "ios", target_abi = "sim")))]
            let panel: Option<AnyElement> = None;
            return div()
                .relative()
                .size_full()
                .text_points(root_text)
                .child(screen)
                .child(sheet)
                .children(panel)
                .into_any_element();
        }
        let Some(error) = self.settings_error.as_ref() else {
            return screen;
        };
        div()
            .size_full()
            .relative()
            .text_points(root_text)
            .child(screen)
            .child(
                div()
                    .id("settings-error")
                    .occlude()
                    .debug_selector(|| "settings-error".into())
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .child(crate::front_layer::front_layer(
                        div()
                            .p_3()
                            .bg(rgb(0x3b4252))
                            .text_color(rgb(0xeceff4))
                            .child(format!("Settings: {error}"))
                            .into_any_element(),
                        self.front_layers.clone(),
                    )),
            )
            .into_any_element()
    }
}
impl Smoke {
    fn render_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.terminal.open {
            return self.render_terminal(window, cx);
        }
        if !self.smoke_mode {
            // The first-run frame draws whenever no terminal is open (SH1-157 L7);
            // the full-page Keys and hosts screen is gone.
            return self
                .render_first_run(window, cx)
                .unwrap_or_else(|| div().into_any_element());
        }
        let entity = cx.entity();
        let input_entity = entity.clone();
        div()
            .id("smoke")
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .items_center()
            .gap_4()
            .bg(rgb(0x2e3440))
            .text_color(rgb(0xeceff4))
            .text_xl()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                this.key = format!("{:?}", event.keystroke);
                cx.notify();
            }))
            .child(region(
                "text",
                div().text_3xl().child(TITLE).into_any_element(),
                entity.clone(),
            ))
            .child(
                div()
                    .font_family("SauceCodePro Nerd Font Mono")
                    .child("Nerd Font: \u{f120}  日本語  🦀"),
            )
            .child(region(
                "quad",
                div()
                    .id("quad")
                    .w_64()
                    .h_16()
                    .flex()
                    .justify_center()
                    .items_center()
                    .bg(rgb(0x88c0d0))
                    .text_color(rgb(0x2e3440))
                    .border_4()
                    .border_color(rgb(0xa3be8c))
                    .rounded_xl()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.taps += 1;
                        this.focus.focus(window, cx);
                        window.request_virtual_keyboard();
                        eprintln!("yebisu input click taps={}", this.taps);
                        cx.notify();
                    }))
                    .child(format!("{P0_TAP_LABEL} · {}", self.taps))
                    .children(crate::qa_ax::mark(crate::qa_ax::ids::P0_TAP, P0_TAP_LABEL))
                    .into_any_element(),
                entity.clone(),
            ))
            .child(
                div()
                    .underline()
                    .child(format!("Async counter: {}", self.ticks)),
            )
            .child(region(
                "image",
                img(self.image.clone()).w_24().h_24().into_any_element(),
                entity.clone(),
            ))
            .child(region(
                "input",
                div()
                    .w_96()
                    .h_12()
                    .relative()
                    .bg(rgb(0x3b4252))
                    .child(self.input.text.clone())
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, cx| {
                                let focus = input_entity.read(cx).focus.clone();
                                window.handle_input(
                                    &focus,
                                    gpui::ElementInputHandler::new(bounds, input_entity),
                                    cx,
                                );
                            },
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .into_any_element(),
                entity.clone(),
            ))
            .child(format!("Marked: {:?}", self.input.marked))
            .child(format!("KeyDown: {}", self.key))
            .child(
                div()
                    .id("setup-back")
                    .child("Keys and hosts")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.smoke_mode = false;
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
}

// Paint receipts describe the same region that the pixel oracle samples.
fn region(name: &'static str, content: AnyElement, view: Entity<Smoke>) -> impl IntoElement {
    div().relative().child(content).child(canvas(|_, _, _| (), move |bounds, _, window, cx| {
        let state = view.read(cx);
        let viewport = window.viewport_size();
        state.observation.record(serde_json::json!({
            "kind": "paint", "region": name,
            "bounds": [f32::from(bounds.origin.x), f32::from(bounds.origin.y), f32::from(bounds.size.width), f32::from(bounds.size.height)],
            "viewport": [f32::from(viewport.width), f32::from(viewport.height)],
            "ticks": state.ticks, "input": state.input.text, "marked": state.input.marked,
            "title": TITLE
        }));
    }).absolute().top_0().left_0().size_full())
}

#[cfg(target_os = "ios")]
pub(crate) fn run() {
    #[cfg(not(target_abi = "sim"))]
    if let Err(error) = crate::history_device::start_requested(
        std::env::var_os("YEBISU_HISTORY_QA").as_deref(),
        crate::history_device::HistoryQa::start,
    ) {
        eprintln!("{error}");
        return;
    }
    #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
    if crate::p11_observer::capture::start().is_err() {
        return; // A requested capture that failed cannot run QA.
    }
    #[cfg(all(target_os = "ios", target_abi = "sim"))]
    if let Err(error) = crate::qa_stderr::start() {
        // The checks fail on a missing app-stderr.log, so this is not silent.
        eprintln!("yebisu QA stderr capture failed: {error}");
    }
    if let Err(error) = crate::diagnostics::init() {
        eprintln!("yebisu diagnostics initialization failed: {error}");
    }
    let application = herdr_uikit::application();
    // On a Mac the process outlives its last window, and a click on the Dock
    // icon then connects a scene that stays empty unless a window is opened
    // here. With a window open the app is only brought forward.
    application.on_reopen(|cx| {
        if cx.windows().is_empty() {
            open_main_window(cx);
        }
    });
    let links = crate::deep_link::Inbox::default();
    let arriving = links.clone();
    if crate::deep_link::REGISTERED {
        application.on_open_urls(move |urls| arriving.put(urls));
    }
    application.run(|cx: &mut App| {
        cx.set_global(links);
        // Once per process: every call adds a global listener (not in render).
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        crate::qa_ax::input::register_global(cx);
        open_main_window(cx);
    });
}

/// Opens the app's window with a new view: at launch, and again when the user
/// opens the app after its last window closed. What must happen once per
/// process stays in `run`.
#[cfg(target_os = "ios")]
fn open_main_window(cx: &mut App) {
    match cx.open_window(crate::window_title::window_options(), |window, cx| {
        let entity = cx.new(Smoke::new);
        let notification_owner = entity.downgrade();
        cx.on_system_notification_response(move |response, cx| {
            let _ = notification_owner.update(cx, |this, cx| {
                this.open_notification(&response.tag, response.action_id.is_some(), cx)
            });
        });
        let links = cx.try_global::<crate::deep_link::Inbox>().cloned();
        entity.update(cx, |this, _| this.deep_links.receive(links));
        entity.update(cx, Smoke::follow_lifecycle);
        entity.update(cx, |this, cx| {
            #[cfg(not(target_abi = "sim"))]
            {
                let history_qa = crate::history_device::active().cloned();
                crate::history_device::seed_selected_session(
                    &mut this.shell.herdr2,
                    history_qa.as_ref().map(|qa| &qa.manifest),
                );
                this.history_qa = history_qa;
            }
            #[cfg(target_abi = "sim")]
            if std::env::var_os("YEBISU_P12_QA").is_some() {
                // This fixture never loads saved hosts/settings or accesses keys.
                return;
            }
            #[cfg(all(target_abi = "sim", feature = "test-support"))]
            if crate::offline_doc_qa::enabled() || crate::palette::qa::fixture_kind().is_some() {
                return;
            }
            #[cfg(all(target_abi = "sim", feature = "test-support"))]
            if crate::p15_settings_view::entry_fixture_enabled() {
                let Some(root) = crate::p15_settings_view::settings_root() else {
                    this.settings_error = Some("Entry fixture storage unavailable".into());
                    return;
                };
                match crate::settings::SettingsHost::open(root.clone()) {
                    Ok(settings) => this.settings = Some(settings),
                    Err(_) => {
                        this.settings_error = Some("Entry fixture settings unavailable".into());
                        return;
                    }
                }
                let work = cx.background_executor().spawn(async move {
                    let store = crate::hosts::Store { root };
                    store.save_with_name(crate::p15_settings_view::ENTRY_ALPHA, None)?;
                    store.save_with_name(crate::p15_settings_view::ENTRY_BETA, None)?;
                    Ok::<_, crate::Error>(())
                });
                cx.spawn(async move |weak, cx| {
                    let seeded = work.await;
                    let _ = weak.update(cx, |this, cx| {
                        if seeded.is_ok() {
                            this.setup.hosts = vec![
                                crate::p15_settings_view::ENTRY_ALPHA.into(),
                                crate::p15_settings_view::ENTRY_BETA.into(),
                            ];
                            this.setup.loaded = true;
                        } else {
                            this.settings_error = Some("Entry fixture hosts unavailable".into());
                        }
                        cx.notify();
                    });
                })
                .detach();
                return;
            }
            this.start_settings(cx);
            this.query_notification_permission();
            this.read_first_run(cx);
            this.read_hidden_spaces(cx);
            this.start_job(crate::setup::Job::Load, cx);
            #[cfg(target_abi = "sim")]
            this.start_launch_restore(cx);
            #[cfg(not(target_abi = "sim"))]
            if crate::history_device::restore_allowed(this.history_qa.is_some()) {
                this.start_launch_restore(cx);
            }
        });
        #[cfg(all(target_abi = "sim", feature = "test-support"))]
        let palette_fixture = entity.update(cx, crate::palette::qa::launch_fixture);
        #[cfg(all(target_abi = "sim", not(feature = "test-support")))]
        let palette_fixture = false;
        #[cfg(target_abi = "sim")]
        if !palette_fixture && std::env::var_os("YEBISU_TERMINAL_QA").is_some() && {
            #[cfg(feature = "test-support")]
            {
                !crate::offline_doc_qa::enabled()
            }
            #[cfg(not(feature = "test-support"))]
            {
                true
            }
        } {
            entity.update(cx, |this, cx| {
                #[cfg(feature = "test-support")]
                if crate::p15_settings_view::entry_fixture_enabled() {
                    this.terminal
                        .reconnect
                        .begin(crate::p15_settings_view::ENTRY_ALPHA.into());
                    let generation = this.terminal.link.reset();
                    this.terminal
                        .link
                        .install(generation, crate::mock_peer::connect_board());
                    this.terminal.open = true;
                    this.terminal.needs_focus = true;
                    this.start_host_connection(crate::p15_settings_view::ENTRY_BETA.into(), cx);
                    cx.notify();
                    return;
                }
                this.terminal.reconnect.begin("qa@private-peer".into());
                let generation = this.terminal.link.reset();
                if std::env::var_os("YEBISU_P12_QA").is_some() {
                    match crate::mock_peer::connect_p12() {
                        Ok((client, gate)) => {
                            this.p12_qa.gate = Some(gate);
                            this.terminal.link.install(generation, Ok(client));
                        }
                        Err(error) => this.terminal.link.install(generation, Err(error)),
                    }
                } else if std::env::var_os("YEBISU_P13_QA").is_some() {
                    this.terminal
                        .link
                        .install(generation, crate::find::peer::connect_fixture());
                    this.actions.board_hidden = true;
                } else {
                    this.terminal
                        .link
                        .install(generation, crate::mock_peer::connect());
                }
                this.terminal.open = true;
                this.terminal.needs_focus = true;
                if std::env::var_os("YEBISU_BOARD_QA").is_some() {
                    this.terminal.link.reset();
                    this.terminal.reconnect.begin("qa-alpha".into());
                    let generation = this.terminal.link.generation;
                    this.terminal
                        .link
                        .install(generation, crate::mock_peer::connect_board());
                    this.start_host_connection("qa-beta".into(), cx);
                }
                cx.notify();
            });
        }
        #[cfg(target_abi = "sim")]
        if !palette_fixture && std::env::var_os("YEBISU_CORE_QA").is_some() {
            entity.update(cx, |this, cx| {
                #[cfg(feature = "test-support")]
                if crate::offline_doc_qa::enabled() {
                    crate::offline_doc_qa::launch(this, cx);
                    return;
                }
                this.setup.busy = false;
                this.setup_input.set_text("qa@private-core".into());
                this.connect_core(cx);
            });
        }
        let focus = entity.read(cx).focus.clone();
        focus.focus(window, cx);
        crate::motion::follow_system(cx);
        let motions = entity.read(cx).motions.clone();
        cx.new(|cx| crate::motion::MotionRoot::new(entity.into(), motions, cx))
    }) {
        Ok(_) => {
            crate::diagnostics::record("window_opened");
            eprintln!("yebisu GPUI window opened");
        }
        Err(error) => {
            crate::diagnostics::record("window_error");
            eprintln!("yebisu window error: {error:#}");
            cx.quit();
        }
    }
}

#[cfg(test)]
#[path = "reopen_tests.rs"]
mod reopen_tests;
