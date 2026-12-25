//! A small sheet that asks for a line or two of text. One mechanism for
//! every such question of the tab and space menus: `Ask` says what is asked
//! and what Done does. While it is open the terminal gets no keys, as under
//! the forward sheet.
use super::{
    hosts_sheet::options_field::{FieldKind, OptionsField},
    own_commands::{Menu, OwnCommand},
    style::{color, metric, radius, shadow, text, tint, weight},
    worktree::{Origin, Planned},
};
use crate::app::Smoke;
use crate::shell::text_size::TextPoints as _;
use gpui::{
    AnyElement, Context, Entity, KeyDownEvent, MouseButton, Rgba, Role, Window, div, prelude::*,
    px, rgb,
};

const WIDTH: f32 = 420.;

/// What the sheet asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Ask {
    /// A new tab: its terminal's name and, if any, its command.
    NamedTab,
    /// A row of the person's own: the one at this place, or a new one.
    Command(Option<usize>, Option<OwnCommand>),
    /// A new tab for a command the host's files name, shown whole.
    Program {
        host: String,
        generation: u64,
        argv: Vec<String>,
    },
    /// The branch of a new worktree of this space.
    Worktree(Origin),
}

/// What the host said a worktree would be, for the branch then typed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Plan {
    #[default]
    None,
    /// The question with this number is on its way.
    Asked(u64),
    Shown(Planned),
}

pub(crate) struct Prompt {
    ask: Ask,
    /// Each field with its label.
    fields: Vec<(&'static str, Entity<OptionsField>)>,
    /// The menu an own command goes into.
    menu: Menu,
    /// Opened without a window at hand: the next frame gives it the keys.
    wants_keys: bool,
    pub(crate) plan: Plan,
    pub(crate) error: Option<String>,
}

impl std::fmt::Debug for Prompt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Prompt")
            .field("ask", &self.ask)
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

impl Prompt {
    pub(crate) fn new(ask: Ask, cx: &mut Context<Smoke>) -> Self {
        let command = match &ask {
            Ask::Command(_, command) => command.clone(),
            _ => None,
        };
        let line = command.as_ref().map(|c| crate::core::line(&c.argv));
        let menu = command.as_ref().map(|c| c.menu).unwrap_or_default();
        let name = command.map(|c| c.name).unwrap_or_default();
        let (label, example, optional) = match ask {
            Ask::NamedTab | Ask::Program { .. } => ("Terminal name", "build", "Optional"),
            Ask::Command(..) => ("Name", "New pi chat", "pi"),
            Ask::Worktree(_) => ("Branch", "fix/login", ""),
        };
        let mut field = |label, id, placeholder, text| {
            let kind = FieldKind::Prompt(id, placeholder);
            (label, cx.new(|cx| OptionsField::of(kind, text, cx)))
        };
        let mut fields = vec![field(label, "prompt-name", example, name)];
        if !matches!(ask, Ask::Worktree(_) | Ask::Program { .. }) {
            let line = line.unwrap_or_default();
            fields.push(field("Command", "prompt-command", optional, line));
        }
        Self {
            ask,
            fields,
            menu,
            wants_keys: false,
            plan: Plan::None,
            error: None,
        }
    }

    fn title(&self) -> &'static str {
        match self.ask {
            Ask::NamedTab | Ask::Program { .. } => "New tab",
            Ask::Command(None, _) => "Add a command",
            Ask::Command(Some(_), _) => "Edit command",
            Ask::Worktree(_) => "New worktree",
        }
    }

    /// The space a worktree is asked for.
    pub(crate) fn origin(&self) -> Option<&Origin> {
        match &self.ask {
            Ask::Worktree(origin) => Some(origin),
            _ => None,
        }
    }

    pub(crate) fn typed(&self, index: usize, cx: &gpui::App) -> String {
        let field = self.fields.get(index);
        let text = field.map(|(_, field)| field.read(cx).text().trim().to_owned());
        text.unwrap_or_default()
    }

    /// The worktree shown, while the branch it is for is still the typed one.
    pub(crate) fn planned(&self, cx: &gpui::App) -> Option<&Planned> {
        match &self.plan {
            Plan::Shown(planned) if planned.branch == self.typed(0, cx) => Some(planned),
            _ => None,
        }
    }

    fn done(&self, cx: &gpui::App) -> &'static str {
        match self.ask {
            Ask::NamedTab | Ask::Program { .. } => "Open",
            Ask::Command(..) => "Save",
            Ask::Worktree(ref origin) if !origin.asks_first() => "Make",
            Ask::Worktree(_) if self.planned(cx).is_some() => "Make",
            Ask::Worktree(_) if matches!(self.plan, Plan::Asked(_)) => "Checking…",
            Ask::Worktree(_) => "Check",
        }
    }

    fn note(&self) -> &'static str {
        match self.ask {
            Ask::NamedTab => "Other agents on this host can call the terminal by its name.",
            Ask::Command(..) => "It runs in a new tab, without a shell around it.",
            Ask::Program { .. } => "This host's programs.json names the command.",
            Ask::Worktree(ref origin) if !origin.asks_first() => {
                "The branch gets a checkout and a space of its own."
            }
            Ask::Worktree(_) => {
                "The branch gets a checkout and a space of its own, with the ignored files .worktreeinclude names."
            }
        }
    }
}

