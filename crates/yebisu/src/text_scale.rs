//! App zoom: one size for the whole window.
//!
//! Above 100% text, boxes and spacing grow alike. herdr-uikit draws the window
//! larger (`set_window_content_scale`): at 125% GPUI lays out a window 1 / 1.25
//! as large at 1.25 times the resolution, so every size in this crate stays as
//! written. Only lengths that UIKit fixes on the screen (the status bar, a
//! docked keyboard) are divided by the scale.
//!
//! Below 100% the window keeps its scale, so every control stays as easy to
//! tap, and only text shrinks (`shell/text_size.rs`, `terminal_font`).
use crate::{
    app::Smoke,
    layout::{ControlsReach, Size},
    shell::{fit, text_size},
};
use gpui::{Context, Keystroke, Pixels, Subscription, Task, Window, WindowInsets, px};
use sheprd_commands::Command;
use std::time::{Duration, Instant};

/// Every size offered, in percent and ascending.
const STEPS: [u16; 8] = [80, 90, 100, 110, 125, 150, 175, 200];

/// A held key repeats every 33 ms; it moves one step in this time.
const KEY_INTERVAL: Duration = Duration::from_millis(120);

/// The terminal's program hears of its new size once, this long after the
/// last step.
const RESIZE_HOLD: Duration = Duration::from_millis(200);

/// The smallest terminal text, also the lower end of the font setting.
const TERMINAL_MINIMUM: f32 = 8.0;

/// One of `STEPS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct TextScale(u16);

impl Default for TextScale {
    fn default() -> Self {
        Self(100)
    }
}

impl TextScale {
    /// `None` for a size this build does not offer.
    pub(crate) fn from_percent(percent: u64) -> Option<Self> {
        Self::all().find(|step| u64::from(step.0) == percent)
    }

    pub(crate) fn percent(self) -> u16 {
        self.0
    }

    /// UIKit points per GPUI pixel; never below 1.
    pub(crate) fn window_factor(self) -> f32 {
        f32::from(self.0.max(100)) / 100.0
    }

    /// How far text shrinks inside the window; never above 1.
    fn text_factor(self) -> f32 {
        f32::from(self.0.min(100)) / 100.0
    }

    /// The terminal's text size and line height where 100% has `size` and `line`.
    pub(crate) fn terminal_font(self, (size, line): (f32, f32)) -> (f32, f32) {
        let drawn = (size * self.text_factor()).max(TERMINAL_MINIMUM).min(size);
        (drawn, line * drawn / size)
    }

    /// Whether boxes and spacing are larger than at 100%.
    pub(crate) fn enlarges(self) -> bool {
        self > Self::default()
    }

    pub(crate) fn all() -> impl DoubleEndedIterator<Item = Self> {
        STEPS.into_iter().map(Self)
    }

    fn larger(self) -> Option<Self> {
        Self::all().find(|step| *step > self)
    }

