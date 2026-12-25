//! What the core asks the app to do.
use super::{keymap::AppCommand, wire, world::field};
use crate::{app::Smoke, input_target::Target};
use gpui::{ClipboardItem, Context, Window};
use sheprd_client::protocol::ClientPaneInputEvent;
use yebisu_input::{Effect, FieldEvent, FieldId, Item, Phase, Why};

pub(super) type Effects = Vec<Effect<Target, AppCommand>>;

impl Smoke {
    /// Carries `effects` out in order. What needs a window waits without one.
    pub(super) fn carry_out(
        &mut self,
        effects: Effects,
        mut window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let waited = match window {
            Some(_) => std::mem::take(&mut self.input_port.later),
            None => Effects::new(),
        };
        if waited.is_empty() && effects.is_empty() {
            return;
        }
        cx.notify();
        for effect in waited.into_iter().chain(effects) {
            match (effect, window.as_deref_mut()) {
                (Effect::Send(target, item), _) => self.deliver(&target, item, cx),
                (Effect::Copy(text), _) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
                (Effect::EndSelection, _) => self.handoff.resume_typing(),
                (Effect::Refused(why), _) => self.refuse_input(why),
                (Effect::Run(command, _), Some(window)) => {
                    self.run_app_command(command, window, cx);
                    self.sync_input(Some(window), cx);
                }
                (Effect::Field(id, event), Some(window)) => {
                    self.field_event(id, event, window, cx);
                }
                (Effect::AskQuiet, Some(window)) => self.ask_quiet(window, cx),
                (Effect::AskTold, Some(window)) => Self::ask_told(window, cx),
                (
                    effect @ (Effect::Run(..)
                    | Effect::Field(..)
                    | Effect::AskQuiet
                    | Effect::AskTold),
                    None,
                ) => self.input_port.later.push(effect),
            }
        }
    }

    /// Hands one item to its terminal, shown or not.
    fn deliver(&mut self, target: &Target, item: Item, cx: &mut Context<Self>) {
        let event = match item {
            Item::Text(text) => ClientPaneInputEvent::TextCommit(text),
            Item::Key(stroke, phase) => {
                // Only a program that asked for releases gets one.
                let tracked = phase == Phase::Release || self.reports_all(target);
                match wire::key(&stroke, phase, tracked) {
                    Some(event) => event,
                    None => return,
                }
            }
            Item::Paste(id) => return self.deliver_paste(target, id, cx),
        };
        self.send_event(target, event);
    }

    pub(super) fn send_event(&mut self, target: &Target, event: ClientPaneInputEvent) {
        let typed = crate::input_target::typed(&event);
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        let receipt = receipt(target, &event);
        match self.send_input(target, event) {
            Ok(()) => {
                #[cfg(all(target_os = "ios", target_abi = "sim"))]
                self.observation.record(receipt);
            }
            Err(why) if typed => self.refuse_input(why),
            Err(_) => {}
        }
    }

    fn reports_all(&mut self, target: &Target) -> bool {
        self.board
            .terminals(&self.terminal)
            .find(|view| view.link.current(target.generation))
            .is_some_and(|view| view.live.keyboard_report_all)
    }

    /// Something typed reached no place: the person is told and it is
    /// counted, never with what it was.
    pub(super) fn refuse_input(&mut self, why: Why) {
        self.show_refused(why);
        self.note_refusal_in_palette();
        self.observation
            .record(serde_json::json!({"kind": "input-dropped", "reason": why.code()}));
        self.forget_refused_pastes();
    }