impl Smoke {
    pub(crate) fn prompt_open(&self) -> bool {
        self.shell.prompt.is_some()
    }

    pub(crate) fn open_prompt(
        &mut self,
        prompt: Prompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.input_modal() || self.new_space_open() {
            return;
        }
        let first = prompt.fields.first().map(|(_, field)| field.clone());
        self.shell.prompt = Some(prompt);
        if let Some(field) = first {
            let focus = field.read(cx).focus_handle();
            self.hand_keys_to_prompt(&focus, window, cx);
            window.request_virtual_keyboard();
        }
        cx.notify();
    }

    /// `open_prompt` for a command, which has no window.
    pub(crate) fn open_prompt_soon(&mut self, prompt: Prompt, cx: &mut Context<Self>) {
        if self.input_modal() || self.new_space_open() {
            return;
        }
        self.shell.prompt = Some(Prompt {
            wants_keys: true,
            ..prompt
        });
        cx.notify();
    }

    fn give_prompt_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let first = self.shell.prompt.as_mut().and_then(|prompt| {
            let wanted = std::mem::take(&mut prompt.wants_keys);
            prompt.fields.first().filter(|_| wanted)
        });
        if let Some(field) = first.map(|(_, field)| field.clone()) {
            let focus = field.read(cx).focus_handle();
            self.hand_keys_to_prompt(&focus, window, cx);
            window.request_virtual_keyboard();
        }
    }

    /// Where the worktree of the typed branch goes, when that is known.
    pub(crate) fn prompt_place(&self, cx: &gpui::App) -> Option<String> {
        let prompt = self.shell.prompt.as_ref()?;
        let Ask::Worktree(origin) = &prompt.ask else {
            return None;
        };
        let (_, field) = prompt.fields.first()?;
        origin.place(field.read(cx).text().trim())
    }

    pub(crate) fn close_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shell.prompt.take().is_some() {
            self.return_keys_to_terminal(window, cx);
        }
        cx.notify();
    }

    /// Done, by its button or Return: does what was asked and closes, or
    /// says why not.
    pub(crate) fn submit_prompt(
        &mut self,
        button: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let worktree = self.shell.prompt.as_ref().and_then(Prompt::origin);
        if worktree.is_some() {
            return self.submit_worktree(button, window, cx);
        }
        let Some(prompt) = self.shell.prompt.take() else {
            return;
        };
        let name = prompt.typed(0, cx);
        let argv = match &prompt.ask {
            Ask::Program { argv, .. } => Some(argv.clone()),
            _ => crate::core::words(&prompt.typed(1, cx)),
        };
        // The sheet is gone while its answer is used: a command to the core
        // is refused under any sheet.
        let result = match (&prompt.ask, argv) {
            (_, None) => Err("A quote is not closed".to_owned()),
            (
                Ask::Program {
                    host, generation, ..
                },
                _,
            ) if self.terminal.reconnect.target != *host
                || self.terminal.link.generation != *generation =>
            {
                Err("The host changed; choose it again".to_owned())
            }
            (Ask::NamedTab | Ask::Program { .. }, Some(argv)) => {
                let started = self.start_tab(&name, argv);
                started.map_err(|error| error.to_string())
            }
            (Ask::Worktree(_), Some(_)) => Ok(()),
            (Ask::Command(place, _), Some(argv)) => {
                match OwnCommand::new(prompt.menu, &name, argv) {
                    None => Err("Write a name and a command".to_owned()),
                    Some(command) => self
                        .put_own_command(*place, Some(command), cx)
                        .then_some(())
                        .ok_or_else(|| "Your own commands cannot be saved now".to_owned()),
                }
            }
        };
        match result {
            Ok(()) => self.return_keys_to_terminal(window, cx),
            Err(why) => {
                self.shell.prompt = Some(Prompt {
                    error: Some(why),
                    ..prompt
                });
            }
        }
        cx.notify();
    }

    /// Remove: the edited row leaves its menu.
    fn remove_prompted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Ask::Command(Some(place), _)) = self.shell.prompt.as_ref().map(|p| &p.ask) {
            self.put_own_command(Some(*place), None, cx);
        }
        self.close_prompt(window, cx);
    }

    pub(crate) fn render_prompt(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.give_prompt_keys(window, cx);
        let place = self.prompt_place(cx);
        let prompt = self.shell.prompt.as_ref()?;
        let muted = |text: &'static str| div().text_color(rgb(color::MUTED)).child(text);
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(metric::INLINE_GAP))
            .p(px(metric::SIDE))
            .child(
                div()
                    .text_points(text::SHEET_TITLE)
                    .font_weight(weight::SEMIBOLD)
                    .child(prompt.title()),
            );
        for (label, field) in &prompt.fields {
            body = body.child(muted(label)).child(field.clone());
        }
        let command = matches!(prompt.ask, Ask::Command(..));
        if command {
            let menus = [(Menu::New, "+ menu"), (Menu::Space, "Space menu")];
            body = body.child(muted("Shown in")).child(
                div()
                    .flex()
                    .gap(px(metric::INLINE_GAP))
                    .children(menus.map(|(menu, label)| {
                        let chosen = prompt.menu == menu;
                        button(label, label, chosen).on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(prompt) = &mut this.shell.prompt {
                                prompt.menu = menu;
                            }
                            cx.notify();
                        }))
                    })),
            );
        }
        let edits = matches!(prompt.ask, Ask::Command(Some(_), _));
        let done = prompt.done(cx);
        if let Some(planned) = prompt.planned(cx) {
            for (label, id, text) in [
                ("Makes this folder", "prompt-folder", planned.folder.clone()),
                ("Runs on the host", "prompt-runs", planned.line()),
            ] {
                body = body.child(muted(label)).child(
                    div()
                        .debug_selector(move || id.into())
                        .w_full()
                        .min_w_0()
                        .child(text),
                );
            }
        }
        if let Ask::Program { argv, .. } = &prompt.ask {
            body = body.child(muted("Runs on the host")).child(
                div()
                    .debug_selector(|| "prompt-runs".into())
                    .w_full()
                    .min_w_0()
                    .child(crate::core::line(argv)),
            );
        }
        if let Some(place) = place {
            body = body.child(muted("Makes this folder")).child(
                div()
                    .debug_selector(|| "prompt-place".into())
                    .w_full()
                    .min_w_0()
                    .child(place),
            );
        }
        body = body
            .child(muted(prompt.note()).text_points(text::SECONDARY))
            .children(prompt.error.clone().map(|why| {
                div()
                    .debug_selector(|| "prompt-error".into())
                    .text_color(rgb(color::RED))
                    .child(why)
            }))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(metric::INLINE_GAP))
                    .children(edits.then(|| {
                        button("prompt-remove", "Remove", false)
                            .text_color(rgb(color::RED))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.remove_prompted(window, cx)),
                            )
                    }))
                    .child(
                        button("prompt-cancel", "Cancel", false).on_click(cx.listener(
                            |this, _, window, cx| {
                                this.close_prompt(window, cx);
                            },
                        )),
                    )
                    .child(button("prompt-done", done, true).on_click(
                        cx.listener(|this, _, window, cx| this.submit_prompt(true, window, cx)),
                    )),
            );
        let area = window.fully_visible_bounds();
        let width = WIDTH.min((f32::from(area.size.width) - 2. * metric::SIDE).max(0.));
        let panel = div()
            .id("prompt-sheet")
            .debug_selector(|| "prompt-sheet".into())
            .absolute()
            .left(area.origin.x + (area.size.width - px(width)) / 2.)
            .top(area.origin.y + px(metric::TOUCH))
            .w(px(width))
            .max_h((area.size.height - px(metric::TOUCH + metric::SIDE)).max(px(0.)))
            .overflow_y_scroll()
            .rounded(radius::of(radius::SHEET))
            .bg(rgb(color::SURFACE))
            .text_color(rgb(color::TEXT))
            .shadow(vec![shadow::SHEET.box_shadow()])
            // Return and Esc finish the sheet, before the field's own use.
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "enter" if !this.prompt_composing(cx) => {
                        this.submit_prompt(false, window, cx);
                    }
                    "escape" if !this.prompt_composing(cx) => this.close_prompt(window, cx),
                    _ => return,
                }
                cx.stop_propagation();
                window.prevent_default();
            }))
            .child(body);
        Some(
            div()
                .id("prompt-overlay")
                .absolute()
                .inset_0()
                .occlude()
                .bg::<Rgba>(tint::SHEET_SCRIM.into())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .child(panel)
                .into_any_element(),
        )
    }

    /// A field holds text the input method has not committed: its Return
    /// and Esc are the input method's.
    fn prompt_composing(&self, cx: &gpui::App) -> bool {
        let prompt = self.shell.prompt.as_ref();
        let mut fields = prompt.into_iter().flat_map(|prompt| &prompt.fields);
        fields.any(|(_, field)| field.read(cx).composing())
    }

    /// Types into field `index` of the open sheet, for tests.
    #[cfg(test)]
    pub(crate) fn type_in_prompt(&mut self, index: usize, line: &str, cx: &mut Context<Self>) {
        let prompt = self.shell.prompt.as_ref();
        let prompt = prompt.unwrap_or_else(|| panic!("no prompt"));
        let field = prompt.fields[index].1.clone();
        field.update(cx, |field, _| field.set_text(line.to_owned()));
    }
}

fn button(id: &'static str, label: &'static str, strong: bool) -> gpui::Stateful<gpui::Div> {
    let (fill, ink) = if strong {
        (color::ACCENT, color::BACKGROUND)
    } else {
        (color::RAISED, color::TEXT)
    };
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Button)
        .aria_label(label)
        .min_h(px(metric::TOUCH))
        .px(px(metric::SIDE))
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::of(radius::CONTROL))
        .bg(rgb(fill))
        .text_color(rgb(ink))
        .child(label)
}
