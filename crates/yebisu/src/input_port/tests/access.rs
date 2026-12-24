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

    /// The marked text drawn at the terminal's cursor.
    pub(crate) fn composed(&self) -> &str {
        self.input_port.core.composition().text()
    }

    /// Whether what is typed now goes out at once.
    pub(crate) fn typing_is_live(&self) -> bool {
        self.terminal_has_keys() && matches!(self.shown_terminal().dest, Dest::Live(_))
    }

    /// Whether something typed still waits: for a terminal, a paste or UIKit.
    pub(crate) fn typing_waits(&self) -> bool {
        !self.input_port.core.is_idle()
    }
}