    fn run_app_command(
        &mut self,
        command: AppCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            AppCommand::Catalog { command, herdr } => {
                self.run_key_command(command, herdr, window, cx);
            }
            AppCommand::CloseLinkCard => self.close_url_card(cx),
            AppCommand::CloseNewSpace => self.close_new_space(window, cx),
            AppCommand::ClosePalette => self.close_palette_for(window, cx, "keyboard"),
            AppCommand::CloseSettings => self.settings_escape(window, cx),
            AppCommand::Copy { one_line: true } => self.copy_selection_as_one_line(cx),
            AppCommand::Copy { one_line: false } => self.copy_selection(cx),
            AppCommand::DismissRename => self.dismiss_ended_rename(),
            AppCommand::OpenSettings => self.begin_settings_modal(window, cx),
            AppCommand::Palette => {
                if let Err(error) =
                    self.toggle_palette_from(window, cx, crate::palette::Entry::Keyboard)
                {
                    self.terminal.live.status = error.to_string();
                }
            }
            AppCommand::Paste { image } => self.start_paste(image, cx),
            AppCommand::Zoom(step) => self.text_scale_key(step, cx),
        }
    }

    /// What a key or a text did in a field, for the surface that owns it.
    pub(super) fn field_event(
        &mut self,
        id: FieldId,
        event: FieldEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event == FieldEvent::Paste {
            return self.paste_into_field(id, window, cx);
        }
        match (id, event) {
            (field::FIND, _) => self.find_field_event(event, window, cx),
            (field::PALETTE, _) => self.palette_field_event(event, window, cx),
            (field::SEARCH, _) => self.search_field_event(event, window, cx),
            (field::HOST, FieldEvent::Changed) => self.host_field_changed(),
            (field::SMOKE, FieldEvent::Changed) => self.record_field(id),
            _ => {}
        }
    }

    pub(crate) fn record_field(&self, id: FieldId) {
        if let Some(document) = self.input_port.core.field(id) {
            self.observation.record(serde_json::json!({
                "kind": "input", "input": document.text(), "marked": document.marked()
            }));
        }
    }

    /// The clipboard into a field: one line, without the line break a copied
    /// line often ends with.
    fn paste_into_field(&mut self, id: FieldId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let line = text.trim_end_matches(['\r', '\n']);
        let effects = self.input_port.core.paste_text(id, line);
        self.carry_out(effects, Some(window), cx);
    }

    /// `Core::quiet` once UIKit delivered the text of every press so far. A
    /// foreground task is a block of its own on the main queue; between two
    /// `update`s it holds nothing of the app, so the callbacks can enter it.
    /// On a Mac the text comes from blocks on that queue, in order.
    fn ask_quiet(&self, window: &Window, cx: &mut Context<Self>) {
        let on_mac = self.on_mac;
        cx.spawn_in(window, async move |this, cx| {
            if !on_mac {
                super::drain::pending_text(cx);
            }
            this.update_in(cx, |this, window, cx| {
                let effects = this.with_core(|core, keys| core.quiet(keys));
                this.carry_out(effects, Some(window), cx);
            })
            .ok();
        })
        .detach();
    }

    /// `Core::told` once UIKit heard that the text changed. herdr-uikit
    /// compares the text after the next frame and tells UIKit from the run
    /// loop, so the frame after that one is the first that is surely later.
    fn ask_told(window: &Window, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |window, cx| {
                window
                    .spawn(cx, async move |cx| {
                        weak.update(cx, |this, _| this.input_port.core.told()).ok();
                    })
                    .detach();
            });
        });
    }
}

/// Simulator QA: what left for a terminal, without its text.
#[cfg(all(target_os = "ios", target_abi = "sim"))]
fn receipt(target: &Target, event: &ClientPaneInputEvent) -> serde_json::Value {
    use crate::terminal::InputTarget;
    let (InputTarget::Pane(id) | InputTarget::Popup(id)) = &target.target;
    let variant = match event {
        ClientPaneInputEvent::Paste(_) => "Paste",
        ClientPaneInputEvent::Key { .. } => "Key",
        ClientPaneInputEvent::TextCommit(_) => "TextCommit",
        ClientPaneInputEvent::Mouse { .. } => "Mouse",
    };
    serde_json::json!({"kind": "terminal-input", "variant": variant, "terminal": id})
}
