//! While a setup job runs (Scan, Trust, Sign in, Delete), no field of the
//! Hosts or Add host sheet holds the window focus, and the job's reply gives
//! none back: the user taps a field to type again, and the keyboard stays
//! down until then (docs/ssh-options.md, "Sheet rules the fields observe").
//!
//! While a job runs the fields take no text (`OptionsField::set_enabled`,
//! `NameField::set_enabled`). A field that kept
//! the focus took text again at the reply, so GPUI reported FocusLost and then
//! FocusGained (gpui `Window::draw`, `focused_text_input`), and herdr-uikit
//! resigned its text view and made it first responder again. On an iPad
//! UIKit crashed in that second step, in `-[UITextSelectionDisplayInteraction
//! setActivated:]` (YT-13). With no focused field the reply makes no text
//! input appear, so herdr-uikit has nothing to take back.
use crate::{
    app::Smoke,
    hosts::mutants::{Mutant, mutated},
};
use gpui::{Context, Window};

impl Smoke {
    /// TEMPORARY (`input_port::foreign`): the Host field keeps the cursor and
    /// the keyboard through a job (`Smoke::input_world`), so nothing comes or
    /// goes at the reply. Takes the window focus from the sheet's entity fields while a job runs: the
    /// field that had it when the job started, and one focused while the job
    /// runs. Called before the sheet is drawn, so GPUI computes the frame's
    /// text input with no focused field.
    pub(super) fn release_focus_during_job(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.setup.busy || !self.shell.hosts_sheet.visible() || mutated(Mutant::JobKeepsFocus) {
            return;
        }
        if self
            .shell
            .hosts_sheet
            .focused_entity_field(window, cx)
            .is_some()
        {
            window.blur(cx);
        }
    }
}
