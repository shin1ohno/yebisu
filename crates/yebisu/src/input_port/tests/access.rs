//! What tests of other parts need of the port, without its insides.
use crate::app::Smoke;
use gpui::Context;
use yebisu_input::Dest;

impl Smoke {
    /// Text without a key press, where the cursor is: the software keyboard.
    pub(crate) fn type_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.sync_input(None, cx);
        let effects = self.with_core(|core, keys| core.insert(None, text, keys));
        self.carry_out(effects, None, cx);
    }

    /// Marked text, as an input source sends it; empty text cancels it.
    pub(crate) fn compose(&mut self, text: &str, cx: &mut Context<Self>) {
        self.sync_input(None, cx);
        let effects = self.with_core(|core, keys| core.mark(None, text, None, keys));
        self.carry_out(effects, None, cx);
    }

    /// The text drawn at the terminal's cursor that its program does not have.
    pub(crate) fn composed(&self) -> &str {
        self.input_port.core.waiting().0
    }

    /// Whether what is typed now goes out at once.
    pub(crate) fn typing_is_live(&self) -> bool {
        self.terminal_has_keys() && matches!(self.shown_terminal().dest, Dest::Live(_))
    }

    /// Whether the terminal the person asked for is there, drawn or not.
    pub(crate) fn switch_is_over(&self) -> bool {
        matches!(self.shown_terminal().dest, Dest::Pending(_) | Dest::Live(_))
    }

    /// Whether something typed still waits: for a terminal, a paste or UIKit.
    pub(crate) fn typing_waits(&self) -> bool {
        !self.input_port.core.is_idle()
    }
}