    fn smaller(self) -> Option<Self> {
        Self::all().rev().find(|step| *step < self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Larger,
    Smaller,
    Reset,
}

/// The ⌘ keys as herdr-uikit names them: Shift is part of the character, so
/// Command-Shift-= on a US keyboard is `+`.
const KEYS: [(&str, Step); 4] = [
    ("+", Step::Larger),
    ("=", Step::Larger),
    ("-", Step::Smaller),
    ("0", Step::Reset),
];

impl Step {
    fn for_key(key: &Keystroke) -> Option<Self> {
        if !key.modifiers.platform || key.modifiers.number_of_modifiers() != 1 {
            return None;
        }
        KEYS.iter()
            .find_map(|(name, step)| (*name == key.key).then_some(*step))
    }

    pub(crate) fn for_command(command: Command) -> Option<Self> {
        match command {
            Command::IncreaseFontSize => Some(Self::Larger),
            Command::DecreaseFontSize => Some(Self::Smaller),
            Command::ResetFontSize => Some(Self::Reset),
            _ => None,
        }
    }

    /// The keys as the palette and the Shortcuts list show them.
    pub(crate) fn key_labels(self) -> Vec<String> {
        KEYS.iter()
            .filter(|(_, step)| *step == self)
            .map(|(key, _)| format!("⌘{key}"))
            .collect()
    }
}

pub(crate) struct TextScaleState {
    /// The user's choice, the one the settings file keeps.
    pub(crate) chosen: TextScale,
    /// The largest size at which this window still holds a terminal.
    limit: TextScale,
    /// Points per GPUI pixel in the frame being drawn, as herdr-uikit reports
    /// it; a change asked for arrives with a later frame.
    pub(crate) in_force: f32,
    keys: Option<Subscription>,
    last_key: Option<Instant>,
    /// Runs while the terminal keeps its old size after a step.
    resize_hold: Option<Task<()>>,
    /// Host tests stand in for herdr-uikit: what it last put in force, and
    /// what the last frame asked for.
    #[cfg(test)]
    pub(crate) platform: f32,
    #[cfg(test)]
    pub(crate) requested: Option<f32>,
}

impl Default for TextScaleState {
    fn default() -> Self {
        Self {
            chosen: TextScale::default(),
            limit: TextScale::default(),
            in_force: 1.0,
            keys: None,
            last_key: None,
            resize_hold: None,
            #[cfg(test)]
            platform: 1.0,
            #[cfg(test)]
            requested: None,
        }
    }
}

impl TextScaleState {
    /// The size shown: the choice, or less in a window too small for it.
    pub(crate) fn shown(&self) -> TextScale {
        self.chosen.min(self.limit)
    }

    /// What `step` changes the choice to; `None` at either end.
    fn after(&self, step: Step) -> Option<TextScale> {
        match step {
            Step::Larger => self.shown().larger().filter(|next| *next <= self.limit),
            Step::Smaller => self.shown().smaller(),
            Step::Reset => Some(TextScale::default()),
        }
    }

    /// Whether `step` would change the size shown.
    pub(crate) fn can(&self, step: Step) -> bool {
        self.after(step).is_some_and(|next| next != self.shown())
    }

    /// The percentage of the frame being drawn (Simulator QA).
    #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
    pub(crate) fn percent_in_force(&self) -> f32 {
        (self.in_force * self.shown().text_factor() * 100.0).round()
    }

    pub(crate) fn holds_resize(&self) -> bool {
        self.resize_hold.is_some()
    }
}

/// UIKit points per GPUI pixel in the frame `window` draws.
#[cfg(not(test))]
pub(crate) fn content_scale(window: &Window) -> f32 {
    herdr_uikit::window_content_scale(window.window_handle())
}

/// Host tests draw at 1; `TextScaleState::platform` stands in for a scale.
#[cfg(test)]
pub(crate) fn content_scale(_: &Window) -> f32 {
    1.0
}

impl Smoke {
    /// Each frame, before anything reads a window size: the scale this frame
    /// is drawn with, and the one wanted for the next. herdr-uikit refuses it
    /// until the window has its scene, and ignores a repeated value.
    pub(crate) fn sync_text_scale(&mut self, window: &Window) {
        self.read_content_scale(window);
        self.text_scale.limit = TextScale::all()
            .rev()
            .find(|step| self.window_holds(*step, window))
            .unwrap_or_default();
        let shown = self.text_scale.shown();
        text_size::set_factor(shown.text_factor());
        let wanted = shown.window_factor();
        #[cfg(test)]
        {
            self.text_scale.requested = Some(wanted);
        }
        #[cfg(not(test))]
        herdr_uikit::set_window_content_scale(window.window_handle(), wanted);
    }

    pub(crate) fn read_content_scale(&mut self, window: &Window) {
        let scale = content_scale(window);
        #[cfg(test)]
        let scale = scale * self.text_scale.platform;
        self.text_scale.in_force = scale;
    }

    /// Whether the window, without a keyboard, holds a terminal at `step`.
    fn window_holds(&self, step: TextScale, window: &Window) -> bool {
        // Rounded, so every scale in force gives the same points: a window at
        // the very limit would otherwise change its answer with each frame.
        let at_step = |length: f32| {
            let points = (length * self.text_scale.in_force * 64.0).round() / 64.0;
            points / step.window_factor()
        };
        let viewport = window.viewport_size();
        let size = Size::new(
            at_step(viewport.width.into()),
            at_step(viewport.height.into()),
        );
        let insets = WindowInsets {
            safe_area: self
                .platform_insets(window)
                .safe_area
                .map(|edge: &Pixels| px(at_step(f32::from(*edge)))),
            ..WindowInsets::default()
        };
        let reach = self.platform_window_controls(window);
        let controls = ControlsReach {
            left: at_step(reach.left),
            right: at_step(reach.right),
        };
        let terminal = self.compact_fit_for(size, &insets).unwrap_or_else(|| {
            let fills_screen = self.platform_window_fills_screen(window);
            self.layout_at(size, &insets, controls, fills_screen, step.window_factor())
                .terminal
        });
        fit::too_small(terminal).is_none()
    }

    /// Takes the zoom keys before the prefix route, sheets, fields and the
    /// terminal, and also while nothing has focus.
    pub(crate) fn install_text_scale_keys(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.text_scale.keys.is_some() {
            return;
        }
        let owner = window.window_handle();
        let view = cx.entity().downgrade();
        self.text_scale.keys = Some(cx.intercept_keystrokes(move |event, window, app| {
            if window.window_handle() != owner {
                return;
            }
            if let Some(step) = Step::for_key(&event.keystroke) {
                let _ = view.update(app, |this, cx| this.text_scale_key(step, window, cx));
            }
        }));
    }

    fn text_scale_key(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        if self.terminal_claims_command_keys(window) {
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
        self.actions.host_keys.clear_press();
        // A resize would move the text being composed.
        if self.terminal.input.composition.marked.is_some() {
            return;
        }
        let now = cx.background_executor().now();
        let repeated = self
            .text_scale
            .last_key
            .is_some_and(|last| now.saturating_duration_since(last) < KEY_INTERVAL);
        if repeated && step != Step::Reset {
            return;
        }
        if self.step_text_scale(step, cx) {
            self.text_scale.last_key = Some(now);
        }
    }

    /// "Command: Ctrl" with "Shortcut priority: Terminal" gives every ⌘ key to
    /// the terminal while it has the keys.
    pub(crate) fn terminal_claims_command_keys(&mut self, window: &Window) -> bool {
        // A host just selected may still hold a new view's defaults.
        self.sync_input_settings();
        crate::actions::command_priority_masked(&self.terminal, &self.actions)
            && self.terminal_has_keys(window)
    }

    /// Whether a ⌘ key of `later_keys_to_program` is the program's now.
    pub(crate) fn program_gets_later_keys(&mut self, window: &Window) -> bool {
        self.sync_input_settings();
        crate::actions::later_keys_to_program(&self.terminal) && self.terminal_has_keys(window)
    }

    fn terminal_has_keys(&self, window: &Window) -> bool {
        self.terminal.open
            && self.terminal_send_allowed()
            && self.terminal_focus.is_focused(window)
            && !self.input_modal()
            && self.find.is_none()
            && !self.actions.palette.is_open()
    }

    /// `run_action`, or what needs `cx`: one step of the app zoom, New
    /// Worktree, and Back and Forward.
    pub(crate) fn run_command(
        &mut self,
        command: Command,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        use Command::{Back, Forward};
        if command == Command::NewWorktree {
            return self.ask_worktree_here(cx);
        }
        if let Back | Forward = command {
            return self.visit_tab(command == Back, cx);
        }
        let Some(step) = Step::for_command(command) else {
            return self.run_action(command);
        };
        self.step_text_scale(step, cx);
        Ok(())
    }

    /// Applies and saves one step; whether the size shown changes.
    pub(crate) fn step_text_scale(&mut self, step: Step, cx: &mut Context<Self>) -> bool {
        let Some(next) = self.text_scale.after(step) else {
            return false;
        };
        let changes = next != self.text_scale.shown();
        self.text_scale.chosen = next;
        let values = self.settings_values();
        if let Some(host) = &mut self.settings {
            host.edit_text_scale(values);
            host.flush();
        }
        if changes {
            self.text_scale.resize_hold = Some(cx.spawn(async |weak, cx| {
                cx.background_executor().timer(RESIZE_HOLD).await;
                weak.update(cx, |this, cx| {
                    this.text_scale.resize_hold = None;
                    // The frame that sends the terminal's new size.
                    cx.notify();
                })
                .ok();
            }));
        }
        cx.notify();
        changes
    }
}

#[cfg(test)]
#[path = "text_scale_tests.rs"]
mod tests;
