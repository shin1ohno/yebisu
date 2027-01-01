//! What the core asks the app to do.
use super::{keymap::AppCommand, wire, world::field};
use crate::{app::Smoke, input_target::Target};
use gpui::{ClipboardItem, Context, Window};
use sheprd_client::protocol::ClientPaneInputEvent;
use yebisu_input::{Effect, FieldEvent, FieldId, Item, Phase, Why};

pub(super) type Effects = Vec<Effect<Target, AppCommand>>;

impl Smoke {
    /// Carries `effects` out in order. Without a window what needs one waits
    /// for the next event or frame, or for the end of this turn.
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
            if let Effect::Send(target, Item::Key(stroke, Phase::Release)) = &effect
                && !self.input_port.releases.owes(target, &stroke.key)
            {
                continue;
            }
            #[cfg(test)]
            if let Some(log) = &mut self.input_port.log {
                log.push(effect.clone());
                if effect == Effect::AskQuiet {
                    continue;
                }
            }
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
                (Effect::AskQuiet, Some(window)) => Self::ask_quiet(window, cx),
                (effect @ (Effect::Run(..) | Effect::Field(..) | Effect::AskQuiet), None) => {
                    self.input_port.later.push(effect)
                }
            }
        }
        self.publish_pastes(cx);
        if window.is_none() && !self.input_port.later.is_empty() {
            self.carry_out_later(cx);
        }
    }

    fn carry_out_later(&self, cx: &mut Context<Self>) {
        let Some(window) = self.input_port.window else {
            return;
        };
        cx.spawn(async move |this, cx| {
            window
                .update(cx, |_, window, cx| {
                    this.update(cx, |this, cx| {
                        this.carry_out(Effects::new(), Some(window), cx);
                    })
                })
                .ok();
        })
        .detach();
    }

    /// Hands one item to its terminal, shown or not.
    fn deliver(&mut self, target: &Target, item: Item, cx: &mut Context<Self>) {
        let event = match item {
            Item::Text(text) => ClientPaneInputEvent::TextCommit(text),
            Item::Key(stroke, phase) => {
                // Only a program that asked for releases gets one, and the
                // host keeps a press until then.
                let asked = phase == Phase::Press && self.reports_all(target);
                let releases = &mut self.input_port.releases;
                let tracked = releases.tracks(target, &stroke.key, phase, asked);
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
                if typed {
                    self.input_port.refused.end_run();
                }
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
        if why == Why::FieldRefused && self.field_takes_text(field::SETTINGS_PATH) {
            self.refuse_host_entry_input();
        }
        self.observation
            .record(serde_json::json!({"kind": "input-dropped", "reason": why.code()}));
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
        if event == FieldEvent::Changed {
            self.input_port.refused.end_run();
        }
        match (id, event) {
            (field::FIND, _) => self.find_field_event(event, window, cx),
            (field::PALETTE, _) => self.palette_field_event(event, window, cx),
            (field::SEARCH, _) => self.search_field_event(event, window, cx),
            (field::HOST, FieldEvent::Changed) => self.host_field_changed(),
            (field::HOST_OPTIONS | field::HOST_ET | field::HOST_NAME, event) => {
                self.host_field_event(id, event, window);
            }
            (field::PORT, event) => self.port_field_event(event, window, cx),
            (field::RENAME, event) => self.rename_field_event(event, window, cx),
            (field::SETTINGS_PATH, event) => self.host_entry_event(event, window),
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

    /// The clipboard into a field: one line, or nothing and a notice.
    fn paste_into_field(&mut self, id: FieldId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let effects = self.input_port.core.paste_text(id, &text);
        self.carry_out(effects, Some(window), cx);
    }

    /// The middle of the block. A command that waited can open a surface, and
    /// the core has to know of it before UIKit is told of the new document.
    pub(super) fn input_quiet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let effects = self.with_core(|core, keys| core.quiet(keys));
        self.carry_out(effects, Some(window), cx);
        self.sync_input(Some(window), cx);
    }

    /// Runs `quiet_block` outside every borrow: from the main queue, or at the
    /// start of the next key or touch if that comes first. After a stall UIKit
    /// delivers what waited back to back, and the key behind a shortcut belongs
    /// to the new place only if UIKit was told of it before.
    fn ask_quiet(window: &Window, cx: &mut Context<Self>) {
        #[cfg(all(target_os = "ios", not(test)))]
        {
            let this = cx.weak_entity();
            let mut cx = window.to_async(cx);
            herdr_uikit::run_before_next_input(move || {
                let _gone = Self::quiet_block(&this, &mut cx);
            });
        }
        #[cfg(not(all(target_os = "ios", not(test))))]
        cx.spawn_in(window, async move |this, cx| {
            let _gone = Self::quiet_block(&this, cx);
        })
        .detach();
    }

    /// The block that `Effect::AskQuiet` asks for. UIKit is told that the text
    /// changed where the core says so. The first time it delivers the text of
    /// every press it still has (F7 of docs/uikit-facts.md) and forgets its
    /// composition; the second time it reads the document of the new place.
    /// Between two `update`s nothing of the app is held, so the callbacks can
    /// enter it. The core may ask again at once; that ends. `None`: the window
    /// is gone.
    fn quiet_block(this: &gpui::WeakEntity<Self>, cx: &mut gpui::AsyncWindowContext) -> Option<()> {
        if this
            .update(cx, |this, _| this.input_port.core.drains())
            .ok()?
        {
            super::drain::tell_changed(cx);
        }
        cx.update(|window, cx| this.update(cx, |this, cx| this.input_quiet(window, cx)))
            .ok()?
            .ok()?;
        if this
            .update(cx, |this, _| this.input_port.core.tells())
            .ok()?
        {
            super::drain::tell_changed(cx);
        }
        Some(())
    }
}

/// The presses that went out with the promise of a release.
#[derive(Default)]
pub(crate) struct Releases(Vec<(Target, String)>);

impl Releases {
    fn owes(&self, target: &Target, key: &str) -> bool {
        self.0.iter().any(|(to, of)| to == target && of == key)
    }
    /// Whether the host is to keep this key, or has it. `asked`: the program
    /// wants its release.
    fn tracks(&mut self, target: &Target, key: &str, phase: Phase, asked: bool) -> bool {
        let owes = self.owes(target, key);
        match phase {
            Phase::Repeat => return owes,
            Phase::Press | Phase::Release if owes => {
                self.0.retain(|(to, of)| to != target || of != key);
            }
            Phase::Press | Phase::Release => {}
        }
        if asked {
            self.0.push((target.clone(), key.to_owned()));
        }
        asked || phase == Phase::Release
    }
    /// Nothing is owed to a connection that is gone.
    pub(crate) fn keep(&mut self, current: impl Fn(u64) -> bool) {
        self.0.retain(|(to, _)| current(to.generation));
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
